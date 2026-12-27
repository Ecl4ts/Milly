//! What users are doing, and what the bot says it is doing.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::time::Duration;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

use crate::asset::Asset;
use crate::colour::Colour;
use crate::enums::{ActivityType, StatusDisplayType};
use crate::internal::{self, JsonMap};
use crate::partial_emoji::PartialEmoji;
use crate::utils::{DateTime, IntoNullable};

/// When an activity started and when it will end, in milliseconds since 1970.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ActivityTimestamps {
    /// When the activity started.
    #[serde(deserialize_with = "internal::opt_id", skip_serializing_if = "Option::is_none")]
    pub start: Option<u64>,
    /// When the activity will end.
    #[serde(deserialize_with = "internal::opt_id", skip_serializing_if = "Option::is_none")]
    pub end: Option<u64>,
}

/// The images of an activity and the texts shown when hovering over them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ActivityAssets {
    /// The ID of the large image. Use [`Activity::large_image_url`] to get its address.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub large_image: Option<String>,
    /// The text shown when hovering over the large image.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub large_text: Option<String>,
    /// The link opened by clicking on the large image.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub large_url: Option<String>,
    /// The ID of the small image. Use [`Activity::small_image_url`] to get its address.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub small_image: Option<String>,
    /// The text shown when hovering over the small image.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub small_text: Option<String>,
    /// The link opened by clicking on the small image.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub small_url: Option<String>,
}

/// The group of people taking part in an activity.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ActivityParty {
    /// The ID of the party.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// How many people are in the party, and how many fit in.
    #[serde(deserialize_with = "party_size", skip_serializing_if = "Option::is_none")]
    pub size: Option<(u32, u32)>,
}

fn party_size<'de, D: Deserializer<'de>>(d: D) -> Result<Option<(u32, u32)>, D::Error> {
    let size: Vec<u64> = internal::ids(d)?;
    let number = |index: usize| size.get(index).map(|n| u32::try_from(*n).unwrap_or(u32::MAX));
    Ok(number(0).zip(number(1)))
}

