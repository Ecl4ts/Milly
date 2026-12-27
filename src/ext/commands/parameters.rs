//! What a command knows about its parameters.

use std::any::Any;
use std::fmt;
use std::sync::Arc;

use super::context::Context;
use super::converter::{CommandParameter, ParameterType};
use super::errors::{BadArgument, CheckFailure, CommandError};
use crate::abc::Snowflake as _;
use crate::channel::{MessageableChannel, StageChannel, TextChannel, VoiceChannel};
use crate::internal::BoxFuture;
use crate::member::MemberOrUser;
use crate::{Guild, Member, Thread, User};

pub(crate) type AnyArg = Box<dyn Any + Send + Sync>;
type Transform = fn(Context, Parameter) -> BoxFuture<'static, Result<AnyArg, CommandError>>;
type Default_ = Arc<dyn Fn(&Context) -> Result<AnyArg, CommandError> + Send + Sync>;

/// How a parameter takes its input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ParameterKind {
    /// One argument.
    Positional,
    /// The rest of the message, from `#[rest]`. discord.py writes this as `*, text`.
    KeywordOnly,
    /// All remaining arguments, as a `Vec<T>`. discord.py writes this as `*args`.
    VarPositional,
}

#[derive(Clone)]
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
        let type_ = T::parameter_type();
        Self(Arc::new(Inner {
            name,
            kind: if type_.variadic { ParameterKind::VarPositional } else { ParameterKind::Positional },
            type_,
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
        change(Arc::make_mut(&mut self.0));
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
            p.default = Some(Arc::new(move |ctx| Ok(Box::new(value(ctx)))));
            p.displayed_default = Some(displayed.to_owned());
        })
    }

    /// Uses a [`ContextDefault`] when the argument is left out.
    #[must_use]
    pub fn context_default<T: CommandParameter, D: ContextDefault<T>>(self, _default: D) -> Self {
        self.edit(|p| {
            p.default = Some(Arc::new(|ctx| Ok(Box::new(D::get(ctx)?))));
            p.displayed_default = Some(D::DISPLAYED.to_owned());
        })
    }

    /// Changes how help shows the default. An empty text hides it.
    #[must_use]
    pub fn displayed_default_as(self, text: &str) -> Self {
        self.edit(|p| p.displayed_default = Some(text.to_owned()).filter(|text| !text.is_empty()))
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
    pub fn name(&self) -> &'static str {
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

    /// Whether the parameter has no default.
    ///
    /// As in discord.py, this is `true` for an `Option<T>` without one, although the argument may be
    /// left out: see [`ParameterType::optional`].
    pub fn required(&self) -> bool {
        self.0.default.is_none()
    }

    /// The default as help shows it.
    pub fn displayed_default(&self) -> Option<&str> {
        self.0.displayed_default.as_deref()
    }

    /// The text shown in the command's help.
    pub fn get_description(&self) -> Option<&str> {
        self.0.description.as_deref()
    }

    pub(crate) fn get_default(&self, ctx: &Context) -> Option<Result<AnyArg, CommandError>> {
        self.0.default.as_ref().map(|default| default(ctx))
    }

    /// The default as a `T`, for types that fall back to it.
    pub(crate) fn default_as<T: 'static>(&self, ctx: &Context) -> Option<Result<T, CommandError>> {
        let value = self.get_default(ctx)?;
        value.map(|value| value.downcast::<T>().ok().map(|value| *value)).transpose()
    }

    /// How the parameter is shown in the signature of its command.
    pub(crate) fn signature(&self, require_var_positional: bool) -> String {
        let type_ = self.type_();
        let mut name = self.displayed_name().to_owned();
        if type_.attachment {
            return match (type_.optional, type_.greedy) {
                (true, _) => format!("[{name} (upload a file)]"),
                (_, true) => format!("[{name} (upload files)]..."),
                _ => format!("<{name} (upload a file)>"),
            };
        }
        if !type_.literals.is_empty() {
            name = type_.literals.join("|");
        }
        if !self.required() {
            return match self.displayed_default() {
                Some(default) if type_.greedy => format!("[{name}={default}]..."),
                Some(default) => format!("[{name}={default}]"),
                None => format!("[{name}]"),
            };
        }
        match self.kind() {
            ParameterKind::VarPositional if require_var_positional => format!("<{name}...>"),
            ParameterKind::VarPositional => format!("[{name}...]"),
            _ if type_.greedy => format!("[{name}]..."),
            _ if type_.optional => format!("[{name}]"),
            _ => format!("<{name}>"),
        }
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

/// A default that depends on the context, for `#[default(...)]`.
///
/// [`Author`], [`CurrentChannel`] and [`CurrentGuild`] are such defaults, and you can write more.
///
/// ```
/// use discord::prelude::*;
///
/// #[bot::command]
/// async fn avatar(ctx: Context, #[default(commands::Author)] user: User) {
///     ctx.send(user.display_avatar().url()).await?;
/// }
/// ```
pub trait ContextDefault<T>: 'static {
    /// How help shows the default.
    const DISPLAYED: &'static str;
    /// Gets the value.
    fn get(ctx: &Context) -> Result<T, CommandError>;
}

/// The default `ctx.author`. In direct messages it does not work for a parameter of type `Member`.
#[derive(Clone, Copy, Debug)]
pub struct Author;

/// The default `ctx.channel`.
#[derive(Clone, Copy, Debug)]
pub struct CurrentChannel;

/// The default `ctx.guild`. Outside of guilds the command fails with
/// [`CheckFailure::NoPrivateMessage`].
#[derive(Clone, Copy, Debug)]
pub struct CurrentGuild;

impl ContextDefault<MemberOrUser> for Author {
    const DISPLAYED: &'static str = "<you>";
    fn get(ctx: &Context) -> Result<MemberOrUser, CommandError> {
        Ok(ctx.author.clone())
    }
}

impl ContextDefault<User> for Author {
    const DISPLAYED: &'static str = "<you>";
    fn get(ctx: &Context) -> Result<User, CommandError> {
        Ok(ctx.author.to_user())
    }
}

impl ContextDefault<Member> for Author {
    const DISPLAYED: &'static str = "<you>";
    fn get(ctx: &Context) -> Result<Member, CommandError> {
        ctx.author.as_member().cloned().ok_or_else(|| CheckFailure::NoPrivateMessage.into())
    }
}

impl ContextDefault<MessageableChannel> for CurrentChannel {
    const DISPLAYED: &'static str = "<this channel>";
    fn get(ctx: &Context) -> Result<MessageableChannel, CommandError> {
        Ok(ctx.channel.clone())
    }
}

macro_rules! current_channel {
    ($($variant:ident => $t:ident),*) => { $(
        impl ContextDefault<$t> for CurrentChannel {
            const DISPLAYED: &'static str = "<this channel>";
            fn get(ctx: &Context) -> Result<$t, CommandError> {
                match &ctx.channel {
                    MessageableChannel::$variant(channel) => Ok(channel.clone()),
                    other => Err(BadArgument::ChannelNotFound { argument: other.id().to_string() }.into()),
                }
            }
        }
    )* };
}
current_channel!(Text => TextChannel, Voice => VoiceChannel, Stage => StageChannel, Thread => Thread);

impl ContextDefault<Guild> for CurrentGuild {
    const DISPLAYED: &'static str = "<this server>";
    fn get(ctx: &Context) -> Result<Guild, CommandError> {
        ctx.guild.clone().ok_or_else(|| CheckFailure::NoPrivateMessage.into())
    }
}
