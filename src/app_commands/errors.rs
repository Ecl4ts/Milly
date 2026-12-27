//! The error hierarchy of application commands.

use std::fmt;
use std::sync::Arc;

use serde_json::Value;

use super::commands::{AnyCommand, Parameter};
use super::translator::{TranslationContext, locale_str};
use crate::Error;
use crate::enums::{AppCommandOptionType, AppCommandType, Locale};
use crate::errors::{HTTPException, flatten};
use crate::ext::commands::errors::{human_join, permissions};
use crate::ext::commands::{Cooldown, RoleRef};

/// Any error of an application command.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum AppCommandError {
    /// A plain error with a message.
    Message(String),
    /// The command raised an error of its own.
    CommandInvokeError {
        /// The command that raised it.
        command: AnyCommand,
        /// The error that was raised.
        original: Arc<Error>,
    },
    /// A value from Discord could not be converted to the parameter's type.
    TransformerError {
        /// The value that failed to convert, as text.
        value: String,
        /// The type of the option.
        type_: AppCommandOptionType,
        /// The name of the type that was wanted.
        transformer: &'static str,
        /// The error of the transformer, if it raised one.
        original: Option<Arc<Error>>,
    },
    /// The translator raised an error.
    TranslationError {
        /// The text that was to be translated.
        string: Box<locale_str>,
        /// The language it was to be translated to.
        locale: Locale,
        /// Where the text is used.
        context: Box<TranslationContext>,
        /// The error of the translator.
        original: Arc<Error>,
    },
    /// A check did not pass.
    CheckFailure(CheckFailure),
    /// There already is a command with the same name.
    CommandAlreadyRegistered {
        /// The name of the command.
        name: String,
        /// The guild it is registered in, or `None` for a global command.
        guild_id: Option<u64>,
    },
    /// Discord sent a command that the tree does not have.
    CommandNotFound {
        /// The name of the command.
        name: String,
        /// The names of its parent commands.
        parents: Vec<String>,
        /// The type of the command.
        type_: AppCommandType,
    },
    /// Too many commands were added.
    CommandLimitReached {
        /// The guild the commands were added to, or `None` for global commands.
        guild_id: Option<u64>,
        /// The largest number of commands.
        limit: usize,
        /// The type of command that there are too many of.
        type_: AppCommandType,
    },
    /// The options from Discord are not the ones that the command has.
    CommandSignatureMismatch {
        /// The command.
        command: AnyCommand,
    },
    /// Discord did not accept the commands in [`CommandTree::sync`](super::CommandTree::sync).
    CommandSyncFailure {
        /// Discord's answer.
        original: Arc<HTTPException>,
        /// What is wrong with which command.
        text: String,
    },
}

/// A check did not pass. Every variant except `Message` is a subclass in discord.py.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum CheckFailure {
    /// A plain `CheckFailure` with a message.
    Message(String),
    /// The command does not work in private messages.
    NoPrivateMessage,
    /// The user lacks a role.
    MissingRole {
        /// The role's name or ID.
        missing_role: RoleRef,
    },
    /// The user has none of the roles.
    MissingAnyRole {
        /// The roles' names or IDs.
        missing_roles: Vec<RoleRef>,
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
    /// The command is on cooldown.
    CommandOnCooldown {
        /// The cooldown that was triggered.
        cooldown: Cooldown,
        /// How many seconds to wait.
        retry_after: f64,
    },
}

impl AppCommandError {
    /// The error behind a `CommandInvokeError`, `TransformerError` or `TranslationError`.
    pub fn original(&self) -> Option<&Error> {
        match self {
            Self::CommandInvokeError { original, .. } | Self::TranslationError { original, .. } => {
                Some(original)
            }
            Self::TransformerError { original, .. } => original.as_deref(),
            _ => None,
        }
    }

    /// Wraps what the code of `command` raised.
    pub(crate) fn from_invoke(command: &AnyCommand, error: Error) -> Self {
        match error {
            Error::AppCommandError(error) => *error,
            other => Self::CommandInvokeError { command: command.clone(), original: other.into() },
        }
    }

    pub(crate) fn sync_failure(original: HTTPException, commands: &[AnyCommand]) -> Self {
        let mut lines = vec![format!(
            "Failed to upload commands to Discord (HTTP status {}, error code {})",
            original.status, original.code
        )];
        if let Some(Value::Object(errors)) = original.errors.as_deref() {
            match errors.get("_errors").and_then(Value::as_array).filter(|_| errors.len() == 1) {
                Some(list) => match &list[..] {
                    [one] => lines[0] += &format!(": {}", message(one)),
                    list => lines.extend(list.iter().map(|e| {
                        format!("Error {}: {}", e["code"].as_str().unwrap_or_default(), message(e))
                    })),
                },
                None => {
                    let objects: Vec<_> = commands.iter().cloned().map(Object::Command).collect();
                    for (index, inner) in errors {
                        command_error(index, inner, &objects, &mut lines, 0);
                    }
                }
            }
        }
        Self::CommandSyncFailure { original: original.into(), text: lines.join("\n") }
    }
}

enum Object {
    Command(AnyCommand),
    Parameter(Box<Parameter>),
}

fn message(error: &Value) -> &str {
    error["message"].as_str().unwrap_or_default()
}

