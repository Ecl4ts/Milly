//! The context a command is called in.

use std::any::Any;
use std::fmt;
use std::sync::{Arc, MutexGuard};

use super::bot::Bot;
use super::cog::AnyCog;
use super::core::{Arguments, Command, GroupMixin as _, IntoArguments};
use super::help::HelpEntity;
use super::parameters::Parameter;
use super::view::StringView;
use crate::abc::{GuildChannel as _, MessageTarget, Messageable, SendMessage, Snowflake as _, Target};
use crate::channel::MessageableChannel;
use crate::errors::{Error, Result};
use crate::internal::{BoxFuture, Mutex};
use crate::member::MemberOrUser;
use crate::{Attachment, Guild, Message, Permissions};

/// What a bot can upload where there is no guild with a higher limit.
const DEFAULT_FILE_SIZE_LIMIT_BYTES: u64 = 10_485_760;

/// What changes while a command is being processed.
#[derive(Default)]
struct Invocation {
    prefix: Option<String>,
    command: Option<Command>,
    invoked_with: Option<String>,
    invoked_parents: Vec<String>,
    invoked_subcommand: Option<Command>,
    subcommand_passed: Option<String>,
    current_parameter: Option<Parameter>,
    current_argument: Option<String>,
    arguments: Arguments,
    attachments_used: usize,
    command_failed: bool,
}

/// The circumstances under which a command is called. Every command receives one.
///
/// Cloning it is cheap, and clones share the invocation.
#[derive(Clone)]
pub struct Context {
    /// The message that called the command.
    pub message: Message,
    /// The bot that runs the command.
    pub bot: Bot,
    /// Who called the command.
    pub author: MemberOrUser,
    /// Where the command was called.
    pub channel: MessageableChannel,
    /// The guild the command was called in, if any.
    pub guild: Option<Guild>,
    shared: Arc<(Mutex<StringView>, Mutex<Invocation>)>,
}

impl Context {
    pub(crate) fn new(bot: &Bot, message: Message, view: StringView) -> Self {
        Self {
            author: message.author.clone(),
            channel: message.channel.clone(),
            guild: message.guild.clone(),
            message,
            bot: bot.clone(),
            shared: Arc::new((Mutex::new(view), Mutex::default())),
        }
    }

