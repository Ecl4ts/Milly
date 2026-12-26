//! The error hierarchy of application commands.

use std::fmt;

/// Any error of an application command.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum AppCommandError {
    /// A plain error with a message.
    Message(String),
}

impl fmt::Display for AppCommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Message(message) => f.write_str(message),
        }
    }
}
impl std::error::Error for AppCommandError {}
