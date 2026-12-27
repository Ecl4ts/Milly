//! The connection state: the cache, and what the gateway events do to it.

use std::any::{Any, TypeId};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::value::RawValue;
use tokio::sync::{mpsc, watch};

use crate::channel::*;
use crate::client::Client;
use crate::enums::{ChannelType, InteractionType, MessageType, Status};
use crate::events::{self, Dispatcher, Event};
use crate::flags::{Intents, MemberCacheFlags};
use crate::gateway::Shard;
use crate::guild::{Guild, GuildData, GuildStore};
use crate::http::{HTTPClient, HTTPOptions};
use crate::internal::{self, IdMap, Mutex, RwLock};
use crate::member::MemberPayload;
use crate::message::{Message, MessageData};
use crate::presences::PresencePayload;
use crate::role::RoleData;
use crate::shard::ShardManager;
use crate::threads::{Thread, ThreadData};
use crate::user::{ClientUser, ClientUserData, User, UserData};
use crate::{ActivityTypes, Error, Interaction, Object, Result};

/// The connection that models use to make requests and look things up. Models hold a clone; the
/// cache itself never does, so there are no reference cycles.
pub(crate) type State = Arc<ConnectionState>;

/// Settings that `Client` exposes as chained methods.
pub(crate) struct Options {
    pub(crate) intents: Intents,
    pub(crate) max_messages: Option<usize>,
    pub(crate) member_cache_flags: Option<MemberCacheFlags>,
    pub(crate) chunk_guilds_at_startup: Option<bool>,
    pub(crate) heartbeat_timeout: Duration,
    pub(crate) guild_ready_timeout: Duration,
    pub(crate) enable_debug_events: bool,
    pub(crate) enable_raw_presences: Option<bool>,
    pub(crate) status: Option<Status>,
    pub(crate) activity: Option<ActivityTypes>,
    pub(crate) allowed_mentions: Option<crate::AllowedMentions>,
    pub(crate) gateway_url: String,
}

impl Options {
    pub(crate) fn member_cache_flags(&self) -> MemberCacheFlags {
        self.member_cache_flags.unwrap_or_else(|| MemberCacheFlags::from_intents(&self.intents))
    }
    /// The presence to identify with, if one was chosen.
    pub(crate) fn presence(&self) -> Option<serde_json::Value> {
        if self.status.is_none() && self.activity.is_none() {
            return None;
        }
        Some(presence_payload(self.activity.as_ref(), self.status.unwrap_or(Status::Online)))
    }

    /// Finds options that contradict each other.
    pub(crate) fn verify(&self) -> Result<()> {
        if self.chunk_guilds_at_startup == Some(true) && !self.intents.members {
            return Err(Error::value("Intents.members must be enabled to chunk guilds at startup."));
        }
        self.member_cache_flags.map_or(Ok(()), |flags| flags.verify_intents(&self.intents))
    }

    #[allow(dead_code)]
    pub(crate) fn chunk_guilds(&self) -> bool {
        self.chunk_guilds_at_startup.unwrap_or(self.intents.members)
    }
}

/// A presence as the gateway wants it.
pub(crate) fn presence_payload(activity: Option<&ActivityTypes>, status: Status) -> serde_json::Value {
    // Discord only accepts "invisible" for looking offline.
    let status = if status == Status::Offline { Status::Invisible } else { status };
    let since = if status == Status::Idle { crate::utils::utcnow().timestamp_millis() } else { 0 };
    let activities: Vec<_> = activity.map(ActivityTypes::to_dict).into_iter().collect();
    serde_json::json!({ "since": since, "activities": activities, "status": status, "afk": false })
}

/// A guild in the cache.
#[derive(Clone)]
pub(crate) struct CachedGuild {
    pub(crate) data: Arc<GuildData>,
    pub(crate) store: Arc<RwLock<GuildStore>>,
}

/// Plain data only: nothing in here points back at the connection.
#[derive(Default)]
pub(crate) struct Cache {
    pub(crate) guilds: RwLock<IdMap<CachedGuild>>,
    /// Users are shared by all their memberships. Entries nobody uses any more are swept out.
    pub(crate) users: Mutex<UserTable>,
    /// The most recently used private channels, at most 128.
    pub(crate) private_channels: Mutex<VecDeque<PrivateChannelData>>,
    pub(crate) messages: Mutex<VecDeque<Arc<MessageData>>>,
}

#[derive(Default)]
pub(crate) struct UserTable {
    map: IdMap<Arc<UserData>>,
    sweep_at: usize,
}

