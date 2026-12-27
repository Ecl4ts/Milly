//! Guilds, which the client calls servers.

use std::fmt;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::value::RawValue;

use crate::asset::AssetHash;
use crate::channel::{Channel, GuildChannel, GuildChannelKind};
use crate::enums::*;
use crate::errors::{Error, Result};
use crate::internal::{self, IdMap, RwLock};
use crate::member::{Member, MemberData};
use crate::role::{Role, RoleData};
use crate::state::State;
use crate::threads::{Thread, ThreadData};

/// What is stored about a guild itself. Reach it through [`Guild`], which dereferences to it.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct GuildData {
    /// The guild's unique ID.
    #[serde(deserialize_with = "internal::id")]
    pub id: u64,
    /// The name of the guild.
    #[serde(deserialize_with = "internal::nullable")]
    pub name: String,
    /// Whether the guild is unavailable because of an outage.
    #[serde(deserialize_with = "internal::nullable")]
    pub unavailable: bool,
    /// The ID of the owner.
    #[serde(deserialize_with = "internal::opt_id")]
    pub owner_id: Option<u64>,
    /// How many seconds until someone is moved to the AFK channel.
    #[serde(deserialize_with = "internal::nullable")]
    pub afk_timeout: u32,
    /// The features that Discord enabled for the guild, such as `COMMUNITY`.
    #[serde(deserialize_with = "internal::nullable")]
    pub features: Vec<String>,
    /// The verification level.
    #[serde(deserialize_with = "internal::nullable")]
    pub verification_level: VerificationLevel,
    /// Which messages are scanned for explicit content.
    #[serde(deserialize_with = "internal::nullable")]
    pub explicit_content_filter: ContentFilter,
    /// Which messages notify members by default.
    #[serde(rename = "default_message_notifications", deserialize_with = "internal::nullable")]
    pub default_notifications: NotificationLevel,
    /// The description of the guild.
    pub description: Option<String>,
    /// The maximum number of presences, for very large guilds.
    pub max_presences: Option<u32>,
    /// The maximum number of members.
    pub max_members: Option<u32>,
    /// The maximum number of users in a video channel.
    pub max_video_channel_users: Option<u32>,
    /// The maximum number of users in a stage channel with video.
    #[serde(rename = "max_stage_video_channel_users")]
    pub max_stage_video_users: Option<u32>,
    /// The boost level.
    #[serde(deserialize_with = "internal::nullable")]
    pub premium_tier: u8,
    /// How many boosts the guild has.
    #[serde(deserialize_with = "internal::nullable")]
    pub premium_subscription_count: u32,
    /// The language of a community guild.
    #[serde(deserialize_with = "internal::nullable")]
    pub preferred_locale: Locale,
    /// How suitable for minors the guild is.
    #[serde(deserialize_with = "internal::nullable")]
    pub nsfw_level: NSFWLevel,
    /// Whether moderators need two-factor authentication.
    #[serde(deserialize_with = "internal::nullable")]
    pub mfa_level: MFALevel,
    /// The code of the vanity invite.
    pub vanity_url_code: Option<String>,
    /// Whether the widget is on.
    #[serde(deserialize_with = "internal::nullable")]
    pub widget_enabled: bool,
    /// The approximate number of members, only from `fetch_guild` and `fetch_guilds`.
    pub approximate_member_count: Option<u32>,
    /// The approximate number of members who are online, only from `fetch_guild` and `fetch_guilds`.
    pub approximate_presence_count: Option<u32>,
    /// Whether the boost progress bar is shown.
    #[serde(deserialize_with = "internal::nullable")]
    pub premium_progress_bar_enabled: bool,
    pub(crate) icon: Option<AssetHash>,
    pub(crate) banner: Option<AssetHash>,
    pub(crate) splash: Option<AssetHash>,
    pub(crate) discovery_splash: Option<AssetHash>,
    #[serde(deserialize_with = "internal::opt_id")]
    pub(crate) afk_channel_id: Option<u64>,
    #[serde(deserialize_with = "internal::opt_id")]
    pub(crate) widget_channel_id: Option<u64>,
    #[serde(deserialize_with = "internal::opt_id")]
    pub(crate) system_channel_id: Option<u64>,
    #[serde(deserialize_with = "internal::bits")]
    pub(crate) system_channel_flags: u64,
    #[serde(deserialize_with = "internal::opt_id")]
    pub(crate) rules_channel_id: Option<u64>,
    #[serde(deserialize_with = "internal::opt_id")]
    pub(crate) public_updates_channel_id: Option<u64>,
    #[serde(deserialize_with = "internal::opt_id")]
    pub(crate) safety_alerts_channel_id: Option<u64>,
}

