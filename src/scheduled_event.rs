//! Scheduled events of a guild.

use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Deserializer};

use crate::abc::Snowflake;
use crate::asset::{Asset, AssetHash};
use crate::channel::*;
use crate::enums::{EntityType, EventStatus, PrivacyLevel};
use crate::errors::{Error, Result};
use crate::internal::{self, JsonMap};
use crate::state::State;
use crate::user::{User, UserData};
use crate::utils::{AsyncIterator, DateTime, image_to_base64_data, time_snowflake, utcnow};
use crate::{Guild, Object};

/// What is stored about a scheduled event. Reach it through [`ScheduledEvent`], which dereferences
/// to it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct ScheduledEventData {
    /// The event's unique ID.
    #[serde(deserialize_with = "internal::id")]
    pub id: u64,
    /// The ID of the guild the event is in.
    #[serde(deserialize_with = "internal::id")]
    pub guild_id: u64,
    /// The name of the event.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub name: String,
    /// The description of the event.
    #[serde(default)]
    pub description: Option<String>,
    /// Where the event takes place.
    #[serde(default)]
    pub entity_type: EntityType,
    /// The ID of what the event is for, such as a stage instance.
    #[serde(default, deserialize_with = "internal::opt_id")]
    pub entity_id: Option<u64>,
    /// The ID of the channel the event takes place in. `None` for external events.
    #[serde(default, deserialize_with = "internal::opt_id")]
    pub channel_id: Option<u64>,
    /// When the event starts.
    #[serde(rename = "scheduled_start_time")]
    pub start_time: DateTime,
    /// When the event ends. Only external events always have this.
    #[serde(rename = "scheduled_end_time", default)]
    pub end_time: Option<DateTime>,
    /// Who can see the event.
    #[serde(default)]
    pub privacy_level: PrivacyLevel,
    /// Whether the event is scheduled, active, completed or cancelled.
    #[serde(default)]
    pub status: EventStatus,
    /// How many users are interested in the event. 0 if Discord did not say, which includes events
    /// from the gateway.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub user_count: u32,
    /// The ID of the user who created the event. `None` for events from before October 2021.
    #[serde(default, deserialize_with = "internal::opt_id")]
    pub creator_id: Option<u64>,
    /// The location of an external event.
    #[serde(rename = "entity_metadata", default, deserialize_with = "location")]
    pub location: Option<String>,
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    creator: Option<Arc<UserData>>,
    #[serde(default)]
    image: Option<AssetHash>,
}

fn location<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Option<String>, D::Error> {
    #[derive(Deserialize)]
    struct Metadata {
        #[serde(default)]
        location: Option<String>,
    }
    Ok(Option::<Metadata>::deserialize(d)?.and_then(|metadata| metadata.location))
}

impl ScheduledEventData {
    /// Shares the creator with the user cache.
    pub(crate) fn cached(mut self, state: &crate::state::ConnectionState) -> Arc<Self> {
        self.creator = self.creator.map(|user| state.store_user(Arc::unwrap_or_clone(user)));
        Arc::new(self)
    }
}

/// A scheduled event in a [`Guild`].
///
/// Needs the `guild_scheduled_events` intent to be in the cache.
#[derive(Clone)]
pub struct ScheduledEvent {
    /// The user who created the event, if known.
    pub creator: Option<User>,
    state: State,
    data: Arc<ScheduledEventData>,
}
handle!(ScheduledEvent => ScheduledEventData);

impl ScheduledEvent {
    pub(crate) fn new(state: &State, data: Arc<ScheduledEventData>) -> Self {
        let creator = match &data.creator {
            Some(user) => Some(User::new(state, user.clone())),
            None => data.creator_id.and_then(|id| state.get_user(id)),
        };
        Self { creator, state: state.clone(), data }
    }

    /// Builds an event from data that is not cached yet.
    pub(crate) fn store(state: &State, data: ScheduledEventData) -> Self {
        Self::new(state, data.cached(state))
    }

