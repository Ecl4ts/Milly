//! Webhooks: sending messages with only a URL.

use std::fmt;
use std::ops::Deref;
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;

use crate::abc::Snowflake;
use crate::asset::{self, Asset, AssetHash};
use crate::channel::{Channel, MessageableChannel, PartialMessageable, TextChannel};
use crate::enums::{ChannelType, WebhookType};
use crate::errors::{Error, Result};
use crate::flags::Intents;
use crate::http::{MessageParams, Request, Route};
use crate::internal::{self, JsonMap};
use crate::message::{Message, MessageData};
use crate::state::{ConnectionState, State};
use crate::user::{User, UserData};
use crate::utils::image_field;
use crate::{AttachmentOrFile, Client, File, Guild, GuildChannel, Object};

const NO_TOKEN: &str = "This webhook does not have a token associated with it";

/// The channel that a [`Webhook`] of type [`WebhookType::ChannelFollower`] follows.
#[derive(Clone, Debug, Deserialize)]
pub struct PartialWebhookChannel {
    /// The ID of the channel.
    #[serde(deserialize_with = "internal::id")]
    pub id: u64,
    /// The name of the channel.
    #[serde(default)]
    pub name: String,
}
handle!(@id PartialWebhookChannel);

impl PartialWebhookChannel {
    /// Text that mentions the channel.
    pub fn mention(&self) -> String {
        format!("<#{}>", self.id)
    }
}

/// The guild of the channel that a [`Webhook`] of type [`WebhookType::ChannelFollower`] follows.
#[derive(Clone, Debug, Deserialize)]
pub struct PartialWebhookGuild {
    /// The ID of the guild.
    #[serde(deserialize_with = "internal::id")]
    pub id: u64,
    /// The name of the guild.
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    icon: Option<AssetHash>,
    #[serde(skip)]
    http: asset::Http,
}
handle!(@id PartialWebhookGuild);

impl PartialWebhookGuild {
    /// The icon of the guild, if it has one.
    pub fn icon(&self) -> Option<Asset> {
        Some(Asset::from_guild_icon(self.http.get().ok()?, self.id, self.icon.as_ref()?))
    }
}

/// The data of a [`Webhook`].
#[derive(Clone, Deserialize)]
pub struct WebhookData {
    /// The ID of the webhook.
    #[serde(deserialize_with = "internal::id")]
    pub id: u64,
    /// The type of the webhook.
    #[serde(rename = "type", default)]
    pub type_: WebhookType,
    /// The secret token of the webhook. Without it the webhook can only be managed by a bot, not send
    /// messages.
    #[serde(default)]
    pub token: Option<String>,
    /// The guild the webhook belongs to.
    #[serde(default, deserialize_with = "internal::opt_id")]
    pub guild_id: Option<u64>,
    /// The channel the webhook sends messages to.
    #[serde(default, deserialize_with = "internal::opt_id")]
    pub channel_id: Option<u64>,
    /// The default name of the webhook.
    #[serde(default)]
    pub name: Option<String>,
    /// The guild of the channel that is followed. Only for [`WebhookType::ChannelFollower`].
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    pub source_guild: Option<PartialWebhookGuild>,
    /// The channel that is followed. Only for [`WebhookType::ChannelFollower`].
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    pub source_channel: Option<PartialWebhookChannel>,
    #[serde(default)]
    avatar: Option<AssetHash>,
    #[serde(default)]
    user: Option<Arc<UserData>>,
}

impl fmt::Debug for WebhookData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<Webhook id={} type={:?} name={:?}>", self.id, self.type_, self.name)
    }
}

