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
use crate::utils::{AsyncIterator, DateTime, snowflake_time, time_snowflake};
#[cfg(feature = "voice")]
pub use crate::voice_client::Connectable;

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
    /// Messages are sent as responses to the interaction, everything else goes to the channel.
    Interaction(MessageableChannel, Box<crate::Interaction>),
    User(user::User),
    /// The channel exists but does not hold messages.
    None(State, &'static str),
}

impl MessageTarget {
    pub(crate) fn state(&self) -> &State {
        match &self.0 {
            Target::Channel(channel) | Target::Interaction(channel, _) => channel.state(),
            Target::User(user) => &user.state,
            Target::None(state, _) => state,
        }
    }

    pub(crate) async fn channel(self) -> Result<MessageableChannel> {
        match self.0 {
            Target::Channel(channel) | Target::Interaction(channel, _) => Ok(channel),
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

    /// Shows that the bot is typing.
    ///
    /// Awaiting it shows the indicator for 10 seconds or until a message is sent. It stays for as long as
    /// the returned [`TypingGuard`] is kept, like `async with` in discord.py:
    ///
    /// ```no_run
    /// # use discord::prelude::*;
    /// # async fn expensive_computation() {}
    /// # async fn f(channel: discord::TextChannel) -> discord::Result<()> {
    /// let typing = channel.typing().await?;
    /// expensive_computation().await;
    /// drop(typing);
    /// channel.send("Done!").await?;
    /// # Ok(()) }
    /// ```
    fn typing(&self) -> Typing {
        Typing::new(self.message_target())
    }

    /// Fetches one message. Needs the `read_message_history` permission.
    fn fetch_message(&self, id: u64) -> FetchMessage {
        FetchMessage::new(self.message_target(), id)
    }

    /// Goes through the messages of the channel, the newest first. Needs the `read_message_history`
    /// permission.
    ///
    /// ```no_run
    /// # use discord::prelude::*;
    /// # async fn f(channel: discord::TextChannel) -> discord::Result<()> {
    /// let messages = channel.history().limit(123).await?;
    ///
    /// // Or one by one, without keeping them all in memory:
    /// let mut history = channel.history().limit(None).stream();
    /// while let Some(message) = history.next().await {
    ///     println!("{}", message?.content);
    /// }
    /// # Ok(()) }
    /// ```
    fn history(&self) -> History {
        History::new(self.message_target())
    }

    /// Goes through the pinned messages, the most recently pinned first. Needs the `view_channel` and
    /// `read_message_history` permissions.
    ///
    /// Their `Message.pinned_at` is set. Reactions are missing, because Discord does not
    /// send them here.
    fn pins(&self) -> Pins {
        Pins::new(self.message_target())
    }
}

builder! {
    /// The request made by [`Messageable::typing`].
    pub struct Typing => TypingGuard {
        [target: MessageTarget],
        /// Whether only the user will see the response. Only has an effect in the `Context` of a hybrid
        /// command that was called as a slash command.
        ephemeral: [set] bool,
    }
}

/// Keeps showing that the bot is typing, until it is dropped.
#[derive(Debug)]
pub struct TypingGuard(Option<tokio::task::JoinHandle<()>>);

impl Drop for TypingGuard {
    fn drop(&mut self) {
        if let Some(task) = &self.0 {
            task.abort();
        }
    }
}

impl Typing {
    async fn run(self) -> Result<TypingGuard> {
        if let Target::Interaction(_, interaction) = &self.target.0 {
            if !interaction.response.is_done() {
                interaction.response.defer().ephemeral(self.ephemeral.unwrap_or(false)).await?;
            }
            return Ok(TypingGuard(None));
        }
        let channel = self.target.channel().await?;
        let send = async move |channel: &MessageableChannel| {
            let route = route!(POST "/channels/{channel_id}/typing", channel_id = channel.id);
            channel.state().http.execute(route).await
        };
        send(&channel).await?;
        Ok(TypingGuard(Some(tokio::spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                if send(&channel).await.is_err() {
                    return;
                }
            }
        }))))
    }
}

builder! {
    /// The request made by [`Messageable::fetch_message`].
    pub struct FetchMessage => Message { [target: MessageTarget, message_id: u64] }
}

impl FetchMessage {
    async fn run(self) -> Result<Message> {
        let channel = self.target.channel().await?;
        let state = channel.state().clone();
        let route = route!(GET "/channels/{channel_id}/messages/{message_id}",
            channel_id = channel.id, message_id = self.message_id);
        let data: MessageData = state.http.request(route).await?;
        Ok(Message::new(&state, channel, data.into()))
    }
}

