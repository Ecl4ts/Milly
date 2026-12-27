//! Turning the options of a slash command into the types of the parameters.

use std::marker::PhantomData;
use std::ops::Deref;
use std::sync::Arc;

use super::errors::AppCommandError;
use super::models::{AppCommandChannel, AppCommandThread, Choice, ChoiceValue, Number};
use super::namespace::OptionValue;
use crate::enums::{AppCommandOptionType, ChannelType};
use crate::ext::commands::converter::short_name;
use crate::ext::commands::parameters::AnyArg;
use crate::ext::commands::{Converter, Range, RangeValue, Timestamp};
use crate::internal::BoxFuture;
use crate::member::MemberOrUser;
use crate::{
    Attachment, CategoryChannel, Error, ForumChannel, GuildChannel, Interaction, Member, Result, Role,
    StageChannel, TextChannel, Thread, User, VoiceChannel,
};

/// Makes a type usable as a parameter of a slash command.
///
/// When `Output` is the type itself it can be used as a parameter directly, like discord.py's classes with a
/// `transform` class method. When it is another type, write the parameter as [`Transform`].
///
/// ```
/// use discord::app_commands::{OptionValue, Transformer};
/// use discord::prelude::*;
///
/// struct Point {
///     x: i32,
///     y: i32,
/// }
///
/// impl Transformer for Point {
///     type Output = Self;
///
///     async fn transform(_: &Interaction, value: OptionValue) -> discord::Result<Self> {
///         let text = value.to_string();
///         let (x, y) = text.split_once(',').ok_or(discord::Error::msg("Expected two numbers."))?;
///         Ok(Point { x: x.trim().parse()?, y: y.trim().parse()? })
///     }
/// }
///
/// #[bot::tree::command]
/// async fn graph(interaction: Interaction, #[describe("The point, like 3,4")] point: Point) {
///     interaction.response.send_message(format!("({}, {})", point.x, point.y)).await?;
/// }
/// ```
///
/// An error makes the command fail with [`AppCommandError::TransformerError`], unless it is an
/// [`AppCommandError`] itself.
pub trait Transformer: 'static {
    /// The type that the command gets.
    type Output: Send + 'static;

    /// Whether [`autocomplete`](Self::autocomplete) is used. In discord.py overriding the method is enough.
    const AUTOCOMPLETE: bool = false;

    /// The type of the option that users see. Text by default.
    fn type_() -> AppCommandOptionType {
        AppCommandOptionType::String
    }

    /// Which channels users can pick, if the option is a channel. Empty means all.
    fn channel_types() -> Vec<ChannelType> {
        Vec::new()
    }

    /// The smallest number, or the smallest length of a text.
    fn min_value() -> Option<Number> {
        None
    }

    /// The largest number, or the largest length of a text.
    fn max_value() -> Option<Number> {
        None
    }

    /// The values to choose from. Up to 25; empty means that users can type anything.
    fn choices() -> Vec<Choice> {
        Vec::new()
    }

    /// Turns the value from Discord into the wanted type.
    fn transform(
        interaction: &Interaction,
        value: OptionValue,
    ) -> impl Future<Output = Result<Self::Output>> + Send;

    /// Suggests values while the user types. `current` is what they typed so far.
    fn autocomplete(
        interaction: &Interaction,
        current: String,
    ) -> impl Future<Output = Result<Vec<Choice>>> + Send {
        let _ = (interaction, current);
        async { Ok(Vec::new()) }
    }

    /// Finds mistakes that the compiler cannot.
    #[doc(hidden)]
    fn validate() -> Result<()> {
        Ok(())
    }
}

/// A parameter that goes through the [`Transformer`] `X` and gives a `T`, for types that you cannot
/// implement `Transformer` for.
///
/// ```
/// use discord::app_commands::{OptionValue, Transform, Transformer};
/// use discord::prelude::*;
/// use std::time::Duration;
///
/// struct Minutes;
///
/// impl Transformer for Minutes {
///     type Output = Duration;
///
///     async fn transform(_: &Interaction, value: OptionValue) -> discord::Result<Duration> {
///         Ok(Duration::from_secs(60 * value.to_string().parse::<u64>()?))
///     }
/// }
///
/// #[bot::tree::command]
/// async fn sleep(interaction: Interaction, time: Transform<Duration, Minutes>) {
///     interaction.response.send_message(format!("Good night for {} s", time.as_secs())).await?;
/// }
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Transform<T, X>(pub T, PhantomData<fn() -> X>);

