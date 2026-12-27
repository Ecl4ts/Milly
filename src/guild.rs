//! Guilds, which the client calls servers.

use std::fmt;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::value::RawValue;

use crate::asset::{Asset, AssetHash};
use crate::channel::{
    CategoryChannel, Channel, ForumChannel, GuildChannel, GuildChannelKind, StageChannel, TextChannel,
    VocalGuildChannel, VoiceChannel,
};
use crate::enums::*;
use crate::errors::{Error, Result};
use crate::flags::SystemChannelFlags;
use crate::internal::{self, IdMap, RwLock};
use crate::invite::Invite;
use crate::member::{Member, MemberData, MemberPayload, VoiceStateData};
use crate::role::{Role, RoleData};
use crate::state::{CachedGuild, State, from_json};
use crate::threads::{Thread, ThreadData};
use crate::user::UserData;
use crate::utils::{DateTime, snowflake_time, utcnow};

/// What is stored about a guild itself. Reach it through [`Guild`], which dereferences to it.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct GuildData {
    /// The guild's unique ID.
    // Left out of the guild in a template, where `Guild::detached` fills it in.
    #[serde(default, deserialize_with = "internal::bits")]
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
    pub(crate) incidents_data: Option<Box<IncidentData>>,
}

/// Security actions and incidents of a guild.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct IncidentData {
    invites_disabled_until: Option<DateTime>,
    dms_disabled_until: Option<DateTime>,
    dm_spam_detected_at: Option<DateTime>,
    raid_detected_at: Option<DateTime>,
}

