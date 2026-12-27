//! The bot.

use std::any::{TypeId, type_name};
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

use super::checks::{Async_, Check, IntoCheck, Sync_};
use super::cog::{AnyCog, CheckKind, Cog, Cogs};
use super::context::Context;
use super::core::{Command, CommandTable, GroupMixin, Hook};
use super::errors::{CheckFailure, CommandError, ExtensionError};
use super::help::{AnyHelpCommand, DefaultHelpCommand, IntoHelpCommand};
use super::view::StringView;
use crate::abc::Snowflake;
use crate::app_commands::tree::{CommandTree, TreeInner};
use crate::client::Client;
use crate::errors::{Error, Result};
use crate::events::{self, Event, FromClient, ListenerId};
use crate::flags::Intents;
use crate::internal::{BoxFuture, Mutex, RwLock};
use crate::registry::{self, IntoHandlerResult};
use crate::{Message, TeamMemberRole};

type PrefixFunction = Arc<dyn Fn(Bot, Message) -> BoxFuture<'static, Result<Vec<String>>> + Send + Sync>;

/// The start of a message that makes it a command: text, a list of texts, or a function of the bot and
/// the message that gives either. The function may be async and may return a `Result`.
///
/// ```
/// # use discord::prelude::*;
/// # fn example(intents: Intents) {
/// Bot::new("!", intents);
/// Bot::new(["!", "?"], intents);
/// Bot::new(commands::when_mentioned_or(["!"]), intents);
/// Bot::new(|_bot: Bot, message: Message| if message.guild.is_some() { "!" } else { "" }, intents);
/// # }
/// ```
///
/// As in discord.py, the first prefix that fits is used, so put `"!!"` before `"!"`.
#[derive(Clone)]
pub struct Prefix(PrefixKind);

#[derive(Clone)]
enum PrefixKind {
    Static(Vec<String>),
    Dynamic { function: PrefixFunction, only_mentions: bool },
}

/// Text or a list of texts.
#[doc(hidden)]
pub trait PrefixList {
    fn into_list(self) -> Result<Vec<String>>;
}

impl PrefixList for &str {
    fn into_list(self) -> Result<Vec<String>> {
        Ok(vec![self.to_owned()])
    }
}

impl PrefixList for String {
    fn into_list(self) -> Result<Vec<String>> {
        Ok(vec![self])
    }
}

impl<S: Into<String>> PrefixList for Vec<S> {
    fn into_list(self) -> Result<Vec<String>> {
        Ok(self.into_iter().map(Into::into).collect())
    }
}

impl<S: Into<String>, const N: usize> PrefixList for [S; N] {
    fn into_list(self) -> Result<Vec<String>> {
        Ok(self.into_iter().map(Into::into).collect())
    }
}

impl<T: PrefixList, E: Into<Error>> PrefixList for std::result::Result<T, E> {
    fn into_list(self) -> Result<Vec<String>> {
        self.map_err(Into::into)?.into_list()
    }
}

/// Things that can be a command prefix. See [`Prefix`].
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be used as a command prefix",
    note = "a prefix is text, a list of texts, or a function that takes a `Bot` and a `Message`"
)]
pub trait IntoPrefix<Marker> {
    #[doc(hidden)]
    fn into_prefix(self) -> Prefix;
}

impl IntoPrefix<Prefix> for Prefix {
    fn into_prefix(self) -> Prefix {
        self
    }
}

impl<T: PrefixList> IntoPrefix<()> for T {
    fn into_prefix(self) -> Prefix {
        Prefix(PrefixKind::Static(self.into_list().unwrap_or_default()))
    }
}

impl<F, R> IntoPrefix<(Sync_, R)> for F
where
    F: Fn(Bot, Message) -> R + Send + Sync + 'static,
    R: PrefixList,
{
    fn into_prefix(self) -> Prefix {
        let only_mentions = TypeId::of::<F>() == registry::type_id_of(&when_mentioned);
        let function = Arc::new(move |bot, message| {
            let list = self(bot, message).into_list();
            Box::pin(async move { list }) as BoxFuture<'static, _>
        });
        Prefix(PrefixKind::Dynamic { function, only_mentions })
    }
}