impl UserTable {
    /// Returns the shared copy of a user, replacing it if the data changed.
    pub(crate) fn store(&mut self, data: Arc<UserData>) -> Arc<UserData> {
        if let Some(existing) = self.map.get(&data.id)
            && **existing == *data
        {
            return existing.clone();
        }
        if self.map.len() >= self.sweep_at.max(1024) {
            self.sweep();
        }
        self.map.insert(data.id, data.clone());
        data
    }

    pub(crate) fn get(&self, id: u64) -> Option<Arc<UserData>> {
        self.map.get(&id).cloned()
    }

    pub(crate) fn all(&self) -> Vec<Arc<UserData>> {
        self.map.values().cloned().collect()
    }

    /// Drops users that no member, channel or handle refers to.
    pub(crate) fn sweep(&mut self) {
        self.map.retain(|_, user| Arc::strong_count(user) > 1);
        self.map.shrink_to(self.map.len() * 2);
        self.sweep_at = self.map.len() * 2;
    }
}

#[derive(Clone, Debug)]
pub(crate) enum PrivateChannelData {
    DM(Arc<DMChannelData>),
    #[allow(dead_code)]
    Group(Arc<GroupChannelData>),
}

impl PrivateChannelData {
    pub(crate) fn id(&self) -> u64 {
        match self {
            Self::DM(c) => c.object.id,
            Self::Group(c) => c.object.id,
        }
    }
    pub(crate) fn with_state(&self, state: &State) -> Channel {
        match self {
            Self::DM(c) => Channel::DM(DMChannel { state: state.clone(), data: c.clone() }),
            Self::Group(c) => Channel::Group(GroupChannel { state: state.clone(), data: c.clone() }),
        }
    }
}

pub(crate) struct ConnectionState {
    pub(crate) http: HTTPClient,
    pub(crate) options: RwLock<Options>,
    pub(crate) cache: Cache,
    pub(crate) dispatcher: Dispatcher,
    pub(crate) shards: ShardManager,
    pub(crate) view_store: crate::ui::store::ViewStore,
    pub(crate) user: RwLock<Option<Arc<ClientUserData>>>,
    /// 0 until known.
    pub(crate) application_id: AtomicU64,
    pub(crate) application_flags: AtomicU64,
    /// What `application()` is made from. An `AppInfo` in here would point back at the state.
    pub(crate) application: RwLock<Option<Arc<str>>>,
    pub(crate) ready: watch::Sender<bool>,
    pub(crate) closed: watch::Sender<bool>,
    /// The `commands::Bot` built on this client, if there is one.
    pub(crate) bot: OnceLock<Arc<crate::ext::commands::bot::BotInner>>,
    pub(crate) setup_hook: RwLock<Option<events::Handler>>,
    pub(crate) data: RwLock<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>,
    ready_guilds: Mutex<Option<mpsc::UnboundedSender<Guild>>>,
}

impl std::fmt::Debug for ConnectionState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectionState").finish_non_exhaustive()
    }
}

impl ConnectionState {
    pub(crate) fn new(intents: Intents) -> State {
        Arc::new(Self {
            http: HTTPClient::new(HTTPOptions::default()),
            options: RwLock::new(Options {
                intents,
                max_messages: Some(1000),
                member_cache_flags: None,
                chunk_guilds_at_startup: None,
                heartbeat_timeout: Duration::from_secs(60),
                guild_ready_timeout: Duration::from_secs(2),
                enable_debug_events: false,
                enable_raw_presences: None,
                status: None,
                activity: None,
                allowed_mentions: None,
                gateway_url: "wss://gateway.discord.gg/".to_owned(),
            }),
            cache: Cache::default(),
            dispatcher: Dispatcher::default(),
            shards: ShardManager::default(),
            view_store: Default::default(),
            user: RwLock::new(None),
            application_id: AtomicU64::new(0),
            application_flags: AtomicU64::new(0),
            application: RwLock::default(),
            ready: watch::Sender::new(false),
            closed: watch::Sender::new(false),
            bot: OnceLock::new(),
            setup_hook: RwLock::new(None),
            data: RwLock::default(),
            ready_guilds: Mutex::new(None),
        })
    }

    pub(crate) fn allowed_mentions(&self) -> Option<crate::AllowedMentions> {
        self.options.read().allowed_mentions.clone()
    }

    pub(crate) fn client(self: &Arc<Self>) -> Client {
        Client { state: self.clone() }
    }

