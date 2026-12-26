//! The context a command is called in.

use std::fmt;
use std::sync::{Arc, MutexGuard};

use super::bot::Bot;
use super::core::Command;
use super::parameters::Parameter;
use super::view::StringView;
use crate::abc::{MessageTarget, Messageable, SendMessage, Target};
use crate::channel::MessageableChannel;
use crate::internal::Mutex;
use crate::member::MemberOrUser;
use crate::{Guild, Message};

/// What changes while a command is being processed.
#[derive(Clone, Default)]
struct Invocation {
    prefix: Option<String>,
    command: Option<Command>,
    invoked_with: Option<String>,
    current_parameter: Option<Parameter>,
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

    pub(crate) fn set_current_parameter(&self, param: Option<Parameter>) {
        self.shared.1.lock().current_parameter = param;
    }

    pub(crate) fn set_command_failed(&self) {
        self.shared.1.lock().command_failed = true;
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

    /// Whether the command raised an error.
    pub fn command_failed(&self) -> bool {
        self.shared.1.lock().command_failed
    }

    /// Whether the context can be invoked, meaning that there is a prefix and a command.
    pub fn valid(&self) -> bool {
        let invocation = self.shared.1.lock();
        invocation.prefix.is_some() && invocation.command.is_some()
    }

    /// Sends a message to where the command was called.
    pub fn send(&self, content: impl ToString) -> SendMessage {
        Messageable::send(self, content)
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
