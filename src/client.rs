//! The client.

use std::any::{Any, TypeId};
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use crate::abc::Snowflake;
use crate::backoff::ExponentialBackoff;
use crate::channel::{Channel, DMChannel, GuildChannel, PartialMessageable};
use crate::errors::{ConnectionClosed, Error, PrivilegedIntentsRequired, Result};
use crate::events::FromClient as _;
use crate::events::{self, Event, guarded};
use crate::ext::commands::Bot;
use crate::flags::Intents;
use crate::gateway::{self, Exit, Session, Shard};
use crate::member::Member;
use crate::message::Message;
use crate::object::Object;
use crate::presences::Presence;
use crate::state::{ConnectionState, State, presence_payload};
use crate::ui::{AnyView, IntoView};
use crate::user::{ClientUser, ClientUserData, User};
use crate::utils::{self, LevelFilter, LogFormatter, LogHandler};
use crate::{ActivityTypes, AllowedMentions, AppInfo, ApplicationFlags, Guild, Status, Webhook, registry};

/// The keyword arguments of discord.py's constructors. `Bot` only dereferences to `Client`, so both get
/// their own copies.
macro_rules! client_options {
    ($name:ident) => {
        /// Options. Chain them onto the new client, before it is started.
        impl $name {
            fn option(self, set: impl FnOnce(&mut $crate::state::Options)) -> Self {
                set(&mut self.state.options.write());
                self
            }

            fn http_option(self, set: impl FnOnce(&mut $crate::http::HTTPOptions)) -> Self {
                self.state.http.configure(set);
                self
            }

            /// Talks to a different API server, such as a rate limiting proxy or a test server. discord.py
            /// does this by assigning to `http.Route.BASE`.
            #[must_use]
            pub fn api_base(self, url: impl Into<String>) -> Self {
                self.http_option(|options| options.base = url.into())
            }

            /// Connects to a different gateway server.
            #[must_use]
            pub fn gateway_url(self, url: impl Into<String>) -> Self {
                self.option(|options| options.gateway_url = url.into())
            }

            /// How many messages to keep in the cache: 1000 by default, and none with `None`.
            #[must_use]
            pub fn max_messages(self, max_messages: impl Into<Option<usize>>) -> Self {
                // discord.py also takes 0 to mean the default.
                let max = max_messages.into().map(|max| if max == 0 { 1000 } else { max });
                self.option(|options| options.max_messages = max)
            }

            /// The number of the only shard to run, counted from 0. Needs
            /// [`shard_count`](Self::shard_count) too.
            #[must_use]
            pub fn shard_id(self, shard_id: u16) -> Self {
                *self.state.shards.shard_id.write() = Some(shard_id);
                self
            }

            /// How many shards there are in total.
            #[must_use]
            pub fn shard_count(self, shard_count: u16) -> Self {
                *self.state.shards.shard_count.write() = Some(shard_count);
                self
            }

            /// The bot's application ID, if it differs from what Discord reports at login.
            #[must_use]
            pub fn application_id(self, application_id: u64) -> Self {
                self.state.application_id.store(application_id, std::sync::atomic::Ordering::Relaxed);
                self
            }

            /// Which members to cache. By default as many as the intents allow.
            #[must_use]
            pub fn member_cache_flags(self, flags: $crate::MemberCacheFlags) -> Self {
                self.option(|options| options.member_cache_flags = Some(flags))
            }

            /// Whether to load all members of all guilds before the client counts as ready. On by default
            /// if the `members` intent is.
            #[must_use]
            pub fn chunk_guilds_at_startup(self, chunk: bool) -> Self {
                self.option(|options| options.chunk_guilds_at_startup = Some(chunk))
            }

            /// The status to start with.
            #[must_use]
            pub fn status(self, status: $crate::Status) -> Self {
                self.option(|options| options.status = Some(status))
            }

            /// The activity to start with.
            #[must_use]
            pub fn activity(self, activity: impl Into<$crate::ActivityTypes>) -> Self {
                self.option(|options| options.activity = Some(activity.into()))
            }

            /// Who messages may ping when they do not say so themselves.
            #[must_use]
            pub fn allowed_mentions(self, allowed_mentions: $crate::AllowedMentions) -> Self {
                self.option(|options| options.allowed_mentions = Some(allowed_mentions))
            }

            /// How long Discord may stay silent before the connection counts as dead. 60 seconds by default.
            #[must_use]
            pub fn heartbeat_timeout(self, timeout: std::time::Duration) -> Self {
                self.option(|options| options.heartbeat_timeout = timeout)
            }

            /// How long to wait for more guilds before the client counts as ready. 2 seconds by default.
            #[must_use]
            pub fn guild_ready_timeout(self, timeout: std::time::Duration) -> Self {
                self.option(|options| options.guild_ready_timeout = timeout)
            }

            /// Trusts Discord's clock instead of this computer's for rate limits. On by default. Turn it off
            /// only if this computer's clock is synchronised.
            #[must_use]
            pub fn assume_unsync_clock(self, assume: bool) -> Self {
                self.http_option(|options| options.use_clock = !assume)
            }

            /// Fails with `Error::RateLimited` instead of waiting longer than this for a rate limit. Values
            /// below 30 seconds count as 30.
            #[must_use]
            pub fn max_ratelimit_timeout(self, timeout: std::time::Duration) -> Self {
                self.http_option(|options| options.max_ratelimit_timeout = Some(timeout.as_secs_f64()))
            }

            /// The address of an HTTP proxy.
            #[must_use]
            pub fn proxy(self, url: impl Into<String>) -> Self {
                self.http_option(|options| options.proxy = Some(url.into()))
            }

            /// The name and password for the proxy.
            #[must_use]
            pub fn proxy_auth(self, login: impl Into<String>, password: impl Into<String>) -> Self {
                self.http_option(|options| options.proxy_auth = Some((login.into(), password.into())))
            }

            /// Whether to send the `socket_raw_receive` and `socket_raw_send` events. Off by default.
            #[must_use]
            pub fn enable_debug_events(self, enable: bool) -> Self {
                self.option(|options| options.enable_debug_events = enable)
            }

            /// Whether to send the `raw_presence_update` event. On by default if the `presences` intent is on
            /// and `members` is off.
            #[must_use]
            pub fn enable_raw_presences(self, enable: bool) -> Self {
                self.option(|options| options.enable_raw_presences = Some(enable))
            }
        }
    };
}
pub(crate) use client_options;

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
}