impl<T, X> Deref for Transform<T, X> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: Send + 'static, X: Transformer<Output = T>> Transformer for Transform<T, X> {
    type Output = Self;
    const AUTOCOMPLETE: bool = X::AUTOCOMPLETE;

    fn type_() -> AppCommandOptionType {
        X::type_()
    }
    fn channel_types() -> Vec<ChannelType> {
        X::channel_types()
    }
    fn min_value() -> Option<Number> {
        X::min_value()
    }
    fn max_value() -> Option<Number> {
        X::max_value()
    }
    fn choices() -> Vec<Choice> {
        X::choices()
    }
    async fn transform(interaction: &Interaction, value: OptionValue) -> Result<Self> {
        let text = value.to_string();
        match X::transform(interaction, value).await {
            Ok(value) => Ok(Self(value, PhantomData)),
            Err(error) => Err(failed::<X>(text, error).into()),
        }
    }
    async fn autocomplete(interaction: &Interaction, current: String) -> Result<Vec<Choice>> {
        X::autocomplete(interaction, current).await
    }
    fn validate() -> Result<()> {
        X::validate()
    }
}

/// What an error calls a type.
fn display_name<T>() -> &'static str {
    let name = short_name::<T>();
    name.strip_suffix("Transformer").filter(|name| !name.is_empty()).unwrap_or(name)
}

fn failed<T: Transformer>(value: String, error: Error) -> AppCommandError {
    match error {
        Error::AppCommandError(error) => *error,
        error => AppCommandError::TransformerError {
            value,
            type_: T::type_(),
            transformer: display_name::<T>(),
            original: Some(Arc::new(error)),
        },
    }
}

/// The error for a value of the wrong kind.
#[doc(hidden)]
pub fn mismatch<T: Transformer>(value: &OptionValue) -> Error {
    AppCommandError::TransformerError {
        value: value.to_string(),
        type_: T::type_(),
        transformer: display_name::<T>(),
        original: None,
    }
    .into()
}

pub(crate) type Convert =
    fn(Interaction, OptionValue, Vec<Choice>) -> BoxFuture<'static, Result<AnyArg, AppCommandError>>;
pub(crate) type AutocompleteFn =
    Arc<dyn Fn(Interaction, String) -> BoxFuture<'static, Result<Vec<Choice>>> + Send + Sync>;

/// What a parameter's type says about its option.
#[doc(hidden)]
#[derive(Clone)]
pub struct ParameterInfo {
    pub(crate) type_: AppCommandOptionType,
    pub(crate) channel_types: Vec<ChannelType>,
    pub(crate) choices: Vec<Choice>,
    pub(crate) min_value: Option<Number>,
    pub(crate) max_value: Option<Number>,
    /// Whether the parameter is a [`Choice`], whose choices come from the `choices` attribute.
    pub(crate) is_choice: bool,
    pub(crate) autocomplete: Option<AutocompleteFn>,
    /// Makes the value for an option that was left out.
    pub(crate) missing: Option<fn() -> AnyArg>,
    pub(crate) convert: Convert,
}

/// Types that a parameter of a slash command can have: everything that is its own [`Transformer`], `Option`s of
/// those, and [`Choice`].
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be used as a parameter of a slash command",
    label = "Discord has no option type for this",
    note = "implement `app_commands::Transformer` for it, or derive `commands::Literal` or `app_commands::Union`"
)]
pub trait SlashParameter: Sized + Send + Sync + 'static {
    #[doc(hidden)]
    fn info() -> Result<ParameterInfo>;
    #[doc(hidden)]
    fn from_value(
        interaction: Interaction,
        value: OptionValue,
        choices: Vec<Choice>,
    ) -> impl Future<Output = Result<Self, AppCommandError>> + Send;
}

fn convert<T: SlashParameter>(
    interaction: Interaction,
    value: OptionValue,
    choices: Vec<Choice>,
) -> BoxFuture<'static, Result<AnyArg, AppCommandError>> {
    Box::pin(async move { Ok(Box::new(T::from_value(interaction, value, choices).await?) as AnyArg) })
}

impl<T: Transformer<Output = T> + Send + Sync> SlashParameter for T {
    fn info() -> Result<ParameterInfo> {
        T::validate()?;
        let autocomplete: AutocompleteFn = Arc::new(|interaction, current| {
            Box::pin(async move { T::autocomplete(&interaction, current).await })
        });
        Ok(ParameterInfo {
            type_: T::type_(),
            channel_types: T::channel_types(),
            choices: T::choices(),
            min_value: T::min_value(),
            max_value: T::max_value(),
            is_choice: false,
            autocomplete: T::AUTOCOMPLETE.then_some(autocomplete),
            missing: None,
            convert: convert::<T>,
        })
    }

