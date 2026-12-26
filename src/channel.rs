//! Channels.

use std::fmt;
use std::ops::Deref;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Deserialize;

use crate::enums::{ChannelType, VideoQualityMode};
use crate::internal;
use crate::state::State;
use crate::threads::Thread;
use crate::user::{User, UserData};
use crate::{Guild, Object};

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
