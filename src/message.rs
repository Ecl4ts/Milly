//! Messages.

use std::fmt;
use std::sync::Arc;

use serde::Deserialize;

use crate::Guild;
use crate::channel::MessageableChannel;
use crate::embeds::Embed;
use crate::enums::MessageType;
use crate::flags::MessageFlags;
use crate::internal;
use crate::member::{MemberOrUser, MemberPayload};
use crate::state::State;
use crate::user::{User, UserData};
use crate::utils::DateTime;

/// What is stored about a message. Reach it through [`Message`], which dereferences to it.
#[derive(Clone, Debug, Deserialize)]
#[non_exhaustive]
pub struct MessageData {
    /// The message's unique ID.
    #[serde(deserialize_with = "internal::id")]
    pub id: u64,
    #[serde(deserialize_with = "internal::id")]
    pub(crate) channel_id: u64,
    #[serde(default, deserialize_with = "internal::opt_id")]
    pub(crate) guild_id: Option<u64>,
    pub(crate) author: Arc<UserData>,
    /// The member part of the author, only in gateway events.
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    pub(crate) member: Option<MemberPayload>,
    /// The text of the message. Empty without the `message_content` intent, except in direct
    /// messages, in messages that mention the bot and in the bot's own messages.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub content: String,
    /// The type of message.
    #[serde(rename = "type", default)]
    pub type_: MessageType,
    /// The embeds of the message.
    #[serde(default, deserialize_with = "internal::lenient")]
    pub embeds: Vec<Embed>,
    /// Whether the message was sent with text-to-speech.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub tts: bool,
    /// Whether the message is pinned.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub pinned: bool,
    /// Whether the message mentions everyone. This does not check whether `@everyone` or `@here`
    /// is in the text.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub mention_everyone: bool,
    /// The webhook that sent the message, if one did.
    #[serde(default, deserialize_with = "internal::opt_id")]
    pub webhook_id: Option<u64>,
    /// The application that sent the message, if one did.
    #[serde(default, deserialize_with = "internal::opt_id")]
    pub application_id: Option<u64>,
    /// The approximate position of the message in a thread.
    #[serde(default)]
    pub position: Option<u32>,
    #[serde(default, deserialize_with = "internal::bits")]
    pub(crate) flags: u64,
    #[serde(default)]
    pub(crate) edited_timestamp: Option<DateTime>,
}

/// A message.
#[derive(Clone)]
pub struct Message {
    /// Who sent the message.
    pub author: MemberOrUser,
    /// Where the message was sent.
    pub channel: MessageableChannel,
    /// The guild the message was sent in, if any.
    pub guild: Option<Guild>,
    pub(crate) state: State,
    pub(crate) data: Arc<MessageData>,
}
handle!(Message => MessageData);

impl Message {
    /// Attaches a message to its channel. The author becomes a cached member where possible.
    pub(crate) fn new(state: &State, channel: MessageableChannel, data: Arc<MessageData>) -> Self {
        let guild = channel.guild().or_else(|| state.get_guild(data.guild_id?));
        let author = match &guild {
            Some(guild) if data.webhook_id.is_none() => {
                match (guild.get_member(data.author.id), &data.member) {
                    (Some(member), _) => member.into(),
                    (None, Some(member)) => {
                        guild.member(&Arc::new(member.clone().into_data(data.author.clone()))).into()
                    }
                    (None, None) => User::new(state, data.author.clone()).into(),
                }
            }
            _ => User::new(state, data.author.clone()).into(),
        };
        Self { author, channel, guild, state: state.clone(), data }
    }

    /// Attaches a message to whatever channel the cache has for it.
    pub(crate) fn resolve(state: &State, data: Arc<MessageData>) -> Self {
        let channel = state.messageable(data.channel_id, data.guild_id);
        Self::new(state, channel, data)
    }

    /// Deletes the message in the background after a delay, ignoring errors.
    pub(crate) fn delete_later(&self, delay: std::time::Duration) {
        let message = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            let route = route!(DELETE "/channels/{channel_id}/messages/{message_id}",
                channel_id = message.channel.id, message_id = message.id);
            let _ = message.state.http.execute(route).await;
        });
    }

    /// The flags on the message.
    pub fn flags(&self) -> MessageFlags {
        MessageFlags::from_value(self.data.flags)
    }

    /// When the message was last edited.
    pub fn edited_at(&self) -> Option<DateTime> {
        self.edited_timestamp
    }

    /// A link that opens the message in the client.
    pub fn jump_url(&self) -> String {
        let guild = self.guild.as_ref().map_or_else(|| "@me".to_owned(), |guild| guild.id.to_string());
        format!("https://discord.com/channels/{guild}/{}/{}", self.channel.id, self.id)
    }
}

impl fmt::Debug for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<Message id={} channel={:?} type={:?} author={:?} flags={:?}>",
            self.id,
            self.channel,
            self.type_,
            self.author,
            self.flags()
        )
    }
}
