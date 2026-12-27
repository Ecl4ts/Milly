//! The command tree: every application command of a bot, and what runs them.

use std::any::TypeId;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use serde_json::Value;

use super::commands::{AnyCommand, AppErrorHandler, Command, ContextMenu, Group};
use super::errors::AppCommandError;
use super::models::{AppCommand, AppCommandData};
use super::namespace::Namespace;
use super::translator::{AnyTranslator, Translator};
use super::{Check, IntoCheck};
use crate::abc::Snowflake;
use crate::enums::{AppCommandOptionType, AppCommandType, InteractionType};
use crate::errors::{Error, Result};
use crate::events::{self, guarded};
use crate::flags::{AppCommandContext, AppInstallationType};
use crate::interactions::{InteractionData, OptionData};
use crate::internal::RwLock;
use crate::registry::{FnItem, IntoHandlerResult};
use crate::state::State;
use crate::utils::IntoNullableId;
use crate::{Client, Guild, Interaction};

const MAX_COMMANDS: usize = 100;
const MAX_CONTEXT_MENUS: usize = 5;

/// Commands by where they are registered: a guild, or `None` for everywhere.
type Commands = BTreeMap<Option<u64>, BTreeMap<String, AnyCommand>>;
/// The same for context menus, whose names only have to differ within a type.
type ContextMenus = BTreeMap<(Option<u64>, u8, String), ContextMenu>;

struct Settings {
    fallback_to_global: bool,
    allowed_contexts: Option<AppCommandContext>,
    allowed_installs: Option<AppInstallationType>,
}

pub(crate) struct TreeInner {
    settings: RwLock<Settings>,
    commands: RwLock<Commands>,
    context_menus: RwLock<ContextMenus>,
    translator: RwLock<Option<AnyTranslator>>,
    on_error: RwLock<Option<AppErrorHandler>>,
    interaction_check: RwLock<Option<Check>>,
}

/// Holds the application commands of a bot, sends them to Discord and runs them.
///
/// A [`Bot`](crate::ext::commands::Bot) has one already: [`Bot::tree`](crate::ext::commands::Bot::tree). A
/// plain [`Client`] gets one with [`CommandTree::new`].
///
/// Nothing appears in Discord until the tree has been [synced](Self::sync):
///
/// ```
/// use discord::prelude::*;
///
/// #[bot::event]
/// async fn setup_hook(bot: Bot) {
///     bot.tree().sync().await?;
/// }
/// ```
#[derive(Clone)]
pub struct CommandTree {
    pub(crate) state: State,
    pub(crate) inner: Arc<TreeInner>,
}

impl PartialEq for CommandTree {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }
}

impl Eq for CommandTree {}

impl fmt::Debug for CommandTree {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CommandTree").field("commands", &*self.inner.commands.read()).finish_non_exhaustive()
    }
}

/// What [`CommandTree::add_command`] accepts: a [`Command`], [`Group`] or [`ContextMenu`], a function with
/// `#[app_commands::command]` or `#[app_commands::context_menu]`, or a type with `#[app_commands::group]`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not an application command",
    note = "write `#[app_commands::command]` above the function"
)]
pub trait IntoAppCommand<Marker> {
    #[doc(hidden)]
    fn into_app_command(self) -> Result<AnyCommand>;
}

macro_rules! into_app_command {
    ($($type:ty),*) => { $(
        impl IntoAppCommand<()> for $type {
            fn into_app_command(self) -> Result<AnyCommand> {
                Ok(self.into())
            }
        }
    )* };
}
into_app_command!(AnyCommand, Command, &Command, Group, &Group, ContextMenu, &ContextMenu);

impl IntoAppCommand<()> for &AnyCommand {
    fn into_app_command(self) -> Result<AnyCommand> {
        Ok(self.clone())
    }
}

impl<F: FnItem<M>, M> IntoAppCommand<(M,)> for F {
    fn into_app_command(self) -> Result<AnyCommand> {
        crate::registry::app_command_for(TypeId::of::<F>()).unwrap_or_else(|| {
            let name = std::any::type_name::<F>();
            Err(Error::type_(format!("{name} has no #[app_commands::command] attribute")))
        })
    }
}

