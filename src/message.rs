//! Messages.

mod interaction;
mod parts;
mod reference;
mod requests;
mod snapshot;
mod system;

use std::fmt;
use std::ops::{Deref, Range};
use std::sync::Arc;

use serde::{Deserialize, Deserializer};
use serde_json::value::RawValue;

pub use self::interaction::{MessageInteraction, MessageInteractionMetadata};
pub use self::parts::{
    CallMessage, GuildProductPurchase, MessageActivity, MessageApplication, PurchaseNotification,
    RoleSubscriptionInfo,
};
pub use self::reference::{DeletedReferencedMessage, MessageReference, ResolvedMessage, ToMessageReference};
pub use self::requests::{
    CreateThreadFromMessage, DeleteMessage, EditMessage, ForwardMessage, PartialMessage, PinMessage,
};
pub use self::snapshot::{MessageSnapshot, MessageSnapshotData};

use self::interaction::{InteractionData, InteractionMetadataData};
use self::parts::CallData;
use self::reference::ReferenceData;
use self::snapshot::SnapshotPayload;
use crate::attachment::Attachment;
use crate::channel::MessageableChannel;
use crate::components::Component;
use crate::embeds::Embed;
use crate::enums::MessageType;
use crate::flags::MessageFlags;
use crate::internal;
use crate::member::{MemberOrUser, MemberPayload};
use crate::poll::{Poll, PollData};
use crate::reaction::{Reaction, ReactionData};
use crate::state::State;
use crate::sticker::{StickerItem, StickerItemData};
use crate::threads::{Thread, ThreadData};
use crate::user::{User, UserData};
use crate::utils::DateTime;
use crate::{Guild, GuildChannel, Role};

/// What is stored about a message. Reach it through [`Message`], which dereferences to it.
///
/// Things that few messages have, such as [`application`](MessageExtras::application), are in
/// [`MessageExtras`], which this dereferences to.
#[derive(Clone, Debug, Deserialize)]
#[serde(from = "MessagePayload")]
#[non_exhaustive]
pub struct MessageData {
    /// The unique ID of the message.
    pub id: u64,
    pub(crate) channel_id: u64,
    pub(crate) guild_id: Option<u64>,
    pub(crate) author: Arc<UserData>,
    pub(crate) member: Option<Box<MemberPayload>>,
    /// The text of the message. Empty without the `message_content` intent, except in direct messages
    /// and messages that mention the bot.
    pub content: String,
    /// The type of message. Usually this is `MessageType::Default`.
    pub type_: MessageType,
    /// The embeds in the message.
    pub embeds: Vec<Embed>,
    /// The files attached to the message.
    pub attachments: Vec<Attachment>,
    /// The buttons, menus and other components in the message.
    pub components: Vec<Component>,
    /// Whether the message was read aloud.
    pub tts: bool,
    /// Whether the message is pinned.
    pub pinned: bool,
    /// Whether the message mentions everyone. It says nothing about whether the text contains
    /// `@everyone`, only whether that actually had an effect.
    pub mention_everyone: bool,
    /// The webhook that sent the message, if one did.
    pub webhook_id: Option<u64>,
    /// The application that sent the message, if one did.
    pub application_id: Option<u64>,
    /// The approximate position of the message in a thread.
    pub position: Option<u32>,
    /// A value that the sender chose to recognise the message.
    pub nonce: Option<String>,
    pub(crate) mentions: Vec<MentionData>,
    pub(crate) mention_roles: Box<[u64]>,
    pub(crate) reactions: Vec<ReactionData>,
    pub(crate) stickers: Vec<StickerItemData>,
    pub(crate) flags: u64,
    pub(crate) edited_timestamp: Option<DateTime>,
    extras: Option<Box<MessageExtras>>,
}

