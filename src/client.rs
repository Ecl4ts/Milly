//! The client.

use std::any::{Any, TypeId};
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use crate::backoff::ExponentialBackoff;
use crate::channel::Channel;
use crate::errors::{ConnectionClosed, Error, PrivilegedIntentsRequired, Result};
use crate::events::{self, Event, guarded};
use crate::flags::Intents;
use crate::gateway::{self, Exit, Session, Shard};
use crate::state::{ConnectionState, State};
use crate::user::{ClientUser, ClientUserData, User};
use crate::utils::{self, LevelFilter, LogFormatter, LogHandler};
use crate::{Guild, registry};

/// A connection to Discord. Cloning it is cheap, and clones are the same client.
///
/// For a bot with commands, use [`commands::Bot`](crate::ext::commands::Bot).
#[derive(Clone)]
pub struct Client {
    pub(crate) state: State,
}

impl Client {
    /// Creates a client. Everything marked with `#[client::event]` is added to it.
    pub fn new(intents: Intents) -> Self {
        let client = Self::bare(intents);
        registry::register_client(&client);
        client
    }

    pub(crate) fn bare(intents: Intents) -> Self {
        if !intents.guilds {
            log::warn!("Guilds intent seems to be disabled. This may cause state related issues.");
        }
        Self { state: ConnectionState::new(intents) }
    }

    /// Talks to a different API server, such as a rate limiting proxy or a test server. discord.py
    /// does this by assigning to `http.Route.BASE`.
    #[must_use]
    pub fn api_base(self, url: impl Into<String>) -> Self {
        let url = url.into();
        self.state.http.configure(|options| options.base = url);
        self
    }

    /// Connects to a different gateway server.
    #[must_use]
    pub fn gateway_url(self, url: impl Into<String>) -> Self {
        self.state.options.write().gateway_url = url.into();
        self
    }

    /// How long to wait for more guilds before the client counts as ready. 2 seconds by default.
    #[must_use]
    pub fn guild_ready_timeout(self, timeout: Duration) -> Self {
        self.state.options.write().guild_ready_timeout = timeout;
        self
    }

    /// The bot's own user.
    ///
    /// # Panics
    ///
    /// Panics before the client has logged in, where discord.py returns `None`. Everywhere in event
    /// handlers and commands the user is known. See [`try_user`](Self::try_user) otherwise.
    #[track_caller]
    pub fn user(&self) -> ClientUser {
        self.try_user().expect("the client has not logged in yet")
    }

    /// The bot's own user, or `None` before the client has logged in.
    pub fn try_user(&self) -> Option<ClientUser> {
        self.state.self_user()
    }

    /// The guilds the bot is in.
    pub fn guilds(&self) -> Vec<Guild> {
        self.state.guilds()
    }

    /// Looks up a guild in the cache.
    pub fn get_guild(&self, id: u64) -> Option<Guild> {
        self.state.get_guild(id)
    }

    /// Looks up a channel or thread in the cache.
    pub fn get_channel(&self, id: u64) -> Option<Channel> {
        self.state.get_channel(id)
    }

    /// Fetches a channel or thread from Discord. [`get_channel`](Self::get_channel) does not need a request.
    pub async fn fetch_channel(&self, channel_id: u64) -> Result<Channel> {
        let route = route!(GET "/channels/{channel_id}", channel_id);
        let raw: Box<serde_json::value::RawValue> = self.state.http.request(route).await?;
        self.state.channel_from_json(raw.get())
    }

    /// Looks up a user in the cache.
    pub fn get_user(&self, id: u64) -> Option<User> {
        self.state.get_user(id)
    }

    /// Seconds between a heartbeat and Discord's reply. Infinite if there was none yet.
    pub fn latency(&self) -> f64 {
        self.state.shards.shards.read().values().next().map_or(f64::INFINITY, |shard| shard.latency())
    }

    /// Whether the gateway connection is currently rate limited.
    pub fn is_ws_ratelimited(&self) -> bool {
        self.state.shards.shards.read().values().any(|shard| shard.is_ws_ratelimited())
    }

    /// Whether the cache is filled and ready for use.
    pub fn is_ready(&self) -> bool {
        *self.state.ready.borrow()
    }

    /// Whether the client was closed.
    pub fn is_closed(&self) -> bool {
        *self.state.closed.borrow()
    }

    /// Waits until the cache is filled. Do not call this in `setup_hook`: it would wait forever.
    pub async fn wait_until_ready(&self) {
        let _ = self.state.ready.subscribe().wait_for(|ready| *ready).await;
    }