    /// The cover image of the event, if it has one.
    pub fn cover_image(&self) -> Option<Asset> {
        let hash = self.image.as_ref()?;
        let path = format!("/guild-events/{}/{hash}.png?size=1024", self.id);
        Some(Asset::new(&self.state.http, path, hash.to_string(), false))
    }

    /// The guild the event is in. `None` if the bot is not in it, which can happen for the event
    /// of an [`Invite`](crate::Invite).
    pub fn guild(&self) -> Option<Guild> {
        self.state.get_guild(self.guild_id)
    }

    /// The voice or stage channel the event takes place in. `None` for external events.
    pub fn channel(&self) -> Option<GuildChannel> {
        self.guild()?.get_channel(self.channel_id?)
    }

    /// A link to the event.
    pub fn url(&self) -> String {
        format!("https://discord.com/events/{}/{}", self.guild_id, self.id)
    }

    fn modify_status(&self, status: EventStatus) -> ModifyScheduledEventStatus {
        ModifyScheduledEventStatus::new(self.clone(), status)
    }

    /// Starts the event. Fails with `Error::ValueError` if it has already started or ended.
    ///
    /// The same as `event.edit().status(EventStatus::Active)`.
    pub fn start(&self) -> ModifyScheduledEventStatus {
        self.modify_status(EventStatus::Active)
    }

    /// Ends the event. Fails with `Error::ValueError` if it is not active.
    ///
    /// The same as `event.edit().status(EventStatus::Completed)`.
    pub fn end(&self) -> ModifyScheduledEventStatus {
        self.modify_status(EventStatus::Completed)
    }

    /// Cancels the event. Fails with `Error::ValueError` if it has already started or ended.
    ///
    /// The same as `event.edit().status(EventStatus::Cancelled)`.
    pub fn cancel(&self) -> ModifyScheduledEventStatus {
        self.modify_status(EventStatus::Cancelled)
    }

    /// Edits the event, and returns the new version.
    ///
    /// Needs the `manage_events` permission. Fails with `Error::TypeError` if the arguments do not
    /// fit the type of the event: external events have a location and an end time, others a channel.
    pub fn edit(&self) -> EditScheduledEvent {
        EditScheduledEvent::new(self.clone())
    }

    /// Deletes the event.
    ///
    /// Needs the `manage_events` permission.
    pub fn delete(&self) -> DeleteScheduledEvent {
        DeleteScheduledEvent::new(self.clone())
    }

    /// Fetches the users who are interested in the event, by ascending ID.
    ///
    /// ```no_run
    /// # async fn f(event: discord::ScheduledEvent) -> discord::Result<()> {
    /// let mut users = event.users().stream();
    /// while let Some(user) = users.next().await {
    ///     println!("{} is interested", user?);
    /// }
    /// # Ok(()) }
    /// ```
    pub fn users(&self) -> ScheduledEventUsers {
        ScheduledEventUsers::new(self.clone(), None, None)
    }

    async fn send_edit(self, body: JsonMap, reason: Option<String>) -> Result<Self> {
        let route = route!(PATCH "/guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}",
            guild_id = self.guild_id, guild_scheduled_event_id = self.id);
        let data = self.state.http.request(route.body(body).reason(reason)).await?;
        Ok(Self::store(&self.state, data))
    }

    // What the gateway events do. Each returns what to dispatch, or `None` to discard the event.

    /// GUILD_SCHEDULED_EVENT_CREATE.
    pub(crate) fn gateway_create(state: &State, raw: &str) -> serde_json::Result<Option<Self>> {
        let Some(guild) = event_guild(state, "SCHEDULED_EVENT_CREATE", raw)? else { return Ok(None) };
        let data = serde_json::from_str::<ScheduledEventData>(raw)?.cached(state);
        guild.store.write().scheduled_events.insert(data.id, data.clone());
        Ok(Some(Self::new(state, data)))
    }