/// The parts of a message that most messages do not have. [`Message`] dereferences to it.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct MessageExtras {
    /// The activity associated with the message. Sent with Rich Presence messages that ask to join.
    pub activity: Option<MessageActivity>,
    /// The Rich Presence application associated with the message.
    pub application: Option<MessageApplication>,
    /// The subscription, in messages of type `MessageType::RoleSubscriptionPurchase`.
    pub role_subscription: Option<RoleSubscriptionInfo>,
    /// The purchase, in messages of type `MessageType::PurchaseNotification`.
    pub purchase_notification: Option<PurchaseNotification>,
    /// When the message was pinned. Only known for messages from `pins()`.
    pub pinned_at: Option<DateTime>,
    pub(crate) reference: Option<ReferenceData>,
    /// Whether Discord sent the message that this one refers to; the inner `None` is a deleted message.
    pub(crate) referenced: Option<Option<Arc<MessageData>>>,
    pub(crate) poll: Option<Arc<PollData>>,
    pub(crate) thread: Option<Arc<ThreadData>>,
    pub(crate) call: Option<CallData>,
    pub(crate) interaction: Option<InteractionData>,
    interaction_metadata: Option<InteractionMetadataData>,
    snapshots: Vec<Arc<MessageSnapshotData>>,
}

static NO_EXTRAS: MessageExtras = MessageExtras::empty();

impl MessageExtras {
    const fn empty() -> Self {
        Self {
            activity: None,
            application: None,
            role_subscription: None,
            purchase_notification: None,
            pinned_at: None,
            reference: None,
            referenced: None,
            poll: None,
            thread: None,
            call: None,
            interaction: None,
            interaction_metadata: None,
            snapshots: Vec::new(),
        }
    }

    fn is_empty(&self) -> bool {
        self.activity.is_none()
            && self.application.is_none()
            && self.role_subscription.is_none()
            && self.purchase_notification.is_none()
            && self.pinned_at.is_none()
            && self.reference.is_none()
            && self.referenced.is_none()
            && self.poll.is_none()
            && self.thread.is_none()
            && self.call.is_none()
            && self.interaction.is_none()
            && self.interaction_metadata.is_none()
            && self.snapshots.is_empty()
    }
}

impl Deref for MessageData {
    type Target = MessageExtras;
    fn deref(&self) -> &MessageExtras {
        self.extras.as_deref().unwrap_or(&NO_EXTRAS)
    }
}

/// The message object as Discord sends it.
#[derive(Deserialize)]
struct MessagePayload {
    #[serde(deserialize_with = "internal::id")]
    id: u64,
    #[serde(deserialize_with = "internal::id")]
    channel_id: u64,
    #[serde(default, deserialize_with = "internal::opt_id")]
    guild_id: Option<u64>,
    author: UserData,
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    member: Option<MemberPayload>,
    #[serde(default, deserialize_with = "internal::nullable")]
    content: String,
    #[serde(rename = "type", default)]
    type_: MessageType,
    #[serde(default, deserialize_with = "internal::lenient")]
    embeds: Vec<Embed>,
    #[serde(default, deserialize_with = "internal::lenient")]
    attachments: Vec<Attachment>,
    #[serde(default, deserialize_with = "internal::lenient")]
    components: Vec<Component>,
    #[serde(default, deserialize_with = "internal::nullable")]
    tts: bool,
    #[serde(default, deserialize_with = "internal::nullable")]
    pinned: bool,
    #[serde(default, deserialize_with = "internal::nullable")]
    mention_everyone: bool,
    #[serde(default, deserialize_with = "internal::opt_id")]
    webhook_id: Option<u64>,
    #[serde(default, deserialize_with = "internal::opt_id")]
    application_id: Option<u64>,
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    position: Option<u32>,
    #[serde(default, deserialize_with = "nonce")]
    nonce: Option<String>,
    #[serde(default, deserialize_with = "internal::lenient")]
    mentions: Vec<MentionData>,
    #[serde(default, deserialize_with = "internal::ids")]
    mention_roles: Box<[u64]>,
    #[serde(default, deserialize_with = "internal::lenient")]
    reactions: Vec<ReactionData>,
    #[serde(default, deserialize_with = "internal::lenient")]
    sticker_items: Vec<StickerItemData>,
    #[serde(default, deserialize_with = "internal::bits")]
    flags: u64,
    #[serde(default)]
    edited_timestamp: Option<DateTime>,
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    activity: Option<MessageActivity>,
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    application: Option<MessageApplication>,
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    role_subscription_data: Option<RoleSubscriptionInfo>,
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    purchase_notification: Option<PurchaseNotification>,
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    message_reference: Option<ReferenceData>,
    #[serde(default, deserialize_with = "internal::given")]
    referenced_message: Option<Box<RawValue>>,
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    poll: Option<PollData>,
    #[serde(default)]
    thread: Option<Box<RawValue>>,
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    pub(crate) call: Option<CallData>,
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    interaction: Option<InteractionData>,
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    interaction_metadata: Option<InteractionMetadataData>,
    #[serde(default, deserialize_with = "internal::lenient")]
    message_snapshots: Vec<SnapshotPayload>,
}