    /// Stores a value that handlers can get with [`data`](Self::data). Replaces attributes on a
    /// `Bot` subclass in discord.py. There is one value per type.
    pub fn set_data<T: Send + Sync + 'static>(&self, value: T) -> Arc<T> {
        let value = Arc::new(value);
        self.state.data.write().insert(TypeId::of::<T>(), value.clone());
        value
    }

    /// Gets a value stored with [`set_data`](Self::set_data).
    ///
    /// # Panics
    ///
    /// Panics if there is no value of this type. See [`try_data`](Self::try_data).
    #[track_caller]
    pub fn data<T: Send + Sync + 'static>(&self) -> Arc<T> {
        match self.try_data() {
            Some(data) => data,
            None => {
                panic!("no data of type `{}`; store it with `set_data` first", std::any::type_name::<T>())
            }
        }
    }

    /// Gets a value stored with [`set_data`](Self::set_data), or `None`.
    pub fn try_data<T: Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        let value: Arc<dyn Any + Send + Sync> = self.state.data.read().get(&TypeId::of::<T>())?.clone();
        value.downcast().ok()
    }

    /// Sends an event to every handler, listener and `wait_for` that wants it.
    pub fn dispatch<E: Event>(&self, args: E::Args) {
        self.state.dispatch::<E>(args);
    }

    /// Waits for an event.
    ///
    /// ```no_run
    /// # use discord::prelude::*;
    /// # use std::time::Duration;
    /// # async fn f(bot: Bot, author_id: u64) -> discord::Result<()> {
    /// let reply = bot
    ///     .wait_for::<events::Message>()
    ///     .check(move |m| m.author.id == author_id)
    ///     .timeout(Duration::from_secs(30))
    ///     .await?;
    /// # Ok(()) }
    /// ```
    pub fn wait_for<E: Event>(&self) -> WaitFor<E> {
        WaitFor { state: self.state.clone(), check: None, timeout: None }
    }

    /// Checks the token and fetches the bot's own user, without connecting to the gateway.
    pub async fn login(&self, token: impl AsRef<str>) -> Result<()> {
        log::info!("logging in using static token");
        let text: Box<serde_json::value::RawValue> =
            self.state.http.static_login(token.as_ref().trim()).await?;
        let user = ClientUserData::from_json(text.get())?;
        *self.state.user.write() = Some(Arc::new(user));
        let hook = self.state.setup_hook.read().clone();
        if let Some(hook) = hook {
            guarded(hook(self, &())).await?;
        }
        Ok(())
    }

    pub(crate) async fn call_before_identify_hook(
        &self,
        _shard_id: Option<u16>,
        initial: bool,
    ) -> Result<()> {
        if !initial {
            // Discord allows one identify every five seconds.
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
        Ok(())
    }

    /// Connects to the gateway and processes events until the client is closed. Call
    /// [`login`](Self::login) first.
    pub fn connect(&self) -> Connect {
        Connect::new(self.clone())
    }

    /// Keeps one shard connected.
    async fn run_shard(&self, shard: Arc<Shard>, reconnect: bool) -> Result<()> {
        let mut backoff = ExponentialBackoff::new(1.0);
        let mut session = Session::default();
        let (mut resume, mut initial) = (false, true);
        while !self.is_closed() {
            let result = gateway::run(&self.state, &shard, &mut session, resume, initial).await;
            initial = false;
            let error = match result {
                Ok(Exit::Shutdown) => return Ok(()),
                Ok(Exit::Reconnect { resume: again }) => {
                    let op = if again { "RESUME" } else { "IDENTIFY" };
                    log::debug!("Got a request to {op} the websocket.");
                    self.state.dispatch::<events::Disconnect>(());
                    resume = again;
                    continue;
                }
                Err(error) => error,
            };
            self.state.dispatch::<events::Disconnect>(());
            if self.is_closed() {
                return Ok(());
            }
            if !reconnect {
                self.close().await;
                return Err(error);
            }
            if let Error::ConnectionClosed(ConnectionClosed { code, shard_id, .. }) = error {
                if code == 4014 {
                    return Err(PrivilegedIntentsRequired { shard_id }.into());
                }
                self.close().await;
                return Err(error);
            }
            let retry = backoff.delay();
            log::error!("Attempting a reconnect in {:.2}s: {error:?}", retry.as_secs_f64());
            let mut closed = self.state.closed.subscribe();
            tokio::select! {
                () = tokio::time::sleep(retry) => {}
                _ = closed.wait_for(|closed| *closed) => return Ok(()),
            }
            // If the session is gone, Discord says so and the next attempt identifies.
            resume = session.id.is_some();
        }
        Ok(())
    }

    /// Logs in and connects. Unlike [`run`](Self::run) it leaves logging and Ctrl+C to you.
    pub fn start(&self, token: impl AsRef<str>) -> Start {
        Start::new(self.clone(), token.as_ref().to_owned())
    }

    /// Logs in and runs until the client is closed, with logging and Ctrl+C handled for you.
    ///
    /// ```no_run
    /// # use discord::prelude::*;
    /// # async fn f(bot: Bot, token: String) -> discord::Result<()> {
    /// bot.run(token).log_level(utils::LevelFilter::Debug).await
    /// # }
    /// ```
    pub fn run(&self, token: impl AsRef<str>) -> Run {
        Run::new(self.clone(), token.as_ref().to_owned(), None)
    }

    /// Closes the connection to Discord.
    pub async fn close(&self) {
        self.state.closed.send_replace(true);
        self.state.ready.send_replace(false);
    }
}

