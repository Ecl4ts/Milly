//! Turning text into values.

use std::collections::BTreeMap;

use super::StringView;
use super::context::Context;
use super::errors::{BadArgument, CommandError};
use super::parameters::{Parameter, ParameterKind};
use crate::Attachment;
use crate::app_commands::OptionValue;
use crate::app_commands::transformers::{ParameterInfo, SlashParameter};
use crate::errors::Error;

/// Converts an argument into a value, like a `Converter` class in discord.py.
///
/// ```
/// use discord::prelude::*;
/// use discord::commands::{BadArgument, Converter};
///
/// struct Even(i64);
///
/// impl Converter for Even {
///     async fn convert(_ctx: &Context, argument: &str) -> discord::Result<Self> {
///         match argument.parse() {
///             Ok(n) if n % 2 == 0 => Ok(Even(n)),
///             _ => Err(BadArgument::Message(format!("{argument} is not an even number")).into()),
///         }
///     }
/// }
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be converted from an argument",
    label = "this type does not implement `Converter`",
    note = "implement `discord::commands::Converter` for it"
)]
pub trait Converter: Sized + Send + Sync + 'static {
    /// Converts the argument.
    fn convert(ctx: &Context, argument: &str) -> impl Future<Output = crate::Result<Self>> + Send;

    /// What help shows about the type.
    #[doc(hidden)]
    fn type_info() -> ParameterType {
        ParameterType::new(short_name::<Self>())
    }

    /// The value for an argument that was left out, for flags that are all optional.
    #[doc(hidden)]
    fn construct_default(_ctx: &Context) -> impl Future<Output = Option<crate::Result<Self>>> + Send {
        async { None }
    }

    /// The value from an option of a hybrid command that was used as a slash command. Types that Discord
    /// has no option type for are text there.
    #[doc(hidden)]
    fn from_option(ctx: &Context, given: Given) -> impl Future<Output = crate::Result<Self>> + Send {
        async move {
            match given {
                Given::Value(value) => {
                    let argument = value.to_string();
                    ctx.set_current_argument(Some(argument.clone()));
                    Self::convert(ctx, &argument).await
                }
                Given::Flags(_) => Err(Error::type_("only a flag converter takes flags")),
            }
        }
    }
}

/// What the user entered for a parameter of a hybrid command that was used as a slash command.
#[doc(hidden)]
#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant, reason = "there is one at a time for each running command")]
pub enum Given {
    Value(OptionValue),
    Flags(BTreeMap<String, Vec<String>>),
}

/// How a type looks as the option of a slash command. Always equal, because function pointers cannot be
/// compared.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct OptionType(pub(crate) fn() -> crate::Result<ParameterInfo>);

impl PartialEq for OptionType {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for OptionType {}

/// `Converter::from_option` of the types that Discord has an option type for.
#[doc(hidden)]
pub async fn native_option<T: SlashParameter>(ctx: &Context, given: Given) -> crate::Result<T> {
    match (given, &ctx.interaction) {
        (Given::Value(value), Some(interaction)) => {
            T::from_value(interaction.clone(), value, Vec::new()).await.map_err(Error::from)
        }
        _ => Err(Error::type_("a slash command option needs an interaction and a single value")),
    }
}

/// The two hidden methods of [`Converter`] for a type that Discord has an option type for.
macro_rules! native {
    () => {
        fn type_info() -> $crate::commands::ParameterType {
            $crate::commands::ParameterType::new($crate::ext::commands::converter::short_name::<Self>())
                .native::<Self>()
        }

        async fn from_option(
            ctx: &Context,
            given: $crate::ext::commands::converter::Given,
        ) -> $crate::Result<Self> {
            $crate::ext::commands::converter::native_option(ctx, given).await
        }
    };
}
pub(crate) use native;

/// What help and error messages know about a parameter's type.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ParameterType {
    /// The name of the type, without its path.
    pub name: &'static str,
    /// Whether the type itself allows the argument to be missing, like `Option`.
    pub optional: bool,
    /// Whether it takes as many arguments as it can, like [`Greedy`].
    pub greedy: bool,
    /// Whether it takes all remaining arguments, like `Vec`.
    pub variadic: bool,
    /// Whether it takes uploaded files instead of text.
    pub attachment: bool,
    /// The accepted values, if they are fixed, as help shows them.
    pub literals: Vec<String>,
    /// The flags, if this is a [`FlagConverter`](super::FlagConverter).
    pub flags: Option<&'static [super::Flag]>,
    /// The option type in a slash command, if it is not text.
    #[doc(hidden)]
    pub option: Option<OptionType>,
}

