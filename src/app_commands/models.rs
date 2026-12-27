//! What Discord knows about the commands: the results of syncing and fetching them.

use std::collections::HashMap;
use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::value::RawValue;
use serde_json::{Map, Value, json};

use super::errors::AppCommandError;
use super::translator::{
    AnyTranslator, TranslationContext, TranslationContextData, TranslationContextLocation, locale_str,
};
use crate::channel::{Channel, ChannelPayload, GuildChannel};
use crate::enums::{AppCommandOptionType, AppCommandPermissionType, AppCommandType, ChannelType, Locale};
use crate::flags::{AppCommandContext, AppInstallationType, ChannelFlags};
use crate::internal::{self, JsonMap};
use crate::state::State;
use crate::threads::ThreadData;
use crate::utils::DateTime;
use crate::{Guild, Member, Object, Permissions, Result, Role, Thread, User};

/// Translations by language.
pub type Localizations = HashMap<Locale, String>;

fn contexts<'de, D: Deserializer<'de>>(d: D) -> Result<Option<AppCommandContext>, D::Error> {
    Ok(Option::<Vec<u8>>::deserialize(d)?.map(|values| AppCommandContext::from_array(&values)))
}

fn installs<'de, D: Deserializer<'de>>(d: D) -> Result<Option<AppInstallationType>, D::Error> {
    Ok(Option::<Vec<u8>>::deserialize(d)?.map(|values| AppInstallationType::from_array(&values)))
}

fn opt_bits<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Permissions>, D::Error> {
    // The IDs' helper reads any big number that is sent as a string.
    Ok(internal::opt_id(d)?.map(Permissions::from_value))
}

fn opt_true<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(Option::deserialize(d)?.unwrap_or(true))
}

fn yes() -> bool {
    true
}

/// The data of an [`AppCommand`].
#[derive(Clone, Debug, Deserialize)]
#[non_exhaustive]
pub struct AppCommandData {
    /// The ID of the command.
    #[serde(deserialize_with = "internal::id")]
    pub id: u64,
    /// The ID of the application the command belongs to.
    #[serde(deserialize_with = "internal::id")]
    pub application_id: u64,
    /// The type of the command.
    #[serde(rename = "type", default)]
    pub type_: AppCommandType,
    /// The name of the command.
    #[serde(default)]
    pub name: String,
    /// The description of the command. Empty for context menus.
    #[serde(default)]
    pub description: String,
    /// The translated names.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub name_localizations: Localizations,
    /// The translated descriptions.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub description_localizations: Localizations,
    /// The ID of the guild the command is registered in, or `None` for a global command.
    #[serde(default, deserialize_with = "internal::opt_id")]
    pub guild_id: Option<u64>,
    /// The permissions that members need by default to use the command.
    #[serde(default, deserialize_with = "opt_bits")]
    pub default_member_permissions: Option<Permissions>,
    /// Whether the command can be used in direct messages.
    #[serde(default = "yes", deserialize_with = "opt_true")]
    pub dm_permission: bool,
    /// Where the command can be used, if the command says so.
    #[serde(default, rename = "contexts", deserialize_with = "contexts")]
    pub allowed_contexts: Option<AppCommandContext>,
    /// Which kinds of installation the command is available for, if the command says so.
    #[serde(default, rename = "integration_types", deserialize_with = "installs")]
    pub allowed_installs: Option<AppInstallationType>,
    /// Whether the command is age-restricted.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub nsfw: bool,
    #[serde(default, deserialize_with = "internal::lenient")]
    options: Vec<OptionData>,
}

/// A command as Discord knows it, from [`CommandTree::sync`](super::CommandTree::sync) or
/// [`CommandTree::fetch_commands`](super::CommandTree::fetch_commands).
///
/// To declare a command, use [`Command`](super::Command) instead.
#[derive(Clone)]
pub struct AppCommand {
    state: State,
    data: Arc<AppCommandData>,
}
handle!(AppCommand => AppCommandData);

impl fmt::Display for AppCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

impl fmt::Debug for AppCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<AppCommand id={} name={:?} type={:?}>", self.id, self.name, self.type_)
    }
}

impl AppCommand {
    pub(crate) fn new(state: &State, data: AppCommandData) -> Self {
        Self { state: state.clone(), data: Arc::new(data) }
    }

