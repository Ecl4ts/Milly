//! Cogs: commands, listeners and state that belong together.

use std::any::{Any, type_name};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Weak};

use super::bot::Bot;
use super::context::Context;
use super::core::{Command, GroupMixin};
use super::errors::CommandError;
use crate::app_commands::{AnyCommand, AppCommandError, Group as AppGroup};
use crate::errors::{Error, Result};
use crate::events::{Handler, ListenerId};
use crate::ext::tasks::AnyLoop;
use crate::interactions::Interaction;
use crate::internal::{BoxFuture, Mutex, RwLock};

/// A group of commands, listeners and shared state, usually written with
/// [`#[commands::cog]`](macro@crate::ext::commands::cog).
///
/// The methods of this trait are the special methods of discord.py's `Cog`. In an `impl` block with
/// `#[commands::cog]`, write the ones you need as ordinary `async fn`s; they take only the parameters
/// they ask for.
///
/// ```
/// use discord::prelude::*;
///
/// struct Greetings;
///
/// /// Being polite.
/// #[commands::cog]
/// impl Greetings {
///     #[commands::command]
///     async fn hello(&self, ctx: Context) {
///         ctx.send("Hello!").await?;
///     }
///
///     #[commands::listener]
///     async fn on_member_join(&self, member: Member) {
///         println!("{} joined", member.name);
///     }
///
///     async fn cog_check(&self, ctx: Context) -> bool {
///         ctx.guild.is_some()
///     }
/// }
///
/// # async fn example(bot: Bot) -> discord::Result<()> {
/// bot.add_cog(Greetings).await?;
/// # Ok(()) }
/// ```
///
/// Unlike in discord.py, a cog is shared rather than mutable: its methods take `&self`, so state that
/// changes belongs in a `Mutex` or an atomic.
pub trait Cog: Send + Sync + 'static {
    /// Called when the cog is added, before its commands are. An error stops the cog from being added.
    fn cog_load(&self, bot: Bot) -> impl Future<Output = Result<()>> + Send {
        let _ = bot;
        async { Ok(()) }
    }

    /// Called after the cog was removed. An error is logged.
    fn cog_unload(&self, bot: Bot) -> impl Future<Output = Result<()>> + Send {
        let _ = bot;
        async { Ok(()) }
    }

    /// A check for every command of this cog.
    fn cog_check(&self, ctx: Context) -> impl Future<Output = Result<bool>> + Send {
        let _ = ctx;
        async { Ok(true) }
    }

    /// A check for every command of the bot.
    fn bot_check(&self, ctx: Context) -> impl Future<Output = Result<bool>> + Send {
        let _ = ctx;
        async { Ok(true) }
    }

    /// A check for every command of the bot that runs once per message, not again for each subcommand.
    fn bot_check_once(&self, ctx: Context) -> impl Future<Output = Result<bool>> + Send {
        let _ = ctx;
        async { Ok(true) }
    }

    /// Called when a command of this cog fails.
    fn cog_command_error(
        &self,
        ctx: Context,
        error: CommandError,
    ) -> impl Future<Output = Result<()>> + Send {
        let _ = (ctx, error);
        async { Ok(()) }
    }

    /// Called before every command of this cog.
    fn cog_before_invoke(&self, ctx: Context) -> impl Future<Output = Result<()>> + Send {
        let _ = ctx;
        async { Ok(()) }
    }

    /// Called after every command of this cog, whether it failed or not.
    fn cog_after_invoke(&self, ctx: Context) -> impl Future<Output = Result<()>> + Send {
        let _ = ctx;
        async { Ok(()) }
    }

    /// Whether the cog handles the errors of its commands, so that they are not logged as well.
    ///
    /// `#[commands::cog]` answers this. If you implement the trait yourself, return `true` when you
    /// write [`cog_command_error`](Cog::cog_command_error).
    fn has_error_handler(&self) -> bool {
        false
    }

    /// Decides whether the application commands of this cog may run. By default they all may.
    fn interaction_check(&self, interaction: Interaction) -> impl Future<Output = Result<bool>> + Send {
        let _ = interaction;
        async { Ok(true) }
    }

    /// Called when an application command of this cog fails, after the handler of the command itself.
    fn cog_app_command_error(
        &self,
        interaction: Interaction,
        error: AppCommandError,
    ) -> impl Future<Output = Result<()>> + Send {
        let _ = (interaction, error);
        async { Ok(()) }
    }

    /// Whether the cog handles the errors of its application commands, so that they are not logged as well.
    ///
    /// `#[commands::cog]` answers this, like [`has_error_handler`](Cog::has_error_handler).
    fn has_app_command_error_handler(&self) -> bool {
        false
    }

    #[doc(hidden)]
    fn __define(this: &Arc<Self>, definition: &mut CogDefinition) -> Result<()>
    where
        Self: Sized,
    {
        let _ = (this, definition);
        Ok(())
    }
}

