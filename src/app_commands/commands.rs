//! Slash commands, groups and context menus.

use std::any::TypeId;
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::sync::{Arc, OnceLock, Weak};

use serde_json::{Value, json};

use super::checks::{Check, IntoCheck};
use super::errors::{AppCommandError, CheckFailure};
use super::models::{Choice, Number};
use super::namespace::{self, Namespace};
use super::transformers::{AutocompleteFn, ParameterInfo, SlashParameter};
use super::translator::{
    AnyTranslator, TranslationContext, TranslationContextData as Data,
    TranslationContextLocation as Location, locale_str,
};
use super::tree::CommandTree;
use super::tree::IntoAppCommand;
use crate::enums::{AppCommandOptionType, AppCommandType, ChannelType};
use crate::errors::{Error, Result};
use crate::events::guarded;
use crate::ext::commands::cog::{AnyCog, WeakCog};
use crate::ext::commands::core::{Arguments, WeakCommand};
use crate::ext::commands::hybrid;
use crate::ext::commands::parameters::{AnyArg, Parameter as TextParameter};
use crate::flags::{AppCommandContext, AppInstallationType};
use crate::interactions::{Interaction, InteractionData};
use crate::internal::{BoxFuture, RwLock};
use crate::member::{Member, MemberOrUser};
use crate::message::Message;
use crate::permissions::Permissions;
use crate::user::User;

pub(crate) type AppErrorHandler =
    Arc<dyn Fn(Interaction, AppCommandError) -> BoxFuture<'static, Result<()>> + Send + Sync>;
type Callback = Arc<dyn Fn(Interaction, Arguments) -> BoxFuture<'static, Result<()>> + Send + Sync>;
type DefaultFn = Arc<dyn Fn() -> AnyArg + Send + Sync>;

const MAX_CHILDREN: usize = 25;

/// Marks that Thai and Devanagari need inside words, which are not letters.
fn is_name_char(c: char) -> bool {
    c.is_alphanumeric()
        || matches!(c, '-' | '_' | '\u{e31}'..='\u{e3a}' | '\u{e47}'..='\u{e4e}' | '\u{900}'..='\u{903}'
            | '\u{93a}'..='\u{93c}' | '\u{93e}'..='\u{94f}' | '\u{955}'..='\u{957}' | '\u{962}' | '\u{963}')
}

pub(crate) fn validate_name(name: &str) -> Result<()> {
    if !(1..=32).contains(&name.chars().count()) || !name.chars().all(is_name_char) {
        return Err(Error::value(format!(
            "'{name}' must be between 1-32 characters and contain only lower-case letters, numbers, hyphens, \
             or underscores."
        )));
    }
    if name.to_lowercase() != name {
        return Err(Error::value(format!("'{name}' must be all lower-case")));
    }
    Ok(())
}

/// The first paragraph of a doc comment on one line, cut at a word if it is too long for Discord.
#[doc(hidden)]
pub fn shorten(text: &str) -> String {
    let words =
        text.trim_start().lines().take_while(|line| !line.trim().is_empty()).flat_map(str::split_whitespace);
    let (mut result, mut length) = (String::new(), 0);
    for word in words {
        let size = word.chars().count();
        // A word that fits exactly may still have to make room for the ellipsis.
        if !result.is_empty() {
            result.push(' ');
            length += 1;
        }
        result.push_str(word);
        length += size;
        if length > 100 {
            while result.chars().count() + 1 > 100 {
                match result.rfind(' ') {
                    Some(end) => result.truncate(end),
                    None => return "…".to_owned(),
                }
            }
            result.push('…');
            break;
        }
    }
    result
}

/// The name of a parameter at the start of a line of a doc comment, and the rest of the line.
fn documented_name(mut text: &str) -> Option<(&str, &str)> {
    for _ in 0..2 {
        text = text.strip_prefix("\\*").or_else(|| text.strip_prefix('*')).unwrap_or(text);
    }
    let end = text.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(text.len());
    (end > 0).then(|| text.split_at(end))
}

/// The description that starts with `first` and goes on in the indented lines after it.
fn documented_text(first: &str, rest: &[&str]) -> Option<String> {
    let more = rest.iter().take_while(|line| line.starts_with([' ', '\t']) && !line.trim().is_empty());
    let text = [first].into_iter().chain(more.copied()).map(str::trim).collect::<Vec<_>>().join(" ");
    Some(text.trim().to_owned()).filter(|text| !text.is_empty())
}

/// The names and descriptions of parameters in the NumPy style.
pub(crate) fn numpy_parameters(doc: &str) -> Vec<(&str, String)> {
    let lines: Vec<&str> = doc.lines().collect();
    let mut found = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if let Some((name, rest)) = documented_name(line)
            && (rest.trim().is_empty() || rest.trim_start().starts_with(':') || rest.starts_with([' ', '\t']))
            && let Some(text) = documented_text("", &lines[i + 1..])
        {
            found.push((name, text));
        }
    }
    found
}

/// Finds what the doc comment of a command says about its parameters, in the Google, Sphinx and NumPy styles.
fn documented_parameters(doc: &str) -> HashMap<String, String> {
    let lines: Vec<&str> = doc.lines().collect();
    let indented: Vec<&str> =
        lines.iter().filter(|line| line.starts_with("  ") || line.starts_with('\t')).copied().collect();
    let margin = indented
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start().len())
        .min()
        .unwrap_or(0);
    let section: Vec<&str> = indented.iter().map(|line| line.get(margin..).unwrap_or("")).collect();

    let mut found = HashMap::new();
    let mut add = |name: &str, text: Option<String>| {
        if let Some(text) = text {
            found.insert(name.to_owned(), shorten(&text));
        }
    };
    for (i, line) in section.iter().enumerate() {
        let Some((name, rest)) = documented_name(line) else { continue };
        let rest = rest.trim_start();
        let rest = match rest.strip_prefix('(') {
            Some(type_) => type_.split_once(')').map_or("", |(_, rest)| rest.trim_start()),
            None => rest,
        };
        if let Some(text) = rest.strip_prefix(':') {
            add(name, documented_text(text, &section[i + 1..]));
        }
    }
    for (i, line) in lines.iter().enumerate() {
        if let Some((name, rest)) = line.strip_prefix(":param ").and_then(documented_name)
            && let Some(text) = rest.strip_prefix(':').filter(|text| text.starts_with([' ', '\t']))
        {
            add(name, documented_text(text, &lines[i + 1..]));
        }
    }
    for (name, text) in numpy_parameters(doc) {
        add(name, Some(text));
    }
    found
}

/// Flags of a command where "not set" is different from "off": what is not set comes from the tree.
#[derive(Clone, Copy, Default)]
struct Partial {
    on: u64,
    off: u64,
}

impl Partial {
    fn set(&mut self, bit: u8, value: bool) {
        let bit = 1 << bit;
        let (add, remove) = if value { (&mut self.on, &mut self.off) } else { (&mut self.off, &mut self.on) };
        *add |= bit;
        *remove &= !bit;
    }

    /// The list for Discord, or `None` to use Discord's default.
    fn merged(this: Option<Self>, tree: Option<u64>) -> Option<u64> {
        let Self { on, off } = this.unwrap_or_default();
        if tree.is_none() && on | off == 0 {
            return None;
        }
        Some((tree.unwrap_or(0) | on) & !off)
    }
}

#[derive(Clone)]
struct Attrs {
    name: locale_str,
    description: locale_str,
    nsfw: bool,
    guild_only: bool,
    default_permissions: Option<Permissions>,
    allowed_contexts: Option<Partial>,
    allowed_installs: Option<Partial>,
    auto_locale_strings: bool,
    extras: HashMap<String, Value>,
    guild_ids: Option<Vec<u64>>,
}

