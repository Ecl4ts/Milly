//! The exceptions of discord.py, as one [`Error`] enum.

use std::any::Any;
use std::error::Error as StdError;
use std::fmt;
use std::sync::Arc;

use serde_json::Value;

use crate::ext::commands::{ArgumentParsingError, BadArgument, CheckFailure, CommandError, FlagError};

/// The result type used throughout the library, and what decorated functions return by default.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Everything that can go wrong, with variants named after discord.py's exception classes.
///
/// Like a Python exception, it can wrap *any* error: `?` works on every type that implements
/// [`std::error::Error`]. For that to be possible this type cannot implement the trait itself, but
/// it converts into `Box<dyn std::error::Error + Send + Sync>`.
///
/// ```
/// fn parse() -> discord::Result<i32> {
///     Ok("12".parse::<i32>()?)
/// }
/// assert_eq!(parse().unwrap(), 12);
/// ```
#[non_exhaustive]
pub enum Error {
    /// An operation on the client failed, usually because of how it was called.
    ClientException(String),
    /// Discord sent data that makes no sense.
    InvalidData(String),
    /// Logging in failed, usually because of a bad token.
    LoginFailure(String),
    /// The gateway URL could not be found.
    GatewayNotFound,
    /// A request failed with a status code that has no more specific variant.
    HTTPException(Box<HTTPException>),
    /// A request failed with status 403.
    Forbidden(Box<HTTPException>),
    /// A request failed with status 404.
    NotFound(Box<HTTPException>),
    /// A request failed with a 5xx status.
    DiscordServerError(Box<HTTPException>),
    /// A rate limit was longer than `max_ratelimit_timeout`.
    RateLimited(RateLimited),
    /// The gateway connection was closed for a reason that cannot be recovered from.
    ConnectionClosed(ConnectionClosed),
    /// Privileged intents were requested without being enabled in the developer portal.
    PrivilegedIntentsRequired(PrivilegedIntentsRequired),
    /// The interaction has already been responded to.
    InteractionResponded,
    /// The application ID is needed but not known yet.
    MissingApplicationID,
    /// An error from the command framework.
    CommandError(Box<CommandError>),
    /// An error from application commands.
    AppCommandError(Box<crate::app_commands::AppCommandError>),
    /// Python's `TimeoutError`: waiting took too long.
    TimeoutError,
    /// Python's `TypeError`: arguments that do not fit together.
    TypeError(String),
    /// Python's `ValueError`: an argument with an unacceptable value.
    ValueError(String),
    /// Any other error, such as one raised by your own code.
    Other(Box<dyn StdError + Send + Sync>),
}

impl Error {
    /// Creates an error from a message, like `raise RuntimeError(message)`.
    pub fn msg(message: impl fmt::Display) -> Self {
        Self::Other(Box::new(Message(message.to_string())))
    }

    pub(crate) fn client(message: impl Into<String>) -> Self {
        Self::ClientException(message.into())
    }
    pub(crate) fn value(message: impl Into<String>) -> Self {
        Self::ValueError(message.into())
    }
    pub(crate) fn type_(message: impl Into<String>) -> Self {
        Self::TypeError(message.into())
    }

    /// The failed request, for `HTTPException` and everything that subclasses it in discord.py.
    pub fn http(&self) -> Option<&HTTPException> {
        match self {
            Self::HTTPException(e) | Self::Forbidden(e) | Self::NotFound(e) | Self::DiscordServerError(e) => {
                Some(e)
            }
            _ => None,
        }
    }

    /// Whether discord.py would call this a `ClientException`.
    pub fn is_client_exception(&self) -> bool {
        matches!(
            self,
            Self::ClientException(_)
                | Self::InvalidData(_)
                | Self::LoginFailure(_)
                | Self::ConnectionClosed(_)
                | Self::PrivilegedIntentsRequired(_)
                | Self::InteractionResponded
                | Self::MissingApplicationID
        ) || self.downcast_ref::<FFmpegProcessError>().is_some()
    }

