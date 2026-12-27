//! Flag arguments, such as `!ban member: @alice days: 3`.

use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;

use super::context::Context;
use super::converter::{Converter, Given, Greedy, ParameterType, run_converters};
use super::errors::{BadArgument, CommandError, FlagError};
use super::parameters::ParameterKind;
use super::view::StringView;

/// What is known about one flag of a [`FlagConverter`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Flag {
    /// The name that users type.
    pub name: String,
    /// Other names that work too.
    pub aliases: Vec<String>,
    /// The name of the field that holds the value.
    pub attribute: &'static str,
    /// The type of the value.
    pub annotation: ParameterType,
    /// Whether leaving the flag out is an error.
    pub required: bool,
    /// How often the flag can be given. A negative number means without limit.
    pub max_args: i32,
    /// Whether giving the flag too often keeps the last values instead of being an error.
    pub override_: bool,
    /// The description, for slash commands.
    pub description: Option<String>,
    /// Whether the text before the first named flag belongs to this one.
    pub positional: bool,
}

/// The options of a flag as written in its attribute.
#[doc(hidden)]
#[derive(Default)]
pub struct FlagOptions {
    pub aliases: &'static [&'static str],
    pub has_default: bool,
    pub max_args: Option<i32>,
    pub override_: Option<bool>,
    pub description: Option<&'static str>,
    pub positional: bool,
}

impl Flag {
    #[doc(hidden)]
    pub fn new<T: FlagValue>(attribute: &'static str, name: &str, options: FlagOptions) -> Self {
        let annotation = T::value_type();
        Self {
            name: name.to_owned(),
            aliases: options.aliases.iter().map(|&alias| alias.to_owned()).collect(),
            attribute,
            required: !(options.has_default || annotation.optional || constructible(&annotation)),
            max_args: options.max_args.unwrap_or(T::MAX_ARGS),
            override_: options.override_.unwrap_or(T::OVERRIDE),
            annotation,
            description: options.description.map(str::to_owned),
            positional: options.positional,
        }
    }
}

/// Whether the type is a flag converter that works without any argument.
fn constructible(type_: &ParameterType) -> bool {
    type_.flags.is_some_and(|flags| flags.iter().all(|flag| !flag.required))
}

/// Types that can be fields of a [`FlagConverter`].
///
/// | Field | Accepts |
/// |---|---|
/// | `T` | one value |
/// | `Option<T>` | one value, or nothing |
/// | `Vec<T>` | the flag any number of times, like `List[T]` in discord.py |
/// | `Greedy<T>` | several words after one flag, like `Tuple[T, ...]` |
/// | `(A, B)`, up to five types | exactly that many words after one flag |
/// | `HashMap<K, V>` | the flag any number of times, each with a key and a value |
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be the type of a flag",
    label = "unsupported flag type",
    note = "implement `discord::commands::Converter` for it, or use `Option<T>`, `Vec<T>`, `Greedy<T>`, a tuple or a `HashMap` of types that do"
)]
pub trait FlagValue: Sized + Send + Sync + 'static {
    #[doc(hidden)]
    const MAX_ARGS: i32 = 1;
    #[doc(hidden)]
    const OVERRIDE: bool = false;
    #[doc(hidden)]
    fn value_type() -> ParameterType;
    /// The value of a flag that was left out and has no default.
    #[doc(hidden)]
    fn absent(ctx: &Context) -> impl Future<Output = Option<Result<Self, CommandError>>> + Send;
    #[doc(hidden)]
    fn from_values(
        ctx: &Context,
        flag: &'static Flag,
        values: &[String],
    ) -> impl Future<Output = Result<Self, CommandError>> + Send;
}

async fn convert<T: Converter>(
    ctx: &Context,
    flag: &'static Flag,
    argument: &str,
) -> Result<T, CommandError> {
    run_converters(ctx, argument).await.map_err(|error| {
        FlagError::BadFlagArgument { flag, argument: argument.to_owned(), original: Box::new(error) }.into()
    })
}