/// What `#[commands::cog]` found in the `impl` block.
#[doc(hidden)]
#[derive(Default)]
pub struct CogDefinition {
    pub name: Option<&'static str>,
    pub description: Option<&'static str>,
    pub commands: Vec<Command>,
    pub app_commands: Vec<AnyCommand>,
    /// The group of a `GroupCog`, which gets the application commands.
    pub group: Option<AppGroup>,
    pub listeners: Vec<(&'static str, Handler)>,
    pub loops: Vec<AnyLoop>,
}

/// [`Cog`] with boxed futures, so that cogs of different types fit in one map.
trait ErasedCog: Send + Sync {
    fn load(self: Arc<Self>, bot: Bot) -> BoxFuture<'static, Result<()>>;
    fn unload(self: Arc<Self>, bot: Bot) -> BoxFuture<'static, Result<()>>;
    fn check(self: Arc<Self>, ctx: Context, kind: CheckKind) -> BoxFuture<'static, Result<bool>>;
    fn command_error(self: Arc<Self>, ctx: Context, error: CommandError) -> BoxFuture<'static, Result<()>>;
    fn before_invoke(self: Arc<Self>, ctx: Context) -> BoxFuture<'static, Result<()>>;
    fn after_invoke(self: Arc<Self>, ctx: Context) -> BoxFuture<'static, Result<()>>;
    fn handles_errors(&self) -> bool;
    fn interaction_check(self: Arc<Self>, interaction: Interaction) -> BoxFuture<'static, Result<bool>>;
    fn app_command_error(
        self: Arc<Self>,
        interaction: Interaction,
        error: AppCommandError,
    ) -> BoxFuture<'static, Result<()>>;
    fn handles_app_command_errors(&self) -> bool;
    fn into_any(self: Arc<Self>) -> Arc<dyn Any + Send + Sync>;
}

#[derive(Clone, Copy)]
pub(crate) enum CheckKind {
    Cog,
    Bot,
    BotOnce,
}

impl<T: Cog> ErasedCog for T {
    fn load(self: Arc<Self>, bot: Bot) -> BoxFuture<'static, Result<()>> {
        Box::pin(async move { self.cog_load(bot).await })
    }

    fn unload(self: Arc<Self>, bot: Bot) -> BoxFuture<'static, Result<()>> {
        Box::pin(async move { self.cog_unload(bot).await })
    }

    fn check(self: Arc<Self>, ctx: Context, kind: CheckKind) -> BoxFuture<'static, Result<bool>> {
        Box::pin(async move {
            match kind {
                CheckKind::Cog => self.cog_check(ctx).await,
                CheckKind::Bot => self.bot_check(ctx).await,
                CheckKind::BotOnce => self.bot_check_once(ctx).await,
            }
        })
    }

    fn command_error(self: Arc<Self>, ctx: Context, error: CommandError) -> BoxFuture<'static, Result<()>> {
        Box::pin(async move { self.cog_command_error(ctx, error).await })
    }

    fn before_invoke(self: Arc<Self>, ctx: Context) -> BoxFuture<'static, Result<()>> {
        Box::pin(async move { self.cog_before_invoke(ctx).await })
    }

    fn after_invoke(self: Arc<Self>, ctx: Context) -> BoxFuture<'static, Result<()>> {
        Box::pin(async move { self.cog_after_invoke(ctx).await })
    }

    fn handles_errors(&self) -> bool {
        self.has_error_handler()
    }

    fn interaction_check(self: Arc<Self>, interaction: Interaction) -> BoxFuture<'static, Result<bool>> {
        Box::pin(async move { Cog::interaction_check(&*self, interaction).await })
    }

    fn app_command_error(
        self: Arc<Self>,
        interaction: Interaction,
        error: AppCommandError,
    ) -> BoxFuture<'static, Result<()>> {
        Box::pin(async move { self.cog_app_command_error(interaction, error).await })
    }

    fn handles_app_command_errors(&self) -> bool {
        self.has_app_command_error_handler()
    }

    fn into_any(self: Arc<Self>) -> Arc<dyn Any + Send + Sync> {
        self
    }
}