/// Explains the error that Discord gives for the object at `index`.
fn command_error(index: &str, inner: &Value, objects: &[Object], lines: &mut Vec<String>, indent: usize) {
    let Some(entries) = inner.as_object() else { return };
    let flat = |entries, key: &str, start: &str, lines: &mut Vec<String>| {
        let mut found = Vec::new();
        flatten(entries, key, &mut found);
        // `flatten` writes "In key: text"; only the outermost level starts with "In".
        lines.extend(found.iter().map(|line| format!("{start}{}", line.strip_prefix("In ").unwrap_or(line))));
    };
    let object = match index.parse::<usize>() {
        Err(_) => return flat(entries, index, "In ", lines),
        Ok(position) => match objects.get(position) {
            Some(object) => object,
            None => {
                let start = format!("{:1$}In ", "", indent.saturating_sub(2));
                return flat(entries, index, &start, lines);
            }
        },
    };
    let (text, children) = match object {
        Object::Command(AnyCommand::Command(command)) => (
            format!(
                "command '{}' defined in function '{}'",
                command.qualified_name(),
                command.function_name()
            ),
            command.parameters().into_iter().map(|parameter| Object::Parameter(parameter.into())).collect(),
        ),
        Object::Command(AnyCommand::Group(group)) => (
            format!("group '{}' defined in module '{}'", group.qualified_name(), group.module()),
            group.commands().into_iter().map(Object::Command).collect(),
        ),
        Object::Command(AnyCommand::ContextMenu(menu)) => (
            format!("context menu '{}' defined in function '{}'", menu.name(), menu.function_name()),
            Vec::new(),
        ),
        Object::Parameter(parameter) => (format!("parameter '{}'", parameter.name()), Vec::new()),
    };
    lines.push(format!("{:indent$}In {text}", ""));
    let start = format!("{:1$}", "", indent + 2);
    for (key, remaining) in entries {
        match (key.as_str(), remaining) {
            ("options", Value::Object(options)) => {
                for (index, inner) in options {
                    command_error(index, inner, &children, lines, indent + 2);
                }
            }
            ("_errors", Value::Array(errors)) => {
                lines.extend(errors.iter().map(|error| format!("{start}{}", message(error))));
            }
            (key, Value::Object(inner)) => match inner.get("_errors") {
                Some(Value::Array(errors)) => {
                    let text: Vec<_> = errors.iter().map(message).collect();
                    lines.push(format!("{start}{key}: {}", text.join(" ")));
                }
                _ => flat(inner, key, &start, lines),
            },
            _ => {}
        }
    }
}

impl fmt::Display for AppCommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Message(message) => f.write_str(message),
            Self::CommandInvokeError { command, original } => {
                write!(f, "Command '{}' raised an exception: {original:?}", command.name())
            }
            Self::TransformerError { value, transformer, .. } => {
                write!(f, "Failed to convert {value} to {transformer}")
            }
            Self::TranslationError { string, locale, context, .. } => write!(
                f,
                "Failed to translate '{string}' in a {} in the {} locale",
                context.location.name().replace('_', " "),
                locale.value()
            ),
            Self::CheckFailure(failure) => failure.fmt(f),
            Self::CommandAlreadyRegistered { name, .. } => write!(f, "Command '{name}' already registered."),
            Self::CommandNotFound { name, .. } => write!(f, "Application command '{name}' not found"),
            Self::CommandLimitReached { guild_id, limit, type_ } => {
                let kind = match type_ {
                    AppCommandType::ChatInput => "slash commands",
                    AppCommandType::Message => "message context menu commands",
                    AppCommandType::User => "user context menu commands",
                    AppCommandType::Other(_) => "application commands",
                };
                write!(f, "maximum number of {kind} exceeded {limit} ")?;
                match guild_id {
                    None => f.write_str("globally"),
                    Some(id) => write!(f, "for guild ID {id}"),
                }
            }
            Self::CommandSignatureMismatch { command } => write!(
                f,
                "The signature for command '{}' is different from the one provided by Discord. \
                 This can happen because either your code is out of date or you have not synced the \
                 commands with Discord, causing the mismatch in data. It is recommended to sync the \
                 command tree to fix this issue.",
                command.name()
            ),
            Self::CommandSyncFailure { text, .. } => f.write_str(text),
        }
    }
}
impl std::error::Error for AppCommandError {}

impl From<CheckFailure> for AppCommandError {
    fn from(failure: CheckFailure) -> Self {
        Self::CheckFailure(failure)
    }
}

impl fmt::Display for CheckFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Message(message) => f.write_str(message),
            Self::NoPrivateMessage => f.write_str("This command cannot be used in direct messages."),
            Self::MissingRole { missing_role } => {
                write!(f, "Role {missing_role} is required to run this command.")
            }
            Self::MissingAnyRole { missing_roles } => {
                let roles: Vec<_> = missing_roles.iter().map(RoleRef::quoted).collect();
                write!(f, "You are missing at least one of the required roles: {}", human_join(&roles, "or"))
            }
            Self::MissingPermissions { missing_permissions } => write!(
                f,
                "You are missing {} permission(s) to run this command.",
                permissions(missing_permissions)
            ),
            Self::BotMissingPermissions { missing_permissions } => {
                write!(
                    f,
                    "Bot requires {} permission(s) to run this command.",
                    permissions(missing_permissions)
                )
            }
            Self::CommandOnCooldown { retry_after, .. } => {
                write!(f, "You are on cooldown. Try again in {retry_after:.2}s")
            }
        }
    }
}
impl std::error::Error for CheckFailure {}
