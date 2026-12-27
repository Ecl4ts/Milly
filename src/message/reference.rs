//! References from one message to another.

use std::fmt;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::{Value, json};

use super::{Message, PartialMessage, jump_url};
use crate::channel::MessageableChannel;
use crate::enums::{MessageReferenceType, MessageType};
use crate::internal::{self, JsonMap};
use crate::poll::PollData;
use crate::state::State;

/// What Discord sends about a reference.
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct ReferenceData {
    #[serde(rename = "type", default)]
    type_: MessageReferenceType,
    #[serde(default, deserialize_with = "internal::opt_id")]
    pub(crate) message_id: Option<u64>,
    #[serde(deserialize_with = "internal::id")]
    channel_id: u64,
    #[serde(default, deserialize_with = "internal::opt_id")]
    guild_id: Option<u64>,
    #[serde(default)]
    fail_if_not_exists: Option<bool>,
}

impl ReferenceData {
    pub(super) fn resolve(&self, message: &Message) -> MessageReference {
        let state = &message.state;
        let resolved = message.data.referenced.as_ref().map(|referenced| match referenced {
            None => ResolvedMessage::Deleted(DeletedReferencedMessage {
                message_id: self.message_id.unwrap_or_default(),
                channel_id: self.channel_id,
                guild_id: self.guild_id,
            }),
            Some(data) => {
                let mut data = data.clone();
                if message.type_ == MessageType::PollResult
                    && let Some(poll) = &data.poll
                {
                    let mut poll = PollData::clone(poll);
                    poll.update_from_result(&message.data);
                    Arc::make_mut(&mut data).extras_mut().poll = Some(Arc::new(poll));
                }
                // The message that a thread starts with is in the channel around the thread, and one
                // that a pin or reply refers to is usually in the same channel.
                let message = if data.channel_id == message.channel.id {
                    Message::new(state, message.channel.clone(), data)
                } else {
                    let channel = state.messageable(data.channel_id, self.guild_id);
                    Message::new(state, channel, data)
                };
                ResolvedMessage::Message(Box::new(message))
            }
        });
        MessageReference {
            type_: self.type_,
            message_id: self.message_id,
            channel_id: self.channel_id,
            guild_id: self.guild_id,
            fail_if_not_exists: self.fail_if_not_exists.unwrap_or(true),
            resolved,
            state: Some(state.clone()),
        }
    }
}

/// Points to a message: the one that a reply answers, a forward contains or a system message is about.
///
/// To reply to a message or to forward it, [`Message::reply`] and [`Message::forward`] are easier. To
/// refer to a message by its ID:
///
/// ```no_run
/// # use discord::prelude::*;
/// # use discord::MessageReference;
/// # async fn f(channel: discord::TextChannel) -> discord::Result<()> {
/// let reference = MessageReference::new(80088516616269824, channel.id).fail_if_not_exists(false);
/// channel.send("Found it").reference(reference).await?;
/// # Ok(()) }
/// ```
#[derive(Clone)]
#[non_exhaustive]
pub struct MessageReference {
    /// The type of reference.
    pub type_: MessageReferenceType,
    /// The ID of the message that is referred to. `None` for some system messages, such as the one
    /// about following a channel.
    pub message_id: Option<u64>,
    /// The channel of that message.
    pub channel_id: u64,
    /// The guild of that message.
    pub guild_id: Option<u64>,
    /// Whether sending fails if the message no longer exists. Otherwise it is sent as a normal message.
    pub fail_if_not_exists: bool,
    /// The message itself, if Discord sent it along. `None` means that it did not, for example because it
    /// was not possible to fetch it, and a deleted message is [`ResolvedMessage::Deleted`].
    pub resolved: Option<ResolvedMessage>,
    state: Option<State>,
}

impl MessageReference {
    /// Refers to a message as a reply does.
    pub fn new(message_id: u64, channel_id: u64) -> Self {
        Self {
            type_: MessageReferenceType::Default,
            message_id: Some(message_id),
            channel_id,
            guild_id: None,
            fail_if_not_exists: true,
            resolved: None,
            state: None,
        }
    }

    /// Refers to an existing message. [`Message::to_reference`] does the same.
    pub fn from_message(message: &Message) -> Self {
        message.to_reference()
    }