impl<F, Fut> IntoPrefix<(Async_, Fut)> for F
where
    F: Fn(Bot, Message) -> Fut + Send + Sync + 'static,
    Fut: Future<Output: PrefixList> + Send + 'static,
{
    fn into_prefix(self) -> Prefix {
        let function = Arc::new(move |bot, message| {
            let list = self(bot, message);
            Box::pin(async move { list.await.into_list() }) as BoxFuture<'static, _>
        });
        Prefix(PrefixKind::Dynamic { function, only_mentions: false })
    }
}

/// A command prefix: a mention of the bot. Pass the function itself to [`Bot::new`].
///
/// Bots can read messages that mention them without the message content intent.
#[expect(clippy::needless_pass_by_value, reason = "the shape of every prefix function")]
pub fn when_mentioned(bot: Bot, _message: Message) -> Vec<String> {
    let Some(id) = bot.state.self_id() else { return Vec::new() };
    vec![format!("<@{id}> "), format!("<@!{id}> ")]
}

/// A command prefix: a mention of the bot or one of the given texts.
pub fn when_mentioned_or(
    prefixes: impl IntoIterator<Item: Into<String>>,
) -> impl Fn(Bot, Message) -> Vec<String> + Clone + Send + Sync + 'static {
    let prefixes: Vec<String> = prefixes.into_iter().map(Into::into).collect();
    move |bot, message| {
        let mut all = when_mentioned(bot, message);
        all.extend(prefixes.iter().cloned());
        all
    }
}

#[derive(Default)]
struct Settings {
    strip_after_prefix: bool,
    owner_id: Option<u64>,
    owner_ids: HashSet<u64>,
    description: String,
}

/// The part of the bot that is stored inside the client's state. It does not point back.
pub(crate) struct BotInner {
    prefix: RwLock<Prefix>,
    table: CommandTable,
    settings: RwLock<Settings>,
    checks: RwLock<Vec<Check>>,
    check_once: RwLock<Vec<Check>>,
    pub(crate) before_invoke: RwLock<Option<Hook>>,
    pub(crate) after_invoke: RwLock<Option<Hook>>,
    cogs: RwLock<Cogs>,
    /// The loaded extensions: name and module path.
    extensions: RwLock<BTreeMap<String, &'static str>>,
    /// Listeners and the functions they came from, to unload extensions.
    listeners: Mutex<Vec<(ListenerId, &'static str)>>,
    /// Problems from registering commands, reported when the bot starts.
    pub(crate) startup_error: Mutex<Option<Error>>,
    /// Registered commands whose name was taken, most likely by the default help command.
    pub(crate) clashes: Mutex<Vec<(Command, Error)>>,
    pub(crate) help_command: RwLock<Option<AnyHelpCommand>>,
}

/// A client with commands. Cloning it is cheap, and clones are the same bot.
///
/// Everything on [`Client`] is available here too. The methods for adding and finding commands are in
/// [`GroupMixin`], which is in the prelude.
#[derive(Clone)]
pub struct Bot {
    pub(crate) client: Client,
    pub(crate) inner: Arc<BotInner>,
}

impl Deref for Bot {
    type Target = Client;
    fn deref(&self) -> &Client {
        &self.client
    }
}

impl GroupMixin for Bot {
    fn command_table(&self) -> &CommandTable {
        &self.inner.table
    }

    fn add_app_command(&self, command: &Command) -> Result<()> {
        // In a cog that is a group, the slash command is in that group.
        let in_group = command.cog().is_some_and(|cog| cog.app_command().is_some());
        match command.app_command() {
            Some(command) if !in_group => self.tree().inner.add_registered(command),
            _ => Ok(()),
        }
    }