/// What commands, groups and context menus have in common.
struct Core {
    attrs: RwLock<Attrs>,
    on_error: RwLock<Option<AppErrorHandler>>,
    checks: RwLock<Vec<Check>>,
    parent: RwLock<Option<Weak<GroupInner>>>,
    cog: RwLock<Option<WeakCog>>,
    module: RwLock<&'static str>,
    function: Option<TypeId>,
}

impl Core {
    fn copy(&self) -> Self {
        Self {
            attrs: RwLock::new(self.attrs.read().clone()),
            on_error: RwLock::new(self.on_error.read().clone()),
            checks: RwLock::new(self.checks.read().clone()),
            parent: RwLock::default(),
            cog: RwLock::default(),
            module: RwLock::new(*self.module.read()),
            function: self.function,
        }
    }

    fn new(
        name: locale_str,
        description: locale_str,
        module: &'static str,
        function: Option<TypeId>,
    ) -> Self {
        Self {
            attrs: RwLock::new(Attrs {
                name,
                description,
                nsfw: false,
                guild_only: false,
                default_permissions: None,
                allowed_contexts: None,
                allowed_installs: None,
                auto_locale_strings: true,
                extras: HashMap::new(),
                guild_ids: None,
            }),
            on_error: RwLock::default(),
            checks: RwLock::default(),
            parent: RwLock::default(),
            cog: RwLock::default(),
            module: RwLock::new(module),
            function,
        }
    }

    fn parent(&self) -> Option<Group> {
        self.parent.read().as_ref()?.upgrade().map(Group)
    }

    fn binding(&self) -> Option<AnyCog> {
        self.cog.read().as_ref()?.upgrade()
    }

    /// The fields that only a command without a parent has.
    fn root_fields(&self, tree: &CommandTree, payload: &mut Value) {
        let attrs = self.attrs.read();
        let contexts = Partial::merged(attrs.allowed_contexts, tree.allowed_contexts().map(|c| c.value()));
        let installs = Partial::merged(attrs.allowed_installs, tree.allowed_installs().map(|c| c.value()));
        payload["nsfw"] = attrs.nsfw.into();
        payload["dm_permission"] = (!attrs.guild_only).into();
        payload["default_member_permissions"] = attrs
            .default_permissions
            .map_or(Value::Null, |permissions| permissions.value().to_string().into());
        payload["contexts"] = json!(contexts.map(|bits| AppCommandContext::from_value(bits).to_array()));
        payload["integration_types"] =
            json!(installs.map(|bits| AppInstallationType::from_value(bits).to_array()));
    }

    fn qualified_name(&self) -> String {
        let name = self.attrs.read().name.to_string();
        match self.parent() {
            Some(parent) => format!("{} {name}", parent.qualified_name()),
            None => name,
        }
    }

    fn root_parent(&self) -> Option<Group> {
        let parent = self.parent()?;
        Some(parent.parent().unwrap_or(parent))
    }

    fn locale_name(&self) -> Option<locale_str> {
        let attrs = self.attrs.read();
        attrs.name.translatable(attrs.auto_locale_strings).cloned()
    }

    fn locale_description(&self) -> Option<locale_str> {
        let attrs = self.attrs.read();
        attrs.description.translatable(attrs.auto_locale_strings).cloned()
    }

