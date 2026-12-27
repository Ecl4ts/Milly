//! Startup: READY, the guilds that follow it, and requesting members ("chunking").

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use serde::Deserialize;
use serde_json::json;
use serde_json::value::RawValue;
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;

use crate::errors::{Error, Result};
use crate::events;
use crate::gateway::Shard;
use crate::guild::{Guild, GuildData};
use crate::internal::{self, IdMap, RwLock};
use crate::member::{Member, MemberData, MemberPayload};
use crate::presences::PresencePayload;
use crate::state::{CachedGuild, ConnectionState};
use crate::user::ClientUserData;

type Members = Vec<Arc<MemberData>>;

/// How far each shard is: the queue of guilds it is still collecting, or `None` once it is ready.
pub(crate) type ReadyShards = BTreeMap<u16, Option<mpsc::UnboundedSender<Guild>>>;

/// A request for members that Discord answers with GUILD_MEMBERS_CHUNK events.
pub(crate) struct ChunkRequest {
    guild_id: u64,
    shard: u16,
    /// Whether this asks for every member. Such a request is shared by everyone waiting for it.
    whole: bool,
    cache: bool,
    members: Members,
    waiters: Vec<oneshot::Sender<Members>>,
}

/// What to ask for in a chunk request.
pub(crate) struct ChunkQuery {
    pub(crate) query: Option<String>,
    pub(crate) limit: u32,
    pub(crate) user_ids: Option<Vec<u64>>,
    pub(crate) presences: bool,
    pub(crate) cache: bool,
}

fn connection_lost<E>(_: E) -> Error {
    Error::client("The gateway connection was lost while waiting for members.")
}

fn number(shard: &Shard) -> u16 {
    shard.id.unwrap_or(0)
}

impl ConnectionState {
    pub(crate) fn parse_ready(self: &Arc<Self>, shard: &Arc<Shard>, raw: &str) -> serde_json::Result<()> {
        #[derive(Deserialize)]
        struct Ready<'a> {
            #[serde(borrow)]
            user: &'a RawValue,
            #[serde(default, deserialize_with = "internal::lenient")]
            guilds: Vec<UnavailableGuild>,
            application: Option<PartialApplication>,
        }
        #[derive(Deserialize)]
        struct UnavailableGuild {
            #[serde(deserialize_with = "internal::id")]
            id: u64,
        }
        #[derive(Deserialize)]
        struct PartialApplication {
            #[serde(deserialize_with = "internal::id")]
            id: u64,
            #[serde(default)]
            flags: u64,
        }

        let ready: Ready<'_> = serde_json::from_str(raw)?;
        let number = number(shard);
        let sharded = self.shards.is_auto();
        if !sharded {
            // With several shards, the others still use the cache.
            self.clear();
        }
        self.chunk_requests.lock().retain(|_, request| request.shard != number);

        let user = ClientUserData::from_json(ready.user.get())?;
        *self.user.write() = Some(Arc::new(user));
        if let Some(application) = ready.application
            && self
                .application_id
                .compare_exchange(0, application.id, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
        {
            self.application_flags.store(application.flags, Ordering::Relaxed);
        }
        {
            let mut guilds = self.cache.guilds.write();
            for guild in ready.guilds {
                let data = GuildData { id: guild.id, unavailable: true, ..GuildData::default() };
                guilds.insert(guild.id, CachedGuild { data: Arc::new(data), store: Arc::default() });
            }
        }
        self.dispatch::<events::Connect>(());
        if sharded {
            self.dispatch::<events::ShardConnect>(number);
        }

        let (tx, rx) = mpsc::unbounded_channel();
        // Replacing the sender ends a ready task left over from an earlier session.
        self.ready_shards.lock().insert(number, Some(tx));
        let state = self.clone();
        tokio::spawn(async move { state.delay_ready(number, rx).await });
        Ok(())
    }