    fn remove_app_command(&self, command: &Command) {
        if let Some(command) = command.app_command() {
            self.tree().inner.remove_exact(&command);
        }
    }
}

/// The keyword arguments of `Bot` that `Client` does not have.
macro_rules! bot_options {
    ($name:ident) => {
        /// Options of bots. Chain them onto the new bot.
        impl $name {
            fn setting(self, set: impl FnOnce(&mut Settings)) -> Self {
                set(&mut self.inner.settings.write());
                self
            }

            /// Whether the names of commands may be written in any case. Off by default. Groups have a
            /// setting of their own.
            #[must_use]
            pub fn case_insensitive(self, value: bool) -> Self {
                if let Err(error) = self.inner.table.set_case_insensitive(value) {
                    self.fail_startup(error.into());
                }
                self
            }

            /// Whether spaces between the prefix and the command are ignored. Off by default.
            #[must_use]
            pub fn strip_after_prefix(self, value: bool) -> Self {
                self.setting(|settings| settings.strip_after_prefix = value)
            }

            /// The user who owns the bot. If this and `owner_ids` are not given, Discord is asked.
            #[must_use]
            pub fn owner_id(self, id: impl Into<Option<u64>>) -> Self {
                self.setting(|settings| settings.owner_id = id.into())
            }

            /// The users who own the bot. Cannot be combined with `owner_id`.
            #[must_use]
            pub fn owner_ids(self, ids: impl IntoIterator<Item = u64>) -> Self {
                self.setting(|settings| settings.owner_ids = ids.into_iter().collect())
            }

            /// The help command. The default is [`DefaultHelpCommand`]; `None` means no help command.
            ///
            /// If you have a command called `help` of your own, set this to `None`.
            #[must_use]
            pub fn help_command(self, help_command: impl IntoHelpCommand) -> Self {
                if let Err(error) = self.set_help_command(help_command) {
                    self.fail_startup(error);
                }
                let clashes = std::mem::take(&mut *self.inner.clashes.lock());
                for (command, _) in clashes {
                    self.add_registered(command);
                }
                self
            }

            /// A description, shown at the top of the default help command.
            #[must_use]
            pub fn description(self, description: impl Into<String>) -> Self {
                self.setting(|settings| settings.description = description.into())
            }

            /// Where application commands can be used, unless they say so themselves.
            #[must_use]
            pub fn allowed_contexts(self, contexts: crate::app_commands::AppCommandContext) -> Self {
                self.tree().set_allowed_contexts(contexts);
                self
            }

            /// What the bot has to be installed to for its application commands to be usable, unless they
            /// say so themselves.
            #[must_use]
            pub fn allowed_installs(self, installs: crate::app_commands::AppInstallationType) -> Self {
                self.tree().set_allowed_installs(installs);
                self
            }
        }
    };
}

crate::client::client_options!(Bot);
bot_options!(Bot);

builder! {
    /// The request made by [`Bot::add_cog`].
    pub struct AddCog => () {
        [bot: Bot, cog: Result<AnyCog>],
        /// Whether to replace a cog of the same name. Off by default, which makes it an error.
        override_: [set] bool,
        /// Adds the application commands of the cog to this guild only.
        guild: [id] u64,
        /// Adds the application commands of the cog to these guilds only. Cannot be used together with `guild`.
        guilds: [ids] u64,
    }
}

impl AddCog {
    async fn run(self) -> Result<()> {
        let cog = self.cog?;
        let name = cog.qualified_name();
        let override_ = self.override_.unwrap_or(false);
        if self.bot.get_cog(&name).is_some() {
            if !override_ {
                return Err(Error::client(format!("Cog named '{name}' already loaded")));
            }
            self.bot.remove_cog(&name).await;
        }
        cog.inject(&self.bot, override_, self.guild, self.guilds).await?;
        self.bot.inner.cogs.write().insert(name, cog);
        Ok(())
    }
}

/// Whether `path` is `module` or inside it.
pub(crate) fn is_submodule(module: &str, path: &str) -> bool {
    path.strip_prefix(module).is_some_and(|rest| rest.is_empty() || rest.starts_with("::"))
}

impl Bot {
    /// Creates a bot. Everything marked with `#[bot::command]`, `#[bot::event]` and so on is added
    /// to it.
    pub fn new<M>(command_prefix: impl IntoPrefix<M>, intents: Intents) -> Self {
        let bot = Self::empty(command_prefix, intents);
        registry::register_all(&bot);
        bot
    }

