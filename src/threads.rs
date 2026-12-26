//! Threads.

use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

use serde::Deserialize;

use crate::channel::{AtomicId, ChannelPayload};
use crate::enums::ChannelType;
use crate::internal::{self, IdMap, RwLock};
use crate::utils::DateTime;
use crate::{Guild, Object};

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
#[derive(Debug)]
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
