//! Translating the names and descriptions of commands.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::Deref;
use std::sync::Arc;

use serde_json::{Map, Value};

use super::commands::{Command, ContextMenu, Group, Parameter};
use super::errors::AppCommandError;
use super::models::Choice;
use crate::enums::Locale;
use crate::internal::BoxFuture;
use crate::{Error, Result};

/// A text that a [`Translator`] can translate.
///
/// It behaves like a string. Plain strings convert to it, so you only need it to attach `extras`, or to
/// have a text translated in a command that turned `auto_locale_strings` off.
///
/// ```
/// use discord::app_commands::locale_str;
///
/// let name = locale_str::new("ping").extra("plural", false);
/// assert_eq!(name, *"ping");
/// ```
#[allow(non_camel_case_types)]
#[derive(Clone)]
pub struct locale_str {
    /// The text, in the language of the bot.
    pub message: String,
    /// Extra information for the translator.
    pub extras: Map<String, Value>,
    /// Whether the user asked for a translation, as opposed to passing a plain string.
    pub(super) explicit: bool,
}

impl locale_str {
    /// Marks a text for translation.
    pub fn new(message: impl Into<String>) -> Self {
        Self { message: message.into(), extras: Map::new(), explicit: true }
    }

    /// Attaches information for the translator.
    #[must_use]
    pub fn extra(mut self, key: impl Into<String>, value: impl Into<Value>) -> Self {
        self.extras.insert(key.into(), value.into());
        self
    }

    /// The text to translate, if it should be. `auto` is the command's `auto_locale_strings`.
    pub(crate) fn translatable(&self, auto: bool) -> Option<&Self> {
        (auto || self.explicit).then_some(self)
    }
}

impl<T: Into<String>> From<T> for locale_str {
    fn from(message: T) -> Self {
        Self { message: message.into(), extras: Map::new(), explicit: false }
    }
}

impl Deref for locale_str {
    type Target = str;
    fn deref(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for locale_str {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(&self.message)
    }
}

impl fmt::Debug for locale_str {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.message)
    }
}

impl PartialEq for locale_str {
    fn eq(&self, other: &Self) -> bool {
        self.message == other.message
    }
}
impl Eq for locale_str {}

impl PartialEq<str> for locale_str {
    fn eq(&self, other: &str) -> bool {
        self.message == other
    }
}

impl PartialEq<&str> for locale_str {
    fn eq(&self, other: &&str) -> bool {
        self.message == *other
    }
}

impl Hash for locale_str {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.message.hash(state);
    }
}

int_enum! {
    /// Where a text that is being translated is used.
    display name;
    pub enum TranslationContextLocation {
        /// The name of a command.
        CommandName = 0 => "command_name",
        /// The description of a command.
        CommandDescription = 1 => "command_description",
        /// The name of a group.
        GroupName = 2 => "group_name",
        /// The description of a group.
        GroupDescription = 3 => "group_description",
        /// The name of a parameter.
        ParameterName = 4 => "parameter_name",
        /// The description of a parameter.
        ParameterDescription = 5 => "parameter_description",
        /// The name of a choice.
        ChoiceName = 6 => "choice_name",
        /// Somewhere else, for texts that the bot translates itself.
        Elsewhere = 7 => "other",
    }
}

/// What a text that is being translated belongs to.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum TranslationContextData {
    /// A slash command.
    Command(Command),
    /// A group of commands.
    Group(Group),
    /// A context menu command, whose name has the location `command_name`.
    ContextMenu(ContextMenu),
    /// A parameter of a command.
    Parameter(Parameter),
    /// A choice of a parameter.
    Choice(Choice),
    /// Whatever the bot passed to [`Interaction::translate`](crate::Interaction::translate).
    Value(Value),
}

/// Tells a [`Translator`] where a text is used.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct TranslationContext {
    /// The kind of text.
    pub location: TranslationContextLocation,
    /// What the text belongs to.
    pub data: TranslationContextData,
}