    async fn run_checks(&self, interaction: &Interaction) -> Result<bool> {
        let checks = self.checks.read().clone();
        for check in checks {
            if !guarded(check.predicate(interaction)).await? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// Runs an error handler and logs what goes wrong inside it.
async fn call_handler(
    handler: &AppErrorHandler,
    interaction: &Interaction,
    error: &AppCommandError,
) -> Result<()> {
    guarded(handler(interaction.clone(), error.clone())).await
}

macro_rules! attributes {
    ($($(#[$doc:meta])* $getter:ident $setter:ident $field:ident: $type:ty;)*) => { $(
        $(#[$doc])*
        pub fn $getter(&self) -> $type {
            self.0.core.attrs.read().$field.clone()
        }

        #[doc = concat!("Changes [`", stringify!($getter), "`](Self::", stringify!($getter), ").")]
        ///
        /// Discord hears about it at the next [`CommandTree::sync`].
        pub fn $setter(&self, value: impl Into<$type>) {
            self.0.core.attrs.write().$field = value.into();
        }
    )* };
}

/// Methods of [`Command`], [`Group`] and [`ContextMenu`]. The getters of a group start with `get_`, because the
/// plain names are the keyword arguments of its constructor.
macro_rules! common {
    ($name:ident: $nsfw:ident $guild_only:ident $permissions:ident $contexts:ident $installs:ident $extras:ident
     $guild_ids:ident $auto:ident) => {
        impl $name {
            /// The name, as users see it.
            pub fn name(&self) -> String {
                self.0.core.attrs.read().name.to_string()
            }

            /// The name with what a [`Translator`](super::Translator) needs, if it can be translated.
            pub fn locale_name(&self) -> Option<locale_str> {
                self.0.core.locale_name()
            }

            /// The module that defined it.
            pub fn module(&self) -> &'static str {
                *self.0.core.module.read()
            }

            attributes! {
                /// Whether only channels marked as not safe for work may use it.
                ///
                /// This has no effect on anything inside a group.
                $nsfw set_nsfw nsfw: bool;
                /// Whether it can only be used in guilds. This has no effect on anything inside a group.
                $guild_only set_guild_only guild_only: bool;
                /// The permissions a member needs before Discord shows it, unless the guild's settings say
                /// otherwise. This has no effect on anything inside a group.
                ///
                /// Discord does not check this reliably on its side for every guild: also use
                /// [`checks::has_permissions`](fn@super::checks::has_permissions) where it matters.
                $permissions set_default_permissions default_permissions: Option<Permissions>;
                /// Anything you want to keep with it. The library does not use it.
                $extras set_extras extras: HashMap<String, Value>;
                /// The guilds it is added to when [`CommandTree::add_command`] is not told which.
                $guild_ids set_guild_ids guild_ids: Option<Vec<u64>>;
                /// Whether plain text (its name, its description, ...) goes to the translator too, and not only
                /// a [`locale_str`].
                $auto set_auto_locale_strings auto_locale_strings: bool;
            }

            /// Where it can be used, or `None` if the tree decides.
            pub fn $contexts(&self) -> Option<AppCommandContext> {
                let partial = self.0.core.attrs.read().allowed_contexts?;
                Some(AppCommandContext::from_value(partial.on))
            }

            /// Changes where it can be used.
            pub fn set_allowed_contexts(&self, contexts: impl Into<Option<AppCommandContext>>) {
                let partial = contexts.into().map(|contexts| Partial { on: contexts.value(), off: 0 });
                self.0.core.attrs.write().allowed_contexts = partial;
            }

            /// How the application has to be installed, or `None` if the tree decides.
            pub fn $installs(&self) -> Option<AppInstallationType> {
                let partial = self.0.core.attrs.read().allowed_installs?;
                Some(AppInstallationType::from_value(partial.on))
            }

            /// Changes how the application has to be installed.
            pub fn set_allowed_installs(&self, installs: impl Into<Option<AppInstallationType>>) {
                let partial = installs.into().map(|installs| Partial { on: installs.value(), off: 0 });
                self.0.core.attrs.write().allowed_installs = partial;
            }

            /// Turns one context on or off and leaves the others as they are.
            #[doc(hidden)]
            pub fn merge_context(&self, bit: u8, value: bool) {
                self.0.core.attrs.write().allowed_contexts.get_or_insert_default().set(bit, value);
            }

            /// Turns one kind of installation on or off and leaves the other as it is.
            #[doc(hidden)]
            pub fn merge_install(&self, bit: u8, value: bool) {
                self.0.core.attrs.write().allowed_installs.get_or_insert_default().set(bit, value);
            }

            #[doc(hidden)]
            pub fn set_error_handler(&self, handler: AppErrorHandler) {
                *self.0.core.on_error.write() = Some(handler);
            }

            pub(crate) fn function(&self) -> Option<TypeId> {
                self.0.core.function
            }

            #[allow(dead_code, reason = "context menus never move to another module")]
            pub(crate) fn set_module(&self, module: &'static str) {
                *self.0.core.module.write() = module;
            }
        }

        impl PartialEq for $name {
            fn eq(&self, other: &Self) -> bool {
                Arc::ptr_eq(&self.0, &other.0)
            }
        }
        impl Eq for $name {}

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($name)).field("name", &self.name()).finish_non_exhaustive()
            }
        }

        impl From<$name> for AnyCommand {
            fn from(command: $name) -> Self {
                Self::$name(command)
            }
        }
        impl From<&$name> for AnyCommand {
            fn from(command: &$name) -> Self {
                Self::$name(command.clone())
            }
        }
    };
}

macro_rules! checked {
    ($name:ident) => {
        impl $name {
            /// Handles the errors of this command, before the group, the cog and the tree hear about them.
            ///
            /// `#[bot::tree::error(my_command)]` does the same.
            pub fn error<Fut>(
                &self,
                handler: impl Fn(Interaction, AppCommandError) -> Fut + Send + Sync + 'static,
            ) where
                Fut: Future<Output = Result<()>> + Send + 'static,
            {
                self.set_error_handler(Arc::new(move |interaction, error| {
                    Box::pin(handler(interaction, error))
                }));
            }

            /// The checks that must pass before the command runs.
            pub fn checks(&self) -> Vec<Check> {
                self.0.core.checks.read().clone()
            }

            /// Adds a check. `#[app_commands::check(...)]` does the same.
            pub fn add_check<M>(&self, check: impl IntoCheck<M>) {
                self.0.core.checks.write().push(check.into_check());
            }

            /// Removes a check. It does nothing if the command does not have it.
            pub fn remove_check(&self, check: &Check) {
                self.0.core.checks.write().retain(|existing| existing != check);
            }
        }
    };
}

/// A slash command.
///
/// Make one with [`#[bot::tree::command]`](crate::prelude::bot::tree::command) or
/// [`#[app_commands::command]`](macro@super::command).
#[derive(Clone)]
pub struct Command(Arc<CommandInner>);

struct CommandInner {
    core: Core,
    /// In the order of the function.
    params: RwLock<Vec<ParameterData>>,
    callback: Callback,
    /// The hybrid command that this is the slash command of. It runs in place of `callback`.
    hybrid: OnceLock<WeakCommand>,
}

common!(Command: nsfw guild_only default_permissions allowed_contexts allowed_installs extras guild_ids
        auto_locale_strings);
checked!(Command);

/// A parameter as the macros describe it.
#[doc(hidden)]
#[derive(Clone)]
pub struct ParameterData {
    name: &'static str,
    rename: Option<locale_str>,
    description: Option<locale_str>,
    info: ParameterInfo,
    default: Option<DefaultFn>,
}

/// The value of an option of a hybrid command that was left out: `hybrid` finds the real one.
fn nothing() -> AnyArg {
    Box::new(())
}

/// Puts the flags of a [`FlagConverter`](crate::ext::commands::FlagConverter) in place of the
/// parameter that takes them: each flag is an option of its own.
pub(crate) fn spread_flags(
    params: Vec<ParameterData>,
    originals: &[TextParameter],
) -> Result<Vec<ParameterData>> {
    let taken: Vec<_> = originals.iter().filter(|param| param.type_().flags.is_none()).collect();
    let mut result = Vec::with_capacity(params.len());
    for param in params {
        let original = originals.iter().find(|original| original.name() == param.name);
        let Some(flags) = original.and_then(|original| original.type_().flags) else {
            result.push(param);
            continue;
        };
        for flag in flags {
            if taken.iter().any(|param| param.name() == flag.attribute) {
                let name = flag.attribute;
                return Err(Error::type_(format!("'{name}' flag would shadow a pre-existing parameter")));
            }
            let missing = (!flag.required).then_some(nothing as _);
            result.push(ParameterData {
                name: flag.attribute,
                rename: (flag.name != flag.attribute).then(|| flag.name.as_str().into()),
                description: flag.description.as_deref().map(Into::into),
                info: ParameterInfo { missing, ..flag.annotation.option_info()? },
                default: None,
            });
        }
    }
    Ok(result)
}

impl ParameterData {
    /// The option for a parameter of a hybrid command. Its value is converted by that parameter.
    pub fn hybrid(param: &TextParameter) -> Result<Self> {
        let type_ = param.type_();
        let missing = (!param.required() || type_.optional || type_.flags.is_some()).then_some(nothing as _);
        // The options of flags take the place of this one, see `spread_flags`.
        let info = if type_.flags.is_some() { String::info()? } else { type_.option_info()? };
        Ok(Self {
            name: param.name(),
            rename: None,
            description: param.get_description().map(Into::into),
            info: ParameterInfo { missing, ..info },
            default: None,
        })
    }

    pub fn new<T: SlashParameter>(name: &'static str) -> Result<Self> {
        Ok(Self { name, rename: None, description: None, info: T::info()?, default: None })
    }

    #[must_use]
    pub fn describe(mut self, description: impl Into<locale_str>) -> Self {
        self.description = Some(description.into());
        self
    }

    #[must_use]
    pub fn rename(mut self, name: impl Into<locale_str>) -> Self {
        self.rename = Some(name.into());
        self
    }

    #[must_use]
    pub fn default<T: Send + Sync + 'static>(
        mut self,
        default: impl Fn() -> T + Send + Sync + 'static,
    ) -> Self {
        self.default = Some(Arc::new(move || Box::new(default())));
        self
    }

    pub fn choices(mut self, choices: impl IntoIterator<Item = Choice>) -> Result<Self> {
        if !is_text_or_number(self.info.type_) {
            return Err(Error::type_(
                "choices are only supported for integer, string, or number option types",
            ));
        }
        let choices: Vec<_> = choices.into_iter().collect();
        if choices.iter().any(|choice| choice.value.option_type() != self.info.type_) {
            return Err(Error::type_(
                "choices must all have the same inner option type as the parameter choice type",
            ));
        }
        self.info.choices = choices;
        Ok(self)
    }

    pub fn autocomplete<M>(mut self, callback: impl IntoAutocomplete<M>) -> Result<Self> {
        self.set_autocomplete(callback.into_autocomplete())?;
        Ok(self)
    }

    fn set_autocomplete(&mut self, callback: AutocompleteFn) -> Result<()> {
        if !is_text_or_number(self.info.type_) {
            return Err(Error::type_(
                "autocomplete is only supported for integer, string, or number option types",
            ));
        }
        if self.info.is_choice {
            return Err(Error::type_(
                "Choice annotation unsupported for autocomplete parameters, consider using a regular annotation \
                 instead",
            ));
        }
        self.info.autocomplete = Some(callback);
        Ok(())
    }

    fn display_name(&self) -> &str {
        self.rename.as_deref().unwrap_or(self.name)
    }

    fn required(&self) -> bool {
        self.default.is_none() && self.info.missing.is_none()
    }