    /// Text that mentions the command, which users can click to run it.
    pub fn mention(&self) -> String {
        format!("</{}:{}>", self.name, self.id)
    }

    /// The guild the command is registered in, if it is in the cache.
    pub fn guild(&self) -> Option<Guild> {
        self.state.get_guild(self.guild_id?)
    }

    /// The parameters of the command, or the commands of the group.
    pub fn options(&self) -> Vec<AppCommandOption> {
        AppCommandOption::list(&self.data.options, &AppCommandParent::Command(self.clone()))
    }

    /// The command as Discord's JSON.
    pub fn to_dict(&self) -> Value {
        json!({
            "id": self.id,
            "type": self.type_,
            "application_id": self.application_id,
            "name": self.name,
            "description": self.description,
            "name_localizations": localizations(&self.name_localizations),
            "description_localizations": localizations(&self.description_localizations),
            "contexts": self.allowed_contexts.map(|contexts| contexts.to_array()),
            "integration_types": self.allowed_installs.map(|installs| installs.to_array()),
            "options": self.data.options.iter().map(OptionData::to_dict).collect::<Vec<_>>(),
        })
    }

    fn known_application(&self) -> Result<u64> {
        crate::emoji::application_id(&self.state)
    }

    /// Deletes the command from Discord.
    pub async fn delete(&self) -> Result<()> {
        let (application_id, command_id) = (self.known_application()?, self.id);
        let route = match self.guild_id {
            Some(guild_id) => route!(DELETE
                "/applications/{application_id}/guilds/{guild_id}/commands/{command_id}",
                application_id, guild_id, command_id),
            None => {
                route!(DELETE "/applications/{application_id}/commands/{command_id}", application_id, command_id)
            }
        };
        self.state.http.execute(route).await
    }

    /// Changes the command on Discord. Changes are undone when you sync the tree again.
    pub fn edit(&self) -> EditAppCommand {
        EditAppCommand::new(self.clone())
    }

    /// Fetches who may use this command in a guild.
    ///
    /// Fails with [`Error::NotFound`](crate::Error::NotFound) if the guild has not changed the command's permissions.
    pub async fn fetch_permissions(
        &self,
        guild: impl crate::abc::Snowflake,
    ) -> Result<GuildAppCommandPermissions> {
        let (application_id, guild_id) = (self.known_application()?, guild.id());
        let route = route!(GET
            "/applications/{application_id}/guilds/{guild_id}/commands/{command_id}/permissions",
            application_id, guild_id, command_id = self.id);
        let data: GuildPermissionsPayload = self.state.http.request(route).await?;
        let guild = self.state.get_guild(guild_id).unwrap_or_else(|| Guild::uncached(&self.state, guild_id));
        Ok(GuildAppCommandPermissions {
            command: self.clone(),
            id: data.id,
            application_id: data.application_id,
            guild_id,
            permissions: AppCommandPermissions::list(&guild, data.permissions),
            guild,
        })
    }
}

builder! {
    /// The request of [`AppCommand::edit`]. Await it to send it.
    ///
    /// discord.py accepts `default_member_permissions` and `dm_permission` too, but forgets to send them.
    /// Here they work.
    pub struct EditAppCommand => AppCommand {
        [command: AppCommand],
        /// The new name.
        name: [into] String,
        /// The new description.
        description: [into] String,
        /// The permissions that members need by default. `None` lets everyone use it.
        default_member_permissions: [nullable] Permissions,
        /// Whether the command can be used in direct messages. Ignored for commands of a guild.
        dm_permission: [set] bool,
        /// The parameters that replace the current ones.
        options: [list] AppCommandOption,
    }
}

impl EditAppCommand {
    async fn run(self) -> Result<AppCommand> {
        let command = self.command;
        let (application_id, command_id) = (command.known_application()?, command.id);
        let mut body = JsonMap::new();
        body.opt("name", &self.name).opt("description", &self.description);
        body.opt(
            "default_member_permissions",
            &self.default_member_permissions.map(|p| p.map(|p| p.value().to_string())),
        );
        body.opt(
            "options",
            &self.options.map(|list| list.iter().map(AppCommandOption::to_dict).collect::<Vec<_>>()),
        );
        if command.guild_id.is_none() {
            body.opt("dm_permission", &self.dm_permission);
        }
        if body.is_empty() {
            return Ok(command);
        }
        let route = match command.guild_id {
            Some(guild_id) => route!(PATCH
                "/applications/{application_id}/guilds/{guild_id}/commands/{command_id}",
                application_id, guild_id, command_id),
            None => {
                route!(PATCH "/applications/{application_id}/commands/{command_id}", application_id, command_id)
            }
        };
        let data = command.state.http.request(route.body(body)).await?;
        Ok(AppCommand::new(&command.state, data))
    }
}