fn time(millis: Option<u64>) -> Option<DateTime> {
    DateTime::from_timestamp_millis(i64::try_from(millis?).ok()?)
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

fn emoji_json(emoji: &PartialEmoji) -> Value {
    let mut json = json!({ "id": emoji.id.map(|id| id.to_string()), "name": emoji.name });
    if emoji.animated {
        json["animated"] = true.into();
    }
    json
}

/// The keyword arguments of an activity.
macro_rules! arguments {
    ($($(#[$m:meta])* $field:ident: $t:ty),* $(,)?) => { $(
        $(#[$m])*
        #[must_use]
        pub fn $field(mut self, $field: impl IntoNullable<$t>) -> Self {
            self.$field = $field.into_nullable();
            self
        }
    )* };
}

/// An activity with every detail Discord knows.
///
/// To set the bot's own status, [`Game`], [`Streaming`] and [`CustomActivity`] are shorter. This one is
/// needed for the other types:
///
/// ```
/// use discord::{Activity, ActivityType};
/// let activity = Activity::new().type_(ActivityType::Watching).name("the server");
/// assert_eq!(activity.name.as_deref(), Some("the server"));
/// ```
///
/// Bots can only set `name`, `state`, `type_` and, for streams, `url`. Discord ignores the rest.
#[derive(Clone, PartialEq)]
#[non_exhaustive]
pub struct Activity {
    /// The type of activity.
    pub type_: ActivityType,
    /// The name of the activity.
    pub name: Option<String>,
    /// The address of a stream.
    pub url: Option<String>,
    /// What the user is doing right now, for example "In Game".
    pub state: Option<String>,
    /// More about what the user is doing.
    pub details: Option<String>,
    /// The platform the user is on.
    pub platform: Option<String>,
    /// The application behind the activity.
    pub application_id: Option<u64>,
    /// When the activity started and when it will end. See also [`start`](Self::start) and
    /// [`end`](Self::end).
    pub timestamps: ActivityTimestamps,
    /// The images.
    pub assets: ActivityAssets,
    /// The people taking part.
    pub party: ActivityParty,
    /// The labels of the buttons.
    pub buttons: Vec<String>,
    /// The emoji of a custom status.
    pub emoji: Option<PartialEmoji>,
    /// The link opened by clicking on the details.
    pub details_url: Option<String>,
    /// The link opened by clicking on the state.
    pub state_url: Option<String>,
    /// Which text is shown in the member list.
    pub status_display_type: Option<StatusDisplayType>,
    /// The raw activity flags.
    pub flags: u64,
    /// Identifies what is played, for example a song.
    pub sync_id: Option<String>,
    /// The session the activity belongs to.
    pub session_id: Option<String>,
    created_at: Option<u64>,
}

impl Default for Activity {
    fn default() -> Self {
        Self::new()
    }
}

impl Activity {
    /// Creates an activity without any details.
    pub fn new() -> Self {
        Self {
            type_: ActivityType::Unknown,
            name: None,
            url: None,
            state: None,
            details: None,
            platform: None,
            application_id: None,
            timestamps: ActivityTimestamps::default(),
            assets: ActivityAssets::default(),
            party: ActivityParty::default(),
            buttons: Vec::new(),
            emoji: None,
            details_url: None,
            state_url: None,
            status_display_type: None,
            flags: 0,
            sync_id: None,
            session_id: None,
            created_at: None,
        }
    }

    /// Sets the type of activity.
    #[must_use]
    pub fn type_(mut self, type_: ActivityType) -> Self {
        self.type_ = type_;
        self
    }

    arguments! {
        /// Sets the name.
        name: String,
        /// Sets the address of a stream.
        url: String,
        /// Sets what is being done right now.
        state: String,
        /// Sets the details.
        details: String,
        /// Sets the platform.
        platform: String,
        /// Sets the application behind the activity.
        application_id: u64,
        /// Sets the emoji.
        emoji: PartialEmoji,
        /// Sets the link opened by clicking on the details.
        details_url: String,
        /// Sets the link opened by clicking on the state.
        state_url: String,
        /// Sets which text is shown in the member list.
        status_display_type: StatusDisplayType,
    }

    /// Sets when the activity started and when it will end.
    #[must_use]
    pub fn timestamps(mut self, timestamps: ActivityTimestamps) -> Self {
        self.timestamps = timestamps;
        self
    }

    /// Sets the images.
    #[must_use]
    pub fn assets(mut self, assets: ActivityAssets) -> Self {
        self.assets = assets;
        self
    }

    /// Sets the people taking part.
    #[must_use]
    pub fn party(mut self, party: ActivityParty) -> Self {
        self.party = party;
        self
    }

    /// Sets the labels of the buttons.
    #[must_use]
    pub fn buttons(mut self, buttons: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.buttons = buttons.into_iter().map(Into::into).collect();
        self
    }

    /// When the user began with this activity.
    pub fn created_at(&self) -> Option<DateTime> {
        time(self.created_at)
    }

    /// When the activity started.
    pub fn start(&self) -> Option<DateTime> {
        time(self.timestamps.start)
    }

    /// When the activity will end.
    pub fn end(&self) -> Option<DateTime> {
        time(self.timestamps.end)
    }

    /// The address of the large image.
    pub fn large_image_url(&self) -> Option<String> {
        self.image_url(self.assets.large_image.as_deref()?)
    }

    /// The address of the small image.
    pub fn small_image_url(&self) -> Option<String> {
        self.image_url(self.assets.small_image.as_deref()?)
    }

    fn image_url(&self, image: &str) -> Option<String> {
        if let Some(path) = image.strip_prefix("mp:") {
            return Some(format!("https://media.discordapp.net/{path}"));
        }
        Some(format!("{}/app-assets/{}/{image}.png", Asset::BASE, self.application_id?))
    }

    /// The text shown when hovering over the large image.
    pub fn large_image_text(&self) -> Option<&str> {
        self.assets.large_text.as_deref()
    }

    /// The text shown when hovering over the small image.
    pub fn small_image_text(&self) -> Option<&str> {
        self.assets.small_text.as_deref()
    }

    /// The JSON that Discord expects.
    pub fn to_dict(&self) -> Value {
        let mut json = JsonMap::new();
        json.put("type", self.type_).put("flags", self.flags).put("buttons", &self.buttons);
        for (key, text) in [
            ("name", &self.name),
            ("url", &self.url),
            ("state", &self.state),
            ("details", &self.details),
            ("platform", &self.platform),
            ("details_url", &self.details_url),
            ("state_url", &self.state_url),
            ("sync_id", &self.sync_id),
            ("session_id", &self.session_id),
        ] {
            json.opt(key, text);
        }
        json.opt("application_id", &self.application_id.map(|id| id.to_string()))
            .opt("emoji", &self.emoji.as_ref().map(emoji_json))
            .opt("status_display_type", &self.status_display_type)
            .opt("timestamps", &Some(&self.timestamps).filter(|t| !is_default(*t)))
            .opt("assets", &Some(&self.assets).filter(|a| !is_default(*a)))
            .opt("party", &Some(&self.party).filter(|p| !is_default(*p)));
        json.into()
    }
}

impl fmt::Debug for Activity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<Activity type={:?} name={:?} url={:?} platform={:?} details={:?} application_id={:?} \
             session_id={:?} emoji={:?}>",
            self.type_,
            self.name,
            self.url,
            self.platform,
            self.details,
            self.application_id,
            self.session_id,
            self.emoji
        )
    }
}