    /// GUILD_SCHEDULED_EVENT_UPDATE. Returns the event before and after.
    pub(crate) fn gateway_update(state: &State, raw: &str) -> serde_json::Result<Option<(Self, Self)>> {
        let Some(guild) = event_guild(state, "SCHEDULED_EVENT_UPDATE", raw)? else { return Ok(None) };
        let data = serde_json::from_str::<ScheduledEventData>(raw)?.cached(state);
        let old = {
            let mut store = guild.store.write();
            store.scheduled_events.get_mut(&data.id).map(|slot| std::mem::replace(slot, data.clone()))
        };
        let Some(old) = old else {
            log::debug!(
                "SCHEDULED_EVENT_UPDATE referencing unknown scheduled event ID: {}. Discarding.",
                data.id
            );
            return Ok(None);
        };
        Ok(Some((Self::new(state, old), Self::new(state, data))))
    }

    /// GUILD_SCHEDULED_EVENT_DELETE.
    pub(crate) fn gateway_delete(state: &State, raw: &str) -> serde_json::Result<Option<Self>> {
        let Some(guild) = event_guild(state, "SCHEDULED_EVENT_DELETE", raw)? else { return Ok(None) };
        let data: ScheduledEventData = serde_json::from_str(raw)?;
        let old = guild.store.write().scheduled_events.remove(&data.id);
        Ok(Some(Self::new(state, old.unwrap_or_else(|| data.cached(state)))))
    }

    /// GUILD_SCHEDULED_EVENT_USER_ADD and GUILD_SCHEDULED_EVENT_USER_REMOVE, given as `name`.
    pub(crate) fn gateway_user(
        state: &State,
        name: &str,
        raw: &str,
    ) -> serde_json::Result<Option<(Self, User)>> {
        #[derive(Deserialize)]
        struct Payload {
            #[serde(deserialize_with = "internal::id")]
            guild_scheduled_event_id: u64,
            #[serde(deserialize_with = "internal::id")]
            user_id: u64,
        }
        let name = name.trim_start_matches("GUILD_");
        let Some(guild) = event_guild(state, name, raw)? else { return Ok(None) };
        let Payload { guild_scheduled_event_id: id, user_id } = serde_json::from_str(raw)?;
        let Some(event) = guild.get_scheduled_event(id) else {
            log::debug!("{name} referencing unknown scheduled event ID: {id}. Discarding.");
            return Ok(None);
        };
        let Some(user) = state.get_user(user_id) else {
            log::debug!("{name} referencing unknown user ID: {user_id}. Discarding.");
            return Ok(None);
        };
        Ok(Some((event, user)))
    }
}

impl fmt::Debug for ScheduledEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<GuildScheduledEvent id={} name={:?} guild_id={} creator={:?}>",
            self.id, self.name, self.guild_id, self.creator
        )
    }
}

/// The cached guild that a gateway event is about. Logs a message if there is none.
pub(crate) fn event_guild(state: &State, event: &str, raw: &str) -> serde_json::Result<Option<Guild>> {
    #[derive(Deserialize)]
    struct Payload {
        #[serde(deserialize_with = "internal::id")]
        guild_id: u64,
    }
    let Payload { guild_id } = serde_json::from_str(raw)?;
    let guild = state.get_guild(guild_id);
    if guild.is_none() {
        log::debug!("{event} referencing unknown guild ID: {guild_id}. Discarding.");
    }
    Ok(guild)
}

/// A channel for a scheduled event: a [`VoiceChannel`], a [`StageChannel`], or just an ID.
///
/// Nobody has to name this type: `channel(..)` accepts all of these. The type of the event follows
/// from the type of the channel. For a plain ID, set `entity_type` too.
#[derive(Clone, Copy, Debug)]
pub struct ScheduledEventChannel {
    id: u64,
    /// `None` if the type is not known, an error with the name of the type if it does not fit.
    entity_type: Option<std::result::Result<EntityType, &'static str>>,
}

