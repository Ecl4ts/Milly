//! Channels.

use std::collections::HashMap;
use std::fmt;
use std::ops::Deref;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Deserialize;

use crate::abc::{GuildChannel as _, Snowflake};
use crate::asset::Asset;
use crate::enums::{ChannelType, VideoQualityMode};
use crate::errors::Result;
use crate::guild_channel::members_who_can_read;
use crate::internal;
use crate::internal::JsonMap;
use crate::state::State;
use crate::threads::Thread;
use crate::user::{User, UserData};
use crate::utils::{DateTime, snowflake_time};
use crate::{
    ChannelFlags, EmojiInputType, Guild, Member, Message, Object, PartialEmoji, PartialMessage, Permissions,
    VoiceState,
};

/// An ID that changes in place, such as the last message of a channel. Zero means none.
#[derive(Debug, Default)]
pub(crate) struct AtomicId(AtomicU64);

impl AtomicId {
    pub(crate) fn new(id: Option<u64>) -> Self {
        Self(AtomicU64::new(id.unwrap_or(0)))
    }
    pub(crate) fn get(&self) -> Option<u64> {
        Some(self.0.load(Ordering::Relaxed)).filter(|id| *id != 0)
    }
    pub(crate) fn set(&self, id: Option<u64>) {
        self.0.store(id.unwrap_or(0), Ordering::Relaxed);
    }
}
impl Clone for AtomicId {
    fn clone(&self) -> Self {
        Self::new(self.get())
    }
}
impl PartialEq for AtomicId {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// A permission overwrite as Discord sends it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub(crate) struct OverwriteData {
    #[serde(deserialize_with = "internal::id")]
    pub(crate) id: u64,
    /// 0 for a role, 1 for a member.
    #[serde(rename = "type", deserialize_with = "internal::bits")]
    pub(crate) kind: u64,
    #[serde(default, deserialize_with = "internal::bits")]
    pub(crate) allow: u64,
    #[serde(default, deserialize_with = "internal::bits")]
    pub(crate) deny: u64,
}

/// A forum tag as Discord sends it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub(crate) struct ForumTagData {
    #[serde(deserialize_with = "internal::id")]
    pub(crate) id: u64,
    #[serde(default)]
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) moderated: bool,
    #[serde(default, deserialize_with = "internal::opt_id")]
    pub(crate) emoji_id: Option<u64>,
    #[serde(default)]
    pub(crate) emoji_name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub(crate) struct DefaultReactionData {
    #[serde(default, deserialize_with = "internal::opt_id")]
    pub(crate) emoji_id: Option<u64>,
    #[serde(default)]
    pub(crate) emoji_name: Option<String>,
}

/// Forums store an emoji as `emoji_id` and `emoji_name`, of which one is null. Discord sends the ID 0
/// for "no custom emoji".
fn forum_emoji(id: Option<u64>, name: Option<&str>) -> Option<PartialEmoji> {
    let id = id.filter(|id| *id != 0);
    let name = name.unwrap_or_default();
    (id.is_some() || !name.is_empty()).then(|| PartialEmoji { id, ..PartialEmoji::new(name) })
}

/// The reverse of [`forum_emoji`].
pub(crate) fn forum_emoji_json(emoji: Option<&PartialEmoji>) -> serde_json::Value {
    let mut payload = JsonMap::new();
    let id = emoji.and_then(|emoji| emoji.id);
    payload.put("emoji_id", id.map(|id| id.to_string()));
    payload.put("emoji_name", emoji.filter(|_| id.is_none()).map(|emoji| &emoji.name));
    payload.into()
}

impl DefaultReactionData {
    pub(crate) fn emoji(&self) -> Option<PartialEmoji> {
        forum_emoji(self.emoji_id, self.emoji_name.as_deref())
    }
}

/// A tag that can be applied to threads in a [`ForumChannel`].
///
/// ```
/// use discord::ForumTag;
/// let tag = ForumTag::new("Solved").emoji("✅").moderated(true);
/// assert_eq!(tag.to_string(), "Solved");
/// ```
#[derive(Clone, Default)]
#[non_exhaustive]
pub struct ForumTag {
    /// The ID of the tag. 0 if you created it yourself and it is not on Discord yet.
    pub id: u64,
    /// The name, up to 20 characters.
    pub name: String,
    /// Whether only moderators with the `manage_threads` permission can add or remove the tag.
    pub moderated: bool,
    /// The emoji shown next to the name.
    pub emoji: Option<PartialEmoji>,
}

