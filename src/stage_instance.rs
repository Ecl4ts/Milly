//! Stage instances: the live part of a stage channel.

use std::fmt;
use std::sync::Arc;

use serde::Deserialize;

use crate::abc::Snowflake;
use crate::channel::{Channel, StageChannel};
use crate::enums::PrivacyLevel;
use crate::errors::Result;
use crate::internal::{self, JsonMap};
use crate::scheduled_event::{ScheduledEvent, event_guild};
use crate::state::State;
use crate::{Client, Guild};

/// What is stored about a stage instance. Reach it through [`StageInstance`], which dereferences to
/// it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct StageInstanceData {
    /// The stage instance's unique ID.
    #[serde(deserialize_with = "internal::id")]
    pub id: u64,
    #[serde(default, deserialize_with = "internal::bits")]
    guild_id: u64,
    /// The ID of the stage channel that the instance is running in.
    #[serde(deserialize_with = "internal::id")]
    pub channel_id: u64,
    /// The topic of the stage instance.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub topic: String,
    /// Who can see the stage instance.
    #[serde(default)]
    pub privacy_level: PrivacyLevel,
    /// Whether the stage instance is hidden from stage discovery.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub discoverable_disabled: bool,
    /// The ID of the scheduled event that belongs to the stage instance, if there is one.
    #[serde(rename = "guild_scheduled_event_id", default, deserialize_with = "internal::opt_id")]
    pub scheduled_event_id: Option<u64>,
}

/// A running stage in a [`StageChannel`].
#[derive(Clone)]
pub struct StageInstance {
    /// The guild that the stage instance is running in.
    pub guild: Guild,
    data: Arc<StageInstanceData>,
}
handle!(StageInstance => StageInstanceData);

impl StageInstance {
    fn new(guild: &Guild, data: impl Into<Arc<StageInstanceData>>) -> Self {
        Self { guild: guild.clone(), data: data.into() }
    }

    /// The channel that the stage instance is running in.
    pub fn channel(&self) -> Option<StageChannel> {
        match self.guild.state.get_channel(self.channel_id) {
            Some(Channel::Stage(channel)) => Some(channel),
            _ => None,
        }
    }

    /// The scheduled event that belongs to the stage instance.
    pub fn scheduled_event(&self) -> Option<ScheduledEvent> {
        self.guild.get_scheduled_event(self.scheduled_event_id?)
    }

    /// Edits the stage instance.
    ///
    /// Needs the `manage_channels` permission.
    pub fn edit(&self) -> EditStageInstance {
        EditStageInstance::new(self.clone())
    }

    /// Ends the stage.
    ///
    /// Needs the `manage_channels` permission.
    pub fn delete(&self) -> DeleteStageInstance {
        DeleteStageInstance::new(self.clone())
    }

    // What the gateway events do. Each returns what to dispatch, or `None` to discard the event.

    /// STAGE_INSTANCE_CREATE.
    pub(crate) fn gateway_create(state: &State, raw: &str) -> serde_json::Result<Option<Self>> {
        let Some(guild) = event_guild(state, "STAGE_INSTANCE_CREATE", raw)? else { return Ok(None) };
        let data: Arc<StageInstanceData> = Arc::new(serde_json::from_str(raw)?);
        guild.store.write().stage_instances.insert(data.id, data.clone());
        Ok(Some(Self::new(&guild, data)))
    }

    /// STAGE_INSTANCE_UPDATE. Returns the stage instance before and after.
    pub(crate) fn gateway_update(state: &State, raw: &str) -> serde_json::Result<Option<(Self, Self)>> {
        let Some(guild) = event_guild(state, "STAGE_INSTANCE_UPDATE", raw)? else { return Ok(None) };
        let data: Arc<StageInstanceData> = Arc::new(serde_json::from_str(raw)?);
        let old = {
            let mut store = guild.store.write();
            store.stage_instances.get_mut(&data.id).map(|slot| std::mem::replace(slot, data.clone()))
        };
        let Some(old) = old else {
            log::debug!(
                "STAGE_INSTANCE_UPDATE referencing unknown stage instance ID: {}. Discarding.",
                data.id
            );
            return Ok(None);
        };
        Ok(Some((Self::new(&guild, old), Self::new(&guild, data))))
    }