    pub(crate) fn dispatch<E: Event>(self: &Arc<Self>, args: E::Args) {
        self.dispatcher.dispatch::<E>(&self.client(), &args);
    }

    pub(crate) fn self_user(self: &Arc<Self>) -> Option<ClientUser> {
        let data = self.user.read().clone()?;
        Some(ClientUser { state: self.clone(), data })
    }

    pub(crate) fn guild(self: &Arc<Self>, cached: &CachedGuild) -> Guild {
        Guild { state: self.clone(), data: cached.data.clone(), store: cached.store.clone() }
    }

    pub(crate) fn guilds(self: &Arc<Self>) -> Vec<Guild> {
        self.cache.guilds.read().values().map(|cached| self.guild(cached)).collect()
    }

    pub(crate) fn get_guild(self: &Arc<Self>, id: u64) -> Option<Guild> {
        self.cache.guilds.read().get(&id).map(|cached| self.guild(cached))
    }

    pub(crate) fn get_user(self: &Arc<Self>, id: u64) -> Option<User> {
        self.cache.users.lock().get(id).map(|data| User::new(self, data))
    }

    pub(crate) fn get_channel(self: &Arc<Self>, id: u64) -> Option<Channel> {
        for guild in self.cache.guilds.read().values() {
            let store = guild.store.read();
            if let Some(channel) = store.channels.get(&id) {
                return Some(channel.with_guild(&self.guild(guild)).into());
            }
            if let Some(thread) = store.threads.get(&id) {
                return Some(Channel::Thread(crate::Thread {
                    guild: self.guild(guild),
                    data: thread.clone(),
                }));
            }
        }
        self.get_private_channel(id)
    }

    pub(crate) fn get_private_channel(self: &Arc<Self>, id: u64) -> Option<Channel> {
        let mut channels = self.cache.private_channels.lock();
        let index = channels.iter().position(|c| c.id() == id)?;
        let channel = channels.remove(index)?;
        channels.push_back(channel.clone());
        Some(channel.with_state(self))
    }

    pub(crate) fn add_private_channel(&self, channel: PrivateChannelData) {
        let mut channels = self.cache.private_channels.lock();
        channels.retain(|c| c.id() != channel.id());
        channels.push_back(channel);
        if channels.len() > 128 {
            channels.pop_front();
        }
    }

    /// Finds the channel a message belongs to, making do with a partial one if it is not cached.
    pub(crate) fn messageable(
        self: &Arc<Self>,
        channel_id: u64,
        guild_id: Option<u64>,
    ) -> MessageableChannel {
        let object = Object::new(channel_id);
        let found = match guild_id {
            Some(guild_id) => self.get_guild(guild_id).and_then(|guild| {
                let store = guild.store.read();
                if let Some(channel) = store.channels.get(&channel_id) {
                    return Some(channel.with_guild(&guild).into());
                }
                let data = store.threads.get(&channel_id)?.clone();
                Some(Channel::Thread(crate::Thread { guild: guild.clone(), data }))
            }),
            None => self.get_private_channel(channel_id),
        };
        if let Some(Ok(channel)) = found.map(MessageableChannel::try_from) {
            return channel;
        }
        match guild_id {
            Some(_) => PartialMessageable { state: self.clone(), object, guild_id, type_: None }.into(),
            None => DMChannel {
                state: self.clone(),
                data: Arc::new(DMChannelData { object, recipients: Vec::new() }),
            }
            .into(),
        }
    }

    /// The direct message channel with a user, if it is in the cache.
    pub(crate) fn dm_channel(self: &Arc<Self>, user_id: u64) -> Option<DMChannel> {
        self.cache.private_channels.lock().iter().find_map(|channel| match channel {
            PrivateChannelData::DM(dm) if dm.recipients.first().is_some_and(|r| r.id == user_id) => {
                Some(DMChannel { state: self.clone(), data: dm.clone() })
            }
            _ => None,
        })
    }

    /// Returns the direct message channel with a user, creating it if needed.
    pub(crate) async fn open_dm(self: &Arc<Self>, user_id: u64) -> Result<DMChannel> {
        if let Some(channel) = self.dm_channel(user_id) {
            return Ok(channel);
        }
        let body = serde_json::json!({ "recipient_id": user_id.to_string() });
        let payload: ChannelPayload =
            self.http.request(route!(POST "/users/@me/channels").body(body)).await?;
        let recipients = payload.recipients.into_iter().map(|user| self.store_user(user)).collect();
        let data = Arc::new(DMChannelData { object: Object::new(payload.id), recipients });
        self.add_private_channel(PrivateChannelData::DM(data.clone()));
        Ok(DMChannel { state: self.clone(), data })
    }