/// What [`CommandTree::set_translator`] accepts: a [`Translator`], or `None`.
pub trait IntoTranslator {
    #[doc(hidden)]
    fn into_translator(self) -> Option<AnyTranslator>;
}

impl<T: Translator> IntoTranslator for T {
    fn into_translator(self) -> Option<AnyTranslator> {
        Some(AnyTranslator::new(self))
    }
}

impl IntoTranslator for Option<AnyTranslator> {
    fn into_translator(self) -> Option<AnyTranslator> {
        self
    }
}

/// `None` is a slash command, like a missing `type` in Discord's payloads.
fn is_menu(type_: Option<AppCommandType>) -> bool {
    matches!(type_, Some(AppCommandType::User | AppCommandType::Message))
}

fn menu_type(type_: AppCommandType) -> u8 {
    type_.value() as u8
}

impl TreeInner {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            settings: RwLock::new(Settings {
                fallback_to_global: true,
                allowed_contexts: None,
                allowed_installs: None,
            }),
            commands: RwLock::default(),
            context_menus: RwLock::default(),
            translator: RwLock::default(),
            on_error: RwLock::default(),
            interaction_check: RwLock::default(),
        })
    }

    /// Adds a command in all of `guilds`, or in none of them if one refuses it.
    fn insert(&self, command: AnyCommand, guilds: &[Option<u64>], override_: bool) -> Result<()> {
        if let AnyCommand::ContextMenu(menu) = command {
            return self.insert_menu(menu, guilds, override_);
        }
        let command = command.root_parent().map_or(command, AnyCommand::Group);
        if let AnyCommand::Group(group) = &command
            && let Some(mistake) = group.mistake()
        {
            return Err(match &*mistake {
                Error::ValueError(text) => Error::value(text.clone()),
                Error::TypeError(text) => Error::type_(text.clone()),
                other => Error::msg(other),
            });
        }
        let name = command.name();
        let mut commands = self.commands.write();
        for &guild_id in guilds {
            let there = commands.get(&guild_id);
            let found = there.is_some_and(|commands| commands.contains_key(&name));
            if found && !override_ {
                return Err(AppCommandError::CommandAlreadyRegistered { name, guild_id }.into());
            }
            if there.map_or(0, BTreeMap::len) + usize::from(!found) > MAX_COMMANDS {
                return Err(limit(guild_id, MAX_COMMANDS, AppCommandType::ChatInput));
            }
        }
        for &guild_id in guilds {
            commands.entry(guild_id).or_default().insert(name.clone(), command.clone());
        }
        Ok(())
    }

    fn insert_menu(&self, menu: ContextMenu, guilds: &[Option<u64>], override_: bool) -> Result<()> {
        let (name, type_) = (menu.name(), menu.type_());
        let mut menus = self.context_menus.write();
        for &guild_id in guilds {
            let found = menus.contains_key(&(guild_id, menu_type(type_), name.clone()));
            if found && !override_ {
                return Err(AppCommandError::CommandAlreadyRegistered { name, guild_id }.into());
            }
            let count = menus.keys().filter(|(g, t, _)| *g == guild_id && *t == menu_type(type_)).count();
            if count + usize::from(!found) > MAX_CONTEXT_MENUS {
                return Err(limit(guild_id, MAX_CONTEXT_MENUS, type_));
            }
        }
        for &guild_id in guilds {
            menus.insert((guild_id, menu_type(type_), name.clone()), menu.clone());
        }
        Ok(())
    }

    fn remove(&self, name: &str, guild_id: Option<u64>, type_: Option<AppCommandType>) -> Option<AnyCommand> {
        match type_.filter(|_| is_menu(type_)) {
            Some(type_) => {
                let key = (guild_id, menu_type(type_), name.to_owned());
                self.context_menus.write().remove(&key).map(Into::into)
            }
            None => self.commands.write().get_mut(&guild_id)?.remove(name),
        }
    }

    fn get(&self, name: &str, guild_id: Option<u64>, type_: Option<AppCommandType>) -> Option<AnyCommand> {
        match type_.filter(|_| is_menu(type_)) {
            Some(type_) => {
                let key = (guild_id, menu_type(type_), name.to_owned());
                self.context_menus.read().get(&key).map(Into::into)
            }
            None => self.commands.read().get(&guild_id)?.get(name).cloned(),
        }
    }

    fn list(&self, guild_id: Option<u64>, type_: Option<AppCommandType>) -> Vec<AnyCommand> {
        let mut found = Vec::new();
        if !is_menu(type_) {
            found.extend(
                self.commands.read().get(&guild_id).into_iter().flat_map(|all| all.values().cloned()),
            );
        }
        if type_ != Some(AppCommandType::ChatInput) {
            let menus = self.context_menus.read();
            let menus = menus.iter().filter(|((guild, kind, _), _)| {
                *guild == guild_id && type_.is_none_or(|type_| *kind == menu_type(type_))
            });
            found.extend(menus.map(|(_, menu)| menu.into()));
        }
        found
    }

    /// Adds a command where it asks to be. Adding a group again does nothing, since each command that has it
    /// as a parent brings it along.
    pub(crate) fn add_registered(&self, command: AnyCommand) -> Result<()> {
        let guilds = targets(&command, None, None);
        if let AnyCommand::Group(_) = &command
            && guilds.iter().all(|&guild| self.get(&command.name(), guild, None).as_ref() == Some(&command))
        {
            return Ok(());
        }
        self.insert(command, &guilds, false)
    }

    /// Removes exactly this command, wherever it is.
    pub(crate) fn remove_exact(&self, command: &AnyCommand) {
        self.retain(|other| other != command);
    }

    /// Removes the commands of an extension that is being unloaded.
    pub(crate) fn remove_module(&self, module: &str) {
        self.retain(|command| !crate::ext::commands::bot::is_submodule(module, command.module()));
    }

    fn retain(&self, keep: impl Fn(&AnyCommand) -> bool) {
        for commands in self.commands.write().values_mut() {
            commands.retain(|_, command| keep(command));
        }
        self.context_menus.write().retain(|_, menu| keep(&AnyCommand::ContextMenu(menu.clone())));
    }
}