/// A game, shown as "Playing ...".
///
/// ```
/// let game = discord::Game::new("chess");
/// assert_eq!(game.to_string(), "chess");
/// ```
#[derive(Clone)]
#[non_exhaustive]
pub struct Game {
    /// The name of the game.
    pub name: String,
    /// What the user is playing on, for example PS5 or Xbox.
    pub platform: Option<String>,
    /// The images.
    pub assets: ActivityAssets,
    timestamps: ActivityTimestamps,
    created_at: Option<u64>,
}

impl Game {
    /// Creates a game.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            platform: None,
            assets: ActivityAssets::default(),
            timestamps: ActivityTimestamps::default(),
            created_at: None,
        }
    }

    arguments! {
        /// Sets the platform.
        platform: String,
    }

    /// Sets the images.
    #[must_use]
    pub fn assets(mut self, assets: ActivityAssets) -> Self {
        self.assets = assets;
        self
    }

    /// Sets when the user started and when they will stop.
    #[must_use]
    pub fn timestamps(mut self, timestamps: ActivityTimestamps) -> Self {
        self.timestamps = timestamps;
        self
    }

    /// Always [`ActivityType::Playing`].
    pub fn type_(&self) -> ActivityType {
        ActivityType::Playing
    }

    /// When the user began with this activity.
    pub fn created_at(&self) -> Option<DateTime> {
        time(self.created_at)
    }

    /// When the user started playing.
    pub fn start(&self) -> Option<DateTime> {
        time(self.timestamps.start.filter(|start| *start != 0))
    }

    /// When the user will stop playing.
    pub fn end(&self) -> Option<DateTime> {
        time(self.timestamps.end.filter(|end| *end != 0))
    }

    /// The JSON that Discord expects.
    pub fn to_dict(&self) -> Value {
        json!({
            "type": self.type_(), "name": self.name, "timestamps": self.timestamps,
            "platform": self.platform, "assets": self.assets,
        })
    }
}

/// Games are equal if their names are.
impl PartialEq for Game {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}
impl Eq for Game {}
impl Hash for Game {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.name.hash(state);
    }
}
impl fmt::Display for Game {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}
impl fmt::Debug for Game {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<Game name={:?} platform={:?}>", self.name, self.platform)
    }
}

/// A stream, shown as "Streaming ..." with a link.
///
/// ```
/// let stream = discord::Streaming::new("Speedrun", "https://www.twitch.tv/discord");
/// assert_eq!(stream.url, "https://www.twitch.tv/discord");
/// ```
#[derive(Clone)]
#[non_exhaustive]
pub struct Streaming {
    /// Where the user is streaming, for example Twitch or YouTube.
    pub platform: Option<String>,
    /// The title of the stream.
    pub name: Option<String>,
    /// The same as [`name`](Self::name).
    pub details: Option<String>,
    /// The game being streamed.
    pub game: Option<String>,
    /// The address of the stream. Discord only accepts Twitch and YouTube.
    pub url: String,
    /// The images.
    pub assets: ActivityAssets,
    created_at: Option<u64>,
}

