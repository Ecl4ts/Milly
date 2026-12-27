//! The error hierarchy of the command framework.
//!
//! Exceptions that subclass `BadArgument`, `CheckFailure` or `ArgumentParsingError` in discord.py
//! are variants of the enum with that name, so matching `CommandError::BadArgument(_)` catches all
//! of them, like `except commands.BadArgument` does.

use std::fmt;
use std::sync::Arc;

use super::Flag;
use super::cooldowns::{BucketType, Cooldown};
use super::parameters::Parameter;
use crate::Error;

macro_rules! errors {
    ($(#[$m:meta])* $name:ident {
        $( $(#[$vm:meta])* $v:ident $( { $( $(#[$fm:meta])* $f:ident : $t:ty ),* $(,)? } )? $( ( $inner:ty ) )? ),* $(,)?
    }) => {
        $(#[$m])*
        #[derive(Clone, Debug)]
        #[non_exhaustive]
        pub enum $name { $( $(#[$vm])* $v $( { $( $(#[$fm])* $f: $t ),* } )? $( ( $inner ) )? ),* }
    };
}

errors! {
    /// Any error of the command framework.
    CommandError {
        /// A converter raised an error that is not a `CommandError`.
        ConversionError {
            /// The name of the converter's output type.
            converter: &'static str,
            /// The error that was raised.
            original: Arc<Error>,
        },
        /// The user's input could not be used. Prefer [`CommandError::is_user_input_error`] for
        /// catching the whole family.
        UserInputError(String),
        /// There is no command with the given name.
        CommandNotFound(String),
        /// A required parameter was left out.
        MissingRequiredArgument {
            /// The parameter.
            param: Parameter,
        },
        /// A required attachment was left out.
        MissingRequiredAttachment {
            /// The parameter.
            param: Parameter,
        },
        /// More arguments were given than the command takes, and `ignore_extra` is off.
        TooManyArguments(String),
        /// An argument could not be converted.
        BadArgument(BadArgument),
        /// None of the types of a union accepted the argument.
        BadUnionArgument {
            /// The parameter.
            param: Parameter,
            /// The names of the types that were tried.
            converters: Vec<&'static str>,
            /// Why each of them failed.
            errors: Vec<CommandError>,
        },
        /// The argument is none of the allowed literals.
        BadLiteralArgument {
            /// The parameter.
            param: Parameter,
            /// The allowed values.
            literals: Vec<String>,
            /// Why each of them failed.
            errors: Vec<CommandError>,
            /// What was given instead.
            argument: String,
        },
        /// The quotes in the message do not make sense.
        ArgumentParsingError(ArgumentParsingError),
        /// A check did not pass.
        CheckFailure(CheckFailure),
        /// The command is disabled.
        DisabledCommand(String),
        /// The command itself raised an error.
        CommandInvokeError {
            /// The error that was raised.
            original: Arc<Error>,
        },
        /// The command is on cooldown.
        CommandOnCooldown {
            /// The cooldown that was hit.
            cooldown: Cooldown,
            /// How many seconds to wait.
            retry_after: f64,
            /// Who shares the cooldown.
            type_: BucketType,
        },
        /// Too many people are using the command at once.
        MaxConcurrencyReached {
            /// How many are allowed at once.
            number: u32,
            /// Who shares the limit.
            per: BucketType,
        },
        /// The application command side of a hybrid command failed.
        HybridCommandError {
            /// The error that was raised.
            original: Arc<crate::app_commands::AppCommandError>,
        },
    }
}

errors! {
    /// An argument could not be converted. Every variant except `Message` is a subclass in
    /// discord.py.
    BadArgument {
        /// A plain `BadArgument` with a message.
        Message(String),
        /// The text is neither an ID nor a mention.
        ObjectNotFound { /// The text.
            argument: String },
        /// No such member.
        MemberNotFound { /// The text.
            argument: String },
        /// No such guild.
        GuildNotFound { /// The text.
            argument: String },
        /// No such user.
        UserNotFound { /// The text.
            argument: String },
        /// No such message.
        MessageNotFound { /// The text.
            argument: String },
        /// The bot cannot read messages in the channel.
        ChannelNotReadable { /// The channel.
            argument: crate::Channel },
        /// No such channel.
        ChannelNotFound { /// The text.
            argument: String },
        /// No such thread.
        ThreadNotFound { /// The text.
            argument: String },
        /// Not a colour.
        BadColourArgument { /// The text.
            argument: String },
        /// No such role.
        RoleNotFound { /// The text.
            argument: String },
        /// The invite is invalid or expired.
        BadInviteArgument { /// The text.
            argument: String },
        /// No such emoji.
        EmojiNotFound { /// The text.
            argument: String },
        /// Not an emoji.
        PartialEmojiConversionFailure { /// The text.
            argument: String },
        /// No such sticker.
        GuildStickerNotFound { /// The text.
            argument: String },
        /// No such scheduled event.
        ScheduledEventNotFound { /// The text.
            argument: String },
        /// No such soundboard sound.
        SoundboardSoundNotFound { /// The text.
            argument: String },
        /// Something is wrong with the flags.
        FlagError(FlagError),
        /// Not a yes or no.
        BadBoolArgument { /// The text.
            argument: String },
        /// Not a time.
        BadTimestampArgument { /// The text.
            argument: String },
        /// The number or length is out of range.
        RangeError {
            /// The value, as text.
            value: String,
            /// The smallest allowed value.
            minimum: Option<String>,
            /// The largest allowed value.
            maximum: Option<String>,
            /// Whether `value` is text, whose length is limited.
            is_text: bool,
        },
    }
}

errors! {
    /// A check did not pass. Every variant except `Message` is a subclass in discord.py.
    CheckFailure {
        /// A plain `CheckFailure` with a message.
        Message(String),
        /// Every check of `check_any` failed.
        CheckAnyFailure {
            /// Why each check failed.
            errors: Vec<CheckFailure>,
        },
        /// The command only works in private messages.
        PrivateMessageOnly,
        /// The command does not work in private messages.
        NoPrivateMessage,
        /// Only the owner of the bot can use the command.
        NotOwner(String),
        /// The user lacks a role.
        MissingRole {
            /// The role's name or ID.
            missing_role: RoleRef,
        },
        /// The bot lacks a role.
        BotMissingRole {
            /// The role's name or ID.
            missing_role: RoleRef,
        },
        /// The user has none of the roles.
        MissingAnyRole {
            /// The roles' names or IDs.
            missing_roles: Vec<RoleRef>,
        },
        /// The bot has none of the roles.
        BotMissingAnyRole {
            /// The roles' names or IDs.
            missing_roles: Vec<RoleRef>,
        },
        /// The channel is not age-restricted.
        NSFWChannelRequired {
            /// The channel.
            channel: crate::channel::MessageableChannel,
        },
        /// The user lacks permissions.
        MissingPermissions {
            /// The names of the permissions.
            missing_permissions: Vec<&'static str>,
        },
        /// The bot lacks permissions.
        BotMissingPermissions {
            /// The names of the permissions.
            missing_permissions: Vec<&'static str>,
        },
    }
}

errors! {
    /// The quotes in the message do not make sense.
    ArgumentParsingError {
        /// A quote in the middle of a word.
        UnexpectedQuoteError {
            /// The quote.
            quote: char,
        },
        /// A closing quote that is not followed by a space.
        InvalidEndOfQuotedStringError {
            /// The character that followed.
            char: char,
        },
        /// An opening quote that is never closed.
        ExpectedClosingQuoteError {
            /// The quote that is missing.
            close_quote: char,
        },
    }
}

/// A role given by name or ID.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RoleRef {
    /// The ID of the role.
    Id(u64),
    /// The name of the role.
    Name(String),
}
impl RoleRef {
    /// The name or ID in quotes.
    pub(crate) fn quoted(&self) -> String {
        match self {
            Self::Id(id) => format!("'{id}'"),
            name => name.to_string(),
        }
    }
}
impl From<u64> for RoleRef {
    fn from(id: u64) -> Self {
        Self::Id(id)
    }
}
impl From<&str> for RoleRef {
    fn from(name: &str) -> Self {
        Self::Name(name.to_owned())
    }
}
/// Prints like Python's `repr`.
impl fmt::Display for RoleRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Id(id) => id.fmt(f),
            Self::Name(name) => write!(f, "'{name}'"),
        }
    }
}

/// `a`, `a or b`, `a, b, or c`: how discord.py joins lists in error messages.
pub(crate) fn human_join(items: &[String], last: &str) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [a, b] => format!("{a} {last} {b}"),
        [rest @ .., end] => format!("{}, {last} {end}", rest.join(", ")),
    }
}