client_options!(Client);

impl Client {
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

    /// Fetches a webhook by its ID. Needs the `manage_webhooks` permission in its channel.
    pub async fn fetch_webhook(&self, webhook_id: u64) -> Result<Webhook> {
        let data = self.state.http.request(route!(GET "/webhooks/{webhook_id}", webhook_id)).await?;
        Ok(Webhook::from_state(&self.state, data))
    }

    /// Looks up a user in the cache.
    pub fn get_user(&self, id: u64) -> Option<User> {
        self.state.get_user(id)
    }

    /// The users in the cache.
    pub fn users(&self) -> Vec<User> {
        let users = self.state.cache.users.lock().all();
        users.into_iter().map(|user| User::new(&self.state, user)).collect()
    }

    /// The most recently used private channels, at most 128.
    pub fn private_channels(&self) -> Vec<Channel> {
        let channels: Vec<_> = self.state.cache.private_channels.lock().iter().cloned().collect();
        channels.iter().map(|channel| channel.with_state(&self.state)).collect()
    }

    /// Every message in the cache, oldest first.
    pub fn cached_messages(&self) -> Vec<Message> {
        let messages: Vec<_> = self.state.cache.messages.lock().iter().cloned().collect();
        messages.into_iter().map(|message| Message::resolve(&self.state, message)).collect()
    }

    /// The channels of all guilds.
    pub fn get_all_channels(&self) -> impl Iterator<Item = GuildChannel> + use<> {
        self.guilds().into_iter().flat_map(|guild| guild.channels())
    }

