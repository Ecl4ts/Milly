//! Requests that act on one message.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use serde_json::value::RawValue;

use super::{Message, MessageData, MessageReference, jump_url};
use crate::abc::{Messageable, SendMessage, Snowflake};
use crate::attachment::AttachmentOrFile;
use crate::channel::MessageableChannel;
use crate::emoji::EmojiInputType;
use crate::enums::MessageReferenceType;
use crate::errors::{Error, Result};
use crate::flags::MessageFlags;
use crate::http::MessageParams;
use crate::internal::JsonMap;
use crate::state::State;
use crate::threads::{Thread, ThreadData};
use crate::{Channel, File, Guild};

/// A message of which only the ID and the channel are known.
///
/// Get one with `get_partial_message` on a channel, to work with a message without fetching it first.
/// [`fetch`](Self::fetch) gets the rest.
#[derive(Clone)]
pub struct PartialMessage {
    /// The unique ID of the message.
    pub id: u64,
    /// The channel that the message is in.
    pub channel: MessageableChannel,
    /// The guild that the message is in, if any.
    pub guild: Option<Guild>,
    pub(crate) webhook: Option<Arc<crate::Webhook>>,
}
handle!(@id PartialMessage);

impl PartialMessage {
    /// Refers to a message in a channel. `get_partial_message` on the channel does the same.
    ///
    /// Fails with a `TypeError` for channels that cannot have messages.
    pub fn new(channel: impl Into<Channel>, id: u64) -> Result<Self> {
        let channel = channel.into();
        let kind = channel.kind_name();
        let channel = MessageableChannel::try_from(channel).map_err(|_| {
            Error::type_(format!(
                "expected PartialMessageable, TextChannel, StageChannel, VoiceChannel, DMChannel or \
                 Thread not {kind}"
            ))
        })?;
        Ok(Self::from_channel(channel, id))
    }

    pub(crate) fn from_channel(channel: MessageableChannel, id: u64) -> Self {
        Self { id, guild: channel.guild(), channel, webhook: None }
    }

    pub(super) fn to_partial(&self) -> Self {
        self.clone()
    }

    pub(super) fn guild_id(&self) -> Option<u64> {
        self.guild.as_ref().map(|guild| guild.id).or_else(|| self.channel.guild_id())
    }

    fn state(&self) -> &State {
        self.channel.state()
    }

    /// The thread that was started from the message, if the bot knows it.
    pub fn thread(&self) -> Option<Thread> {
        self.guild.as_ref()?.get_thread(self.id)
    }

    /// Deletes the message in the background after a delay, ignoring errors.
    pub(super) fn delete_later(&self, delay: Duration) {
        let message = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            let _ = message.delete().await;
        });
    }
}

impl fmt::Debug for PartialMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<PartialMessage id={} channel={:?}>", self.id, self.channel)
    }
}

impl Message {
    pub(super) fn to_partial(&self) -> PartialMessage {
        PartialMessage {
            id: self.id,
            channel: self.channel.clone(),
            guild: self.guild.clone(),
            webhook: self.webhook.clone(),
        }
    }

    /// Adds files to the message, keeping the ones that it has.
    ///
    /// ```no_run
    /// # async fn f(message: discord::Message) -> discord::Result<()> {
    /// message.add_files([discord::File::new("log.txt")?]).await?;
    /// # Ok(()) }
    /// ```
    pub fn add_files(&self, files: impl IntoIterator<Item = File>) -> EditMessage {
        let old = self.attachments.iter().map(AttachmentOrFile::from);
        self.edit().attachments(old.chain(files.into_iter().map(AttachmentOrFile::from)).collect::<Vec<_>>())
    }

    /// Removes attachments from the message.
    pub fn remove_attachments<'a>(
        &self,
        attachments: impl IntoIterator<Item = &'a crate::Attachment>,
    ) -> EditMessage {
        let removed: Vec<u64> = attachments.into_iter().map(|attachment| attachment.id).collect();
        self.edit().attachments(self.attachments.iter().filter(|old| !removed.contains(&old.id)))
    }
}