    /// Looks for a wrapped error of a specific type.
    pub fn downcast_ref<E: StdError + 'static>(&self) -> Option<&E> {
        match self {
            Self::Other(e) => e.downcast_ref(),
            Self::HTTPException(e) | Self::Forbidden(e) | Self::NotFound(e) | Self::DiscordServerError(e) => {
                (&**e as &dyn Any).downcast_ref()
            }
            Self::RateLimited(e) => (e as &dyn Any).downcast_ref(),
            Self::ConnectionClosed(e) => (e as &dyn Any).downcast_ref(),
            Self::PrivilegedIntentsRequired(e) => (e as &dyn Any).downcast_ref(),
            Self::CommandError(e) => (&**e as &dyn Any).downcast_ref(),
            Self::AppCommandError(e) => (&**e as &dyn Any).downcast_ref(),
            _ => None,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ClientException(m)
            | Self::InvalidData(m)
            | Self::LoginFailure(m)
            | Self::TypeError(m)
            | Self::ValueError(m) => f.write_str(m),
            Self::GatewayNotFound => f.write_str("The gateway to connect to discord was not found."),
            Self::HTTPException(e) | Self::Forbidden(e) | Self::NotFound(e) | Self::DiscordServerError(e) => {
                e.fmt(f)
            }
            Self::RateLimited(e) => e.fmt(f),
            Self::ConnectionClosed(e) => e.fmt(f),
            Self::PrivilegedIntentsRequired(e) => e.fmt(f),
            Self::InteractionResponded => {
                f.write_str("This interaction has already been responded to before")
            }
            Self::MissingApplicationID => f.write_str(
                "Client does not have an application_id set. Either the function was called before on_ready \
                 was called or application_id was not passed to the Client constructor.",
            ),
            Self::CommandError(e) => e.fmt(f),
            Self::AppCommandError(e) => e.fmt(f),
            Self::TimeoutError => f.write_str("timed out"),
            Self::Other(e) => e.fmt(f),
        }
    }
}

impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::ClientException(_) => "ClientException",
            Self::InvalidData(_) => "InvalidData",
            Self::LoginFailure(_) => "LoginFailure",
            Self::GatewayNotFound => "GatewayNotFound",
            Self::HTTPException(_) => "HTTPException",
            Self::Forbidden(_) => "Forbidden",
            Self::NotFound(_) => "NotFound",
            Self::DiscordServerError(_) => "DiscordServerError",
            Self::RateLimited(_) => "RateLimited",
            Self::ConnectionClosed(_) => "ConnectionClosed",
            Self::PrivilegedIntentsRequired(_) => "PrivilegedIntentsRequired",
            Self::InteractionResponded => "InteractionResponded",
            Self::MissingApplicationID => "MissingApplicationID",
            Self::CommandError(e) => return fmt::Debug::fmt(e, f),
            Self::AppCommandError(e) => return fmt::Debug::fmt(e, f),
            Self::TimeoutError => "TimeoutError",
            Self::TypeError(_) => "TypeError",
            Self::ValueError(_) => "ValueError",
            Self::Other(e) => return fmt::Debug::fmt(e, f),
        };
        write!(f, "{name}: {self}")
    }
}

/// Wraps the error, keeping the library's own error types recognisable.
impl<E: StdError + Send + Sync + 'static> From<E> for Error {
    fn from(error: E) -> Self {
        let mut slot = Some(error);
        macro_rules! take {
            ($($t:ty => $wrap:expr),* $(,)?) => { $(
                if let Some(found) = (&mut slot as &mut dyn Any).downcast_mut::<Option<$t>>().and_then(Option::take) {
                    return $wrap(found);
                }
            )* };
        }
        take! {
            HTTPException => HTTPException::into_error,
            RateLimited => Error::RateLimited,
            ConnectionClosed => Error::ConnectionClosed,
            PrivilegedIntentsRequired => Error::PrivilegedIntentsRequired,
            CommandError => |e| Error::CommandError(Box::new(e)),
            BadArgument => |e| Error::CommandError(Box::new(CommandError::from(e))),
            FlagError => |e| Error::CommandError(Box::new(CommandError::from(e))),
            CheckFailure => |e| Error::CommandError(Box::new(CommandError::from(e))),
            ArgumentParsingError => |e| Error::CommandError(Box::new(CommandError::from(e))),
            crate::app_commands::AppCommandError => |e| Error::AppCommandError(Box::new(e)),
            crate::app_commands::CheckFailure => |e| Error::AppCommandError(Box::new(crate::app_commands::AppCommandError::CheckFailure(e))),
            tokio::time::error::Elapsed => |_| Error::TimeoutError,
        }
        match slot {
            Some(error) => Self::Other(Box::new(error)),
            None => Self::msg("unknown error"),
        }
    }
}

