//! Shards: the connections that make up a client.

use std::collections::BTreeMap;
use std::fmt;
use std::ops::Deref;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::Deserialize;

use crate::client::Client;
use crate::errors::{Error, Result};
use crate::events::FromClient;
use crate::flags::Intents;
use crate::gateway::Shard;
use crate::internal::RwLock;
use crate::state::State;

/// The running shards of a client. A client without sharding has one, with number 0.
pub(crate) struct ShardManager {
    pub(crate) shards: RwLock<BTreeMap<u16, Arc<Shard>>>,
    /// `Some` if the client was told how many shards there are, or asked Discord.
    pub(crate) shard_count: RwLock<Option<u16>>,
    pub(crate) shard_id: RwLock<Option<u16>>,
    /// The shards to run, if not all of them. Only for clients that shard automatically.
    pub(crate) shard_ids: RwLock<Option<Vec<u16>>>,
    pub(crate) connect_timeout: RwLock<Duration>,
    auto: AtomicBool,
}

impl Default for ShardManager {
    fn default() -> Self {
        Self {
            shards: RwLock::default(),
            shard_count: RwLock::default(),
            shard_id: RwLock::default(),
            shard_ids: RwLock::default(),
            connect_timeout: RwLock::new(Duration::from_secs(60)),
            auto: AtomicBool::new(false),
        }
    }
}

impl ShardManager {
    /// The shard responsible for a guild.
    pub(crate) fn for_guild(&self, guild_id: Option<u64>) -> Option<Arc<Shard>> {
        let id = guild_id.map_or(0, |id| self.id_for(id));
        let shards = self.shards.read();
        shards.get(&id).or_else(|| shards.values().next()).cloned()
    }

    /// The number of the shard responsible for a guild.
    pub(crate) fn id_for(&self, guild_id: u64) -> u16 {
        let count = self.shard_count.read().unwrap_or(1).max(1);
        ((guild_id >> 22) % u64::from(count)) as u16
    }

    /// Whether the client manages several shards by itself.
    pub(crate) fn is_auto(&self) -> bool {
        self.auto.load(Ordering::Relaxed)
    }

    pub(crate) fn make_auto(&self) {
        self.auto.store(true, Ordering::Relaxed);
        *self.connect_timeout.write() = Duration::from_secs(180);
    }

    /// The numbers of the shards that this client runs.
    pub(crate) fn ids(&self) -> Vec<u16> {
        match &*self.shard_ids.read() {
            Some(ids) if !ids.is_empty() => ids.clone(),
            _ => (0..self.shard_count.read().unwrap_or(1)).collect(),
        }
    }

    /// How many shards have to be ready before the client is.
    pub(crate) fn expected(&self) -> usize {
        if self.is_auto() { self.ids().len() } else { 1 }
    }
}

/// How many new sessions the bot may start, from
/// [`AutoShardedClient::fetch_session_start_limits`].
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct SessionStartLimits {
    /// The number of sessions that may be started in a day.
    pub total: u32,
    /// How many of them are left.
    pub remaining: u32,
    /// The number of milliseconds until the limit resets.
    pub reset_after: u64,
    /// How many shards may identify every 5 seconds.
    pub max_concurrency: u32,
}

#[derive(Deserialize)]
pub(crate) struct BotGateway {
    pub(crate) url: String,
    pub(crate) shards: u16,
    session_start_limit: SessionStartLimits,
}

pub(crate) async fn bot_gateway(state: &State) -> Result<BotGateway> {
    state.http.request(route!(GET "/gateway/bot")).await
}

pub(crate) async fn session_start_limits(state: &State) -> Result<SessionStartLimits> {
    Ok(bot_gateway(state).await?.session_start_limit)
}

/// One shard of an [`AutoShardedClient`], for looking at it and for reconnecting it by hand.
#[derive(Clone)]
#[non_exhaustive]
pub struct ShardInfo {
    /// The number of the shard.
    pub id: u16,
    /// How many shards there are in total.
    pub shard_count: Option<u16>,
    state: State,
    shard: Arc<Shard>,
}

impl ShardInfo {
    pub(crate) fn all(state: &State) -> BTreeMap<u16, Self> {
        let shard_count = *state.shards.shard_count.read();
        let shards = state.shards.shards.read();
        let info = |(&id, shard): (&u16, &Arc<Shard>)| {
            (id, Self { id, shard_count, state: state.clone(), shard: shard.clone() })
        };
        shards.iter().map(info).collect()
    }

    /// Whether the shard has no connection at the moment.
    pub fn is_closed(&self) -> bool {
        !*self.shard.open.borrow()
    }