fn localizations(map: &Localizations) -> Map<String, Value> {
    map.iter().map(|(locale, text)| (locale.value().to_owned(), text.as_str().into())).collect()
}

/// A number that is a whole number in some options and not in others.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Number {
    /// A whole number.
    Integer(i64),
    /// Any other number.
    Float(f64),
}

impl Number {
    /// The number as `f64`.
    pub fn as_f64(self) -> f64 {
        match self {
            Self::Integer(value) => value as f64,
            Self::Float(value) => value,
        }
    }
}

impl fmt::Display for Number {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Integer(value) => value.fmt(f),
            Self::Float(value) => value.fmt(f),
        }
    }
}

impl From<i64> for Number {
    fn from(value: i64) -> Self {
        Self::Integer(value)
    }
}
impl From<f64> for Number {
    fn from(value: f64) -> Self {
        Self::Float(value)
    }
}

/// An option as Discord sends it, of a parameter, a subcommand or a group.
#[derive(Clone, Debug, Deserialize)]
#[serde(from = "OptionPayload")]
enum OptionData {
    Argument(Arc<ArgumentData>),
    Group(Arc<AppCommandGroupData>),
}

/// The data of an [`Argument`].
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct ArgumentData {
    /// The type of the values.
    pub type_: AppCommandOptionType,
    /// The name of the parameter.
    pub name: String,
    /// The description of the parameter.
    pub description: String,
    /// The translated names.
    pub name_localizations: Localizations,
    /// The translated descriptions.
    pub description_localizations: Localizations,
    /// Whether the user must fill it in.
    pub required: bool,
    /// The choices that the user has.
    pub choices: Vec<Choice>,
    /// The types of channel that can be chosen. Empty for all.
    pub channel_types: Vec<ChannelType>,
    /// The smallest number that can be entered.
    pub min_value: Option<Number>,
    /// The largest number that can be entered.
    pub max_value: Option<Number>,
    /// The smallest length of the text.
    pub min_length: Option<u32>,
    /// The largest length of the text.
    pub max_length: Option<u32>,
    /// Whether the bot suggests values while the user types.
    pub autocomplete: bool,
}

/// The data of an [`AppCommandGroup`].
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct AppCommandGroupData {
    /// Whether this is a subcommand or a group of subcommands.
    pub type_: AppCommandOptionType,
    /// The name of the subcommand.
    pub name: String,
    /// The description of the subcommand.
    pub description: String,
    /// The translated names.
    pub name_localizations: Localizations,
    /// The translated descriptions.
    pub description_localizations: Localizations,
    options: Vec<OptionData>,
}

#[derive(Deserialize)]
struct OptionPayload {
    #[serde(rename = "type", default)]
    kind: AppCommandOptionType,
    #[serde(default)]
    name: String,
    #[serde(default, deserialize_with = "internal::nullable")]
    description: String,
    #[serde(default, deserialize_with = "internal::nullable")]
    name_localizations: Localizations,
    #[serde(default, deserialize_with = "internal::nullable")]
    description_localizations: Localizations,
    #[serde(default, deserialize_with = "internal::nullable")]
    required: bool,
    #[serde(default, deserialize_with = "internal::lenient")]
    choices: Vec<Choice>,
    #[serde(default, deserialize_with = "internal::nullable")]
    channel_types: Vec<ChannelType>,
    #[serde(default)]
    min_value: Option<Number>,
    #[serde(default)]
    max_value: Option<Number>,
    #[serde(default)]
    min_length: Option<u32>,
    #[serde(default)]
    max_length: Option<u32>,
    #[serde(default, deserialize_with = "internal::nullable")]
    autocomplete: bool,
    #[serde(default, deserialize_with = "internal::lenient")]
    options: Vec<OptionData>,
}