    /// STAGE_INSTANCE_DELETE.
    pub(crate) fn gateway_delete(state: &State, raw: &str) -> serde_json::Result<Option<Self>> {
        let Some(guild) = event_guild(state, "STAGE_INSTANCE_DELETE", raw)? else { return Ok(None) };
        let data: StageInstanceData = serde_json::from_str(raw)?;
        let old = guild.store.write().stage_instances.remove(&data.id);
        Ok(old.map(|old| Self::new(&guild, old)))
    }
}

impl fmt::Debug for StageInstance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<StageInstance id={} guild={:?} channel_id={} topic={:?}>",
            self.id, self.guild, self.channel_id, self.topic
        )
    }
}

builder! {
    /// The request made by [`StageInstance::edit`].
    pub struct EditStageInstance => () {
        [instance: StageInstance]
        /// The new topic.
        topic: [into] String,
        /// Who can see the stage instance.
        privacy_level: [set] PrivacyLevel,
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl EditStageInstance {
    async fn run(self) -> Result<()> {
        let mut body = JsonMap::new();
        body.opt("topic", &self.topic).opt("privacy_level", &self.privacy_level);
        if body.is_empty() {
            return Ok(());
        }
        let route = route!(PATCH "/stage-instances/{channel_id}", channel_id = self.instance.channel_id);
        self.instance.guild.state.http.execute(route.body(body).reason(self.reason)).await
    }
}

builder! {
    /// The request made by [`StageInstance::delete`].
    pub struct DeleteStageInstance => () {
        [instance: StageInstance]
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl DeleteStageInstance {
    async fn run(self) -> Result<()> {
        let route = route!(DELETE "/stage-instances/{channel_id}", channel_id = self.instance.channel_id);
        self.instance.guild.state.http.execute(route.reason(self.reason)).await
    }
}

builder! {
    /// The request made by [`StageChannel::create_instance`].
    pub struct CreateStageInstance => StageInstance {
        [channel: StageChannel, topic: String, scheduled_event: Option<u64>]
        /// Who can see the stage instance. `PrivacyLevel::GuildOnly` by default.
        privacy_level: [set] PrivacyLevel,
        /// Whether to notify `@everyone`, which needs the `mention_everyone` permission. Off by default.
        send_start_notification: [set] bool,
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl CreateStageInstance {
    /// The scheduled event that the stage instance belongs to.
    pub fn scheduled_event(mut self, scheduled_event: impl Snowflake) -> Self {
        self.scheduled_event = Some(scheduled_event.id());
        self
    }

    async fn run(self) -> Result<StageInstance> {
        let guild = &self.channel.guild;
        let mut body = JsonMap::new();
        body.put("channel_id", self.channel.id.to_string())
            .put("topic", self.topic)
            .opt("privacy_level", &self.privacy_level)
            .opt("guild_scheduled_event_id", &self.scheduled_event.map(|id| id.to_string()))
            .put("send_start_notification", self.send_start_notification.unwrap_or(false));
        let request = route!(POST "/stage-instances").body(body).reason(self.reason);
        Ok(StageInstance::new(guild, guild.state.http.request::<StageInstanceData>(request).await?))
    }
}

async fn fetch_instance(state: &State, channel_id: u64) -> Result<StageInstanceData> {
    state.http.request(route!(GET "/stage-instances/{channel_id}", channel_id)).await
}

impl StageChannel {
    /// The stage instance running in the channel, from the cache.
    pub fn instance(&self) -> Option<StageInstance> {
        self.guild.stage_instances().into_iter().find(|instance| instance.channel_id == self.id)
    }

    /// Starts a stage in the channel.
    ///
    /// Needs the `manage_channels` permission.
    ///
    /// ```no_run
    /// # async fn f(channel: discord::StageChannel) -> discord::Result<()> {
    /// let instance = channel.create_instance("Questions and answers").reason("Friday").await?;
    /// instance.edit().topic("Only answers").await?;
    /// # Ok(()) }
    /// ```
    pub fn create_instance(&self, topic: impl Into<String>) -> CreateStageInstance {
        CreateStageInstance::new(self.clone(), topic.into(), None)
    }

    /// Fetches the stage instance running in the channel. Fails with `Error::NotFound` if there is none.
    pub async fn fetch_instance(&self) -> Result<StageInstance> {
        Ok(StageInstance::new(&self.guild, fetch_instance(&self.guild.state, self.id).await?))
    }
}

impl Guild {
    /// The running stage instances in the cache, oldest first.
    pub fn stage_instances(&self) -> Vec<StageInstance> {
        let store = self.store.read();
        let mut instances: Vec<_> =
            store.stage_instances.values().map(|data| StageInstance::new(self, data.clone())).collect();
        instances.sort_by_key(|instance| instance.id);
        instances
    }

    /// Looks up a stage instance in the cache.
    pub fn get_stage_instance(&self, stage_instance_id: u64) -> Option<StageInstance> {
        let store = self.store.read();
        store.stage_instances.get(&stage_instance_id).map(|data| StageInstance::new(self, data.clone()))
    }
}

impl Client {
    /// Looks up the stage instance running in a stage channel, given the ID of the channel.
    pub fn get_stage_instance(&self, id: u64) -> Option<StageInstance> {
        match self.get_channel(id) {
            Some(Channel::Stage(channel)) => channel.instance(),
            _ => None,
        }
    }

    /// Fetches the stage instance running in a stage channel, given the ID of the channel. Fails with
    /// `Error::NotFound` if there is none.
    pub async fn fetch_stage_instance(&self, channel_id: u64) -> Result<StageInstance> {
        let data = fetch_instance(&self.state, channel_id).await?;
        let guild = self.get_guild(data.guild_id);
        let guild = guild.unwrap_or_else(|| Guild::uncached(&self.state, data.guild_id));
        Ok(StageInstance::new(&guild, data))
    }
}

#[cfg(test)]
mod tests {
    use discord_mock::data;
    use serde_json::json;

    use super::*;
    use crate::scheduled_event::tests::state_with_guild;

    #[test]
    fn gateway_events_keep_the_cache_current() {
        let state = state_with_guild();
        let guild = state.get_guild(data::GUILD_ID).unwrap();
        let payload = |id: u64, topic: &str| {
            json!({
                "id": id.to_string(), "guild_id": data::GUILD_ID.to_string(), "channel_id": "4002", "topic": topic,
                "privacy_level": 2, "discoverable_disabled": true, "guild_scheduled_event_id": null,
            })
            .to_string()
        };
        let created = StageInstance::gateway_create(&state, &payload(1, "a")).unwrap().unwrap();
        assert_eq!((created.id, created.topic.as_str()), (1, "a"));
        let (before, after) = StageInstance::gateway_update(&state, &payload(1, "b")).unwrap().unwrap();
        assert_eq!((before.topic.as_str(), after.topic.as_str()), ("a", "b"));
        assert_eq!(guild.stage_instances()[0].topic, "b");
        assert!(StageInstance::gateway_update(&state, &payload(2, "b")).unwrap().is_none());
        assert_eq!(StageInstance::gateway_delete(&state, &payload(1, "c")).unwrap().unwrap().topic, "b");
        assert!(StageInstance::gateway_delete(&state, &payload(1, "c")).unwrap().is_none());
        assert!(guild.get_stage_instance(1).is_none());
    }
}