    /// Creates a bot without adding anything to it, for programs that run several different bots.
    pub fn empty<M>(command_prefix: impl IntoPrefix<M>, intents: Intents) -> Self {
        let client = Client::bare(intents);
        client.state.tree.get_or_init(TreeInner::new);
        let inner = Arc::new(BotInner {
            prefix: RwLock::new(command_prefix.into_prefix()),
            table: CommandTable::default(),
            settings: RwLock::default(),
            checks: RwLock::default(),
            check_once: RwLock::default(),
            before_invoke: RwLock::default(),
            after_invoke: RwLock::default(),
            cogs: RwLock::default(),
            extensions: RwLock::default(),
            listeners: Mutex::default(),
            startup_error: Mutex::default(),
            clashes: Mutex::default(),
            help_command: RwLock::default(),
        });
        let inner = client.state.bot.get_or_init(|| inner).clone();
        let bot = Self { client, inner };
        bot.state.dispatcher.set_event("message", default_on_message());
        bot.state.dispatcher.set_event("command_error", default_on_command_error());
        bot.help_command(DefaultHelpCommand::new())
    }

    /// Adds a command that registered itself. A clash is only an error if it is still there when the
    /// bot starts, because the help command can be replaced after `Bot::new`.
    pub(crate) fn add_registered(&self, command: Command) {
        if let Err(error) = self.add_command(command.clone()) {
            self.inner.clashes.lock().push((command, error));
        }
    }

    pub(crate) fn fail_startup(&self, error: Error) {
        self.inner.startup_error.lock().get_or_insert(error);
    }

    /// Checks the options before the bot logs in.
    pub(crate) fn before_start(&self) -> Result<()> {
        if let Some(error) = self.inner.startup_error.lock().take() {
            return Err(error);
        }
        if let Some((_, error)) = self.inner.clashes.lock().pop() {
            return Err(error);
        }
        let settings = self.inner.settings.read();
        if settings.owner_id.is_some() && !settings.owner_ids.is_empty() {
            return Err(Error::type_("Both owner_id and owner_ids are set."));
        }
        let needs_content = match &self.inner.prefix.read().0 {
            PrefixKind::Static(list) => !list.is_empty(),
            PrefixKind::Dynamic { only_mentions, .. } => !only_mentions,
        };
        if needs_content && !self.state.options.read().intents.message_content {
            log::warn!("Privileged message content intent is missing, commands may not work as expected.");
        }
        Ok(())
    }

    /// The description given with [`description`](Self::description).
    pub fn get_description(&self) -> String {
        self.inner.settings.read().description.clone()
    }

    /// The owner, if it was set with [`owner_id`](Self::owner_id) or found by [`is_owner`](Self::is_owner).
    pub fn get_owner_id(&self) -> Option<u64> {
        self.inner.settings.read().owner_id
    }

    /// The owners, if they were set with [`owner_ids`](Self::owner_ids) or found by
    /// [`is_owner`](Self::is_owner), which happens for applications that belong to a team.
    pub fn get_owner_ids(&self) -> HashSet<u64> {
        self.inner.settings.read().owner_ids.clone()
    }

    /// Whether a user owns the bot. Asks Discord for the owners the first time, unless they were set.
    ///
    /// For an application that belongs to a team, the owners are the team's admins and developers.
    pub async fn is_owner(&self, user: impl Snowflake) -> Result<bool> {
        let id = user.id();
        {
            let settings = self.inner.settings.read();
            if let Some(owner) = settings.owner_id {
                return Ok(owner == id);
            }
            if !settings.owner_ids.is_empty() {
                return Ok(settings.owner_ids.contains(&id));
            }
        }
        let app = self.application_info().await?;
        let mut settings = self.inner.settings.write();
        if let Some(team) = &app.team {
            settings.owner_ids = team
                .members
                .iter()
                .filter(|member| matches!(member.role, TeamMemberRole::Admin | TeamMemberRole::Developer))
                .map(|member| member.id)
                .collect();
            Ok(settings.owner_ids.contains(&id))
        } else {
            settings.owner_id = Some(app.owner.id);
            Ok(app.owner.id == id)
        }
    }

    /// Changes the command prefix.
    pub fn set_command_prefix<M>(&self, command_prefix: impl IntoPrefix<M>) {
        *self.inner.prefix.write() = command_prefix.into_prefix();
    }

    /// The prefixes that count for a message.
    pub async fn get_prefix(&self, message: &Message) -> Result<Vec<String>> {
        let prefix = self.inner.prefix.read().clone();
        match prefix.0 {
            PrefixKind::Static(list) => Ok(list),
            PrefixKind::Dynamic { function, .. } => function(self.clone(), message.clone()).await,
        }
    }