impl Streaming {
    /// Creates a stream.
    pub fn new(name: impl IntoNullable<String>, url: impl Into<String>) -> Self {
        let name = name.into_nullable();
        Self {
            platform: name.clone(),
            details: name.clone(),
            name,
            game: None,
            url: url.into(),
            assets: ActivityAssets::default(),
            created_at: None,
        }
    }

    /// Sets the title of the stream. The name given to [`new`](Self::new) then only counts as the
    /// platform.
    #[must_use]
    pub fn details(mut self, details: impl IntoNullable<String>) -> Self {
        self.details = details.into_nullable();
        self.name.clone_from(&self.details);
        self
    }

    /// Sets the game being streamed.
    #[must_use]
    pub fn state(mut self, state: impl IntoNullable<String>) -> Self {
        self.game = state.into_nullable();
        self
    }

    /// Sets the images.
    #[must_use]
    pub fn assets(mut self, assets: ActivityAssets) -> Self {
        self.assets = assets;
        self
    }

    /// Always [`ActivityType::Streaming`].
    pub fn type_(&self) -> ActivityType {
        ActivityType::Streaming
    }

    /// When the user began with this activity.
    pub fn created_at(&self) -> Option<DateTime> {
        time(self.created_at)
    }

    /// The name of the user on Twitch, if the Discord client added it.
    pub fn twitch_name(&self) -> Option<&str> {
        self.assets.large_image.as_deref()?.strip_prefix("twitch:")
    }

    /// The JSON that Discord expects.
    pub fn to_dict(&self) -> Value {
        let mut json = JsonMap::new();
        json.put("type", self.type_())
            .put("name", &self.name)
            .put("url", &self.url)
            .put("assets", &self.assets)
            .opt("details", &self.details.as_ref().filter(|details| !details.is_empty()));
        json.into()
    }
}

/// Streams are equal if their names and addresses are.
impl PartialEq for Streaming {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.url == other.url
    }
}
impl Eq for Streaming {}
impl Hash for Streaming {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.name.hash(state);
    }
}
impl fmt::Display for Streaming {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name.as_deref().unwrap_or("None"))
    }
}
impl fmt::Debug for Streaming {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<Streaming name={:?} platform={:?}>", self.name, self.platform)
    }
}

/// A user listening to a song on Spotify. Bots cannot set this.
#[derive(Clone)]
#[non_exhaustive]
pub struct Spotify {
    state: String,
    details: String,
    timestamps: ActivityTimestamps,
    assets: ActivityAssets,
    party: ActivityParty,
    sync_id: String,
    session_id: Option<String>,
    created_at: Option<u64>,
}

impl Spotify {
    /// Always [`ActivityType::Listening`].
    pub fn type_(&self) -> ActivityType {
        ActivityType::Listening
    }