fn limit(guild_id: Option<u64>, limit: usize, type_: AppCommandType) -> Error {
    AppCommandError::CommandLimitReached { guild_id, limit, type_ }.into()
}

/// Where a command goes: the guilds given, else the ones it names itself, else everywhere.
fn targets(command: &AnyCommand, guild: Option<u64>, guilds: Option<Vec<u64>>) -> Vec<Option<u64>> {
    let guilds = guild.map(|id| vec![id]).or(guilds).or_else(|| command.guild_ids()).unwrap_or_default();
    if guilds.is_empty() { vec![None] } else { guilds.into_iter().map(Some).collect() }
}

impl CommandTree {
    /// Makes the tree of a client. A client can only have one, and a [`Bot`](crate::ext::commands::Bot)
    /// already has it.
    pub fn new(client: &Client) -> Result<Self> {
        let inner = TreeInner::new();
        match client.state.tree.set(inner.clone()) {
            Ok(()) => Ok(Self { state: client.state.clone(), inner }),
            Err(_) => Err(Error::client("This client already has an associated command tree.")),
        }
    }

    /// The tree of a client, if it has one.
    pub(crate) fn of(state: &State) -> Option<Self> {
        Some(Self { state: state.clone(), inner: state.tree.get()?.clone() })
    }

    /// Whether a command that is not found in a guild is looked for among the global ones. On by default.
    pub fn fallback_to_global(self, fallback: bool) -> Self {
        self.inner.settings.write().fallback_to_global = fallback;
        self
    }

    /// Where commands can be used, unless they say so themselves.
    pub fn allowed_contexts(&self) -> Option<AppCommandContext> {
        self.inner.settings.read().allowed_contexts
    }