/// A webhook, which can send messages to a channel without a bot.
///
/// There are two kinds of webhook objects. One that was made with [`from_url`](Webhook::from_url) or
/// [`partial`](Webhook::partial) only knows its ID and token, which is enough to send messages:
///
/// ```no_run
/// use discord::Webhook;
///
/// # async fn f() -> discord::Result<()> {
/// let webhook = Webhook::from_url("https://discord.com/api/webhooks/…")?;
/// webhook.send("Hello World").username("Foo").await?;
/// # Ok(()) }
/// ```
///
/// The other kind comes from [`TextChannel::webhooks`], [`Guild::webhooks`] or
/// [`TextChannel::create_webhook`] and is managed with the token of the bot.
///
/// Every request of a webhook can also be made in a program without `async`, see [`SyncWebhook`].
#[derive(Clone)]
pub struct Webhook {
    state: State,
    /// Whether `state` was made for this webhook only, and so receives no events.
    standalone: bool,
    auth_token: Option<Arc<str>>,
    data: Arc<WebhookData>,
    /// The user who created the webhook. `None` if it was received without authentication.
    pub user: Option<User>,
}
handle!(Webhook => WebhookData);

impl fmt::Debug for Webhook {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.data.fmt(f)
    }
}

impl Webhook {
    /// A webhook of which only the ID and token are known.
    ///
    /// It makes its own connection. Clones share it, so keep the webhook around instead of making a new one
    /// for each message, or share the connection of a client with [`client`](Self::client).
    pub fn partial(id: u64, token: impl Into<String>) -> Self {
        let data = WebhookData {
            id,
            type_: WebhookType::Incoming,
            token: Some(token.into()),
            guild_id: None,
            channel_id: None,
            name: None,
            source_guild: None,
            source_channel: None,
            avatar: None,
            user: None,
        };
        let state = ConnectionState::new(Intents::none());
        Self { standalone: true, ..Self::new(&state, None, data) }
    }

    /// A webhook from its URL. Fails with a `ValueError` if the URL is not one of a webhook.
    pub fn from_url(url: &str) -> Result<Self> {
        let invalid = || Error::value("Invalid webhook URL given.");
        let (host, path) = url.split_once("/api/webhooks/").ok_or_else(invalid)?;
        let (id, token) = path.split_once('/').ok_or_else(invalid)?;
        let end = token.find(|c: char| !(c.is_ascii_alphanumeric() || ".-_".contains(c)));
        let token = &token[..end.unwrap_or(token.len())];
        let is_discord = host.ends_with("discord.com") || host.ends_with("discordapp.com");
        if !is_discord || !(17..=20).contains(&id.len()) || token.len() < 60 {
            return Err(invalid());
        }
        Ok(Self::partial(id.parse().map_err(|_| invalid())?, token))
    }

    /// Uses the connection, settings and cache of a client. This is needed to send views with components
    /// that can be used.
    pub fn client(mut self, client: &Client) -> Self {
        self.state = client.state.clone();
        self.standalone = false;
        self
    }

    /// Sets the token of a bot, which allows more: for example to move the webhook to another channel.
    pub fn bot_token(mut self, token: impl AsRef<str>) -> Self {
        self.auth_token = Some(token.as_ref().into());
        self
    }

    fn new(state: &State, auth_token: Option<Arc<str>>, mut data: WebhookData) -> Self {
        if let Some(guild) = &mut data.source_guild {
            guild.http = (&state.http).into();
        }
        let user = data.user.take().map(|user| User::new(state, user));
        Self { state: state.clone(), standalone: false, auth_token, data: data.into(), user }
    }

    /// A webhook that the client manages.
    pub(crate) fn from_state(state: &State, data: WebhookData) -> Self {
        Self::new(state, state.http.token(), data)
    }

    /// The webhook for sending more messages in response to an interaction.
    pub(crate) fn followup(state: &State, application_id: u64, token: &str) -> Self {
        let mut webhook = Self::partial(application_id, token);
        Arc::make_mut(&mut webhook.data).type_ = WebhookType::Application;
        Self { state: state.clone(), standalone: false, auth_token: state.http.token(), ..webhook }
    }

    /// The same webhook with new data.
    fn with_data(&self, data: WebhookData) -> Self {
        Self { standalone: self.standalone, ..Self::new(&self.state, self.auth_token.clone(), data) }
    }