    pub(crate) fn store_user(&self, user: UserData) -> Arc<UserData> {
        self.intern_user(Arc::new(user))
    }

    /// Puts a user into the cache and returns the cached copy, so that equal users share their memory.
    pub(crate) fn intern_user(&self, user: Arc<UserData>) -> Arc<UserData> {
        // Without the members intent there would be no way to notice changes, so discord.py does not
        // cache users either.
        let options = self.options.read();
        if !options.intents.members || !options.member_cache_flags().any() {
            return user;
        }
        drop(options);
        self.cache.users.lock().store(user)
    }

    pub(crate) fn add_message(&self, message: Arc<MessageData>) {
        let Some(max) = self.options.read().max_messages else { return };
        let mut messages = self.cache.messages.lock();
        while messages.len() >= max {
            messages.pop_front();
        }
        messages.push_back(message);
    }

    /// Returns a cached message.
    pub(crate) fn get_message(self: &Arc<Self>, id: u64) -> Option<Message> {
        self.find_message(|message| message.id == id)
    }

    /// Returns the newest cached message for which `check` is true.
    pub(crate) fn find_message(self: &Arc<Self>, check: impl Fn(&MessageData) -> bool) -> Option<Message> {
        let data = self.cache.messages.lock().iter().rev().find(|message| check(message)).cloned()?;
        Some(Message::resolve(self, data))
    }

    /// Changes a cached message in place. Handles that already exist keep the old state.
    pub(crate) fn change_message(self: &Arc<Self>, id: u64, change: impl FnOnce(&mut MessageData)) {
        let mut messages = self.cache.messages.lock();
        if let Some(message) = messages.iter_mut().rev().find(|message| message.id == id) {
            change(Arc::make_mut(message));
        }
    }

    pub(crate) fn clear(&self) {
        *self.user.write() = None;
        self.cache.guilds.write().clear();
        *self.cache.users.lock() = UserTable::default();
        self.cache.private_channels.lock().clear();
        self.cache.messages.lock().clear();
    }

    // Gateway events.

    /// Applies one event. `raw` is the `d` part of the payload and is not kept.
    pub(crate) fn parse_event(self: &Arc<Self>, _shard: &Arc<Shard>, name: &str, raw: &str) {
        let result = match name {
            "READY" => self.parse_ready(raw),
            "RESUMED" => {
                self.dispatch::<events::Resumed>(());
                Ok(())
            }
            "GUILD_CREATE" => self.parse_guild_create(raw),
            "MESSAGE_CREATE" => self.parse_message_create(raw),
            "INTERACTION_CREATE" => {
                self.parse_interaction_create(raw);
                Ok(())
            }
            _ => {
                log::debug!("Unknown event {name}.");
                Ok(())
            }
        };
        if let Err(error) = result {
            log::error!("Could not process a {name} event: {error}");
        }
    }

    fn parse_ready(self: &Arc<Self>, raw: &str) -> serde_json::Result<()> {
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
        }

        let ready: Ready<'_> = serde_json::from_str(raw)?;
        self.clear();
        let user = ClientUserData::from_json(ready.user.get())?;
        *self.user.write() = Some(Arc::new(user));
        if let Some(application) = ready.application {
            let _ =
                self.application_id.compare_exchange(0, application.id, Ordering::Relaxed, Ordering::Relaxed);
        }
        {
            let mut guilds = self.cache.guilds.write();
            for guild in ready.guilds {
                let data = GuildData { id: guild.id, unavailable: true, ..GuildData::default() };
                guilds.insert(guild.id, CachedGuild { data: Arc::new(data), store: Arc::default() });
            }
        }
        self.dispatch::<events::Connect>(());