    pub(super) fn from_partial(message: &PartialMessage) -> Self {
        Self {
            guild_id: message.guild_id(),
            state: Some(message.channel.state().clone()),
            ..Self::new(message.id, message.channel.id)
        }
    }

    /// Sets the guild of the message.
    pub fn guild_id(mut self, guild_id: u64) -> Self {
        self.guild_id = Some(guild_id);
        self
    }

    /// Sets the type of reference.
    pub fn type_(mut self, type_: MessageReferenceType) -> Self {
        self.type_ = type_;
        self
    }

    /// Sets whether sending fails if the message no longer exists, which is the default.
    pub fn fail_if_not_exists(mut self, fail: bool) -> Self {
        self.fail_if_not_exists = fail;
        self
    }

    /// The message from the cache, if it is there.
    pub fn cached_message(&self) -> Option<Message> {
        self.state.as_ref()?.get_message(self.message_id?)
    }

    /// A link that opens the message in the client.
    pub fn jump_url(&self) -> String {
        match self.message_id {
            Some(id) => jump_url(self.guild_id, self.channel_id, id),
            None => jump_url(self.guild_id, self.channel_id, "None"),
        }
    }

    /// The form that Discord takes.
    pub fn to_dict(&self) -> Value {
        let mut dict = JsonMap::new();
        dict.put("type", self.type_);
        dict.opt("message_id", &self.message_id.map(|id| id.to_string()));
        dict.put("channel_id", self.channel_id.to_string());
        dict.opt("guild_id", &self.guild_id.map(|id| id.to_string()));
        dict.put("fail_if_not_exists", self.fail_if_not_exists);
        dict.into()
    }
}

impl fmt::Debug for MessageReference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<MessageReference message_id={:?} channel_id={} guild_id={:?}>",
            self.message_id, self.channel_id, self.guild_id
        )
    }
}

/// The message that a reference resolved to.
#[derive(Clone, Debug)]
pub enum ResolvedMessage {
    /// The message.
    Message(Box<Message>),
    /// The message was deleted.
    Deleted(DeletedReferencedMessage),
}

impl ResolvedMessage {
    /// The message, unless it was deleted.
    pub fn as_message(&self) -> Option<&Message> {
        match self {
            Self::Message(message) => Some(message),
            Self::Deleted(_) => None,
        }
    }
}

/// What is known about a referenced message that was deleted.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct DeletedReferencedMessage {
    message_id: u64,
    channel_id: u64,
    guild_id: Option<u64>,
}

impl DeletedReferencedMessage {
    /// The ID of the deleted message.
    pub fn id(&self) -> u64 {
        self.message_id
    }
    /// The channel that the message was in.
    pub fn channel_id(&self) -> u64 {
        self.channel_id
    }
    /// The guild that the message was in.
    pub fn guild_id(&self) -> Option<u64> {
        self.guild_id
    }
}

impl fmt::Debug for DeletedReferencedMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<DeletedReferencedMessage id={} channel_id={} guild_id={:?}>",
            self.message_id, self.channel_id, self.guild_id
        )
    }
}

/// What the `reference` argument of `send` takes: a message, partial message or [`MessageReference`].
pub trait ToMessageReference {
    /// The form that Discord takes.
    fn to_message_reference_dict(&self) -> Value;
}

impl<T: ToMessageReference + ?Sized> ToMessageReference for &T {
    fn to_message_reference_dict(&self) -> Value {
        (**self).to_message_reference_dict()
    }
}
impl ToMessageReference for MessageReference {
    fn to_message_reference_dict(&self) -> Value {
        self.to_dict()
    }
}
impl ToMessageReference for PartialMessage {
    fn to_message_reference_dict(&self) -> Value {
        let mut dict =
            json!({ "message_id": self.id.to_string(), "channel_id": self.channel.id.to_string() });
        if let Some(guild_id) = self.guild_id() {
            dict["guild_id"] = guild_id.to_string().into();
        }
        dict
    }
}
impl ToMessageReference for Message {
    fn to_message_reference_dict(&self) -> Value {
        self.to_partial().to_message_reference_dict()
    }
}

impl MessageableChannel {
    /// The guild's ID, even if the guild is not in the cache.
    pub(crate) fn guild_id(&self) -> Option<u64> {
        match self {
            Self::Partial(channel) => channel.guild_id,
            channel => channel.guild().map(|guild| guild.id),
        }
    }
}