    async fn from_value(
        interaction: Interaction,
        value: OptionValue,
        _: Vec<Choice>,
    ) -> Result<Self, AppCommandError> {
        let text = value.to_string();
        T::transform(&interaction, value).await.map_err(|error| failed::<T>(text, error))
    }
}

impl<T: SlashParameter> SlashParameter for Option<T> {
    fn info() -> Result<ParameterInfo> {
        Ok(ParameterInfo { missing: Some(|| Box::new(None::<T>)), convert: convert::<Self>, ..T::info()? })
    }

    async fn from_value(
        interaction: Interaction,
        value: OptionValue,
        choices: Vec<Choice>,
    ) -> Result<Self, AppCommandError> {
        T::from_value(interaction, value, choices).await.map(Some)
    }
}

/// The types that a [`Choice`] can hold: `String`, `i64` and `f64`.
pub trait ChoiceType: Transformer<Output = Self> + Sized + Send + Sync {
    #[doc(hidden)]
    fn from_choice(value: &ChoiceValue) -> Option<Self>;
}

impl ChoiceType for String {
    fn from_choice(value: &ChoiceValue) -> Option<Self> {
        match value {
            ChoiceValue::String(value) => Some(value.clone()),
            _ => None,
        }
    }
}
impl ChoiceType for i64 {
    fn from_choice(value: &ChoiceValue) -> Option<Self> {
        match value {
            ChoiceValue::Integer(value) => Some(*value),
            _ => None,
        }
    }
}
impl ChoiceType for f64 {
    fn from_choice(value: &ChoiceValue) -> Option<Self> {
        match value {
            ChoiceValue::Number(value) => Some(*value),
            ChoiceValue::Integer(value) => Some(*value as f64),
            ChoiceValue::String(_) => None,
        }
    }
}

fn is_choice(choice: &ChoiceValue, value: &OptionValue) -> bool {
    match (choice, value) {
        (ChoiceValue::String(a), OptionValue::String(b)) => a == b,
        (ChoiceValue::Integer(a), OptionValue::Integer(b)) => a == b,
        (ChoiceValue::Integer(a), OptionValue::Number(b)) => *a as f64 == *b,
        (ChoiceValue::Number(a), OptionValue::Number(b)) => a == b,
        _ => false,
    }
}

impl<T: ChoiceType> SlashParameter for Choice<T> {
    fn info() -> Result<ParameterInfo> {
        Ok(ParameterInfo { is_choice: true, convert: convert::<Self>, ..T::info()? })
    }

    async fn from_value(
        _: Interaction,
        value: OptionValue,
        choices: Vec<Choice>,
    ) -> Result<Self, AppCommandError> {
        choices
            .into_iter()
            .find(|choice| is_choice(&choice.value, &value))
            .and_then(|choice| {
                let value = T::from_choice(&choice.value)?;
                Some(Choice { name: choice.name, value, name_localizations: choice.name_localizations })
            })
            .ok_or_else(|| AppCommandError::TransformerError {
                value: value.to_string(),
                type_: T::type_(),
                transformer: "Choice",
                original: None,
            })
    }
}

/// `impl Transformer` for a type that Discord has an option type for.
macro_rules! built_in {
    ($($ty:ty => $kind:ident, $value:pat => $result:expr;)*) => { $(
        impl Transformer for $ty {
            type Output = Self;
            fn type_() -> AppCommandOptionType {
                AppCommandOptionType::$kind
            }
            async fn transform(_: &Interaction, value: OptionValue) -> Result<Self> {
                match value {
                    $value => Ok($result),
                    value => Err(mismatch::<Self>(&value)),
                }
            }
        }
    )* };
}
built_in! {
    String => String, OptionValue::String(value) => value;
    bool => Boolean, OptionValue::Boolean(value) => value;
    f64 => Number, OptionValue::Number(value) => value;
    f32 => Number, OptionValue::Number(value) => value as f32;
    User => User, OptionValue::User(value) => value.to_user();
    MemberOrUser => User, OptionValue::User(value) => value;
    Member => User, OptionValue::User(MemberOrUser::Member(value)) => value;
    Role => Role, OptionValue::Role(value) => value;
    Attachment => Attachment, OptionValue::Attachment(value) => value;
}