    fn to_dict(&self) -> Value {
        let info = &self.info;
        let mut payload = json!({
            "type": info.type_,
            "name": self.display_name(),
            "description": self.description.as_deref().unwrap_or("…"),
            "required": self.required(),
        });
        if !info.choices.is_empty() {
            payload["choices"] = info.choices.iter().map(Choice::to_dict).collect();
        }
        if !info.channel_types.is_empty() {
            payload["channel_types"] = json!(info.channel_types);
        }
        if info.autocomplete.is_some() {
            payload["autocomplete"] = true.into();
        }
        let (min, max) = match info.type_ {
            AppCommandOptionType::String => ("min_length", "max_length"),
            _ => ("min_value", "max_value"),
        };
        for (name, value) in [(min, info.min_value), (max, info.max_value)] {
            if let Some(value) = value {
                payload[name] = json!(value);
            }
        }
        payload
    }
}

fn is_text_or_number(kind: AppCommandOptionType) -> bool {
    use AppCommandOptionType::{Integer, Number, String};
    matches!(kind, Integer | Number | String)
}

/// What an autocomplete function may return: a list of choices, or a `Result` with one.
#[doc(hidden)]
pub struct Choices(Result<Vec<Choice>>);

impl<C: Into<Choice>> From<Vec<C>> for Choices {
    fn from(choices: Vec<C>) -> Self {
        Self(Ok(choices.into_iter().map(Into::into).collect()))
    }
}
impl<C: Into<Choice>, E: Into<Error>> From<Result<Vec<C>, E>> for Choices {
    fn from(choices: Result<Vec<C>, E>) -> Self {
        Self(choices.map(|choices| choices.into_iter().map(Into::into).collect()).map_err(Into::into))
    }
}

/// A function that suggests values: `async fn(Interaction, String) -> Vec<Choice>`, or a `Result` of it.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be used for autocomplete",
    note = "write `async fn suggest(interaction: Interaction, current: String) -> Vec<Choice>`"
)]
pub trait IntoAutocomplete<Marker> {
    #[doc(hidden)]
    fn into_autocomplete(self) -> AutocompleteFn;
}

impl<F, Fut, R> IntoAutocomplete<(Fut, R)> for F
where
    F: Fn(Interaction, String) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = R> + Send + 'static,
    R: Into<Choices>,
{
    fn into_autocomplete(self) -> AutocompleteFn {
        Arc::new(move |interaction, current| {
            let choices = self(interaction, current);
            Box::pin(async move { choices.await.into().0 })
        })
    }
}

impl Command {
    /// Called by the macros.
    #[doc(hidden)]
    pub fn __new<Fut>(
        name: impl Into<locale_str>,
        description: Option<locale_str>,
        doc: Option<&str>,
        function: Option<TypeId>,
        module: &'static str,
        mut params: Vec<ParameterData>,
        callback: impl Fn(Interaction, Arguments) -> Fut + Send + Sync + 'static,
    ) -> Result<Self>
    where
        Fut: Future<Output = Result<()>> + Send + 'static,
    {
        let name = name.into();
        validate_name(&name)?;
        let documented = doc.map(documented_parameters).unwrap_or_default();
        for param in &mut params {
            if param.description.is_none() {
                param.description = documented.get(param.name).map(|text| text.as_str().into());
            }
            // Discord refuses more than 100 characters. A `locale_str` is left alone, as in discord.py.
            if let Some(text) = param.description.as_mut().filter(|text| !text.explicit) {
                *text = shorten(text).into();
            }
        }
        for (i, param) in params.iter().enumerate() {
            validate_name(param.display_name())?;
            if params[..i].iter().any(|earlier| earlier.display_name() == param.display_name()) {
                return Err(Error::value(format!("{} is already used", param.display_name())));
            }
        }
        let description = description
            .or_else(|| doc.map(shorten).filter(|text| !text.is_empty()).map(Into::into))
            .unwrap_or_else(|| "…".into());
        Ok(Self(Arc::new(CommandInner {
            core: Core::new(name, description, module, function),
            params: RwLock::new(params),
            callback: Arc::new(move |interaction, arguments| Box::pin(callback(interaction, arguments))),
            hybrid: OnceLock::new(),
        })))
    }

    attributes! {
        /// The description that users see.
        description set_description_text description: locale_str;
    }

    /// The description with what a [`Translator`](super::Translator) needs, if it can be translated.
    pub fn locale_description(&self) -> Option<locale_str> {
        self.0.core.locale_description()
    }

    /// The group the command is in.
    pub fn parent(&self) -> Option<Group> {
        self.0.core.parent()
    }

    /// The outermost group the command is in.
    pub fn root_parent(&self) -> Option<Group> {
        self.0.core.root_parent()
    }

    /// The name with those of the groups before it, such as `"settings colour set"`.
    pub fn qualified_name(&self) -> String {
        self.0.core.qualified_name()
    }

    /// The cog the command belongs to.
    pub fn binding(&self) -> Option<AnyCog> {
        self.0.core.binding()
    }

    /// The name of the function, for messages.
    pub(crate) fn function_name(&self) -> String {
        self.name()
    }

    /// The parameters, in the order Discord shows them: the required ones first.
    pub fn parameters(&self) -> Vec<Parameter> {
        let params = self.0.params.read();
        let mut order: Vec<usize> = (0..params.len()).collect();
        order.sort_by_key(|index| !params[*index].required());
        order
            .into_iter()
            .map(|index| Parameter { command: self.clone(), data: params[index].clone() })
            .collect()
    }

    /// The parameter whose function argument has this name, even if it was renamed for users.
    pub fn get_parameter(&self, name: &str) -> Option<Parameter> {
        self.parameters().into_iter().find(|param| param.data.name == name)
    }

    /// Suggests values for a parameter while the user types. `#[autocomplete(...)]` on the parameter does the
    /// same.
    ///
    /// # Errors
    ///
    /// The command has no such parameter, or it is not text or a number.
    pub fn autocomplete<M>(&self, name: &str, callback: impl IntoAutocomplete<M>) -> Result<()> {
        let mut params = self.0.params.write();
        let param = params
            .iter_mut()
            .find(|param| param.name == name)
            .ok_or_else(|| Error::type_(format!("unknown parameter: '{name}'")))?;
        param.set_autocomplete(callback.into_autocomplete())
    }

    pub(crate) fn to_dict(&self, tree: &CommandTree) -> Value {
        let mut payload = json!({
            "name": self.name(),
            "description": &*self.description(),
            "type": 1,
            "options": self.parameters().iter().map(|param| param.data.to_dict()).collect::<Vec<_>>(),
        });
        if self.parent().is_none() {
            self.0.core.root_fields(tree, &mut payload);
        }
        payload
    }

    async fn translated(
        &self,
        tree: &CommandTree,
        translator: &AnyTranslator,
    ) -> Result<Value, AppCommandError> {
        let mut payload = self.to_dict(tree);
        let data = || Data::Command(self.clone());
        let context = TranslationContext::new(Location::CommandName, data());
        payload["name_localizations"] = translator.all(self.locale_name().as_ref(), &context).await?.into();
        let context = TranslationContext::new(Location::CommandDescription, data());
        payload["description_localizations"] =
            translator.all(self.locale_description().as_ref(), &context).await?.into();
        let mut options = Vec::new();
        for param in self.parameters() {
            options.push(param.translated(translator).await?);
        }
        payload["options"] = options.into();
        Ok(payload)
    }

    /// Makes this the slash command of a hybrid command.
    pub(crate) fn set_hybrid(&self, command: WeakCommand) {
        let _ = self.0.hybrid.set(command);
    }