struct Message(String);
/// The bare text, since a message shown to people has no class name to put before it.
impl fmt::Debug for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl fmt::Display for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl StdError for Message {}

impl From<Error> for Box<dyn StdError + Send + Sync> {
    fn from(error: Error) -> Self {
        match error {
            Error::HTTPException(e)
            | Error::Forbidden(e)
            | Error::NotFound(e)
            | Error::DiscordServerError(e) => e,
            Error::RateLimited(e) => Box::new(e),
            Error::ConnectionClosed(e) => Box::new(e),
            Error::PrivilegedIntentsRequired(e) => Box::new(e),
            Error::CommandError(e) => e,
            Error::AppCommandError(e) => e,
            Error::Other(e) => e,
            other => Box::new(Message(other.to_string())),
        }
    }
}

impl From<Error> for Box<dyn StdError> {
    fn from(error: Error) -> Self {
        Box::<dyn StdError + Send + Sync>::from(error)
    }
}

/// The part of an HTTP response that is kept when a request fails.
#[derive(Clone, Debug)]
pub struct Response {
    /// The HTTP status code.
    pub status: u16,
    /// The reason phrase that belongs to the status code.
    pub reason: String,
    /// The response headers.
    pub headers: reqwest::header::HeaderMap,
}

/// Details of a failed request.
#[derive(Clone, Debug)]
pub struct HTTPException {
    /// The response of the failed request.
    pub response: Response,
    /// The HTTP status code.
    pub status: u16,
    /// Discord's own error code, or 0.
    pub code: i64,
    /// The text of the error, which may be empty.
    pub text: String,
    /// The `errors` object of Discord's answer; `CommandTree.sync` explains it.
    pub(crate) errors: Option<Arc<Value>>,
}

impl HTTPException {
    pub(crate) fn new(response: Response, body: &str) -> Self {
        let status = response.status;
        let mut errors = None;
        let (code, text) = match serde_json::from_str::<Value>(body) {
            Ok(Value::Object(mut data)) => {
                let mut text = data.get("message").and_then(Value::as_str).unwrap_or_default().to_owned();
                if let Some(Value::Object(errors)) = data.get("errors") {
                    let mut lines = Vec::new();
                    flatten(errors, "", &mut lines);
                    if !lines.is_empty() {
                        text = format!("{text}\n{}", lines.join("\n"));
                    }
                }
                errors = data.remove("errors").map(Arc::new);
                (data.get("code").and_then(Value::as_i64).unwrap_or(0), text)
            }
            _ => (0, body.to_owned()),
        };
        Self { response, status, code, text, errors }
    }

    /// Picks the variant that discord.py would raise for the status code.
    pub(crate) fn into_error(self) -> Error {
        match self.status {
            403 => Error::Forbidden(Box::new(self)),
            404 => Error::NotFound(Box::new(self)),
            500.. => Error::DiscordServerError(Box::new(self)),
            _ => Error::HTTPException(Box::new(self)),
        }
    }
}

pub(crate) fn flatten(errors: &serde_json::Map<String, Value>, key: &str, out: &mut Vec<String>) {
    for (k, v) in errors {
        let path = if key.is_empty() { k.clone() } else { format!("{key}.{k}") };
        let Value::Object(inner) = v else { continue };
        if let Some(Value::Array(list)) = inner.get("_errors") {
            let messages: Vec<_> = list.iter().filter_map(|e| e.get("message")?.as_str()).collect();
            out.push(format!("In {path}: {}", messages.join(" ")));
        } else {
            flatten(inner, &path, out);
        }
    }
}

impl fmt::Display for HTTPException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {} (error code: {})", self.status, self.response.reason, self.code)?;
        if !self.text.is_empty() {
            write!(f, ": {}", self.text)?;
        }
        Ok(())
    }
}
impl StdError for HTTPException {}

/// A rate limit lasts longer than the configured `max_ratelimit_timeout`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RateLimited {
    /// How many seconds to wait before trying again.
    pub retry_after: f64,
}