pub(crate) fn permissions(missing: &[&'static str]) -> String {
    let title = |name: &str| {
        let words = name.replace('_', " ").replace("guild", "server");
        let capitalised = words.split(' ').map(|word| {
            let mut chars = word.chars();
            chars.next().map(|c| c.to_uppercase().chain(chars).collect::<String>()).unwrap_or_default()
        });
        capitalised.collect::<Vec<_>>().join(" ")
    };
    human_join(&missing.iter().map(|name| title(name)).collect::<Vec<_>>(), "and")
}

impl CommandError {
    /// Whether the error is a `UserInputError` or a subclass of it in discord.py.
    pub fn is_user_input_error(&self) -> bool {
        matches!(
            self,
            Self::UserInputError(_)
                | Self::MissingRequiredArgument { .. }
                | Self::MissingRequiredAttachment { .. }
                | Self::TooManyArguments(_)
                | Self::BadArgument(_)
                | Self::BadUnionArgument { .. }
                | Self::BadLiteralArgument { .. }
                | Self::ArgumentParsingError(_)
        )
    }

    /// The error raised by the command, a converter or the application command side, if this wraps one.
    pub fn original(&self) -> Option<&Error> {
        match self {
            Self::ConversionError { original, .. } | Self::CommandInvokeError { original } => Some(original),
            _ => None,
        }
    }
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ConversionError { converter, original } => write!(f, "({converter}, {original:?})"),
            Self::UserInputError(m)
            | Self::CommandNotFound(m)
            | Self::TooManyArguments(m)
            | Self::DisabledCommand(m) => f.write_str(m),
            Self::MissingRequiredArgument { param } => {
                write!(f, "{} is a required argument that is missing.", param.displayed_name())
            }
            Self::MissingRequiredAttachment { param } => {
                write!(f, "{} is a required argument that is missing an attachment.", param.displayed_name())
            }
            Self::BadArgument(e) => e.fmt(f),
            Self::BadUnionArgument { param, converters, .. } => {
                let names: Vec<_> = converters.iter().map(|c| (*c).to_owned()).collect();
                write!(
                    f,
                    "Could not convert \"{}\" into {}.",
                    param.displayed_name(),
                    human_join(&names, "or")
                )
            }
            Self::BadLiteralArgument { param, literals, .. } => {
                let joined = human_join(literals, "or");
                write!(f, "Could not convert \"{}\" into the literal {joined}.", param.displayed_name())
            }
            Self::ArgumentParsingError(e) => e.fmt(f),
            Self::CheckFailure(e) => e.fmt(f),
            Self::CommandInvokeError { original } => write!(f, "Command raised an exception: {original:?}"),
            Self::CommandOnCooldown { retry_after, .. } => {
                write!(f, "You are on cooldown. Try again in {retry_after:.2}s")
            }
            Self::MaxConcurrencyReached { number, per } => {
                let plural = if *number > 1 { "times" } else { "time" };
                let per = match per {
                    BucketType::Default => "globally".to_owned(),
                    per => format!("per {per}"),
                };
                write!(
                    f,
                    "Too many people are using this command. It can only be used {number} {plural} {per} concurrently."
                )
            }
            Self::HybridCommandError { original } => write!(f, "Hybrid command raised an error: {original}"),
        }
    }
}