impl ForumTag {
    /// Creates a tag, to pass to a request such as `forum.edit().available_tags(...)`.
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into(), ..Self::default() }
    }

    /// Sets the emoji shown next to the name.
    #[must_use]
    pub fn emoji(mut self, emoji: impl Into<EmojiInputType>) -> Self {
        self.emoji = Some(emoji.into().into());
        self
    }

    /// Sets whether only moderators can add or remove the tag.
    #[must_use]
    pub fn moderated(mut self, moderated: bool) -> Self {
        self.moderated = moderated;
        self
    }

    pub(crate) fn from_data(data: &ForumTagData) -> Self {
        Self {
            id: data.id,
            name: data.name.clone(),
            moderated: data.moderated,
            emoji: forum_emoji(data.emoji_id, data.emoji_name.as_deref()),
        }
    }

    /// Converts to Discord's JSON.
    pub fn to_dict(&self) -> serde_json::Value {
        let mut payload = forum_emoji_json(self.emoji.as_ref());
        payload["name"] = self.name.as_str().into();
        payload["moderated"] = self.moderated.into();
        if self.id != 0 {
            payload["id"] = self.id.to_string().into();
        }
        payload
    }
}
impl fmt::Display for ForumTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}
impl fmt::Debug for ForumTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { id, name, moderated, emoji } = self;
        write!(f, "<ForumTag id={id} name={name:?} emoji={emoji:?} moderated={moderated}>")
    }
}
handle!(@id ForumTag);

/// Any channel object, with the fields of every channel type.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct ChannelPayload {
    #[serde(deserialize_with = "internal::id")]
    pub(crate) id: u64,
    #[serde(rename = "type")]
    pub(crate) kind: ChannelType,
    #[serde(deserialize_with = "internal::opt_id")]
    pub(crate) guild_id: Option<u64>,
    #[serde(deserialize_with = "internal::nullable")]
    pub(crate) name: Option<String>,
    #[serde(deserialize_with = "internal::nullable")]
    pub(crate) position: i32,
    #[serde(deserialize_with = "internal::lenient")]
    pub(crate) permission_overwrites: Vec<OverwriteData>,
    #[serde(deserialize_with = "internal::opt_id")]
    pub(crate) parent_id: Option<u64>,
    #[serde(deserialize_with = "internal::nullable")]
    pub(crate) nsfw: bool,
    pub(crate) topic: Option<String>,
    #[serde(deserialize_with = "internal::opt_id")]
    pub(crate) last_message_id: Option<u64>,
    #[serde(deserialize_with = "internal::nullable")]
    pub(crate) rate_limit_per_user: u32,
    #[serde(deserialize_with = "internal::nullable")]
    pub(crate) bitrate: u32,
    #[serde(deserialize_with = "internal::nullable")]
    pub(crate) user_limit: u32,
    pub(crate) rtc_region: Option<String>,
    pub(crate) video_quality_mode: Option<VideoQualityMode>,
    pub(crate) default_auto_archive_duration: Option<u32>,
    #[serde(deserialize_with = "internal::nullable")]
    pub(crate) default_thread_rate_limit_per_user: u32,
    #[serde(deserialize_with = "internal::bits")]
    pub(crate) flags: u64,
    #[serde(deserialize_with = "internal::lenient")]
    pub(crate) available_tags: Vec<ForumTagData>,
    pub(crate) default_reaction_emoji: Option<DefaultReactionData>,
    pub(crate) default_sort_order: Option<crate::enums::ForumOrderType>,
    pub(crate) default_forum_layout: Option<crate::enums::ForumLayoutType>,
    pub(crate) recipients: Vec<UserData>,
    pub(crate) icon: Option<crate::asset::AssetHash>,
    #[serde(deserialize_with = "internal::opt_id")]
    pub(crate) owner_id: Option<u64>,
}

/// What every channel in a guild has in common.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct GuildChannelData {
    pub(crate) object: Object,
    /// The name of the channel.
    pub name: String,
    /// The position in the channel list. Use `sorted` to break ties.
    pub position: i32,
    /// The category the channel is in.
    pub category_id: Option<u64>,
    /// Whether the channel is age-restricted.
    pub nsfw: bool,
    pub(crate) kind: ChannelType,
    pub(crate) flags: u64,
    pub(crate) overwrites: Box<[OverwriteData]>,
}

impl Deref for GuildChannelData {
    type Target = Object;
    fn deref(&self) -> &Object {
        &self.object
    }
}