/// Discord sends back what it was given: a string or an integer.
fn nonce<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::String(nonce) => Some(nonce),
        serde_json::Value::Number(nonce) => Some(nonce.to_string()),
        _ => None,
    })
}

impl From<MessagePayload> for MessageData {
    fn from(payload: MessagePayload) -> Self {
        let referenced = payload.referenced_message.and_then(|raw| {
            match serde_json::from_str::<Option<MessageData>>(raw.get()) {
                Ok(message) => Some(message.map(Arc::new)),
                Err(error) => {
                    log::warn!("Ignoring a malformed referenced message from Discord: {error}");
                    None
                }
            }
        });
        let thread = payload.thread.and_then(|raw| match ThreadData::from_json(raw.get()) {
            Ok(thread) => Some(Arc::new(thread)),
            Err(error) => {
                log::warn!("Ignoring a malformed thread of a message from Discord: {error}");
                None
            }
        });
        let extras = MessageExtras {
            activity: payload.activity,
            application: payload.application,
            role_subscription: payload.role_subscription_data,
            purchase_notification: payload.purchase_notification,
            pinned_at: None,
            // Without a reference there is nothing that the referenced message could belong to.
            referenced: referenced.filter(|_| payload.message_reference.is_some()),
            reference: payload.message_reference,
            poll: payload.poll.map(Arc::new),
            thread,
            call: payload.call,
            interaction: payload.interaction,
            interaction_metadata: payload.interaction_metadata,
            snapshots: payload
                .message_snapshots
                .into_iter()
                .map(|payload| Arc::new(payload.message))
                .collect(),
        };
        Self {
            id: payload.id,
            channel_id: payload.channel_id,
            guild_id: payload.guild_id,
            author: Arc::new(payload.author),
            member: payload.member.map(Box::new),
            content: payload.content,
            type_: payload.type_,
            embeds: payload.embeds,
            attachments: payload.attachments,
            components: payload.components,
            tts: payload.tts,
            pinned: payload.pinned,
            mention_everyone: payload.mention_everyone,
            webhook_id: payload.webhook_id,
            application_id: payload.application_id,
            position: payload.position,
            nonce: payload.nonce,
            mentions: payload.mentions,
            mention_roles: payload.mention_roles,
            reactions: payload.reactions,
            stickers: payload.sticker_items,
            flags: payload.flags,
            edited_timestamp: payload.edited_timestamp,
            extras: (!extras.is_empty()).then(|| Box::new(extras)),
        }
    }
}

impl MessageData {
    pub(crate) fn extras_mut(&mut self) -> &mut MessageExtras {
        self.extras.get_or_insert_with(|| Box::new(MessageExtras::empty()))
    }

    /// Gives a new message what its parts need: the connection for downloads and the users that
    /// the cache already has, so that they are not stored twice.
    fn attach(&mut self, state: &State) {
        if self.webhook_id.is_none() {
            self.author = state.intern_user(self.author.clone());
        }
        for mention in &mut self.mentions {
            mention.user = state.intern_user(mention.user.clone());
        }
        for attachment in &mut self.attachments {
            attachment.http = (&state.http).into();
        }
        for component in &mut self.components {
            component.connect(&state.http);
        }
        let Some(extras) = &mut self.extras else { return };
        if let Some(application) = &mut extras.application {
            application.http = (&state.http).into();
        }
        if let Some(message) = extras.referenced.iter_mut().flatten().find_map(Arc::get_mut) {
            message.attach(state);
        }
        for snapshot in extras.snapshots.iter_mut().filter_map(Arc::get_mut) {
            for attachment in &mut snapshot.attachments {
                attachment.http = (&state.http).into();
            }
            for component in &mut snapshot.components {
                component.connect(&state.http);
            }
        }
    }
}