/// Everything inside a guild. Holds plain data without a link to the connection, so that the cache
/// contains no reference cycles.
#[derive(Default)]
pub(crate) struct GuildStore {
    pub(crate) channels: IdMap<GuildChannelKind>,
    pub(crate) threads: IdMap<Arc<ThreadData>>,
    pub(crate) members: IdMap<Arc<MemberData>>,
    pub(crate) roles: IdMap<Arc<RoleData>>,
    pub(crate) emojis: IdMap<Arc<crate::EmojiData>>,
    pub(crate) stickers: IdMap<Arc<crate::GuildStickerData>>,
    pub(crate) scheduled_events: IdMap<Arc<crate::ScheduledEventData>>,
    pub(crate) stage_instances: IdMap<Arc<crate::StageInstanceData>>,
    pub(crate) soundboard_sounds: IdMap<Arc<crate::SoundboardSoundData>>,
    pub(crate) member_count: Option<u32>,
    pub(crate) large: Option<bool>,
}

/// A Discord guild.
///
/// Fields such as `guild.name` are a snapshot from when you obtained the guild. Methods such as
/// [`members`](Self::members) read the live cache.
#[derive(Clone)]
pub struct Guild {
    pub(crate) state: State,
    pub(crate) data: Arc<GuildData>,
    pub(crate) store: Arc<RwLock<GuildStore>>,
}
handle!(Guild => GuildData);

impl Guild {
    /// The members in the cache.
    pub fn members(&self) -> Vec<Member> {
        self.store.read().members.values().map(|data| self.member(data)).collect()
    }

    /// Looks up a member in the cache.
    pub fn get_member(&self, user_id: u64) -> Option<Member> {
        self.store.read().members.get(&user_id).map(|data| self.member(data))
    }

    /// The roles, lowest first.
    pub fn roles(&self) -> Vec<Role> {
        let mut roles: Vec<_> = self.store.read().roles.values().map(|data| self.role(data)).collect();
        roles.sort_by_key(|role| (role.position, role.id));
        roles
    }

    /// Looks up a role.
    pub fn get_role(&self, role_id: u64) -> Option<Role> {
        self.store.read().roles.get(&role_id).map(|data| self.role(data))
    }

    /// Looks up a channel. Does not find threads; see `get_channel_or_thread`.
    pub fn get_channel(&self, channel_id: u64) -> Option<GuildChannel> {
        self.store.read().channels.get(&channel_id).map(|data| data.with_guild(self))
    }

    /// Looks up a channel or a thread in the cache.
    pub fn get_channel_or_thread(&self, channel_id: u64) -> Option<Channel> {
        let thread = || self.get_thread(channel_id).map(Channel::Thread);
        self.get_channel(channel_id).map(Into::into).or_else(thread)
    }

    /// Fetches a channel or thread of this guild from Discord. The threads and channels that the bot can
    /// see are normally in the cache; see [`get_channel_or_thread`](Self::get_channel_or_thread).
    pub async fn fetch_channel(&self, channel_id: u64) -> Result<Channel> {
        let raw: Box<RawValue> =
            self.state.http.request(route!(GET "/channels/{channel_id}", channel_id)).await?;
        let invalid = |text: &str| Err(Error::InvalidData(text.to_owned()));
        match self.state.channel_from_json(raw.get())? {
            Channel::DM(_) | Channel::Group(_) => invalid("Channel ID resolved to a private channel"),
            channel if channel.guild().is_none_or(|guild| guild.id != self.id) => {
                invalid("Guild ID resolved to a different guild")
            }
            channel => Ok(channel),
        }
    }

    /// The channels in the cache, without threads. The order is arbitrary; use
    /// [`by_category`](Self::by_category) for the order in the client.
    pub fn channels(&self) -> Vec<GuildChannel> {
        self.store.read().channels.values().map(|data| data.with_guild(self)).collect()
    }

    /// Looks up a thread in the cache.
    pub fn get_thread(&self, thread_id: u64) -> Option<Thread> {
        self.store
            .read()
            .threads
            .get(&thread_id)
            .map(|data| Thread { guild: self.clone(), data: data.clone() })
    }

    pub(crate) fn member(&self, data: &Arc<MemberData>) -> Member {
        Member { guild: self.clone(), data: data.clone() }
    }
    pub(crate) fn role(&self, data: &Arc<RoleData>) -> Role {
        Role { guild: self.clone(), data: data.clone() }
    }
}

impl fmt::Display for Guild {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}
impl fmt::Debug for Guild {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<Guild id={} name={:?}>", self.id, self.name)
    }
}