impl From<OptionPayload> for OptionData {
    fn from(p: OptionPayload) -> Self {
        if matches!(p.kind, AppCommandOptionType::Subcommand | AppCommandOptionType::SubcommandGroup) {
            Self::Group(Arc::new(AppCommandGroupData {
                type_: p.kind,
                name: p.name,
                description: p.description,
                name_localizations: p.name_localizations,
                description_localizations: p.description_localizations,
                options: p.options,
            }))
        } else {
            Self::Argument(Arc::new(ArgumentData {
                type_: p.kind,
                name: p.name,
                description: p.description,
                name_localizations: p.name_localizations,
                description_localizations: p.description_localizations,
                required: p.required,
                choices: p.choices,
                channel_types: p.channel_types,
                min_value: p.min_value,
                max_value: p.max_value,
                min_length: p.min_length,
                max_length: p.max_length,
                autocomplete: p.autocomplete,
            }))
        }
    }
}

impl OptionData {
    fn to_dict(&self) -> Value {
        match self {
            Self::Argument(data) => json!({
                "name": data.name,
                "type": data.type_,
                "description": data.description,
                "required": data.required,
                "choices": data.choices.iter().map(Choice::to_dict).collect::<Vec<_>>(),
                "channel_types": data.channel_types,
                "min_value": data.min_value,
                "max_value": data.max_value,
                "min_length": data.min_length,
                "max_length": data.max_length,
                "autocomplete": data.autocomplete,
                "options": [],
                "name_localizations": localizations(&data.name_localizations),
                "description_localizations": localizations(&data.description_localizations),
            }),
            Self::Group(data) => json!({
                "name": data.name,
                "type": data.type_,
                "description": data.description,
                "options": data.options.iter().map(Self::to_dict).collect::<Vec<_>>(),
                "name_localizations": localizations(&data.name_localizations),
                "description_localizations": localizations(&data.description_localizations),
            }),
        }
    }
}

/// What an option belongs to.
#[derive(Clone, Debug, PartialEq)]
pub enum AppCommandParent {
    /// The command itself.
    Command(AppCommand),
    /// A subcommand or a group of subcommands.
    Group(Box<AppCommandGroup>),
}

/// An option of an [`AppCommand`].
#[derive(Clone, Debug, PartialEq)]
pub enum AppCommandOption {
    /// A parameter.
    Argument(Argument),
    /// A subcommand or a group of subcommands.
    Group(AppCommandGroup),
}

impl AppCommandOption {
    fn list(options: &[OptionData], parent: &AppCommandParent) -> Vec<Self> {
        let option = |option: &OptionData| match option {
            OptionData::Argument(data) => {
                Self::Argument(Argument { parent: parent.clone(), data: data.clone() })
            }
            OptionData::Group(data) => {
                Self::Group(AppCommandGroup { parent: parent.clone(), data: data.clone() })
            }
        };
        options.iter().map(option).collect()
    }

    /// The option as Discord's JSON.
    pub fn to_dict(&self) -> Value {
        match self {
            Self::Argument(argument) => argument.to_dict(),
            Self::Group(group) => group.to_dict(),
        }
    }
}

impl From<Argument> for AppCommandOption {
    fn from(argument: Argument) -> Self {
        Self::Argument(argument)
    }
}
impl From<AppCommandGroup> for AppCommandOption {
    fn from(group: AppCommandGroup) -> Self {
        Self::Group(group)
    }
}

/// A parameter of an [`AppCommand`].
#[derive(Clone)]
pub struct Argument {
    /// The command or subcommand that the parameter belongs to.
    pub parent: AppCommandParent,
    data: Arc<ArgumentData>,
}

impl Argument {
    /// The parameter as Discord's JSON.
    pub fn to_dict(&self) -> Value {
        OptionData::Argument(self.data.clone()).to_dict()
    }
}

/// A subcommand of an [`AppCommand`], or a group of subcommands.
#[derive(Clone)]
pub struct AppCommandGroup {
    /// The command or group that this belongs to.
    pub parent: AppCommandParent,
    data: Arc<AppCommandGroupData>,
}

impl AppCommandGroup {
    /// The parameters of the subcommand, or the subcommands of the group.
    pub fn options(&self) -> Vec<AppCommandOption> {
        AppCommandOption::list(&self.data.options, &AppCommandParent::Group(Box::new(self.clone())))
    }

    /// The name with the names of the parents in front, as the user types it.
    pub fn qualified_name(&self) -> String {
        match &self.parent {
            AppCommandParent::Command(command) => format!("{} {}", command.name, self.name),
            AppCommandParent::Group(group) => format!("{} {}", group.qualified_name(), self.name),
        }
    }