    /// Sets [`allowed_contexts`](Self::allowed_contexts).
    pub fn set_allowed_contexts(&self, contexts: impl Into<Option<AppCommandContext>>) {
        self.inner.settings.write().allowed_contexts = contexts.into();
    }

    /// What the bot has to be installed to for its commands to be usable, unless they say so themselves.
    pub fn allowed_installs(&self) -> Option<AppInstallationType> {
        self.inner.settings.read().allowed_installs
    }

    /// Sets [`allowed_installs`](Self::allowed_installs).
    pub fn set_allowed_installs(&self, installs: impl Into<Option<AppInstallationType>>) {
        self.inner.settings.write().allowed_installs = installs.into();
    }

    /// The client the tree belongs to.
    pub fn client(&self) -> Client {
        self.state.client()
    }

    /// Fetches one command of the bot from Discord.
    pub fn fetch_command(&self, command_id: u64) -> FetchCommand {
        FetchCommand::new(self.state.clone(), command_id)
    }

    /// Fetches the commands that Discord currently has for the bot: the global ones, or those of a guild.
    pub fn fetch_commands(&self) -> FetchCommands {
        FetchCommands::new(self.state.clone())
    }

    /// Copies all global commands to a guild. Useful while developing, because syncing to a guild is
    /// something that only that guild sees.
    ///
    /// A command that the guild already has under that name is replaced. Fails with
    /// [`AppCommandError::CommandLimitReached`] and changes nothing if there would be too many.
    pub fn copy_global_to(&self, guild: impl Snowflake) -> Result<()> {
        let guild_id = Some(guild.id());
        let mut commands = self.inner.commands.write();
        let mut menus = self.inner.context_menus.write();

        let mut mapping = commands.get(&guild_id).cloned().unwrap_or_default();
        mapping.extend(commands.get(&None).cloned().unwrap_or_default());
        if mapping.len() > MAX_COMMANDS {
            return Err(limit(guild_id, MAX_COMMANDS, AppCommandType::ChatInput));
        }
        let mut copied = menus.clone();
        copied.extend(
            menus
                .iter()
                .filter(|((guild, ..), _)| guild.is_none())
                .map(|((_, type_, name), menu)| ((guild_id, *type_, name.clone()), menu.clone())),
        );
        for type_ in [AppCommandType::User, AppCommandType::Message] {
            let count = copied.keys().filter(|(g, t, _)| *g == guild_id && *t == menu_type(type_)).count();
            if count > MAX_CONTEXT_MENUS {
                return Err(limit(guild_id, MAX_CONTEXT_MENUS, type_));
            }
        }
        commands.insert(guild_id, mapping);
        *menus = copied;
        Ok(())
    }