macro_rules! channel_data {
    ($(#[$m:meta])* $name:ident { $( $(#[$fm:meta])* $v:vis $f:ident: $t:ty = $e:expr, )* } from $p:ident) => {
        $(#[$m])*
        #[derive(Clone, Debug, PartialEq)]
        #[non_exhaustive]
        pub struct $name { pub(crate) common: GuildChannelData, $( $(#[$fm])* $v $f: $t, )* }
        impl Deref for $name { type Target = GuildChannelData; fn deref(&self) -> &GuildChannelData { &self.common } }
        impl From<ChannelPayload> for $name {
            fn from($p: ChannelPayload) -> Self {
                Self { $( $f: $e, )* common: GuildChannelData {
                    object: Object::new($p.id), name: $p.name.unwrap_or_default(), position: $p.position, category_id: $p.parent_id,
                    nsfw: $p.nsfw, kind: $p.kind, flags: $p.flags, overwrites: $p.permission_overwrites.into_boxed_slice(),
                } }
            }
        }
    };
}

channel_data! {
    /// What is stored about a [`TextChannel`].
    TextChannelData {
        /// The topic of the channel.
        pub topic: Option<String> = p.topic,
        /// How many seconds members have to wait between messages.
        pub slowmode_delay: u32 = p.rate_limit_per_user,
        /// How many minutes until new threads are archived, by default.
        pub default_auto_archive_duration: u32 = p.default_auto_archive_duration.unwrap_or(1440),
        /// The slowmode delay of new threads.
        pub default_thread_slowmode_delay: u32 = p.default_thread_rate_limit_per_user,
        pub(crate) last_message_id: AtomicId = AtomicId::new(p.last_message_id),
    } from p
}
channel_data! {
    /// What is stored about a [`VoiceChannel`].
    VoiceChannelData {
        /// The audio bitrate in bits per second.
        pub bitrate: u32 = p.bitrate,
        /// How many users fit in the channel. 0 means no limit.
        pub user_limit: u32 = p.user_limit,
        /// How many seconds members have to wait between messages.
        pub slowmode_delay: u32 = p.rate_limit_per_user,
        /// The region of the voice server, or `None` for automatic.
        pub rtc_region: Option<String> = p.rtc_region,
        /// The camera quality of participants.
        pub video_quality_mode: VideoQualityMode = p.video_quality_mode.unwrap_or(VideoQualityMode::Auto),
        pub(crate) last_message_id: AtomicId = AtomicId::new(p.last_message_id),
    } from p
}
channel_data! {
    /// What is stored about a [`StageChannel`].
    StageChannelData {
        /// The topic of the channel.
        pub topic: Option<String> = p.topic,
        /// The audio bitrate in bits per second.
        pub bitrate: u32 = p.bitrate,
        /// How many users fit in the channel. 0 means no limit.
        pub user_limit: u32 = p.user_limit,
        /// How many seconds members have to wait between messages.
        pub slowmode_delay: u32 = p.rate_limit_per_user,
        /// The region of the voice server, or `None` for automatic.
        pub rtc_region: Option<String> = p.rtc_region,
        /// The camera quality of participants.
        pub video_quality_mode: VideoQualityMode = p.video_quality_mode.unwrap_or(VideoQualityMode::Auto),
        pub(crate) last_message_id: AtomicId = AtomicId::new(p.last_message_id),
    } from p
}
channel_data! {
    /// What is stored about a [`CategoryChannel`].
    CategoryChannelData {} from p
}
channel_data! {
    /// What is stored about a [`ForumChannel`].
    ForumChannelData {
        /// The guidelines of the forum.
        pub topic: Option<String> = p.topic,
        /// How many seconds members have to wait between creating threads.
        pub slowmode_delay: u32 = p.rate_limit_per_user,
        /// How many minutes until new threads are archived, by default.
        pub default_auto_archive_duration: u32 = p.default_auto_archive_duration.unwrap_or(1440),
        /// The slowmode delay of new threads.
        pub default_thread_slowmode_delay: u32 = p.default_thread_rate_limit_per_user,
        /// How threads are laid out by default.
        pub default_layout: crate::enums::ForumLayoutType = p.default_forum_layout.unwrap_or_default(),
        /// How threads are sorted by default.
        pub default_sort_order: Option<crate::enums::ForumOrderType> = p.default_sort_order,
        pub(crate) default_reaction_emoji: Option<DefaultReactionData> = p.default_reaction_emoji,
        pub(crate) available_tags: Box<[ForumTagData]> = p.available_tags.into_boxed_slice(),
        pub(crate) last_message_id: AtomicId = AtomicId::new(p.last_message_id),
    } from p
}

macro_rules! guild_channels {
    ($($(#[$m:meta])* $variant:ident($name:ident => $data:ident)),* $(,)?) => {
        $(
            $(#[$m])*
            #[derive(Clone)]
            pub struct $name {
                /// The guild the channel belongs to.
                pub guild: Guild,
                pub(crate) data: Arc<$data>,
            }
            handle!($name => $data);
            impl fmt::Display for $name {
                fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str(&self.name) }
            }
            impl fmt::Debug for $name {
                fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    write!(f, "<{} id={} name={:?} position={} nsfw={} category_id={:?}>",
                        stringify!($name), self.id, self.name, self.position, self.nsfw, self.category_id)
                }
            }
            impl From<$name> for GuildChannel { fn from(c: $name) -> Self { Self::$variant(c) } }
            impl From<$name> for Channel { fn from(c: $name) -> Self { Self::$variant(c) } }
        )*

        /// The cached form of a guild channel, without its guild.
        #[derive(Clone, Debug)]
        pub(crate) enum GuildChannelKind { $($variant(Arc<$data>)),* }

        impl GuildChannelKind {
            pub(crate) fn with_guild(&self, guild: &Guild) -> GuildChannel {
                match self { $( Self::$variant(data) => GuildChannel::$variant($name { guild: guild.clone(), data: data.clone() }) ),* }
            }
        }
        impl Deref for GuildChannelKind {
            type Target = GuildChannelData;
            fn deref(&self) -> &GuildChannelData { match self { $( Self::$variant(data) => data ),* } }
        }

        /// Any channel in a guild, except threads.
        ///
        /// Dereferences to [`GuildChannelData`], so `channel.id` and `channel.name` work without matching.
        #[derive(Clone)]
        #[non_exhaustive]
        pub enum GuildChannel { $( $(#[$m])* $variant($name) ),* }

        impl GuildChannel {
            /// The guild the channel belongs to.
            pub fn guild(&self) -> &Guild { match self { $( Self::$variant(c) => &c.guild ),* } }
        }
        impl Deref for GuildChannel {
            type Target = GuildChannelData;
            fn deref(&self) -> &GuildChannelData { match self { $( Self::$variant(c) => c ),* } }
        }
        handle!(@id GuildChannel);
        impl fmt::Display for GuildChannel {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str(&self.name) }
        }
        impl fmt::Debug for GuildChannel {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { match self { $( Self::$variant(c) => c.fmt(f) ),* } }
        }

        /// Any channel: one in a guild, a thread or a private channel. This is what
        /// `Client::get_channel` finds.
        #[derive(Clone)]
        #[non_exhaustive]
        pub enum Channel {
            $( $(#[$m])* $variant($name), )*
            /// A thread.
            Thread(Thread),
            /// A direct message.
            DM(DMChannel),
            /// A group direct message.
            Group(GroupChannel),
        }
        impl Channel {
            /// The name of the channel's type, for messages to the user.
            pub(crate) fn kind_name(&self) -> &'static str {
                match self {
                    $( Self::$variant(_) => stringify!($name), )*
                    Self::Thread(_) => "Thread",
                    Self::DM(_) => "DMChannel",
                    Self::Group(_) => "GroupChannel",
                }
            }
        }
        impl Deref for Channel {
            type Target = Object;
            fn deref(&self) -> &Object {
                match self { $( Self::$variant(c) => c, )* Self::Thread(c) => c, Self::DM(c) => c, Self::Group(c) => c }
            }
        }
        handle!(@id Channel);
        impl fmt::Debug for Channel {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                match self { $( Self::$variant(c) => c.fmt(f), )* Self::Thread(c) => c.fmt(f), Self::DM(c) => c.fmt(f), Self::Group(c) => c.fmt(f) }
            }
        }
        impl From<GuildChannel> for Channel {
            fn from(c: GuildChannel) -> Self { match c { $( GuildChannel::$variant(c) => Self::$variant(c) ),* } }
        }
    };
}

guild_channels! {
    /// A text or news channel.
    Text(TextChannel => TextChannelData),
    /// A voice channel.
    Voice(VoiceChannel => VoiceChannelData),
    /// A stage channel.
    Stage(StageChannel => StageChannelData),
    /// A category.
    Category(CategoryChannel => CategoryChannelData),
    /// A forum or media channel.
    Forum(ForumChannel => ForumChannelData),
}

/// A voice or stage channel, as the place where members are connected.
#[derive(Clone)]
pub enum VocalGuildChannel {
    /// A voice channel.
    Voice(VoiceChannel),
    /// A stage channel.
    Stage(StageChannel),
}
impl Deref for VocalGuildChannel {
    type Target = GuildChannelData;
    fn deref(&self) -> &GuildChannelData {
        match self {
            Self::Voice(channel) => channel,
            Self::Stage(channel) => channel,
        }
    }
}
handle!(@id VocalGuildChannel);
impl fmt::Display for VocalGuildChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}
impl fmt::Debug for VocalGuildChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Voice(channel) => channel.fmt(f),
            Self::Stage(channel) => channel.fmt(f),
        }
    }
}
impl From<VoiceChannel> for VocalGuildChannel {
    fn from(channel: VoiceChannel) -> Self {
        Self::Voice(channel)
    }
}
impl From<StageChannel> for VocalGuildChannel {
    fn from(channel: StageChannel) -> Self {
        Self::Stage(channel)
    }
}
impl From<VocalGuildChannel> for GuildChannel {
    fn from(channel: VocalGuildChannel) -> Self {
        match channel {
            VocalGuildChannel::Voice(channel) => channel.into(),
            VocalGuildChannel::Stage(channel) => channel.into(),
        }
    }
}
impl crate::abc::GuildChannel for VocalGuildChannel {
    fn guild(&self) -> &Guild {
        match self {
            Self::Voice(channel) => &channel.guild,
            Self::Stage(channel) => &channel.guild,
        }
    }
    fn channel_data(&self) -> &GuildChannelData {
        self
    }
    fn from_guild_channel(channel: GuildChannel) -> Option<Self> {
        match channel {
            GuildChannel::Voice(channel) => Some(Self::Voice(channel)),
            GuildChannel::Stage(channel) => Some(Self::Stage(channel)),
            _ => None,
        }
    }
}

impl GuildChannelKind {
    /// Picks the right type, or `None` for types that do not live in a guild or are unknown.
    pub(crate) fn from_payload(payload: ChannelPayload) -> Option<Self> {
        Some(match payload.kind {
            ChannelType::Text | ChannelType::News => Self::Text(Arc::new(payload.into())),
            ChannelType::Voice => Self::Voice(Arc::new(payload.into())),
            ChannelType::StageVoice => Self::Stage(Arc::new(payload.into())),
            ChannelType::Category => Self::Category(Arc::new(payload.into())),
            ChannelType::Forum | ChannelType::Media => Self::Forum(Arc::new(payload.into())),
            _ => return None,
        })
    }

    pub(crate) fn last_message_id(&self) -> Option<&AtomicId> {
        match self {
            Self::Text(c) => Some(&c.last_message_id),
            Self::Voice(c) => Some(&c.last_message_id),
            Self::Stage(c) => Some(&c.last_message_id),
            Self::Forum(c) => Some(&c.last_message_id),
            Self::Category(_) => None,
        }
    }
}

/// What is stored about a [`DMChannel`].
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct DMChannelData {
    pub(crate) object: Object,
    pub(crate) recipients: Vec<Arc<UserData>>,
}

/// A direct message channel.
#[derive(Clone)]
pub struct DMChannel {
    pub(crate) state: State,
    pub(crate) data: Arc<DMChannelData>,
}
impl Deref for DMChannel {
    type Target = Object;
    fn deref(&self) -> &Object {
        &self.data.object
    }
}
handle!(@id DMChannel);

impl DMChannel {
    /// The users in the channel, not including the bot.
    pub fn recipients(&self) -> Vec<User> {
        self.data.recipients.iter().map(|user| User::new(&self.state, user.clone())).collect()
    }

    /// The other user, if known.
    pub fn recipient(&self) -> Option<User> {
        self.data.recipients.first().map(|user| User::new(&self.state, user.clone()))
    }
}
impl fmt::Debug for DMChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<DMChannel id={} recipients={:?}>", self.id, self.recipients())
    }
}

/// What is stored about a [`GroupChannel`].
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct GroupChannelData {
    pub(crate) object: Object,
    /// The name of the group, if it has one.
    pub name: Option<String>,
    /// The ID of the user who owns the group.
    pub owner_id: Option<u64>,
    pub(crate) icon: Option<crate::asset::AssetHash>,
    pub(crate) recipients: Vec<Arc<UserData>>,
}
impl Deref for GroupChannelData {
    type Target = Object;
    fn deref(&self) -> &Object {
        &self.object
    }
}

/// A group direct message channel.
#[derive(Clone)]
pub struct GroupChannel {
    pub(crate) state: State,
    pub(crate) data: Arc<GroupChannelData>,
}
handle!(GroupChannel => GroupChannelData);

impl fmt::Debug for GroupChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<GroupChannel id={} name={:?}>", self.id, self.name)
    }
}