    pub(crate) fn view(&self) -> MutexGuard<'_, StringView> {
        self.shared.0.lock()
    }

    pub(crate) fn set_invocation(&self, prefix: String, invoked_with: String, command: Option<Command>) {
        let mut invocation = self.shared.1.lock();
        invocation.prefix = Some(prefix);
        invocation.invoked_with = Some(invoked_with);
        invocation.command = command;
    }

    pub(crate) fn set_command(&self, command: Option<Command>) {
        self.shared.1.lock().command = command;
    }

    pub(crate) fn set_invoked_with(&self, name: Option<String>) {
        self.shared.1.lock().invoked_with = name;
    }

    pub(crate) fn push_invoked_parent(&self) {
        let mut invocation = self.shared.1.lock();
        if let Some(name) = invocation.invoked_with.clone() {
            invocation.invoked_parents.push(name);
        }
    }

    pub(crate) fn set_subcommand(&self, command: Option<Command>, passed: Option<String>) {
        let mut invocation = self.shared.1.lock();
        invocation.invoked_subcommand = command;
        invocation.subcommand_passed = passed;
    }

    /// Stores the arguments of a command. Clearing them also starts over with the attachments.
    pub(crate) fn set_arguments(&self, arguments: Arguments) {
        let mut invocation = self.shared.1.lock();
        if arguments.0.is_empty() {
            invocation.attachments_used = 0;
        }
        invocation.arguments = arguments;
    }

    pub(crate) fn take_arguments(&self) -> Arguments {
        std::mem::take(&mut self.shared.1.lock().arguments)
    }

    pub(crate) fn has_attachments_left(&self) -> bool {
        self.shared.1.lock().attachments_used < self.message.attachments.len()
    }

    pub(crate) fn next_attachment(&self) -> Option<Attachment> {
        let mut invocation = self.shared.1.lock();
        let attachment = self.message.attachments.get(invocation.attachments_used)?.clone();
        invocation.attachments_used += 1;
        Some(attachment)
    }

    pub(crate) fn set_current_parameter(&self, param: Option<Parameter>) {
        self.shared.1.lock().current_parameter = param;
    }

    pub(crate) fn set_current_argument(&self, argument: Option<String>) {
        self.shared.1.lock().current_argument = argument;
    }

    pub(crate) fn set_command_failed(&self) {
        self.shared.1.lock().command_failed = true;
    }

    /// When the message was sent or edited, in seconds. Cooldowns count from this.
    pub(crate) fn timestamp(&self) -> f64 {
        let time = self.message.edited_at().unwrap_or_else(|| self.message.created_at());
        time.timestamp_micros() as f64 / 1e6
    }

    /// The category of the channel.
    pub(crate) fn category_id(&self) -> Option<u64> {
        match &self.channel {
            MessageableChannel::Text(channel) => channel.category_id,
            MessageableChannel::Voice(channel) => channel.category_id,
            MessageableChannel::Stage(channel) => channel.category_id,
            MessageableChannel::Thread(thread) => thread.category_id().ok().flatten(),
            _ => None,
        }
    }

    /// The prefix that was used.
    pub fn prefix(&self) -> Option<String> {
        self.shared.1.lock().prefix.clone()
    }

    /// The command that was called, if there is one.
    pub fn command(&self) -> Option<Command> {
        self.shared.1.lock().command.clone()
    }

    /// The name the command was called by, which can be an alias.
    pub fn invoked_with(&self) -> Option<String> {
        self.shared.1.lock().invoked_with.clone()
    }

    /// The parameter that is being converted. For use in converters.
    pub fn current_parameter(&self) -> Option<Parameter> {
        self.shared.1.lock().current_parameter.clone()
    }

    /// The text that is being converted. For use in converters.
    pub fn current_argument(&self) -> Option<String> {
        self.shared.1.lock().current_argument.clone()
    }

    /// The names of the groups that led to this command, as they were written.
    ///
    /// For `?a b c test` this is `["a", "b", "c"]`.
    pub fn invoked_parents(&self) -> Vec<String> {
        self.shared.1.lock().invoked_parents.clone()
    }

    /// The subcommand that was called, for use in the function of a group.
    pub fn invoked_subcommand(&self) -> Option<Command> {
        self.shared.1.lock().invoked_subcommand.clone()
    }

    /// The text that was tried as a subcommand, even if there is none with that name.
    pub fn subcommand_passed(&self) -> Option<String> {
        self.shared.1.lock().subcommand_passed.clone()
    }

    /// The converted value of a parameter, for use in hooks that run before the command.
    ///
    /// Takes the place of `args` and `kwargs` in discord.py. `None` if there is no parameter with
    /// that name, if it has another type, or once the command has started, which takes the values.
    pub fn argument<T: Any + Clone>(&self, name: &str) -> Option<T> {
        let invocation = self.shared.1.lock();
        let (_, value) = invocation.arguments.0.iter().find(|(key, _)| *key == name)?;
        value.downcast_ref::<T>().cloned()
    }

    /// Whether the command raised an error.
    pub fn command_failed(&self) -> bool {
        self.shared.1.lock().command_failed
    }

    /// Whether the context can be invoked, meaning that there is a prefix and a command.
    pub fn valid(&self) -> bool {
        let invocation = self.shared.1.lock();
        invocation.prefix.is_some() && invocation.command.is_some()
    }

    /// Calls a command with the given arguments.
    ///
    /// Only the function runs: checks, cooldowns, converters and hooks are left out. Arguments you
    /// leave off at the end get their default.
    ///
    /// ```
    /// # use discord::prelude::*;
    /// #[bot::command]
    /// async fn add(ctx: Context, a: i64, b: i64) {
    ///     ctx.send(a + b).await?;
    /// }
    ///
    /// #[bot::command]
    /// async fn double(ctx: Context, a: i64) {
    ///     ctx.invoke(&ctx.bot.get_command("add").unwrap(), (a, a)).await?;
    /// }
    /// ```
    pub fn invoke<'a>(
        &'a self,
        command: &'a Command,
        arguments: impl IntoArguments,
    ) -> BoxFuture<'a, Result<()>> {
        let mut given = arguments.into_arguments().into_iter();
        Box::pin(async move {
            let mut arguments = Arguments::default();
            for param in command.clean_params() {
                let value = match (given.next(), param.get_default(self)) {
                    (Some(value), _) => value,
                    (None, Some(default)) => default?,
                    (None, None) => {
                        let text = format!("{command}() missing 1 required argument: '{}'", param.name());
                        return Err(Error::type_(text));
                    }
                };
                arguments.0.push_back((param.name(), value));
            }
            if given.next().is_some() {
                let count = command.clean_params().len();
                return Err(Error::type_(format!("{command}() takes {count} arguments but more were given")));
            }
            command.call(self, arguments).await
        })
    }

    /// Calls the command again, without checks and cooldowns.
    ///
    /// Chain `call_hooks(true)` to run the hooks as well, or `restart(false)` to call the subcommand
    /// that failed instead of starting from its outermost group.
    pub fn reinvoke(&self) -> Reinvoke {
        Reinvoke::new(self.clone())
    }

    /// The prefix, with a mention of the bot replaced by `@name`.
    pub fn clean_prefix(&self) -> String {
        let prefix = self.prefix().unwrap_or_default();
        let (id, name) = match self.guild.as_ref().and_then(Guild::me) {
            Some(me) => (me.id, me.display_name().to_owned()),
            None => match self.bot.state.self_user() {
                Some(user) => (user.id, user.display_name().to_owned()),
                None => return prefix,
            },
        };
        let name = format!("@{name}");
        prefix.replace(&format!("<@{id}>"), &name).replace(&format!("<@!{id}>"), &name)
    }

    /// The cog of the command, if it has one.
    pub fn cog(&self) -> Option<AnyCog> {
        self.command()?.cog()
    }

    /// The largest file the bot can upload here, in bytes.
    pub fn filesize_limit(&self) -> u64 {
        self.guild.as_ref().map_or(DEFAULT_FILE_SIZE_LIMIT_BYTES, Guild::filesize_limit)
    }

    /// The bot itself: a member in a guild, and otherwise a user.
    pub fn me(&self) -> Option<MemberOrUser> {
        match &self.guild {
            Some(guild) => guild.me().map(MemberOrUser::Member),
            None => self.bot.state.self_user().map(|user| MemberOrUser::User(user.to_user())),
        }
    }

    /// What the author may do in the channel.
    pub fn permissions(&self) -> Permissions {
        self.permissions_of(Some(&self.author))
    }

    /// What the bot may do in the channel.
    pub fn bot_permissions(&self) -> Permissions {
        self.permissions_of(self.me().as_ref())
    }

    fn permissions_of(&self, who: Option<&MemberOrUser>) -> Permissions {
        if self.guild.is_none() {
            return Permissions::dm_permissions();
        }
        let Some(member) = who.and_then(MemberOrUser::as_member) else {
            return Permissions::none();
        };
        match &self.channel {
            MessageableChannel::Text(channel) => channel.permissions_for(member),
            MessageableChannel::Voice(channel) => channel.permissions_for(member),
            MessageableChannel::Stage(channel) => channel.permissions_for(member),
            MessageableChannel::Thread(thread) => thread.permissions_for(member).unwrap_or_default(),
            _ => Permissions::none(),
        }
    }

    /// Sends a message to where the command was called.
    pub fn send(&self, content: impl ToString) -> SendMessage {
        Messageable::send(self, content)
    }

    /// Replies to the message that called the command.
    pub fn reply(&self, content: impl ToString) -> SendMessage {
        self.message.reply(content)
    }

    /// Shows the help of a command, a group, a cog, or with `()` of the whole bot.
    ///
    /// A name finds the cog with that name, else the command. Nothing is sent if there is no such thing
    /// or the bot has no help command.
    ///
    /// ```no_run
    /// # use discord::prelude::*;
    /// # async fn example(ctx: Context) -> discord::Result<()> {
    /// ctx.send_help(()).await?;
    /// ctx.send_help("ban").await?;
    /// # Ok(()) }
    /// ```
    pub async fn send_help(&self, entity: impl Into<HelpEntity>) -> Result<()> {
        let Some(help) = self.bot.get_help_command() else { return Ok(()) };
        let entity = match entity.into() {
            HelpEntity::Name(name) => match (self.bot.get_cog(&name), self.bot.get_command(&name)) {
                (Some(cog), _) => HelpEntity::Cog(cog),
                (None, Some(command)) => HelpEntity::Command(command),
                (None, None) => return Ok(()),
            },
            other => other,
        };
        help.send(self, entity).await
    }
}

