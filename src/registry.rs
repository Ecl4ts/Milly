//! How decorated functions find their way into bots. Used by generated code.
//!
//! Every attribute leaves a [`Registration`] behind, which the linker collects. The functions stay
//! ordinary functions; since each one has a unique type, `TypeId` tells them apart.

use std::any::TypeId;
use std::sync::Arc;

use crate::client::Client;
use crate::errors::Result;
use crate::events::{ErrorHandler, Handler};
use crate::ext::commands::Bot;
use crate::ext::commands::core::{Command, CommandErrorHandler};

/// Which module the attribute was called through: `#[bot::event]` or `#[client::event]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// Added to every `commands::Bot`.
    Bot,
    /// Added to every plain `Client`.
    Client,
    /// Only added explicitly.
    None,
}

/// What an attribute does. The functions build a fresh object for each bot.
pub enum Item {
    /// An `on_*` handler.
    Event(&'static str, fn() -> Handler),
    /// An extra listener.
    Listener(&'static str, fn() -> Handler),
    /// `on_error`.
    OnError(fn() -> ErrorHandler),
    /// `setup_hook`.
    SetupHook(fn() -> Handler),
    /// `before_identify_hook`.
    BeforeIdentifyHook(fn() -> Handler),
    /// A command.
    Command(fn() -> Command),
    /// The error handler of a command, which is identified by its function.
    CommandError(fn() -> TypeId, fn() -> CommandErrorHandler),
}

/// One use of an attribute.
pub struct Registration {
    /// Where the item is added automatically.
    pub target: Target,
    /// The function the attribute is on.
    pub function: fn() -> TypeId,
    /// What to add.
    pub item: Item,
}

inventory::collect!(Registration);

/// Identifies a function by its type.
pub fn type_id_of<F: 'static>(_: &F) -> TypeId {
    TypeId::of::<F>()
}

fn error_handler_for(function: TypeId) -> Option<CommandErrorHandler> {
    inventory::iter::<Registration>().find_map(|r| match &r.item {
        Item::CommandError(command, handler) if command() == function => Some(handler()),
        _ => None,
    })
}

/// Builds the command that belongs to a function.
pub(crate) fn command_for(function: TypeId) -> Option<Command> {
    inventory::iter::<Registration>().find_map(|r| match &r.item {
        Item::Command(build) if (r.function)() == function => Some(finish(build())),
        _ => None,
    })
}

fn finish(command: Command) -> Command {
    if let Some(handler) = command.function().and_then(error_handler_for) {
        command.set_error_handler(handler);
    }
    command
}

fn register_events(client: &Client, target: Target) {
    let dispatcher = &client.state.dispatcher;
    for registration in inventory::iter::<Registration>().filter(|r| r.target == target) {
        match &registration.item {
            Item::Event(name, handler) => dispatcher.set_event(name, handler()),
            Item::Listener(name, handler) => drop(dispatcher.add_listener(name, handler())),
            Item::OnError(handler) => dispatcher.set_on_error(handler()),
            Item::SetupHook(handler) => *client.state.setup_hook.write() = Some(handler()),
            Item::BeforeIdentifyHook(handler) => {
                *client.state.before_identify_hook.write() = Some(handler());
            }
            Item::Command(_) | Item::CommandError(..) => {}
        }
    }
}

pub(crate) fn register_client(client: &Client) {
    register_events(client, Target::Client);
}

pub(crate) fn register_all(bot: &Bot) {
    register_events(bot, Target::Bot);
    for registration in inventory::iter::<Registration>().filter(|r| r.target == Target::Bot) {
        if let Item::Command(build) = &registration.item
            && let Err(error) = bot.add_command(finish(build()))
        {
            bot.fail_startup(error);
        }
    }
}

/// Implemented by every function, so that functions can have methods. `Marker` only serves to keep
/// the implementations apart.
pub trait FnItem<Marker>: 'static {}

macro_rules! fn_items {
    ($(($($arg:ident),*))*) => { $(
        impl<Func, Fut, $($arg),*> FnItem<(Fut, $($arg,)*)> for Func
        where
            Func: Fn($($arg),*) -> Fut + 'static,
            Fut: Future,
        {
        }
    )* };
}
fn_items!(()(A)(A, B)(A, B, C)(A, B, C, D)(A, B, C, D, E)(A, B, C, D, E, F)(A, B, C, D, E, F, G)(
    A, B, C, D, E, F, G, H
)(A, B, C, D, E, F, G, H, I)(A, B, C, D, E, F, G, H, I, J)(A, B, C, D, E, F, G, H, I, J, K)(
    A, B, C, D, E, F, G, H, I, J, K, L
));

/// Turns whatever a handler returns into a `Result`.
#[diagnostic::on_unimplemented(
    message = "a handler cannot return `{Self}`",
    note = "leave out the return type, or return `()` or a `Result` whose error is a `discord::Error`"
)]
pub trait IntoHandlerResult {
    /// Converts the value.
    fn into_handler_result(self) -> Result<()>;
}
impl IntoHandlerResult for () {
    fn into_handler_result(self) -> Result<()> {
        Ok(())
    }
}
impl<T, E: Into<crate::Error>> IntoHandlerResult for std::result::Result<T, E> {
    fn into_handler_result(self) -> Result<()> {
        self.map(drop).map_err(Into::into)
    }
}

/// Wraps an event handler. `call` receives the client and the event's arguments.
pub fn event_handler<E: crate::events::Event, Fut>(call: fn(Client, E::Args) -> Fut) -> Handler
where
    Fut: Future<Output = Result<()>> + Send + 'static,
{
    Arc::new(move |client, args| match args.downcast_ref::<E::Args>() {
        Some(args) => Box::pin(call(client.clone(), args.clone())),
        None => {
            Box::pin(async { Err(crate::Error::type_("an event was dispatched with the wrong arguments")) })
        }
    })
}

/// Turns whatever a check returns into a `Result<bool>`.
pub struct CheckResult(pub Result<bool>);
impl From<bool> for CheckResult {
    fn from(allowed: bool) -> Self {
        Self(Ok(allowed))
    }
}
impl<E: Into<crate::Error>> From<std::result::Result<bool, E>> for CheckResult {
    fn from(result: std::result::Result<bool, E>) -> Self {
        Self(result.map_err(Into::into))
    }
}