    /// Adds a command, group or context menu. Await it to do so.
    ///
    /// Without [`guild`](AddCommand::guild) or [`guilds`](AddCommand::guilds) it goes to the guilds that the
    /// command itself names, and otherwise everywhere. For a command in a group, the whole group is added.
    ///
    /// ```
    /// use discord::prelude::*;
    ///
    /// /// Answers with pong.
    /// #[app_commands::command]
    /// async fn ping(interaction: Interaction) {
    ///     interaction.response.send_message("Pong!").await?;
    /// }
    ///
    /// # async fn example(bot: Bot) -> discord::Result<()> {
    /// bot.tree().add_command(ping).guild(1234).await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn add_command<M>(&self, command: impl IntoAppCommand<M>) -> AddCommand {
        AddCommand::new(self.inner.clone(), command.into_app_command())
    }

    /// Removes the command with a name. Awaiting it gives the command, if there was one.
    pub fn remove_command(&self, command: impl Into<String>) -> RemoveCommand {
        RemoveCommand::new(self.inner.clone(), command.into())
    }

    /// Removes all commands of a guild, or with `None` all global ones. Await it to do so.
    pub fn clear_commands(&self, guild: impl IntoNullableId<Guild>) -> ClearCommands {
        ClearCommands::new(self.inner.clone(), guild.into_nullable_id())
    }

    /// The command with a name. Give the [`type_`](GetCommand::type_) for a context menu.
    pub fn get_command(&self, command: impl Into<String>) -> GetCommand {
        GetCommand::new(self.inner.clone(), command.into())
    }

    /// The commands and groups at the top level: the global ones, or those of a guild. Slash commands come
    /// before context menus.
    pub fn get_commands(&self) -> GetCommands {
        GetCommands::new(self.inner.clone())
    }

    /// Like [`get_commands`](Self::get_commands), followed by everything inside the groups.
    pub fn walk_commands(&self) -> WalkCommands {
        WalkCommands::new(self.inner.clone())
    }

    /// Sets what happens with errors in any command, after the handlers of the command itself. The usual way
    /// is `#[bot::tree::error]`.
    ///
    /// Without a handler, errors that no command handles are logged.
    pub fn error<F, Fut>(&self, handler: F)
    where
        F: Fn(Interaction, AppCommandError) -> Fut + Send + Sync + 'static,
        Fut: Future + Send + 'static,
        Fut::Output: IntoHandlerResult,
    {
        self.set_error_handler(Arc::new(move |interaction, error| {
            let run = handler(interaction, error);
            Box::pin(async move { run.await.into_handler_result() })
        }));
    }

    pub(crate) fn set_error_handler(&self, handler: AppErrorHandler) {
        *self.inner.on_error.write() = Some(handler);
    }

    /// Sets a check that decides for every command whether it may run. When it says no, nothing else
    /// happens: no error is raised.
    pub fn set_interaction_check<M>(&self, check: impl IntoCheck<M>) {
        *self.inner.interaction_check.write() = Some(check.into_check());
    }

    /// Runs the check set with [`set_interaction_check`](Self::set_interaction_check).
    pub async fn interaction_check(&self, interaction: &Interaction) -> Result<bool> {
        let check = self.inner.interaction_check.read().clone();
        match check {
            Some(check) => guarded(async move { check.predicate(interaction).await }).await,
            None => Ok(true),
        }
    }

    /// What translates the names and descriptions of commands.
    pub fn translator(&self) -> Option<AnyTranslator> {
        self.inner.translator.read().clone()
    }

    /// Sets what translates the names and descriptions of commands. `None` removes it.
    ///
    /// The old translator is unloaded first, and nothing changes if the new one fails to load.
    pub async fn set_translator(&self, translator: impl IntoTranslator) -> Result<()> {
        let translator = translator.into_translator();
        let old = self.translator();
        if let Some(old) = old {
            old.unload().await?;
        }
        if let Some(new) = &translator {
            new.load().await?;
        }
        *self.inner.translator.write() = translator;
        Ok(())
    }

    /// Sends the commands to Discord and gives the result.
    ///
    /// This replaces everything that Discord had: the global commands, or those of the given
    /// [`guild`](SyncCommands::guild). It is needed whenever a command is added, removed or changes in a way users can
    /// see. Discord limits how often it can be done, so do not sync on every start.
    ///
    /// Fails with [`AppCommandError::CommandSyncFailure`] if Discord does not accept a command.
    pub fn sync(&self) -> SyncCommands {
        SyncCommands::new(self.clone())
    }

    // Running commands

    /// Finds the command that an interaction is for, with the options that belong to it.
    fn find<'a>(&self, data: &'a InteractionData) -> Result<(AnyCommand, &'a [OptionData]), AppCommandError> {
        let mut name = data.name.clone().unwrap_or_default();
        let type_ = data.command_type.unwrap_or_default();
        let get = |guild_id| self.inner.get(&name, guild_id, Some(type_));
        let in_guild = data.guild_id.and_then(|id| get(Some(id)));
        let global = || {
            let look = data.guild_id.is_none() || self.inner.settings.read().fallback_to_global;
            if look { get(None) } else { None }
        };
        let mut parents = Vec::new();
        let Some(mut command) = in_guild.or_else(global) else {
            return Err(AppCommandError::CommandNotFound { name, parents, type_ });
        };
        let mut options = &data.options[..];
        let nested = |option: &&OptionData| {
            matches!(option.kind, AppCommandOptionType::Subcommand | AppCommandOptionType::SubcommandGroup)
        };
        while let Some(option) = options.iter().find(nested) {
            parents.push(std::mem::replace(&mut name, option.name.clone()));
            let child = command.as_group().and_then(|group| group.get_command(&name));
            command = child.ok_or_else(|| AppCommandError::CommandNotFound {
                name: name.clone(),
                parents: parents.clone(),
                type_,
            })?;
            options = &option.options;
        }
        Ok((command, options))
    }

    /// The command of an interaction, for [`Interaction::command`].
    pub(crate) fn command_of(&self, data: &InteractionData) -> Option<AnyCommand> {
        self.find(data).ok().map(|(command, _)| command)
    }

    /// Runs the command of an interaction in a task of its own.
    pub(crate) fn handle(self, interaction: Interaction) {
        tokio::spawn(async move {
            if let Err(error) = self.call(&interaction).await {
                self.dispatch_error(&interaction, error).await;
            }
        });
    }

    async fn call(&self, interaction: &Interaction) -> Result<(), AppCommandError> {
        match self.interaction_check(interaction).await {
            Ok(true) => {}
            Ok(false) => {
                interaction.set_command_failed();
                return Ok(());
            }
            Err(Error::AppCommandError(error)) => return Err(*error),
            Err(error) => {
                interaction.set_command_failed();
                log::error!("Ignoring exception in the interaction check of the command tree: {error:?}");
                return Ok(());
            }
        }
        let Some(data) = &interaction.data else { return Ok(()) };
        let (command, options) = self.find(data)?;
        let namespace = Namespace::new(interaction, data, options);
        interaction.set_command(command.clone(), namespace.clone());

        if interaction.type_ == InteractionType::Autocomplete {
            return self.autocomplete(interaction, &command, options).await;
        }
        let result = match &command {
            AnyCommand::Command(command) => command.invoke(interaction, &namespace).await,
            AnyCommand::ContextMenu(menu) => menu.invoke(interaction, data).await,
            AnyCommand::Group(_) => {
                return Err(AppCommandError::CommandSignatureMismatch { command: command.clone() });
            }
        };
        match result {
            Ok(()) if !interaction.command_failed() => {
                self.state.dispatch::<events::AppCommandCompletion>((interaction.clone(), command));
            }
            Ok(()) => {}
            Err(error) => self.dispatch_error(interaction, error).await,
        }
        Ok(())
    }

    async fn autocomplete(
        &self,
        interaction: &Interaction,
        command: &AnyCommand,
        options: &[OptionData],
    ) -> Result<(), AppCommandError> {
        let AnyCommand::Command(command) = command else {
            return Err(AppCommandError::CommandSignatureMismatch { command: command.clone() });
        };
        let focused = options.iter().find(|option| option.focused).ok_or_else(|| {
            let text = "This should not happen, but there is no focused element. This is a Discord bug.";
            AppCommandError::Message(text.into())
        })?;
        let current = match &focused.value {
            Some(Value::String(text)) => text.clone(),
            Some(value) => value.to_string(),
            None => String::new(),
        };
        if let Err(error) = command.invoke_autocomplete(interaction, &focused.name, current).await {
            let guild = interaction.guild_id.map_or_else(|| "None".into(), |id| id.to_string());
            let (name, user) = (command.name(), interaction.user.id);
            log::error!(
                "Ignoring exception in autocomplete for '{name}' (Guild: {guild}, User: {user}): {error:?}"
            );
        }
        Ok(())
    }

    /// Tells the handlers of the command and then the one of the tree.
    async fn dispatch_error(&self, interaction: &Interaction, error: AppCommandError) {
        interaction.set_command_failed();
        let command = interaction.command();
        let handled = match &command {
            Some(AnyCommand::Command(command)) => command.invoke_error_handlers(interaction, &error).await,
            Some(AnyCommand::ContextMenu(menu)) => menu.invoke_error_handler(interaction, &error).await,
            _ => Ok(()),
        };
        if let Err(error) = handled {
            log::error!("Ignoring exception in an error handler of an application command: {error:?}");
        }
        let handler = self.inner.on_error.read().clone();
        let result = match handler {
            Some(handler) => {
                let run = async { handler(interaction.clone(), error).await };
                guarded(run).await
            }
            None => {
                Self::default_on_error(command.as_ref(), &error);
                Ok(())
            }
        };
        if let Err(error) = result {
            log::error!("Ignoring exception in the error handler of the command tree: {error:?}");
        }
    }

    fn default_on_error(command: Option<&AnyCommand>, error: &AppCommandError) {
        let handled = match command {
            Some(AnyCommand::Command(command)) => command.has_any_error_handlers(),
            Some(AnyCommand::ContextMenu(menu)) => menu.has_error_handler(),
            _ => false,
        };
        match command {
            _ if handled => {}
            Some(command) => log::error!("Ignoring exception in command '{}': {error:?}", command.name()),
            None => log::error!("Ignoring exception in command tree: {error:?}"),
        }
    }
}