    /// Text that mentions the subcommand, which users can click to run it.
    pub fn mention(&self) -> String {
        let mut parent = &self.parent;
        while let AppCommandParent::Group(group) = parent {
            parent = &group.parent;
        }
        let AppCommandParent::Command(command) = parent else { unreachable!("groups were skipped above") };
        format!("</{}:{}>", self.qualified_name(), command.id)
    }

    /// The subcommand as Discord's JSON.
    pub fn to_dict(&self) -> Value {
        OptionData::Group(self.data.clone()).to_dict()
    }
}

macro_rules! option {
    ($($name:ident => $data:ident),*) => { $(
        impl Deref for $name {
            type Target = $data;
            fn deref(&self) -> &$data { &self.data }
        }
        impl PartialEq for $name {
            fn eq(&self, other: &Self) -> bool {
                self.data.name == other.data.name && self.data.type_ == other.data.type_ && self.parent == other.parent
            }
        }
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "<{} name={:?} type={:?}>", stringify!($name), self.name, self.type_)
            }
        }
    )* };
}
option!(Argument => ArgumentData, AppCommandGroup => AppCommandGroupData);

/// The value of a [`Choice`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ChoiceValue {
    /// A whole number.
    Integer(i64),
    /// Any other number.
    Number(f64),
    /// A text.
    String(String),
}

impl ChoiceValue {
    /// The type of option that the value fits.
    pub fn option_type(&self) -> AppCommandOptionType {
        match self {
            Self::Integer(_) => AppCommandOptionType::Integer,
            Self::Number(_) => AppCommandOptionType::Number,
            Self::String(_) => AppCommandOptionType::String,
        }
    }
}

impl fmt::Display for ChoiceValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Integer(value) => value.fmt(f),
            Self::Number(value) => value.fmt(f),
            Self::String(value) => value.fmt(f),
        }
    }
}

macro_rules! choice_values {
    ($($t:ty => |$value:ident| $variant:expr),* $(,)?) => { $(
        impl From<$t> for ChoiceValue {
            fn from($value: $t) -> Self { $variant }
        }
    )* };
}
choice_values! {
    &str => |value| Self::String(value.to_owned()),
    String => |value| Self::String(value),
    &String => |value| Self::String(value.clone()),
    i8 => |value| Self::Integer(value.into()),
    i16 => |value| Self::Integer(value.into()),
    i32 => |value| Self::Integer(value.into()),
    i64 => |value| Self::Integer(value),
    u8 => |value| Self::Integer(value.into()),
    u16 => |value| Self::Integer(value.into()),
    u32 => |value| Self::Integer(value.into()),
    f32 => |value| Self::Number(value.into()),
    f64 => |value| Self::Number(value),
}

/// One of the values that a user can pick for a parameter.
///
/// ```
/// use discord::app_commands::Choice;
///
/// let colours: [Choice; 2] = [Choice::new("Red", 1), Choice::new("Green", 2)];
/// ```
///
/// As the type of a parameter, `Choice<i64>` and `Choice<String>` tell you the name of the choice that the
/// user picked as well as its value.
#[derive(Clone, Debug, Deserialize)]
pub struct Choice<T = ChoiceValue> {
    /// The name that the user sees.
    #[serde(deserialize_with = "choice_name")]
    pub name: locale_str,
    /// The value that the bot gets. Texts can have up to 100 characters.
    pub value: T,
    /// The translated names.
    #[serde(default, deserialize_with = "choice_localizations")]
    pub name_localizations: Localizations,
}

fn choice_name<'de, D: Deserializer<'de>>(d: D) -> Result<locale_str, D::Error> {
    String::deserialize(d).map(Into::into)
}

fn choice_localizations<'de, D: Deserializer<'de>>(d: D) -> Result<Localizations, D::Error> {
    internal::nullable(d)
}

impl<T: PartialEq> PartialEq for Choice<T> {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.value == other.value
    }
}

macro_rules! untyped_choice {
    ($($t:ty),*) => {$(
        impl From<Choice<$t>> for Choice {
            fn from(choice: Choice<$t>) -> Self {
                Self {
                    name: choice.name,
                    value: choice.value.into(),
                    name_localizations: choice.name_localizations,
                }
            }
        }
    )*};
}
untyped_choice!(String, i64, f64);