/// A channel of which only the ID is known. Messages can still be sent to it.
#[derive(Clone)]
pub struct PartialMessageable {
    pub(crate) state: State,
    pub(crate) object: Object,
    /// The guild the channel belongs to, if known.
    pub guild_id: Option<u64>,
    /// The type of channel, if known.
    pub type_: Option<ChannelType>,
}
impl Deref for PartialMessageable {
    type Target = Object;
    fn deref(&self) -> &Object {
        &self.object
    }
}
handle!(@id PartialMessageable);
impl fmt::Debug for PartialMessageable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<PartialMessageable id={} type={:?}>", self.id, self.type_)
    }
}

/// Any channel that messages can be sent to. This is the type of `message.channel`.
///
/// Dereferences to [`Object`], so `channel.id` works without matching.
#[derive(Clone)]
#[non_exhaustive]
pub enum MessageableChannel {
    /// A text or news channel.
    Text(TextChannel),
    /// A voice channel.
    Voice(VoiceChannel),
    /// A stage channel.
    Stage(StageChannel),
    /// A thread.
    Thread(Thread),
    /// A direct message.
    DM(DMChannel),
    /// A group direct message.
    Group(GroupChannel),
    /// A channel that is not in the cache.
    Partial(PartialMessageable),
}

macro_rules! messageable_channel {
    ($($variant:ident($name:ident)),*) => {
        impl Deref for MessageableChannel {
            type Target = Object;
            fn deref(&self) -> &Object { match self { $( Self::$variant(c) => c ),* } }
        }
        impl fmt::Debug for MessageableChannel {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { match self { $( Self::$variant(c) => c.fmt(f) ),* } }
        }
        $( impl From<$name> for MessageableChannel { fn from(c: $name) -> Self { Self::$variant(c) } } )*
    };
}
messageable_channel!(
    Text(TextChannel),
    Voice(VoiceChannel),
    Stage(StageChannel),
    Thread(Thread),
    DM(DMChannel),
    Group(GroupChannel),
    Partial(PartialMessageable)
);
handle!(@id MessageableChannel);