    /// Closes the shard's connection and keeps it closed until [`connect`](Self::connect) or
    /// [`reconnect`](Self::reconnect). Does nothing if it is closed already.
    pub async fn disconnect(&self) {
        if self.is_closed() {
            return;
        }
        self.shard.wanted.send_replace(false);
        // An error would mean that the sender is gone, but `self` keeps it.
        let _ = self.shard.open.subscribe().wait_for(|open| !*open).await;
    }

    /// Closes the shard's connection, if it has one, and starts a new session.
    pub async fn reconnect(&self) -> Result<()> {
        self.disconnect().await;
        self.connect().await
    }

    /// Connects the shard again. Does nothing if it is connected.
    ///
    /// Waits five seconds before identifying, as Discord requires. Fails if the client is closed.
    pub async fn connect(&self) -> Result<()> {
        self.shard.wanted.send_replace(true);
        let mut open = self.shard.open.subscribe();
        let mut closed = self.state.closed.subscribe();
        tokio::select! {
            _ = open.wait_for(|open| *open) => Ok(()),
            _ = closed.wait_for(|closed| *closed) => Err(Error::client("The client is closed")),
        }
    }

    /// Seconds between a heartbeat and Discord's reply on this shard. Infinite if there was none yet.
    pub fn latency(&self) -> f64 {
        self.shard.latency()
    }

    /// Whether this shard's connection is currently rate limited.
    pub fn is_ws_ratelimited(&self) -> bool {
        self.shard.is_ws_ratelimited()
    }
}

impl fmt::Debug for ShardInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShardInfo")
            .field("id", &self.id)
            .field("shard_count", &self.shard_count)
            .field("closed", &self.is_closed())
            .finish_non_exhaustive()
    }
}

/// What `AutoShardedClient` and `AutoShardedBot` have in common.
macro_rules! sharded_methods {
    ($name:ident) => {
        impl $name {
            /// The numbers of the shards to run, instead of all of them. Needs
            /// [`shard_count`](Self::shard_count) too.
            #[must_use]
            pub fn shard_ids(self, shard_ids: impl IntoIterator<Item = u16>) -> Self {
                *self.state.shards.shard_ids.write() = Some(shard_ids.into_iter().collect());
                self
            }

            /// How long a shard may take to connect before another attempt. 180 seconds by default.
            #[must_use]
            pub fn shard_connect_timeout(self, timeout: std::time::Duration) -> Self {
                *self.state.shards.connect_timeout.write() = timeout;
                self
            }

            /// The latency of every shard, by its number. [`latency`]($crate::Client::latency) is their
            /// average.
            pub fn latencies(&self) -> Vec<(u16, f64)> {
                self.state.shards.shards.read().iter().map(|(&id, shard)| (id, shard.latency())).collect()
            }

            /// Looks up a running shard by its number.
            pub fn get_shard(&self, shard_id: u16) -> Option<$crate::ShardInfo> {
                self.shards().remove(&shard_id)
            }

            /// The running shards, by their number.
            pub fn shards(&self) -> std::collections::BTreeMap<u16, $crate::ShardInfo> {
                $crate::ShardInfo::all(&self.state)
            }

            /// Asks Discord how many sessions the bot may still start. Needs a client that is logged in.
            pub async fn fetch_session_start_limits(
                &self,
            ) -> $crate::errors::Result<$crate::SessionStartLimits> {
                $crate::shard::session_start_limits(&self.state).await
            }
        }
    };
}
pub(crate) use sharded_methods;

/// A client that splits its guilds over several connections, which Discord requires from 2,500 guilds on.
///
/// It asks Discord how many shards to use unless you set [`shard_count`](Self::shard_count). All shards run
/// in this process and share one cache. Everything on [`Client`] is available here too.
///
/// For a bot with commands, use [`commands::AutoShardedBot`](crate::ext::commands::AutoShardedBot).
#[derive(Clone, Debug)]
pub struct AutoShardedClient {
    client: Client,
}

impl Deref for AutoShardedClient {
    type Target = Client;
    fn deref(&self) -> &Client {
        &self.client
    }
}

impl AutoShardedClient {
    /// Creates a client. Everything marked with `#[client::event]` is added to it.
    pub fn new(intents: Intents) -> Self {
        let client = Client::new(intents);
        client.state.shards.make_auto();
        Self { client }
    }
}

crate::client::client_options!(AutoShardedClient);
sharded_methods!(AutoShardedClient);

impl FromClient for AutoShardedClient {
    fn from_client(client: &Client) -> Result<Self> {
        if !client.state.shards.is_auto() {
            return Err(Error::type_("this client is not an `AutoShardedClient`"));
        }
        Ok(Self { client: client.clone() })
    }
}