    /// The members of all guilds. Someone in several guilds appears once for each.
    pub fn get_all_members(&self) -> impl Iterator<Item = Member> + use<> {
        self.guilds().into_iter().flat_map(|guild| guild.members())
    }

    /// Makes a handle on a channel from its ID alone, to send messages without the channel being cached.
    /// Add what you know with [`guild_id`](PartialMessageable::guild_id) and
    /// [`type_`](PartialMessageable::type_).
    pub fn get_partial_messageable(&self, id: u64) -> PartialMessageable {
        PartialMessageable { state: self.state.clone(), object: Object::new(id), guild_id: None, type_: None }
    }

    /// Returns the direct message channel with a user, creating it if needed. Usually you can just send to
    /// the user instead.
    pub async fn create_dm(&self, user: impl Snowflake) -> Result<DMChannel> {
        self.state.open_dm(user.id()).await
    }

    /// What the client asked Discord to send.
    pub fn intents(&self) -> Intents {
        self.state.options.read().intents
    }

    /// The bot's application, as it was at login. [`application_info`](Self::application_info) fetches it
    /// again.
    pub fn application(&self) -> Option<AppInfo> {
        let text = self.state.application.read().clone()?;
        AppInfo::from_json(&self.state, &text).ok()
    }

    /// The bot's application ID, once it is known.
    pub fn get_application_id(&self) -> Option<u64> {
        Some(self.state.application_id.load(Ordering::Relaxed)).filter(|id| *id != 0)
    }

    /// The flags of the bot's application.
    pub fn application_flags(&self) -> ApplicationFlags {
        ApplicationFlags::from_value(self.state.application_flags.load(Ordering::Relaxed))
    }

    /// The activity that the client starts with.
    pub fn get_activity(&self) -> Option<ActivityTypes> {
        self.state.options.read().activity.clone()
    }

    /// Sets the activity for the next time the client connects. Use
    /// [`change_presence`](Self::change_presence) while it is connected.
    pub fn set_activity(&self, activity: Option<ActivityTypes>) {
        self.state.options.write().activity = activity;
    }

    /// The status that the client starts with.
    pub fn get_status(&self) -> Status {
        self.state.options.read().status.unwrap_or(Status::Online)
    }

    /// Sets the status for the next time the client connects. Use
    /// [`change_presence`](Self::change_presence) while it is connected.
    pub fn set_status(&self, status: Status) {
        self.state.options.write().status = Some(status);
    }

    /// Who messages may ping when they do not say so themselves.
    pub fn get_allowed_mentions(&self) -> Option<AllowedMentions> {
        self.state.allowed_mentions()
    }

    /// Changes who messages may ping when they do not say so themselves.
    pub fn set_allowed_mentions(&self, allowed_mentions: Option<AllowedMentions>) {
        self.state.options.write().allowed_mentions = allowed_mentions;
    }

    /// Changes what the bot is doing. What you leave out is reset: no activity, and online.
    ///
    /// ```no_run
    /// # use discord::prelude::*;
    /// # async fn f(bot: Bot) -> discord::Result<()> {
    /// bot.change_presence().activity(discord::Game::new("chess")).status(discord::Status::Idle).await?;
    /// # Ok(()) }
    /// ```
    pub fn change_presence(&self) -> ChangePresence {
        ChangePresence::new(self.state.clone())
    }

    /// The persistent views that are waiting for interactions.
    pub fn persistent_views(&self) -> Vec<AnyView> {
        self.state.view_store.persistent_views()
    }

    /// Registers a type of item that is found by its custom ID. See [`DynamicItem`](crate::ui::DynamicItem).
    ///
    /// # Panics
    ///
    /// Panics if the template of the item is not a valid pattern.
    #[track_caller]
    pub fn add_dynamic_items<T: crate::ui::DynamicItem>(&self) {
        self.state.view_store.add_dynamic(crate::ui::dynamic::Dynamic::of::<T>());
    }