builder! {
    /// The request made by [`CommandTree::fetch_command`].
    pub struct FetchCommand => AppCommand {
        [state: State, command_id: u64],
        /// The guild the command is in. Without it the command is a global one.
        guild: [id] u64,
    }
}

impl FetchCommand {
    async fn run(self) -> Result<AppCommand> {
        let application_id = crate::emoji::application_id(&self.state)?;
        let (http, command_id) = (&self.state.http, self.command_id);
        let data: AppCommandData = match self.guild {
            None => {
                http.request(route!(GET "/applications/{application_id}/commands/{command_id}",
                    application_id = application_id, command_id = command_id))
                    .await?
            }
            Some(guild_id) => {
                http.request(route!(
                    GET "/applications/{application_id}/guilds/{guild_id}/commands/{command_id}",
                    application_id = application_id, guild_id = guild_id, command_id = command_id))
                    .await?
            }
        };
        Ok(AppCommand::new(&self.state, data))
    }
}

builder! {
    /// The request made by [`CommandTree::fetch_commands`].
    pub struct FetchCommands => Vec<AppCommand> {
        [state: State],
        /// The guild to list the commands of. Without it the global ones are listed.
        guild: [id] u64,
    }
}

impl FetchCommands {
    async fn run(self) -> Result<Vec<AppCommand>> {
        let application_id = crate::emoji::application_id(&self.state)?;
        let data: Vec<AppCommandData> = match self.guild {
            None => {
                let route =
                    route!(GET "/applications/{application_id}/commands", application_id = application_id);
                self.state.http.request(route).await?
            }
            Some(guild_id) => {
                let route = route!(GET "/applications/{application_id}/guilds/{guild_id}/commands",
                    application_id = application_id, guild_id = guild_id);
                self.state.http.request(route).await?
            }
        };
        Ok(data.into_iter().map(|data| AppCommand::new(&self.state, data)).collect())
    }
}