    /// The same command, in no group or cog.
    pub(crate) fn copy(&self) -> Self {
        Self(Arc::new(CommandInner {
            core: self.0.core.copy(),
            params: RwLock::new(self.0.params.read().clone()),
            callback: self.0.callback.clone(),
            hybrid: OnceLock::new(),
        }))
    }

    /// What Discord calls the parameter with this name in the function.
    pub(crate) fn option_name(&self, name: &str) -> Option<String> {
        let params = self.0.params.read();
        params.iter().find(|param| param.name == name).map(|param| param.display_name().to_owned())
    }

    pub(crate) async fn check_can_run(&self, interaction: &Interaction) -> Result<bool> {
        if let Some(parent) = self.parent()
            && !parent.interaction_check(interaction).await?
        {
            return Ok(false);
        }
        if let Some(cog) = self.binding()
            && !cog.interaction_check(interaction.clone()).await?
        {
            return Ok(false);
        }
        self.0.core.run_checks(interaction).await
    }

    pub(crate) async fn invoke(
        &self,
        interaction: &Interaction,
        namespace: &Namespace,
    ) -> Result<(), AppCommandError> {
        if let Some(command) = self.0.hybrid.get() {
            return hybrid::invoke(command, self, interaction).await;
        }
        let failed = |error| AppCommandError::from_invoke(&self.into(), error);
        if !self.check_can_run(interaction).await.map_err(failed)? {
            let text = format!("The check functions for command '{}' failed.", self.name());
            return Err(CheckFailure::Message(text).into());
        }
        let arguments = self.arguments(interaction, namespace).await?;
        guarded((self.0.callback)(interaction.clone(), arguments)).await.map_err(failed)
    }

    async fn arguments(
        &self,
        interaction: &Interaction,
        namespace: &Namespace,
    ) -> Result<Arguments, AppCommandError> {
        let params = self.0.params.read().clone();
        let mut arguments = VecDeque::with_capacity(params.len());
        for param in params {
            let value = match (namespace.get(param.display_name()), &param.default, param.info.missing) {
                (Some(value), ..) => {
                    let convert =
                        (param.info.convert)(interaction.clone(), value.clone(), param.info.choices);
                    // A panic in a transformer must not take the interaction down.
                    match guarded(async move { Ok(convert.await) }).await {
                        Ok(value) => value?,
                        Err(error) => return Err(AppCommandError::from_invoke(&self.into(), error)),
                    }
                }
                (None, Some(default), _) => default(),
                (None, None, Some(missing)) => missing(),
                (None, None, None) => {
                    return Err(AppCommandError::CommandSignatureMismatch { command: self.into() });
                }
            };
            arguments.push_back((param.name, value));
        }
        Ok(Arguments(arguments))
    }

    /// Whether anything but the tree handles the errors of this command.
    pub(crate) fn has_any_error_handlers(&self) -> bool {
        self.0.core.on_error.read().is_some()
            || self.parent().is_some_and(|parent| {
                let above = parent.parent();
                [Some(parent), above]
                    .into_iter()
                    .flatten()
                    .any(|group| group.0.core.on_error.read().is_some())
            })
            || self.binding().is_some_and(|cog| cog.has_app_command_error_handler())
    }

    pub(crate) async fn invoke_error_handlers(
        &self,
        interaction: &Interaction,
        error: &AppCommandError,
    ) -> Result<()> {
        let parent = self.parent();
        let above = parent.as_ref().and_then(Group::parent);
        let own = self.0.core.on_error.read().clone();
        let groups = [parent, above].into_iter().flatten();
        let handlers = own.into_iter().chain(groups.filter_map(|group| group.0.core.on_error.read().clone()));
        for handler in handlers.collect::<Vec<_>>() {
            call_handler(&handler, interaction, error).await?;
        }
        if let Some(cog) = self.binding() {
            cog.app_command_error(interaction.clone(), error.clone()).await?;
        }
        Ok(())
    }

    pub(crate) async fn invoke_autocomplete(
        &self,
        interaction: &Interaction,
        name: &str,
        current: String,
    ) -> Result<()> {
        let callback = {
            let params = self.0.params.read();
            let found = params.iter().find(|param| param.name == name);
            let found = found.or_else(|| params.iter().find(|param| param.display_name() == name));
            found.and_then(|param| param.info.autocomplete.clone())
        };
        let Some(callback) = callback else {
            return Err(AppCommandError::CommandSignatureMismatch { command: self.into() }.into());
        };
        let choices = guarded(callback(interaction.clone(), current)).await?;
        if interaction.response.is_done() {
            return Ok(());
        }
        interaction.response.autocomplete(choices).await
    }
}

/// A parameter of a slash command.
#[derive(Clone)]
pub struct Parameter {
    /// The command that has the parameter.
    pub command: Command,
    data: ParameterData,
}

impl fmt::Debug for Parameter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Parameter")
            .field("name", &self.name())
            .field("type", &self.type_())
            .finish_non_exhaustive()
    }
}

impl Parameter {
    /// The name of the function argument.
    pub fn name(&self) -> &str {
        self.data.name
    }

    /// The name that users see.
    pub fn display_name(&self) -> &str {
        self.data.display_name()
    }

    /// Whether users have to give a value.
    pub fn required(&self) -> bool {
        self.data.required()
    }

    /// The description that users see.
    pub fn description(&self) -> &str {
        self.data.description.as_deref().unwrap_or("…")
    }

    /// The name with what a [`Translator`](super::Translator) needs, if it can be translated.
    pub fn locale_name(&self) -> Option<locale_str> {
        match &self.data.rename {
            Some(name) => name.translatable(self.command.auto_locale_strings()).cloned(),
            None => self.command.auto_locale_strings().then(|| locale_str::from(self.data.name)),
        }
    }

    /// The description with what a [`Translator`](super::Translator) needs, if it can be translated.
    pub fn locale_description(&self) -> Option<locale_str> {
        match &self.data.description {
            Some(description) => description.translatable(self.command.auto_locale_strings()).cloned(),
            None => self.command.auto_locale_strings().then(|| "…".into()),
        }
    }

    /// Whether the parameter suggests values while the user types.
    pub fn autocomplete(&self) -> bool {
        self.data.info.autocomplete.is_some()
    }

    /// The value of the parameter when the user leaves it out, if it has a default of this type.
    pub fn default<T: 'static>(&self) -> Option<T> {
        let value = match (&self.data.default, self.data.info.missing) {
            (Some(default), _) => default(),
            (None, Some(missing)) => missing(),
            (None, None) => return None,
        };
        value.downcast().ok().map(|value| *value)
    }

    /// What kind of value Discord asks for.
    pub fn type_(&self) -> AppCommandOptionType {
        self.data.info.type_
    }

    /// The values to choose from. Empty if anything is allowed.
    pub fn choices(&self) -> &[Choice] {
        &self.data.info.choices
    }

    /// The kinds of channel that are allowed. Empty if all are.
    pub fn channel_types(&self) -> &[ChannelType] {
        &self.data.info.channel_types
    }

    /// The smallest number, or the shortest text, that is allowed.
    pub fn min_value(&self) -> Option<Number> {
        self.data.info.min_value
    }

    /// The largest number, or the longest text, that is allowed.
    pub fn max_value(&self) -> Option<Number> {
        self.data.info.max_value
    }

    async fn translated(&self, translator: &AnyTranslator) -> Result<Value, AppCommandError> {
        let mut payload = self.data.to_dict();
        if !self.choices().is_empty() {
            let mut choices = Vec::new();
            for choice in self.choices() {
                choices.push(choice.translated(translator, self.command.auto_locale_strings()).await?);
            }
            payload["choices"] = choices.into();
        }
        for (key, text, location) in [
            ("name_localizations", self.locale_name(), Location::ParameterName),
            ("description_localizations", self.locale_description(), Location::ParameterDescription),
        ] {
            let context = TranslationContext::new(location, Data::Parameter(self.clone()));
            let translations = translator.all(text.as_ref(), &context).await?;
            if !translations.is_empty() {
                payload[key] = translations.into();
            }
        }
        Ok(payload)
    }
}