impl MessageableChannel {
    pub(crate) fn state(&self) -> &State {
        match self {
            Self::Text(c) => &c.guild.state,
            Self::Voice(c) => &c.guild.state,
            Self::Stage(c) => &c.guild.state,
            Self::Thread(c) => &c.guild.state,
            Self::DM(c) => &c.state,
            Self::Group(c) => &c.state,
            Self::Partial(c) => &c.state,
        }
    }

    /// The guild the channel belongs to, if it is a guild channel in the cache.
    pub fn guild(&self) -> Option<Guild> {
        match self {
            Self::Text(c) => Some(c.guild.clone()),
            Self::Voice(c) => Some(c.guild.clone()),
            Self::Stage(c) => Some(c.guild.clone()),
            Self::Thread(c) => Some(c.guild.clone()),
            Self::Partial(c) => c.state.get_guild(c.guild_id?),
            Self::DM(_) | Self::Group(_) => None,
        }
    }
}

impl TryFrom<Channel> for MessageableChannel {
    type Error = Channel;
    fn try_from(channel: Channel) -> Result<Self, Channel> {
        Ok(match channel {
            Channel::Text(c) => Self::Text(c),
            Channel::Voice(c) => Self::Voice(c),
            Channel::Stage(c) => Self::Stage(c),
            Channel::Thread(c) => Self::Thread(c),
            Channel::DM(c) => Self::DM(c),
            Channel::Group(c) => Self::Group(c),
            other => return Err(other),
        })
    }
}