impl Choice {
    /// The choice as Discord's JSON.
    pub fn to_dict(&self) -> Value {
        let mut base = json!({"name": self.name.message, "value": self.value});
        if !self.name_localizations.is_empty() {
            base["name_localizations"] = localizations(&self.name_localizations).into();
        }
        base
    }

    fn context(&self) -> TranslationContext {
        TranslationContext::new(
            TranslationContextLocation::ChoiceName,
            TranslationContextData::Choice(self.clone()),
        )
    }

    pub(crate) async fn translated(
        &self,
        translator: &AnyTranslator,
        auto: bool,
    ) -> Result<Value, AppCommandError> {
        let mut base = self.to_dict();
        let names = translator.all(self.name.translatable(auto), &self.context()).await?;
        if !names.is_empty() {
            base["name_localizations"] = names.into();
        }
        Ok(base)
    }

    /// The choice in one language, for the answer to an autocomplete.
    pub(crate) async fn translated_for(
        &self,
        translator: &AnyTranslator,
        locale: Locale,
    ) -> Result<Value, AppCommandError> {
        let mut base = self.to_dict();
        if let Some(name) = self.name.translatable(false)
            && let Some(name) = translator.translate(name, locale, &self.context()).await?
        {
            base["name"] = name.into();
        }
        Ok(base)
    }
}

impl<T> Choice<T> {
    /// Creates a choice.
    pub fn new(name: impl Into<locale_str>, value: impl Into<T>) -> Self {
        Self { name: name.into(), value: value.into(), name_localizations: Localizations::new() }
    }

    /// Sets the translated names, if you do not use a translator.
    #[must_use]
    pub fn name_localizations(mut self, name_localizations: impl Into<Localizations>) -> Self {
        self.name_localizations = name_localizations.into();
        self
    }
}

/// A channel or thread that was sent along with an interaction.
#[derive(Clone, Debug)]
pub(crate) enum ResolvedChannel {
    Channel(Arc<AppCommandChannelData>),
    Thread(Arc<AppCommandThreadData>),
}

impl<'de> Deserialize<'de> for ResolvedChannel {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Extra {
            #[serde(default, deserialize_with = "internal::nullable")]
            last_pin_timestamp: Option<DateTime>,
            #[serde(default, deserialize_with = "internal::opt_id")]
            permissions: Option<u64>,
        }
        fn parse(text: &str) -> serde_json::Result<ResolvedChannel> {
            let p: ChannelPayload = serde_json::from_str(text)?;
            let extra: Extra = serde_json::from_str(text)?;
            let permissions = extra.permissions.unwrap_or(0);
            if matches!(
                p.kind,
                ChannelType::NewsThread | ChannelType::PublicThread | ChannelType::PrivateThread
            ) {
                let thread = ThreadData::from_json(text)?;
                let data = AppCommandThreadData { permissions, guild_id: p.guild_id, thread };
                return Ok(ResolvedChannel::Thread(Arc::new(data)));
            }
            Ok(ResolvedChannel::Channel(Arc::new(AppCommandChannelData {
                id: p.id,
                type_: p.kind,
                name: p.name.unwrap_or_default(),
                permissions,
                guild_id: p.guild_id,
                category_id: p.parent_id,
                topic: p.topic,
                position: p.position,
                last_message_id: p.last_message_id,
                last_pin_timestamp: extra.last_pin_timestamp,
                slowmode_delay: p.rate_limit_per_user,
                nsfw: p.nsfw,
                flags: p.flags,
            })))
        }
        parse(Box::<RawValue>::deserialize(d)?.get()).map_err(serde::de::Error::custom)
    }
}

/// The data of an [`AppCommandChannel`].
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct AppCommandChannelData {
    /// The ID of the channel.
    pub id: u64,
    /// The type of the channel.
    pub type_: ChannelType,
    /// The name of the channel.
    pub name: String,
    /// The ID of the category the channel is in.
    pub category_id: Option<u64>,
    /// The topic of the channel.
    pub topic: Option<String>,
    /// The position in the list of channels.
    pub position: i32,
    /// The ID of the last message in the channel. The message may have been deleted.
    pub last_message_id: Option<u64>,
    /// When a message was last pinned.
    pub last_pin_timestamp: Option<DateTime>,
    /// How many seconds a member must wait between messages.
    pub slowmode_delay: u32,
    /// Whether the channel is age-restricted.
    pub nsfw: bool,
    permissions: u64,
    guild_id: Option<u64>,
    flags: u64,
}

