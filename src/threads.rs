//! Threads.

use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::value::RawValue;

use crate::abc::{GuildChannel as _, Snowflake};
use crate::channel::{AtomicId, ChannelPayload};
use crate::channel_requests::DeleteChannel;
use crate::enums::ChannelType;
use crate::errors::{Error, Result};
use crate::guild_channel::{OverwriteTarget, thread_permissions};
use crate::internal::{self, IdMap, JsonMap, RwLock, id_strings};
use crate::utils::DateTime;
use crate::{
    CategoryChannel, ChannelFlags, ForumTag, Guild, GuildChannel, Member, Message, Object, PartialMessage,
    Permissions,
};

/// A thread member as Discord sends it.
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct ThreadMemberData {
    /// Missing when the member is the bot and the context makes that clear.
    #[serde(default, deserialize_with = "internal::opt_id")]
    pub(crate) user_id: Option<u64>,
    #[serde(default, deserialize_with = "internal::opt_id")]
    pub(crate) id: Option<u64>,
    #[serde(default)]
    pub(crate) join_timestamp: DateTime,
    #[serde(default, deserialize_with = "internal::bits")]
    pub(crate) flags: u64,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct ThreadMetadata {
    archived: bool,
    locked: bool,
    #[serde(deserialize_with = "internal::nullable")]
    invitable: Option<bool>,
    #[serde(deserialize_with = "internal::opt_id")]
    archiver_id: Option<u64>,
    auto_archive_duration: u32,
    archive_timestamp: DateTime,
    create_timestamp: Option<DateTime>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct ThreadExtras {
    #[serde(deserialize_with = "internal::nullable")]
    message_count: u32,
    #[serde(deserialize_with = "internal::nullable")]
    member_count: u32,
    #[serde(deserialize_with = "internal::nullable")]
    total_message_sent: u32,
    #[serde(deserialize_with = "internal::nullable")]
    thread_metadata: ThreadMetadata,
    member: Option<ThreadMemberData>,
    #[serde(deserialize_with = "internal::ids")]
    applied_tags: Vec<u64>,
}

/// What is stored about a thread. Reach it through [`Thread`], which dereferences to it.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct ThreadData {
    pub(crate) object: Object,
    /// The name of the thread.
    pub name: String,
    /// The user who started the thread.
    pub owner_id: Option<u64>,
    /// The channel the thread belongs to.
    pub parent_id: u64,
    /// The approximate number of messages. Discord stops counting for old threads.
    pub message_count: u32,
    /// The approximate number of members, which stops at 50.
    pub member_count: u32,
    /// How many messages were ever sent, including deleted ones.
    pub total_message_sent: u32,
    /// How many seconds members have to wait between messages.
    pub slowmode_delay: u32,
    /// Whether the thread is locked.
    pub locked: bool,
    /// Whether the thread is archived.
    pub archived: bool,
    /// Whether members can add others. Always true for public threads.
    pub invitable: bool,
    /// The user who archived the thread.
    pub archiver_id: Option<u64>,
    /// How many minutes of inactivity until the thread is archived.
    pub auto_archive_duration: u32,
    /// When the archived status last changed.
    pub archive_timestamp: DateTime,
    pub(crate) created_at: Option<DateTime>,
    pub(crate) kind: ChannelType,
    pub(crate) flags: u64,
    pub(crate) applied_tags: Box<[u64]>,
    pub(crate) last_message_id: AtomicId,
    pub(crate) me: Option<ThreadMemberData>,
    /// Shared between snapshots of the same thread.
    pub(crate) members: Arc<RwLock<IdMap<ThreadMemberData>>>,
}

impl Deref for ThreadData {
    type Target = Object;
    fn deref(&self) -> &Object {
        &self.object
    }
}

impl ThreadData {
    pub(crate) fn from_json(text: &str) -> serde_json::Result<Self> {
        let p: ChannelPayload = serde_json::from_str(text)?;
        let extras: ThreadExtras = serde_json::from_str(text)?;
        let meta = extras.thread_metadata;
        Ok(Self {
            object: Object::new(p.id),
            name: p.name.unwrap_or_default(),
            owner_id: p.owner_id,
            parent_id: p.parent_id.unwrap_or(0),
            message_count: extras.message_count,
            member_count: extras.member_count,
            total_message_sent: extras.total_message_sent,
            slowmode_delay: p.rate_limit_per_user,
            locked: meta.locked,
            archived: meta.archived,
            invitable: meta.invitable.unwrap_or(true),
            archiver_id: meta.archiver_id,
            auto_archive_duration: meta.auto_archive_duration,
            archive_timestamp: meta.archive_timestamp,
            created_at: meta.create_timestamp,
            kind: p.kind,
            flags: p.flags,
            applied_tags: extras.applied_tags.into_boxed_slice(),
            last_message_id: AtomicId::new(p.last_message_id),
            me: extras.member,
            members: Arc::default(),
        })
    }
}

/// A thread in a [`Guild`].
#[derive(Clone)]
pub struct Thread {
    /// The guild the thread belongs to.
    pub guild: Guild,
    pub(crate) data: Arc<ThreadData>,
}
handle!(Thread => ThreadData);

impl fmt::Display for Thread {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}
impl fmt::Debug for Thread {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<Thread id={} name={:?} parent_id={} owner_id={:?} locked={} archived={}>",
            self.id, self.name, self.parent_id, self.owner_id, self.locked, self.archived
        )
    }
}