errors! {
    /// The flags of a [`FlagConverter`](super::FlagConverter) are wrong.
    FlagError {
        /// A flag was given too often.
        TooManyFlags {
            /// The flag.
            flag: &'static Flag,
            /// All values that were given.
            values: Vec<String>,
        },
        /// The value of a flag could not be converted.
        BadFlagArgument {
            /// The flag.
            flag: &'static Flag,
            /// The text.
            argument: String,
            /// Why it failed.
            original: Box<CommandError>,
        },
        /// A flag that is not optional is missing.
        MissingRequiredFlag { /// The flag.
            flag: &'static Flag },
        /// A flag has no value.
        MissingFlagArgument { /// The flag.
            flag: &'static Flag },
    }
}

impl fmt::Display for FlagError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooManyFlags { flag, values } => {
                write!(f, "Too many flag values, expected {} but received {}.", flag.max_args, values.len())
            }
            Self::BadFlagArgument { flag, .. } => {
                write!(f, "Could not convert to '{}' for flag '{}'", flag.annotation.name, flag.name)
            }
            Self::MissingRequiredFlag { flag } => write!(f, "Flag '{}' is required and missing", flag.name),
            Self::MissingFlagArgument { flag } => write!(f, "Flag '{}' does not have an argument", flag.name),
        }
    }
}