    /// Always "Spotify".
    pub fn name(&self) -> &'static str {
        "Spotify"
    }

    /// When the user began listening.
    pub fn created_at(&self) -> Option<DateTime> {
        time(self.created_at)
    }

    /// The green of Spotify.
    pub fn colour(&self) -> Colour {
        Colour::new(0x1DB954)
    }

    /// An alias for [`colour`](Self::colour).
    pub fn color(&self) -> Colour {
        self.colour()
    }

    /// The title of the song.
    pub fn title(&self) -> &str {
        &self.details
    }

    /// The artists of the song.
    pub fn artists(&self) -> Vec<&str> {
        self.state.split("; ").collect()
    }

    /// The artists of the song as one text.
    pub fn artist(&self) -> &str {
        &self.state
    }

    /// The album the song is on.
    pub fn album(&self) -> &str {
        self.assets.large_text.as_deref().unwrap_or_default()
    }

    /// The address of the album cover. Empty if there is none.
    pub fn album_cover_url(&self) -> String {
        let image = self.assets.large_image.as_deref().and_then(|image| image.strip_prefix("spotify:"));
        image.map(|image| format!("https://i.scdn.co/image/{image}")).unwrap_or_default()
    }

    /// The ID of the song on Spotify.
    pub fn track_id(&self) -> &str {
        &self.sync_id
    }

    /// The address of the song on Spotify.
    pub fn track_url(&self) -> String {
        format!("https://open.spotify.com/track/{}", self.sync_id)
    }

    /// When the song started. Discord always sends this for Spotify.
    pub fn start(&self) -> Option<DateTime> {
        time(self.timestamps.start)
    }

    /// When the song will end. Discord always sends this for Spotify.
    pub fn end(&self) -> Option<DateTime> {
        time(self.timestamps.end)
    }

    /// How long the song is.
    pub fn duration(&self) -> Option<Duration> {
        Some(Duration::from_millis(self.timestamps.end?.saturating_sub(self.timestamps.start?)))
    }

    /// The ID of the listening party. Empty if there is none.
    pub fn party_id(&self) -> &str {
        self.party.id.as_deref().unwrap_or_default()
    }

    /// The JSON form of the activity.
    pub fn to_dict(&self) -> Value {
        json!({
            "flags": 48, // SYNC | PLAY
            "name": "Spotify", "assets": self.assets, "party": self.party, "sync_id": self.sync_id,
            "session_id": self.session_id, "timestamps": self.timestamps, "details": self.details,
            "state": self.state,
        })
    }
}

/// Equal for the same song in the same session.
impl PartialEq for Spotify {
    fn eq(&self, other: &Self) -> bool {
        self.session_id == other.session_id
            && self.sync_id == other.sync_id
            && self.timestamps.start == other.timestamps.start
    }
}
impl Eq for Spotify {}
impl Hash for Spotify {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.session_id.hash(state);
    }
}
impl fmt::Display for Spotify {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Spotify")
    }
}
impl fmt::Debug for Spotify {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<Spotify title={:?} artist={:?} track_id={:?}>",
            self.title(),
            self.artist(),
            self.track_id()
        )
    }
}

/// A custom status: just a text, perhaps with an emoji.
///
/// ```
/// let status = discord::CustomActivity::new("Reading the docs").emoji("📚");
/// assert_eq!(status.to_string(), "📚 Reading the docs");
/// ```
///
/// Discord does not show the emoji of a bot.
#[derive(Clone)]
#[non_exhaustive]
pub struct CustomActivity {
    /// The text.
    pub name: Option<String>,
    /// The text as Discord sends it, which is usually the same as `name`.
    pub state: Option<String>,
    /// The emoji in front of the text.
    pub emoji: Option<PartialEmoji>,
    created_at: Option<u64>,
}

impl CustomActivity {
    /// Creates a custom status.
    pub fn new(name: impl IntoNullable<String>) -> Self {
        let name = name.into_nullable();
        Self { state: name.clone(), name, emoji: None, created_at: None }.normalised()
    }

    fn normalised(mut self) -> Self {
        if self.name.as_deref() == Some("Custom Status") {
            self.name.clone_from(&self.state);
        }
        self
    }

    /// Sets the text separately from the name.
    #[must_use]
    pub fn state(mut self, state: impl IntoNullable<String>) -> Self {
        self.state = state.into_nullable();
        self.normalised()
    }

    arguments! {
        /// Sets the emoji. Unicode emoji can be given as text.
        emoji: PartialEmoji,
    }

    /// Always [`ActivityType::Custom`].
    pub fn type_(&self) -> ActivityType {
        ActivityType::Custom
    }

    /// When the user set the status.
    pub fn created_at(&self) -> Option<DateTime> {
        time(self.created_at)
    }

    /// The JSON that Discord expects.
    pub fn to_dict(&self) -> Value {
        let mut json = JsonMap::new();
        json.put("type", self.type_());
        if self.name == self.state {
            json.put("state", &self.name).put("name", "Custom Status");
        } else {
            json.put("name", &self.name);
        }
        json.opt("emoji", &self.emoji.as_ref().map(emoji_json));
        json.into()
    }
}