/// A channel that a user picked for a parameter.
///
/// Discord sends only part of the channel. [`resolve`](Self::resolve) looks up the whole channel in the
/// cache and [`fetch`](Self::fetch) asks Discord for it.
#[derive(Clone)]
pub struct AppCommandChannel {
    state: State,
    /// The ID of the guild the channel is in.
    pub guild_id: u64,
    data: Arc<AppCommandChannelData>,
}
handle!(AppCommandChannel => AppCommandChannelData);

/// The data of an [`AppCommandThread`].
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct AppCommandThreadData {
    permissions: u64,
    guild_id: Option<u64>,
    thread: ThreadData,
}

impl Deref for AppCommandThreadData {
    type Target = ThreadData;
    fn deref(&self) -> &ThreadData {
        &self.thread
    }
}

/// A thread that a user picked for a parameter.
///
/// Like [`AppCommandChannel`], but for threads.
#[derive(Clone)]
pub struct AppCommandThread {
    state: State,
    /// The ID of the guild the thread is in.
    pub guild_id: u64,
    data: Arc<AppCommandThreadData>,
}
handle!(AppCommandThread => AppCommandThreadData);

macro_rules! resolved_channel {
    ($($name:ident => $data:ident, $what:literal);*) => { $(
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str(&self.name) }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "<{} id={} name={:?} type={:?}>", stringify!($name), self.id, self.name, self.type_())
            }
        }

        impl $name {
            pub(crate) fn new(state: &State, guild_id: Option<u64>, data: Arc<$data>) -> Self {
                Self { state: state.clone(), guild_id: data.guild_id.or(guild_id).unwrap_or(0), data }
            }

            /// The guild, if it is in the cache.
            pub fn guild(&self) -> Option<Guild> { self.state.get_guild(self.guild_id) }

            #[doc = concat!("What the user who ran the command may do in the ", $what, ".")]
            pub fn permissions(&self) -> Permissions { Permissions::from_value(self.data.permissions) }

            /// Text that mentions it.
            pub fn mention(&self) -> String { format!("<#{}>", self.id) }

            /// A link that opens it in the Discord client.
            pub fn jump_url(&self) -> String {
                format!("https://discord.com/channels/{}/{}", self.guild_id, self.id)
            }

            #[doc = concat!("Fetches the whole ", $what, " from Discord.")]
            pub async fn fetch(&self) -> Result<Channel> {
                self.state.client().fetch_channel(self.id).await
            }
        }
    )* };
}
resolved_channel!(AppCommandChannel => AppCommandChannelData, "channel"; AppCommandThread => AppCommandThreadData, "thread");

impl AppCommandChannel {
    /// The type of the channel.
    pub fn type_(&self) -> ChannelType {
        self.data.type_
    }

    /// The flags of the channel.
    pub fn flags(&self) -> ChannelFlags {
        ChannelFlags::from_value(self.data.flags)
    }

    /// Whether the channel is age-restricted.
    pub fn is_nsfw(&self) -> bool {
        self.nsfw
    }

    /// Whether this is a news channel.
    pub fn is_news(&self) -> bool {
        self.type_() == ChannelType::News
    }

    /// The whole channel, if it is in the cache.
    pub fn resolve(&self) -> Option<GuildChannel> {
        self.guild()?.get_channel(self.id)
    }
}

impl AppCommandThread {
    /// The type of the thread.
    pub fn type_(&self) -> ChannelType {
        self.data.kind
    }

    /// The flags of the thread.
    pub fn flags(&self) -> ChannelFlags {
        ChannelFlags::from_value(self.data.flags)
    }

    /// The ID of the last message in the thread. The message may have been deleted.
    pub fn last_message_id(&self) -> Option<u64> {
        self.data.last_message_id.get()
    }

    /// When the thread was created. Unknown for threads from before 9 January 2022.
    pub fn created_at(&self) -> Option<DateTime> {
        self.data.created_at
    }

    /// The channel that the thread is in, if it is in the cache.
    pub fn parent(&self) -> Option<GuildChannel> {
        self.guild()?.get_channel(self.parent_id)
    }

    /// The member who created the thread, if they are in the cache.
    pub fn owner(&self) -> Option<Member> {
        self.guild()?.get_member(self.owner_id?)
    }

