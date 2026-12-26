//! Events, as types.
//!
//! discord.py names events with strings. Here each one is a type, so that
//! [`Client::wait_for`](crate::Client::wait_for) knows what to return:
//! `on_message` becomes [`events::Message`](Message).

use std::any::Any;
use std::collections::HashMap;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use futures_util::FutureExt;

use crate::client::Client;
use crate::errors::{Error, Result};
use crate::internal::{BoxFuture, Mutex, RwLock};

/// An event that handlers and `wait_for` can receive.
///
/// Implement it on your own types for custom events, and send them with
/// [`Client::dispatch`](crate::Client::dispatch).
pub trait Event: 'static {
    /// The name without the `on_` prefix.
    const NAME: &'static str;
    /// What handlers receive: a single value, or a tuple of several.
    type Args: Clone + Send + Sync + 'static;
}

macro_rules! events {
    ($( $(#[$m:meta])* $name:ident = $text:literal => $args:ty; )*) => { $(
        $(#[$m])*
        #[derive(Clone, Copy, Debug)]
        pub struct $name;
        impl Event for $name { const NAME: &'static str = $text; type Args = $args; }
    )* };
}

events! {
    /// The client has connected to Discord. This is not the same as being ready.
    Connect = "connect" => ();
    /// The client has lost its connection, or an attempt to connect failed.
    Disconnect = "disconnect" => ();
    /// The client has filled its cache. This can happen more than once.
    Ready = "ready" => ();
    /// The client has resumed a session.
    Resumed = "resumed" => ();
    /// A guild became available again, or did so for the first time after connecting.
    GuildAvailable = "guild_available" => crate::Guild;
    /// The bot was added to a guild.
    GuildJoin = "guild_join" => crate::Guild;
    /// Someone used a command, component or modal. Prefer the higher-level ways of handling them.
    Interaction = "interaction" => crate::Interaction;
    /// A message was sent.
    Message = "message" => crate::Message;
    /// A command was found and is about to run.
    Command = "command" => crate::ext::commands::Context;
    /// A command finished without an error.
    CommandCompletion = "command_completion" => crate::ext::commands::Context;
    /// A command failed, whether from user input, a check or its own code.
    CommandError = "command_error" => (crate::ext::commands::Context, crate::ext::commands::CommandError);
    /// The type of any event that arrives over the gateway.
    SocketEventType = "socket_event_type" => String;
    /// A raw gateway message arrived. Needs `enable_debug_events`.
    SocketRawReceive = "socket_raw_receive" => String;
    /// A raw gateway message is about to be sent. Needs `enable_debug_events`.
    SocketRawSend = "socket_raw_send" => String;
}

pub(crate) type Handler =
    Arc<dyn Fn(&Client, &(dyn Any + Send + Sync)) -> BoxFuture<'static, Result<()>> + Send + Sync>;
pub(crate) type ErrorHandler =
    Arc<dyn Fn(&Client, &'static str, Error) -> BoxFuture<'static, Result<()>> + Send + Sync>;
/// Returns whether the waiter is finished and can be removed.
type Waiter = Box<dyn FnMut(&(dyn Any + Send + Sync)) -> bool + Send>;

/// Identifies a listener so that it can be removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ListenerId(pub(crate) u64);

/// Routes events to handlers, listeners and `wait_for`.
#[derive(Default)]
pub(crate) struct Dispatcher {
    /// `on_*` handlers. Registering one replaces the previous one, as in discord.py.
    events: RwLock<HashMap<&'static str, Handler>>,
    /// Extra listeners, of which there can be any number.
    listeners: RwLock<HashMap<&'static str, Vec<(ListenerId, Handler)>>>,
    waiters: Mutex<HashMap<&'static str, Vec<Waiter>>>,
    on_error: RwLock<Option<ErrorHandler>>,
    next_id: AtomicU64,
}

/// Runs a handler so that a panic becomes an error instead of taking anything else down.
pub(crate) async fn guarded<T>(future: impl Future<Output = Result<T>>) -> Result<T> {
    AssertUnwindSafe(future).catch_unwind().await.unwrap_or_else(|panic| {
        let message = panic
            .downcast_ref::<&str>()
            .map(|s| (*s).to_owned())
            .or_else(|| panic.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown panic".to_owned());
        Err(Error::msg(format!("handler panicked: {message}")))
    })
}

impl Dispatcher {
    pub(crate) fn set_event(&self, name: &'static str, handler: Handler) {
        self.events.write().insert(name, handler);
    }

    pub(crate) fn has_event(&self, name: &str) -> bool {
        self.events.read().contains_key(name)
    }

    pub(crate) fn set_on_error(&self, handler: ErrorHandler) {
        *self.on_error.write() = Some(handler);
    }

    pub(crate) fn add_listener(&self, name: &'static str, handler: Handler) -> ListenerId {
        let id = ListenerId(self.next_id.fetch_add(1, Ordering::Relaxed));
        self.listeners.write().entry(name).or_default().push((id, handler));
        id
    }

    pub(crate) fn remove_listener(&self, id: ListenerId) {
        self.listeners.write().retain(|_, list| {
            list.retain(|(other, _)| *other != id);
            !list.is_empty()
        });
    }

    pub(crate) fn add_waiter(&self, name: &'static str, waiter: Waiter) {
        let mut waiters = self.waiters.lock();
        waiters.entry(name).or_default().push(waiter);
    }

    /// Whether anything would notice the event.
    pub(crate) fn is_wanted(&self, name: &str) -> bool {
        self.events.read().contains_key(name)
            || self.listeners.read().contains_key(name)
            || self.waiters.lock().contains_key(name)
    }

    pub(crate) fn dispatch<E: Event>(&self, client: &Client, args: &E::Args) {
        log::debug!("Dispatching event {}", E::NAME);
        {
            let mut waiters = self.waiters.lock();
            if let Some(list) = waiters.get_mut(E::NAME) {
                list.retain_mut(|waiter| !waiter(args));
                if list.is_empty() {
                    waiters.remove(E::NAME);
                }
            }
        }
        let event = self.events.read().get(E::NAME).cloned();
        if let Some(handler) = event {
            self.spawn(client, E::NAME, handler(client, args));
        }
        let listeners: Vec<_> = self
            .listeners
            .read()
            .get(E::NAME)
            .into_iter()
            .flatten()
            .map(|(_, handler)| handler.clone())
            .collect();
        for handler in listeners {
            self.spawn(client, E::NAME, handler(client, args));
        }
    }

    /// Runs a handler in its own task, sending errors and panics to `on_error`.
    pub(crate) fn spawn(&self, client: &Client, name: &'static str, future: BoxFuture<'static, Result<()>>) {
        let client = client.clone();
        tokio::spawn(async move {
            if let Err(error) = guarded(future).await {
                client.state.dispatcher.report(&client, name, error).await;
            }
        });
    }

    pub(crate) async fn report(&self, client: &Client, name: &'static str, error: Error) {
        let handler = self.on_error.read().clone();
        match handler {
            Some(handler) => {
                if let Err(error) = guarded(handler(client, name, error)).await {
                    log::error!("Ignoring exception in on_error: {error:?}");
                }
            }
            None => log::error!("Ignoring exception in on_{name}: {error:?}"),
        }
    }
}

/// Lets handlers take the client, the bot or shared data as a parameter.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be taken by an event handler here",
    note = "handlers can take `Bot`, `Client` and the arguments of the event"
)]
pub trait FromClient: Sized {
    /// Gets the value. Fails when, for example, a plain `Client` is running and the handler wants a `Bot`.
    fn from_client(client: &Client) -> Result<Self>;
}

impl FromClient for Client {
    fn from_client(client: &Client) -> Result<Self> {
        Ok(client.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn panics_become_errors() {
        let error = guarded(async { if true { panic!("boom {}", 1) } else { Ok(()) } }).await.unwrap_err();
        assert_eq!(error.to_string(), "handler panicked: boom 1");
        assert!(guarded(async { Ok(1) }).await.is_ok());
    }
}