    /// The URL of the webhook. Whoever has it can send messages with the webhook.
    pub fn url(&self) -> String {
        format!("https://discord.com/api/webhooks/{}/{}", self.id, self.token.as_deref().unwrap_or("None"))
    }

    /// Whether only the ID and token are known. [`fetch`](Self::fetch) gets the rest.
    pub fn is_partial(&self) -> bool {
        self.channel_id.is_none()
    }

    /// Whether the token of a bot is used to manage the webhook.
    pub fn is_authenticated(&self) -> bool {
        self.auth_token.is_some()
    }

    /// The guild the webhook belongs to, if it is known and in the cache.
    pub fn guild(&self) -> Option<Guild> {
        self.state.get_guild(self.guild_id?)
    }

    /// The channel the webhook sends messages to, if it is known and in the cache.
    pub fn channel(&self) -> Option<GuildChannel> {
        self.guild()?.get_channel(self.channel_id?)
    }

    /// The avatar of the webhook, or `None` if it has the default one.
    pub fn avatar(&self) -> Option<Asset> {
        Some(Asset::from_avatar(&self.state.http, self.id, self.avatar.as_ref()?))
    }

    /// The avatar that the webhook has if none was set.
    pub fn default_avatar(&self) -> Asset {
        Asset::from_default_avatar(&self.state.http, (self.id >> 22) % 6)
    }

    /// The avatar that is shown: [`avatar`](Self::avatar) or else [`default_avatar`](Self::default_avatar).
    pub fn display_avatar(&self) -> Asset {
        self.avatar().unwrap_or_else(|| self.default_avatar())
    }

    /// Fetches the whole webhook. If it is authenticated, the result contains the
    /// [`user`](Self::user) who created it.
    pub fn fetch(&self) -> FetchWebhook {
        FetchWebhook::new(self.clone())
    }

    /// Deletes the webhook.
    pub fn delete(&self) -> DeleteWebhook {
        DeleteWebhook::new(self.clone())
    }

    /// Edits the webhook. Returns the new version.
    pub fn edit(&self) -> EditWebhook {
        EditWebhook::new(self.clone())
    }

    /// Sends a message.
    ///
    /// The result is only `Some` if [`wait`](SendWebhookMessage::wait) is on, because otherwise Discord does
    /// not say what became of the message.
    ///
    /// ```no_run
    /// # async fn f(webhook: discord::Webhook) -> discord::Result<()> {
    /// let message = webhook.send("Working…").username("Robot").wait(true).await?;
    /// if let Some(message) = message {
    ///     message.edit().content("Done!").await?;
    /// }
    /// # Ok(()) }
    /// ```
    pub fn send(&self, content: impl ToString) -> SendWebhookMessage {
        let mut params = MessageParams::default();
        params.set_content(content);
        SendWebhookMessage { webhook: self.clone(), params, thread: None, wait: false }
    }

    /// Fetches a message that this webhook sent.
    pub fn fetch_message(&self, id: u64) -> FetchWebhookMessage {
        FetchWebhookMessage::new(self.clone(), id)
    }

    /// Edits a message that this webhook sent. Unlike [`WebhookMessage::edit`] this only needs the ID.
    pub fn edit_message(&self, message_id: u64) -> EditWebhookMessage {
        EditWebhookMessage {
            webhook: self.clone(),
            message_id,
            params: MessageParams::default(),
            thread: None,
        }
    }

    /// Deletes a message that this webhook sent. Unlike [`WebhookMessage::delete`] this only needs the ID.
    pub fn delete_message(&self, message_id: u64) -> DeleteWebhookMessage {
        DeleteWebhookMessage::new(self.clone(), message_id)
    }

    /// The route to a webhook with its token in the path.
    fn token_request(&self, method: reqwest::Method) -> Result<Request> {
        let mut route = Route::new(method, "/webhooks/{webhook_id}/{webhook_token}");
        route.param("webhook_id", &self.id);
        route.param("webhook_token", &self.token()?);
        Ok(Request::from(route).no_auth())
    }