macro_rules! integers {
    ($($ty:ty: $min:expr, $max:expr;)*) => { $(
        impl Transformer for $ty {
            type Output = Self;
            fn type_() -> AppCommandOptionType {
                AppCommandOptionType::Integer
            }
            // Discord then refuses numbers that do not fit.
            fn min_value() -> Option<Number> {
                $min.map(Number::Integer)
            }
            fn max_value() -> Option<Number> {
                $max.map(Number::Integer)
            }
            async fn transform(_: &Interaction, value: OptionValue) -> Result<Self> {
                if let OptionValue::Integer(number) = value && let Ok(number) = number.try_into() {
                    return Ok(number);
                }
                Err(mismatch::<Self>(&value))
            }
        }
    )* };
}
integers! {
    i64: None::<i64>, None::<i64>;
    u64: Some(0), None::<i64>;
    usize: Some(0), None::<i64>;
    i8: Some(i8::MIN.into()), Some(i8::MAX.into());
    i16: Some(i16::MIN.into()), Some(i16::MAX.into());
    i32: Some(i32::MIN.into()), Some(i32::MAX.into());
    u8: Some(0), Some(u8::MAX.into());
    u16: Some(0), Some(u16::MAX.into());
    u32: Some(0), Some(u32::MAX.into());
}

const GUILD_CHANNELS: &[ChannelType] = &[
    ChannelType::StageVoice,
    ChannelType::Voice,
    ChannelType::Text,
    ChannelType::News,
    ChannelType::Category,
    ChannelType::Forum,
    ChannelType::Media,
];
const THREADS: &[ChannelType] =
    &[ChannelType::NewsThread, ChannelType::PrivateThread, ChannelType::PublicThread];

macro_rules! channels {
    ($($ty:ty: $types:expr, $value:ident => $result:expr;)*) => { $(
        impl Transformer for $ty {
            type Output = Self;
            fn type_() -> AppCommandOptionType {
                AppCommandOptionType::Channel
            }
            fn channel_types() -> Vec<ChannelType> {
                $types.to_vec()
            }
            async fn transform(_: &Interaction, value: OptionValue) -> Result<Self> {
                let $value = &value;
                let result: Option<Self> = $result;
                result.ok_or_else(|| mismatch::<Self>(&value))
            }
        }
    )* };
}

/// The channel from the cache, if it is of the wanted kind.
fn cached<C: crate::abc::GuildChannel>(value: &OptionValue) -> Option<C> {
    match value {
        OptionValue::Channel(channel) => C::from_guild_channel(channel.resolve()?),
        _ => None,
    }
}

channels! {
    AppCommandChannel: GUILD_CHANNELS, value => match value {
        OptionValue::Channel(channel) => Some(channel.clone()),
        _ => None,
    };
    AppCommandThread: THREADS, value => match value {
        OptionValue::Thread(thread) => Some(thread.clone()),
        _ => None,
    };
    Thread: THREADS, value => match value {
        OptionValue::Thread(thread) => thread.resolve(),
        _ => None,
    };
    GuildChannel: GUILD_CHANNELS, value => cached(value);
    StageChannel: [ChannelType::StageVoice], value => cached(value);
    VoiceChannel: [ChannelType::Voice], value => cached(value);
    TextChannel: [ChannelType::Text, ChannelType::News], value => cached(value);
    CategoryChannel: [ChannelType::Category], value => cached(value);
    ForumChannel: [ChannelType::Forum, ChannelType::Media], value => cached(value);
}

impl Transformer for Timestamp {
    type Output = Self;
    async fn transform(_: &Interaction, value: OptionValue) -> Result<Self> {
        match &value {
            OptionValue::String(text) => crate::ext::commands::converters::parse_timestamp(text).map(Self),
            _ => None,
        }
        .ok_or_else(|| mismatch::<Self>(&value))
    }
}

impl<T, const MIN: i64, const MAX: i64> Transformer for Range<T, MIN, MAX>
where
    T: RangeValue + Converter + Transformer<Output = T>,
{
    type Output = Self;

    fn type_() -> AppCommandOptionType {
        T::type_()
    }
    fn min_value() -> Option<Number> {
        const { assert!(MIN <= MAX, "the minimum of a `Range` cannot be larger than the maximum") }
        Self::MIN.map(Number::Integer).or(T::min_value())
    }
    fn max_value() -> Option<Number> {
        Self::MAX.map(Number::Integer).or(T::max_value())
    }
    async fn transform(interaction: &Interaction, value: OptionValue) -> Result<Self> {
        T::transform(interaction, value).await.map(Self)
    }
}