builder! {
    /// The request made by [`Client::connect`].
    pub struct Connect => () {
        [client: Client],
        /// Whether to reconnect after the internet or Discord fails. On by default. Errors that cannot be
        /// fixed by reconnecting, such as a bad token, always end the client.
        reconnect: [set] bool,
    }
}

impl Connect {
    async fn run(self) -> Result<()> {
        let state = &self.client.state;
        let shard_id = *state.shards.shard_id.read();
        let shard = Shard::new(shard_id);
        state.shards.shards.write().insert(shard_id.unwrap_or(0), shard.clone());
        self.client.run_shard(shard, self.reconnect.unwrap_or(true)).await
    }
}

builder! {
    /// The request made by [`Client::start`].
    pub struct Start => () {
        [client: Client, token: String],
        /// Whether to reconnect after the internet or Discord fails. On by default.
        reconnect: [set] bool,
    }
}

impl Start {
    async fn run(self) -> Result<()> {
        if let Some(error) = self.client.state.bot.get().and_then(|bot| bot.startup_error.lock().take()) {
            return Err(error);
        }
        self.client.login(self.token).await?;
        self.client.connect().reconnect(self.reconnect.unwrap_or(true)).await
    }
}

builder! {
    /// The request made by [`Client::run`].
    pub struct Run => () {
        [client: Client, token: String, log_formatter: Option<LogFormatter>],
        /// Whether to reconnect after the internet or Discord fails. On by default.
        reconnect: [set] bool,
        /// Where to write log messages. The standard error output by default. With `None`, `run` does not
        /// set up logging.
        log_handler: [nullable] LogHandler,
        /// The least important level to log. `Info` by default.
        log_level: [set] LevelFilter,
        /// Whether to log the messages of the whole program instead of only this library's. Off by default.
        root_logger: [set] bool,
    }
}

impl Run {
    /// Turns records into lines, instead of discord.py's format.
    pub fn log_formatter(
        mut self,
        log_formatter: impl Fn(&log::Record<'_>) -> String + Send + Sync + 'static,
    ) -> Self {
        self.log_formatter = Some(Box::new(log_formatter));
        self
    }

    async fn run(self) -> Result<()> {
        if let Some(handler) = self.log_handler.unwrap_or_else(|| Some(LogHandler::default())) {
            utils::setup_logging()
                .handler(handler)
                .boxed_formatter(self.log_formatter)
                .level(self.log_level.unwrap_or(LevelFilter::Info))
                .root(self.root_logger.unwrap_or(false))
                .init();
        }
        let result = tokio::select! {
            result = self.client.start(self.token).reconnect(self.reconnect.unwrap_or(true)) => result,
            _ = tokio::signal::ctrl_c() => Ok(()),
        };
        self.client.close().await;
        result
    }
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client").field("user", &self.try_user()).finish_non_exhaustive()
    }
}

type Check<E> = Box<dyn Fn(&<E as Event>::Args) -> bool + Send>;

/// The request made by [`Client::wait_for`].
#[must_use = "this does nothing until it is awaited"]
pub struct WaitFor<E: Event> {
    state: State,
    check: Option<Check<E>>,
    timeout: Option<Duration>,
}

impl<E: Event> WaitFor<E> {
    /// Only accepts events for which this returns true.
    pub fn check(mut self, check: impl Fn(&E::Args) -> bool + Send + 'static) -> Self {
        self.check = Some(Box::new(check));
        self
    }

    /// Gives up with `Error::TimeoutError` after this long. Waits forever by default.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }
}

impl<E: Event> IntoFuture for WaitFor<E> {
    type Output = Result<E::Args>;
    type IntoFuture = crate::internal::BoxFuture<'static, Self::Output>;

    fn into_future(self) -> Self::IntoFuture {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let mut tx = Some(tx);
        let check = self.check;
        // Registered here and not on the first poll, so that no event is missed in between.
        self.state.dispatcher.add_waiter(
            E::NAME,
            Box::new(move |args| {
                if tx.as_ref().is_none_or(tokio::sync::oneshot::Sender::is_closed) {
                    return true;
                }
                let Some(args) = args.downcast_ref::<E::Args>() else { return false };
                if check.as_ref().is_some_and(|check| !check(args)) {
                    return false;
                }
                if let Some(tx) = tx.take() {
                    let _ = tx.send(args.clone());
                }
                true
            }),
        );
        let timeout = self.timeout;
        Box::pin(async move {
            let received = match timeout {
                Some(timeout) => tokio::time::timeout(timeout, rx).await?,
                None => rx.await,
            };
            received.map_err(|_| Error::client("The client was closed while waiting for an event"))
        })
    }
}
