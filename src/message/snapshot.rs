//! The copies inside forwarded messages.

use std::fmt;
use std::sync::Arc;

use serde::Deserialize;

use super::{MentionKind, Message, raw_mentions};
use crate::attachment::Attachment;
use crate::components::Component;
use crate::embeds::Embed;
use crate::enums::MessageType;
use crate::flags::MessageFlags;
use crate::internal;
use crate::state::State;
use crate::sticker::{StickerItem, StickerItemData};
use crate::utils::DateTime;

#[derive(Deserialize)]
pub(super) struct SnapshotPayload {
    pub(super) message: MessageSnapshotData,
}

/// What is stored about a [`MessageSnapshot`], which dereferences to it.
#[derive(Clone, Debug, Deserialize)]
#[non_exhaustive]
pub struct MessageSnapshotData {
    /// The type of the forwarded message.
    #[serde(rename = "type", default)]
    pub type_: MessageType,
    /// The text of the forwarded message.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub content: String,
    /// The embeds of the forwarded message.
    #[serde(default, deserialize_with = "internal::lenient")]
    pub embeds: Vec<Embed>,
    /// The attachments of the forwarded message.
    #[serde(default, deserialize_with = "internal::lenient")]
    pub attachments: Vec<Attachment>,
    /// The components of the forwarded message.
    #[serde(default, deserialize_with = "internal::lenient")]
    pub components: Vec<Component>,
    /// When the forwarded message was created.
    #[serde(rename = "timestamp")]
    pub created_at: DateTime,
    #[serde(default)]
    edited_timestamp: Option<DateTime>,
    #[serde(default, deserialize_with = "internal::bits")]
    flags: u64,
    #[serde(rename = "sticker_items", default, deserialize_with = "internal::lenient")]
    stickers: Vec<StickerItemData>,
}

/// A copy of a forwarded message, as it was when it was forwarded.
///
/// Discord leaves out who wrote the message and where. See [`Message::reference`] for its ID.
#[derive(Clone)]
pub struct MessageSnapshot {
    pub(super) state: State,
    pub(super) data: Arc<MessageSnapshotData>,
}

impl std::ops::Deref for MessageSnapshot {
    type Target = MessageSnapshotData;
    fn deref(&self) -> &MessageSnapshotData {
        &self.data
    }
}

impl MessageSnapshot {
    /// When the forwarded message was last edited.
    pub fn edited_at(&self) -> Option<DateTime> {
        self.edited_timestamp
    }

    /// The flags of the forwarded message.
    pub fn flags(&self) -> MessageFlags {
        MessageFlags::from_value(self.data.flags)
    }

    /// The stickers in the forwarded message.
    pub fn stickers(&self) -> Vec<StickerItem> {
        self.data
            .stickers
            .iter()
            .map(|data| StickerItem { state: self.state.clone(), data: data.clone() })
            .collect()
    }

    /// The IDs of the users mentioned with `<@user_id>` in the text.
    pub fn raw_mentions(&self) -> Vec<u64> {
        raw_mentions(&self.content, MentionKind::User)
    }

    /// The IDs of the channels mentioned with `<#channel_id>` in the text.
    pub fn raw_channel_mentions(&self) -> Vec<u64> {
        raw_mentions(&self.content, MentionKind::Channel)
    }

    /// The IDs of the roles mentioned with `<@&role_id>` in the text.
    pub fn raw_role_mentions(&self) -> Vec<u64> {
        raw_mentions(&self.content, MentionKind::Role)
    }

    /// The original message, if the cache has one that looks the same.
    pub fn cached_message(&self) -> Option<Message> {
        self.state.find_message(|message| {
            crate::utils::snowflake_time(message.id) == self.created_at
                && message.edited_timestamp == self.edited_timestamp
                && message.content == self.content
                && message.embeds == self.embeds
                && message.stickers == self.data.stickers
                && message.attachments == self.attachments
                && message.flags == self.data.flags
        })
    }
}

impl fmt::Debug for MessageSnapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<MessageSnapshot type={:?} created_at={:?} flags={:?}>",
            self.type_,
            self.created_at,
            self.flags()
        )
    }
}