    /// Stops handling a type of item that was registered with [`Self::add_dynamic_items`].
    pub fn remove_dynamic_items<T: crate::ui::DynamicItem>(&self) {
        self.state.view_store.remove_dynamic(&crate::ui::dynamic::Dynamic::of::<T>());
    }

    /// Listens to a persistent view that was sent earlier, usually before a restart. The view needs no
    /// timeout and a custom ID on every item.
    pub fn add_view(&self, view: impl IntoView) -> AddView {
        AddView::new(self.state.clone(), view.into_view())
    }

    /// Forgets everything, so that a closed client can start again.
    pub fn clear(&self) {
        self.state.closed.send_replace(false);
        self.state.ready.send_replace(false);
        self.state.clear();
    }

    /// Seconds between a heartbeat and Discord's reply. Infinite if there was none yet. With several shards
    /// it is their average.
    pub fn latency(&self) -> f64 {
        let shards = self.state.shards.shards.read();
        if self.state.shards.is_auto() {
            // With no shards this is NaN, as in discord.py.
            return shards.values().map(|shard| shard.latency()).sum::<f64>() / shards.len() as f64;
        }
        shards.values().next().map_or(f64::INFINITY, |shard| shard.latency())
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
        self.state.options.read().verify()?;
        if self.state.shards.shard_id.read().is_some() && self.state.shards.shard_count.read().is_none() {
            return Err(Error::client("When passing manual shard_id, you must provide a shard_count."));
        }
        if self.state.shards.shard_ids.read().is_some() && self.state.shards.shard_count.read().is_none() {
            return Err(Error::client("When passing manual shard_ids, you must provide a shard_count."));
        }
        log::info!("logging in using static token");
        let text: Box<serde_json::value::RawValue> =
            self.state.http.static_login(token.as_ref().trim()).await?;
        let user = ClientUserData::from_json(text.get())?;
        *self.state.user.write() = Some(Arc::new(user));
        let text = self.application_text().await?;
        let application = AppInfo::from_json(&self.state, text.get())?;
        *self.state.application.write() = Some(text.get().into());
        // Relaxed is enough: these are numbers on their own. An ID that was chosen stays.
        let _ = self.state.application_id.compare_exchange(
            0,
            application.id,
            Ordering::Relaxed,
            Ordering::Relaxed,
        );
        self.state.application_flags.store(application.flags().value(), Ordering::Relaxed);
        if application.interactions_endpoint_url.is_some() {
            log::warn!(
                "Application has an interaction endpoint URL set, this means registered components and app commands will not be received by the library."
            );
        }
        let hook = self.state.setup_hook.read().clone();
        if let Some(hook) = hook {
            guarded(hook(self, &())).await?;
        }
        Ok(())
    }

