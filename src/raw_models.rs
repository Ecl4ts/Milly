//! What the `raw_*` events carry. They fire even if the message, thread or member is not in the cache.

use std::collections::HashSet;
use std::sync::Arc;

use serde_json::Value;

use crate::audit_logs::stand_ins::AppCommandPermissions;
use crate::enums::{ChannelType, ReactionType};
use crate::member::{Member, MemberOrUser};
use crate::message::Message;
use crate::utils::DateTime;
use crate::{Colour, Guild, PartialEmoji, Thread};

/// The payload of `on_raw_message_delete`.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct RawMessageDeleteEvent {
    /// The message that was deleted.
    pub message_id: u64,
    /// The channel it was in.
    pub channel_id: u64,
    /// The guild it was in, or `None` for a private message.
    pub guild_id: Option<u64>,
    /// The message, if it was in the cache.
    pub cached_message: Option<Message>,
}

/// The payload of `on_raw_bulk_message_delete`.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct RawBulkMessageDeleteEvent {
    /// The messages that were deleted.
    pub message_ids: HashSet<u64>,
    /// The channel they were in.
    pub channel_id: u64,
    /// The guild they were in.
    pub guild_id: Option<u64>,
    /// Those of the messages that were in the cache.
    pub cached_messages: Vec<Message>,
}

/// The payload of `on_raw_message_edit`.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct RawMessageUpdateEvent {
    /// The message that was edited.
    pub message_id: u64,
    /// The channel it is in.
    pub channel_id: u64,
    /// The guild it is in, or `None` for a private message.
    pub guild_id: Option<u64>,
    /// The JSON object that Discord sent.
    pub data: Arc<Value>,
    /// The message after the edit.
    pub message: Message,
    /// The message before the edit, if it was in the cache.
    pub cached_message: Option<Message>,
}

/// The payload of `on_raw_reaction_add` and `on_raw_reaction_remove`.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct RawReactionActionEvent {
    /// The message that was reacted to.
    pub message_id: u64,
    /// Whose reaction it is.
    pub user_id: u64,
    /// The channel the message is in.
    pub channel_id: u64,
    /// The guild the message is in, or `None` for a private message.
    pub guild_id: Option<u64>,
    /// The emoji.
    pub emoji: PartialEmoji,
    /// Who reacted. Only known when a reaction is added in a guild.
    pub member: Option<Member>,
    /// Who wrote the message. Only known when a reaction is added.
    pub message_author_id: Option<u64>,
    /// `REACTION_ADD` or `REACTION_REMOVE`.
    pub event_type: &'static str,
    /// Whether it is a super reaction.
    pub burst: bool,
    /// The colours of the super reaction's animation.
    pub burst_colours: Vec<Colour>,
    /// Whether it is a normal or a super reaction.
    pub type_: ReactionType,
}

impl RawReactionActionEvent {
    /// The same as [`burst_colours`](Self::burst_colours).
    pub fn burst_colors(&self) -> &[Colour] {
        &self.burst_colours
    }
}

/// The payload of `on_raw_reaction_clear`.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct RawReactionClearEvent {
    /// The message that lost its reactions.
    pub message_id: u64,
    /// The channel the message is in.
    pub channel_id: u64,
    /// The guild the message is in.
    pub guild_id: Option<u64>,
}

/// The payload of `on_raw_reaction_clear_emoji`.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct RawReactionClearEmojiEvent {
    /// The message that lost the reactions.
    pub message_id: u64,
    /// The channel the message is in.
    pub channel_id: u64,
    /// The guild the message is in.
    pub guild_id: Option<u64>,
    /// The emoji that was removed.
    pub emoji: PartialEmoji,
}

/// The payload of `on_raw_thread_update`.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct RawThreadUpdateEvent {
    /// The thread that changed.
    pub thread_id: u64,
    /// The type of the thread.
    pub thread_type: ChannelType,
    /// The guild it is in.
    pub guild_id: u64,
    /// The channel it belongs to.
    pub parent_id: u64,
    /// The JSON object that Discord sent.
    pub data: Arc<Value>,
    /// The thread before the change, if it was in the cache.
    pub thread: Option<Thread>,
}

/// The payload of `on_raw_thread_delete`.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct RawThreadDeleteEvent {
    /// The thread that was deleted.
    pub thread_id: u64,
    /// The type of the thread.
    pub thread_type: ChannelType,
    /// The guild it was in.
    pub guild_id: u64,
    /// The channel it belonged to.
    pub parent_id: u64,
    /// The thread, if it was in the cache.
    pub thread: Option<Thread>,
}

/// The payload of `on_raw_thread_member_remove`.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct RawThreadMembersUpdate {
    /// The thread that members left.
    pub thread_id: u64,
    /// The guild it is in.
    pub guild_id: u64,
    /// The approximate number of members, which stops at 50.
    pub member_count: u32,
    /// The JSON object that Discord sent.
    pub data: Arc<Value>,
}

/// The payload of `on_raw_member_remove`.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct RawMemberRemoveEvent {
    /// Who left: a member if they were in the cache, otherwise a user.
    pub user: MemberOrUser,
    /// The guild they left.
    pub guild_id: u64,
}

/// The payload of `on_raw_app_command_permissions_update`.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct RawAppCommandPermissionsUpdateEvent {
    /// The command whose permissions changed, or the application if it is about all its commands.
    pub target_id: u64,
    /// The application the command belongs to.
    pub application_id: u64,
    /// The guild it happened in.
    pub guild: Guild,
    /// The new permissions.
    pub permissions: Vec<AppCommandPermissions>,
}

/// The payload of `on_raw_typing`.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct RawTypingEvent {
    /// Where the user is typing.
    pub channel_id: u64,
    /// Who is typing.
    pub user_id: u64,
    /// Who is typing, if that could be found out.
    pub user: Option<MemberOrUser>,
    /// When the user started typing.
    pub timestamp: DateTime,
    /// The guild it happens in, or `None` in private channels.
    pub guild_id: Option<u64>,
}

/// The payload of `on_raw_poll_vote_add` and `on_raw_poll_vote_remove`.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct RawPollVoteActionEvent {
    /// Who voted.
    pub user_id: u64,
    /// The channel the poll is in.
    pub channel_id: u64,
    /// The message with the poll.
    pub message_id: u64,
    /// The guild the poll is in, or `None` in private channels.
    pub guild_id: Option<u64>,
    /// The answer that the vote is about.
    pub answer_id: u32,
}