/// A user that a message mentions. In guilds Discord also sends the membership.
#[derive(Clone, Debug)]
pub(crate) struct MentionData {
    pub(crate) user: Arc<UserData>,
    pub(crate) member: Option<Box<MemberPayload>>,
}

impl<'de> Deserialize<'de> for MentionData {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Extra {
            #[serde(default, deserialize_with = "internal::lenient_opt")]
            member: Option<MemberPayload>,
        }
        let raw = <&RawValue>::deserialize(d)?;
        let parse = || -> serde_json::Result<Self> {
            let user: UserData = serde_json::from_str(raw.get())?;
            let Extra { member } = serde_json::from_str(raw.get())?;
            Ok(Self { user: Arc::new(user), member: member.map(Box::new) })
        };
        parse().map_err(serde::de::Error::custom)
    }
}

/// A message from Discord.
///
/// It is a snapshot: a change to the message arrives as a new `Message`, for example in
/// `on_message_edit`. Two messages are equal if their IDs are.
///
/// Everything in [`MessageData`] and [`MessageExtras`] can be read directly: `message.content`,
/// `message.application`.
#[derive(Clone)]
pub struct Message {
    /// Who wrote the message: a `Member` in a guild, else (or if the member has left) a `User`.
    pub author: MemberOrUser,
    /// The channel that the message was sent in.
    pub channel: MessageableChannel,
    /// The guild that the message belongs to, if any.
    pub guild: Option<Guild>,
    /// The interaction that the message answers. Its token is needed to change ephemeral messages.
    pub(crate) webhook: Option<Arc<crate::Webhook>>,
    pub(crate) state: State,
    pub(crate) data: Arc<MessageData>,
}

handle!(Message => MessageData);

impl Message {
    pub(crate) fn new(state: &State, channel: MessageableChannel, mut data: Arc<MessageData>) -> Self {
        // Only a message that was just parsed has no other owner. All others went through here before.
        if let Some(data) = Arc::get_mut(&mut data) {
            data.attach(state);
        }
        let guild = channel.guild().or_else(|| state.get_guild(data.guild_id?));
        let author = match &guild {
            Some(guild) if data.webhook_id.is_none() => {
                member_or_user(state, guild, &data.author, data.member.as_deref())
            }
            _ => User::new(state, data.author.clone()).into(),
        };
        Self { author, channel, guild, webhook: None, state: state.clone(), data }
    }

    /// Attaches a message to whatever channel the cache has for it.
    pub(crate) fn resolve(state: &State, data: Arc<MessageData>) -> Self {
        let channel = state.messageable(data.channel_id, data.guild_id);
        Self::new(state, channel, data)
    }

    /// Deletes the message in the background after a delay, ignoring errors.
    pub(crate) fn delete_later(&self, delay: std::time::Duration) {
        self.to_partial().delete_later(delay);
    }

    /// Users as members of the message's guild where the cache has them.
    pub(crate) fn members_or_users(&self, users: impl Iterator<Item = UserData>) -> Vec<MemberOrUser> {
        users
            .map(|user| match self.guild.as_ref().and_then(|guild| guild.get_member(user.id)) {
                Some(member) => member.into(),
                None => User::new(&self.state, self.state.store_user(user)).into(),
            })
            .collect()
    }

    /// The flags on the message.
    pub fn flags(&self) -> MessageFlags {
        MessageFlags::from_value(self.data.flags)
    }

    /// When the message was last edited.
    pub fn edited_at(&self) -> Option<DateTime> {
        self.edited_timestamp
    }

    pub(crate) fn mentions_user(&self, user_id: u64) -> bool {
        self.mention_everyone || self.data.mentions.iter().any(|mention| mention.user.id == user_id)
    }

    /// The users that the message mentions, as members if it was sent in a guild. In direct messages
    /// they are always users.
    ///
    /// The order is not the order of the mentions in the text. That is a limitation of Discord.
    pub fn mentions(&self) -> Vec<MemberOrUser> {
        self.data
            .mentions
            .iter()
            .map(|mention| match &self.guild {
                Some(guild) => member_or_user(&self.state, guild, &mention.user, mention.member.as_deref()),
                None => User::new(&self.state, mention.user.clone()).into(),
            })
            .collect()
    }