/// Equal if the text and the emoji are.
impl PartialEq for CustomActivity {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.emoji == other.emoji
    }
}
impl Eq for CustomActivity {}
impl Hash for CustomActivity {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.name.hash(state);
    }
}
impl fmt::Display for CustomActivity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.emoji, self.name.as_deref().filter(|name| !name.is_empty())) {
            (Some(emoji), Some(name)) => write!(f, "{emoji} {name}"),
            (Some(emoji), None) => emoji.fmt(f),
            (None, _) => f.write_str(self.name.as_deref().unwrap_or("None")),
        }
    }
}
impl fmt::Debug for CustomActivity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<CustomActivity name={:?} emoji={:?}>", self.name, self.emoji)
    }
}

impl IntoNullable<PartialEmoji> for &str {
    fn into_nullable(self) -> Option<PartialEmoji> {
        Some(PartialEmoji::new(self))
    }
}

/// Any activity. This is what [`Member::activities`](crate::Member::activities) contains, and every
/// activity type converts into it.
///
/// ```
/// use discord::{ActivityTypes, Game};
/// let activity = ActivityTypes::from(Game::new("chess"));
/// if let ActivityTypes::Game(game) = &activity {
///     assert_eq!(game.name, "chess");
/// }
/// assert_eq!(activity.name(), Some("chess"));
/// ```
#[derive(Clone, PartialEq)]
#[non_exhaustive]
pub enum ActivityTypes {
    /// An activity that is none of the others, or a game with details.
    Activity(Box<Activity>),
    /// A game.
    Game(Box<Game>),
    /// A custom status.
    CustomActivity(Box<CustomActivity>),
    /// A stream.
    Streaming(Box<Streaming>),
    /// A song on Spotify.
    Spotify(Box<Spotify>),
}

macro_rules! each_activity {
    ($self:ident, $a:ident => $e:expr) => {
        match $self {
            Self::Activity($a) => $e,
            Self::Game($a) => $e,
            Self::CustomActivity($a) => $e,
            Self::Streaming($a) => $e,
            Self::Spotify($a) => $e,
        }
    };
}

impl ActivityTypes {
    /// The name of the activity.
    pub fn name(&self) -> Option<&str> {
        match self {
            Self::Activity(a) => a.name.as_deref(),
            Self::Game(a) => Some(&a.name),
            Self::CustomActivity(a) => a.name.as_deref(),
            Self::Streaming(a) => a.name.as_deref(),
            Self::Spotify(a) => Some(a.name()),
        }
    }

    /// The type of activity.
    pub fn type_(&self) -> ActivityType {
        match self {
            Self::Activity(a) => a.type_,
            Self::Game(a) => a.type_(),
            Self::CustomActivity(a) => a.type_(),
            Self::Streaming(a) => a.type_(),
            Self::Spotify(a) => a.type_(),
        }
    }

    /// When the user began with this activity.
    pub fn created_at(&self) -> Option<DateTime> {
        each_activity!(self, a => a.created_at())
    }

    /// The JSON that Discord expects.
    pub fn to_dict(&self) -> Value {
        each_activity!(self, a => a.to_dict())
    }
}

impl fmt::Debug for ActivityTypes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        each_activity!(self, a => a.fmt(f))
    }
}

macro_rules! into_activity {
    ($($name:ident),*) => { $(
        impl From<$name> for ActivityTypes {
            fn from(activity: $name) -> Self { Self::$name(Box::new(activity)) }
        }
        impl IntoNullable<ActivityTypes> for $name {
            fn into_nullable(self) -> Option<ActivityTypes> { Some(self.into()) }
        }
    )* };
}
into_activity!(Activity, Game, CustomActivity, Streaming, Spotify);