fn last(values: &[String]) -> &str {
    values.last().map_or("", String::as_str)
}

impl<T: Converter> FlagValue for T {
    fn value_type() -> ParameterType {
        T::type_info()
    }

    async fn absent(ctx: &Context) -> Option<Result<Self, CommandError>> {
        match T::construct_default(ctx).await? {
            Ok(value) => Some(Ok(value)),
            Err(error) => Some(Err(super::converter::to_command_error::<T>(error))),
        }
    }

    async fn from_values(
        ctx: &Context,
        flag: &'static Flag,
        values: &[String],
    ) -> Result<Self, CommandError> {
        convert(ctx, flag, last(values)).await
    }
}

impl<T: Converter> FlagValue for Option<T> {
    fn value_type() -> ParameterType {
        ParameterType { optional: true, ..T::type_info() }
    }

    async fn absent(_ctx: &Context) -> Option<Result<Self, CommandError>> {
        Some(Ok(None))
    }

    // discord.py does not wrap the error of an optional flag either.
    async fn from_values(
        ctx: &Context,
        _flag: &'static Flag,
        values: &[String],
    ) -> Result<Self, CommandError> {
        run_converters(ctx, last(values)).await.map(Some)
    }
}

impl<T: Converter> FlagValue for Vec<T> {
    const MAX_ARGS: i32 = -1;

    fn value_type() -> ParameterType {
        ParameterType { variadic: true, ..T::type_info() }
    }

    async fn absent(_ctx: &Context) -> Option<Result<Self, CommandError>> {
        None
    }

    async fn from_values(
        ctx: &Context,
        flag: &'static Flag,
        values: &[String],
    ) -> Result<Self, CommandError> {
        let mut converted = Vec::with_capacity(values.len());
        for value in values {
            converted.push(convert(ctx, flag, value).await?);
        }
        Ok(converted)
    }
}

pub(super) fn next_word(view: &mut StringView) -> Result<Option<String>, CommandError> {
    view.skip_ws();
    if view.eof() { Ok(None) } else { Ok(view.get_quoted_word()?) }
}

impl<T: Converter> FlagValue for Greedy<T> {
    fn value_type() -> ParameterType {
        ParameterType { greedy: true, ..T::type_info() }
    }

    async fn absent(_ctx: &Context) -> Option<Result<Self, CommandError>> {
        None
    }

    async fn from_values(
        ctx: &Context,
        flag: &'static Flag,
        values: &[String],
    ) -> Result<Self, CommandError> {
        let mut view = StringView::new(last(values));
        let mut converted = Vec::new();
        while let Some(word) = next_word(&mut view)? {
            converted.push(convert(ctx, flag, &word).await?);
        }
        Ok(Self(converted))
    }
}

macro_rules! tuples {
    ($(($($t:ident),+)),+ $(,)?) => { $(
        impl<$($t: Converter),+> FlagValue for ($($t,)+) {
            fn value_type() -> ParameterType {
                ParameterType::new("tuple")
            }

            async fn absent(_ctx: &Context) -> Option<Result<Self, CommandError>> {
                None
            }

            async fn from_values(ctx: &Context, flag: &'static Flag, values: &[String]) -> Result<Self, CommandError> {
                let mut view = StringView::new(last(values));
                Ok(($(
                    match next_word(&mut view)? {
                        Some(word) => convert::<$t>(ctx, flag, &word).await?,
                        None => return Err(FlagError::MissingFlagArgument { flag }.into()),
                    },
                )+))
            }
        }
    )+ };
}
tuples!((A, B), (A, B, C), (A, B, C, D), (A, B, C, D, E));

impl<K: Converter + Eq + Hash, V: Converter> FlagValue for HashMap<K, V> {
    const MAX_ARGS: i32 = -1;
    const OVERRIDE: bool = true;

    fn value_type() -> ParameterType {
        ParameterType::new("dict")
    }