macro_rules! message_requests {
    ($type:ident) => {
        impl $type {
            /// A link that opens the message in the client.
            pub fn jump_url(&self) -> String {
                let message = self.to_partial();
                jump_url(message.guild_id(), message.channel.id, message.id)
            }

            /// Gets the message from Discord.
            pub async fn fetch(&self) -> Result<Message> {
                let message = self.to_partial();
                let route = route!(GET "/channels/{channel_id}/messages/{message_id}",
                    channel_id = message.channel.id, message_id = message.id);
                let data: MessageData = message.state().http.request(route).await?;
                Ok(Message::new(message.state(), message.channel.clone(), Arc::new(data)))
            }

            /// Deletes the message. The bot can always delete its own messages; for others it needs
            /// `manage_messages`.
            ///
            /// ```no_run
            /// # use std::time::Duration;
            /// # async fn f(message: discord::Message) -> discord::Result<()> {
            /// message.delete().delay(Duration::from_secs(5)).await?;
            /// # Ok(()) }
            /// ```
            pub fn delete(&self) -> DeleteMessage {
                DeleteMessage::new(self.to_partial())
            }

            /// Edits the message, which must be from the bot.
            ///
            /// The new message is returned; this one stays as it was.
            ///
            /// ```no_run
            /// # async fn f(message: discord::Message) -> discord::Result<()> {
            /// let message = message.edit().content("Better").embed(None).await?;
            /// # Ok(()) }
            /// ```
            pub fn edit(&self) -> EditMessage {
                EditMessage::new(self.to_partial(), self.known_flags())
            }

            /// Publishes the message to the channels that follow this news channel.
            ///
            /// For messages of others the bot needs `manage_messages`.
            pub async fn publish(&self) -> Result<()> {
                let message = self.to_partial();
                let route = route!(POST "/channels/{channel_id}/messages/{message_id}/crosspost",
                    channel_id = message.channel.id, message_id = message.id);
                message.state().http.execute(route).await
            }

            /// Pins the message. The bot needs `pin_messages`, except in private channels.
            pub fn pin(&self) -> PinMessage {
                PinMessage::new(self.to_partial(), true)
            }

            /// Unpins the message. The bot needs `pin_messages`, except in private channels.
            pub fn unpin(&self) -> PinMessage {
                PinMessage::new(self.to_partial(), false)
            }

            /// Reacts to the message with an emoji: a `&str` such as `"👍"` or `"<:name:id>"`, an
            /// [`Emoji`](crate::Emoji), a [`PartialEmoji`](crate::PartialEmoji) or a
            /// [`Reaction`](crate::Reaction).
            ///
            /// The bot needs `read_message_history`, and `add_reactions` if nobody has reacted with this
            /// emoji yet.
            pub async fn add_reaction(&self, emoji: impl Into<EmojiInputType>) -> Result<()> {
                let (message, emoji) = (self.to_partial(), emoji.into().as_reaction());
                let route = route!(PUT "/channels/{channel_id}/messages/{message_id}/reactions/{emoji}/@me",
                    channel_id = message.channel.id, message_id = message.id, emoji = emoji);
                message.state().http.execute(route).await
            }

            /// Removes the reaction of a user. The bot needs `manage_messages` for reactions of others.
            pub async fn remove_reaction(
                &self,
                emoji: impl Into<EmojiInputType>,
                member: impl Snowflake,
            ) -> Result<()> {
                let (message, emoji, user_id) = (self.to_partial(), emoji.into().as_reaction(), member.id());
                let own = message.state().self_user().is_some_and(|user| user.id == user_id);
                let user = if own { "@me".to_owned() } else { user_id.to_string() };
                if let Some(webhook) = &message.webhook {
            let request = webhook.message_request(reqwest::Method::DELETE, message.id, None)?;
            return message.state().http.execute(request).await;
        }
        let route = route!(DELETE "/channels/{channel_id}/messages/{message_id}/reactions/{emoji}/{member_id}",
                    channel_id = message.channel.id, message_id = message.id, emoji = emoji, member_id = user);
                message.state().http.execute(route).await
            }

            /// Removes all reactions with one emoji. The bot needs `manage_messages`.
            pub async fn clear_reaction(&self, emoji: impl Into<EmojiInputType>) -> Result<()> {
                let (message, emoji) = (self.to_partial(), emoji.into().as_reaction());
                let route = route!(DELETE "/channels/{channel_id}/messages/{message_id}/reactions/{emoji}",
                    channel_id = message.channel.id, message_id = message.id, emoji = emoji);
                message.state().http.execute(route).await
            }

            /// Removes all reactions. The bot needs `manage_messages`.
            pub async fn clear_reactions(&self) -> Result<()> {
                let message = self.to_partial();
                let route = route!(DELETE "/channels/{channel_id}/messages/{message_id}/reactions",
                    channel_id = message.channel.id, message_id = message.id);
                message.state().http.execute(route).await
            }

            /// Starts a public thread from the message. The bot needs `create_public_threads`.
            pub fn create_thread(&self, name: impl Into<String>) -> CreateThreadFromMessage {
                CreateThreadFromMessage::new(self.to_partial(), name.into())
            }

            /// Gets the thread that was started from the message from Discord.
            ///
            /// [`thread`](Self::thread) does not need a request.
            pub async fn fetch_thread(&self) -> Result<Thread> {
                let message = self.to_partial();
                let Some(guild) = &message.guild else { return Err(no_guild()) };
                match guild.fetch_channel(message.id).await? {
                    Channel::Thread(thread) => Ok(thread),
                    channel => Err(Error::InvalidData(format!(
                        "Expected a thread, received a {} instead.", channel.kind_name()
                    ))),
                }
            }

            /// Replies to the message: [`send`](crate::abc::Messageable::send) in the same channel with
            /// this message as the reference.
            ///
            /// ```no_run
            /// # async fn f(message: discord::Message) -> discord::Result<()> {
            /// message.reply("Hello!").mention_author(false).await?;
            /// # Ok(()) }
            /// ```
            pub fn reply(&self, content: impl ToString) -> SendMessage {
                let message = self.to_partial();
                message.channel.send(content).reference(&message)
            }

            /// Forwards the message to another channel or user.
            pub fn forward(&self, destination: &impl Messageable) -> ForwardMessage {
                ForwardMessage::new(self.to_partial(), destination.send(""))
            }

            /// Ends the poll in the message, which must be from the bot, and returns the new message.
            pub async fn end_poll(&self) -> Result<Message> {
                let message = self.to_partial();
                let route = route!(POST "/channels/{channel_id}/polls/{message_id}/expire",
                    channel_id = message.channel.id, message_id = message.id);
                let data: MessageData = message.state().http.request(route).await?;
                Ok(Message::new(message.state(), message.channel.clone(), Arc::new(data)))
            }

            /// Makes a reference to the message, for the `reference` argument of `send`. Set
            /// `fail_if_not_exists` and `type_` on the result.
            pub fn to_reference(&self) -> MessageReference {
                MessageReference::from_partial(&self.to_partial())
            }
        }
    };
}