/// A slash command that only holds other commands.
///
/// ```
/// use std::sync::LazyLock;
/// use discord::prelude::*;
///
/// static PERMISSIONS: LazyLock<app_commands::Group> = LazyLock::new(|| {
///     app_commands::Group::new("permissions", "Look at permissions").guild_only(true)
/// });
///
/// /// Shows your own permissions.
/// #[bot::tree::command(parent = PERMISSIONS)]
/// async fn mine(interaction: Interaction) {
///     interaction.response.send_message(format!("{:?}", interaction.permissions())).await?;
/// }
/// ```
///
/// [`#[app_commands::group]`](macro@super::group) on an `impl` block is the equivalent of a subclass.
#[derive(Clone)]
pub struct Group(Arc<GroupInner>);

struct GroupInner {
    core: Core,
    children: RwLock<Vec<AnyCommand>>,
    interaction_check: RwLock<Option<Check>>,
    /// A mistake in the arguments, reported when the group is used: a constructor in a `static` cannot fail.
    mistake: RwLock<Option<Arc<Error>>>,
}

common!(Group: get_nsfw get_guild_only get_default_permissions get_allowed_contexts get_allowed_installs
        get_extras get_guild_ids get_auto_locale_strings);

impl Group {
    /// A group with this name and description. The other arguments of discord.py's constructor are methods.
    ///
    /// A mistake, such as a name with capital letters, is reported when the group is added to a tree.
    pub fn new(name: impl Into<locale_str>, description: impl Into<locale_str>) -> Self {
        let (name, description) = (name.into(), description.into());
        let mistake = match validate_name(&name) {
            Ok(()) if description.is_empty() => Some(Error::type_("groups must have a description")),
            Ok(()) => None,
            Err(error) => Some(error),
        };
        Self(Arc::new(GroupInner {
            core: Core::new(name, description, "", None),
            children: RwLock::default(),
            interaction_check: RwLock::default(),
            mistake: RwLock::new(mistake.map(Arc::new)),
        }))
    }

    /// The same group without its commands, in no group or cog.
    pub(crate) fn copy(&self) -> Self {
        Self(Arc::new(GroupInner {
            core: self.0.core.copy(),
            children: RwLock::default(),
            interaction_check: RwLock::new(self.0.interaction_check.read().clone()),
            mistake: RwLock::new(self.0.mistake.read().clone()),
        }))
    }

    /// Whether only channels marked as not safe for work may use the group.
    #[must_use]
    pub fn nsfw(self, nsfw: bool) -> Self {
        self.set_nsfw(nsfw);
        self
    }

    /// Whether the group can only be used in guilds.
    #[must_use]
    pub fn guild_only(self, guild_only: bool) -> Self {
        self.set_guild_only(guild_only);
        self
    }

    /// The permissions a member needs before Discord shows the group.
    #[must_use]
    pub fn default_permissions(self, permissions: Permissions) -> Self {
        self.set_default_permissions(permissions);
        self
    }

    /// Where the group can be used.
    #[must_use]
    pub fn allowed_contexts(self, contexts: AppCommandContext) -> Self {
        self.set_allowed_contexts(contexts);
        self
    }

    /// How the application has to be installed.
    #[must_use]
    pub fn allowed_installs(self, installs: AppInstallationType) -> Self {
        self.set_allowed_installs(installs);
        self
    }

    /// Whether plain text goes to the translator too, and not only a [`locale_str`].
    #[must_use]
    pub fn auto_locale_strings(self, auto_locale_strings: bool) -> Self {
        self.set_auto_locale_strings(auto_locale_strings);
        self
    }

    /// Anything you want to keep with the group.
    #[must_use]
    pub fn extras(self, extras: HashMap<String, Value>) -> Self {
        self.set_extras(extras);
        self
    }

    /// The guilds the group is added to by default.
    #[must_use]
    pub fn guild_ids(self, guild_ids: impl IntoIterator<Item = u64>) -> Self {
        self.set_guild_ids(guild_ids.into_iter().collect::<Vec<_>>());
        self
    }

    /// Puts the group inside another one. Groups can be nested one level deep.
    #[must_use]
    pub fn parent_group(self, parent: &Group) -> Self {
        if let Err(error) = parent.add_command(&self) {
            *self.0.mistake.write() = Some(Arc::new(error));
        }
        self
    }

    attributes! {
        /// The description that users see.
        description set_description_text description: locale_str;
    }

    /// The description with what a [`Translator`](super::Translator) needs, if it can be translated.
    pub fn locale_description(&self) -> Option<locale_str> {
        self.0.core.locale_description()
    }

    /// The group this group is in.
    pub fn parent(&self) -> Option<Group> {
        self.0.core.parent()
    }

    /// The outermost group this group is in.
    pub fn root_parent(&self) -> Option<Group> {
        self.0.core.root_parent()
    }

    /// The name with that of the group before it.
    pub fn qualified_name(&self) -> String {
        self.0.core.qualified_name()
    }

    /// The commands and groups directly inside the group.
    pub fn commands(&self) -> Vec<AnyCommand> {
        self.0.children.read().clone()
    }

    /// Everything inside the group, including what is inside its groups.
    pub fn walk_commands(&self) -> Vec<AnyCommand> {
        let mut commands = Vec::new();
        for command in self.commands() {
            commands.push(command.clone());
            if let AnyCommand::Group(group) = command {
                commands.extend(group.walk_commands());
            }
        }
        commands
    }

