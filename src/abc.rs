//! Traits that several models share, ported from `discord.abc`.

use crate::asset::Asset;
use crate::channel::*;
use crate::errors::Result;
pub use crate::guild_channel::{GuildChannel, PrivateChannel};
use crate::http::MessageParams;
use crate::member::{Member, MemberOrUser};
use crate::message::{Message, MessageData};
use crate::state::State;
use crate::threads::Thread;
use crate::user::{self, ClientUser};
use crate::utils::{DateTime, snowflake_time, time_snowflake};

/// Anything with an ID. Plain `u64` IDs count too.
pub trait Snowflake {
    /// The unique ID.
    fn id(&self) -> u64;

    /// When the object was created, which is part of its ID.
    fn created_at(&self) -> DateTime {
        snowflake_time(self.id())
    }
}

impl Snowflake for u64 {
    fn id(&self) -> u64 {
        *self
    }
}

impl<T: Snowflake + ?Sized> Snowflake for &T {
    fn id(&self) -> u64 {
        (**self).id()
    }
}

/// discord.py's `Union[Snowflake, datetime]`, for arguments such as `before` and `after`: an object, an
/// ID or a point in time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnowflakeTime {
    /// The ID of a message, thread or other object.
    Id(u64),
    /// A point in time.
    Time(DateTime),
}
impl<T: Snowflake> From<T> for SnowflakeTime {
    fn from(object: T) -> Self {
        Self::Id(object.id())
    }
}
impl From<DateTime> for SnowflakeTime {
    fn from(time: DateTime) -> Self {
        Self::Time(time)
    }
}
impl SnowflakeTime {
    /// As an ID. `high` picks the last ID of the millisecond and not the first.
    pub(crate) fn to_id(self, high: bool) -> u64 {
        match self {
            Self::Id(id) => id,
            Self::Time(time) => time_snowflake(time, high),
        }
    }
    pub(crate) fn to_time(self) -> DateTime {
        match self {
            Self::Id(id) => snowflake_time(id),
            Self::Time(time) => time,
        }
    }
}

/// What [`User`](crate::User), [`Member`], [`ClientUser`] and [`MemberOrUser`] have in common, for
/// functions that accept any of them.
///
/// ```
/// fn describe(user: &impl discord::abc::User) -> String {
///     format!("{} ({})", user.display_name(), user.id())
/// }
/// ```
pub trait User: Snowflake {
    /// The username.
    fn name(&self) -> &str;
    /// The legacy discriminator, which is 0 for most accounts.
    fn discriminator(&self) -> user::Discriminator;
    /// The display name chosen for the whole account.
    fn global_name(&self) -> Option<&str>;
    /// Whether the user is a bot.
    fn bot(&self) -> bool;
    /// Whether the user represents Discord officially.
    fn system(&self) -> bool;
    /// The name shown in the client. For members this includes the nickname.
    fn display_name(&self) -> &str;
    /// Text that mentions the user.
    fn mention(&self) -> String;
    /// The avatar, or `None` if the user has the default one.
    fn avatar(&self) -> Option<Asset>;
    /// The avatar decoration, if there is one.
    fn avatar_decoration(&self) -> Option<Asset>;
    /// The SKU of the avatar decoration, if there is one.
    fn avatar_decoration_sku_id(&self) -> Option<u64>;
    /// The avatar that users without their own have.
    fn default_avatar(&self) -> Asset;
    /// The avatar shown in the client. For members this includes the one for the guild.
    fn display_avatar(&self) -> Asset;
    /// Whether a message mentions the user.
    fn mentioned_in(&self, message: &Message) -> bool;
}

/// Where a message goes. Users have to be turned into a channel first.
#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct MessageTarget(pub(crate) Target);

#[derive(Clone, Debug)]
pub(crate) enum Target {
    Channel(MessageableChannel),
    User(user::User),
    /// The channel exists but does not hold messages.
    None(State, &'static str),
}

impl MessageTarget {
    pub(crate) fn state(&self) -> &State {
        match &self.0 {
            Target::Channel(channel) => channel.state(),
            Target::User(user) => &user.state,
            Target::None(state, _) => state,
        }
    }