    pub(crate) async fn call_before_identify_hook(&self, shard_id: Option<u16>, initial: bool) -> Result<()> {
        let hook = self.state.before_identify_hook.read().clone();
        if let Some(hook) = hook {
            return guarded(hook(self, &(shard_id, initial))).await;
        }
        if !initial {
            // Discord allows one identify every five seconds.
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
        Ok(())
    }

    #[cfg(feature = "gateway")]
    /// Connects to the gateway and processes events until the client is closed. Call
    /// [`login`](Self::login) first.
    pub fn connect(&self) -> Connect {
        Connect::new(self.clone())
    }

    #[cfg(feature = "gateway")]
    /// Keeps one shard connected.
    async fn run_shard(&self, shard: Arc<Shard>, reconnect: bool, mut initial: bool) -> Result<()> {
        // Only clients that shard automatically name the shard in events and retry the first connection.
        let number = shard.id.filter(|_| self.state.shards.is_auto());
        let disconnected = || {
            self.state.dispatch::<events::Disconnect>(());
            if let Some(number) = number {
                self.state.dispatch::<events::ShardDisconnect>(number);
            }
        };
        let mut launching = number.is_some();
        let opened = shard.open.subscribe();
        let mut closed = self.state.closed.subscribe();
        let mut backoff = ExponentialBackoff::new(1.0);
        let mut session = Session::default();
        let mut resume = false;
        while !self.is_closed() {
            let result = gateway::run(&self.state, &shard, &mut session, resume, initial).await;
            initial = false;
            launching &= !opened.has_changed().unwrap_or(true);
            let error = match result {
                Ok(Exit::Shutdown) => return Ok(()),
                Ok(Exit::Disconnected) => {
                    if let Some(number) = number {
                        self.state.dispatch::<events::ShardDisconnect>(number);
                    }
                    (session, resume) = (Session::default(), false);
                    let mut wanted = shard.wanted.subscribe();
                    tokio::select! {
                        _ = wanted.wait_for(|wanted| *wanted) => continue,
                        _ = closed.wait_for(|closed| *closed) => return Ok(()),
                    }
                }
                Ok(Exit::Reconnect { resume: again }) => {
                    let op = if again { "RESUME" } else { "IDENTIFY" };
                    log::debug!("Got a request to {op} the websocket.");
                    disconnected();
                    resume = again;
                    continue;
                }
                Err(error) => error,
            };
            if launching {
                log::error!("Failed to connect for shard_id: {:?}. Retrying...: {error:?}", shard.id);
                tokio::select! {
                    () = tokio::time::sleep(Duration::from_secs(5)) => continue,
                    _ = closed.wait_for(|closed| *closed) => return Ok(()),
                }
            }
            disconnected();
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
            tokio::select! {
                () = tokio::time::sleep(retry) => {}
                _ = closed.wait_for(|closed| *closed) => return Ok(()),
            }
            // If the session is gone, Discord says so and the next attempt identifies.
            resume = session.id.is_some();
        }
        Ok(())
    }

    #[cfg(feature = "gateway")]
    /// Launches all shards one after another and keeps them connected. An error that ends one ends them all.
    async fn run_shards(&self, reconnect: bool) -> Result<()> {
        let shards = &self.state.shards;
        if shards.shard_count.read().is_none() {
            let gateway = crate::shard::bot_gateway(&self.state).await?;
            *shards.shard_count.write() = Some(gateway.shards);
            self.state.options.write().gateway_url = gateway.url;
        }
        let mut running = tokio::task::JoinSet::new();
        for (index, id) in shards.ids().into_iter().enumerate() {
            let shard = Shard::new(Some(id));
            shards.shards.write().insert(id, shard.clone());
            let mut open = shard.open.subscribe();
            let mut closed = self.state.closed.subscribe();
            let client = self.clone();
            running.spawn(async move { client.run_shard(shard, reconnect, index == 0).await });
            tokio::select! {
                _ = open.wait_for(|open| *open) => {}
                _ = closed.wait_for(|closed| *closed) => break,
            }
        }
        let mut result = Ok(());
        while let Some(ended) = running.join_next().await {
            let ended = ended.map_err(Error::from).and_then(|ended| ended);
            if ended.is_err() {
                self.close().await;
                result = result.and(ended);
            }
        }
        result
    }

    #[cfg(feature = "gateway")]
    /// Logs in and connects. Unlike [`run`](Self::run) it leaves logging and Ctrl+C to you.
    pub fn start(&self, token: impl AsRef<str>) -> Start {
        Start::new(self.clone(), token.as_ref().to_owned())
    }

    #[cfg(feature = "gateway")]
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
        if let Ok(bot) = Bot::from_client(self) {
            bot.unload_everything().await;
        }
        #[cfg(feature = "voice")]
        self.state.disconnect_voice_clients().await;
        self.state.closed.send_replace(true);
        self.state.ready.send_replace(false);
    }
}

builder! {
    /// The request made by [`Client::change_presence`].
    pub struct ChangePresence => () {
        [state: State],
        /// What the bot is doing.
        activity: [into] ActivityTypes,
        /// The bot's status. Online by default.
        status: [set] Status,
        /// The shard to change it on, for a client with several. All of them by default.
        shard_id: [set] u16,
    }
}