impl fmt::Display for BadArgument {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Message(m) => f.write_str(m),
            Self::ObjectNotFound { argument } => {
                write!(f, "'{argument}' does not follow a valid ID or mention format.")
            }
            Self::MemberNotFound { argument } => write!(f, "Member \"{argument}\" not found."),
            Self::GuildNotFound { argument } => write!(f, "Guild \"{argument}\" not found."),
            Self::UserNotFound { argument } => write!(f, "User \"{argument}\" not found."),
            Self::MessageNotFound { argument } => write!(f, "Message \"{argument}\" not found."),
            Self::ChannelNotReadable { argument } => write!(f, "Can't read messages in <#{}>.", argument.id),
            Self::ChannelNotFound { argument } => write!(f, "Channel \"{argument}\" not found."),
            Self::ThreadNotFound { argument } => write!(f, "Thread \"{argument}\" not found."),
            Self::BadColourArgument { argument } => write!(f, "Colour \"{argument}\" is invalid."),
            Self::RoleNotFound { argument } => write!(f, "Role \"{argument}\" not found."),
            Self::BadInviteArgument { argument } => write!(f, "Invite \"{argument}\" is invalid or expired."),
            Self::EmojiNotFound { argument } => write!(f, "Emoji \"{argument}\" not found."),
            Self::PartialEmojiConversionFailure { argument } => {
                write!(f, "Couldn't convert \"{argument}\" to PartialEmoji.")
            }
            Self::GuildStickerNotFound { argument } => write!(f, "Sticker \"{argument}\" not found."),
            Self::ScheduledEventNotFound { argument } => {
                write!(f, "ScheduledEvent \"{argument}\" not found.")
            }
            Self::SoundboardSoundNotFound { argument } => {
                write!(f, "SoundboardSound \"{argument}\" not found.")
            }
            Self::BadBoolArgument { argument } => write!(f, "{argument} is not a recognised boolean option"),
            Self::FlagError(e) => e.fmt(f),
            Self::BadTimestampArgument { argument } => {
                write!(f, "{argument} is not a recognised datetime or timestamp option")
            }
            Self::RangeError { value, minimum, maximum, is_text } => {
                let label = match (minimum, maximum) {
                    (None, None) => "no bounds".to_owned(),
                    (Some(min), None) => format!("no less than {min}"),
                    (None, Some(max)) => format!("no more than {max}"),
                    (Some(min), Some(max)) => format!("between {min} and {max}"),
                };
                if !is_text {
                    return write!(f, "value must be {label} but received {value}");
                }
                let count = value.chars().count();
                let s = if count == 1 { "" } else { "s" };
                write!(f, "value must be {label} characters but received {count} character{s}")
            }
        }
    }
}

impl fmt::Display for CheckFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let roles = |roles: &[RoleRef]| {
            human_join(&roles.iter().map(RoleRef::quoted).collect::<Vec<_>>(), "or")
        };
        match self {
            Self::Message(m) | Self::NotOwner(m) => f.write_str(m),
            Self::CheckAnyFailure { .. } => f.write_str("You do not have permission to run this command."),
            Self::PrivateMessageOnly => f.write_str("This command can only be used in private messages."),
            Self::NoPrivateMessage => f.write_str("This command cannot be used in private messages."),
            Self::MissingRole { missing_role } => {
                write!(f, "Role {missing_role} is required to run this command.")
            }
            Self::BotMissingRole { missing_role } => {
                write!(f, "Bot requires the role {missing_role} to run this command")
            }
            Self::MissingAnyRole { missing_roles } => {
                write!(f, "You are missing at least one of the required roles: {}", roles(missing_roles))
            }
            Self::BotMissingAnyRole { missing_roles } => {
                write!(f, "Bot is missing at least one of the required roles: {}", roles(missing_roles))
            }
            Self::NSFWChannelRequired { channel } => {
                write!(f, "Channel '{}' needs to be NSFW for this command to work.", channel.id)
            }
            Self::MissingPermissions { missing_permissions } => {
                write!(
                    f,
                    "You are missing {} permission(s) to run this command.",
                    permissions(missing_permissions)
                )
            }
            Self::BotMissingPermissions { missing_permissions } => {
                write!(
                    f,
                    "Bot requires {} permission(s) to run this command.",
                    permissions(missing_permissions)
                )
            }
        }
    }
}