    pub(crate) async fn channel(self) -> Result<MessageableChannel> {
        match self.0 {
            Target::Channel(channel) => Ok(channel),
            Target::User(user) => user.state.clone().open_dm(user.id).await.map(Into::into),
            Target::None(_, kind) => Err(crate::Error::type_(format!("Messages cannot be sent to a {kind}"))),
        }
    }
}

/// Things that messages can be sent to: channels, threads, users, members and command contexts.
pub trait Messageable {
    #[doc(hidden)]
    fn message_target(&self) -> MessageTarget;

    /// Sends a message. Everything else is set on the returned builder.
    ///
    /// The content can be anything that implements `Display`, like `str(content)` in discord.py.
    /// Pass `""` to send a message without text.
    ///
    /// ```no_run
    /// # use discord::prelude::*;
    /// # async fn f(channel: discord::TextChannel) -> discord::Result<()> {
    /// channel.send("Hello").tts(true).await?;
    /// # Ok(()) }
    /// ```
    fn send(&self, content: impl ToString) -> SendMessage {
        let mut request = SendMessage::new(self.message_target());
        request.params.set_content(content);
        request
    }
}

/// The request made by [`Messageable::send`].
#[must_use = "a request does nothing until it is awaited"]
pub struct SendMessage {
    target: MessageTarget,
    params: MessageParams,
}

impl SendMessage {
    pub(crate) fn new(target: MessageTarget) -> Self {
        Self { target, params: MessageParams::default() }
    }

    async fn run(self) -> Result<Message> {
        let state = self.target.state().clone();
        let channel = self.target.channel().await?;
        let (view, delete_after) = (self.params.view.clone().flatten(), self.params.delete_after);
        let body = self.params.into_body(state.allowed_mentions().as_ref())?;
        let route = route!(POST "/channels/{channel_id}/messages", channel_id = channel.id);
        let data: MessageData = state.http.request(route.body(body)).await?;
        let message = Message::new(&state, channel, data.into());
        if let Some(view) = view {
            view.0.attached(&state, Some(message.id));
        }
        if let Some(delay) = delete_after {
            message.delete_later(delay);
        }
        Ok(message)
    }
}

message_setters!(SendMessage: tts, embed, embeds, file, files, stickers, delete_after, nonce, allowed_mentions,
    reference, mention_author, view, suppress_embeds, silent, poll);

impl IntoFuture for SendMessage {
    type Output = Result<Message>;
    type IntoFuture = crate::internal::BoxFuture<'static, Self::Output>;
    fn into_future(self) -> Self::IntoFuture {
        Box::pin(self.run())
    }
}

macro_rules! messageable {
    ($($t:ty),*) => { $( impl Messageable for $t {
        fn message_target(&self) -> MessageTarget { MessageTarget(Target::Channel(self.clone().into())) }
    } )* };
}
messageable!(
    TextChannel,
    VoiceChannel,
    StageChannel,
    Thread,
    DMChannel,
    GroupChannel,
    PartialMessageable,
    MessageableChannel
);

impl Messageable for user::User {
    fn message_target(&self) -> MessageTarget {
        MessageTarget(Target::User(self.clone()))
    }
}
impl Messageable for Member {
    fn message_target(&self) -> MessageTarget {
        MessageTarget(Target::User(user::User::new(&self.guild.state, self.data.user.clone())))
    }
}
impl Messageable for MemberOrUser {
    fn message_target(&self) -> MessageTarget {
        match self {
            Self::Member(member) => member.message_target(),
            Self::User(user) => user.message_target(),
        }
    }
}
impl Messageable for ClientUser {
    fn message_target(&self) -> MessageTarget {
        MessageTarget(Target::None(self.state.clone(), "ClientUser"))
    }
}
impl Messageable for Channel {
    fn message_target(&self) -> MessageTarget {
        match MessageableChannel::try_from(self.clone()) {
            Ok(channel) => MessageTarget(Target::Channel(channel)),
            Err(Self::Category(c)) => MessageTarget(Target::None(c.guild.state.clone(), "CategoryChannel")),
            Err(Self::Forum(c)) => MessageTarget(Target::None(c.guild.state.clone(), "ForumChannel")),
            // `try_from` only fails for the two above.
            Err(other) => MessageTarget(Target::None(other.state().clone(), "channel")),
        }
    }
}
impl<T: Messageable + ?Sized> Messageable for &T {
    fn message_target(&self) -> MessageTarget {
        (**self).message_target()
    }
}