builder! {
    /// Calls a command again; made by [`Context::reinvoke`].
    pub struct Reinvoke => () {
        [ctx: Context],
        /// Whether to run the hooks before and after the command. The default is `false`.
        call_hooks: [set] bool,
        /// Whether to start from the outermost group. The default is `true`.
        restart: [set] bool,
    }
}

impl Reinvoke {
    async fn run(self) -> Result<()> {
        let ctx = &self.ctx;
        let command = ctx.command().ok_or_else(|| Error::value("This context is not valid."))?;
        let restart = self.restart.unwrap_or(true);

        // Everything that the call changes is put back afterwards.
        let view = ctx.view().clone();
        let (invoked_with, parents, subcommand, passed) = {
            let i = ctx.shared.1.lock();
            (
                i.invoked_with.clone(),
                i.invoked_parents.clone(),
                i.invoked_subcommand.clone(),
                i.subcommand_passed.clone(),
            )
        };

        let to_call = if restart {
            let to_call = command.root_parent().map_or_else(|| command.clone(), |group| (*group).clone());
            let name = {
                let mut view = ctx.view();
                view.index = ctx.prefix().map_or(0, |prefix| prefix.len());
                view.previous = 0;
                view.skip_ws();
                view.get_word()
            };
            let mut i = ctx.shared.1.lock();
            i.invoked_parents.clear();
            i.invoked_with = Some(name);
            to_call
        } else {
            command.clone()
        };
        let result = to_call.reinvoke(ctx, self.call_hooks.unwrap_or(false)).await;

        *ctx.view() = view;
        let mut i = ctx.shared.1.lock();
        i.command = Some(command);
        i.invoked_with = invoked_with;
        i.invoked_parents = parents;
        i.invoked_subcommand = subcommand;
        i.subcommand_passed = passed;
        result
    }
}

impl Messageable for Context {
    fn message_target(&self) -> MessageTarget {
        MessageTarget(Target::Channel(self.channel.clone()))
    }
}

impl fmt::Debug for Context {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<Context message={:?}>", self.message)
    }
}