    /// Works out which command a message calls, if any.
    ///
    /// The result has no [`command`](Context::command) if there is none; see
    /// [`Context::valid`]. Checks have not run yet.
    ///
    /// The interaction of an application command also works, see [`Context::from_interaction`].
    pub async fn get_context<'a>(&self, origin: impl Into<Origin<'a>>) -> Result<Context> {
        let message = match origin.into() {
            Origin::Message(message) => message,
            Origin::Interaction(interaction) => return Context::from_interaction(interaction).await,
        };
        let mut view = StringView::new(message.content.clone());
        if Some(message.author.id) == self.state.self_id() {
            return Ok(Context::new(self, message.clone(), view));
        }
        let prefixes = self.get_prefix(message).await?;
        let Some(prefix) = prefixes.into_iter().find(|prefix| view.skip_string(prefix)) else {
            return Ok(Context::new(self, message.clone(), view));
        };
        if self.inner.settings.read().strip_after_prefix {
            view.skip_ws();
        }
        let invoker = view.get_word();
        let command = self.inner.table.get(&invoker);
        let ctx = Context::new(self, message.clone(), view);
        ctx.set_invocation(prefix, invoker, command);
        Ok(ctx)
    }

    /// Runs the command of a context. Errors of the command go to the error handlers; the result only
    /// has errors that happened in those.
    pub async fn invoke(&self, ctx: &Context) -> Result<()> {
        if let Some(command) = ctx.command() {
            self.state.dispatch::<events::Command>(ctx.clone());
            let result = async {
                if !self.can_run(ctx, true).await? {
                    let text = "The global check once functions failed.".to_owned();
                    return Err(CommandError::from(CheckFailure::Message(text)).into());
                }
                command.invoke(ctx).await
            }
            .await;
            match result {
                Ok(()) => self.state.dispatch::<events::CommandCompletion>(ctx.clone()),
                // A group has made its subcommand the current command.
                Err(Error::CommandError(error)) => {
                    ctx.command().unwrap_or(command).dispatch_error(ctx, *error).await?;
                }
                Err(error) => return Err(error),
            }
        } else if let Some(name) = ctx.invoked_with().filter(|name| !name.is_empty()) {
            let error = CommandError::CommandNotFound(format!("Command \"{name}\" is not found"));
            self.dispatch_command_error(ctx, error);
        }
        Ok(())
    }

    /// Runs the command that a message calls, if any. Messages from bots are ignored.
    ///
    /// The default `on_message` does this. If you write your own, call this from it.
    pub async fn process_commands(&self, message: &Message) -> Result<()> {
        if message.author.bot {
            return Ok(());
        }
        let ctx = self.get_context(message).await?;
        self.invoke(&ctx).await
    }

    /// Dispatches `on_command_error`. Unless there is a handler, the error is logged.
    pub(crate) fn dispatch_command_error(&self, ctx: &Context, error: CommandError) {
        self.state.dispatch::<events::CommandError>((ctx.clone(), error));
    }

    /// Adds a check that every command must pass. With `call_once`, it runs once per message instead of
    /// again for each subcommand.
    ///
    /// The attributes `#[bot::check]` and `#[bot::check_once]` do the same.
    pub fn add_check<M>(&self, func: impl IntoCheck<M>, call_once: bool) {
        let checks = if call_once { &self.inner.check_once } else { &self.inner.checks };
        checks.write().push(func.into_check());
    }

    /// Removes a check that was added with [`add_check`](Self::add_check).
    pub fn remove_check(&self, func: &Check, call_once: bool) {
        let checks = if call_once { &self.inner.check_once } else { &self.inner.checks };
        checks.write().retain(|check| check != func);
    }