impl Channel {
    pub(crate) fn state(&self) -> &State {
        match self {
            Self::Text(c) => &c.guild.state,
            Self::Voice(c) => &c.guild.state,
            Self::Stage(c) => &c.guild.state,
            Self::Category(c) => &c.guild.state,
            Self::Forum(c) => &c.guild.state,
            Self::Thread(c) => &c.guild.state,
            Self::DM(c) => &c.state,
            Self::Group(c) => &c.state,
        }
    }
}

impl Channel {
    /// The guild of the channel, or `None` for private channels.
    pub fn guild(&self) -> Option<&Guild> {
        match self {
            Self::Text(c) => Some(&c.guild),
            Self::Voice(c) => Some(&c.guild),
            Self::Stage(c) => Some(&c.guild),
            Self::Category(c) => Some(&c.guild),
            Self::Forum(c) => Some(&c.guild),
            Self::Thread(c) => Some(&c.guild),
            Self::DM(_) | Self::Group(_) => None,
        }
    }
}

macro_rules! guild_channel_traits {
    ($($variant:ident($name:ident)),*) => { $(
        impl crate::abc::GuildChannel for $name {
            fn guild(&self) -> &Guild { &self.guild }
            fn channel_data(&self) -> &GuildChannelData { &self.data }
            fn from_guild_channel(channel: GuildChannel) -> Option<Self> {
                match channel { GuildChannel::$variant(channel) => Some(channel), _ => None }
            }
        }
    )*
        /// Fails with the original channel for threads and private channels.
        impl TryFrom<Channel> for GuildChannel {
            type Error = Channel;
            fn try_from(channel: Channel) -> Result<Self, Channel> {
                match channel { $( Channel::$variant(c) => Ok(Self::$variant(c)), )* other => Err(other) }
            }
        }
        impl GuildChannel {
            /// The form in which the cache stores the channel.
            pub(crate) fn to_cached(&self) -> GuildChannelKind {
                match self { $( Self::$variant(c) => GuildChannelKind::$variant(c.data.clone()) ),* }
            }
        }
    };
}
guild_channel_traits!(
    Text(TextChannel),
    Voice(VoiceChannel),
    Stage(StageChannel),
    Category(CategoryChannel),
    Forum(ForumChannel)
);
impl crate::abc::GuildChannel for GuildChannel {
    fn guild(&self) -> &Guild {
        self.guild()
    }
    fn channel_data(&self) -> &GuildChannelData {
        self
    }
    fn from_guild_channel(channel: GuildChannel) -> Option<Self> {
        Some(channel)
    }
}

impl GuildChannelData {
    /// The type of the channel.
    pub fn type_(&self) -> ChannelType {
        self.kind
    }

    /// Whether the channel is age-restricted.
    pub fn is_nsfw(&self) -> bool {
        self.nsfw
    }
}

impl TextChannelData {
    /// Whether this is a news channel, also called an announcement channel.
    pub fn is_news(&self) -> bool {
        self.common.kind == ChannelType::News
    }
}

impl ForumChannelData {
    /// The flags of the forum.
    pub fn flags(&self) -> ChannelFlags {
        ChannelFlags::from_value(self.common.flags as _)
    }

    /// Whether this is a media channel, which is a forum made for images and videos.
    pub fn is_media(&self) -> bool {
        self.common.kind == ChannelType::Media
    }

    /// The tags that threads in the forum can have.
    pub fn available_tags(&self) -> Vec<ForumTag> {
        self.available_tags.iter().map(ForumTag::from_data).collect()
    }