    /// The tags of the thread, if it is a forum post and the forum is in the cache.
    pub fn applied_tags(&self) -> Vec<crate::ForumTag> {
        let Some(GuildChannel::Forum(forum)) = self.parent() else { return Vec::new() };
        self.data.applied_tags.iter().filter_map(|id| forum.get_tag(*id)).collect()
    }

    /// The whole thread, if it is in the cache.
    pub fn resolve(&self) -> Option<Thread> {
        self.guild()?.get_thread(self.id)
    }
}

/// All channels of a guild, as the target of a permission.
#[derive(Clone, Debug, PartialEq)]
pub struct AllChannels {
    /// The guild whose channels are meant.
    pub guild: Guild,
}

impl AllChannels {
    /// The ID that Discord uses for "all channels": the guild's ID minus one.
    pub fn id(&self) -> u64 {
        self.guild.id.wrapping_sub(1)
    }
}

/// Who or what an [`AppCommandPermissions`] is about.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum AppCommandPermissionTarget {
    /// All channels of the guild.
    AllChannels(AllChannels),
    /// One channel.
    Channel(GuildChannel),
    /// A member of the guild.
    Member(Member),
    /// A user that is not in the cache as a member.
    User(User),
    /// Everyone with a role.
    Role(Role),
    /// Something that is not in the cache.
    Object(Object),
}

/// Whether a role, user or channel may use a command.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct AppCommandPermissions {
    /// The guild the permission is for.
    pub guild: Guild,
    /// The ID of the role, user or channel.
    pub id: u64,
    /// What the ID belongs to.
    pub type_: AppCommandPermissionType,
    /// `true` if they may use the command, `false` if not.
    pub permission: bool,
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct PermissionPayload {
    #[serde(deserialize_with = "internal::id")]
    id: u64,
    #[serde(rename = "type")]
    kind: AppCommandPermissionType,
    permission: bool,
}

#[derive(Deserialize)]
struct GuildPermissionsPayload {
    #[serde(deserialize_with = "internal::id")]
    id: u64,
    #[serde(deserialize_with = "internal::id")]
    application_id: u64,
    #[serde(default, deserialize_with = "internal::lenient")]
    permissions: Vec<PermissionPayload>,
}

impl AppCommandPermissions {
    pub(crate) fn list(guild: &Guild, data: Vec<PermissionPayload>) -> Vec<Self> {
        let new = |p: PermissionPayload| Self {
            guild: guild.clone(),
            id: p.id,
            type_: p.kind,
            permission: p.permission,
        };
        data.into_iter().map(new).collect()
    }

    /// The role, user or channel.
    pub fn target(&self) -> AppCommandPermissionTarget {
        use AppCommandPermissionTarget as Target;
        let (guild, id) = (&self.guild, self.id);
        let found = match self.type_ {
            AppCommandPermissionType::User => (guild.get_member(id).map(Target::Member))
                .or_else(|| guild.state.get_user(id).map(Target::User)),
            AppCommandPermissionType::Channel if id == guild.id.wrapping_sub(1) => {
                Some(Target::AllChannels(AllChannels { guild: guild.clone() }))
            }
            AppCommandPermissionType::Channel => guild.get_channel(id).map(Target::Channel),
            AppCommandPermissionType::Role => guild.get_role(id).map(Target::Role),
            _ => None,
        };
        found.unwrap_or(Target::Object(Object::new(id)))
    }

    /// The permission as Discord's JSON.
    pub fn to_dict(&self) -> Value {
        json!({"id": self.id, "type": self.type_, "permission": self.permission})
    }
}

/// Who may use a command in a guild, from [`AppCommand::fetch_permissions`].
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct GuildAppCommandPermissions {
    /// The command.
    pub command: AppCommand,
    /// The ID of the command, or of the application if these are the permissions of all its commands.
    pub id: u64,
    /// The ID of the application.
    pub application_id: u64,
    /// The ID of the guild.
    pub guild_id: u64,
    /// The guild. Only its ID is filled in if it is not in the cache.
    pub guild: Guild,
    /// The permissions.
    pub permissions: Vec<AppCommandPermissions>,
}

impl GuildAppCommandPermissions {
    /// The permissions as Discord's JSON.
    pub fn to_dict(&self) -> Value {
        json!({"permissions": self.permissions.iter().map(AppCommandPermissions::to_dict).collect::<Vec<_>>()})
    }
}