macro_rules! event_channels {
    ($($name:ident: $entity_type:expr),* $(,)?) => { $(
        impl From<&$name> for ScheduledEventChannel {
            fn from(channel: &$name) -> Self { Self { id: channel.id, entity_type: $entity_type } }
        }
        impl From<$name> for ScheduledEventChannel {
            fn from(channel: $name) -> Self { Self::from(&channel) }
        }
    )* };
}
event_channels! {
    Object: None,
    VoiceChannel: Some(Ok(EntityType::Voice)),
    StageChannel: Some(Ok(EntityType::StageInstance)),
    TextChannel: Some(Err("TextChannel")),
    CategoryChannel: Some(Err("CategoryChannel")),
    ForumChannel: Some(Err("ForumChannel")),
}
impl From<u64> for ScheduledEventChannel {
    fn from(id: u64) -> Self {
        Self { id, entity_type: None }
    }
}
impl From<&GuildChannel> for ScheduledEventChannel {
    fn from(channel: &GuildChannel) -> Self {
        match channel {
            GuildChannel::Text(c) => c.into(),
            GuildChannel::Voice(c) => c.into(),
            GuildChannel::Stage(c) => c.into(),
            GuildChannel::Category(c) => c.into(),
            GuildChannel::Forum(c) => c.into(),
        }
    }
}
impl From<GuildChannel> for ScheduledEventChannel {
    fn from(channel: GuildChannel) -> Self {
        Self::from(&channel)
    }
}

/// Works out the type of an event from its other arguments. `None` if they do not tell.
fn resolve_entity_type(
    entity_type: Option<EntityType>,
    channel: Option<ScheduledEventChannel>,
    location: Option<&String>,
) -> Result<Option<EntityType>> {
    if entity_type.is_some() {
        return Ok(entity_type);
    }
    match channel.map(|channel| channel.entity_type) {
        Some(Some(Ok(entity_type))) => Ok(Some(entity_type)),
        Some(Some(Err(name))) => Err(Error::type_(format!(
            "invalid GuildChannel type passed, must be VoiceChannel or StageChannel not {name}"
        ))),
        Some(None) => Ok(None),
        None => Ok(location.map(|_| EntityType::External)),
    }
}

fn has_channel(entity_type: EntityType) -> bool {
    matches!(entity_type, EntityType::StageInstance | EntityType::Voice)
}

