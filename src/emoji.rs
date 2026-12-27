//! Custom emojis.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use serde::Deserialize;

use crate::abc::Snowflake;
use crate::asset::{Http, asset_mixin};
use crate::client::Client;
use crate::errors::{Error, Result};
use crate::http::HTTPClient;
use crate::internal::{self, JsonMap};
use crate::partial_emoji::emoji_url;
use crate::state::State;
use crate::user::{User, UserData};
use crate::utils::image_to_base64_data;
use crate::{Guild, PartialEmoji, Role};

/// What is stored about a custom emoji. Reach it through [`Emoji`], which dereferences to it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct EmojiData {
    /// The emoji's unique ID.
    #[serde(deserialize_with = "internal::id")]
    pub id: u64,
    /// The name of the emoji.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub name: String,
    /// Whether colons are needed around the name to use the emoji in the client.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub require_colons: bool,
    /// Whether the emoji is animated.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub animated: bool,
    /// Whether an integration such as Twitch manages the emoji.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub managed: bool,
    /// Whether the emoji can be used. It cannot if the guild lost the boosts for it.
    #[serde(default = "yes")]
    pub available: bool,
    /// The guild the emoji belongs to, or 0 if it belongs to the application.
    #[serde(skip)]
    pub guild_id: u64,
    #[serde(default, deserialize_with = "internal::ids")]
    pub(crate) roles: Box<[u64]>,
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    pub(crate) user: Option<Arc<UserData>>,
}

pub(crate) fn yes() -> bool {
    true
}

/// A custom emoji of a guild that the bot is in, or of the application.
///
/// Printing it gives the text that shows the emoji in a message.
#[derive(Clone)]
pub struct Emoji {
    pub(crate) state: State,
    pub(crate) data: Arc<EmojiData>,
}
handle!(Emoji => EmojiData);
asset_mixin!(Emoji);

impl Emoji {
    pub(crate) fn new(state: &State, guild_id: u64, mut data: EmojiData) -> Self {
        data.guild_id = guild_id;
        Self { state: state.clone(), data: Arc::new(data) }
    }

    /// Looks through the emojis of every guild in the cache.
    pub(crate) fn cached(state: &State, id: u64) -> Option<Self> {
        let guilds = state.cache.guilds.read();
        let data = guilds.values().find_map(|guild| guild.store.read().emojis.get(&id).cloned())?;
        Some(Self { state: state.clone(), data })
    }

    /// The address of the image.
    pub fn url(&self) -> String {
        emoji_url(self.id, self.animated)
    }

    fn connection(&self) -> Result<&HTTPClient> {
        Ok(&self.state.http)
    }

    /// The user who created the emoji. Only known for emojis from [`Guild::fetch_emoji`] and
    /// [`Guild::fetch_emojis`], and only with the `manage_expressions` permission.
    pub fn user(&self) -> Option<User> {
        self.data.user.as_ref().map(|user| User::new(&self.state, user.clone()))
    }

    /// The guild the emoji belongs to. `None` for emojis of the application.
    pub fn guild(&self) -> Option<Guild> {
        self.state.get_guild(self.guild_id)
    }

    /// The roles that may use the emoji. If this is empty, everyone may.
    pub fn roles(&self) -> Vec<Role> {
        let mut roles = self.guild().map(|guild| guild.roles()).unwrap_or_default();
        roles.retain(|role| self.data.roles.contains(&role.id));
        roles
    }

    /// Whether the bot can use the emoji in messages.
    pub fn is_usable(&self) -> bool {
        let Some(guild) = self.guild().filter(|guild| self.available && !guild.unavailable) else {
            return false;
        };
        if self.data.roles.is_empty() {
            return true;
        }
        let me = self.state.self_user().and_then(|user| guild.get_member(user.id));
        me.is_some_and(|me| self.data.roles.iter().any(|role| me.data.roles.contains(role)))
    }

    /// Whether the emoji belongs to the application and not to a guild.
    pub fn is_application_owned(&self) -> bool {
        self.guild_id == 0
    }

    /// Deletes the emoji. Needs the `manage_expressions` permission, except for emojis of the
    /// application.
    pub fn delete(&self) -> DeleteEmoji {
        DeleteEmoji::new(self.state.clone(), self.guild_id, self.id)
    }

    /// Changes the emoji and returns the new version. Needs the `manage_expressions` permission, except
    /// for emojis of the application.
    pub fn edit(&self) -> EditEmoji {
        EditEmoji::new(self.clone())
    }
}