    /// The roles that the message mentions. Always empty in direct messages.
    pub fn role_mentions(&self) -> Vec<Role> {
        let Some(guild) = &self.guild else { return Vec::new() };
        self.mention_roles.iter().filter_map(|&id| guild.get_role(id)).collect()
    }

    /// The channels and threads that the message mentions. Always empty in direct messages. Channels
    /// that the bot does not know are left out.
    pub fn channel_mentions(&self) -> Vec<crate::Channel> {
        let Some(guild) = &self.guild else { return Vec::new() };
        let mut seen = Vec::new();
        self.raw_channel_mentions()
            .into_iter()
            .filter(|id| {
                !seen.contains(id) && {
                    seen.push(*id);
                    true
                }
            })
            .filter_map(|id| guild.get_channel_or_thread(id))
            .collect()
    }

    /// The IDs of the users mentioned with `<@user_id>` in the text. Unlike
    /// [`mentions`](Self::mentions), this also works in messages that mention nobody for real, such as
    /// ones with code blocks.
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

    /// The text with every mention replaced by the name that a client shows: `<@80088516616269824>`
    /// becomes `@Danny`. Mentions of everyone and here no longer ping either.
    ///
    /// It does not touch Markdown. Use [`utils::remove_markdown`](crate::utils::remove_markdown) for that.
    pub fn clean_content(&self) -> String {
        let mentions = self.mentions();
        let mentioned =
            |id| mentions.iter().find(|user| user.id == id).map(|user| user.display_name().to_owned());
        let guild = self.guild.as_ref();
        let mut out = String::with_capacity(self.content.len());
        let mut end = 0;
        for (range, kind, id) in find_mentions(&self.content) {
            out.push_str(&self.content[end..range.start]);
            end = range.end;
            let name = match kind {
                MentionKind::User => guild
                    .and_then(|guild| guild.get_member(id))
                    .map(|member| member.display_name().to_owned())
                    .or_else(|| mentioned(id)),
                MentionKind::Role => guild.and_then(|guild| guild.get_role(id)).map(|role| role.name.clone()),
                MentionKind::Channel => guild
                    .and_then(|guild| guild.get_channel_or_thread(id))
                    .and_then(|channel| channel_name(&channel)),
            };
            let (sigil, deleted) = match kind {
                MentionKind::User => ('@', "deleted-user"),
                MentionKind::Role => ('@', "deleted-role"),
                MentionKind::Channel => ('#', "deleted-channel"),
            };
            out.push(sigil);
            out.push_str(name.as_deref().unwrap_or(deleted));
        }
        out.push_str(&self.content[end..]);
        crate::utils::escape_mentions(&out)
    }

    /// The reactions to the message.
    pub fn reactions(&self) -> Vec<Reaction> {
        self.data.reactions.iter().map(|data| Reaction::new(self, data)).collect()
    }

    /// The stickers in the message.
    pub fn stickers(&self) -> Vec<StickerItem> {
        self.data
            .stickers
            .iter()
            .map(|data| StickerItem { state: self.state.clone(), data: data.clone() })
            .collect()
    }

    /// The poll in the message.
    pub fn poll(&self) -> Option<Poll> {
        self.data.poll.as_deref().map(|data| Poll::from_data(data.clone(), self))
    }

    /// The thread that was started from the message. `None` if there is none, if the bot does not know
    /// it, for example because it was archived, and outside guilds.
    pub fn thread(&self) -> Option<Thread> {
        let guild = self.guild.as_ref()?;
        // The cache is newer than the message.
        guild.get_thread(self.id).or_else(|| {
            let data = self.data.thread.clone()?;
            Some(Thread { guild: guild.clone(), data })
        })
    }

    /// The message that this one refers to: what it replies to, what it forwards, what was pinned,
    /// or the source of a message that a followed channel copied here.
    pub fn reference(&self) -> Option<MessageReference> {
        let reference = self.data.reference.as_ref()?;
        Some(reference.resolve(self))
    }

    /// The copies of messages that this message forwards.
    pub fn message_snapshots(&self) -> Vec<MessageSnapshot> {
        self.snapshots
            .iter()
            .map(|data| MessageSnapshot { state: self.state.clone(), data: data.clone() })
            .collect()
    }