builder! {
    /// What [`CommandTree::add_command`] gives.
    pub struct AddCommand => () {
        [tree: Arc<TreeInner>, command: Result<AnyCommand>],
        /// Adds the command to this guild only.
        guild: [id] u64,
        /// Adds the command to these guilds only. Cannot be used together with `guild`.
        guilds: [ids] u64,
        /// Whether to replace a command with the same name instead of failing with
        /// [`AppCommandError::CommandAlreadyRegistered`].
        override_: [set] bool,
    }
}

impl AddCommand {
    async fn run(self) -> Result<()> {
        let command = self.command?;
        if self.guild.is_some() && self.guilds.is_some() {
            return Err(Error::type_("cannot mix guild and guilds keyword arguments"));
        }
        let guilds = targets(&command, self.guild, self.guilds);
        self.tree.insert(command, &guilds, self.override_.unwrap_or(false))
    }
}

macro_rules! lookups {
    ($($(#[$doc:meta])* $name:ident($($arg:ident: $arg_type:ty),*) => $output:ty = $method:ident;)*) => { $(
        builder! {
            $(#[$doc])*
            pub struct $name => $output {
                [tree: Arc<TreeInner>, $($arg: $arg_type),*],
                /// The guild to look in. Without it the global commands are meant.
                guild: [id] u64,
                /// The type of command.
                type_: [set] AppCommandType,
            }
        }

        impl $name {
            async fn run(self) -> Result<$output> {
                Ok(self.tree.$method($(&self.$arg,)* self.guild, self.type_))
            }
        }
    )* };
}

lookups! {
    /// What [`CommandTree::remove_command`] gives.
    RemoveCommand(command: String) => Option<AnyCommand> = remove;
    /// What [`CommandTree::get_command`] gives.
    GetCommand(command: String) => Option<AnyCommand> = get;
    /// What [`CommandTree::get_commands`] gives.
    GetCommands() => Vec<AnyCommand> = list;
    /// What [`CommandTree::walk_commands`] gives.
    WalkCommands() => Vec<AnyCommand> = walk;
}

impl TreeInner {
    fn walk(&self, guild_id: Option<u64>, type_: Option<AppCommandType>) -> Vec<AnyCommand> {
        // Unlike `get_commands`, this is about slash commands unless a type is given.
        let mut found = Vec::new();
        for command in self.list(guild_id, Some(type_.unwrap_or_default())) {
            let children = command.as_group().map(Group::walk_commands).unwrap_or_default();
            found.push(command);
            found.extend(children);
        }
        found
    }
}

builder! {
    /// What [`CommandTree::clear_commands`] gives.
    pub struct ClearCommands => () {
        [tree: Arc<TreeInner>, guild: Option<u64>],
        /// Only removes commands of this type.
        type_: [set] AppCommandType,
    }
}

impl ClearCommands {
    async fn run(self) -> Result<()> {
        if !is_menu(self.type_) {
            self.tree.commands.write().remove(&self.guild);
        }
        if self.type_ != Some(AppCommandType::ChatInput) {
            self.tree.context_menus.write().retain(|(guild, type_, _), _| {
                *guild != self.guild || self.type_.is_some_and(|wanted| menu_type(wanted) != *type_)
            });
        }
        Ok(())
    }
}

builder! {
    /// The request made by [`CommandTree::sync`].
    pub struct SyncCommands => Vec<AppCommand> {
        [tree: CommandTree],
        /// The guild to sync the commands of. Without it the global ones are synced.
        guild: [id] u64,
    }
}

impl SyncCommands {
    async fn run(self) -> Result<Vec<AppCommand>> {
        let state = &self.tree.state;
        let application_id = crate::emoji::application_id(state)?;
        let commands = self.tree.inner.list(self.guild, None);
        let translator = self.tree.translator();
        let mut payload = Vec::with_capacity(commands.len());
        for command in &commands {
            payload.push(match &translator {
                Some(translator) => command.translated(&self.tree, translator).await?,
                None => command.to_dict(&self.tree),
            });
        }
        let body = Value::Array(payload);
        let result: Result<Vec<AppCommandData>> = match self.guild {
            None => {
                let route =
                    route!(PUT "/applications/{application_id}/commands", application_id = application_id);
                state.http.request(route.body(body)).await
            }
            Some(guild_id) => {
                let route = route!(PUT "/applications/{application_id}/guilds/{guild_id}/commands",
                    application_id = application_id, guild_id = guild_id);
                state.http.request(route.body(body)).await
            }
        };
        match result {
            Ok(data) => Ok(data.into_iter().map(|data| AppCommand::new(state, data)).collect()),
            Err(Error::HTTPException(error)) if error.status == 400 && error.code == 50035 => {
                Err(AppCommandError::sync_failure(*error, &commands).into())
            }
            Err(error) => Err(error),
        }
    }
}