impl ThreadData {
    /// The type: a news, public or private thread.
    pub fn type_(&self) -> ChannelType {
        self.kind
    }

    /// The flags, such as whether the thread is pinned in its forum.
    pub fn flags(&self) -> ChannelFlags {
        ChannelFlags::from_value(self.flags)
    }

    /// Text that mentions the thread.
    pub fn mention(&self) -> String {
        format!("<#{}>", self.id)
    }

    /// The ID of the last message that was sent, which may have been deleted since.
    pub fn last_message_id(&self) -> Option<u64> {
        self.last_message_id.get()
    }

    /// Whether the thread is private, so that only invited people and moderators see it.
    pub fn is_private(&self) -> bool {
        self.kind == ChannelType::PrivateThread
    }

    /// Whether the thread is in a news channel.
    pub fn is_news(&self) -> bool {
        self.kind == ChannelType::NewsThread
    }
}

impl Thread {
    /// When the thread was created. `None` for threads from before 9 January 2022.
    // On the handle, or `Snowflake::created_at` would be found first.
    pub fn created_at(&self) -> Option<DateTime> {
        self.data.created_at
    }

    pub(crate) fn from_raw(guild: &Guild, raw: &RawValue) -> Result<Self> {
        Ok(Self { guild: guild.clone(), data: Arc::new(ThreadData::from_json(raw.get())?) })
    }

    /// The channel that the thread is in, a [`TextChannel`](crate::TextChannel) or
    /// [`ForumChannel`](crate::ForumChannel), if it is cached.
    pub fn parent(&self) -> Option<GuildChannel> {
        self.guild.get_channel(self.parent_id)
    }

    fn known_parent(&self) -> Result<GuildChannel> {
        self.parent().ok_or_else(|| Error::client("Parent channel not found"))
    }

    /// The member who started the thread, if cached.
    pub fn owner(&self) -> Option<Member> {
        self.guild.get_member(self.owner_id?)
    }

    /// The URL that opens the thread in the client.
    pub fn jump_url(&self) -> String {
        format!("https://discord.com/channels/{}/{}", self.guild.id, self.id)
    }

    /// The bot's own membership, or `None` if it has not joined.
    pub fn me(&self) -> Option<ThreadMember> {
        self.data.me.as_ref().map(|data| ThreadMember::new(self, data))
    }

    /// The known members of the thread.
    ///
    /// Discord only sends them with the `members` intent and when the bot joins the thread or it changes.
    /// [`fetch_members`](Self::fetch_members) gets all of them.
    pub fn members(&self) -> Vec<ThreadMember> {
        self.data.members.read().values().map(|data| ThreadMember::new(self, data)).collect()
    }

    /// The forum tags on the thread. Tags are left out if the forum is not cached.
    pub fn applied_tags(&self) -> Vec<ForumTag> {
        let Some(GuildChannel::Forum(forum)) = self.parent() else { return Vec::new() };
        self.data.applied_tags.iter().filter_map(|id| forum.get_tag(*id)).collect()
    }

    /// The message that the thread was started from, if it is cached.
    pub fn starter_message(&self) -> Option<Message> {
        self.guild.state.get_message(self.id)
    }