impl fmt::Display for Emoji {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<{}:{}:{}>", if self.animated { "a" } else { "" }, self.name, self.id)
    }
}
impl fmt::Debug for Emoji {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<Emoji id={} name={:?} animated={} managed={}>",
            self.id, self.name, self.animated, self.managed
        )
    }
}
impl PartialEq<PartialEmoji> for Emoji {
    fn eq(&self, other: &PartialEmoji) -> bool {
        other.id == Some(self.id)
    }
}

/// The ID of the application, which is known once the client has logged in.
pub(crate) fn application_id(state: &State) -> Result<u64> {
    match state.application_id.load(Ordering::Relaxed) {
        0 => Err(Error::MissingApplicationID),
        id => Ok(id),
    }
}

builder! {
    /// The request made by [`Emoji::delete`] and [`Guild::delete_emoji`].
    pub struct DeleteEmoji => () {
        [state: State, guild_id: u64, emoji_id: u64],
        /// The reason shown in the audit log. Emojis of the application have none.
        reason: [into] String,
    }
}

impl DeleteEmoji {
    async fn run(self) -> Result<()> {
        if self.guild_id == 0 {
            let route = route!(DELETE "/applications/{application_id}/emojis/{emoji_id}",
                application_id = application_id(&self.state)?, emoji_id = self.emoji_id);
            return self.state.http.execute(route).await;
        }
        let route = route!(DELETE "/guilds/{guild_id}/emojis/{emoji_id}",
            guild_id = self.guild_id, emoji_id = self.emoji_id);
        self.state.http.execute(route.reason(self.reason)).await
    }
}

builder! {
    /// The request made by [`Emoji::edit`].
    pub struct EditEmoji => Emoji {
        [emoji: Emoji],
        /// Renames the emoji.
        name: [into] String,
        /// Sets the roles that may use the emoji. An empty list allows everyone. Has no effect on emojis
        /// of the application.
        roles: [ids] u64,
        /// The reason shown in the audit log. Emojis of the application have none.
        reason: [into] String,
    }
}

impl EditEmoji {
    async fn run(self) -> Result<Emoji> {
        let Emoji { state, data } = self.emoji;
        let mut payload = JsonMap::new();
        payload.opt("name", &self.name);
        let request = if data.guild_id == 0 {
            route!(PATCH "/applications/{application_id}/emojis/{emoji_id}",
                application_id = application_id(&state)?, emoji_id = data.id)
            .body(payload)
        } else {
            payload.opt("roles", &self.roles.map(internal::id_strings));
            route!(PATCH "/guilds/{guild_id}/emojis/{emoji_id}", guild_id = data.guild_id, emoji_id = data.id)
                .body(payload)
                .reason(self.reason)
        };
        let new = state.http.request(request).await?;
        Ok(Emoji::new(&state, data.guild_id, new))
    }
}