    /// Handles the errors of every command in the group, after a command's own handler.
    pub fn error<Fut>(&self, handler: impl Fn(Interaction, AppCommandError) -> Fut + Send + Sync + 'static)
    where
        Fut: Future<Output = Result<()>> + Send + 'static,
    {
        self.set_error_handler(Arc::new(move |interaction, error| Box::pin(handler(interaction, error))));
    }

    /// Sets a check that must pass before any command directly in the group runs.
    pub fn set_interaction_check<M>(&self, check: impl IntoCheck<M>) {
        *self.0.interaction_check.write() = Some(check.into_check());
    }

    pub(crate) async fn interaction_check(&self, interaction: &Interaction) -> Result<bool> {
        let check = self.0.interaction_check.read().clone();
        match check {
            Some(check) => guarded(check.predicate(interaction)).await,
            None => Ok(true),
        }
    }

    /// The first mistake in this group or a group inside it.
    pub(crate) fn mistake(&self) -> Option<Arc<Error>> {
        self.0.mistake.read().clone().or_else(|| {
            self.commands().iter().find_map(|command| match command {
                AnyCommand::Group(group) => group.mistake(),
                _ => None,
            })
        })
    }

    /// Adds a command or a group.
    ///
    /// # Errors
    ///
    /// [`CommandAlreadyRegistered`](AppCommandError::CommandAlreadyRegistered) if the name is taken, or a
    /// `ValueError` if the group is full or would be nested too deeply.
    pub fn add_command<M>(&self, command: impl IntoAppCommand<M>) -> Result<()> {
        self.insert(command.into_app_command()?, false)
    }

    /// Adds a command or a group in place of one with the same name.
    ///
    /// # Errors
    ///
    /// The group is full, or the command would be nested too deeply.
    pub fn replace_command<M>(&self, command: impl IntoAppCommand<M>) -> Result<()> {
        self.insert(command.into_app_command()?, true)
    }

    fn insert(&self, command: AnyCommand, override_: bool) -> Result<()> {
        let core = match &command {
            AnyCommand::Command(command) => &command.0.core,
            AnyCommand::Group(group) => {
                let name = group.name();
                if self.parent().is_some() {
                    let text = format!("'{name}' is too nested, groups can only be nested at most one level");
                    return Err(Error::value(text));
                }
                if group.commands().iter().any(|child| matches!(child, AnyCommand::Group(_))) {
                    return Err(Error::value("groups can only be nested at most one level"));
                }
                &group.0.core
            }
            AnyCommand::ContextMenu(_) => {
                return Err(Error::type_("expected Command or Group not ContextMenu"));
            }
        };
        if core.attrs.read().guild_ids.is_some() {
            return Err(Error::value(
                "child commands cannot have default guilds set, consider setting them in the parent instead",
            ));
        }
        let name = command.name();
        {
            let mut children = self.0.children.write();
            let existing = children.iter().position(|child| child.name() == name);
            match existing {
                Some(index) if override_ => children[index] = command.clone(),
                Some(_) => {
                    return Err(AppCommandError::CommandAlreadyRegistered { name, guild_id: None }.into());
                }
                None if children.len() >= MAX_CHILDREN => {
                    return Err(Error::value("maximum number of child commands exceeded"));
                }
                None => children.push(command.clone()),
            }
        }
        *core.parent.write() = Some(Arc::downgrade(&self.0));
        Ok(())
    }

    /// Removes the command or group with this name and returns it.
    pub fn remove_command(&self, name: &str) -> Option<AnyCommand> {
        let mut children = self.0.children.write();
        let index = children.iter().position(|child| child.name() == name)?;
        Some(children.remove(index))
    }

    /// The command or group with this name directly inside the group.
    pub fn get_command(&self, name: &str) -> Option<AnyCommand> {
        self.commands().into_iter().find(|child| child.name() == name)
    }

    pub(crate) fn to_dict(&self, tree: &CommandTree) -> Value {
        let is_root = self.parent().is_none();
        let mut payload = json!({
            "name": self.name(),
            "description": &*self.description(),
            // A group at the top is a normal command as far as Discord is concerned.
            "type": if is_root { 1 } else { 2 },
            "options": self.commands().iter().map(|child| child.to_dict(tree)).collect::<Vec<_>>(),
        });
        if is_root {
            self.0.core.root_fields(tree, &mut payload);
        }
        payload
    }

    async fn translated(
        &self,
        tree: &CommandTree,
        translator: &AnyTranslator,
    ) -> Result<Value, AppCommandError> {
        let mut payload = self.to_dict(tree);
        let data = || Data::Group(self.clone());
        let context = TranslationContext::new(Location::GroupName, data());
        payload["name_localizations"] = translator.all(self.locale_name().as_ref(), &context).await?.into();
        let context = TranslationContext::new(Location::GroupDescription, data());
        payload["description_localizations"] =
            translator.all(self.locale_description().as_ref(), &context).await?.into();
        let mut options = Vec::new();
        for child in self.commands() {
            options.push(child.translated(tree, translator).await?);
        }
        payload["options"] = options.into();
        Ok(payload)
    }
}

/// A command in the right-click menu of a user or a message.
///
/// Make one with [`#[bot::tree::context_menu]`](crate::prelude::bot::tree::context_menu), or with [`ContextMenu::new`]
/// from any function or closure, for example one that uses a cog.
#[derive(Clone)]
pub struct ContextMenu(Arc<ContextMenuInner>);

/// Gives `None` if the target is not what the function wants.
type MenuCallback = Arc<dyn Fn(Interaction, Target) -> Option<BoxFuture<'static, Result<()>>> + Send + Sync>;

struct ContextMenuInner {
    core: Core,
    type_: AppCommandType,
    callback: MenuCallback,
}

common!(ContextMenu: nsfw guild_only default_permissions allowed_contexts allowed_installs extras guild_ids
        auto_locale_strings);
checked!(ContextMenu);

/// What a context menu was used on.
#[doc(hidden)]
pub enum Target {
    User(MemberOrUser),
    Message(Box<Message>),
}

/// The second parameter of a context menu: [`Message`], [`Member`], [`User`] or [`MemberOrUser`].
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be the target of a context menu",
    note = "a context menu is for a `Message`, or for a `Member`, a `User` or either of them (`MemberOrUser`)"
)]
pub trait ContextMenuTarget: Sized + Send + 'static {
    #[doc(hidden)]
    fn type_() -> AppCommandType {
        AppCommandType::User
    }
    #[doc(hidden)]
    fn from_target(target: Target) -> Option<Self>;
}

impl ContextMenuTarget for Message {
    fn type_() -> AppCommandType {
        AppCommandType::Message
    }
    fn from_target(target: Target) -> Option<Self> {
        match target {
            Target::Message(message) => Some(*message),
            Target::User(_) => None,
        }
    }
}
impl ContextMenuTarget for MemberOrUser {
    fn from_target(target: Target) -> Option<Self> {
        match target {
            Target::User(user) => Some(user),
            Target::Message(_) => None,
        }
    }
}
impl ContextMenuTarget for Member {
    fn from_target(target: Target) -> Option<Self> {
        MemberOrUser::from_target(target)?.as_member().cloned()
    }
}
impl ContextMenuTarget for User {
    fn from_target(target: Target) -> Option<Self> {
        Some(MemberOrUser::from_target(target)?.to_user())
    }
}

impl ContextMenu {
    /// A context menu that calls a function with the interaction and with what it was used on.
    ///
    /// The type of the second parameter says where the menu appears: on messages for a [`Message`], on users for
    /// a [`Member`], a [`User`] or a [`MemberOrUser`]. A menu for a [`Member`] fails with
    /// [`CommandSignatureMismatch`](AppCommandError::CommandSignatureMismatch) on users who are not in the guild.
    ///
    /// # Errors
    ///
    /// The name is not between 1 and 32 characters long.
    pub fn new<T, Fut, R>(
        name: impl Into<locale_str>,
        callback: impl Fn(Interaction, T) -> Fut + Send + Sync + 'static,
    ) -> Result<Self>
    where
        T: ContextMenuTarget,
        Fut: Future<Output = R> + Send + 'static,
        R: crate::registry::IntoHandlerResult,
    {
        Self::__new(name, None, "", callback)
    }

    /// Called by the macros.
    #[doc(hidden)]
    pub fn __new<T, Fut, R>(
        name: impl Into<locale_str>,
        function: Option<TypeId>,
        module: &'static str,
        callback: impl Fn(Interaction, T) -> Fut + Send + Sync + 'static,
    ) -> Result<Self>
    where
        T: ContextMenuTarget,
        Fut: Future<Output = R> + Send + 'static,
        R: crate::registry::IntoHandlerResult,
    {
        let name = name.into();
        if !(1..=32).contains(&name.chars().count()) {
            return Err(Error::value("context menu names must be between 1-32 characters"));
        }
        Ok(Self(Arc::new(ContextMenuInner {
            core: Core::new(name, "".into(), module, function),
            type_: T::type_(),
            callback: Arc::new(move |interaction, target| {
                let result = callback(interaction, T::from_target(target)?);
                Some(Box::pin(async move { result.await.into_handler_result() }))
            }),
        })))
    }