    async fn absent(_ctx: &Context) -> Option<Result<Self, CommandError>> {
        None
    }

    async fn from_values(
        ctx: &Context,
        flag: &'static Flag,
        values: &[String],
    ) -> Result<Self, CommandError> {
        let mut converted = HashMap::with_capacity(values.len());
        for value in values {
            let (key, value) = <(K, V)>::from_values(ctx, flag, std::slice::from_ref(value)).await?;
            converted.insert(key, value);
        }
        Ok(converted)
    }
}

/// A struct whose fields are given by name, in any order.
///
/// Derive it, and use the struct as the last parameter of a command with `#[rest]`:
///
/// ```
/// use discord::prelude::*;
///
/// #[derive(commands::FlagConverter)]
/// struct BanFlags {
///     member: Member,
///     #[flag(default = "no reason")]
///     reason: String,
///     #[flag(name = "delete-days", default = 1)]
///     days: i64,
/// }
///
/// #[bot::command]
/// async fn ban(ctx: Context, #[rest] flags: BanFlags) {
///     // !ban member: @alice delete-days: 7 reason: spam in every channel
///     flags.member.ban().delete_message_days(flags.days as u32).reason(flags.reason).await?;
/// }
/// ```
///
/// Options of the struct go into `#[flags(...)]`:
///
/// - `prefix = "--"`: what comes before each name. Nothing by default.
/// - `delimiter = " "`: what comes after each name. `:` by default.
/// - `case_insensitive`: ignore upper and lower case in names.
///
/// Options of a field go into `#[flag(...)]`, like the arguments of `commands.flag()`:
///
/// - `name = "..."` and `aliases = ["..."]`.
/// - `default = ...`: a value, or a closure that gets the [`Context`]. `Option` fields are `None` by
///   default.
/// - `max_args = 3`: how often the flag can be given. `-1` means without limit.
/// - `override_`: keep the last values instead of failing when the flag is given too often.
/// - `description = "..."`: for slash commands. A doc comment works too.
/// - `positional`: the text before the first name belongs to this flag.
///
/// See [`FlagValue`] for the types that fields can have.
pub trait FlagConverter: Converter {
    /// What comes before the name of a flag.
    const PREFIX: &'static str = "";
    /// What comes after the name of a flag.
    const DELIMITER: &'static str = ":";
    /// Whether upper and lower case in names is ignored.
    const CASE_INSENSITIVE: bool = false;

    /// The flags, in the order of the fields.
    fn get_flags() -> &'static [Flag];

    #[doc(hidden)]
    fn from_flags(
        ctx: &Context,
        values: BTreeMap<String, Vec<String>>,
    ) -> impl Future<Output = Result<Self, CommandError>> + Send;

    /// Splits text into the values of each flag, by flag name, without converting them.
    ///
    /// Text that belongs to no flag is an error unless `ignore_extra` is set.
    fn parse_flags(
        argument: &str,
        ignore_extra: bool,
    ) -> Result<BTreeMap<String, Vec<String>>, CommandError> {
        let flags = Self::get_flags();
        let mut names: Vec<(&str, &'static Flag)> = flags
            .iter()
            .flat_map(|flag| {
                std::iter::once(&flag.name).chain(&flag.aliases).map(move |name| (name.as_str(), flag))
            })
            .collect();
        // The longest name wins, so that `days` does not hide `days-ago`.
        names.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
        let find = |from: usize| {
            argument[from..].char_indices().find_map(|(offset, _)| {
                let begin = from + offset;
                names.iter().find_map(|(name, flag)| {
                    let mut end = begin;
                    for part in [Self::PREFIX, name, Self::DELIMITER] {
                        end += matching(&argument[end..], part, Self::CASE_INSENSITIVE)?;
                    }
                    Some((begin, end, *flag))
                })
            })
        };

        let mut result: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut add = |flag: &'static Flag, value: &str| {
            if value.is_empty() {
                return Err(CommandError::from(FlagError::MissingFlagArgument { flag }));
            }
            result.entry(flag.name.clone()).or_default().push(value.to_owned());
            Ok(())
        };

        let mut found = find(0);
        let positional = flags.iter().find(|flag| flag.positional);
        if let Some(flag) = positional {
            let value = argument[..found.map_or(argument.len(), |(begin, ..)| begin)].trim();
            if !value.is_empty() {
                add(flag, value)?;
            }
        }
        if found.is_none() {
            if positional.is_none() && !ignore_extra && !argument.trim().is_empty() {
                let name = Self::type_info().name;
                return Err(CommandError::TooManyArguments(format!("Too many arguments passed to {name}")));
            }
            return Ok(result);
        }
        while let Some((_, end, flag)) = found {
            found = find(end);
            match found {
                Some((next, ..)) => {
                    // The character before the next flag separates the two.
                    let mut value = argument[end..next].chars();
                    value.next_back();
                    add(flag, value.as_str().trim_start())?;
                }
                None => add(flag, argument[end..].trim())?,
            }
        }
        Ok(result)
    }
}