struct Inner {
    name: String,
    type_name: &'static str,
    description: RwLock<String>,
    object: Arc<dyn ErasedCog>,
    commands: Vec<Command>,
    app_commands: Vec<AnyCommand>,
    group: Option<AppGroup>,
    listeners: Vec<(&'static str, Handler)>,
    /// Only kept so that the methods of the cog find them.
    _loops: Vec<AnyLoop>,
    listener_ids: Mutex<Vec<ListenerId>>,
    /// The help command, if it was given to this cog. The bot owns it.
    help_command: RwLock<Option<Command>>,
}

/// A cog that was added to a bot, whatever its type. Cheap to clone.
#[derive(Clone)]
pub struct AnyCog(Arc<Inner>);

pub(crate) struct WeakCog(Weak<Inner>);

impl WeakCog {
    pub(crate) fn upgrade(&self) -> Option<AnyCog> {
        self.0.upgrade().map(AnyCog)
    }
}

impl AnyCog {
    pub(crate) fn new<T: Cog>(cog: T) -> Result<Self> {
        let object = Arc::new(cog);
        let mut definition = CogDefinition::default();
        T::__define(&object, &mut definition)?;
        let type_name = type_name::<T>();
        let path = type_name.split('<').next().unwrap_or(type_name);
        let name = definition.name.unwrap_or_else(|| path.rsplit("::").next().unwrap_or(path));
        let cog = Self(Arc::new(Inner {
            name: name.to_owned(),
            type_name,
            description: RwLock::new(definition.description.unwrap_or_default().to_owned()),
            object,
            commands: definition.commands,
            app_commands: definition.app_commands,
            group: definition.group,
            listeners: definition.listeners,
            _loops: definition.loops,
            listener_ids: Mutex::default(),
            help_command: RwLock::default(),
        }));
        for command in cog.walk_commands() {
            command.set_cog(&cog);
        }
        for command in &cog.0.app_commands {
            if let Some(group) = &cog.0.group {
                group.add_command(command.clone())?;
            }
        }
        if let Some(group) = &cog.0.group {
            for command in cog.0.commands.iter().filter_map(Command::app_command) {
                group.add_command(command)?;
            }
        }
        for command in cog.walk_app_commands() {
            command.set_binding(&cog);
        }
        if let Some(group) = &cog.0.group {
            AnyCommand::Group(group.clone()).set_binding(&cog);
        }
        Ok(cog)
    }

    /// The name of the cog: that of its type, unless `#[commands::cog(name = "...")]` says otherwise.
    pub fn qualified_name(&self) -> String {
        self.0.name.clone()
    }

    /// The description: the doc comment of the `impl` block, unless `#[commands::cog]` was given one.
    pub fn description(&self) -> String {
        self.0.description.read().clone()
    }

    /// Changes the description.
    pub fn set_description(&self, description: impl Into<String>) {
        *self.0.description.write() = description.into();
    }

    /// The commands of the cog, without subcommands.
    pub fn get_commands(&self) -> Vec<Command> {
        self.0.commands.iter().cloned().chain(self.0.help_command.read().clone()).collect()
    }

    pub(crate) fn set_help_command(&self, command: Option<Command>) {
        *self.0.help_command.write() = command;
    }

    /// The commands of the cog and all their subcommands.
    pub fn walk_commands(&self) -> Vec<Command> {
        let mut found = Vec::new();
        for command in self.get_commands() {
            found.push(command.clone());
            if let Some(group) = command.as_group() {
                found.extend(group.walk_commands());
            }
        }
        found
    }

    /// The application commands of the cog, without those inside groups.
    pub fn get_app_commands(&self) -> Vec<AnyCommand> {
        self.0.app_commands.clone()
    }

    /// The application commands of the cog and everything inside its groups.
    pub fn walk_app_commands(&self) -> Vec<AnyCommand> {
        let mut found = Vec::new();
        for command in &self.0.app_commands {
            found.push(command.clone());
            if let AnyCommand::Group(group) = command {
                found.extend(group.walk_commands());
            }
        }
        found
    }

    /// The group that a `GroupCog` puts its application commands in.
    pub fn app_command(&self) -> Option<AppGroup> {
        self.0.group.clone()
    }

    /// Whether the cog has its own [`cog_app_command_error`](Cog::cog_app_command_error).
    pub fn has_app_command_error_handler(&self) -> bool {
        self.0.object.handles_app_command_errors()
    }

    pub(crate) async fn interaction_check(&self, interaction: Interaction) -> Result<bool> {
        self.0.object.clone().interaction_check(interaction).await
    }

    pub(crate) async fn app_command_error(
        &self,
        interaction: Interaction,
        error: AppCommandError,
    ) -> Result<()> {
        self.0.object.clone().app_command_error(interaction, error).await
    }

