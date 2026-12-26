//! What a command knows about its parameters.

use std::any::Any;
use std::fmt;
use std::sync::Arc;

use super::context::Context;
use super::converter::{CommandParameter, ParameterType};
use super::errors::CommandError;
use crate::internal::BoxFuture;

pub(crate) type AnyArg = Box<dyn Any + Send + Sync>;
type Transform = fn(Context, Parameter) -> BoxFuture<'static, Result<AnyArg, CommandError>>;
type Default_ = Arc<dyn Fn(&Context) -> AnyArg + Send + Sync>;

/// How a parameter takes its input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ParameterKind {
    /// One argument.
    Positional,
    /// The rest of the message, from `#[rest]`. discord.py writes this as `*, text`.
    KeywordOnly,
}

struct Inner {
    name: &'static str,
    kind: ParameterKind,
    type_: ParameterType,
    transform: Transform,
    default: Option<Default_>,
    displayed_default: Option<String>,
    displayed_name: Option<String>,
    description: Option<String>,
}

/// A parameter of a command.
#[derive(Clone)]
pub struct Parameter(Arc<Inner>);

impl Parameter {
    /// Describes a parameter of type `T`.
    pub fn new<T: CommandParameter>(name: &'static str) -> Self {
        Self(Arc::new(Inner {
            name,
            kind: ParameterKind::Positional,
            type_: T::parameter_type(),
            transform: |ctx, param| {
                Box::pin(
                    async move { T::transform(&ctx, &param).await.map(|value| Box::new(value) as AnyArg) },
                )
            },
            default: None,
            displayed_default: None,
            displayed_name: None,
            description: None,
        }))
    }

    fn edit(mut self, change: impl FnOnce(&mut Inner)) -> Self {
        // Parameters are only changed while they are being built, before anyone else holds them.
        if let Some(inner) = Arc::get_mut(&mut self.0) {
            change(inner);
        }
        self
    }

    /// Makes the parameter take the rest of the message.
    #[must_use]
    pub fn rest(self) -> Self {
        self.edit(|p| p.kind = ParameterKind::KeywordOnly)
    }

    /// Sets the value to use when the argument is left out, and how help shows it.
    #[must_use]
    pub fn default<T: CommandParameter>(
        self,
        value: impl Fn(&Context) -> T + Send + Sync + 'static,
        displayed: &str,
    ) -> Self {
        self.edit(|p| {
            p.default = Some(Arc::new(move |ctx| Box::new(value(ctx)) as AnyArg));
            p.displayed_default = Some(displayed.to_owned());
        })
    }

    /// Sets the text shown in the command's help.
    #[must_use]
    pub fn description(self, description: &str) -> Self {
        self.edit(|p| p.description = Some(description.to_owned()))
    }

    /// Sets the name shown to users.
    #[must_use]
    pub fn displayed_name_as(self, name: &str) -> Self {
        self.edit(|p| p.displayed_name = Some(name.to_owned()))
    }

    /// The name of the parameter.
    pub fn name(&self) -> &str {
        self.0.name
    }

    /// The name shown to users.
    pub fn displayed_name(&self) -> &str {
        self.0.displayed_name.as_deref().unwrap_or(self.0.name)
    }

    /// How the parameter takes its input.
    pub fn kind(&self) -> ParameterKind {
        self.0.kind
    }

    /// The type of the parameter.
    pub fn type_(&self) -> &ParameterType {
        &self.0.type_
    }

    /// Whether the argument must be given.
    pub fn required(&self) -> bool {
        self.0.default.is_none() && !self.0.type_.optional
    }

    /// The default as help shows it.
    pub fn displayed_default(&self) -> Option<&str> {
        self.0.displayed_default.as_deref()
    }

    /// The text shown in the command's help.
    pub fn get_description(&self) -> Option<&str> {
        self.0.description.as_deref()
    }

    pub(crate) fn get_default(&self, ctx: &Context) -> Option<AnyArg> {
        self.0.default.as_ref().map(|default| default(ctx))
    }

    pub(crate) async fn transform(&self, ctx: &Context) -> Result<AnyArg, CommandError> {
        (self.0.transform)(ctx.clone(), self.clone()).await
    }
}

impl fmt::Debug for Parameter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<Parameter name={:?} kind={:?} required={}>", self.name(), self.kind(), self.required())
    }
}
