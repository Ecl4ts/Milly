//! How decorated functions find their way into bots. Used by generated code.
//!
//! Every attribute leaves a [`Registration`] behind, which the linker collects. The functions stay
//! ordinary functions; since each one has a unique type, `TypeId` tells them apart.

use std::any::TypeId;
use std::sync::Arc;

use crate::app_commands::commands::AppErrorHandler;
use crate::app_commands::tree::CommandTree;
use crate::app_commands::{AnyCommand, Group as AppGroup};
use crate::client::Client;
use crate::errors::{Error, Result};
use crate::events::{ErrorHandler, Handler};
use crate::ext::commands::core::{Command, CommandErrorHandler, GroupMixin, Hook};
use crate::ext::commands::{Bot, Check};
use crate::ext::tasks::AnyLoop;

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
    /// A command, and the function of the group it belongs to.
    Command(fn() -> Result<Command>, Option<fn() -> TypeId>),
    /// The error handler of a command, which is identified by its function.
    CommandError(fn() -> TypeId, fn() -> CommandErrorHandler),
    /// A check for every command of the bot. The flag is `call_once`.
    Check(fn() -> Check, bool),
    /// Something to run before a command, or before every command.
    BeforeInvoke(Option<fn() -> TypeId>, fn() -> Hook),
    /// Something to run after a command, or after every command.
    AfterInvoke(Option<fn() -> TypeId>, fn() -> Hook),
    /// An application command, and the group it belongs to.
    AppCommand(fn() -> Result<AnyCommand>, Option<fn() -> AppParent>),
    /// The error handler of an application command, which is identified by its function.
    AppCommandError(fn() -> TypeId, fn() -> AppErrorHandler),
    /// The error handler of the command tree.
    TreeError(fn() -> AppErrorHandler),
    /// The `setup` function of an extension, with the path of its module.
    Setup(&'static str, fn() -> Handler),
    /// The `teardown` function of an extension, with the path of its module.
    Teardown(&'static str, fn() -> Handler),
    /// A background loop. There is one per function in the whole program.
    Loop(fn() -> Result<AnyLoop>),
    /// Something that runs before or after a loop or handles its errors, with the function of the loop.
    LoopHook(fn() -> TypeId, fn(&AnyLoop)),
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

/// Builds the command that belongs to a function, with everything that other attributes add to it.
pub(crate) fn command_for(function: TypeId) -> Option<Result<Command>> {
    inventory::iter::<Registration>().find_map(|r| match &r.item {
        Item::Command(build, _) if (r.function)() == function => Some(finish(build())),
        _ => None,
    })
}

fn finish(command: Result<Command>) -> Result<Command> {
    let command = command?;
    let Some(function) = command.function() else { return Ok(command) };
    for registration in inventory::iter::<Registration>() {
        match &registration.item {
            Item::CommandError(command_, handler) if command_() == function => {
                command.set_error_handler(handler());
            }
            Item::BeforeInvoke(Some(command_), hook) if command_() == function => {
                command.set_before_invoke(hook());
            }
            Item::AfterInvoke(Some(command_), hook) if command_() == function => {
                command.set_after_invoke(hook());
            }
            Item::Command(build, Some(parent)) if parent() == function => {
                add_child(&command, finish(build())?)?;
            }
            Item::AppCommand(build, Some(parent)) if parent().is_function(function) => {
                add_app_child(&command, finish_app_command(build())?)?;
            }
            _ => {}
        }
    }
    Ok(command)
}

/// Builds the application command that belongs to a function, with its error handler.
pub(crate) fn app_command_for(function: TypeId) -> Option<Result<AnyCommand>> {
    inventory::iter::<Registration>().find_map(|r| match &r.item {
        Item::AppCommand(build, _) if (r.function)() == function => Some(finish_app_command(build())),
        _ => None,
    })
}

fn finish_app_command(command: Result<AnyCommand>) -> Result<AnyCommand> {
    let command = command?;
    for registration in inventory::iter::<Registration>() {
        if let Item::AppCommandError(function, handler) = &registration.item
            && command.function() == Some(function())
        {
            command.set_error_handler(handler());
        }
    }
    Ok(command)
}

/// Adds a command that registered itself, with the group it is in. The group is a `static` that several bots
/// can share, so the command may be in it already.
fn add_app_command(tree: &CommandTree, command: AnyCommand, parent: Option<AppGroup>) -> Result<()> {
    let Some(parent) = parent else { return tree.inner.add_registered(command) };
    let added = || parent.commands().iter().any(|child| child.function() == command.function());
    if !added()
        && let Err(error) = parent.add_command(&command)
        // Another bot can have added it in between.
        && !added()
    {
        return Err(error);
    }
    tree.inner.add_registered(AnyCommand::Group(parent))
}

/// Puts a command that was made with `parent = ...` into its group.
pub fn add_child(parent: &Command, child: Command) -> Result<()> {
    let Some(group) = parent.as_group() else {
        let name = child.name();
        return Err(Error::type_(format!("command {name} has the parent {parent}, which is not a group")));
    };
    group.add_command(child)
}

/// Puts a command that is only a slash command into a hybrid group.
pub fn add_app_child(parent: &Command, child: impl Into<AnyCommand>) -> Result<()> {
    let Some(AnyCommand::Group(group)) = parent.app_command() else {
        return Err(Error::type_(format!("command {parent} is not a hybrid group with a slash command")));
    };
    group.add_command(child.into())
}

/// What `parent = ...` of an application command names.
pub enum AppParent {
    /// A group of application commands.
    Group(AppGroup),
    /// The function of a hybrid group.
    Function(TypeId),
}

impl AppParent {
    fn is_function(&self, function: TypeId) -> bool {
        matches!(self, Self::Function(parent) if *parent == function)
    }
}

/// What can be the `parent` of an application command. `Marker` keeps the implementations apart.
#[diagnostic::on_unimplemented(
    message = "this cannot be the parent of an application command",
    note = "use a `static` with an `app_commands::Group`, or the function of a `#[bot::hybrid_group]`"
)]
pub trait IntoAppParent<Marker> {
    /// Finds out which of the two it is.
    fn app_parent(&self) -> AppParent;
}