    /// The route for managing the webhook, with the token of the bot if there is one.
    fn request(&self, method: reqwest::Method, prefer_auth: Option<bool>) -> Result<Request> {
        match &self.auth_token {
            Some(token) if prefer_auth.unwrap_or(true) => {
                let mut route = Route::new(method, "/webhooks/{webhook_id}");
                route.param("webhook_id", &self.id);
                Ok(Request::from(route).auth(token.clone()))
            }
            _ => self.token_request(method),
        }
    }

    /// Sends a message and waits for it.
    pub(crate) fn send_params(&self, params: MessageParams) -> SendWebhookMessage {
        SendWebhookMessage { webhook: self.clone(), params, thread: None, wait: true }
    }

    pub(crate) fn message_request(
        &self,
        method: reqwest::Method,
        id: u64,
        thread: Option<u64>,
    ) -> Result<Request> {
        let mut route = Route::new(method, "/webhooks/{webhook_id}/{webhook_token}/messages/{message_id}");
        route.param("webhook_id", &self.id);
        route.param("webhook_token", &self.token()?);
        route.param("message_id", &id);
        Ok(Request::from(route).no_auth().opt_query("thread_id", thread))
    }

    fn token(&self) -> Result<&str> {
        self.token.as_deref().ok_or_else(|| Error::value(NO_TOKEN))
    }

    fn message(&self, data: MessageData, thread: Option<u64>) -> WebhookMessage {
        let id = data.channel_id;
        let guild = self.guild();
        let cached = guild.as_ref().and_then(|guild| {
            let thread = || guild.get_thread(id).map(Channel::Thread);
            guild.get_channel(id).map(Channel::from).or_else(thread)
        });
        let channel = cached.and_then(|channel| MessageableChannel::try_from(channel).ok());
        let channel = channel.unwrap_or_else(|| {
            let type_ = match self.channel() {
                Some(GuildChannel::Forum(_)) => Some(ChannelType::PublicThread),
                channel => channel.map(|channel| channel.type_()),
            };
            let (state, object) = (self.state.clone(), Object::new(id));
            PartialMessageable { state, object, guild_id: self.guild_id, type_ }.into()
        });
        let message = Message::new(&self.state, channel, data.into());
        WebhookMessage { message, webhook: self.clone(), thread }
    }

    /// Checks a view that is about to be sent, and tells whether it has to listen for interactions.
    fn check_view(&self, params: &MessageParams) -> Result<bool> {
        let Some(view) = params.view.as_ref().and_then(Option::as_ref) else { return Ok(false) };
        if self.standalone && view.0.is_dispatchable() {
            return Err(Error::value(
                "Webhook views with interactable components require an associated state with the webhook",
            ));
        }
        Ok(!view.0.is_finished() && view.0.is_dispatchable())
    }
}

/// A message that a [`Webhook`] sent. It is a [`Message`] that is edited and deleted with the webhook.
#[derive(Clone, Debug)]
pub struct WebhookMessage {
    message: Message,
    webhook: Webhook,
    thread: Option<u64>,
}
impl Deref for WebhookMessage {
    type Target = Message;
    fn deref(&self) -> &Message {
        &self.message
    }
}
handle!(@id WebhookMessage);

impl WebhookMessage {
    /// Edits the message.
    pub fn edit(&self) -> EditWebhookMessage {
        EditWebhookMessage { thread: self.thread, ..self.webhook.edit_message(self.id) }
    }

    /// Adds files to the end of the message.
    pub fn add_files(&self, files: impl IntoIterator<Item = File>) -> EditWebhookMessage {
        let old = self.attachments.iter().map(AttachmentOrFile::from);
        self.edit().attachments(old.chain(files.into_iter().map(AttachmentOrFile::from)).collect::<Vec<_>>())
    }