impl ParameterType {
    /// Describes a type that takes one argument.
    pub fn new(name: &'static str) -> Self {
        Self {
            name,
            optional: false,
            greedy: false,
            variadic: false,
            attachment: false,
            literals: Vec::new(),
            flags: None,
            option: None,
        }
    }

    /// Marks a type that Discord has an option type for.
    #[doc(hidden)]
    pub fn native<T: SlashParameter>(mut self) -> Self {
        self.option = Some(OptionType(T::info));
        self
    }

    /// How a parameter or flag of this type looks as the option of a slash command.
    pub(crate) fn option_info(&self) -> crate::Result<ParameterInfo> {
        if self.variadic || self.name == "tuple" || self.name == "HashMap" {
            return Err(Error::type_(format!(
                "unsupported parameter type in a hybrid command: {}",
                self.name
            )));
        }
        if self.greedy && self.attachment {
            return Err(Error::type_("discord.Attachment with Greedy is not supported in hybrid commands"));
        }
        match self.option {
            Some(OptionType(info)) if !self.greedy => info(),
            _ => <String as SlashParameter>::info(),
        }
    }
}

pub(crate) fn short_name<T>() -> &'static str {
    let name = std::any::type_name::<T>();
    match name.split('<').next().and_then(|n| n.rsplit("::").next()).unwrap_or(name) {
        // These names end up in messages to the bot's users, so they are discord.py's.
        "i8" | "i16" | "i32" | "i64" | "i128" | "isize" | "u8" | "u16" | "u32" | "u64" | "u128" | "usize" => {
            "int"
        }
        "f32" | "f64" => "float",
        "String" => "str",
        name => name,
    }
}

/// Types that can be parameters of a command.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be a parameter of a command",
    label = "unsupported parameter type",
    note = "implement `discord::commands::Converter` for it, or use `Option<T>`, `Vec<T>` or `Greedy<T>` around a type that does"
)]
pub trait CommandParameter: Sized + Send + Sync + 'static {
    #[doc(hidden)]
    fn parameter_type() -> ParameterType;
    #[doc(hidden)]
    fn transform(ctx: &Context, param: &Parameter)
    -> impl Future<Output = Result<Self, CommandError>> + Send;
}

/// Converts text like the command framework does: an error that is not a [`CommandError`] becomes a
/// [`CommandError::ConversionError`].
pub async fn run_converters<T: Converter>(ctx: &Context, argument: &str) -> Result<T, CommandError> {
    T::convert(ctx, argument).await.map_err(to_command_error::<T>)
}

pub(crate) fn to_command_error<T: Converter>(error: Error) -> CommandError {
    match error {
        Error::CommandError(error) => *error,
        Error::AppCommandError(error) => super::hybrid::hybrid_error(*error),
        original => CommandError::ConversionError { converter: short_name::<T>(), original: original.into() },
    }
}

fn current_parameter<T: Converter>(ctx: &Context) -> Parameter {
    ctx.current_parameter().unwrap_or_else(|| Parameter::new::<T>("argument"))
}

/// The error of a `Union` when no type fits.
#[doc(hidden)]
pub fn bad_union<T: Converter>(
    ctx: &Context,
    converters: Vec<&'static str>,
    errors: Vec<CommandError>,
) -> Error {
    CommandError::BadUnionArgument { param: current_parameter::<T>(ctx), converters, errors }.into()
}

/// The error of a `Literal` when no value fits.
#[doc(hidden)]
pub fn bad_literal<T: Converter>(
    ctx: &Context,
    literals: &[&str],
    errors: Vec<CommandError>,
    argument: &str,
) -> Error {
    CommandError::BadLiteralArgument {
        param: current_parameter::<T>(ctx),
        literals: literals.iter().map(|&literal| literal.to_owned()).collect(),
        errors,
        argument: argument.to_owned(),
    }
    .into()
}