builder! {
    /// The request made by [`Messageable::history`].
    pub struct History => stream Message { [target: MessageTarget]
        /// How many messages to fetch, 100 by default. `None` fetches all of them, which can take long.
        limit: [nullable] u32,
        /// Only fetches messages before this message or time.
        before: [into] SnowflakeTime,
        /// Only fetches messages after this message or time.
        after: [into] SnowflakeTime,
        /// Fetches the messages around this message or time. The limit can be at most 101 then.
        around: [into] SnowflakeTime,
        /// Whether to start with the oldest message. By default only if `after` is set.
        oldest_first: [set] bool,
    }
}

impl History {
    /// Fetches the messages page by page, when they are needed.
    pub fn stream(self) -> AsyncIterator<Message> {
        AsyncIterator::later(async move {
            let limit = self.limit.unwrap_or(Some(100));
            let channel = self.target.channel().await?;
            Ok(crate::channel_requests::history(
                channel,
                limit,
                self.before,
                self.after,
                self.around,
                self.oldest_first,
            ))
        })
    }
}

builder! {
    /// The request made by [`Messageable::pins`].
    pub struct Pins => stream Message { [target: MessageTarget]
        /// How many messages to fetch, 50 by default. `None` fetches all of them.
        limit: [nullable] u32,
        /// Only fetches messages that were pinned before this time. A model stands for the time when it was
        /// created.
        before: [into] SnowflakeTime,
        /// Whether to turn around the order inside each page of 50 messages, as discord.py does.
        oldest_first: [set] bool,
    }
}

impl Pins {
    /// Fetches the messages page by page, when they are needed.
    pub fn stream(self) -> AsyncIterator<Message> {
        #[derive(serde::Deserialize)]
        struct Pin {
            pinned_at: DateTime,
            message: MessageData,
        }
        #[derive(serde::Deserialize)]
        struct Page {
            #[serde(deserialize_with = "crate::internal::lenient")]
            items: Vec<Pin>,
            #[serde(default)]
            has_more: bool,
        }
        let (limit, reverse) = (self.limit.unwrap_or(Some(50)), self.oldest_first.unwrap_or(false));
        let before = self.before.map(SnowflakeTime::to_time);
        AsyncIterator::later(async move {
            let channel = self.target.channel().await?;
            Ok(AsyncIterator::pages((before, limit), move |(before, limit)| {
                let channel = channel.clone();
                async move {
                    let retrieve = limit.map_or(50, |limit| limit.min(50));
                    if retrieve == 0 {
                        return Ok((Vec::new(), None));
                    }
                    let route = route!(GET "/channels/{channel_id}/messages/pins", channel_id = channel.id);
                    let before = before.map(|time| time.to_rfc3339());
                    let request = route.query("limit", retrieve).opt_query("before", before);
                    let mut page: Page = channel.state().http.request(request).await?;
                    let limit = limit.map(|limit| limit.saturating_sub(page.items.len() as u32));
                    let next =
                        page.items.last().filter(|_| page.has_more).map(|pin| (Some(pin.pinned_at), limit));
                    if reverse {
                        page.items.reverse();
                    }
                    let messages = page.items.into_iter().map(|Pin { pinned_at, mut message }| {
                        message.extras_mut().pinned_at = Some(pinned_at);
                        Message::new(channel.state(), channel.clone(), message.into())
                    });
                    Ok((messages.collect(), next))
                }
            }))
        })
    }
}

/// The request made by [`Messageable::send`].
#[must_use = "a request does nothing until it is awaited"]
pub struct SendMessage {
    target: MessageTarget,
    params: MessageParams,
    ephemeral: bool,
}

impl SendMessage {
    pub(crate) fn new(target: MessageTarget) -> Self {
        Self { target, params: MessageParams::default(), ephemeral: false }
    }

    /// Whether only the user can see the message. Only has an effect in the `Context` of a hybrid command
    /// that was called as a slash command.
    pub fn ephemeral(mut self, ephemeral: bool) -> Self {
        self.ephemeral = ephemeral;
        self
    }

    /// Answers an interaction: with a response the first time, and with a follow-up after that.
    async fn respond(
        interaction: &crate::Interaction,
        mut params: MessageParams,
        ephemeral: bool,
    ) -> Result<Message> {
        let delete_after = params.delete_after.take();
        (params.reference, params.mention_author, params.nonce) = Default::default();
        params.stickers = Default::default();
        params.flags_mut().ephemeral = ephemeral;
        let mut message = if interaction.response.is_done() {
            let message = interaction.followup().send_params(params).await?;
            let message = message.ok_or_else(|| crate::Error::msg("the message was not returned"))?;
            Message::clone(&message)
        } else {
            interaction.response.send_params(params).await?;
            Message::clone(&*interaction.original_response().await?)
        };
        message.webhook = Some(interaction.followup().into());
        if let Some(delay) = delete_after {
            message.delete_later(delay);
        }
        Ok(message)
    }

    async fn run(self) -> Result<Message> {
        if let Target::Interaction(_, interaction) = &self.target.0 {
            return Self::respond(interaction, self.params, self.ephemeral).await;
        }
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