impl IntoAppParent<()> for AppGroup {
    fn app_parent(&self) -> AppParent {
        AppParent::Group(self.clone())
    }
}

impl<F: Fn() -> AppGroup> IntoAppParent<()> for std::sync::LazyLock<AppGroup, F> {
    fn app_parent(&self) -> AppParent {
        AppParent::Group(AppGroup::clone(self))
    }
}

impl<Marker, F: FnItem<Marker>> IntoAppParent<(Marker,)> for F {
    fn app_parent(&self) -> AppParent {
        AppParent::Function(TypeId::of::<F>())
    }
}

/// The functions of an extension.
pub(crate) struct Extension {
    pub(crate) module: &'static str,
    pub(crate) setup: Option<Handler>,
    pub(crate) teardown: Option<Handler>,
}

/// Finds an extension by the path of its module inside its crate, with dots. An extension in the root of a
/// crate has the name of the crate.
pub(crate) fn extension(name: &str) -> Option<Extension> {
    let mut found: Option<Extension> = None;
    for registration in inventory::iter::<Registration>() {
        let (module, setup, teardown) = match &registration.item {
            Item::Setup(module, handler) => (*module, Some(handler()), None),
            Item::Teardown(module, handler) => (*module, None, Some(handler())),
            _ => continue,
        };
        let path = module.replace("::", ".");
        if path != name && path.split_once('.').is_none_or(|(_, inside)| inside != name) {
            continue;
        }
        let extension = found.get_or_insert(Extension { module, setup: None, teardown: None });
        if extension.module == module {
            extension.setup = extension.setup.take().or(setup);
            extension.teardown = extension.teardown.take().or(teardown);
        }
    }
    found
}

/// Builds the loop that belongs to a function, with its hooks.
pub(crate) fn loop_for(function: TypeId) -> Option<Result<AnyLoop>> {
    let built = inventory::iter::<Registration>().find_map(|r| match &r.item {
        Item::Loop(build) if (r.function)() == function => Some(build()),
        _ => None,
    })?;
    if let Ok(built) = &built {
        for registration in inventory::iter::<Registration>() {
            if let Item::LoopHook(target, attach) = &registration.item
                && target() == function
            {
                attach(built);
            }
        }
    }
    Some(built)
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
            _ => {}
        }
    }
}

pub(crate) fn register_client(client: &Client) {
    register_events(client, Target::Client);
}

/// Without this, a command whose parent is an ordinary function would be missing without a word.
fn check_parent(bot: &Bot, parent: TypeId) {
    let is_command = |r: &Registration| matches!(r.item, Item::Command(..)) && (r.function)() == parent;
    if !inventory::iter::<Registration>().any(is_command) {
        bot.fail_startup(Error::type_("the `parent` of a command is a function that is not a command"));
    }
}

pub(crate) fn register_all(bot: &Bot) {
    register_events(bot, Target::Bot);
    for registration in inventory::iter::<Registration>().filter(|r| r.target == Target::Bot) {
        match &registration.item {
            Item::Command(build, None) => match finish(build()) {
                Ok(command) => bot.add_registered(command),
                Err(error) => bot.fail_startup(error),
            },
            // `finish` adds these to the command that is their parent.
            Item::Command(_, Some(parent)) => check_parent(bot, parent()),
            Item::AppCommand(build, parent) => {
                let parent = match parent.map(|parent| parent()) {
                    Some(AppParent::Function(parent)) => {
                        check_parent(bot, parent);
                        continue;
                    }
                    Some(AppParent::Group(group)) => Some(group),
                    None => None,
                };
                let added = finish_app_command(build())
                    .and_then(|command| add_app_command(&bot.tree(), command, parent));
                if let Err(error) = added {
                    bot.fail_startup(error);
                }
            }
            Item::TreeError(handler) => bot.tree().set_error_handler(handler()),
            Item::Check(check, call_once) => bot.add_check(check(), *call_once),
            Item::BeforeInvoke(None, hook) => *bot.inner.before_invoke.write() = Some(hook()),
            Item::AfterInvoke(None, hook) => *bot.inner.after_invoke.write() = Some(hook()),
            _ => {}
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
pub fn event_handler<E: crate::events::Event, Fut>(
    call: impl Fn(Client, E::Args) -> Fut + Send + Sync + 'static,
) -> Handler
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
