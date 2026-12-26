//! Turning text into values.

use super::context::Context;
use super::errors::{BadArgument, CommandError};
use super::parameters::{Parameter, ParameterKind};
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
}

/// What help and error messages know about a parameter's type.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ParameterType {
    /// The name of the type, without its path.
    pub name: &'static str,
    /// Whether the type itself allows the argument to be missing, like `Option`.
    pub optional: bool,
}

fn short_name<T>() -> &'static str {
    let name = std::any::type_name::<T>();
    name.split('<').next().and_then(|n| n.rsplit("::").next()).unwrap_or(name)
}

/// Types that can be parameters of a command.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be a parameter of a command",
    label = "unsupported parameter type",
    note = "implement `discord::commands::Converter` for it, or use `Option<T>` around a type that does"
)]
pub trait CommandParameter: Sized + Send + Sync + 'static {
    #[doc(hidden)]
    fn parameter_type() -> ParameterType;
    #[doc(hidden)]
    fn transform(ctx: &Context, param: &Parameter)
    -> impl Future<Output = Result<Self, CommandError>> + Send;
}

/// Runs a converter, turning foreign errors into the ones discord.py would raise.
pub(crate) async fn run_converter<T: Converter>(ctx: &Context, argument: &str) -> Result<T, CommandError> {
    T::convert(ctx, argument).await.map_err(|error| match error {
        Error::CommandError(error) => *error,
        original => match original.downcast_ref::<BadArgument>() {
            Some(error) => error.clone().into(),
            None => CommandError::ConversionError { converter: short_name::<T>(), original: original.into() },
        },
    })
}

impl<T: Converter> CommandParameter for T {
    fn parameter_type() -> ParameterType {
        ParameterType { name: short_name::<T>(), optional: false }
    }

    async fn transform(ctx: &Context, param: &Parameter) -> Result<Self, CommandError> {
        let argument = match param.kind() {
            ParameterKind::KeywordOnly => {
                let mut view = ctx.view();
                Some(view.read_rest()).filter(|text| !text.is_empty())
            }
            ParameterKind::Positional => ctx.view().get_quoted_word()?,
        };
        match argument {
            Some(argument) => run_converter(ctx, &argument).await,
            None => Err(CommandError::MissingRequiredArgument { param: param.clone() }),
        }
    }
}

impl<T: Converter> CommandParameter for Option<T> {
    fn parameter_type() -> ParameterType {
        ParameterType { name: short_name::<T>(), optional: true }
    }

    async fn transform(ctx: &Context, param: &Parameter) -> Result<Self, CommandError> {
        let before = ctx.view().clone();
        match T::transform(ctx, param).await {
            Ok(value) => Ok(Some(value)),
            Err(CommandError::MissingRequiredArgument { .. }) => Ok(None),
            Err(error) if error.is_user_input_error() => {
                // The argument may be meant for the next parameter.
                *ctx.view() = before;
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }
}

impl Converter for String {
    async fn convert(_ctx: &Context, argument: &str) -> crate::Result<Self> {
        Ok(argument.to_owned())
    }
}

macro_rules! numbers {
    ($($t:ty => $name:literal),* $(,)?) => { $(
        impl Converter for $t {
            async fn convert(ctx: &Context, argument: &str) -> crate::Result<Self> {
                argument.trim().parse().map_err(|_| {
                    let param = ctx.current_parameter().map(|p| p.displayed_name().to_owned()).unwrap_or_default();
                    BadArgument::Message(format!(concat!("Converting to \"", $name, "\" failed for parameter \"{}\"."), param)).into()
                })
            }
        }
    )* };
}
numbers!(
    i8 => "int", i16 => "int", i32 => "int", i64 => "int", i128 => "int", isize => "int",
    u8 => "int", u16 => "int", u32 => "int", u64 => "int", u128 => "int", usize => "int",
    f32 => "float", f64 => "float",
);