    /// Looks up a tag by its ID.
    pub fn get_tag(&self, tag_id: u64) -> Option<ForumTag> {
        self.available_tags.iter().find(|tag| tag.id == tag_id).map(ForumTag::from_data)
    }

    /// The emoji that is offered as the first reaction to a thread.
    pub fn default_reaction_emoji(&self) -> Option<PartialEmoji> {
        self.default_reaction_emoji.as_ref()?.emoji()
    }
}

macro_rules! message_channels {
    ($($name:ident),*) => { $( impl $name {
        /// The ID of the last message that was sent, which may have been deleted since.
        pub fn last_message_id(&self) -> Option<u64> {
            self.data.last_message_id.get()
        }

        /// The last message, if it is cached.
        pub fn last_message(&self) -> Option<Message> {
            self.guild.state.get_message(self.last_message_id()?)
        }

        /// Refers to a message in the channel without fetching it.
        pub fn get_partial_message(&self, message_id: u64) -> PartialMessage {
            PartialMessage::from_channel(self.clone().into(), message_id)
        }
    } )* };
}
message_channels!(TextChannel, VoiceChannel, StageChannel);

macro_rules! private_channels {
    ($($name:ident),*) => { $( impl $name {
        /// When the channel was created.
        pub fn created_at(&self) -> DateTime {
            snowflake_time(self.id)
        }

        /// Refers to a message in the channel without fetching it.
        pub fn get_partial_message(&self, message_id: u64) -> PartialMessage {
            PartialMessage::from_channel(self.clone().into(), message_id)
        }
    } )* };
}
private_channels!(DMChannel, GroupChannel, PartialMessageable);

macro_rules! thread_parents {
    ($($name:ident),*) => { $( impl $name {
        /// The cached members who can see the channel.
        pub fn members(&self) -> Vec<Member> {
            members_who_can_read(&self.guild, self)
        }

        /// The cached threads of the channel.
        pub fn threads(&self) -> Vec<Thread> {
            let mut threads = self.guild.threads();
            threads.retain(|thread| thread.parent_id == self.id);
            threads
        }
    } )* };
}
thread_parents!(TextChannel, ForumChannel);

impl TextChannel {
    /// Looks up a thread in the cache.
    pub fn get_thread(&self, thread_id: u64) -> Option<Thread> {
        self.guild.get_thread(thread_id)
    }
}

impl ForumChannel {
    /// Looks up a thread of the forum in the cache.
    pub fn get_thread(&self, thread_id: u64) -> Option<Thread> {
        self.guild.get_thread(thread_id).filter(|thread| thread.parent_id == self.id)
    }

    /// The ID of the last thread that was created, which may have been deleted since.
    pub fn last_message_id(&self) -> Option<u64> {
        self.data.last_message_id.get()
    }
}

macro_rules! vocal_channels {
    ($($name:ident),*) => { $( impl $name {
        /// The cached members who are connected to the channel.
        pub fn members(&self) -> Vec<Member> {
            self.voice_states().keys().filter_map(|id| self.guild.get_member(*id)).collect()
        }

        /// The voice states of the people in the channel, by user ID. Unlike [`members`](Self::members)
        /// this includes those who are not cached.
        pub fn voice_states(&self) -> HashMap<u64, VoiceState> {
            let store = self.guild.store.read();
            let here = store.voice_states.iter().filter(|(_, state)| state.channel_id == Some(self.id));
            here.map(|(id, state)| (*id, VoiceState::new(&self.guild, state.clone()))).collect()
        }
    } )* };
}
vocal_channels!(VoiceChannel, StageChannel);

impl StageChannel {
    fn members_by_state(&self, check: impl Fn(&VoiceState) -> bool) -> Vec<Member> {
        let states = self.voice_states();
        let matching = states.iter().filter(|(_, state)| check(state));
        matching.filter_map(|(id, _)| self.guild.get_member(*id)).collect()
    }

    /// The members who asked to speak.
    pub fn requesting_to_speak(&self) -> Vec<Member> {
        self.members_by_state(|state| state.requested_to_speak_at.is_some())
    }

    /// The members who can speak.
    pub fn speakers(&self) -> Vec<Member> {
        self.members_by_state(|state| !state.suppress && state.requested_to_speak_at.is_none())
    }

    /// The members who only listen.
    pub fn listeners(&self) -> Vec<Member> {
        self.members_by_state(|state| state.suppress)
    }

    /// The connected members who moderate the stage, which takes the permissions in
    /// [`Permissions::stage_moderator`].
    pub fn moderators(&self) -> Vec<Member> {
        let required = Permissions::stage_moderator();
        let mut members = self.members();
        members.retain(|member| self.permissions_for(member).is_superset(&required));
        members
    }
}

impl CategoryChannel {
    fn children<T>(&self, choose: impl Fn(GuildChannel) -> Option<T>) -> Vec<T> {
        let mut channels: Vec<_> = self.guild.store.read().channels.values().cloned().collect();
        channels.retain(|channel| channel.category_id == Some(self.id));
        channels
            .sort_by_key(|c| (!matches!(c.kind, ChannelType::Text | ChannelType::News), c.position, c.id));
        channels.into_iter().filter_map(|channel| choose(channel.with_guild(&self.guild))).collect()
    }