    /// The call, in messages of type `MessageType::Call`.
    pub fn call(&self) -> Option<CallMessage> {
        self.data.call.as_ref().map(|call| CallMessage::new(call, self))
    }

    /// The interaction that this message responds to.
    pub fn interaction_metadata(&self) -> Option<MessageInteractionMetadata> {
        let data = self.data.interaction_metadata.as_ref()?;
        Some(MessageInteractionMetadata::new(&self.state, self.guild.as_ref(), data))
    }

    /// The interaction that this message responds to, in the older format.
    #[deprecated(note = "Discord replaced this by `interaction_metadata`")]
    pub fn interaction(&self) -> Option<MessageInteraction> {
        let data = self.data.interaction.as_ref()?;
        Some(MessageInteraction::new(&self.state, self.guild.as_ref(), data))
    }

    /// Whether Discord wrote the message and not a user. Replies and responses to commands do not count.
    ///
    /// For some of these types [`content`](MessageData::content) is empty: use
    /// [`system_content`](Self::system_content).
    pub fn is_system(&self) -> bool {
        !matches!(
            self.type_,
            MessageType::Default
                | MessageType::Reply
                | MessageType::ChatInputCommand
                | MessageType::ContextMenuCommand
                | MessageType::ThreadStarterMessage
                | MessageType::PollResult
        )
    }

    /// Whether the message can be forwarded with [`forward`](Self::forward). Polls, calls, activity
    /// invites and system messages cannot.
    pub fn is_forwardable(&self) -> bool {
        matches!(
            self.type_,
            MessageType::Default
                | MessageType::Reply
                | MessageType::ChatInputCommand
                | MessageType::ContextMenuCommand
        ) && self.data.poll.is_none()
            && self.data.call.is_none()
            && self.activity.is_none()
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

/// The member from the cache, else one made from what the message says, else just the user.
fn member_or_user(
    state: &State,
    guild: &Guild,
    user: &Arc<UserData>,
    member: Option<&MemberPayload>,
) -> MemberOrUser {
    match (guild.get_member(user.id), member) {
        (Some(member), _) => member.into(),
        (None, Some(member)) => guild.member(&Arc::new(member.clone().into_data(user.clone()))).into(),
        (None, None) => User::new(state, user.clone()).into(),
    }
}

pub(crate) fn channel_name(channel: &crate::Channel) -> Option<String> {
    match channel {
        crate::Channel::Thread(thread) => Some(thread.name.clone()),
        channel => GuildChannel::try_from(channel.clone()).ok().map(|channel| channel.name.clone()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MentionKind {
    User,
    Role,
    Channel,
}

/// The mentions in a text, by discord.py's pattern `<(@[!&]?|#)([0-9]{15,20})>`.
pub(crate) fn find_mentions(text: &str) -> impl Iterator<Item = (Range<usize>, MentionKind, u64)> + '_ {
    text.match_indices('<').filter_map(|(start, _)| {
        let rest = &text[start + 1..];
        let (kind, digits) = if let Some(rest) = rest.strip_prefix("@&") {
            (MentionKind::Role, rest)
        } else if let Some(rest) = rest.strip_prefix("@!").or_else(|| rest.strip_prefix('@')) {
            (MentionKind::User, rest)
        } else {
            (MentionKind::Channel, rest.strip_prefix('#')?)
        };
        let id = &digits[..digits.find('>')?];
        if !(15..=20).contains(&id.len()) || !id.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let end = text.len() - digits.len() + id.len() + 1;
        Some((start..end, kind, id.parse().ok()?))
    })
}

fn raw_mentions(text: &str, wanted: MentionKind) -> Vec<u64> {
    find_mentions(text).filter(|(_, kind, _)| *kind == wanted).map(|(_, _, id)| id).collect()
}

/// A link that opens a message in the client.
fn jump_url(guild_id: Option<u64>, channel_id: u64, message_id: impl fmt::Display) -> String {
    match guild_id {
        Some(guild_id) => format!("https://discord.com/channels/{guild_id}/{channel_id}/{message_id}"),
        None => format!("https://discord.com/channels/@me/{channel_id}/{message_id}"),
    }
}