impl fmt::Display for RateLimited {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Too many requests. Retry in {:.2} seconds.", self.retry_after)
    }
}
impl StdError for RateLimited {}

/// FFmpeg could not be started, or it ended with an error. The value is the message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FFmpegProcessError(pub String);

impl fmt::Display for FFmpegProcessError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl StdError for FFmpegProcessError {}

/// The gateway connection closed in a way that cannot be recovered from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectionClosed {
    /// The close code.
    pub code: u16,
    /// The reason Discord gave, which may be empty.
    pub reason: String,
    /// The shard that was closed, if it applies.
    pub shard_id: Option<u16>,
}

impl fmt::Display for ConnectionClosed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.shard_id {
            Some(id) => write!(f, "Shard ID {id} WebSocket closed with {}", self.code),
            None => write!(f, "Shard ID None WebSocket closed with {}", self.code),
        }
    }
}
impl StdError for ConnectionClosed {}

/// The bot asked for privileged intents that are not enabled in the developer portal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrivilegedIntentsRequired {
    /// The shard that was closed, if it applies.
    pub shard_id: Option<u16>,
}

impl fmt::Display for PrivilegedIntentsRequired {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let shard = self.shard_id.map_or_else(|| "None".to_owned(), |id| id.to_string());
        write!(
            f,
            "Shard ID {shard} is requesting privileged intents that have not been explicitly enabled in the \
             developer portal. It is recommended to go to https://discord.com/developers/applications/ \
             and explicitly enable the privileged intents within your application's page. If this is not \
             possible, then consider disabling the privileged intents instead."
        )
    }
}
impl StdError for PrivilegedIntentsRequired {}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(status: u16) -> Response {
        Response { status, reason: "Bad Request".into(), headers: Default::default() }
    }

    #[test]
    fn http_exception_flattens_nested_errors() {
        let body = r#"{"code":50035,"message":"Invalid Form Body","errors":{"embeds":{"0":{"title":{"_errors":[{"code":"X","message":"Too long."},{"message":"Bad."}]}}}}}"#;
        let error = HTTPException::new(response(400), body);
        assert_eq!(error.code, 50035);
        assert_eq!(
            error.to_string(),
            "400 Bad Request (error code: 50035): Invalid Form Body\nIn embeds.0.title: Too long. Bad."
        );
        assert_eq!(HTTPException::new(response(400), "").to_string(), "400 Bad Request (error code: 0)");
    }

    #[test]
    fn status_picks_the_variant() {
        let make = |status| HTTPException::new(response(status), "x").into_error();
        assert!(matches!(make(403), Error::Forbidden(_)));
        assert!(matches!(make(404), Error::NotFound(_)));
        assert!(matches!(make(502), Error::DiscordServerError(_)));
        assert!(matches!(make(400), Error::HTTPException(_)));
        assert_eq!(make(404).http().map(|e| e.status), Some(404));
    }

    #[test]
    fn question_mark_keeps_library_errors_recognisable() {
        fn limited() -> Result<()> {
            Err(RateLimited { retry_after: 1.5 })?
        }
        fn foreign() -> Result<i32> {
            Ok("x".parse::<i32>()?)
        }
        fn boxed() -> std::result::Result<(), Box<dyn StdError + Send + Sync>> {
            limited()?;
            Ok(())
        }
        assert!(matches!(limited(), Err(Error::RateLimited(_))));
        let error = foreign().unwrap_err();
        assert!(error.downcast_ref::<std::num::ParseIntError>().is_some());
        assert_eq!(boxed().unwrap_err().to_string(), "Too many requests. Retry in 1.50 seconds.");
    }

    #[test]
    fn client_exception_family() {
        assert!(Error::InteractionResponded.is_client_exception());
        assert!(Error::LoginFailure(String::new()).is_client_exception());
        assert!(!Error::TimeoutError.is_client_exception());
        let closed = ConnectionClosed { code: 4004, reason: String::new(), shard_id: None };
        assert_eq!(closed.to_string(), "Shard ID None WebSocket closed with 4004");
        assert!(
            PrivilegedIntentsRequired { shard_id: Some(0) }
                .to_string()
                .starts_with("Shard ID 0 is requesting")
        );
    }
}