/// An activity as Discord sends it. Which keys are present decides the type, so some fields tell a
/// missing key (outer `None`) from null.
#[derive(Default, Deserialize)]
#[serde(default)]
struct ActivityPayload {
    #[serde(rename = "type")]
    type_: Option<ActivityType>,
    #[serde(deserialize_with = "internal::given")]
    name: Option<Option<String>>,
    #[serde(deserialize_with = "internal::given")]
    url: Option<Option<String>>,
    #[serde(deserialize_with = "internal::given")]
    state: Option<Option<String>>,
    #[serde(deserialize_with = "internal::given")]
    details: Option<Option<String>>,
    platform: Option<String>,
    #[serde(deserialize_with = "given_id")]
    application_id: Option<Option<u64>>,
    #[serde(deserialize_with = "internal::nullable")]
    timestamps: ActivityTimestamps,
    #[serde(deserialize_with = "internal::nullable")]
    assets: ActivityAssets,
    #[serde(deserialize_with = "internal::nullable")]
    party: ActivityParty,
    #[serde(deserialize_with = "internal::lenient")]
    buttons: Vec<String>,
    emoji: Option<EmojiPayload>,
    details_url: Option<String>,
    state_url: Option<String>,
    status_display_type: Option<StatusDisplayType>,
    #[serde(deserialize_with = "internal::bits")]
    flags: u64,
    #[serde(deserialize_with = "internal::given")]
    sync_id: Option<Option<String>>,
    #[serde(deserialize_with = "internal::given")]
    session_id: Option<Option<String>>,
    #[serde(deserialize_with = "internal::opt_id")]
    created_at: Option<u64>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct EmojiPayload {
    #[serde(deserialize_with = "internal::nullable")]
    name: String,
    #[serde(deserialize_with = "internal::opt_id")]
    id: Option<u64>,
    #[serde(deserialize_with = "internal::nullable")]
    animated: bool,
}

fn given_id<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<u64>>, D::Error> {
    internal::opt_id(d).map(Some)
}

/// Picks the type of an activity, like discord.py's `create_activity`.
impl From<ActivityPayload> for ActivityTypes {
    fn from(p: ActivityPayload) -> Self {
        let created_at = p.created_at;
        let emoji = p.emoji.map(|e| {
            let mut emoji = PartialEmoji::new(e.name);
            (emoji.id, emoji.animated) = (e.id, e.animated);
            emoji
        });
        match p.type_.unwrap_or(ActivityType::Unknown) {
            ActivityType::Playing if p.application_id.is_none() && p.session_id.is_none() => {
                let name = p.name.flatten().unwrap_or_default();
                let (platform, assets, timestamps) = (p.platform, p.assets, p.timestamps);
                Game { name, platform, assets, timestamps, created_at }.into()
            }
            ActivityType::Custom if p.name.is_some() => {
                let name = p.name.flatten();
                let state = p.state.unwrap_or_else(|| name.clone());
                CustomActivity { name, state, emoji, created_at }.normalised().into()
            }
            ActivityType::Streaming if p.url.is_some() => {
                let platform = p.name.flatten();
                let name = p.details.unwrap_or_else(|| platform.clone());
                let (url, game) = (p.url.flatten().unwrap_or_default(), p.state.flatten());
                Streaming { platform, details: name.clone(), name, game, url, assets: p.assets, created_at }
                    .into()
            }
            ActivityType::Listening if p.sync_id.is_some() && p.session_id.is_some() => Spotify {
                state: p.state.flatten().unwrap_or_default(),
                details: p.details.flatten().unwrap_or_default(),
                timestamps: p.timestamps,
                assets: p.assets,
                party: p.party,
                sync_id: p.sync_id.flatten().unwrap_or_default(),
                session_id: p.session_id.flatten(),
                created_at,
            }
            .into(),
            type_ => Activity {
                type_,
                name: p.name.flatten(),
                url: p.url.flatten(),
                state: p.state.flatten(),
                details: p.details.flatten(),
                platform: p.platform,
                application_id: p.application_id.flatten(),
                timestamps: p.timestamps,
                assets: p.assets,
                party: p.party,
                buttons: p.buttons,
                emoji,
                details_url: p.details_url,
                state_url: p.state_url,
                status_display_type: p.status_display_type,
                flags: p.flags,
                sync_id: p.sync_id.flatten(),
                session_id: p.session_id.flatten(),
                created_at,
            }
            .into(),
        }
    }
}

impl<'de> Deserialize<'de> for ActivityTypes {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        ActivityPayload::deserialize(d).map(Into::into)
    }
}