    /// Removes attachments from the message.
    pub fn remove_attachments<'a>(
        &self,
        attachments: impl IntoIterator<Item = &'a crate::Attachment>,
    ) -> EditWebhookMessage {
        let removed: Vec<u64> = attachments.into_iter().map(|attachment| attachment.id).collect();
        self.edit().attachments(self.attachments.iter().filter(|old| !removed.contains(&old.id)))
    }

    /// Deletes the message.
    pub fn delete(&self) -> DeleteWebhookMessage {
        DeleteWebhookMessage { thread: self.thread, ..self.webhook.delete_message(self.id) }
    }
}

builder! {
    /// The request made by [`Webhook::fetch`].
    pub struct FetchWebhook => Webhook {
        [webhook: Webhook],
        /// Whether to use the token of the bot instead of the one of the webhook if there is one, which is
        /// the default.
        prefer_auth: [set] bool,
    }
}
impl FetchWebhook {
    async fn run(self) -> Result<Webhook> {
        let request = self.webhook.request(reqwest::Method::GET, self.prefer_auth)?;
        Ok(self.webhook.with_data(self.webhook.state.http.request(request).await?))
    }
}

builder! {
    /// The request made by [`Webhook::delete`].
    pub struct DeleteWebhook => () {
        [webhook: Webhook],
        /// The reason shown in the audit log.
        reason: [into] String,
        /// Whether to use the token of the bot instead of the one of the webhook if there is one, which is
        /// the default.
        prefer_auth: [set] bool,
    }
}
impl DeleteWebhook {
    async fn run(self) -> Result<()> {
        let request = self.webhook.request(reqwest::Method::DELETE, self.prefer_auth)?;
        self.webhook.state.http.execute(request.reason(self.reason)).await
    }
}

builder! {
    /// The request made by [`Webhook::edit`]. Only what is set here changes.
    pub struct EditWebhook => Webhook {
        [webhook: Webhook],
        /// The new default name.
        name: [nullable] String,
        /// The new default avatar: the contents of an image. `None` removes it.
        avatar: [nullable] Vec<u8>,
        /// The channel to move the webhook to. The webhook must be authenticated for this.
        channel: [id] u64,
        /// The reason shown in the audit log.
        reason: [into] String,
        /// Whether to use the token of the bot instead of the one of the webhook if there is one, which is
        /// the default.
        prefer_auth: [set] bool,
    }
}
impl EditWebhook {
    async fn run(self) -> Result<Webhook> {
        let mut prefer_auth = self.prefer_auth;
        if self.channel.is_some() {
            if !self.webhook.is_authenticated() {
                return Err(Error::value("Editing channel requires authenticated webhook"));
            }
            prefer_auth = Some(true);
        }
        let request = self.webhook.request(reqwest::Method::PATCH, prefer_auth)?;
        let mut body = JsonMap::new();
        body.opt("name", &self.name)
            .opt("avatar", &image_field(self.avatar)?)
            .opt("channel_id", &self.channel.map(|id| id.to_string()));
        let data = self.webhook.state.http.request(request.body(body).reason(self.reason)).await?;
        Ok(self.webhook.with_data(data))
    }
}

/// The request made by [`Webhook::send`].
#[must_use = "a request does nothing until it is awaited"]
pub struct SendWebhookMessage {
    webhook: Webhook,
    params: MessageParams,
    thread: Option<u64>,
    wait: bool,
}

message_setters!(SendWebhookMessage: tts, embed, embeds, file, files, allowed_mentions, view, suppress_embeds, silent, poll);

impl SendWebhookMessage {
    /// The name to show for this message instead of the default one.
    pub fn username(mut self, username: impl Into<String>) -> Self {
        self.params.username = Some(username.into());
        self
    }

    /// The URL of the avatar to show for this message instead of the default one.
    pub fn avatar_url(mut self, avatar_url: impl ToString) -> Self {
        self.params.avatar_url = Some(avatar_url.to_string());
        self
    }

    /// Whether only the user can see the message. Only for the
    /// [`followup`](crate::Interaction::followup) of an interaction.
    pub fn ephemeral(mut self, ephemeral: bool) -> Self {
        self.params.flags_mut().ephemeral = ephemeral;
        self
    }