    /// The channels in the category, with the text channels first.
    pub fn channels(&self) -> Vec<GuildChannel> {
        self.children(Some)
    }

    /// The text channels in the category.
    pub fn text_channels(&self) -> Vec<TextChannel> {
        self.children(|c| if let GuildChannel::Text(c) = c { Some(c) } else { None })
    }

    /// The voice channels in the category.
    pub fn voice_channels(&self) -> Vec<VoiceChannel> {
        self.children(|c| if let GuildChannel::Voice(c) = c { Some(c) } else { None })
    }

    /// The stage channels in the category.
    pub fn stage_channels(&self) -> Vec<StageChannel> {
        self.children(|c| if let GuildChannel::Stage(c) = c { Some(c) } else { None })
    }

    /// The forum channels in the category.
    pub fn forums(&self) -> Vec<ForumChannel> {
        self.children(|c| if let GuildChannel::Forum(c) = c { Some(c) } else { None })
    }
}

impl fmt::Display for DMChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.recipient() {
            Some(user) => write!(f, "Direct Message with {user}"),
            None => f.write_str("Direct Message with Unknown User"),
        }
    }
}

impl DMChannel {
    /// Always [`ChannelType::Private`].
    pub fn type_(&self) -> ChannelType {
        ChannelType::Private
    }

    /// Always `None`: a direct message is not in a guild.
    pub fn guild(&self) -> Option<Guild> {
        None
    }

    /// The URL that opens the channel in the client.
    pub fn jump_url(&self) -> String {
        format!("https://discord.com/channels/@me/{}", self.id)
    }

    /// What anyone can do in a direct message: everything in [`Permissions::text`] except the things that
    /// need a guild.
    pub fn permissions_for(&self, _obj: impl Snowflake) -> Permissions {
        Permissions::dm_permissions()
    }
}

impl fmt::Display for GroupChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<_> = self.data.recipients.iter().map(|user| user.name.as_str()).collect();
        match self.name.as_deref() {
            Some(name) if !name.is_empty() => f.write_str(name),
            _ if names.is_empty() => f.write_str("Unnamed"),
            _ => f.write_str(&names.join(", ")),
        }
    }
}

impl GroupChannel {
    /// Always [`ChannelType::Group`].
    pub fn type_(&self) -> ChannelType {
        ChannelType::Group
    }

    /// Always `None`: a group is not in a guild.
    pub fn guild(&self) -> Option<Guild> {
        None
    }

    /// The users in the group, not including the bot.
    pub fn recipients(&self) -> Vec<User> {
        self.data.recipients.iter().map(|user| User::new(&self.state, user.clone())).collect()
    }

    /// The user who owns the group, if they are in it.
    pub fn owner(&self) -> Option<User> {
        self.recipients().into_iter().find(|user| Some(user.id) == self.owner_id)
    }

    /// The icon, if there is one.
    pub fn icon(&self) -> Option<Asset> {
        let icon = self.data.icon.as_ref()?;
        Some(Asset::from_icon(&self.state.http, self.id, icon, "channel"))
    }

    /// The URL that opens the channel in the client.
    pub fn jump_url(&self) -> String {
        format!("https://discord.com/channels/@me/{}", self.id)
    }

    /// What a user can do in the group. The owner can also remove others, which is `kick_members`.
    pub fn permissions_for(&self, obj: impl Snowflake) -> Permissions {
        let owner = Some(obj.id()) == self.owner_id;
        Permissions::dm_permissions().mention_everyone(true).kick_members(owner)
    }

    /// Leaves the group.
    pub async fn leave(&self) -> Result<()> {
        let route = route!(DELETE "/channels/{channel_id}", channel_id = self.id);
        self.state.http.execute(route).await
    }
}

impl PartialMessageable {
    /// Sets the guild the channel belongs to.
    #[must_use]
    pub fn guild_id(mut self, guild_id: u64) -> Self {
        self.guild_id = Some(guild_id);
        self
    }

    /// Sets the type of the channel.
    #[must_use]
    pub fn type_(mut self, type_: ChannelType) -> Self {
        self.type_ = Some(type_);
        self
    }

    /// The guild, if it is known and cached.
    pub fn guild(&self) -> Option<Guild> {
        self.state.get_guild(self.guild_id?)
    }

    /// The URL that opens the channel in the client.
    pub fn jump_url(&self) -> String {
        match self.guild_id {
            Some(guild_id) => format!("https://discord.com/channels/{guild_id}/{}", self.id),
            None => format!("https://discord.com/channels/@me/{}", self.id),
        }
    }

    /// Text that mentions the channel.
    pub fn mention(&self) -> String {
        format!("<#{}>", self.id)
    }

    /// Always [`Permissions::none`], because nothing is known about the channel.
    pub fn permissions_for(&self, _obj: impl Snowflake) -> Permissions {
        Permissions::none()
    }
}