builder! {
    /// The request made by [`Guild::create_custom_emoji`].
    pub struct CreateCustomEmoji => Emoji {
        [guild: Guild, name: String, image: Result<String>],
        /// Sets the roles that may use the emoji. By default everyone may.
        roles: [ids] u64,
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl CreateCustomEmoji {
    async fn run(self) -> Result<Emoji> {
        let mut payload = JsonMap::new();
        payload
            .put("name", self.name)
            .put("image", self.image?)
            .put("roles", internal::id_strings(self.roles.unwrap_or_default()));
        let guild = self.guild;
        let route = route!(POST "/guilds/{guild_id}/emojis", guild_id = guild.id);
        let data = guild.state.http.request(route.body(payload).reason(self.reason)).await?;
        let emoji = Emoji::new(&guild.state, guild.id, data);
        if guild.state.options.read().intents.expressions {
            guild.store.write().emojis.insert(emoji.id, emoji.data.clone());
        }
        Ok(emoji)
    }
}

/// The emojis of a guild.
impl Guild {
    /// The custom emojis in the cache, oldest first. Needs the `expressions` intent.
    pub fn emojis(&self) -> Vec<Emoji> {
        let mut emojis: Vec<_> = self
            .store
            .read()
            .emojis
            .values()
            .map(|data| Emoji { state: self.state.clone(), data: data.clone() })
            .collect();
        emojis.sort_by_key(|emoji| emoji.id);
        emojis
    }

    /// Looks up a custom emoji in the cache. Needs the `expressions` intent.
    pub fn get_emoji(&self, emoji_id: u64) -> Option<Emoji> {
        let data = self.store.read().emojis.get(&emoji_id).cloned()?;
        Some(Emoji { state: self.state.clone(), data })
    }

    /// Fetches all custom emojis from Discord.
    pub async fn fetch_emojis(&self) -> Result<Vec<Emoji>> {
        let route = route!(GET "/guilds/{guild_id}/emojis", guild_id = self.id);
        let data: Vec<EmojiData> = self.state.http.request(route).await?;
        Ok(data.into_iter().map(|data| Emoji::new(&self.state, self.id, data)).collect())
    }

    /// Fetches a custom emoji from Discord.
    pub async fn fetch_emoji(&self, emoji_id: u64) -> Result<Emoji> {
        let route = route!(GET "/guilds/{guild_id}/emojis/{emoji_id}", guild_id = self.id, emoji_id);
        Ok(Emoji::new(&self.state, self.id, self.state.http.request(route).await?))
    }

    /// Creates a custom emoji from the bytes of a PNG, JPEG, GIF or WebP image. Needs the
    /// `create_expressions` permission.
    pub fn create_custom_emoji(&self, name: impl Into<String>, image: impl AsRef<[u8]>) -> CreateCustomEmoji {
        CreateCustomEmoji::new(self.clone(), name.into(), image_to_base64_data(image.as_ref()))
    }

    /// Deletes a custom emoji. Needs the `manage_expressions` permission.
    pub fn delete_emoji(&self, emoji: impl Snowflake) -> DeleteEmoji {
        DeleteEmoji::new(self.state.clone(), self.id, emoji.id())
    }
}

/// Emojis.
impl Client {
    /// The custom emojis of all guilds in the cache. Needs the `expressions` intent.
    pub fn emojis(&self) -> Vec<Emoji> {
        self.guilds().iter().flat_map(Guild::emojis).collect()
    }

    /// Looks up a custom emoji in the cache. Needs the `expressions` intent.
    pub fn get_emoji(&self, id: u64) -> Option<Emoji> {
        Emoji::cached(&self.state, id)
    }

    /// Creates an emoji that belongs to the application, from the bytes of a PNG, JPEG, GIF or WebP image.
    /// The bot can use it everywhere.
    pub async fn create_application_emoji(
        &self,
        name: impl Into<String>,
        image: impl AsRef<[u8]>,
    ) -> Result<Emoji> {
        let route = route!(POST "/applications/{application_id}/emojis",
            application_id = application_id(&self.state)?);
        let mut payload = JsonMap::new();
        payload.put("name", name.into()).put("image", image_to_base64_data(image.as_ref())?);
        Ok(Emoji::new(&self.state, 0, self.state.http.request(route.body(payload)).await?))
    }

    /// Fetches an emoji of the application.
    pub async fn fetch_application_emoji(&self, emoji_id: u64) -> Result<Emoji> {
        let route = route!(GET "/applications/{application_id}/emojis/{emoji_id}",
            application_id = application_id(&self.state)?, emoji_id);
        Ok(Emoji::new(&self.state, 0, self.state.http.request(route).await?))
    }

    /// Fetches all emojis of the application.
    pub async fn fetch_application_emojis(&self) -> Result<Vec<Emoji>> {
        #[derive(Deserialize)]
        struct Emojis {
            items: Vec<EmojiData>,
        }
        let route = route!(GET "/applications/{application_id}/emojis",
            application_id = application_id(&self.state)?);
        let data: Emojis = self.state.http.request(route).await?;
        Ok(data.items.into_iter().map(|data| Emoji::new(&self.state, 0, data)).collect())
    }
}

/// discord.py's `Union[Emoji, PartialEmoji, str]`: any emoji, as used by reactions.
///
/// Methods that need an emoji accept everything this can be made from: text such as `"🍞"` or
/// `"<:name:id>"`, an [`Emoji`], a [`PartialEmoji`] or a [`Reaction`](crate::Reaction).
///
/// ```
/// # fn f(reaction: discord::Reaction) {
/// if reaction.emoji == "👍" {
///     println!("Someone liked it");
/// }
/// # }
/// ```
#[derive(Clone, Debug)]
pub enum EmojiInputType {
    /// A custom emoji that is in the cache.
    Emoji(Emoji),
    /// A custom emoji that is not.
    PartialEmoji(PartialEmoji),
    /// A Unicode emoji, or the text form of a custom one.
    Str(String),
}

impl EmojiInputType {
    /// Finds the best form of an emoji that Discord sent.
    pub(crate) fn resolve(state: &State, emoji: &PartialEmoji) -> Self {
        let Some(id) = emoji.id else { return Self::Str(emoji.name.clone()) };
        match Emoji::cached(state, id) {
            Some(emoji) => Self::Emoji(emoji),
            None => Self::PartialEmoji(PartialEmoji { http: Http::from(&state.http), ..emoji.clone() }),
        }
    }

    /// The form that reaction routes use.
    pub(crate) fn as_reaction(&self) -> String {
        match self {
            Self::Emoji(emoji) => format!("{}:{}", emoji.name, emoji.id),
            Self::PartialEmoji(emoji) => emoji.as_reaction(),
            // No emoji has these characters, so `<:name:id>` works too.
            Self::Str(text) => text.trim_matches(['<', '>']).to_owned(),
        }
    }

    /// Custom emojis are the same if their IDs are, others if their text is.
    fn key(&self) -> std::result::Result<u64, &str> {
        match self {
            Self::Emoji(emoji) => Ok(emoji.id),
            Self::PartialEmoji(emoji) => emoji.id.ok_or(&emoji.name),
            Self::Str(text) => Err(text),
        }
    }
}

impl fmt::Display for EmojiInputType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Emoji(emoji) => emoji.fmt(f),
            Self::PartialEmoji(emoji) => emoji.fmt(f),
            Self::Str(text) => f.write_str(text),
        }
    }
}
impl PartialEq for EmojiInputType {
    fn eq(&self, other: &Self) -> bool {
        self.key() == other.key()
    }
}
impl Eq for EmojiInputType {}
impl Hash for EmojiInputType {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.key().hash(state);
    }
}
impl PartialEq<str> for EmojiInputType {
    fn eq(&self, other: &str) -> bool {
        self.key() == Err(other)
    }
}
impl PartialEq<&str> for EmojiInputType {
    fn eq(&self, other: &&str) -> bool {
        *self == **other
    }
}
impl PartialEq<Emoji> for EmojiInputType {
    fn eq(&self, other: &Emoji) -> bool {
        self.key() == Ok(other.id)
    }
}
impl PartialEq<PartialEmoji> for EmojiInputType {
    fn eq(&self, other: &PartialEmoji) -> bool {
        self.key() == other.id.ok_or(&other.name)
    }
}