    /// Waits until guilds stop arriving and are chunked, then announces that the shard is ready.
    async fn delay_ready(self: Arc<Self>, number: u16, mut guilds: mpsc::UnboundedReceiver<Guild>) {
        let ready_timeout = self.options.read().guild_ready_timeout;
        let mut chunking = Vec::new();
        loop {
            match timeout(ready_timeout, guilds.recv()).await {
                Ok(Some(guild)) if self.needs_chunking(&guild) => match self.request_all(&guild, false).await
                {
                    Ok(members) => chunking.push((guild, members)),
                    Err(error) => {
                        log::warn!("Could not request the members of guild ID {}: {error}", guild.id);
                        self.dispatch::<events::GuildAvailable>(guild);
                    }
                },
                Ok(Some(guild)) => self.dispatch::<events::GuildAvailable>(guild),
                // Another READY took over.
                Ok(None) => return,
                Err(_) => break,
            }
        }
        for (guild, members) in chunking {
            if timeout(chunk_timeout(&guild), members).await.is_err() {
                log::warn!("Shard ID {number} timed out waiting for chunks for guild_id {}.", guild.id);
            }
            if guilds.is_closed() {
                return;
            }
            self.dispatch::<events::GuildAvailable>(guild);
        }

        let everything = {
            let mut shards = self.ready_shards.lock();
            if guilds.is_closed() || *self.closed.borrow() {
                return;
            }
            shards.insert(number, None);
            let everything = shards.len() >= self.shards.expected() && shards.values().all(Option::is_none);
            if everything {
                // As in discord.py, the next `ready` needs a new READY from every shard.
                shards.clear();
            }
            everything
        };
        if self.shards.is_auto() {
            self.dispatch::<events::ShardReady>(number);
        }
        if everything {
            self.ready.send_replace(true);
            self.dispatch::<events::Ready>(());
        }
    }

    pub(crate) fn parse_guild_create(
        self: &Arc<Self>,
        shard: &Arc<Shard>,
        raw: &str,
    ) -> serde_json::Result<()> {
        #[derive(Deserialize)]
        struct Unavailable {
            unavailable: Option<bool>,
        }
        let unavailable = serde_json::from_str::<Unavailable>(raw)?.unavailable;
        if unavailable == Some(true) {
            return Ok(());
        }
        let data: GuildData = serde_json::from_str(raw)?;
        let contents = self.guild_store(&data, raw)?;
        let guild = {
            let mut guilds = self.cache.guilds.write();
            let cached = guilds
                .entry(data.id)
                .or_insert_with(|| CachedGuild { data: Arc::default(), store: Arc::new(RwLock::default()) });
            cached.data = Arc::new(data);
            // Existing handles of the guild share the store, so they see the new contents.
            *cached.store.write() = contents;
            self.guild(cached)
        };

        if let Some(Some(waiting)) = self.ready_shards.lock().get(&number(shard)) {
            let _ = waiting.send(guild);
            return Ok(());
        }
        let announce = move |state: &Arc<Self>, guild| match unavailable {
            Some(_) => state.dispatch::<events::GuildAvailable>(guild),
            None => state.dispatch::<events::GuildJoin>(guild),
        };
        if self.needs_chunking(&guild) {
            let state = self.clone();
            tokio::spawn(async move {
                let members =
                    async { state.request_all(&guild, false).await?.await.map_err(connection_lost) };
                match timeout(chunk_timeout(&guild), members).await {
                    Ok(Ok(_)) => {}
                    Ok(Err(error)) => {
                        log::warn!("Could not request the members of guild ID {}: {error}", guild.id);
                    }
                    Err(_) => {
                        log::warn!("Somehow timed out waiting for chunks for guild ID {}.", guild.id);
                    }
                }
                announce(&state, guild);
            });
        } else {
            announce(self, guild);
        }
        Ok(())
    }

    fn needs_chunking(&self, guild: &Guild) -> bool {
        let options = self.options.read();
        options.chunk_guilds() && !guild.chunked() && !(options.intents.presences && !guild.large())
    }

    /// Asks for all members of a guild, or joins a request that is already running.
    async fn request_all(&self, guild: &Guild, cache: bool) -> Result<oneshot::Receiver<Members>> {
        {
            let mut requests = self.chunk_requests.lock();
            if let Some(request) = requests.values_mut().find(|r| r.whole && r.guild_id == guild.id) {
                let (tx, rx) = oneshot::channel();
                request.waiters.push(tx);
                return Ok(rx);
            }
        }
        let cache = cache || self.options.read().member_cache_flags().joined;
        let query = ChunkQuery { query: None, limit: 0, user_ids: None, presences: false, cache };
        Ok(self.request_chunks(guild, query, true).await?.1)
    }