/// Reads the text for a parameter. `None` at the end of the message.
fn next_argument(ctx: &Context, param: &Parameter) -> Result<Option<String>, CommandError> {
    let rest = param.kind() == ParameterKind::KeywordOnly;
    let raw = rest && ctx.command().is_some_and(|command| command.rest_is_raw());
    let argument = {
        let mut view = ctx.view();
        if !raw {
            view.skip_ws();
        }
        let previous = view.index;
        if view.eof() {
            return Ok(None);
        }
        let argument = match (rest, raw) {
            (true, true) => view.read_rest(),
            (true, false) => view.read_rest().trim().to_owned(),
            _ => view.get_quoted_word()?.unwrap_or_default(),
        };
        view.previous = previous;
        argument
    };
    ctx.set_current_argument(Some(argument.clone()));
    Ok(Some(argument))
}

impl<T: Converter> CommandParameter for T {
    fn parameter_type() -> ParameterType {
        T::type_info()
    }

    async fn transform(ctx: &Context, param: &Parameter) -> Result<Self, CommandError> {
        if let Some(given) = ctx.take_given() {
            return T::from_option(ctx, given).await.map_err(to_command_error::<T>);
        }
        if let Some(argument) = next_argument(ctx, param)? {
            return run_converters(ctx, &argument).await;
        }
        match T::construct_default(ctx).await {
            Some(value) => value.map_err(to_command_error::<T>),
            None => Err(CommandError::MissingRequiredArgument { param: param.clone() }),
        }
    }
}

impl<T: Converter> CommandParameter for Option<T> {
    fn parameter_type() -> ParameterType {
        ParameterType { optional: true, ..T::type_info() }
    }

    async fn transform(ctx: &Context, param: &Parameter) -> Result<Self, CommandError> {
        match ctx.take_given() {
            Some(Given::Flags(flags)) if flags.is_empty() => return Ok(None),
            Some(given) => return T::from_option(ctx, given).await.map(Some).map_err(to_command_error::<T>),
            None => {}
        }
        let start = ctx.view().index;
        let error = match next_argument(ctx, param) {
            Ok(None) => return Ok(None),
            Ok(Some(argument)) => match run_converters::<T>(ctx, &argument).await {
                Ok(value) => return Ok(Some(value)),
                Err(error) => error,
            },
            Err(error) => error,
        };
        if param.kind() == ParameterKind::KeywordOnly {
            return Err(CommandError::BadUnionArgument {
                param: param.clone(),
                converters: vec![short_name::<T>(), "NoneType"],
                errors: vec![error],
            });
        }
        // The argument may be meant for the next parameter.
        ctx.view().index = start;
        param.default_as(ctx).unwrap_or(Ok(None))
    }
}

/// `*args` in discord.py.
impl<T: Converter> CommandParameter for Vec<T> {
    fn parameter_type() -> ParameterType {
        ParameterType { variadic: true, ..T::type_info() }
    }

    async fn transform(ctx: &Context, param: &Parameter) -> Result<Self, CommandError> {
        let mut values = Vec::new();
        while let Some(argument) = next_argument(ctx, param)? {
            values.push(run_converters(ctx, &argument).await?);
        }
        Ok(values)
    }
}

/// Converts arguments until one does not fit. That one is left for the next parameter.
///
/// ```
/// use discord::prelude::*;
///
/// #[bot::command]
/// async fn slap(ctx: Context, members: commands::Greedy<Member>, #[rest] reason: String) {
///     let slapped: Vec<_> = members.iter().map(|member| member.name.as_str()).collect();
///     ctx.send(format!("{} just got slapped for {reason}", slapped.join(", "))).await?;
/// }
/// ```
///
/// With `Greedy<Attachment>`, it takes all remaining files of the message.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Greedy<T>(pub Vec<T>);

impl<T> std::ops::Deref for Greedy<T> {
    type Target = Vec<T>;
    fn deref(&self) -> &Vec<T> {
        &self.0
    }
}