    /// The thread to send the message to.
    pub fn thread(mut self, thread: impl Snowflake) -> Self {
        self.thread = Some(thread.id());
        self
    }

    /// Creates a thread with this name for the message. Only for forum channels.
    pub fn thread_name(mut self, thread_name: impl Into<String>) -> Self {
        self.params.thread_name = Some(thread_name.into());
        self
    }

    /// The tags of the thread that [`thread_name`](Self::thread_name) creates.
    pub fn applied_tags(mut self, tags: impl IntoIterator<Item = impl Snowflake>) -> Self {
        self.params.applied_tags = Some(tags.into_iter().map(|tag| tag.id()).collect());
        self
    }

    /// Whether to wait until Discord has made the message. Without this an error that happens while Discord
    /// makes the message goes unnoticed. Always on for the followup of an interaction.
    pub fn wait(mut self, wait: bool) -> Self {
        self.wait = wait;
        self
    }

    async fn run(self) -> Result<Option<WebhookMessage>> {
        let Self { webhook, params, thread, wait } = self;
        webhook.token()?;
        let is_application = webhook.type_ == WebhookType::Application;
        let wait = wait || is_application;
        let ephemeral = params.flags.as_ref().is_some_and(|flags| flags.ephemeral);
        if ephemeral && !is_application {
            return Err(Error::value("ephemeral messages can only be sent from application webhooks"));
        }
        if thread.is_some() && params.thread_name.is_some() {
            return Err(Error::type_("Cannot mix thread_name and thread keyword arguments."));
        }
        let listens = webhook.check_view(&params)?;
        let view = params.view.clone().flatten();
        if let Some(view) = view.as_ref().filter(|view| ephemeral && listens && view.timeout().is_none()) {
            // The token that is needed to answer expires after this time.
            view.set_timeout(Some(Duration::from_secs(15 * 60)));
        }
        let body = params.into_body(webhook.state.allowed_mentions().as_ref())?;
        let request = webhook
            .token_request(reqwest::Method::POST)?
            .body(body)
            .query("wait", u8::from(wait))
            .query("with_components", u8::from(view.is_some()))
            .opt_query("thread_id", thread);
        let message = if wait {
            Some(webhook.message(webhook.state.http.request(request).await?, thread))
        } else {
            webhook.state.http.execute(request).await?;
            None
        };
        if let Some(view) = view.filter(|_| listens) {
            view.0.attached(&webhook.state, message.as_ref().map(|message| message.id));
        }
        Ok(message)
    }
}

builder! {
    /// The request made by [`Webhook::fetch_message`].
    pub struct FetchWebhookMessage => WebhookMessage {
        [webhook: Webhook, id: u64],
        /// The thread that the message is in.
        thread: [id] u64,
    }
}
impl FetchWebhookMessage {
    async fn run(self) -> Result<WebhookMessage> {
        let request = self.webhook.message_request(reqwest::Method::GET, self.id, self.thread)?;
        Ok(self.webhook.message(self.webhook.state.http.request(request).await?, self.thread))
    }
}

/// The request made by [`WebhookMessage::edit`]. Only what is set here changes.
#[must_use = "a request does nothing until it is awaited"]
pub struct EditWebhookMessage {
    webhook: Webhook,
    message_id: u64,
    params: MessageParams,
    thread: Option<u64>,
}

message_setters!(EditWebhookMessage: content, edit_embed, embeds, attachments, view, allowed_mentions);

impl EditWebhookMessage {
    /// The thread that the message is in.
    pub fn thread(mut self, thread: impl Snowflake) -> Self {
        self.thread = Some(thread.id());
        self
    }