    /// What goes on the command tree.
    fn top_level_app_commands(&self) -> Vec<AnyCommand> {
        match &self.0.group {
            Some(group) => vec![AnyCommand::Group(group.clone())],
            None => self.0.app_commands.clone(),
        }
    }

    /// The names of the events the cog listens to, such as `on_message`.
    ///
    /// discord.py also gives the functions; here they are ordinary methods of the cog.
    pub fn get_listeners(&self) -> Vec<String> {
        self.0.listeners.iter().map(|(name, _)| format!("on_{name}")).collect()
    }

    /// Whether the cog has its own [`cog_command_error`](Cog::cog_command_error).
    pub fn has_error_handler(&self) -> bool {
        self.0.object.handles_errors()
    }

    /// The cog as its own type, to use its fields and methods.
    ///
    /// ```
    /// # use discord::prelude::*;
    /// # struct Economy { rate: u64 }
    /// # #[commands::cog] impl Economy {}
    /// # fn example(bot: Bot) {
    /// if let Some(economy) = bot.get_cog("Economy").and_then(|cog| cog.downcast::<Economy>()) {
    ///     println!("{}", economy.rate);
    /// }
    /// # }
    /// ```
    pub fn downcast<T: Cog>(&self) -> Option<Arc<T>> {
        self.0.object.clone().into_any().downcast().ok()
    }

    pub(crate) fn downgrade(&self) -> WeakCog {
        WeakCog(Arc::downgrade(&self.0))
    }

    pub(crate) fn type_name(&self) -> &'static str {
        self.0.type_name
    }

    pub(crate) async fn check(&self, ctx: Context) -> Result<bool> {
        self.run_check(ctx, CheckKind::Cog).await
    }

    pub(crate) async fn run_check(&self, ctx: Context, kind: CheckKind) -> Result<bool> {
        self.0.object.clone().check(ctx, kind).await
    }

    pub(crate) async fn command_error(&self, ctx: Context, error: CommandError) -> Result<()> {
        self.0.object.clone().command_error(ctx, error).await
    }

    pub(crate) async fn before_invoke(&self, ctx: Context) -> Result<()> {
        self.0.object.clone().before_invoke(ctx).await
    }

    pub(crate) async fn after_invoke(&self, ctx: Context) -> Result<()> {
        self.0.object.clone().after_invoke(ctx).await
    }

    /// Adds the parts of the cog to the bot.
    pub(crate) async fn inject(
        &self,
        bot: &Bot,
        override_: bool,
        guild: Option<u64>,
        guilds: Option<Vec<u64>>,
    ) -> Result<()> {
        self.0.object.clone().load(bot.clone()).await?;
        for (index, command) in self.0.commands.iter().enumerate() {
            if let Err(error) = bot.add_command(command.clone()) {
                for command in &self.0.commands[..index] {
                    bot.remove_command(&command.name());
                }
                if let Err(error) = self.0.object.clone().unload(bot.clone()).await {
                    self.log_unload(&error);
                }
                return Err(error);
            }
        }
        *self.0.listener_ids.lock() = self
            .0
            .listeners
            .iter()
            .map(|(name, handler)| bot.state.dispatcher.add_listener(name, handler.clone()))
            .collect();
        for command in self.top_level_app_commands() {
            let mut add = bot.tree().add_command(command).override_(override_);
            (add.guild, add.guilds) = (guild, guilds.clone());
            if let Err(error) = add.await {
                self.eject(bot).await;
                return Err(error);
            }
        }
        Ok(())
    }

    /// Takes the parts of the cog out of the bot again.
    pub(crate) async fn eject(&self, bot: &Bot) {
        for command in &self.0.commands {
            bot.remove_command(&command.name());
        }
        for command in self.top_level_app_commands() {
            bot.tree().inner.remove_exact(&command);
        }
        for id in std::mem::take(&mut *self.0.listener_ids.lock()) {
            bot.state.dispatcher.remove_listener(id);
        }
        let unload = self.0.object.clone().unload(bot.clone());
        if let Err(error) = crate::events::guarded(unload).await {
            self.log_unload(&error);
        }
    }

    fn log_unload(&self, error: &Error) {
        log::error!("Ignoring exception in cog unload for Cog '{}': {error}", self.0.name);
    }
}

/// Two cogs are equal when they are the same object.
impl PartialEq for AnyCog {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for AnyCog {}

impl fmt::Debug for AnyCog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Cog").field("name", &self.0.name).field("type", &self.0.type_name).finish()
    }
}

/// The cogs of a bot by name.
pub(crate) type Cogs = BTreeMap<String, AnyCog>;
