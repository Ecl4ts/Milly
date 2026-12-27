//! The bot.

use std::collections::HashMap;
use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

use super::context::Context;
use super::core::{Command, IntoCommand};
use super::errors::{CommandError, CommandRegistrationError};
use super::view::StringView;
use crate::client::Client;
use crate::errors::{Error, Result};
use crate::events::{self, FromClient};
use crate::flags::Intents;
use crate::internal::{Mutex, RwLock};
use crate::{Message, registry};

/// The part of the bot that is stored inside the client's state. It does not point back.
pub(crate) struct BotInner {
    prefix: Vec<String>,
    /// Names and aliases.
    commands: RwLock<HashMap<String, Command>>,
    /// Problems from registering commands, reported when the bot starts.
    pub(crate) startup_error: Mutex<Option<Error>>,
}

/// A client with commands. Cloning it is cheap, and clones are the same bot.
///
/// Everything on [`Client`] is available here too.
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

crate::client::client_options!(Bot);

impl Bot {
    /// Creates a bot. Everything marked with `#[bot::command]`, `#[bot::event]` and so on is added
    /// to it.
    pub fn new(command_prefix: impl Into<String>, intents: Intents) -> Self {
        let bot = Self::empty(command_prefix, intents);
        registry::register_all(&bot);
        bot
    }

    /// Creates a bot without adding anything to it, for programs that run several different bots.
    pub fn empty(command_prefix: impl Into<String>, intents: Intents) -> Self {
        let client = Client::bare(intents);
        let inner = Arc::new(BotInner {
            prefix: vec![command_prefix.into()],
            commands: RwLock::default(),
            startup_error: Mutex::new(None),
        });
        let inner = client.state.bot.get_or_init(|| inner).clone();
        let bot = Self { client, inner };
        bot.state.dispatcher.set_event("message", default_on_message());
        bot
    }

    /// Adds a command. Fails if its name or an alias is taken.
    pub fn add_command<M>(&self, command: impl IntoCommand<M>) -> Result<()> {
        let command = command.into_command()?;
        let mut commands = self.inner.commands.write();
        for (index, name) in
            std::iter::once(command.name()).chain(command.aliases().iter().map(String::as_str)).enumerate()
        {
            if commands.contains_key(name) {
                return Err(
                    CommandRegistrationError { name: name.to_owned(), alias_conflict: index > 0 }.into()
                );
            }
        }
        for name in command.aliases() {
            commands.insert(name.clone(), command.clone());
        }
        commands.insert(command.name().to_owned(), command);
        Ok(())
    }

    /// Looks up a command by name or alias.
    pub fn get_command(&self, name: &str) -> Option<Command> {
        self.inner.commands.read().get(name).cloned()
    }

    pub(crate) fn fail_startup(&self, error: Error) {
        self.inner.startup_error.lock().get_or_insert(error);
    }

    /// Works out which command a message calls, if any.
    pub async fn get_context(&self, message: &Message) -> Context {
        let mut view = StringView::new(message.content.clone());
        let is_self = self.state.self_user().is_some_and(|user| user.id == message.author.id);
        let prefix =
            self.inner.prefix.iter().find(|prefix| view.skip_string(prefix)).filter(|_| !is_self).cloned();
        let Some(prefix) = prefix else {
            return Context::new(self, message.clone(), view);
        };
        let invoker = view.get_word();
        let command = self.get_command(&invoker);
        let ctx = Context::new(self, message.clone(), view);
        ctx.set_invocation(prefix, invoker, command);
        ctx
    }

    /// Runs the command of a context, reporting errors the usual way.
    pub async fn invoke(&self, ctx: &Context) {
        if let Some(command) = ctx.command() {
            self.state.dispatch::<events::Command>(ctx.clone());
            match command.invoke(ctx).await {
                Ok(()) => self.state.dispatch::<events::CommandCompletion>(ctx.clone()),
                Err(error) => command.dispatch_error(ctx, error).await,
            }
        } else if let Some(name) = ctx.invoked_with().filter(|name| !name.is_empty()) {
            let error = CommandError::CommandNotFound(format!("Command \"{name}\" is not found"));
            self.command_error(ctx, error, false);
        }
    }

    /// Runs the command that a message calls, if any.
    ///
    /// The default `on_message` does this. If you write your own, call this from it.
    pub async fn process_commands(&self, message: &Message) {
        if message.author.bot {
            return;
        }
        let ctx = self.get_context(message).await;
        self.invoke(&ctx).await;
    }

    /// Dispatches `on_command_error`. Unless there is a handler, the error is logged.
    pub(crate) fn command_error(&self, ctx: &Context, error: CommandError, has_own_handler: bool) {
        if !has_own_handler && !self.state.dispatcher.has_event("command_error") {
            let name = ctx.command().map_or_else(|| "None".to_owned(), |command| command.to_string());
            log::error!("Ignoring exception in command {name}: {error}");
        }
        self.state.dispatch::<events::CommandError>((ctx.clone(), error));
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
crate::shard::sharded_methods!(AutoShardedBot);

impl AutoShardedBot {
    /// Creates a bot. Everything marked with `#[bot::command]`, `#[bot::event]` and so on is added
    /// to it.
    pub fn new(command_prefix: impl Into<String>, intents: Intents) -> Self {
        let bot = Bot::new(command_prefix, intents);
        bot.state.shards.make_auto();
        Self { bot }
    }

    /// Creates a bot without adding anything to it, for programs that run several different bots.
    pub fn empty(command_prefix: impl Into<String>, intents: Intents) -> Self {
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
                bot?.process_commands(&message).await;
            }
            Ok(())
        })
    })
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