    async fn request_chunks(
        &self,
        guild: &Guild,
        query: ChunkQuery,
        whole: bool,
    ) -> Result<(String, oneshot::Receiver<Members>)> {
        let shard = self
            .shards
            .for_guild(Some(guild.id))
            .ok_or_else(|| Error::client("Somehow do not have a websocket for this guild_id"))?;
        let nonce = format!("{:032x}", fastrand::u128(..));
        let mut payload = json!({
            "guild_id": guild.id.to_string(),
            "presences": query.presences,
            "limit": query.limit,
            "nonce": nonce,
        });
        match query.user_ids {
            Some(ids) => payload["user_ids"] = internal::id_strings(ids).into(),
            None => payload["query"] = query.query.unwrap_or_default().into(),
        }
        let (tx, rx) = oneshot::channel();
        let request = ChunkRequest {
            guild_id: guild.id,
            shard: number(&shard),
            whole,
            cache: query.cache,
            members: Vec::new(),
            waiters: vec![tx],
        };
        self.chunk_requests.lock().insert(nonce.clone(), request);
        if let Err(error) = shard.send(&json!({ "op": 8, "d": payload })).await {
            self.chunk_requests.lock().remove(&nonce);
            return Err(error);
        }
        Ok((nonce, rx))
    }

    pub(crate) async fn chunk_guild(&self, guild: &Guild, cache: bool) -> Result<Vec<Member>> {
        let members = self.request_all(guild, cache).await?.await.map_err(connection_lost)?;
        Ok(members.iter().map(|member| guild.member(member)).collect())
    }

    pub(crate) async fn query_members(&self, guild: &Guild, query: ChunkQuery) -> Result<Vec<Member>> {
        let (nonce, members) = self.request_chunks(guild, query, false).await?;
        match timeout(Duration::from_secs(30), members).await {
            Ok(members) => {
                Ok(members.map_err(connection_lost)?.iter().map(|member| guild.member(member)).collect())
            }
            Err(_) => {
                self.chunk_requests.lock().remove(&nonce);
                log::warn!("Timed out waiting for chunks for guild_id {}", guild.id);
                Err(Error::TimeoutError)
            }
        }
    }

    pub(crate) fn parse_guild_members_chunk(self: &Arc<Self>, raw: &str) -> serde_json::Result<()> {
        #[derive(Deserialize)]
        struct Chunk {
            #[serde(deserialize_with = "internal::id")]
            guild_id: u64,
            #[serde(default, deserialize_with = "internal::lenient")]
            members: Vec<MemberPayload>,
            #[serde(default, deserialize_with = "internal::lenient")]
            presences: Vec<PresencePayload>,
            #[serde(default)]
            chunk_index: u32,
            #[serde(default)]
            chunk_count: u32,
            nonce: Option<String>,
        }
        let chunk: Chunk = serde_json::from_str(raw)?;
        let Some(guild) = self.get_guild(chunk.guild_id) else { return Ok(()) };
        let Some(nonce) = chunk.nonce else { return Ok(()) };
        let mut presences: IdMap<_> =
            chunk.presences.into_iter().map(|p| (p.user.id, p.into_presence())).collect();
        let mut members: Members = Vec::with_capacity(chunk.members.len());
        for mut member in chunk.members {
            let Some(user) = member.user.take() else { continue };
            let mut data = member.into_data(self.store_user(user));
            data.presence = presences.remove(&data.id).flatten();
            members.push(Arc::new(data));
        }
        log::debug!("Processed a chunk for {} members in guild ID {}.", members.len(), guild.id);

        let mut requests = self.chunk_requests.lock();
        let Some(request) = requests.get_mut(&nonce).filter(|r| r.guild_id == guild.id) else {
            return Ok(());
        };
        if request.cache {
            let mut store = guild.store.write();
            for member in &members {
                if store.members.get(&member.id).is_none_or(|known| known.joined_at.is_none()) {
                    store.members.insert(member.id, member.clone());
                }
            }
        }
        request.members.append(&mut members);
        if chunk.chunk_index + 1 >= chunk.chunk_count {
            let Some(mut request) = requests.remove(&nonce) else { return Ok(()) };
            drop(requests);
            let last = request.waiters.pop();
            for waiter in request.waiters {
                let _ = waiter.send(request.members.clone());
            }
            if let Some(waiter) = last {
                let _ = waiter.send(request.members);
            }
        }
        Ok(())
    }
}

fn chunk_timeout(guild: &Guild) -> Duration {
    Duration::from_secs_f64((f64::from(guild.member_count().unwrap_or(0)) / 10_000.0).max(5.0))
}

/// The running chunk requests, by nonce.
pub(crate) type ChunkRequests = HashMap<String, ChunkRequest>;
