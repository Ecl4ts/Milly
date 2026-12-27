//! The welcome screen of community guilds.

use std::fmt;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::PartialEmoji;
use crate::abc::Snowflake;
use crate::audit_logs::OrObject;
use crate::channel::GuildChannel;
use crate::internal::{self, JsonMap};
use crate::{Guild, Result};

/// A channel on a [`WelcomeScreen`].
#[derive(Clone)]
#[non_exhaustive]
pub struct WelcomeChannel {
    /// The channel. Only its ID is known if you created this yourself or if it is not in the cache.
    pub channel: OrObject<GuildChannel>,
    /// The text next to the channel.
    pub description: String,
    /// The emoji next to the text.
    pub emoji: Option<PartialEmoji>,
}

impl WelcomeChannel {
    /// Creates an entry for [`WelcomeScreen::edit`] or [`Guild::edit_welcome_screen`].
    pub fn new(channel: impl Snowflake, description: impl Into<String>) -> Self {
        let channel = OrObject::Object { id: channel.id(), name: None };
        Self { channel, description: description.into(), emoji: None }
    }

    /// Sets the emoji: a Unicode emoji, or a custom one such as `<:name:id>`. Custom emojis need boost
    /// level 2.
    #[must_use]
    pub fn emoji(mut self, emoji: impl Into<PartialEmoji>) -> Self {
        self.emoji = Some(emoji.into());
        self
    }

    fn new_from(payload: ChannelPayload, guild: &Guild) -> Self {
        let name = payload.emoji_name.unwrap_or_default();
        let emoji = PartialEmoji { id: payload.emoji_id, ..PartialEmoji::new(name) };
        Self {
            channel: OrObject::new(guild.get_channel(payload.channel_id), payload.channel_id),
            description: payload.description,
            emoji: Some(emoji).filter(|emoji| emoji.id.is_some() || !emoji.name.is_empty()),
        }
    }

    /// Converts to Discord's JSON.
    pub fn to_dict(&self) -> Value {
        json!({
            "channel_id": self.channel.id().to_string(),
            "description": self.description,
            "emoji_id": self.emoji.as_ref().and_then(|emoji| emoji.id).map(|id| id.to_string()),
            "emoji_name": self.emoji.as_ref().map(|emoji| &emoji.name),
        })
    }
}

impl fmt::Debug for WelcomeChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<WelcomeChannel channel={:?} description={:?} emoji={:?}>",
            self.channel, self.description, self.emoji
        )
    }
}

#[derive(Deserialize)]
struct ChannelPayload {
    #[serde(deserialize_with = "internal::id")]
    channel_id: u64,
    #[serde(default, deserialize_with = "internal::nullable")]
    description: String,
    #[serde(default, deserialize_with = "internal::opt_id")]
    emoji_id: Option<u64>,
    #[serde(default)]
    emoji_name: Option<String>,
}

#[derive(Deserialize)]
struct ScreenPayload {
    #[serde(default)]
    description: Option<String>,
    #[serde(default, deserialize_with = "internal::lenient")]
    welcome_channels: Vec<ChannelPayload>,
}

/// What is stored about a [`WelcomeScreen`], which dereferences to it.
#[non_exhaustive]
pub struct WelcomeScreenData {
    /// The text below the name of the guild.
    pub description: Option<String>,
    /// The channels that are shown, in order.
    pub welcome_channels: Vec<WelcomeChannel>,
}

/// What new members of a community guild see first.
#[derive(Clone)]
pub struct WelcomeScreen {
    guild: Guild,
    data: Arc<WelcomeScreenData>,
}

impl std::ops::Deref for WelcomeScreen {
    type Target = WelcomeScreenData;
    fn deref(&self) -> &WelcomeScreenData {
        &self.data
    }
}

impl WelcomeScreen {
    fn new(guild: &Guild, payload: ScreenPayload) -> Self {
        let channels = payload.welcome_channels.into_iter();
        let data = WelcomeScreenData {
            description: payload.description,
            welcome_channels: channels.map(|channel| WelcomeChannel::new_from(channel, guild)).collect(),
        };
        Self { guild: guild.clone(), data: Arc::new(data) }
    }

    /// Whether new members see the welcome screen: whether the guild had the feature
    /// `WELCOME_SCREEN_ENABLED` when you obtained it.
    pub fn enabled(&self) -> bool {
        self.guild.features.iter().any(|feature| feature == "WELCOME_SCREEN_ENABLED")
    }

    /// Changes the welcome screen and returns the new version. Needs `manage_guild`.
    ///
    /// ```no_run
    /// # use discord::{TextChannel, WelcomeChannel, WelcomeScreen};
    /// # async fn f(screen: WelcomeScreen, rules: TextChannel, news: TextChannel) -> discord::Result<()> {
    /// screen
    ///     .edit()
    ///     .description("This is a very cool community server!")
    ///     .welcome_channels([
    ///         WelcomeChannel::new(rules, "Read the rules!").emoji("👨‍🏫"),
    ///         WelcomeChannel::new(news, "Watch out for announcements!").emoji("<:loudspeaker:80351110224678912>"),
    ///     ])
    ///     .await?;
    /// # Ok(()) }
    /// ```
    pub fn edit(&self) -> EditWelcomeScreen {
        EditWelcomeScreen::new(self.guild.clone())
    }
}

impl fmt::Debug for WelcomeScreen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<WelcomeScreen description={:?} welcome_channels={:?} enabled={}>",
            self.description,
            self.welcome_channels,
            self.enabled()
        )
    }
}

builder! {
    /// The request made by [`WelcomeScreen::edit`] and [`Guild::edit_welcome_screen`].
    pub struct EditWelcomeScreen => WelcomeScreen {
        [guild: Guild]
        /// Changes the text below the name of the guild. `None` removes it.
        description: [nullable] String,
        /// Replaces the channels, at most five.
        welcome_channels: [list] WelcomeChannel,
        /// Turns the welcome screen on or off.
        enabled: [set] bool,
        /// The reason that is shown in the audit log.
        reason: [into] String,
    }
}

impl EditWelcomeScreen {
    async fn run(self) -> Result<WelcomeScreen> {
        let channels = self
            .welcome_channels
            .map(|channels| channels.iter().map(WelcomeChannel::to_dict).collect::<Vec<_>>());
        let mut payload = JsonMap::new();
        payload
            .opt("welcome_channels", &channels)
            .opt("description", &self.description)
            .opt("enabled", &self.enabled);
        let route = route!(PATCH "/guilds/{guild_id}/welcome-screen", guild_id = self.guild.id);
        let data = self.guild.state.http.request(route.body(payload).reason(self.reason)).await?;
        Ok(WelcomeScreen::new(&self.guild, data))
    }
}

impl Guild {
    /// Fetches the welcome screen. The guild must have the feature `COMMUNITY`. Needs `manage_guild`
    /// if the welcome screen is off.
    pub async fn welcome_screen(&self) -> Result<WelcomeScreen> {
        let route = route!(GET "/guilds/{guild_id}/welcome-screen", guild_id = self.id);
        Ok(WelcomeScreen::new(self, self.state.http.request(route).await?))
    }

    /// Changes the welcome screen without fetching it first; see [`WelcomeScreen::edit`]. The guild
    /// must have the feature `COMMUNITY`. Needs `manage_guild`.
    pub fn edit_welcome_screen(&self) -> EditWelcomeScreen {
        EditWelcomeScreen::new(self.clone())
    }
}