impl TranslationContext {
    /// Describes where a text is used.
    pub fn new(location: TranslationContextLocation, data: TranslationContextData) -> Self {
        Self { location, data }
    }
}

/// Translates the texts of commands when they are synced.
///
/// Set it with [`CommandTree::set_translator`](super::CommandTree::set_translator).
///
/// ```
/// use discord::app_commands::{TranslationContext, Translator, locale_str};
/// use discord::Locale;
///
/// struct Dutch;
///
/// impl Translator for Dutch {
///     async fn translate(
///         &self,
///         string: &locale_str,
///         locale: Locale,
///         _context: &TranslationContext,
///     ) -> discord::Result<Option<String>> {
///         Ok((locale == Locale::Dutch && *string == "hello").then(|| "hallo".to_owned()))
///     }
/// }
/// ```
pub trait Translator: Send + Sync + 'static {
    /// Runs when the translator is set, to load what it needs.
    fn load(&self) -> impl Future<Output = Result<()>> + Send {
        async { Ok(()) }
    }

    /// Runs when the translator is replaced or the bot closes.
    fn unload(&self) -> impl Future<Output = Result<()>> + Send {
        async { Ok(()) }
    }

    /// Translates a text, or returns `None` if there is no translation for this language.
    fn translate(
        &self,
        string: &locale_str,
        locale: Locale,
        context: &TranslationContext,
    ) -> impl Future<Output = Result<Option<String>>> + Send;
}

trait ErasedTranslator: Send + Sync {
    fn load(&self) -> BoxFuture<'_, Result<()>>;
    fn unload(&self) -> BoxFuture<'_, Result<()>>;
    fn translate<'a>(
        &'a self,
        string: &'a locale_str,
        locale: Locale,
        context: &'a TranslationContext,
    ) -> BoxFuture<'a, Result<Option<String>>>;
}

impl<T: Translator> ErasedTranslator for T {
    fn load(&self) -> BoxFuture<'_, Result<()>> {
        Box::pin(Translator::load(self))
    }
    fn unload(&self) -> BoxFuture<'_, Result<()>> {
        Box::pin(Translator::unload(self))
    }
    fn translate<'a>(
        &'a self,
        string: &'a locale_str,
        locale: Locale,
        context: &'a TranslationContext,
    ) -> BoxFuture<'a, Result<Option<String>>> {
        Box::pin(Translator::translate(self, string, locale, context))
    }
}

/// The translator of a tree, whatever its type.
#[derive(Clone)]
pub struct AnyTranslator(Arc<dyn ErasedTranslator>);

impl fmt::Debug for AnyTranslator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<Translator>")
    }
}

impl AnyTranslator {
    pub(crate) fn new(translator: impl Translator) -> Self {
        Self(Arc::new(translator))
    }

    pub(crate) async fn load(&self) -> Result<()> {
        self.0.load().await
    }

    pub(crate) async fn unload(&self) -> Result<()> {
        self.0.unload().await
    }

    /// Translates a text. An error of the translator becomes a `TranslationError`.
    pub async fn translate(
        &self,
        string: &locale_str,
        locale: Locale,
        context: &TranslationContext,
    ) -> Result<Option<String>, AppCommandError> {
        self.0.translate(string, locale, context).await.map_err(|error| match error {
            Error::AppCommandError(error) if matches!(*error, AppCommandError::TranslationError { .. }) => {
                *error
            }
            original => AppCommandError::TranslationError {
                string: string.clone().into(),
                locale,
                context: context.clone().into(),
                original: Arc::new(original),
            },
        })
    }

    /// The translations into every language that has one, by the name that Discord uses for it.
    pub(crate) async fn all(
        &self,
        string: Option<&locale_str>,
        context: &TranslationContext,
    ) -> Result<Map<String, Value>, AppCommandError> {
        let mut translations = Map::new();
        let Some(string) = string else { return Ok(translations) };
        for locale in Locale::MEMBERS {
            if let Some(text) = self.translate(string, *locale, context).await? {
                translations.insert(locale.value().to_owned(), text.into());
            }
        }
        Ok(translations)
    }
}