    /// Whether the menu is for users or for messages.
    pub fn type_(&self) -> AppCommandType {
        self.0.type_
    }

    /// The name, for messages about errors. A context menu has no parents.
    pub fn qualified_name(&self) -> String {
        self.name()
    }

    pub(crate) fn function_name(&self) -> String {
        self.name()
    }

    pub(crate) fn has_error_handler(&self) -> bool {
        self.0.core.on_error.read().is_some()
    }

    pub(crate) fn to_dict(&self, tree: &CommandTree) -> Value {
        let mut payload = json!({ "name": self.name(), "type": self.0.type_ });
        self.0.core.root_fields(tree, &mut payload);
        payload
    }

    async fn translated(
        &self,
        tree: &CommandTree,
        translator: &AnyTranslator,
    ) -> Result<Value, AppCommandError> {
        let mut payload = self.to_dict(tree);
        if let Some(name) = self.locale_name() {
            let context = TranslationContext::new(Location::CommandName, Data::ContextMenu(self.clone()));
            payload["name_localizations"] = translator.all(Some(&name), &context).await?.into();
        }
        Ok(payload)
    }

    pub(crate) async fn invoke(
        &self,
        interaction: &Interaction,
        data: &InteractionData,
    ) -> Result<(), AppCommandError> {
        let failed = |error| AppCommandError::from_invoke(&self.into(), error);
        let mismatch = || AppCommandError::CommandSignatureMismatch { command: self.into() };
        let id = data.target_id.ok_or_else(mismatch)?;
        let target = match self.0.type_ {
            AppCommandType::Message => {
                namespace::message(interaction, data, id).map(|message| Target::Message(Box::new(message)))
            }
            _ => namespace::user(interaction, data, id).map(Target::User),
        };
        let target = target.ok_or_else(mismatch)?;
        if !self.0.core.run_checks(interaction).await.map_err(failed)? {
            let text = format!("The check functions for context menu '{}' failed.", self.name());
            return Err(CheckFailure::Message(text).into());
        }
        let run = (self.0.callback)(interaction.clone(), target).ok_or_else(mismatch)?;
        guarded(run).await.map_err(failed)
    }

    pub(crate) async fn invoke_error_handler(
        &self,
        interaction: &Interaction,
        error: &AppCommandError,
    ) -> Result<()> {
        let handler = self.0.core.on_error.read().clone();
        match handler {
            Some(handler) => call_handler(&handler, interaction, error).await,
            None => Ok(()),
        }
    }
}

/// Anything a [`CommandTree`] can hold.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AnyCommand {
    /// A slash command.
    Command(Command),
    /// A group of slash commands.
    Group(Group),
    /// A command in the right-click menu.
    ContextMenu(ContextMenu),
}

macro_rules! each {
    ($self:ident, $command:ident => $result:expr) => {
        match $self {
            AnyCommand::Command($command) => $result,
            AnyCommand::Group($command) => $result,
            AnyCommand::ContextMenu($command) => $result,
        }
    };
}

impl AnyCommand {
    /// The name.
    pub fn name(&self) -> String {
        each!(self, command => command.name())
    }

    /// The name with those of the groups before it.
    pub fn qualified_name(&self) -> String {
        each!(self, command => command.qualified_name())
    }

    /// The module that defined it.
    pub fn module(&self) -> &'static str {
        each!(self, command => command.module())
    }

    /// Whether this is a slash command or a kind of context menu.
    pub fn type_(&self) -> AppCommandType {
        match self {
            Self::ContextMenu(menu) => menu.type_(),
            _ => AppCommandType::ChatInput,
        }
    }

    /// The command, if it is not a group or a context menu.
    pub fn as_command(&self) -> Option<&Command> {
        match self {
            Self::Command(command) => Some(command),
            _ => None,
        }
    }

    /// The group, if it is one.
    pub fn as_group(&self) -> Option<&Group> {
        match self {
            Self::Group(group) => Some(group),
            _ => None,
        }
    }

    /// The context menu, if it is one.
    pub fn as_context_menu(&self) -> Option<&ContextMenu> {
        match self {
            Self::ContextMenu(menu) => Some(menu),
            _ => None,
        }
    }

    pub(crate) fn root_parent(&self) -> Option<Group> {
        match self {
            Self::Command(command) => command.root_parent(),
            Self::Group(group) => group.root_parent(),
            Self::ContextMenu(_) => None,
        }
    }

    pub(crate) fn guild_ids(&self) -> Option<Vec<u64>> {
        each!(self, command => command.0.core.attrs.read().guild_ids.clone())
    }

    pub(crate) fn function(&self) -> Option<TypeId> {
        each!(self, command => command.function())
    }

    pub(crate) fn set_error_handler(&self, handler: AppErrorHandler) {
        each!(self, command => command.set_error_handler(handler));
    }

    /// The hybrid command behind this one.
    pub(crate) fn hybrid(&self) -> Option<crate::ext::commands::Command> {
        self.as_command()?.0.hybrid.get()?.upgrade()
    }

    pub(crate) fn unset_binding(&self) {
        each!(self, command => *command.0.core.cog.write() = None);
    }

    pub(crate) fn set_binding(&self, cog: &AnyCog) {
        each!(self, command => *command.0.core.cog.write() = Some(cog.downgrade()));
    }

    /// The payload for Discord.
    pub fn to_dict(&self, tree: &CommandTree) -> Value {
        each!(self, command => command.to_dict(tree))
    }

    pub(crate) fn translated<'a>(
        &'a self,
        tree: &'a CommandTree,
        translator: &'a AnyTranslator,
    ) -> BoxFuture<'a, Result<Value, AppCommandError>> {
        Box::pin(async move { each!(self, command => command.translated(tree, translator).await) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_discords_rules() {
        for name in ["ping", "a-b_c", "日本語", "ไทยแลนด์", "हिन्दी"] {
            validate_name(name).unwrap();
        }
        for name in ["", "Ping", "with space", "a.b", &"a".repeat(33)] {
            assert!(validate_name(name).is_err(), "{name:?}");
        }
    }

    #[test]
    fn long_descriptions_are_cut_at_a_word() {
        assert_eq!(shorten("One\n  two\n\nthree"), "One two");
        assert_eq!(shorten(&"a".repeat(100)), "a".repeat(100));
        assert_eq!(shorten(&"a".repeat(101)), "…");
        let text = shorten(&"four ".repeat(30));
        assert_eq!(text, format!("{}four…", "four ".repeat(19)));
    }

    #[test]
    fn parameters_are_described_in_doc_comments() {
        let google = "Bans.\n\nArgs:\n    who (Member): The one\n        to ban\n    why: Because";
        let sphinx = "Bans.\n\n:param who: The one to ban\n:param why: Because";
        let numpy = "Bans.\n\nParameters\n-----------\nwho: Member\n    The one to ban\nwhy\n    Because";
        for doc in [google, sphinx, numpy] {
            let found = documented_parameters(doc);
            assert_eq!(found["who"], "The one to ban", "{doc}");
            assert_eq!(found["why"], "Because", "{doc}");
        }
    }

    #[test]
    fn unset_contexts_come_from_the_tree() {
        assert_eq!(Partial::merged(None, None), None);
        assert_eq!(Partial::merged(None, Some(0b11)), Some(0b11));
        let mut partial = Partial::default();
        partial.set(2, true);
        partial.set(0, false);
        assert_eq!(Partial::merged(Some(partial), Some(0b11)), Some(0b110));
        assert_eq!(Partial::merged(Some(partial), None), Some(0b100));
    }
}