    /// The last message, if it is cached.
    pub fn last_message(&self) -> Option<Message> {
        self.guild.state.get_message(self.last_message_id()?)
    }

    /// The category that the parent channel is in. Fails with a `ClientException` if the parent is not cached.
    pub fn category(&self) -> Result<Option<CategoryChannel>> {
        Ok(self.known_parent()?.category())
    }

    /// The ID of the category that the parent channel is in. Fails with a `ClientException` if the parent
    /// is not cached.
    pub fn category_id(&self) -> Result<Option<u64>> {
        Ok(self.known_parent()?.category_id)
    }

    /// Whether the parent channel is age-restricted.
    pub fn is_nsfw(&self) -> bool {
        self.parent().is_some_and(|parent| parent.is_nsfw())
    }

    /// The permissions of a member or role, which come from the parent channel. Fails with a
    /// `ClientException` if the parent is not cached.
    pub fn permissions_for(&self, obj: impl Into<OverwriteTarget>) -> Result<Permissions> {
        Ok(thread_permissions(&self.known_parent()?, &obj.into()))
    }

    /// Refers to a message in the thread without fetching it.
    pub fn get_partial_message(&self, message_id: u64) -> PartialMessage {
        PartialMessage::from_channel(self.clone().into(), message_id)
    }

    /// Changes the thread, and returns it with the changes.
    ///
    /// Needs the `manage_threads` permission. The person who started the thread can do some of it without.
    ///
    /// ```no_run
    /// # async fn f(thread: discord::Thread) -> discord::Result<()> {
    /// thread.edit().archived(true).locked(true).reason("Solved").await?;
    /// # Ok(()) }
    /// ```
    pub fn edit(&self) -> EditThread {
        EditThread::new(self.clone())
    }

    /// Adds forum tags. A thread can have at most 5. Needs the `manage_threads` permission, unless the
    /// bot started the thread.
    pub fn add_tags(&self, tags: impl IntoIterator<Item = impl Snowflake>) -> EditThreadTags {
        let mut ids = self.data.applied_tags.to_vec();
        for tag in tags {
            if !ids.contains(&tag.id()) {
                ids.push(tag.id());
            }
        }
        EditThreadTags::new(self.clone(), ids)
    }

    /// Removes forum tags. Needs the `manage_threads` permission, unless the bot started the thread.
    pub fn remove_tags(&self, tags: impl IntoIterator<Item = impl Snowflake>) -> EditThreadTags {
        let mut ids = self.data.applied_tags.to_vec();
        for tag in tags {
            ids.retain(|id| *id != tag.id());
        }
        EditThreadTags::new(self.clone(), ids)
    }

    /// Joins the thread. Needs the `send_messages_in_threads` permission, and `manage_threads` for private
    /// threads.
    pub async fn join(&self) -> Result<()> {
        let route = route!(PUT "/channels/{channel_id}/thread-members/@me", channel_id = self.id);
        self.guild.state.http.execute(route).await
    }

    /// Leaves the thread.
    pub async fn leave(&self) -> Result<()> {
        let route = route!(DELETE "/channels/{channel_id}/thread-members/@me", channel_id = self.id);
        self.guild.state.http.execute(route).await
    }

    /// Adds a user. Needs the `send_messages` permission, and `manage_threads` for private threads that are
    /// not [`invitable`](ThreadData::invitable).
    pub async fn add_user(&self, user: impl Snowflake) -> Result<()> {
        let route = route!(PUT "/channels/{channel_id}/thread-members/{user_id}",
            channel_id = self.id, user_id = user.id());
        self.guild.state.http.execute(route).await
    }

    /// Removes a user. Needs the `manage_threads` permission, unless the bot started the thread.
    pub async fn remove_user(&self, user: impl Snowflake) -> Result<()> {
        let route = route!(DELETE "/channels/{channel_id}/thread-members/{user_id}",
            channel_id = self.id, user_id = user.id());
        self.guild.state.http.execute(route).await
    }

    /// Fetches a member of the thread. Fails with `NotFound` if the user is not in it.
    pub async fn fetch_member(&self, user_id: u64) -> Result<ThreadMember> {
        let route =
            route!(GET "/channels/{channel_id}/thread-members/{user_id}", channel_id = self.id, user_id);
        let data: ThreadMemberData = self.guild.state.http.request(route).await?;
        Ok(ThreadMember::new(self, &data))
    }

