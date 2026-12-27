//! The requests that channels can make: creating, editing, moving and purging them.

use std::time::Duration;

use crate::abc::{self, Snowflake, SnowflakeTime};
use crate::channel::*;
use crate::emoji::EmojiInputType;
use crate::enums::{ChannelType, ForumLayoutType, ForumOrderType, VideoQualityMode};
use crate::errors::{Error, Result};
use crate::guild_channel::OverwriteTarget;
use crate::internal::JsonMap;
use crate::message::{Message, MessageData};
use crate::partial_emoji::PartialEmoji;
use crate::state::State;
use crate::threads::Thread;
use crate::utils::{AsyncIterator, IntoNullable, snowflake_time, time_snowflake, utcnow};
use crate::{Guild, PermissionOverwrite};

/// Things that can be passed as the `category` of a channel: a category, its ID, or `None`.
pub trait IntoCategory {
    /// Gets the ID of the category.
    fn into_category(self) -> Option<u64>;
}
macro_rules! into_category {
    ($($t:ty: $v:ident => $e:expr;)*) => { $(
        impl IntoCategory for $t { fn into_category(self) -> Option<u64> { let $v = self; $e } }
    )* };
}
into_category! {
    CategoryChannel: category => Some(category.id);
    &CategoryChannel: category => Some(category.id);
    crate::Object: object => Some(object.id);
    u64: id => Some(id);
    // The only `Option`, so that a plain `None` needs no type.
    Option<CategoryChannel>: category => category.map(|category| category.id);
}

/// The keyword arguments for creating, editing and cloning channels. Most go straight into the payload.
#[derive(Default)]
pub(crate) struct ChannelParams {
    payload: JsonMap,
    category: Option<Option<u64>>,
    position: Option<i32>,
    sync_permissions: bool,
    overwrites: Option<Vec<OverwriteData>>,
    status: Option<Option<String>>,
    news: bool,
    media: bool,
    reason: Option<String>,
}

fn overwrites_json(overwrites: Vec<OverwriteData>) -> Vec<serde_json::Value> {
    overwrites.into_iter().map(OverwriteData::to_json).collect()
}

fn tags_json(tags: impl IntoIterator<Item = ForumTag>) -> Vec<serde_json::Value> {
    tags.into_iter().map(|tag| tag.to_dict()).collect()
}