impl fmt::Display for ArgumentParsingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedQuoteError { quote } => {
                write!(f, "Unexpected quote mark, {quote:?}, in non-quoted string")
            }
            Self::InvalidEndOfQuotedStringError { char } => {
                write!(f, "Expected space after closing quotation but received {char:?}")
            }
            Self::ExpectedClosingQuoteError { close_quote } => write!(f, "Expected closing {close_quote}."),
        }
    }
}

impl std::error::Error for CommandError {}
impl std::error::Error for BadArgument {}
impl std::error::Error for FlagError {}
impl std::error::Error for CheckFailure {}
impl std::error::Error for ArgumentParsingError {}

impl From<BadArgument> for CommandError {
    fn from(error: BadArgument) -> Self {
        Self::BadArgument(error)
    }
}
impl From<CheckFailure> for CommandError {
    fn from(error: CheckFailure) -> Self {
        Self::CheckFailure(error)
    }
}
impl From<ArgumentParsingError> for CommandError {
    fn from(error: ArgumentParsingError) -> Self {
        Self::ArgumentParsingError(error)
    }
}

/// A command or alias is registered twice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandRegistrationError {
    /// The name that is taken.
    pub name: String,
    /// Whether it is an alias that is taken, not the command's own name.
    pub alias_conflict: bool,
}
impl fmt::Display for CommandRegistrationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = if self.alias_conflict { "alias" } else { "command" };
        write!(f, "The {kind} {} is already an existing command or alias.", self.name)
    }
}
impl std::error::Error for CommandRegistrationError {}

errors! {
    /// Why an extension could not be loaded, unloaded or reloaded.
    ExtensionError {
        /// The extension is loaded already.
        ExtensionAlreadyLoaded {
            /// The name of the extension.
            name: String,
        },
        /// The extension is not loaded.
        ExtensionNotLoaded {
            /// The name of the extension.
            name: String,
        },
        /// The module has no function with `#[commands::setup]`.
        NoEntryPointError {
            /// The name of the extension.
            name: String,
        },
        /// The `setup` function failed.
        ExtensionFailed {
            /// The name of the extension.
            name: String,
            /// What it failed with.
            original: Arc<Error>,
        },
        /// No module of this program has this name and a function with `#[commands::setup]`.
        ExtensionNotFound {
            /// The name of the extension.
            name: String,
        },
    }
}
impl fmt::Display for ExtensionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ExtensionAlreadyLoaded { name } => write!(f, "Extension '{name}' is already loaded."),
            Self::ExtensionNotLoaded { name } => write!(f, "Extension '{name}' has not been loaded."),
            Self::NoEntryPointError { name } => write!(f, "Extension '{name}' has no 'setup' function."),
            Self::ExtensionFailed { name, original } => {
                write!(f, "Extension '{name}' raised an error: {original}")
            }
            Self::ExtensionNotFound { name } => {
                write!(f, "Extension '{name}' could not be loaded or found.")
            }
        }
    }
}
impl std::error::Error for ExtensionError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_match_discord_py() {
        let missing =
            CheckFailure::MissingPermissions { missing_permissions: vec!["manage_guild", "ban_members"] };
        assert_eq!(
            missing.to_string(),
            "You are missing Manage Server and Ban Members permission(s) to run this command."
        );
        let roles = CheckFailure::MissingAnyRole { missing_roles: vec!["A".into(), 5.into(), "B".into()] };
        assert_eq!(roles.to_string(), "You are missing at least one of the required roles: 'A', '5', or 'B'");
        let range = BadArgument::RangeError {
            value: "9".into(),
            minimum: Some("1".into()),
            maximum: Some("5".into()),
            is_text: false,
        };
        assert_eq!(range.to_string(), "value must be between 1 and 5 but received 9");
        let busy = CommandError::MaxConcurrencyReached { number: 1, per: BucketType::User };
        assert!(busy.to_string().ends_with("It can only be used 1 time per user concurrently."));
    }

    #[test]
    fn families_can_be_matched() {
        let error: CommandError = BadArgument::MemberNotFound { argument: "x".into() }.into();
        assert!(matches!(error, CommandError::BadArgument(_)) && error.is_user_input_error());
        let error = Error::from(CommandError::from(CheckFailure::PrivateMessageOnly));
        assert!(matches!(error, Error::CommandError(e) if matches!(*e, CommandError::CheckFailure(_))));
    }
}