impl ChangePresence {
    async fn run(self) -> Result<()> {
        let status = self.status.unwrap_or(Status::Online);
        let presence = presence_payload(self.activity.as_ref(), status);
        let only = self.shard_id;
        let shards: Vec<_> = {
            let shards = self.state.shards.shards.read();
            if let Some(id) = only.filter(|id| !shards.contains_key(id)) {
                return Err(Error::value(format!("There is no shard with ID {id}")));
            }
            let chosen = shards.iter().filter(|(id, _)| only.is_none_or(|only| **id == only));
            chosen.map(|(_, shard)| shard.clone()).collect()
        };
        if shards.is_empty() {
            return Err(Error::client("The client is not connected"));
        }
        for shard in shards {
            shard.send(&serde_json::json!({ "op": 3, "d": presence })).await?;
        }
        // Discord does not report the bot's own presence back.
        let presence = Presence::own(status, self.activity);
        let Some(me) = self.state.self_id() else { return Ok(()) };
        for guild in self.state.guilds() {
            if only.is_some_and(|only| guild.shard_id() != only) {
                continue;
            }
            if let Some(member) = guild.store.write().members.get_mut(&me) {
                Arc::make_mut(member).presence = Some(presence.clone());
            }
        }
        Ok(())
    }
}

builder! {
    /// The request made by [`Client::add_view`].
    pub struct AddView => () {
        [state: State, view: Option<AnyView>],
        /// The message that the view is on. Without it, the view receives interactions from every message
        /// that has its custom IDs.
        message_id: [set] u64,
    }
}

impl AddView {
    async fn run(self) -> Result<()> {
        let Some(view) = self.view else {
            return Err(Error::type_("expected an instance of View not None"));
        };
        if !view.is_persistent() {
            return Err(Error::value(
                "View is not persistent. Items need to have a custom_id set and View must have no timeout",
            ));
        }
        if view.is_finished() {
            return Err(Error::value("View is already finished."));
        }
        view.0.attached(&self.state, self.message_id);
        Ok(())
    }
}

#[cfg(feature = "gateway")]
builder! {
    /// The request made by [`Client::connect`].
    pub struct Connect => () {
        [client: Client],
        /// Whether to reconnect after the internet or Discord fails. On by default. Errors that cannot be
        /// fixed by reconnecting, such as a bad token, always end the client.
        reconnect: [set] bool,
    }
}

#[cfg(feature = "gateway")]
impl Connect {
    async fn run(self) -> Result<()> {
        let state = &self.client.state;
        let reconnect = self.reconnect.unwrap_or(true);
        if state.shards.is_auto() {
            return self.client.run_shards(reconnect).await;
        }
        let shard_id = *state.shards.shard_id.read();
        let shard = Shard::new(shard_id);
        state.shards.shards.write().insert(shard_id.unwrap_or(0), shard.clone());
        self.client.run_shard(shard, reconnect, true).await
    }
}

#[cfg(feature = "gateway")]
builder! {
    /// The request made by [`Client::start`].
    pub struct Start => () {
        [client: Client, token: String],
        /// Whether to reconnect after the internet or Discord fails. On by default.
        reconnect: [set] bool,
    }
}

#[cfg(feature = "gateway")]
impl Start {
    async fn run(self) -> Result<()> {
        if let Ok(bot) = Bot::from_client(&self.client) {
            bot.before_start()?;
        }
        self.client.login(self.token).await?;
        self.client.connect().reconnect(self.reconnect.unwrap_or(true)).await
    }
}

#[cfg(feature = "gateway")]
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

#[cfg(feature = "gateway")]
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
        let mut running =
            self.client.start(self.token).reconnect(self.reconnect.unwrap_or(true)).into_future();
        let result = tokio::select! {
            result = &mut running => result,
            _ = tokio::signal::ctrl_c() => {
                self.client.close().await;
                // Lets the shards say goodbye, so that the bot goes offline at once.
                tokio::time::timeout(Duration::from_secs(6), running).await.unwrap_or(Ok(()))
            }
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