builder! {
    /// The request made by [`Guild::create_scheduled_event`].
    pub struct CreateScheduledEvent => ScheduledEvent {
        [guild: Guild, name: String, start_time: DateTime]
        /// Where the event takes place. Only needed if `channel` is a plain ID.
        entity_type: [set] EntityType,
        /// Who can see the event. Discord requires this; `PrivacyLevel::GuildOnly` is the only choice.
        privacy_level: [set] PrivacyLevel,
        /// The voice or stage channel. Needed unless the event is external.
        channel: [into] ScheduledEventChannel,
        /// Where an external event takes place. Needed for those.
        location: [into] String,
        /// When the event ends. Needed for external events.
        end_time: [set] DateTime,
        /// The description of the event.
        description: [into] String,
        /// The cover image: the content of a PNG, JPEG, GIF or WebP file.
        image: [into] Vec<u8>,
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl CreateScheduledEvent {
    fn body(&self) -> Result<JsonMap> {
        let mut body = JsonMap::new();
        let entity_type = resolve_entity_type(self.entity_type, self.channel, self.location.as_ref())?;
        body.put("name", &self.name)
            .put("scheduled_start_time", self.start_time)
            .opt("entity_type", &entity_type)
            .opt("privacy_level", &self.privacy_level)
            .opt("description", &self.description);
        if let Some(image) = &self.image {
            body.put("image", image_to_base64_data(image)?);
        }
        if entity_type.is_some_and(has_channel) {
            let Some(channel) = self.channel else {
                return Err(Error::type_("channel must be set when entity_type is voice or stage_instance"));
            };
            if self.location.is_some() {
                return Err(Error::type_(
                    "location cannot be set when entity_type is voice or stage_instance",
                ));
            }
            body.put("channel_id", channel.id.to_string());
        } else {
            if self.channel.is_some() {
                return Err(Error::type_("channel cannot be set when entity_type is external"));
            }
            let Some(location) = &self.location else {
                return Err(Error::type_("location must be set when entity_type is external"));
            };
            if self.end_time.is_none() {
                return Err(Error::type_("end_time must be set when entity_type is external"));
            }
            body.put("entity_metadata", serde_json::json!({ "location": location }));
        }
        body.opt("scheduled_end_time", &self.end_time);
        Ok(body)
    }

    async fn run(self) -> Result<ScheduledEvent> {
        let body = self.body()?;
        let route = route!(POST "/guilds/{guild_id}/scheduled-events", guild_id = self.guild.id);
        let data = self.guild.state.http.request(route.body(body).reason(self.reason)).await?;
        Ok(ScheduledEvent::store(&self.guild.state, data))
    }
}

builder! {
    /// The request made by [`ScheduledEvent::edit`].
    pub struct EditScheduledEvent => ScheduledEvent {
        [event: ScheduledEvent]
        /// The new name.
        name: [into] String,
        /// The new description.
        description: [into] String,
        /// The channel to move the event to. The type of the event follows from it.
        channel: [into] ScheduledEventChannel,
        /// When the event starts.
        start_time: [set] DateTime,
        /// When the event ends. `None` removes the time, which external events cannot do without.
        end_time: [nullable] DateTime,
        /// Who can see the event.
        privacy_level: [set] PrivacyLevel,
        /// The new type of the event. Only needed if `channel` is a plain ID.
        entity_type: [set] EntityType,
        /// The new status.
        status: [set] EventStatus,
        /// The new cover image: the content of a PNG, JPEG, GIF or WebP file. `None` removes it.
        image: [nullable] Vec<u8>,
        /// The new location. This makes the event external.
        location: [into] String,
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl EditScheduledEvent {
    fn body(&self) -> Result<JsonMap> {
        let mut body = JsonMap::new();
        body.opt("name", &self.name)
            .opt("scheduled_start_time", &self.start_time)
            .opt("description", &self.description)
            .opt("privacy_level", &self.privacy_level)
            .opt("status", &self.status);
        if let Some(image) = &self.image {
            body.put("image", image.as_deref().map(image_to_base64_data).transpose()?);
        }
        let given = resolve_entity_type(self.entity_type, self.channel, self.location.as_ref())?;
        body.opt("entity_type", &given);
        let entity_type = given.unwrap_or(self.event.entity_type);
        let changed = entity_type != self.event.entity_type;

        if has_channel(entity_type) {
            match self.channel {
                Some(channel) => {
                    body.put("channel_id", channel.id.to_string());
                }
                None if changed => {
                    return Err(Error::type_(
                        "channel must be set when entity_type is voice or stage_instance",
                    ));
                }
                None => {}
            }
            if self.location.is_some() {
                return Err(Error::type_(
                    "location cannot be set when entity_type is voice or stage_instance",
                ));
            }
            body.put("entity_metadata", ());
        } else {
            if self.channel.is_some() {
                return Err(Error::type_("channel cannot be set when entity_type is external"));
            }
            body.put("channel_id", ());
            match &self.location {
                Some(location) => {
                    body.put("entity_metadata", serde_json::json!({ "location": location }));
                }
                None if changed => {
                    return Err(Error::type_("location must be set when entity_type is external"));
                }
                None => {}
            }
            if self.event.end_time.is_none() && self.end_time.flatten().is_none() {
                return Err(Error::type_("end_time must be set when entity_type is external"));
            }
        }
        body.opt("scheduled_end_time", &self.end_time);
        Ok(body)
    }

    async fn run(self) -> Result<ScheduledEvent> {
        let body = self.body()?;
        self.event.send_edit(body, self.reason).await
    }
}

builder! {
    /// The request made by [`ScheduledEvent::start`], [`ScheduledEvent::end`] and
    /// [`ScheduledEvent::cancel`].
    pub struct ModifyScheduledEventStatus => ScheduledEvent {
        [event: ScheduledEvent, status: EventStatus]
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl ModifyScheduledEventStatus {
    async fn run(self) -> Result<ScheduledEvent> {
        let (needed, message) = match self.status {
            EventStatus::Completed => (EventStatus::Active, "This scheduled event is not active."),
            _ => (EventStatus::Scheduled, "This scheduled event is already running."),
        };
        if self.event.status != needed {
            return Err(Error::value(message));
        }
        let mut body = JsonMap::new();
        body.put("status", self.status);
        self.event.send_edit(body, self.reason).await
    }
}

builder! {
    /// The request made by [`ScheduledEvent::delete`].
    pub struct DeleteScheduledEvent => () {
        [event: ScheduledEvent]
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl DeleteScheduledEvent {
    async fn run(self) -> Result<()> {
        let route = route!(DELETE "/guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}",
            guild_id = self.event.guild_id, guild_scheduled_event_id = self.event.id);
        self.event.state.http.execute(route.reason(self.reason)).await
    }
}

builder! {
    /// The request made by [`ScheduledEvent::users`].
    pub struct ScheduledEventUsers => stream User {
        [event: ScheduledEvent, before: Option<u64>, after: Option<u64>]
        /// How many users to fetch. By default, and with `None`, all of them.
        limit: [nullable] usize,
        /// Whether to start with the lowest ID. On by default, except when only `before` is set.
        oldest_first: [set] bool,
    }
}

impl ScheduledEventUsers {
    /// Only users with a lower ID.
    pub fn before(mut self, before: impl Snowflake) -> Self {
        self.before = Some(before.id());
        self
    }

    /// Only users with a higher ID.
    pub fn after(mut self, after: impl Snowflake) -> Self {
        self.after = Some(after.id());
        self
    }

    /// Fetches the users one page of 100 at a time.
    pub fn stream(self) -> AsyncIterator<User> {
        #[derive(Deserialize)]
        struct EventUser {
            user: UserData,
        }
        let Self { event, before, after, limit, oldest_first } = self;
        let limit = limit.flatten().or(Some(event.user_count as usize).filter(|count| *count > 0));
        let ascending = oldest_first.unwrap_or(after.is_some() || before.is_none());
        // Discord returns every page in ascending order and only looks at one of the two bounds, so
        // going down needs a starting point, and the other bound is applied here.
        let start =
            if ascending { after } else { Some(before.unwrap_or_else(|| time_snowflake(utcnow(), true))) };
        AsyncIterator::pages((start, limit), move |(cursor, limit)| {
            let event = event.clone();
            async move {
                let retrieve = limit.map_or(100, |limit| limit.min(100));
                if retrieve == 0 {
                    return Ok((Vec::new(), None));
                }
                let route = route!(GET "/guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}/users",
                    guild_id = event.guild_id, guild_scheduled_event_id = event.id);
                let request = route
                    .query("limit", retrieve)
                    .query("with_member", 0)
                    .opt_query(if ascending { "after" } else { "before" }, cursor);
                let page: Vec<EventUser> = event.state.http.request(request).await?;
                let full = page.len() >= 100;
                let mut users: Vec<UserData> = page.into_iter().map(|entry| entry.user).collect();
                users.sort_by_key(|user| user.id);
                if !ascending {
                    users.reverse();
                }
                let cursor = users.last().map(|user| user.id);
                let limit = limit.map(|limit| limit.saturating_sub(users.len()));
                let fetched = users.len();
                users.retain(|user| {
                    before.is_none_or(|before| user.id < before) && after.is_none_or(|after| user.id > after)
                });
                // Going past the other bound means that the rest lies outside too.
                let more = full && users.len() == fetched;
                let state = &event.state;
                let users = users.into_iter().map(|user| User::new(state, state.store_user(user)));
                Ok((users.collect(), more.then_some((cursor, limit))))
            }
        })
    }
}

builder! {
    /// The request made by [`Guild::fetch_scheduled_events`].
    pub struct FetchScheduledEvents => Vec<ScheduledEvent> {
        [guild: Guild]
        /// Whether to fill `user_count`. On by default.
        with_counts: [set] bool,
    }
}

impl FetchScheduledEvents {
    async fn run(self) -> Result<Vec<ScheduledEvent>> {
        let state = &self.guild.state;
        let route = route!(GET "/guilds/{guild_id}/scheduled-events", guild_id = self.guild.id);
        let request = route.query("with_user_count", u8::from(self.with_counts.unwrap_or(true)));
        let events: Vec<ScheduledEventData> = state.http.request(request).await?;
        Ok(events.into_iter().map(|event| ScheduledEvent::store(state, event)).collect())
    }
}

builder! {
    /// The request made by [`Guild::fetch_scheduled_event`].
    pub struct FetchScheduledEvent => ScheduledEvent {
        [guild: Guild, id: u64]
        /// Whether to fill `user_count`. On by default.
        with_counts: [set] bool,
    }
}

impl FetchScheduledEvent {
    async fn run(self) -> Result<ScheduledEvent> {
        let state = &self.guild.state;
        let route = route!(GET "/guilds/{guild_id}/scheduled-events/{guild_scheduled_event_id}",
            guild_id = self.guild.id, guild_scheduled_event_id = self.id);
        let request = route.query("with_user_count", u8::from(self.with_counts.unwrap_or(true)));
        Ok(ScheduledEvent::store(state, state.http.request(request).await?))
    }
}

impl Guild {
    /// The scheduled events in the cache, oldest first. Needs the `guild_scheduled_events` intent.
    pub fn scheduled_events(&self) -> Vec<ScheduledEvent> {
        let mut events: Vec<_> = self.store.read().scheduled_events.values().cloned().collect();
        events.sort_by_key(|event| event.id);
        events.into_iter().map(|data| ScheduledEvent::new(&self.state, data)).collect()
    }

    /// Looks up a scheduled event in the cache.
    pub fn get_scheduled_event(&self, scheduled_event_id: u64) -> Option<ScheduledEvent> {
        let data = self.store.read().scheduled_events.get(&scheduled_event_id).cloned();
        data.map(|data| ScheduledEvent::new(&self.state, data))
    }

    /// Fetches all scheduled events of the guild.
    pub fn fetch_scheduled_events(&self) -> FetchScheduledEvents {
        FetchScheduledEvents::new(self.clone())
    }

    /// Fetches one scheduled event of the guild.
    pub fn fetch_scheduled_event(&self, scheduled_event_id: u64) -> FetchScheduledEvent {
        FetchScheduledEvent::new(self.clone(), scheduled_event_id)
    }

    /// Creates a scheduled event.
    ///
    /// Needs the `manage_events` permission. An event takes place either in a voice or stage
    /// channel or at an external location, which needs an end time too. Fails with
    /// `Error::TypeError` if the arguments do not fit together.
    ///
    /// ```no_run
    /// use discord::{PrivacyLevel, utils};
    /// use std::time::Duration;
    ///
    /// # async fn f(guild: discord::Guild) -> discord::Result<()> {
    /// let start = utils::utcnow() + Duration::from_secs(3600);
    /// let event = guild
    ///     .create_scheduled_event("Picnic", start)
    ///     .location("The park")
    ///     .end_time(start + Duration::from_secs(7200))
    ///     .privacy_level(PrivacyLevel::GuildOnly)
    ///     .await?;
    /// println!("{}", event.url());
    /// # Ok(()) }
    /// ```
    pub fn create_scheduled_event(
        &self,
        name: impl Into<String>,
        start_time: DateTime,
    ) -> CreateScheduledEvent {
        CreateScheduledEvent::new(self.clone(), name.into(), start_time)
    }
}

macro_rules! vocal_channels {
    ($($name:ident),*) => { $( impl $name {
        /// The scheduled events that take place in this channel. Needs the `guild_scheduled_events`
        /// intent.
        pub fn scheduled_events(&self) -> Vec<ScheduledEvent> {
            let mut events = self.guild.scheduled_events();
            events.retain(|event| event.channel_id == Some(self.id));
            events
        }
    } )* };
}
vocal_channels!(VoiceChannel, StageChannel);

#[cfg(test)]
pub(crate) mod tests {
    use discord_mock::data;
    use serde_json::{Value, json};

    use super::*;
    use crate::Intents;
    use crate::state::{CachedGuild, ConnectionState};

    /// A client state with the mock guild in its cache, as after a GUILD_CREATE.
    pub(crate) fn state_with_guild() -> State {
        let state = ConnectionState::new(Intents::all());
        let raw = data::guild().to_string();
        let guild: crate::GuildData = serde_json::from_str(&raw).unwrap();
        let store = Arc::new(internal::RwLock::new(state.guild_store(&guild, &raw).unwrap()));
        state.cache.guilds.write().insert(guild.id, CachedGuild { data: Arc::new(guild), store });
        state
    }

    fn event(id: u64, name: &str) -> Value {
        json!({
            "id": id.to_string(), "guild_id": data::GUILD_ID.to_string(), "channel_id": null, "name": name,
            "creator_id": data::USER_ID.to_string(), "scheduled_start_time": "2030-01-01T10:00:00+00:00",
            "scheduled_end_time": null, "privacy_level": 2, "status": 1, "entity_type": 3, "entity_id": null,
            "entity_metadata": { "location": "here" },
        })
    }

    #[test]
    fn gateway_events_keep_the_cache_current() {
        let state = state_with_guild();
        let guild = state.get_guild(data::GUILD_ID).unwrap();
        let created = ScheduledEvent::gateway_create(&state, &event(1, "a").to_string()).unwrap().unwrap();
        // The creator is found in the user cache, because the payload only has the ID.
        assert_eq!(created.creator.as_ref().map(|user| user.name.as_str()), Some("alice"));
        assert_eq!(guild.get_scheduled_event(1).unwrap().name, "a");

        let (before, after) =
            ScheduledEvent::gateway_update(&state, &event(1, "b").to_string()).unwrap().unwrap();
        assert_eq!((before.name.as_str(), after.name.as_str()), ("a", "b"));
        assert_eq!(guild.scheduled_events()[0].name, "b");
        assert!(ScheduledEvent::gateway_update(&state, &event(2, "x").to_string()).unwrap().is_none());

        let user = |event: u64, user: u64| {
            let payload = json!({
                "guild_scheduled_event_id": event.to_string(), "user_id": user.to_string(),
                "guild_id": data::GUILD_ID.to_string(),
            });
            ScheduledEvent::gateway_user(&state, "GUILD_SCHEDULED_EVENT_USER_ADD", &payload.to_string())
                .unwrap()
        };
        let (interesting, interested) = user(1, data::USER_ID).unwrap();
        assert_eq!((interesting.id, interested.name.as_str()), (1, "alice"));
        assert!(user(1, 999).is_none() && user(9, data::USER_ID).is_none());

        let deleted = ScheduledEvent::gateway_delete(&state, &event(1, "c").to_string()).unwrap().unwrap();
        assert_eq!(deleted.name, "b", "the cached version is returned");
        assert!(guild.scheduled_events().is_empty());
        let unknown = ScheduledEvent::gateway_delete(&state, &event(1, "c").to_string()).unwrap().unwrap();
        assert_eq!(unknown.name, "c");

        let mut elsewhere = event(1, "a");
        elsewhere["guild_id"] = "1".into();
        assert!(ScheduledEvent::gateway_create(&state, &elsewhere.to_string()).unwrap().is_none());
    }
}
