//! Commands.

use std::any::TypeId;
use std::collections::VecDeque;
use std::fmt;
use std::sync::Arc;

use super::context::Context;
use super::errors::CommandError;
use super::parameters::{AnyArg, Parameter};
use crate::errors::{Error, Result};
use crate::events::guarded;
use crate::internal::{BoxFuture, RwLock};

pub(crate) type Callback = Arc<dyn Fn(Context, Arguments) -> BoxFuture<'static, Result<()>> + Send + Sync>;
pub(crate) type CommandErrorHandler =
    Arc<dyn Fn(Context, CommandError) -> BoxFuture<'static, Result<()>> + Send + Sync>;

/// The converted arguments, handed to the function in order. Used by generated code.
#[doc(hidden)]
pub struct Arguments(pub(crate) VecDeque<AnyArg>);

impl Arguments {
    /// Takes the next argument, in the order of the parameters.
    pub fn take<T: 'static>(&mut self) -> Result<T> {
        let value = self.0.pop_front().ok_or_else(|| Error::type_("a command got too few arguments"))?;
        let value =
            value.downcast::<T>().map_err(|_| Error::type_("a command got an argument of the wrong type"))?;
        Ok(*value)
    }
}

struct Inner {
    name: String,
    help: Option<String>,
    aliases: Vec<String>,
    params: Vec<Parameter>,
    callback: Callback,
    /// Identifies the function the command was made from.
    function: Option<TypeId>,
    on_error: RwLock<Option<CommandErrorHandler>>,
}

/// A command. Cloning it is cheap, and clones are the same command.
#[derive(Clone)]
pub struct Command(Arc<Inner>);

impl Command {
    /// Builds a command. This is what the `command` attribute generates.
    #[doc(hidden)]
    pub fn __new<Fut>(
        name: &str,
        function: TypeId,
        callback: impl Fn(Context, Arguments) -> Fut + Send + Sync + 'static,
        params: Vec<Parameter>,
        help: Option<&str>,
        aliases: &[&str],
    ) -> Self
    where
        Fut: Future<Output = Result<()>> + Send + 'static,
    {
        Self(Arc::new(Inner {
            name: name.to_owned(),
            help: help.map(str::to_owned),
            aliases: aliases.iter().map(|a| (*a).to_owned()).collect(),
            params,
            callback: Arc::new(move |ctx, args| Box::pin(callback(ctx, args))),
            function: Some(function),
            on_error: RwLock::new(None),
        }))
    }

    /// The name of the command.
    pub fn name(&self) -> &str {
        &self.0.name
    }

    /// The long help text, taken from the doc comment.
    pub fn help(&self) -> Option<&str> {
        self.0.help.as_deref()
    }

    /// Other names for the command.
    pub fn aliases(&self) -> &[String] {
        &self.0.aliases
    }

    /// The parameters of the command.
    pub fn clean_params(&self) -> &[Parameter] {
        &self.0.params
    }

    pub(crate) fn function(&self) -> Option<TypeId> {
        self.0.function
    }

    pub(crate) fn set_error_handler(&self, handler: CommandErrorHandler) {
        *self.0.on_error.write() = Some(handler);
    }

    async fn parse_arguments(&self, ctx: &Context) -> Result<Arguments, CommandError> {
        let mut args = VecDeque::with_capacity(self.0.params.len());
        for param in &self.0.params {
            ctx.set_current_parameter(Some(param.clone()));
            let empty = {
                let mut view = ctx.view();
                view.skip_ws();
                view.eof()
            };
            let value = match param.get_default(ctx).filter(|_| empty) {
                Some(default) => default,
                None => param.transform(ctx).await?,
            };
            args.push_back(value);
        }
        ctx.set_current_parameter(None);
        Ok(Arguments(args))
    }

    pub(crate) async fn invoke(&self, ctx: &Context) -> Result<(), CommandError> {
        let args = self.parse_arguments(ctx).await?;
        guarded((self.0.callback)(ctx.clone(), args)).await.map_err(|error| {
            ctx.set_command_failed();
            match error {
                Error::CommandError(error) => *error,
                original => CommandError::CommandInvokeError { original: original.into() },
            }
        })
    }

    /// Hands an error to the command's own handler, then to `on_command_error`.
    pub(crate) async fn dispatch_error(&self, ctx: &Context, error: CommandError) {
        ctx.set_command_failed();
        let handler = self.0.on_error.read().clone();
        let handled = handler.is_some();
        if let Some(handler) = handler {
            let client = ctx.bot.client.clone();
            client.state.dispatcher.spawn(&client, "command_error", handler(ctx.clone(), error.clone()));
        }
        ctx.bot.command_error(ctx, error, handled);
    }
}

impl PartialEq for Command {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for Command {}

impl fmt::Display for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}
impl fmt::Debug for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<Command name={:?}>", self.name())
    }
}

/// Things that can be added to a bot as a command: a [`Command`], or a function with a `command`
/// attribute.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a command",
    note = "functions need `#[bot::command]` or `#[commands::command]`"
)]
pub trait IntoCommand<Marker> {
    /// Gets the command.
    fn into_command(self) -> Result<Command>;
}

impl IntoCommand<()> for Command {
    fn into_command(self) -> Result<Command> {
        Ok(self)
    }
}

impl<M, F: crate::registry::FnItem<M>> IntoCommand<(M,)> for F {
    fn into_command(self) -> Result<Command> {
        crate::registry::command_for(TypeId::of::<F>())
            .ok_or_else(|| Error::type_("this function has no `command` attribute"))
    }
}