    /// Fetches everyone in the thread. Needs the `members` intent.
    pub async fn fetch_members(&self) -> Result<Vec<ThreadMember>> {
        let route = route!(GET "/channels/{channel_id}/thread-members", channel_id = self.id);
        let members: Vec<ThreadMemberData> = self.guild.state.http.request(route).await?;
        Ok(members.iter().map(|data| ThreadMember::new(self, data)).collect())
    }

    /// Deletes the thread. Needs the `manage_threads` permission.
    pub fn delete(&self) -> DeleteChannel {
        DeleteChannel::new(self.guild.state.clone(), self.id)
    }
}

builder! {
    /// The request made by [`Thread::edit`].
    pub struct EditThread => Thread {
        [thread: Thread],
        /// The name.
        name: [into] String,
        /// Whether the thread is archived.
        archived: [set] bool,
        /// Whether the thread is locked, so that only moderators can unarchive it.
        locked: [set] bool,
        /// Whether members can add others. Only for private threads.
        invitable: [set] bool,
        /// Whether the thread is pinned. Only for threads in a forum.
        pinned: [set] bool,
        /// The seconds that members have to wait between messages, up to 21600. 0 turns it off.
        slowmode_delay: [set] u32,
        /// The minutes without activity after which the thread is hidden: 60, 1440, 4320 or 10080.
        auto_archive_duration: [set] u32,
        /// The forum tags, at most 5. Replaces the current ones.
        applied_tags: [ids] u64,
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl EditThread {
    async fn run(self) -> Result<Thread> {
        let thread = self.thread;
        let flags = self.pinned.map(|pinned| {
            let mut flags = thread.flags();
            flags.pinned = pinned;
            flags.value()
        });
        let mut payload = JsonMap::new();
        payload
            .opt("name", &self.name)
            .opt("archived", &self.archived)
            .opt("auto_archive_duration", &self.auto_archive_duration)
            .opt("locked", &self.locked)
            .opt("invitable", &self.invitable)
            .opt("rate_limit_per_user", &self.slowmode_delay)
            .opt("flags", &flags)
            .opt("applied_tags", &self.applied_tags.map(id_strings));
        let route = route!(PATCH "/channels/{channel_id}", channel_id = thread.id);
        let raw: Box<RawValue> =
            thread.guild.state.http.request(route.body(payload).reason(self.reason)).await?;
        Thread::from_raw(&thread.guild, &raw)
    }
}

builder! {
    /// The request made by [`Thread::add_tags`] and [`Thread::remove_tags`].
    pub struct EditThreadTags => () {
        [thread: Thread, tags: Vec<u64>],
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl EditThreadTags {
    async fn run(self) -> Result<()> {
        let route = route!(PATCH "/channels/{channel_id}", channel_id = self.thread.id);
        let mut payload = JsonMap::new();
        payload.put("applied_tags", id_strings(self.tags));
        self.thread.guild.state.http.execute(route.body(payload).reason(self.reason)).await
    }
}

/// Someone who joined a [`Thread`].
///
/// Only the ID is known. `thread.guild.get_member(member.id)` gives the [`Member`].
#[derive(Clone)]
#[non_exhaustive]
pub struct ThreadMember {
    /// The ID of the member.
    pub id: u64,
    /// The ID of the thread.
    pub thread_id: u64,
    /// When the member joined the thread.
    pub joined_at: DateTime,
    /// The member's notification settings, as the number that Discord sent.
    pub flags: u64,
    /// The thread that the member joined.
    pub thread: Thread,
}
handle!(@id ThreadMember);

impl ThreadMember {
    pub(crate) fn new(thread: &Thread, data: &ThreadMemberData) -> Self {
        Self {
            id: data.user_id.or_else(|| thread.guild.state.self_id()).unwrap_or_default(),
            thread_id: data.id.unwrap_or(thread.id),
            joined_at: data.join_timestamp,
            flags: data.flags,
            thread: thread.clone(),
        }
    }
}
impl fmt::Debug for ThreadMember {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<ThreadMember id={} thread_id={} joined_at={:?}>", self.id, self.thread_id, self.joined_at)
    }
}