/// How many bytes of the text the pattern covers, if the text starts with it.
fn matching(text: &str, pattern: &str, case_insensitive: bool) -> Option<usize> {
    let mut chars = text.chars();
    for expected in pattern.chars() {
        let found = chars.next()?;
        if found != expected && !(case_insensitive && found.to_lowercase().eq(expected.to_lowercase())) {
            return None;
        }
    }
    Some(text.len() - chars.as_str().len())
}

/// `FlagConverter.convert`.
#[doc(hidden)]
pub async fn convert_flags<T: FlagConverter>(ctx: &Context, argument: &str) -> crate::Result<T> {
    let keyword_only =
        ctx.current_parameter().is_some_and(|param| param.kind() == ParameterKind::KeywordOnly);
    let ignore_extra = !keyword_only || ctx.command().is_none_or(|command| command.ignore_extra());
    Ok(T::from_flags(ctx, T::parse_flags(argument, ignore_extra)?).await?)
}

/// `Converter::from_option` of flag converters: in a slash command each flag is an option of its own.
#[doc(hidden)]
pub async fn flags_option<T: FlagConverter>(ctx: &Context, given: Given) -> crate::Result<T> {
    match given {
        Given::Flags(flags) => Ok(T::from_flags(ctx, flags).await?),
        Given::Value(value) => T::convert(ctx, &value.to_string()).await,
    }
}

/// The value when the command was used without any flag.
#[doc(hidden)]
pub async fn default_flags<T: FlagConverter>(ctx: &Context) -> Option<crate::Result<T>> {
    if !constructible(&T::type_info()) {
        return None;
    }
    Some(T::from_flags(ctx, BTreeMap::new()).await.map_err(Into::into))
}

/// The value of one flag.
#[doc(hidden)]
pub async fn flag_value<T: FlagValue>(
    ctx: &Context,
    flag: &'static Flag,
    values: &mut BTreeMap<String, Vec<String>>,
    default: Option<fn(&Context) -> T>,
) -> Result<T, CommandError> {
    let Some(values) = values.remove(&flag.name) else {
        if let Some(default) = default {
            return Ok(default(ctx));
        }
        return match T::absent(ctx).await {
            Some(value) => value,
            None => Err(FlagError::MissingRequiredFlag { flag }.into()),
        };
    };
    let mut wanted = values.as_slice();
    if let Ok(max) = usize::try_from(flag.max_args)
        && max > 0
        && wanted.len() > max
    {
        if !flag.override_ {
            return Err(FlagError::TooManyFlags { flag, values }.into());
        }
        wanted = &wanted[wanted.len() - max..];
    }
    T::from_values(ctx, flag, wanted).await
}

impl From<FlagError> for CommandError {
    fn from(error: FlagError) -> Self {
        Self::BadArgument(BadArgument::FlagError(error))
    }
}