    /// Runs the checks for every command: those of the bot, and `bot_check` or, with `call_once`,
    /// `bot_check_once` of the cogs.
    pub async fn can_run(&self, ctx: &Context, call_once: bool) -> Result<bool> {
        let (checks, kind) = if call_once {
            (&self.inner.check_once, CheckKind::BotOnce)
        } else {
            (&self.inner.checks, CheckKind::Bot)
        };
        let checks = checks.read().clone();
        for check in checks {
            if !check.predicate(ctx).await? {
                return Ok(false);
            }
        }
        for cog in self.cogs() {
            if !cog.run_check(ctx.clone(), kind).await? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Sets a function that runs before every command, once its arguments were converted and its checks
    /// passed. The attribute `#[bot::before_invoke]` does the same.
    pub fn before_invoke<Fut>(&self, coro: impl Fn(Context) -> Fut + Send + Sync + 'static)
    where
        Fut: Future<Output = Result<()>> + Send + 'static,
    {
        *self.inner.before_invoke.write() = Some(Arc::new(move |ctx| Box::pin(coro(ctx))));
    }

    /// Sets a function that runs after every command, whether it failed or not. The attribute
    /// `#[bot::after_invoke]` does the same.
    pub fn after_invoke<Fut>(&self, coro: impl Fn(Context) -> Fut + Send + Sync + 'static)
    where
        Fut: Future<Output = Result<()>> + Send + 'static,
    {
        *self.inner.after_invoke.write() = Some(Arc::new(move |ctx| Box::pin(coro(ctx))));
    }

    pub(crate) async fn call_hook(
        &self,
        ctx: &Context,
        hook: impl FnOnce(&BotInner) -> &RwLock<Option<Hook>>,
    ) -> Result<()> {
        let hook = hook(&self.inner).read().clone();
        match hook {
            Some(hook) => hook(ctx.clone()).await,
            None => Ok(()),
        }
    }

    /// Adds a function that is called for an event. Unlike with `#[bot::event]`, there can be several,
    /// and they do not replace `on_message`.
    ///
    /// ```
    /// # use discord::prelude::*;
    /// # fn example(bot: Bot) {
    /// let id = bot.add_listener(
    ///     |_bot, message| async move { println!("{}", message.content) },
    ///     events::Message,
    /// );
    /// bot.remove_listener(id);
    /// # }
    /// ```
    ///
    /// The function gets the bot and the event's arguments; several arguments come as a tuple.
    pub fn add_listener<E, F, Fut>(&self, func: F, name: E) -> ListenerId
    where
        E: Event,
        F: Fn(Bot, E::Args) -> Fut + Send + Sync + 'static,
        Fut: Future<Output: IntoHandlerResult> + Send + 'static,
    {
        let _ = name;
        let handler = registry::event_handler::<E, _>(move |client, args| {
            let result = Bot::from_client(&client).map(|bot| func(bot, args));
            async move { result?.await.into_handler_result() }
        });
        let id = self.state.dispatcher.add_listener(E::NAME, handler);
        self.inner.listeners.lock().push((id, type_name::<F>()));
        id
    }

    /// Removes a listener that was added with [`add_listener`](Self::add_listener).
    pub fn remove_listener(&self, id: ListenerId) {
        self.state.dispatcher.remove_listener(id);
        self.inner.listeners.lock().retain(|(other, _)| *other != id);
    }

    /// Adds a cog: calls its `cog_load`, then adds its commands and listeners.
    ///
    /// Fails if there is a cog or a command with the same name, or if `cog_load` does. Then nothing of
    /// the cog is left in the bot.
    pub fn add_cog(&self, cog: impl Cog) -> AddCog {
        AddCog::new(self.clone(), AnyCog::new(cog))
    }

    /// The cog with this name.
    pub fn get_cog(&self, name: &str) -> Option<AnyCog> {
        self.inner.cogs.read().get(name).cloned()
    }

    /// Removes a cog with its commands and listeners, and calls its `cog_unload`.
    pub async fn remove_cog(&self, name: &str) -> Option<AnyCog> {
        let cog = self.inner.cogs.write().remove(name)?;
        if let Some(help) = self.get_help_command().filter(|help| help.cog().as_ref() == Some(&cog)) {
            help.set_cog(None);
        }
        cog.eject(self).await;
        Some(cog)
    }

    /// All cogs, sorted by name.
    pub fn cogs(&self) -> Vec<AnyCog> {
        self.inner.cogs.read().values().cloned().collect()
    }

    /// Loads an extension: a module with a function marked with `#[commands::setup]`, which adds
    /// commands and cogs to the bot.
    ///
    /// The name is the path of the module inside your crate, with dots:
    ///
    /// ```
    /// mod cogs {
    ///     pub mod music {
    ///         use discord::prelude::*;
    ///
    ///         #[commands::setup]
    ///         async fn setup(bot: Bot) {
    ///             // bot.add_cog(Music::new()).await?;
    ///         }
    ///     }
    /// }
    ///
    /// # async fn example(bot: discord::ext::commands::Bot) -> discord::Result<()> {
    /// bot.load_extension("cogs.music").await?;
    /// # Ok(()) }
    /// ```
    ///
    /// Unlike in discord.py, the extension must be compiled into the program: Rust cannot load new code
    /// while it runs. Functions with `#[bot::command]` and `#[bot::event]` belong to the bot from the
    /// start wherever they are, so an extension should use `#[commands::command]` and cogs instead.
    ///
    /// The error is an [`ExtensionError`].
    pub async fn load_extension(&self, name: &str) -> Result<()> {
        let name = name.to_owned();
        if self.inner.extensions.read().contains_key(&name) {
            return Err(ExtensionError::ExtensionAlreadyLoaded { name }.into());
        }
        let Some(extension) = registry::extension(&name) else {
            return Err(ExtensionError::ExtensionNotFound { name }.into());
        };
        let Some(setup) = extension.setup else {
            return Err(ExtensionError::NoEntryPointError { name }.into());
        };
        if let Err(error) = events::guarded(setup(self, &())).await {
            self.remove_module_references(extension.module).await;
            self.call_module_finalizers(extension.module, &name).await;
            return Err(ExtensionError::ExtensionFailed { name, original: Arc::new(error) }.into());
        }
        self.inner.extensions.write().insert(name, extension.module);
        Ok(())
    }

    /// Unloads an extension: removes every command, listener and cog that came from its module, then
    /// runs its `#[commands::teardown]` function, if it has one. Errors of that function are ignored.
    pub async fn unload_extension(&self, name: &str) -> Result<()> {
        let module = self.inner.extensions.read().get(name).copied();
        let Some(module) = module else {
            return Err(ExtensionError::ExtensionNotLoaded { name: name.to_owned() }.into());
        };
        self.remove_module_references(module).await;
        self.call_module_finalizers(module, name).await;
        Ok(())
    }

    /// Unloads an extension and loads it again. If it cannot be loaded, the old state is restored and
    /// the error returned.
    ///
    /// This starts the extension afresh, but always with the code that was compiled in.
    pub async fn reload_extension(&self, name: &str) -> Result<()> {
        let module = self.inner.extensions.read().get(name).copied();
        let Some(module) = module else {
            return Err(ExtensionError::ExtensionNotLoaded { name: name.to_owned() }.into());
        };
        self.remove_module_references(module).await;
        self.call_module_finalizers(module, name).await;
        let result = self.load_extension(name).await;
        if result.is_err() {
            if let Some(setup) = registry::extension(name).and_then(|extension| extension.setup) {
                events::guarded(setup(self, &())).await?;
            }
            self.inner.extensions.write().insert(name.to_owned(), module);
        }
        result
    }

    /// The command tree, which holds the application commands of the bot.
    ///
    /// ```
    /// # use discord::prelude::*;
    /// # async fn example(bot: Bot) -> discord::Result<()> {
    /// let synced = bot.tree().sync().await?;
    /// println!("Synced {} commands", synced.len());
    /// # Ok(()) }
    /// ```
    pub fn tree(&self) -> CommandTree {
        CommandTree { state: self.state.clone(), inner: self.state.tree.get_or_init(TreeInner::new).clone() }
    }

    /// The names of the loaded extensions.
    pub fn extensions(&self) -> Vec<String> {
        self.inner.extensions.read().keys().cloned().collect()
    }

    async fn remove_module_references(&self, module: &str) {
        for cog in self.cogs() {
            if is_submodule(module, cog.type_name()) {
                self.remove_cog(&cog.qualified_name()).await;
            }
        }
        for command in self.commands() {
            if is_submodule(module, command.module()) {
                if let Some(group) = command.as_group() {
                    group.recursively_remove_all_commands();
                }
                self.remove_command(&command.name());
            }
        }
        self.tree().inner.remove_module(module);
        self.inner.listeners.lock().retain(|(id, path)| {
            let remove = is_submodule(module, path);
            if remove {
                self.state.dispatcher.remove_listener(*id);
            }
            !remove
        });
    }

    async fn call_module_finalizers(&self, module: &str, name: &str) {
        self.inner.extensions.write().remove(name);
        if let Some(teardown) = registry::extension(name).and_then(|extension| extension.teardown)
            && let Err(error) = events::guarded(teardown(self, &())).await
        {
            // discord.py says nothing at all here.
            log::debug!("The teardown function of {module} failed: {error}");
        }
    }

    /// Removes extensions and cogs, so that their clean-up code runs before the connection closes.
    pub(crate) async fn unload_everything(&self) {
        for name in self.extensions() {
            // It fails only if something else unloaded the extension in the meantime.
            let _ = self.unload_extension(&name).await;
        }
        for cog in self.cogs() {
            self.remove_cog(&cog.qualified_name()).await;
        }
    }
}

/// A [`Bot`] that splits its guilds over several connections, like
/// [`AutoShardedClient`](crate::AutoShardedClient).
#[derive(Clone, Debug)]
pub struct AutoShardedBot {
    bot: Bot,
}

impl Deref for AutoShardedBot {
    type Target = Bot;
    fn deref(&self) -> &Bot {
        &self.bot
    }
}

crate::client::client_options!(AutoShardedBot);
bot_options!(AutoShardedBot);
crate::shard::sharded_methods!(AutoShardedBot);

impl AutoShardedBot {
    /// Creates a bot. Everything marked with `#[bot::command]`, `#[bot::event]` and so on is added
    /// to it.
    pub fn new<M>(command_prefix: impl IntoPrefix<M>, intents: Intents) -> Self {
        let bot = Bot::new(command_prefix, intents);
        bot.state.shards.make_auto();
        Self { bot }
    }

    /// Creates a bot without adding anything to it, for programs that run several different bots.
    pub fn empty<M>(command_prefix: impl IntoPrefix<M>, intents: Intents) -> Self {
        let bot = Bot::empty(command_prefix, intents);
        bot.state.shards.make_auto();
        Self { bot }
    }
}

impl FromClient for AutoShardedBot {
    fn from_client(client: &Client) -> Result<Self> {
        if !client.state.shards.is_auto() {
            return Err(Error::type_("this client is not a `commands::AutoShardedBot`"));
        }
        Ok(Self { bot: Bot::from_client(client)? })
    }
}

fn default_on_message() -> events::Handler {
    Arc::new(|client, args| {
        let message = args.downcast_ref::<Message>().cloned();
        let bot = Bot::from_client(client);
        Box::pin(async move {
            if let Some(message) = message {
                bot?.process_commands(&message).await?;
            }
            Ok(())
        })
    })
}

fn default_on_command_error() -> events::Handler {
    Arc::new(|client, args| {
        if let Some((ctx, error)) = args.downcast_ref::<(Context, CommandError)>()
            && !client.state.dispatcher.has_listeners("command_error")
        {
            let command = ctx.command();
            let handled = command.as_ref().is_some_and(|command| {
                command.has_error_handler() || command.cog().is_some_and(|cog| cog.has_error_handler())
            });
            if !handled {
                let name = command.map_or_else(|| "None".to_owned(), |command| command.to_string());
                log::error!("Ignoring exception in command {name}: {error}");
            }
        }
        Box::pin(async { Ok(()) })
    })
}

/// What a [`Context`] can be made from: a message or an interaction.
#[derive(Clone, Copy, Debug)]
pub enum Origin<'a> {
    /// A message that may call a prefix command.
    Message(&'a Message),
    /// The use of an application command.
    Interaction(&'a crate::Interaction),
}

impl<'a> From<&'a Message> for Origin<'a> {
    fn from(message: &'a Message) -> Self {
        Self::Message(message)
    }
}

impl<'a> From<&'a crate::Interaction> for Origin<'a> {
    fn from(interaction: &'a crate::Interaction) -> Self {
        Self::Interaction(interaction)
    }
}

impl FromClient for Bot {
    fn from_client(client: &Client) -> Result<Self> {
        let inner =
            client.state.bot.get().ok_or_else(|| Error::type_("this client is not a `commands::Bot`"))?;
        Ok(Self { client: client.clone(), inner: inner.clone() })
    }
}

impl fmt::Debug for Bot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Bot").field("client", &self.client).finish_non_exhaustive()
    }
}