/// The option type for a list of choices, for the derives.
#[doc(hidden)]
pub fn choices_type<T: Transformer>() -> AppCommandOptionType {
    match T::choices().first().map(|choice| &choice.value) {
        Some(ChoiceValue::Integer(_)) => AppCommandOptionType::Integer,
        Some(ChoiceValue::Number(_)) => AppCommandOptionType::Number,
        _ => AppCommandOptionType::String,
    }
}

/// Which of the choices of `T` the user picked, for the derives.
#[doc(hidden)]
pub fn choice_index<T: Transformer>(value: &OptionValue) -> Result<usize> {
    T::choices().iter().position(|choice| is_choice(&choice.value, value)).ok_or_else(|| mismatch::<T>(value))
}

/// What is wrong with the choices of `T`, for the derives.
#[doc(hidden)]
pub fn check_choices<T: Transformer>(has_bool: bool) -> Result<()> {
    if has_bool {
        return Err(Error::type_("expected int, str, or float values not bool"));
    }
    let choices = T::choices();
    let kind = |choice: &Choice| std::mem::discriminant(&choice.value);
    if choices.iter().any(|choice| kind(choice) != kind(&choices[0])) {
        return Err(Error::type_(format!(
            "the values of {} must all have the same type",
            display_name::<T>()
        )));
    }
    Ok(())
}

/// Lets `#[derive(Union)]` ask whether a type works in slash commands. The methods of `Probe` itself win over
/// those of [`NotSlash`] when the type does.
#[doc(hidden)]
pub struct Probe<T>(pub std::marker::PhantomData<T>);

impl<T: Transformer<Output = T> + Send + Sync> Probe<T> {
    pub fn option(&self) -> Result<(AppCommandOptionType, Vec<ChannelType>)> {
        T::validate()?;
        Ok((T::type_(), T::channel_types()))
    }

    pub fn transform(
        &self,
        interaction: &Interaction,
        value: OptionValue,
    ) -> impl Future<Output = Result<T>> + Send + use<T> {
        let interaction = interaction.clone();
        async move { T::transform(&interaction, value).await }
    }
}

#[doc(hidden)]
pub trait NotSlash<T> {
    fn option(&self) -> Result<(AppCommandOptionType, Vec<ChannelType>)> {
        Err(Error::type_(format!("a union with {} does not work in slash commands", display_name::<T>())))
    }

    fn transform(&self, _: &Interaction, _: OptionValue) -> std::future::Ready<Result<T>> {
        std::future::ready(Err(Error::type_("this type does not work in slash commands")))
    }
}

impl<T> NotSlash<T> for Probe<T> {}

/// `Probe::option` of each type of a union.
#[doc(hidden)]
pub type UnionOptions = Vec<Result<(AppCommandOptionType, Vec<ChannelType>)>>;

/// Combines the types of a union. Unlike discord.py, a union with only one kind of channel is fine.
#[doc(hidden)]
pub fn union_option(options: UnionOptions) -> Result<(AppCommandOptionType, Vec<ChannelType>)> {
    let options = options.into_iter().collect::<Result<Vec<_>>>()?;
    let types: Vec<_> = options.iter().map(|(type_, _)| *type_).collect();
    let mut channels = Vec::new();
    // An empty list means every channel.
    if options.iter().all(|(_, types)| !types.is_empty()) {
        for type_ in options.into_iter().flat_map(|(_, types)| types) {
            if !channels.contains(&type_) {
                channels.push(type_);
            }
        }
    }
    Ok((union_type(&types)?, channels))
}

fn union_type(types: &[AppCommandOptionType]) -> Result<AppCommandOptionType> {
    use AppCommandOptionType::{Channel, Mentionable, Role, User};
    if types.iter().all(|type_| *type_ == Channel) {
        return Ok(Channel);
    }
    if types.contains(&Channel) {
        return Err(Error::type_("Union type of channels must be entirely made up of channels"));
    }
    if types.iter().all(|type_| *type_ == User) {
        return Ok(User);
    }
    if types.iter().all(|type_| *type_ == Role) {
        return Ok(Role);
    }
    if types.iter().all(|type_| matches!(type_, User | Role | Mentionable)) {
        return Ok(Mentionable);
    }
    Err(Error::type_("a union can only have channels, or users and roles"))
}