impl From<Emoji> for EmojiInputType {
    fn from(emoji: Emoji) -> Self {
        Self::Emoji(emoji)
    }
}
impl From<PartialEmoji> for EmojiInputType {
    fn from(emoji: PartialEmoji) -> Self {
        Self::PartialEmoji(emoji)
    }
}
impl From<String> for EmojiInputType {
    fn from(emoji: String) -> Self {
        Self::Str(emoji)
    }
}
impl From<&str> for EmojiInputType {
    fn from(emoji: &str) -> Self {
        Self::Str(emoji.to_owned())
    }
}
impl From<char> for EmojiInputType {
    fn from(emoji: char) -> Self {
        Self::Str(emoji.into())
    }
}
macro_rules! from_reference {
    ($($t:ty),*) => { $( impl From<&$t> for EmojiInputType {
        fn from(emoji: &$t) -> Self { emoji.clone().into() }
    } )* };
}
from_reference!(Emoji, PartialEmoji, String, EmojiInputType);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::image_mime_type;

    #[test]
    fn images_become_data_uris() {
        assert_eq!(image_to_base64_data(b"\x89PNG\r\n\x1a\n").unwrap(), "data:image/png;base64,iVBORw0KGgo=");
        for (start, mime) in [
            (&b"\xff\xd8\xff"[..], "image/jpeg"),
            (b"123456Exif", "image/jpeg"),
            (b"GIF89a", "image/gif"),
            (b"RIFF1234WEBP", "image/webp"),
        ] {
            assert_eq!(image_mime_type(start), Some(mime));
        }
        assert_eq!(image_to_base64_data(b"BM").unwrap_err().to_string(), "Unsupported image type given");
    }

    #[test]
    fn emojis_compare_by_what_identifies_them() {
        let custom = EmojiInputType::from(PartialEmoji::new("a").id(5));
        assert_eq!(custom, PartialEmoji::new("b").id(5));
        assert_eq!(EmojiInputType::from("🍞"), PartialEmoji::new("🍞"));
        assert!(EmojiInputType::from('🍞') == "🍞" && custom != "a");
        assert_eq!(custom.as_reaction(), "a:5");
        assert_eq!(EmojiInputType::from("<:x:123>").as_reaction(), ":x:123");
        assert_eq!(custom.to_string(), "<:a:5>");
    }
}