    async fn run(self) -> Result<WebhookMessage> {
        let Self { webhook, message_id, params, thread } = self;
        let listens = webhook.check_view(&params)?;
        let view = params.view.clone();
        if view.is_some() {
            webhook.state.view_store.remove_message_tracking(message_id);
        }
        let body = params.into_body(webhook.state.allowed_mentions().as_ref())?;
        let request = webhook
            .message_request(reqwest::Method::PATCH, message_id, thread)?
            .body(body)
            .query("with_components", u8::from(view.as_ref().is_some_and(Option::is_some)));
        let message = webhook.message(webhook.state.http.request(request).await?, thread);
        if let Some(view) = view.flatten().filter(|_| listens) {
            view.0.attached(&webhook.state, Some(message_id));
        }
        Ok(message)
    }
}

builder! {
    /// The request made by [`Webhook::delete_message`] and [`WebhookMessage::delete`].
    pub struct DeleteWebhookMessage => () {
        [webhook: Webhook, message_id: u64],
        /// The thread that the message is in.
        thread: [id] u64,
        /// Deletes the message after this time, in the background and ignoring errors.
        delay: [set] Duration,
    }
}
impl DeleteWebhookMessage {
    async fn run(self) -> Result<()> {
        let request = self.webhook.message_request(reqwest::Method::DELETE, self.message_id, self.thread)?;
        let state = self.webhook.state;
        let Some(delay) = self.delay else { return state.http.execute(request).await };
        tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            let _ = state.http.execute(request).await;
        });
        Ok(())
    }
}

macro_rules! awaitable {
    ($($name:ident => $out:ty),* $(,)?) => { $(
        impl IntoFuture for $name {
            type Output = Result<$out>;
            type IntoFuture = internal::BoxFuture<'static, Self::Output>;
            fn into_future(self) -> Self::IntoFuture { Box::pin(self.run()) }
        }
    )* };
}
awaitable!(SendWebhookMessage => Option<WebhookMessage>, EditWebhookMessage => WebhookMessage);

/// A [`Webhook`] for programs without `async`. It is the same type: end a request with `.call()?` instead of
/// `.await?`.
///
/// ```no_run
/// use discord::SyncWebhook;
///
/// # fn f() -> discord::Result<()> {
/// let webhook = SyncWebhook::from_url("https://discord.com/api/webhooks/…")?;
/// webhook.send("Hello World").call()?;
/// # Ok(()) }
/// ```
#[cfg(feature = "blocking")]
pub type SyncWebhook = Webhook;

/// A [`WebhookMessage`] for programs without `async`. See [`SyncWebhook`].
#[cfg(feature = "blocking")]
pub type SyncWebhookMessage = WebhookMessage;

#[cfg(feature = "blocking")]
mod blocking {
    use std::sync::OnceLock;

    use tokio::runtime::{Builder, Handle};

    use super::*;

    /// Runs a future on a runtime of our own, which stays alive in the background.
    fn block_on<T>(future: impl Future<Output = Result<T>>) -> Result<T> {
        static RUNTIME: OnceLock<std::result::Result<Handle, String>> = OnceLock::new();
        if Handle::try_current().is_ok() {
            return Err(Error::client("call() would block the event loop, use .await in async code"));
        }
        let start = || {
            let runtime = Builder::new_current_thread().enable_all().build()?;
            let handle = runtime.handle().clone();
            std::thread::Builder::new()
                .name("discord-webhook".into())
                .spawn(move || runtime.block_on(std::future::pending::<()>()))?;
            std::io::Result::Ok(handle)
        };
        let handle = RUNTIME.get_or_init(|| start().map_err(|error| error.to_string()));
        handle.as_ref().map_err(Error::client)?.block_on(future)
    }

    macro_rules! callable {
        ($($name:ident => $out:ty),* $(,)?) => { $(
            impl $name {
                /// Makes the request and blocks until it is done, for programs without `async`. Fails if it
                /// is used in `async` code.
                pub fn call(self) -> Result<$out> { block_on(self.run()) }
            }
        )* };
    }
    callable!(
        FetchWebhook => Webhook,
        DeleteWebhook => (),
        EditWebhook => Webhook,
        SendWebhookMessage => Option<WebhookMessage>,
        FetchWebhookMessage => WebhookMessage,
        EditWebhookMessage => WebhookMessage,
        DeleteWebhookMessage => (),
    );
}