/// Gives a builder with a `params: ChannelParams` field the keyword arguments that it supports.
macro_rules! channel_setters {
    ($name:ident: $($setter:ident),* $(,)?) => { impl $name { $( channel_setters!(@$setter); )* } };
    (@put $(#[$m:meta])* $name:ident: $t:ty => $key:literal) => {
        $(#[$m])*
        pub fn $name(mut self, $name: $t) -> Self { self.params.payload.put($key, $name); self }
    };
    (@nullable $(#[$m:meta])* $name:ident: $t:ty => $key:literal) => {
        $(#[$m])*
        pub fn $name(mut self, $name: impl IntoNullable<$t>) -> Self {
            self.params.payload.put($key, $name.into_nullable()); self
        }
    };
    (@name) => {
        /// The name of the channel.
        pub fn name(mut self, name: impl Into<String>) -> Self {
            self.params.payload.put("name", name.into()); self
        }
    };
    (@topic) => { channel_setters!(@nullable
        /// The topic, or the guidelines of a forum. `None` removes it.
        topic: String => "topic"); };
    (@nsfw) => { channel_setters!(@put
        /// Whether the channel is age-restricted.
        nsfw: bool => "nsfw"); };
    (@slowmode_delay) => { channel_setters!(@put
        /// How many seconds members have to wait between messages, or between threads in a forum. At most
        /// 21600; 0 turns it off.
        slowmode_delay: u32 => "rate_limit_per_user"); };
    (@bitrate) => { channel_setters!(@put
        /// The audio bitrate in bits per second.
        bitrate: u32 => "bitrate"); };
    (@user_limit) => { channel_setters!(@put
        /// How many users fit in the channel. 0 means no limit.
        user_limit: u32 => "user_limit"); };
    (@rtc_region) => { channel_setters!(@nullable
        /// The region of the voice server. `None` means automatic.
        rtc_region: String => "rtc_region"); };
    (@video_quality_mode) => { channel_setters!(@put
        /// The camera quality of participants.
        video_quality_mode: VideoQualityMode => "video_quality_mode"); };
    (@default_auto_archive_duration) => { channel_setters!(@put
        /// After how many minutes without activity new threads are archived, unless they say otherwise:
        /// 60, 1440, 4320 or 10080.
        default_auto_archive_duration: u32 => "default_auto_archive_duration"); };
    (@default_thread_slowmode_delay) => { channel_setters!(@put
        /// The slowmode delay that new threads start with, in seconds.
        default_thread_slowmode_delay: u32 => "default_thread_rate_limit_per_user"); };
    (@default_layout) => { channel_setters!(@put
        /// How threads are laid out by default. Media channels do not have this.
        default_layout: ForumLayoutType => "default_forum_layout"); };
    (@default_sort_order) => { channel_setters!(@nullable
        /// How threads are sorted by default. `None` removes the setting.
        default_sort_order: ForumOrderType => "default_sort_order"); };
    (@default_reaction_emoji) => {
        /// The emoji shown on the button for reacting to a thread. `None` removes it.
        pub fn default_reaction_emoji(mut self, default_reaction_emoji: impl IntoNullable<PartialEmoji>) -> Self {
            let emoji = default_reaction_emoji.into_nullable();
            self.params.payload.put("default_reaction_emoji", emoji.map(|emoji| forum_emoji_json(Some(&emoji))));
            self
        }
    };
    (@available_tags) => {
        /// The tags that threads can have. This replaces all of them, so start with the existing ones:
        /// `forum.available_tags()`.
        pub fn available_tags(mut self, available_tags: impl IntoIterator<Item = ForumTag>) -> Self {
            self.params.payload.put("available_tags", tags_json(available_tags)); self
        }
    };
    (@type_) => { channel_setters!(@put
        /// The new type. Discord can only convert between text and news channels, and only in guilds
        /// with the `NEWS` feature.
        type_: ChannelType => "type"); };
    (@position) => {
        /// The position in the channel list, starting at 0.
        pub fn position(mut self, position: i32) -> Self { self.params.position = Some(position); self }
    };
    (@category) => {
        /// The category to put the channel in. `None` takes it out of its category.
        pub fn category(mut self, category: impl IntoCategory) -> Self {
            self.params.category = Some(category.into_category()); self
        }
    };
    (@sync_permissions) => {
        /// Whether to copy the overwrites of the category, whether it is a new one or not.
        pub fn sync_permissions(mut self, sync_permissions: bool) -> Self {
            self.params.sync_permissions = sync_permissions; self
        }
    };
    (@overwrites) => {
        /// The permission overwrites of the channel. This replaces all of them.
        ///
        /// See [`OverwriteTarget`] for an example.
        pub fn overwrites(
            mut self, overwrites: impl IntoIterator<Item = (OverwriteTarget, PermissionOverwrite)>,
        ) -> Self {
            let overwrites = overwrites.into_iter().map(|(target, o)| OverwriteData::new(&target, o));
            self.params.overwrites = Some(overwrites.collect()); self
        }
    };
    (@status) => {
        /// The status shown below the channel, at most 500 characters. `None` removes it.
        pub fn status(mut self, status: impl IntoNullable<String>) -> Self {
            self.params.status = Some(status.into_nullable()); self
        }
    };
    (@news) => {
        /// Whether to create a news channel, which others can follow. Needs the `NEWS` guild feature.
        pub fn news(mut self, news: bool) -> Self { self.params.news = news; self }
    };
    (@media) => {
        /// Whether to create a media channel, which is a forum for pictures and videos.
        pub fn media(mut self, media: bool) -> Self { self.params.media = media; self }
    };
    (@reason) => {
        /// The reason shown in the audit log.
        pub fn reason(mut self, reason: impl Into<String>) -> Self {
            self.params.reason = Some(reason.into()); self
        }
    };
}

// ---------------------------------------------------------------------------------------------------
// Editing
// ---------------------------------------------------------------------------------------------------

/// Changes the position of a channel by renumbering all channels of its kind.
async fn set_position(
    channel: &GuildChannel,
    position: i32,
    category: Option<Option<u64>>,
    sync_permissions: bool,
    reason: Option<String>,
) -> Result<()> {
    if position < 0 {
        return Err(Error::value("Channel position cannot be less than 0."));
    }
    let bucket = channel.sorting_bucket();
    let mut channels = channel.guild().channels();
    channels.retain(|c| c.sorting_bucket() == bucket);
    let Some(index) = channels.iter().position(|c| c.id == channel.id) else { return Ok(()) };
    channels.remove(index);
    let index = channels.iter().position(|c| c.position >= position).unwrap_or(channels.len());
    channels.insert(index, channel.clone());
    send_positions(channel, &channels, category, sync_permissions, reason).await
}

async fn send_positions(
    moved: &GuildChannel,
    channels: &[GuildChannel],
    category: Option<Option<u64>>,
    sync_permissions: bool,
    reason: Option<String>,
) -> Result<()> {
    let positions: Vec<_> = channels
        .iter()
        .enumerate()
        .map(|(index, channel)| {
            let mut entry = JsonMap::new();
            entry.put("id", channel.id.to_string()).put("position", index);
            if let Some(parent) = category.filter(|_| channel.id == moved.id) {
                entry.put("parent_id", parent.map(|id| id.to_string()));
                entry.put("lock_permissions", sync_permissions);
            }
            serde_json::Value::from(entry)
        })
        .collect();
    let guild = moved.guild();
    let route = route!(PATCH "/guilds/{guild_id}/channels", guild_id = guild.id);
    let body = serde_json::Value::from(positions);
    guild.state.http.execute(route.body(body).reason(reason)).await
}

/// `GuildChannel._edit`: returns nothing if only the position changed.
async fn edit(channel: GuildChannel, params: ChannelParams) -> Result<Option<GuildChannel>> {
    let ChannelParams { mut payload, category, position, sync_permissions, mut overwrites, .. } = params;
    let (status, reason) = (params.status, params.reason);
    let guild = channel.guild();
    if let Some(position) = position {
        set_position(&channel, position, category, sync_permissions, reason.clone()).await?;
    } else {
        if sync_permissions && overwrites.is_none() {
            let category = category.unwrap_or(channel.category_id).and_then(|id| guild.get_channel(id));
            overwrites = category.map(|category| category.sorted_overwrites(guild.id));
        }
        if let Some(parent) = category {
            payload.put("parent_id", parent.map(|id| id.to_string()));
        }
    }
    payload.opt("permission_overwrites", &overwrites.map(overwrites_json));
    if let Some(status) = status {
        let route = route!(PUT "/channels/{channel_id}/voice-status", channel_id = channel.id);
        let body = serde_json::json!({ "status": status });
        guild.state.http.execute(route.body(body).reason(reason.clone())).await?;
    }
    if payload.is_empty() {
        return Ok(None);
    }
    let route = route!(PATCH "/channels/{channel_id}", channel_id = channel.id);
    let payload = guild.state.http.request(route.body(payload).reason(reason)).await?;
    guild_channel(guild, payload).map(Some)
}

/// Attaches a channel object to its guild. Fails for types that this version does not know.
pub(crate) fn guild_channel(guild: &Guild, payload: ChannelPayload) -> Result<GuildChannel> {
    let (kind, id) = (payload.kind, payload.id);
    GuildChannelKind::from_payload(payload)
        .map(|channel| channel.with_guild(guild))
        .ok_or_else(|| unknown_type(kind, id))
}

pub(crate) fn unknown_type(kind: ChannelType, id: u64) -> Error {
    Error::InvalidData(format!("Unknown channel type {} for channel ID {id}.", kind.value()))
}

/// Turns the general enum into the type that the caller expects.
fn downcast<C: abc::GuildChannel>(channel: GuildChannel) -> Result<C> {
    let (kind, id) = (channel.type_(), channel.id);
    C::from_guild_channel(channel)
        .ok_or_else(|| Error::InvalidData(format!("Unexpected channel type {kind} for channel ID {id}.")))
}

macro_rules! edit_builders {
    ($( $name:ident($channel:ident): $($setter:ident),*; )*) => { $(
        builder! {
            #[doc = concat!("The request made by [`", stringify!($channel), "::edit`].")]
            pub struct $name => Option<$channel> { [channel: $channel, params: ChannelParams] }
        }
        channel_setters!($name: $($setter),*, reason);
        impl $name {
            async fn run(self) -> Result<Option<$channel>> {
                edit(self.channel.into(), self.params).await?.map(downcast).transpose()
            }
        }
        impl $channel {
            /// Edits the channel. Needs the `manage_channels` permission.
            ///
            /// Returns the edited channel, or `None` if nothing but the position was changed.
            pub fn edit(&self) -> $name { $name::new(self.clone(), ChannelParams::default()) }
        }
    )* };
}
edit_builders! {
    EditTextChannel(TextChannel): name, topic, position, nsfw, sync_permissions, category, slowmode_delay,
        default_auto_archive_duration, default_thread_slowmode_delay, type_, overwrites;
    EditVoiceChannel(VoiceChannel): name, nsfw, bitrate, user_limit, position, sync_permissions, category,
        overwrites, rtc_region, video_quality_mode, slowmode_delay, status;
    EditStageChannel(StageChannel): name, nsfw, bitrate, user_limit, position, sync_permissions, category,
        overwrites, rtc_region, video_quality_mode, slowmode_delay;
    EditCategoryChannel(CategoryChannel): name, position, nsfw, overwrites;
    EditForumChannel(ForumChannel): name, topic, position, nsfw, sync_permissions, category, slowmode_delay,
        default_auto_archive_duration, type_, overwrites, available_tags, default_thread_slowmode_delay,
        default_reaction_emoji, default_layout, default_sort_order;
    EditGuildChannel(GuildChannel): name, position, nsfw, sync_permissions, category, overwrites;
}

impl EditForumChannel {
    /// Whether threads need at least one tag.
    pub fn require_tag(mut self, require_tag: bool) -> Self {
        let flags = self.channel.flags().require_tag(require_tag);
        self.params.payload.put("flags", flags.value());
        self
    }
}

// ---------------------------------------------------------------------------------------------------
// Creating and cloning
// ---------------------------------------------------------------------------------------------------

/// Sends the request that creates a channel and adds the channel to the cache.
async fn create_channel(guild: &Guild, mut payload: JsonMap, reason: Option<String>) -> Result<GuildChannel> {
    payload.0.retain(|_, value| !value.is_null());
    let route = route!(POST "/guilds/{guild_id}/channels", guild_id = guild.id);
    let payload: ChannelPayload = guild.state.http.request(route.body(payload).reason(reason)).await?;
    let channel = guild_channel(guild, payload)?;
    // The event may still be on its way, and bots expect to find the channel right after creating it.
    guild.store.write().channels.insert(channel.id, channel.to_cached());
    Ok(channel)
}

async fn create<C: abc::GuildChannel>(guild: &Guild, kind: ChannelType, params: ChannelParams) -> Result<C> {
    let mut payload = params.payload;
    if params.media {
        payload.0.remove("default_forum_layout");
    }
    payload
        .put("type", kind)
        .put("parent_id", params.category.flatten().map(|id| id.to_string()))
        .put("position", params.position)
        .put("permission_overwrites", overwrites_json(params.overwrites.unwrap_or_default()));
    downcast(create_channel(guild, payload, params.reason).await?)
}

macro_rules! create_builders {
    ($( $(#[$m:meta])* $method:ident -> $name:ident($channel:ident, $params:ident => $kind:expr): $($setter:ident),*; )*) => {
        $(
            builder! {
                #[doc = concat!("The request made by [`Guild::", stringify!($method), "`].")]
                pub struct $name => $channel { [guild: Guild, params: ChannelParams] }
            }
            channel_setters!($name: position, overwrites, reason $(, $setter)*);
            impl $name {
                async fn run(self) -> Result<$channel> {
                    let $params = &self.params;
                    let kind = $kind;
                    create(&self.guild, kind, self.params).await
                }
            }
        )*
        impl Guild { $(
            $(#[$m])*
            pub fn $method(&self, name: impl Into<String>) -> $name {
                let mut params = ChannelParams::default();
                params.payload.put("name", name.into());
                $name::new(self.clone(), params)
            }
        )* }
    };
}
create_builders! {
    /// Creates a text channel. Needs the `manage_channels` permission.
    ///
    /// Without `overwrites`, the permissions are those of the category. The position of the other
    /// channels does not change, so `edit` the channel afterwards if its place matters.
    ///
    /// ```no_run
    /// # use discord::prelude::*;
    /// # async fn f(guild: discord::Guild) -> discord::Result<()> {
    /// let channel = guild.create_text_channel("cool-channel").topic("Cool things").await?;
    /// # Ok(()) }
    /// ```
    create_text_channel -> CreateTextChannel(TextChannel, params =>
        if params.news { ChannelType::News } else { ChannelType::Text }
    ): category, news, topic, slowmode_delay, nsfw, default_auto_archive_duration, default_thread_slowmode_delay;
    /// Creates a voice channel. Needs the `manage_channels` permission.
    create_voice_channel -> CreateVoiceChannel(VoiceChannel, _params => ChannelType::Voice):
        category, bitrate, user_limit, rtc_region, video_quality_mode, nsfw;
    /// Creates a stage channel. Needs the `manage_channels` permission.
    create_stage_channel -> CreateStageChannel(StageChannel, _params => ChannelType::StageVoice):
        category, bitrate, user_limit, rtc_region, video_quality_mode, nsfw;
    /// Creates a category. Needs the `manage_channels` permission.
    create_category -> CreateCategory(CategoryChannel, _params => ChannelType::Category): ;
    /// Creates a forum, or a media channel. Needs the `manage_channels` permission.
    create_forum -> CreateForum(ForumChannel, params =>
        if params.media { ChannelType::Media } else { ChannelType::Forum }
    ): category, media, topic, slowmode_delay, nsfw, default_auto_archive_duration, default_thread_slowmode_delay,
        default_sort_order, default_reaction_emoji, default_layout, available_tags;
}

impl Guild {
    /// An alias for [`create_category`](Self::create_category).
    pub fn create_category_channel(&self, name: impl Into<String>) -> CreateCategory {
        self.create_category(name)
    }
}

macro_rules! create_in_category {
    ($($method:ident -> $name:ident),*) => { impl CategoryChannel { $(
        #[doc = concat!("Creates a channel in this category. See [`Guild::", stringify!($method), "`].")]
        pub fn $method(&self, name: impl Into<String>) -> $name { self.guild.$method(name).category(self) }
    )* } };
}
create_in_category!(
    create_text_channel -> CreateTextChannel,
    create_voice_channel -> CreateVoiceChannel,
    create_stage_channel -> CreateStageChannel,
    create_forum -> CreateForum
);

/// The request made by [`abc::GuildChannel::clone_channel`].
#[must_use = "a request does nothing until it is awaited"]
pub struct CloneChannel<C> {
    pub(crate) channel: C,
    pub(crate) params: ChannelParams,
}

impl<C: abc::GuildChannel> CloneChannel<C> {
    channel_setters!(@name);
    channel_setters!(@reason);

    /// The category of the new channel. By default it is the category of this one. Does nothing when
    /// cloning a category.
    pub fn category(mut self, category: impl IntoCategory) -> Self {
        self.params.category = Some(category.into_category());
        self
    }

    async fn run(self) -> Result<C> {
        let Self { channel, params } = self;
        let guild = channel.guild().clone();
        let channel: GuildChannel = channel.into();
        let mut payload = channel.settings();
        let category = match channel {
            GuildChannel::Category(_) => None,
            _ => params.category.flatten().or(channel.category_id),
        };
        payload
            .put("type", channel.type_())
            .put("name", &channel.name)
            .put("parent_id", category.map(|id| id.to_string()))
            .put("permission_overwrites", overwrites_json(channel.sorted_overwrites(guild.id)));
        payload.0.extend(params.payload.0);
        downcast(create_channel(&guild, payload, params.reason).await?)
    }
}

impl<C: abc::GuildChannel + Send + 'static> IntoFuture for CloneChannel<C> {
    type Output = Result<C>;
    type IntoFuture = crate::internal::BoxFuture<'static, Self::Output>;
    fn into_future(self) -> Self::IntoFuture {
        Box::pin(self.run())
    }
}

impl GuildChannel {
    /// The settings that a clone of the channel gets, except the ones that all types have.
    fn settings(&self) -> JsonMap {
        let mut payload = JsonMap::new();
        payload.put("nsfw", self.nsfw);
        match self {
            Self::Text(c) => {
                payload
                    .put("topic", &c.topic)
                    .put("default_auto_archive_duration", c.default_auto_archive_duration)
                    .put("default_thread_rate_limit_per_user", c.default_thread_slowmode_delay);
                if !c.is_news() {
                    payload.put("rate_limit_per_user", c.slowmode_delay);
                }
            }
            Self::Voice(c) => {
                payload
                    .put("bitrate", c.bitrate)
                    .put("user_limit", c.user_limit)
                    .put("rate_limit_per_user", c.slowmode_delay)
                    .put("video_quality_mode", c.video_quality_mode)
                    .put("rtc_region", &c.rtc_region);
            }
            Self::Stage(c) => {
                payload
                    .put("bitrate", c.bitrate)
                    .put("user_limit", c.user_limit)
                    .put("rate_limit_per_user", c.slowmode_delay)
                    .put("video_quality_mode", c.video_quality_mode)
                    .put("rtc_region", &c.rtc_region);
            }
            Self::Category(_) => {}
            Self::Forum(c) => {
                let emoji = c.default_reaction_emoji();
                payload
                    .put("topic", &c.topic)
                    .put("rate_limit_per_user", c.slowmode_delay)
                    .put("default_auto_archive_duration", c.default_auto_archive_duration)
                    .put("available_tags", tags_json(c.available_tags()))
                    .put("default_thread_rate_limit_per_user", c.default_thread_slowmode_delay)
                    .put("default_sort_order", c.default_sort_order)
                    .put("default_reaction_emoji", emoji.map(|emoji| forum_emoji_json(Some(&emoji))));
                if !c.is_media() {
                    payload.put("default_forum_layout", c.default_layout);
                }
            }
        }
        payload
    }
}

// ---------------------------------------------------------------------------------------------------
// Moving, deleting, permissions
// ---------------------------------------------------------------------------------------------------

builder! {
    /// The request made by [`abc::GuildChannel::move_`].
    pub struct MoveChannel => () {
        [channel: GuildChannel, before: Option<u64>, after: Option<u64>, category: Option<Option<u64>>]
        /// Moves the channel to the top of the list, or of the category.
        beginning: [set] bool,
        /// Moves the channel to the end of the list, or of the category.
        end: [set] bool,
        /// How many places further down to put it. A negative number goes up.
        offset: [set] i32,
        /// Whether to copy the overwrites of the category, if one is given.
        sync_permissions: [set] bool,
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl MoveChannel {
    /// Puts the channel right above another one.
    pub fn before(mut self, before: impl Snowflake) -> Self {
        self.before = Some(before.id());
        self
    }

    /// Puts the channel right below another one.
    pub fn after(mut self, after: impl Snowflake) -> Self {
        self.after = Some(after.id());
        self
    }

    /// Moves the channel into a category, or out of its category with `None`. Does nothing when moving a
    /// category.
    pub fn category(mut self, category: impl IntoCategory) -> Self {
        if self.channel.type_() != ChannelType::Category {
            self.category = Some(category.into_category());
        }
        self
    }

    async fn run(self) -> Result<()> {
        let Self { channel, before, after, category, .. } = self;
        let (beginning, end) = (self.beginning == Some(true), self.end == Some(true));
        let places = [beginning, end, before.is_some(), after.is_some()];
        let places = places.into_iter().filter(|given| *given).count();
        if places > 1 {
            return Err(Error::type_("Only one of [before, after, end, beginning] can be used."));
        }
        let nothing = self.beginning.is_none() && self.end.is_none() && self.offset.is_none();
        let nothing = nothing && self.sync_permissions.is_none() && self.reason.is_none();
        if places == 0 && nothing && category.is_none() {
            return Ok(());
        }

        let bucket = channel.sorting_bucket();
        // Leaving a category without entering another one still counts places in the old category.
        let parent = category.flatten().or(channel.category_id);
        let mut channels = channel.guild().channels();
        channels.retain(|c| c.sorting_bucket() == bucket && c.category_id == parent && c.id != channel.id);
        let find = |id: u64| channels.iter().position(|c| c.id == id);
        let index = match (before, after) {
            _ if beginning => Some(0),
            _ if end => Some(channels.len()),
            (Some(before), _) => find(before),
            (_, Some(after)) => find(after).map(|index| index + 1),
            _ => None,
        };
        let index = index.ok_or_else(|| Error::value("Could not resolve appropriate move position"))?;
        let index = index.saturating_add_signed(self.offset.unwrap_or(0) as isize).min(channels.len());
        channels.insert(index, channel.clone());
        let sync_permissions = self.sync_permissions.unwrap_or(false);
        send_positions(&channel, &channels, category, sync_permissions, self.reason).await
    }
}

builder! {
    /// The request made by `delete` on a channel or thread.
    pub struct DeleteChannel => () { [state: State, id: u64]
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl DeleteChannel {
    async fn run(self) -> Result<()> {
        let route = route!(DELETE "/channels/{channel_id}", channel_id = self.id);
        self.state.http.execute(route.reason(self.reason)).await
    }
}

macro_rules! set_permissions {
    ($($f:ident),*; alias $($a:ident = $t:ident),* $(,)?) => {
        builder! {
            /// The request made by [`abc::GuildChannel::set_permissions`].
            ///
            /// Use either `overwrite` or the methods for single permissions. Those take `true` to allow,
            /// `false` to deny and `None` to inherit.
            pub struct SetPermissions => () {
                [state: State, channel_id: u64, target: OverwriteTarget, permissions: Option<PermissionOverwrite>]
                /// The complete overwrite. `None` deletes it.
                overwrite: [nullable] PermissionOverwrite,
                /// The reason shown in the audit log.
                reason: [into] String,
            }
        }
        impl SetPermissions {
            $(
                #[doc = concat!("Sets [`Permissions::", stringify!($f), "`](crate::Permissions#structfield.", stringify!($f), ").")]
                pub fn $f(mut self, value: impl Into<Option<bool>>) -> Self {
                    self.permissions.get_or_insert_default().$f = value.into(); self
                }
            )*
            $(
                #[doc = concat!("An alias for `", stringify!($t), "`.")]
                pub fn $a(self, value: impl Into<Option<bool>>) -> Self { self.$t(value) }
            )*
        }
    };
}
crate::permissions::permission_names!(set_permissions);

impl SetPermissions {
    async fn run(self) -> Result<()> {
        let overwrite = match (self.overwrite, self.permissions) {
            (None, None) => return Err(Error::value("No overwrite provided.")),
            (Some(_), Some(_)) => {
                return Err(Error::type_("Cannot mix overwrite and keyword arguments."));
            }
            (overwrite, permissions) => overwrite.unwrap_or(permissions),
        };
        let (channel_id, target) = (self.channel_id, self.target.id());
        let request = match overwrite {
            Some(overwrite) => {
                let body = OverwriteData::new(&self.target, overwrite).to_json();
                route!(PUT "/channels/{channel_id}/permissions/{target}", channel_id, target).body(body)
            }
            None => route!(DELETE "/channels/{channel_id}/permissions/{target}", channel_id, target).into(),
        };
        self.state.http.execute(request.reason(self.reason)).await
    }
}

// ---------------------------------------------------------------------------------------------------
// Deleting messages
// ---------------------------------------------------------------------------------------------------

/// Deletes one message. Discord has separate rate limits for very new and for old messages.
pub(crate) async fn delete_message(
    state: &State,
    channel_id: u64,
    message_id: u64,
    reason: Option<String>,
) -> Result<()> {
    let age = utcnow() - snowflake_time(message_id);
    let metadata = if age <= chrono::TimeDelta::seconds(10) {
        Some("sub-10-seconds")
    } else if age >= chrono::TimeDelta::days(14) {
        Some("older-than-two-weeks")
    } else {
        None
    };
    let route =
        route!(DELETE "/channels/{channel_id}/messages/{message_id}", channel_id, message_id; metadata);
    state.http.execute(route.reason(reason)).await
}

/// Goes through the messages of a channel, 100 at a time.
pub(crate) fn history(
    channel: MessageableChannel,
    limit: Option<u32>,
    before: Option<SnowflakeTime>,
    after: Option<SnowflakeTime>,
    around: Option<SnowflakeTime>,
    oldest_first: Option<bool>,
) -> AsyncIterator<Message> {
    // Between two pages: where the next one starts, and how many messages are still wanted.
    type Position = Result<(Option<u64>, Option<u32>), &'static str>;
    let before = before.map(|before| before.to_id(false));
    let around = around.map(|around| around.to_id(false));
    let reverse = oldest_first.unwrap_or(after.is_some());
    let after = after.map_or(0, |after| after.to_id(true));
    let first: Position = match (around, limit) {
        (Some(_), None) => Err("history does not support around with limit=None"),
        (Some(_), Some(102..)) => Err("history max limit 101 when specifying around parameter"),
        // Discord counts the message in the middle separately.
        (Some(around), Some(limit)) => Ok((Some(around), Some(limit.min(100)))),
        (None, limit) if reverse => Ok((Some(after), limit)),
        (None, limit) => Ok((before, limit)),
    };
    AsyncIterator::pages(first, move |position: Position| {
        let channel = channel.clone();
        async move {
            let (start, limit) = position.map_err(Error::value)?;
            let retrieve = limit.map_or(100, |limit| limit.min(100));
            if retrieve == 0 {
                return Ok((Vec::new(), None));
            }
            let direction = match (around, reverse) {
                (Some(_), _) => "around",
                (None, true) => "after",
                (None, false) => "before",
            };
            let route = route!(GET "/channels/{channel_id}/messages", channel_id = channel.id);
            let request = route.query("limit", retrieve).opt_query(direction, start);
            let mut page: Vec<MessageData> = channel.state().http.request(request).await?;
            // Pages start with the newest message.
            let next = if reverse { page.first() } else { page.last() }.map(|message| message.id);
            let limit = limit.map(|limit| limit.saturating_sub(page.len() as u32));
            if reverse {
                page.reverse();
            }
            page.retain(|m| m.id > after && before.is_none_or(|before| m.id < before));
            let more = page.len() == 100 && around.is_none();
            let messages = page.into_iter().map(|m| Message::new(channel.state(), channel.clone(), m.into()));
            Ok((messages.collect(), more.then_some(Ok((next, limit)))))
        }
    })
}

builder! {
    /// The request made by `delete_messages` on a channel or thread.
    pub struct DeleteMessages => () { [channel: MessageableChannel, messages: Vec<u64>]
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl DeleteMessages {
    async fn run(self) -> Result<()> {
        let (state, channel_id) = (self.channel.state(), self.channel.id);
        match self.messages[..] {
            [] => Ok(()),
            [message] => delete_message(state, channel_id, message, self.reason).await,
            _ if self.messages.len() > 100 => {
                Err(Error::client("Can only bulk delete messages up to 100 messages"))
            }
            _ => {
                let ids: Vec<_> = self.messages.iter().map(u64::to_string).collect();
                let route = route!(POST "/channels/{channel_id}/messages/bulk-delete", channel_id);
                let body = serde_json::json!({ "messages": ids });
                state.http.execute(route.body(body).reason(self.reason)).await
            }
        }
    }
}

type Check = Box<dyn Fn(&Message) -> bool + Send + Sync>;

builder! {
    /// The request made by `purge` on a channel or thread.
    pub struct Purge => Vec<Message> {
        [channel: MessageableChannel, check: Option<Check>, before: Option<SnowflakeTime>,
            after: Option<SnowflakeTime>, around: Option<SnowflakeTime>]
        /// How many messages to look at. That is not how many are deleted if there is a `check`. 100 by
        /// default; `None` goes through the whole channel.
        limit: [nullable] u32,
        /// Whether to start with the oldest message. By default only if `after` is set.
        oldest_first: [set] bool,
        /// Whether to delete up to 100 messages at once, which is the default. Turn it off to delete the
        /// bot's own messages without the `manage_messages` permission. Messages older than two weeks are
        /// always deleted one by one.
        bulk: [set] bool,
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl Purge {
    /// Only deletes messages for which this returns true.
    pub fn check(mut self, check: impl Fn(&Message) -> bool + Send + Sync + 'static) -> Self {
        self.check = Some(Box::new(check));
        self
    }

    /// Only looks at messages before this message or time.
    pub fn before(mut self, before: impl Into<SnowflakeTime>) -> Self {
        self.before = Some(before.into());
        self
    }

    /// Only looks at messages after this message or time.
    pub fn after(mut self, after: impl Into<SnowflakeTime>) -> Self {
        self.after = Some(after.into());
        self
    }

    /// Looks at the messages around this message or time. The limit can be at most 101 then.
    pub fn around(mut self, around: impl Into<SnowflakeTime>) -> Self {
        self.around = Some(around.into());
        self
    }

    async fn run(self) -> Result<Vec<Message>> {
        let Self { channel, check, reason, .. } = self;
        let limit = self.limit.unwrap_or(Some(100));
        let two_weeks_ago = time_snowflake(utcnow() - chrono::TimeDelta::days(14), false);
        let delete = async |messages: &[Message], bulk: bool| {
            if bulk || messages.len() < 2 {
                return channel.delete_messages(messages).maybe_reason(&reason).await;
            }
            for message in messages {
                match delete_message(channel.state(), channel.id, message.id, reason.clone()).await {
                    // Somebody else was faster. Bulk deletion ignores this as well.
                    Err(Error::NotFound(error)) if error.code == 10008 => {}
                    result => result?,
                }
            }
            Ok(())
        };

        let mut messages =
            history(channel.clone(), limit, self.before, self.after, self.around, self.oldest_first);
        let mut bulk = self.bulk.unwrap_or(true);
        let mut deleted: Vec<Message> = Vec::new();
        // The last `count` messages of `deleted` still have to be deleted.
        let mut count = 0;
        while let Some(message) = messages.next().await {
            let message = message?;
            if count == 100 {
                delete(&deleted[deleted.len() - count..], bulk).await?;
                count = 0;
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            if !message.type_.is_deletable() || check.as_ref().is_some_and(|check| !check(&message)) {
                continue;
            }
            if message.id < two_weeks_ago && bulk {
                delete(&deleted[deleted.len() - count..], bulk).await?;
                count = 0;
                bulk = false;
            }
            count += 1;
            deleted.push(message);
        }
        delete(&deleted[deleted.len() - count..], bulk).await?;
        Ok(deleted)
    }
}

impl DeleteMessages {
    fn maybe_reason(mut self, reason: &Option<String>) -> Self {
        self.reason.clone_from(reason);
        self
    }
}

macro_rules! text_channels {
    ($($name:ty),*) => { $( impl $name {
        /// Deletes up to 100 messages at once.
        ///
        /// Needs the `manage_messages` permission. The messages cannot be older than 14 days. A single
        /// message is deleted normally, and an empty list does nothing.
        pub fn delete_messages(&self, messages: impl IntoIterator<Item = impl Snowflake>) -> DeleteMessages {
            let messages = messages.into_iter().map(|message| message.id()).collect();
            DeleteMessages::new(self.clone().into(), messages)
        }

        /// Deletes messages that meet a condition, and returns them.
        ///
        /// Needs the `manage_messages` permission, even for the bot's own messages, and
        /// `read_message_history`.
        ///
        /// ```no_run
        /// # use discord::prelude::*;
        #[doc = concat!("# async fn f(bot: Bot, channel: discord::", stringify!($name), ") -> discord::Result<()> {")]
        /// let me = bot.user().id;
        /// let deleted = channel.purge().limit(100).check(move |m| m.author.id == me).await?;
        /// channel.send(format!("Deleted {} message(s)", deleted.len())).await?;
        /// # Ok(()) }
        /// ```
        pub fn purge(&self) -> Purge { Purge::new(self.clone().into(), None, None, None, None) }
    } )* };
}
text_channels!(TextChannel, VoiceChannel, StageChannel, Thread, MessageableChannel);

builder! {
    /// The request made by [`ForumChannel::create_tag`].
    pub struct CreateTag => ForumTag { [forum: ForumChannel, tag: ForumTag]
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl CreateTag {
    /// The emoji to show next to the name.
    pub fn emoji(mut self, emoji: impl Into<EmojiInputType>) -> Self {
        self.tag = self.tag.emoji(emoji);
        self
    }

    /// Whether only moderators can apply the tag.
    pub fn moderated(mut self, moderated: bool) -> Self {
        self.tag.moderated = moderated;
        self
    }

    async fn run(self) -> Result<ForumTag> {
        let Self { forum, mut tag, reason } = self;
        let mut tags = forum.available_tags();
        tags.push(tag.clone());
        let route = route!(PATCH "/channels/{channel_id}", channel_id = forum.id);
        let body = serde_json::json!({ "available_tags": tags_json(tags) });
        let edited: ChannelPayload = forum.guild.state.http.request(route.body(body).reason(reason)).await?;
        if let Some(created) = edited.available_tags.last() {
            tag.id = created.id;
        }
        Ok(tag)
    }
}

impl ForumChannel {
    /// Creates a tag. Needs the `manage_channels` permission.
    ///
    /// The name can have up to 20 characters.
    pub fn create_tag(&self, name: impl Into<String>) -> CreateTag {
        CreateTag::new(self.clone(), ForumTag::new(name))
    }
}