        let (tx, rx) = mpsc::unbounded_channel();
        // Replacing the sender ends a ready task left over from an earlier session.
        *self.ready_guilds.lock() = Some(tx);
        let state = self.clone();
        tokio::spawn(async move { state.delay_ready(rx).await });
        Ok(())
    }

    /// Waits until guilds stop arriving, then announces that the bot is ready.
    async fn delay_ready(self: Arc<Self>, mut guilds: mpsc::UnboundedReceiver<Guild>) {
        let timeout = self.options.read().guild_ready_timeout;
        loop {
            match tokio::time::timeout(timeout, guilds.recv()).await {
                Ok(Some(guild)) => self.announce_guild(guild),
                // Another READY took over.
                Ok(None) => return,
                Err(_) => break,
            }
        }
        *self.ready_guilds.lock() = None;
        self.ready.send_replace(true);
        self.dispatch::<events::Ready>(());
    }

    fn announce_guild(self: &Arc<Self>, guild: Guild) {
        self.dispatch::<events::GuildAvailable>(guild);
    }

    fn parse_guild_create(self: &Arc<Self>, raw: &str) -> serde_json::Result<()> {
        #[derive(Deserialize)]
        struct Unavailable {
            unavailable: Option<bool>,
        }
        if serde_json::from_str::<Unavailable>(raw)?.unavailable == Some(true) {
            return Ok(());
        }
        let data: GuildData = serde_json::from_str(raw)?;
        let was_known = self.cache.guilds.read().contains_key(&data.id);
        let store = self.guild_store(&data, raw)?;
        let cached = CachedGuild { data: Arc::new(data), store: Arc::new(RwLock::new(store)) };
        let guild = self.guild(&cached);
        self.cache.guilds.write().insert(guild.id, cached);

        let waiting = self.ready_guilds.lock();
        match &*waiting {
            Some(ready) => drop(ready.send(guild)),
            None if was_known => self.announce_guild(guild),
            None => self.dispatch::<events::GuildJoin>(guild),
        }
        Ok(())
    }

    /// Reads any channel object. The guild it is in does not have to be cached.
    pub(crate) fn channel_from_json(self: &Arc<Self>, raw: &str) -> Result<Channel> {
        let payload: ChannelPayload = serde_json::from_str(raw)?;
        let recipients = |users: Vec<UserData>| users.into_iter().map(|user| self.store_user(user)).collect();
        let object = Object::new(payload.id);
        let guild = || {
            let id = payload.guild_id.unwrap_or_default();
            self.get_guild(id).unwrap_or_else(|| Guild::uncached(self, id))
        };
        Ok(match payload.kind {
            ChannelType::Private => {
                let data = DMChannelData { object, recipients: recipients(payload.recipients) };
                Channel::DM(DMChannel { state: self.clone(), data: Arc::new(data) })
            }
            ChannelType::Group => {
                let data = GroupChannelData {
                    object,
                    name: payload.name,
                    owner_id: payload.owner_id,
                    icon: payload.icon,
                    recipients: recipients(payload.recipients),
                };
                Channel::Group(GroupChannel { state: self.clone(), data: Arc::new(data) })
            }
            ChannelType::NewsThread | ChannelType::PublicThread | ChannelType::PrivateThread => {
                let data = Arc::new(ThreadData::from_json(raw)?);
                Channel::Thread(Thread { guild: guild(), data })
            }
            _ => crate::channel_requests::guild_channel(&guild(), payload)?.into(),
        })
    }

    pub(crate) fn self_id(&self) -> Option<u64> {
        self.user.read().as_ref().map(|user| user.id)
    }

    /// Builds the inside of a guild from a full guild object.
    pub(crate) fn guild_store(&self, guild: &GuildData, raw: &str) -> serde_json::Result<GuildStore> {
        #[derive(Deserialize)]
        #[serde(default)]
        #[derive(Default)]
        struct Contents {
            #[serde(deserialize_with = "internal::lenient")]
            channels: Vec<ChannelPayload>,
            #[serde(deserialize_with = "raw_list")]
            threads: Vec<String>,
            #[serde(deserialize_with = "internal::lenient")]
            roles: Vec<RoleData>,
            #[serde(deserialize_with = "internal::lenient")]
            members: Vec<MemberPayload>,
            #[serde(deserialize_with = "internal::lenient")]
            emojis: Vec<crate::EmojiData>,
            #[serde(deserialize_with = "internal::lenient")]
            stickers: Vec<crate::GuildStickerData>,
            #[serde(deserialize_with = "internal::lenient")]
            guild_scheduled_events: Vec<crate::ScheduledEventData>,
            #[serde(deserialize_with = "internal::lenient")]
            stage_instances: Vec<crate::StageInstanceData>,
            #[serde(deserialize_with = "internal::lenient")]
            soundboard_sounds: Vec<crate::SoundboardSoundData>,
            #[serde(deserialize_with = "internal::lenient")]
            presences: Vec<PresencePayload>,
            #[serde(deserialize_with = "internal::lenient")]
            voice_states: Vec<crate::member::VoiceStateData>,
            member_count: Option<u32>,
            large: Option<bool>,
        }
        fn raw_list<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Vec<String>, D::Error> {
            let raw = Option::<Vec<&'de RawValue>>::deserialize(d)?.unwrap_or_default();
            Ok(raw.into_iter().map(|r| r.get().to_owned()).collect())
        }

        let contents: Contents = serde_json::from_str(raw)?;
        let mut store = GuildStore {
            member_count: contents.member_count,
            large: contents.large,
            ..GuildStore::default()
        };
        for channel in contents.channels {
            let id = channel.id;
            if let Some(channel) = GuildChannelKind::from_payload(channel) {
                store.channels.insert(id, channel);
            }
        }
        for thread in contents.threads {
            match ThreadData::from_json(&thread) {
                Ok(thread) => drop(store.threads.insert(thread.object.id, Arc::new(thread))),
                Err(error) => log::warn!("Skipping a malformed thread in guild {}: {error}", guild.id),
            }
        }
        store.roles = contents.roles.into_iter().map(|role| (role.id, Arc::new(role))).collect();
        for mut emoji in contents.emojis {
            emoji.guild_id = guild.id;
            store.emojis.insert(emoji.id, Arc::new(emoji));
        }
        store.stickers = contents.stickers.into_iter().map(|s| (s.id, Arc::new(s))).collect();
        store.scheduled_events =
            contents.guild_scheduled_events.into_iter().map(|e| (e.id, Arc::new(e))).collect();
        store.stage_instances = contents.stage_instances.into_iter().map(|s| (s.id, Arc::new(s))).collect();
        store.soundboard_sounds =
            contents.soundboard_sounds.into_iter().map(|s| (s.id, Arc::new(s))).collect();
        // Without a channel, the user is not connected.
        store.voice_states = contents
            .voice_states
            .into_iter()
            .filter(|voice| voice.channel_id.is_some())
            .map(|voice| (voice.user_id, Arc::new(voice)))
            .collect();
        let mut presences: IdMap<_> =
            contents.presences.into_iter().map(|p| (p.user.id, p.into_presence())).collect();
        let cache_flags = self.options.read().member_cache_flags();
        let self_id = self.self_id();
        for mut member in contents.members {
            let Some(user) = member.user.take() else { continue };
            if cache_flags.joined || Some(user.id) == self_id {
                let mut data = member.into_data(self.store_user(user));
                data.presence = presences.remove(&data.id).flatten();
                store.members.insert(data.id, Arc::new(data));
            }
        }
        Ok(store)
    }

    fn parse_interaction_create(self: &Arc<Self>, raw: &str) {
        let interaction = match Interaction::from_json(self, raw) {
            Ok(interaction) => interaction,
            Err(error) => return log::error!("Could not process an interaction: {error}"),
        };
        if interaction.type_ == InteractionType::Component
            && let Some(data) = &interaction.data
            && let (Some(kind), Some(custom_id)) = (data.component_type, &data.custom_id)
        {
            self.view_store.dispatch(kind, custom_id, &interaction);
        }
        self.dispatch::<events::Interaction>(interaction);
    }

    fn parse_message_create(self: &Arc<Self>, raw: &str) -> serde_json::Result<()> {
        let data: MessageData = serde_json::from_str(raw)?;
        let message = Message::resolve(self, Arc::new(data));
        let data = message.data.clone();
        if let Some(guild) = &message.guild {
            let store = guild.store.read();
            let last = store.channels.get(&data.channel_id).and_then(GuildChannelKind::last_message_id);
            let last = last.or_else(|| store.threads.get(&data.channel_id).map(|t| &t.last_message_id));
            if let Some(last) = last {
                last.set(Some(data.id));
            }
        }
        if data.type_ == MessageType::PollResult
            && let Some(poll_message) = data.reference.as_ref().and_then(|reference| reference.message_id)
        {
            self.change_message(poll_message, |message| {
                if let Some(poll) = &mut message.extras_mut().poll {
                    Arc::make_mut(poll).update_from_result(&data);
                }
            });
        }
        self.dispatch::<events::Message>(message);
        self.add_message(data);
        Ok(())
    }
}

/// Parses JSON text, for payloads that are read in several passes.
#[allow(dead_code)]
pub(crate) fn from_json<T: DeserializeOwned>(raw: &str) -> Result<T> {
    serde_json::from_str(raw).map_err(|e| crate::Error::InvalidData(e.to_string()))
}