impl PartialMessage {
    fn known_flags(&self) -> u64 {
        0
    }
}
impl Message {
    fn known_flags(&self) -> u64 {
        self.data.flags
    }
}
message_requests!(PartialMessage);
message_requests!(Message);

fn no_guild() -> Error {
    Error::value("This message does not have guild info attached.")
}

builder! {
    /// The request made by [`Message::delete`].
    pub struct DeleteMessage => () {
        [message: PartialMessage],
        /// Deletes the message later, in the background. Errors are ignored then.
        delay: [set] Duration,
    }
}

impl DeleteMessage {
    async fn run(self) -> Result<()> {
        let message = self.message;
        if let Some(delay) = self.delay {
            message.delete_later(delay);
            return Ok(());
        }
        let route = route!(DELETE "/channels/{channel_id}/messages/{message_id}",
            channel_id = message.channel.id, message_id = message.id);
        message.state().http.execute(route).await
    }
}

builder! {
    /// The request made by [`Message::pin`] and [`Message::unpin`].
    pub struct PinMessage => () {
        [message: PartialMessage, pin: bool],
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl PinMessage {
    async fn run(self) -> Result<()> {
        let (channel_id, message_id) = (self.message.channel.id, self.message.id);
        let route = if self.pin {
            route!(PUT "/channels/{channel_id}/messages/pins/{message_id}",
                channel_id = channel_id, message_id = message_id)
        } else {
            route!(DELETE "/channels/{channel_id}/messages/pins/{message_id}",
                channel_id = channel_id, message_id = message_id)
        };
        self.message.state().http.execute(route.reason(self.reason)).await
    }
}

builder! {
    /// The request made by [`Message::create_thread`].
    pub struct CreateThreadFromMessage => Thread {
        [message: PartialMessage, name: String],
        /// The minutes without activity after which the thread is hidden: 60, 1440, 4320 or 10080. The
        /// default is the channel's.
        auto_archive_duration: [set] u32,
        /// The seconds that members have to wait between messages, up to 21600.
        slowmode_delay: [set] u32,
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl CreateThreadFromMessage {
    async fn run(self) -> Result<Thread> {
        let message = self.message;
        let Some(guild) = message.guild.clone() else { return Err(no_guild()) };
        let default = match &message.channel {
            MessageableChannel::Text(channel) => channel.default_auto_archive_duration,
            _ => 1440,
        };
        let mut payload = JsonMap::new();
        payload
            .put("name", self.name)
            .put("auto_archive_duration", self.auto_archive_duration.unwrap_or(default))
            .opt("rate_limit_per_user", &self.slowmode_delay);
        let route = route!(POST "/channels/{channel_id}/messages/{message_id}/threads",
            channel_id = message.channel.id, message_id = message.id);
        let route = route.body(payload).reason(self.reason);
        let data: Box<RawValue> = message.state().http.request(route).await?;
        Ok(Thread { guild, data: Arc::new(ThreadData::from_json(data.get())?) })
    }
}

/// The request made by [`Message::forward`].
#[must_use = "a request does nothing until it is awaited"]
pub struct ForwardMessage {
    message: PartialMessage,
    request: SendMessage,
    fail_if_not_exists: bool,
}

impl ForwardMessage {
    fn new(message: PartialMessage, request: SendMessage) -> Self {
        Self { message, request, fail_if_not_exists: true }
    }

    /// Whether to fail if the message no longer exists, which is the default.
    pub fn fail_if_not_exists(mut self, fail: bool) -> Self {
        self.fail_if_not_exists = fail;
        self
    }
}

impl IntoFuture for ForwardMessage {
    type Output = Result<Message>;
    type IntoFuture = crate::internal::BoxFuture<'static, Self::Output>;
    fn into_future(self) -> Self::IntoFuture {
        let reference = self
            .message
            .to_reference()
            .type_(MessageReferenceType::Forward)
            .fail_if_not_exists(self.fail_if_not_exists);
        self.request.reference(reference).into_future()
    }
}

/// The request made by [`Message::edit`]. Only what is set here changes.
#[must_use = "a request does nothing until it is awaited"]
pub struct EditMessage {
    message: PartialMessage,
    flags: u64,
    params: MessageParams,
}

message_setters!(EditMessage: content, edit_embed, embeds, attachments, delete_after, allowed_mentions, view);

impl EditMessage {
    fn new(message: PartialMessage, flags: u64) -> Self {
        Self { message, flags, params: MessageParams::default() }
    }

    /// Whether to hide the embeds that Discord makes for links. This also works on messages of others if
    /// the bot has `manage_messages`.
    pub fn suppress(mut self, suppress: bool) -> Self {
        self.params.flags = Some(MessageFlags::from_value(self.flags).suppress_embeds(suppress));
        self
    }

    async fn run(self) -> Result<Message> {
        let Self { message, params, .. } = self;
        let state = message.state().clone();
        let view = params.view.clone();
        if view.is_some() {
            // The old view must not react to its components while the message changes.
            state.view_store.remove_message_tracking(message.id);
        }
        // Without new text, Discord does not look at mentions again.
        let defaults = if params.content.is_some() { state.allowed_mentions() } else { None };
        let delete_after = params.delete_after;
        let body = params.into_body(defaults.as_ref())?;
        let request = match &message.webhook {
            Some(webhook) => webhook
                .message_request(reqwest::Method::PATCH, message.id, None)?
                .query("with_components", u8::from(view.as_ref().is_some_and(Option::is_some))),
            None => route!(PATCH "/channels/{channel_id}/messages/{message_id}",
                channel_id = message.channel.id, message_id = message.id)
            .into(),
        };
        let data: MessageData = state.http.request(request.body(body)).await?;
        let mut edited = Message::new(&state, message.channel.clone(), Arc::new(data));
        edited.webhook.clone_from(&message.webhook);
        if let Some(view) = view.flatten()
            && !view.0.is_finished()
            && view.0.is_dispatchable()
        {
            view.0.attached(&state, Some(message.id));
        }
        if let Some(delay) = delete_after {
            message.delete_later(delay);
        }
        Ok(edited)
    }
}

impl IntoFuture for EditMessage {
    type Output = Result<Message>;
    type IntoFuture = crate::internal::BoxFuture<'static, Self::Output>;
    fn into_future(self) -> Self::IntoFuture {
        Box::pin(self.run())
    }
}