/// What a boost level allows: emojis, stickers, bitrate and file size.
const PREMIUM_LIMITS: [(u32, u32, f64, u64); 4] = [
    (50, 5, 96e3, 10_485_760),
    (100, 15, 128e3, 10_485_760),
    (150, 30, 256e3, 52_428_800),
    (250, 60, 384e3, 104_857_600),
];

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
    pub(crate) voice_states: IdMap<Arc<VoiceStateData>>,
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
        roles.sort_by_key(|role| role.sort_key(self.id));
        roles
    }

    /// The `@everyone` role that every member has.
    pub fn default_role(&self) -> Role {
        // Only a guild that is not in the cache has none. It shares its ID with the role.
        let stand_in = || RoleData { id: self.id, name: "@everyone".to_owned(), ..RoleData::default() };
        self.get_role(self.id).unwrap_or_else(|| self.role(&Arc::new(stand_in())))
    }

    /// The role that members get for boosting the guild.
    pub fn premium_subscriber_role(&self) -> Option<Role> {
        self.roles().into_iter().find(|role| role.is_premium_subscriber())
    }

    /// The role that Discord made for the bot, if it was invited with permissions.
    pub fn self_role(&self) -> Option<Role> {
        let me = self.state.self_id()?;
        self.roles().into_iter().find(|role| role.tags.as_ref().is_some_and(|tags| tags.bot_id == Some(me)))
    }

    /// The bot's own member. `None` only if the guild is not in the cache.
    pub fn me(&self) -> Option<Member> {
        self.get_member(self.state.self_id()?)
    }

    /// The owner, if they are in the cache.
    pub fn owner(&self) -> Option<Member> {
        self.get_member(self.owner_id?)
    }

    /// The members who boost the guild.
    pub fn premium_subscribers(&self) -> Vec<Member> {
        let mut members = self.members();
        members.retain(|member| member.premium_since.is_some());
        members
    }

    /// The number of members, whether they are in the cache or not. Needs the `guilds` intent, and the
    /// `members` intent to stay exact.
    pub fn member_count(&self) -> Option<u32> {
        self.store.read().member_count
    }

    /// The number of the shard that this guild belongs to. 0 without sharding.
    pub fn shard_id(&self) -> u16 {
        self.state.shards.id_for(self.id)
    }

    /// Whether all members are in the cache.
    pub fn chunked(&self) -> bool {
        let store = self.store.read();
        store.member_count.is_some_and(|count| count as usize == store.members.len())
    }

    /// Whether the guild has more than 250 members, in which case Discord does not send the offline ones
    /// by itself.
    pub fn large(&self) -> bool {
        let store = self.store.read();
        let count = store.member_count.map_or(store.members.len(), |count| count as usize);
        store.large.unwrap_or(count >= 250)
    }

    /// Finds the first member with this name in the cache.
    ///
    /// The name can be a username, optionally with a discriminator (`name#1234`), a nickname or a global
    /// name. Unlike IDs, only usernames without a discriminator are unique.
    pub fn get_member_named(&self, name: &str) -> Option<Member> {
        let members = self.members();
        if let Some((username, discriminator)) = name.rsplit_once('#')
            && !username.is_empty()
            && (discriminator == "0" || discriminator.len() == 4 && discriminator.parse::<u16>().is_ok())
        {
            let wanted = discriminator.parse().unwrap_or(0);
            return members.into_iter().find(|m| m.name == username && m.discriminator.0 == wanted);
        }
        members.into_iter().find(|member| {
            member.name == name
                || [&member.nick, &member.global_name].iter().any(|n| n.as_deref() == Some(name))
        })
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

    /// The channels grouped as in the client: first those without a category, then every category with its
    /// channels, all in order. Categories without channels are included.
    pub fn by_category(&self) -> Vec<(Option<CategoryChannel>, Vec<GuildChannel>)> {
        let mut groups: IdMap<Vec<GuildChannel>> = IdMap::default();
        for channel in self.channels() {
            if matches!(channel, GuildChannel::Category(_)) {
                groups.entry(channel.id).or_default();
            } else {
                groups.entry(channel.category_id.unwrap_or(0)).or_default().push(channel);
            }
        }
        let category = |id| match self.get_channel(id) {
            Some(GuildChannel::Category(category)) => Some(category),
            _ => None,
        };
        let mut groups: Vec<_> = groups.into_iter().map(|(id, channels)| (category(id), channels)).collect();
        // `None` sorts before every category.
        groups.sort_by_key(|(category, _)| category.as_ref().map(|c| (c.position, c.id)));
        for (_, channels) in &mut groups {
            channels.sort_by_key(|channel| (channel.sorting_bucket().value(), channel.position, channel.id));
        }
        groups
    }

    /// The text and announcement channels, in order.
    pub fn text_channels(&self) -> Vec<TextChannel> {
        self.channels_of(|channel| match channel {
            GuildChannel::Text(channel) => Some(channel),
            _ => None,
        })
    }

    /// The voice channels, in order.
    pub fn voice_channels(&self) -> Vec<VoiceChannel> {
        self.channels_of(|channel| match channel {
            GuildChannel::Voice(channel) => Some(channel),
            _ => None,
        })
    }

    /// The stage channels, in order.
    pub fn stage_channels(&self) -> Vec<StageChannel> {
        self.channels_of(|channel| match channel {
            GuildChannel::Stage(channel) => Some(channel),
            _ => None,
        })
    }

    /// The categories, in order.
    pub fn categories(&self) -> Vec<CategoryChannel> {
        self.channels_of(|channel| match channel {
            GuildChannel::Category(channel) => Some(channel),
            _ => None,
        })
    }

    /// The forum and media channels, in order.
    pub fn forums(&self) -> Vec<ForumChannel> {
        self.channels_of(|channel| match channel {
            GuildChannel::Forum(channel) => Some(channel),
            _ => None,
        })
    }

    fn channels_of<T>(&self, pick: impl Fn(GuildChannel) -> Option<T>) -> Vec<T> {
        let mut channels = self.channels();
        channels.sort_by_key(|channel| (channel.position, channel.id));
        channels.into_iter().filter_map(pick).collect()
    }

    pub(crate) fn get_vocal_channel(&self, channel_id: u64) -> Option<VocalGuildChannel> {
        match self.get_channel(channel_id)? {
            GuildChannel::Voice(channel) => Some(channel.into()),
            GuildChannel::Stage(channel) => Some(channel.into()),
            _ => None,
        }
    }

    fn get_text_channel(&self, channel_id: Option<u64>) -> Option<TextChannel> {
        match self.get_channel(channel_id?)? {
            GuildChannel::Text(channel) => Some(channel),
            _ => None,
        }
    }

    /// The channel that idle users are moved to.
    pub fn afk_channel(&self) -> Option<VocalGuildChannel> {
        self.get_vocal_channel(self.afk_channel_id?)
    }

    /// The channel for system messages, such as new members.
    pub fn system_channel(&self) -> Option<TextChannel> {
        self.get_text_channel(self.system_channel_id)
    }

    /// Which system messages the guild shows.
    pub fn system_channel_flags(&self) -> SystemChannelFlags {
        SystemChannelFlags::from_value(self.data.system_channel_flags)
    }

    /// The channel with the rules of a community guild.
    pub fn rules_channel(&self) -> Option<TextChannel> {
        self.get_text_channel(self.rules_channel_id)
    }

    /// The channel where moderators of a community guild get notices from Discord.
    pub fn public_updates_channel(&self) -> Option<TextChannel> {
        self.get_text_channel(self.public_updates_channel_id)
    }

    /// The channel where moderators of a community guild get safety alerts from Discord.
    pub fn safety_alerts_channel(&self) -> Option<TextChannel> {
        self.get_text_channel(self.safety_alerts_channel_id)
    }

    /// The channel that the widget invites to.
    pub fn widget_channel(&self) -> Option<GuildChannel> {
        self.get_channel(self.widget_channel_id?)
    }

    /// The icon.
    pub fn icon(&self) -> Option<Asset> {
        Some(Asset::from_guild_icon(&self.state.http, self.id, self.data.icon.as_ref()?))
    }

    /// The banner.
    pub fn banner(&self) -> Option<Asset> {
        self.image(&self.data.banner, "banners")
    }

    /// The background of invites.
    pub fn splash(&self) -> Option<Asset> {
        self.image(&self.data.splash, "splashes")
    }

    /// The image shown in server discovery.
    pub fn discovery_splash(&self) -> Option<Asset> {
        self.image(&self.data.discovery_splash, "discovery-splashes")
    }

    fn image(&self, hash: &Option<AssetHash>, path: &str) -> Option<Asset> {
        Some(Asset::from_guild_image(&self.state.http, self.id, hash.as_ref()?, path))
    }

    /// When the guild was created, in UTC.
    pub fn created_at(&self) -> DateTime {
        snowflake_time(self.id)
    }

    /// The vanity invite as a link.
    pub fn vanity_url(&self) -> Option<String> {
        self.vanity_url_code.as_ref().map(|code| format!("{}/{code}", Invite::BASE))
    }

    fn has_feature(&self, feature: &str) -> bool {
        self.features.iter().any(|f| f == feature)
    }

    fn premium_limits(&self) -> (u32, u32, f64, u64) {
        PREMIUM_LIMITS.get(usize::from(self.premium_tier)).copied().unwrap_or(PREMIUM_LIMITS[0])
    }

    /// The maximum number of normal emojis, and also of animated ones.
    pub fn emoji_limit(&self) -> u32 {
        let extra = if self.has_feature("MORE_EMOJI") { 200 } else { 50 };
        self.premium_limits().0.max(extra)
    }

    /// The maximum number of stickers.
    pub fn sticker_limit(&self) -> u32 {
        let extra = if self.has_feature("MORE_STICKERS") { 60 } else { 0 };
        self.premium_limits().1.max(extra)
    }

    /// The maximum bitrate of voice channels.
    pub fn bitrate_limit(&self) -> f64 {
        let extra = if self.has_feature("VIP_REGIONS") { PREMIUM_LIMITS[1].2 } else { 96e3 };
        self.premium_limits().2.max(extra)
    }

    /// The maximum size of an uploaded file in bytes.
    pub fn filesize_limit(&self) -> u64 {
        self.premium_limits().3
    }

    /// Until when invites are paused, if they are paused for a limited time.
    pub fn invites_paused_until(&self) -> Option<DateTime> {
        self.incidents_data.as_ref()?.invites_disabled_until
    }

    /// Until when direct messages between members are paused.
    pub fn dms_paused_until(&self) -> Option<DateTime> {
        self.incidents_data.as_ref()?.dms_disabled_until
    }

    /// When Discord noticed spam in direct messages.
    pub fn dm_spam_detected_at(&self) -> Option<DateTime> {
        self.incidents_data.as_ref()?.dm_spam_detected_at
    }

    /// When Discord noticed a raid.
    pub fn raid_detected_at(&self) -> Option<DateTime> {
        self.incidents_data.as_ref()?.raid_detected_at
    }

    /// Whether invites are paused.
    pub fn invites_paused(&self) -> bool {
        match self.invites_paused_until() {
            Some(until) => until > utcnow(),
            None => self.has_feature("INVITES_DISABLED"),
        }
    }

    /// Whether direct messages between members are paused.
    pub fn dms_paused(&self) -> bool {
        self.dms_paused_until().is_some_and(|until| until > utcnow())
    }

    /// Whether [`dm_spam_detected_at`](Self::dm_spam_detected_at) lies in the future, as in discord.py.
    pub fn is_dm_spam_detected(&self) -> bool {
        self.dm_spam_detected_at().is_some_and(|time| time > utcnow())
    }

    /// Whether [`raid_detected_at`](Self::raid_detected_at) lies in the future, as in discord.py.
    pub fn is_raid_detected(&self) -> bool {
        self.raid_detected_at().is_some_and(|time| time > utcnow())
    }

    /// The threads in the cache that the bot can see.
    pub fn threads(&self) -> Vec<Thread> {
        let thread = |data: &Arc<ThreadData>| Thread { guild: self.clone(), data: data.clone() };
        self.store.read().threads.values().map(thread).collect()
    }

    /// Looks up a thread in the cache.
    pub fn get_thread(&self, thread_id: u64) -> Option<Thread> {
        self.store
            .read()
            .threads
            .get(&thread_id)
            .map(|data| Thread { guild: self.clone(), data: data.clone() })
    }

    /// Builds a guild that is not in the cache. Some payloads give its ID separately.
    pub(crate) fn detached(state: &State, raw: &str, id: Option<u64>) -> Result<Self> {
        let mut data: GuildData = from_json(raw)?;
        data.id = id.unwrap_or(data.id);
        let store = state.guild_store(&data, raw)?;
        Ok(state.guild(&CachedGuild { data: Arc::new(data), store: Arc::new(RwLock::new(store)) }))
    }

    /// Builds a member that a request returned. `user` is for payloads without one.
    pub(crate) fn member_from_payload(&self, mut payload: MemberPayload, user: &Arc<UserData>) -> Member {
        let user = payload.user.take().map_or_else(|| user.clone(), |user| self.state.store_user(user));
        self.member(&Arc::new(payload.into_data(user)))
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