impl<T> IntoIterator for Greedy<T> {
    type Item = T;
    type IntoIter = std::vec::IntoIter<T>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl<T: Converter> CommandParameter for Greedy<T> {
    fn parameter_type() -> ParameterType {
        ParameterType { greedy: true, ..T::type_info() }
    }

    async fn transform(ctx: &Context, param: &Parameter) -> Result<Self, CommandError> {
        let mut values = Vec::new();
        if let Some(Given::Value(value)) = ctx.take_given() {
            let mut view = StringView::new(value.to_string());
            while let Some(argument) = super::flags::next_word(&mut view)? {
                ctx.set_current_argument(Some(argument.clone()));
                values.push(run_converters(ctx, &argument).await?);
            }
            return Ok(Self(values));
        }
        loop {
            let start = ctx.view().index;
            let value = match next_argument(ctx, param) {
                Ok(None) => break,
                Ok(Some(argument)) => run_converters(ctx, &argument).await,
                Err(error) => Err(error),
            };
            match value {
                Ok(value) => values.push(value),
                Err(_) => {
                    ctx.view().index = start;
                    break;
                }
            }
        }
        if values.is_empty()
            && let Some(default) = param.default_as(ctx)
        {
            return default;
        }
        Ok(Self(values))
    }
}

/// The next uploaded file of the message.
impl CommandParameter for Attachment {
    fn parameter_type() -> ParameterType {
        ParameterType { attachment: true, ..ParameterType::new("Attachment").native::<Self>() }
    }

    async fn transform(ctx: &Context, param: &Parameter) -> Result<Self, CommandError> {
        if let Some(given) = ctx.take_given() {
            return native_option(ctx, given).await.map_err(|error| CommandError::ConversionError {
                converter: "Attachment",
                original: error.into(),
            });
        }
        ctx.next_attachment().ok_or_else(|| CommandError::MissingRequiredAttachment { param: param.clone() })
    }
}

impl CommandParameter for Option<Attachment> {
    fn parameter_type() -> ParameterType {
        ParameterType { optional: true, ..Attachment::parameter_type() }
    }

    async fn transform(ctx: &Context, param: &Parameter) -> Result<Self, CommandError> {
        if let Some(Given::Value(OptionValue::Attachment(attachment))) = ctx.take_given() {
            return Ok(Some(attachment));
        }
        match ctx.next_attachment() {
            Some(attachment) => Ok(Some(attachment)),
            None => param.default_as(ctx).unwrap_or(Ok(None)),
        }
    }
}

impl CommandParameter for Greedy<Attachment> {
    fn parameter_type() -> ParameterType {
        ParameterType { greedy: true, ..Attachment::parameter_type() }
    }

    async fn transform(ctx: &Context, _param: &Parameter) -> Result<Self, CommandError> {
        Ok(Self(std::iter::from_fn(|| ctx.next_attachment()).collect()))
    }
}

impl Converter for String {
    native!();

    async fn convert(_ctx: &Context, argument: &str) -> crate::Result<Self> {
        Ok(argument.to_owned())
    }
}

/// Understands `yes`/`no`, `y`/`n`, `true`/`false`, `t`/`f`, `1`/`0`, `enable`/`disable` and `on`/`off`.
impl Converter for bool {
    native!();

    async fn convert(_ctx: &Context, argument: &str) -> crate::Result<Self> {
        let lowered = argument.to_lowercase();
        match lowered.as_str() {
            "yes" | "y" | "true" | "t" | "1" | "enable" | "on" => Ok(true),
            "no" | "n" | "false" | "f" | "0" | "disable" | "off" => Ok(false),
            _ => Err(BadArgument::BadBoolArgument { argument: lowered }.into()),
        }
    }
}

macro_rules! numbers {
    ($($t:ty),* ; $native:tt) => { $(
        impl Converter for $t {
            numbers!(@$native);

            async fn convert(ctx: &Context, argument: &str) -> crate::Result<Self> {
                argument.trim().parse().map_err(|_| {
                    let param = ctx.current_parameter().map(|p| p.displayed_name().to_owned()).unwrap_or_default();
                    BadArgument::Message(format!("Converting to \"{}\" failed for parameter \"{param}\".", short_name::<$t>())).into()
                })
            }
        }
    )* };
    (@native) => { native!(); };
    // These do not fit in the numbers of a slash command.
    (@text) => {};
}
numbers!(i8, i16, i32, i64, u8, u16, u32, u64, usize, f32, f64; native);
numbers!(i128, isize, u128; text);