builder! {
    /// The request made by [`TextChannel::create_webhook`].
    pub struct CreateWebhook => Webhook {
        [state: State, channel_id: u64, name: String],
        /// The default avatar: the contents of an image.
        avatar: [into] Vec<u8>,
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}
impl CreateWebhook {
    async fn run(self) -> Result<Webhook> {
        let mut body = JsonMap::new();
        body.put("name", self.name).opt("avatar", &image_field(self.avatar.map(Some))?);
        let route = route!(POST "/channels/{channel_id}/webhooks", channel_id = self.channel_id);
        let data = self.state.http.request(route.body(body).reason(self.reason)).await?;
        Ok(Webhook::from_state(&self.state, data))
    }
}

async fn fetch_webhooks(state: &State, route: Route) -> Result<Vec<Webhook>> {
    let data: Vec<WebhookData> = state.http.request(route).await?;
    Ok(data.into_iter().map(|data| Webhook::from_state(state, data)).collect())
}

macro_rules! webhook_channels {
    ($($name:ident),*) => { $( impl crate::$name {
        /// Fetches the webhooks of the channel. Needs `manage_webhooks`.
        pub async fn webhooks(&self) -> Result<Vec<Webhook>> {
            let route = route!(GET "/channels/{channel_id}/webhooks", channel_id = self.id);
            fetch_webhooks(&self.guild.state, route).await
        }

        /// Creates a webhook that sends messages to the channel. Needs `manage_webhooks`.
        pub fn create_webhook(&self, name: impl Into<String>) -> CreateWebhook {
            CreateWebhook::new(self.guild.state.clone(), self.id, name.into())
        }
    } )* };
}
webhook_channels!(TextChannel, VoiceChannel, StageChannel, ForumChannel);

impl Guild {
    /// Fetches the webhooks of the guild. Needs `manage_webhooks`.
    pub async fn webhooks(&self) -> Result<Vec<Webhook>> {
        fetch_webhooks(&self.state, route!(GET "/guilds/{guild_id}/webhooks", guild_id = self.id)).await
    }
}

builder! {
    /// The request made by [`TextChannel::follow`].
    pub struct FollowChannel => Webhook {
        [source: TextChannel, destination: TextChannel],
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}
impl FollowChannel {
    async fn run(self) -> Result<Webhook> {
        #[derive(Deserialize)]
        struct Followed {
            #[serde(deserialize_with = "internal::id")]
            webhook_id: u64,
        }
        let Self { source, destination, reason } = self;
        if !source.is_news() {
            return Err(Error::client("The channel must be a news channel."));
        }
        let state = &source.guild.state;
        let mut body = JsonMap::new();
        body.put("webhook_channel_id", destination.id.to_string());
        let route = route!(POST "/channels/{channel_id}/followers", channel_id = source.id);
        let followed: Followed = state.http.request(route.body(body).reason(reason)).await?;
        let mut webhook = Webhook::partial(followed.webhook_id, "");
        let data = Arc::make_mut(&mut webhook.data);
        data.type_ = WebhookType::ChannelFollower;
        data.token = None;
        data.name = Some(format!("{} #{}", destination.guild.name, destination.name));
        data.channel_id = Some(destination.id);
        data.guild_id = Some(destination.guild.id);
        let user = state.self_user().map(|user| User::new(state, Arc::new(user.data.user.clone())));
        let auth_token = state.http.token();
        Ok(Webhook { state: state.clone(), standalone: false, auth_token, user, ..webhook })
    }
}

impl TextChannel {
    /// Follows this news channel: what is published here also appears in the `destination`. Needs
    /// `manage_webhooks` in the destination.
    ///
    /// Returns the webhook that sends the messages. It has no token, so it cannot be used to send others.
    pub fn follow(&self, destination: &TextChannel) -> FollowChannel {
        FollowChannel::new(self.clone(), destination.clone())
    }
}
