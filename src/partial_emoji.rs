//! Emojis of which only the basics are known, and downloading things from Discord's CDN.

use std::fmt;
use std::hash::{Hash, Hasher};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::asset::{Http, asset_mixin};
use crate::client::Client;
use crate::errors::{Error, Result};
use crate::http::HTTPClient;
use crate::internal::{self, JsonMap};
use crate::utils::{DateTime, snowflake_time};
use crate::{Asset, Emoji, EmojiInputType};

/// An emoji of which only the basics are known: a custom emoji that the bot may not have access to, or
/// a Unicode emoji. Those have no ID.
///
/// ```
/// use discord::PartialEmoji;
/// let bread = PartialEmoji::new("🍞");
/// let custom = PartialEmoji::new("party").id(80351110224678912).animated(true);
/// assert_eq!(custom.to_string(), "<a:party:80351110224678912>");
/// assert_eq!(PartialEmoji::from_str("<a:party:80351110224678912>"), custom);
/// ```
#[derive(Clone, Default, Deserialize)]
pub struct PartialEmoji {
    /// The name, or the emoji itself if it is a Unicode emoji. Empty if a custom emoji was deleted.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub name: String,
    /// Whether the emoji is animated.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub animated: bool,
    /// The ID of a custom emoji.
    #[serde(default, deserialize_with = "internal::opt_id")]
    pub id: Option<u64>,
    #[serde(skip)]
    pub(crate) http: Http,
}

impl PartialEmoji {
    /// Creates an emoji. Without an [`id`](Self::id) it is a Unicode emoji.
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into(), ..Self::default() }
    }

    /// Sets whether the emoji is animated.
    #[must_use]
    pub fn animated(mut self, animated: bool) -> Self {
        self.animated = animated;
        self
    }

    /// Sets the ID, which makes it a custom emoji.
    #[must_use]
    pub fn id(mut self, id: u64) -> Self {
        self.id = Some(id);
        self
    }

    /// Connects the emoji to a client, so that its image can be downloaded.
    #[must_use]
    pub fn with_state(mut self, client: &Client) -> Self {
        self.http = Http::from(&client.state.http);
        self
    }

    /// Reads an emoji from Discord's JSON. Whatever is missing is left empty.
    pub fn from_dict(data: &Value) -> Self {
        serde_json::from_value(data.clone()).unwrap_or_default()
    }

    /// Reads a custom emoji from the forms `a:name:id`, `<a:name:id>`, `name:id` and `<:name:id>`. Any
    /// other text is taken for a Unicode emoji. Never fails.
    ///
    /// To download the image afterwards, add [`with_state`](Self::with_state).
    #[allow(clippy::should_implement_trait)] // the name is discord.py's
    pub fn from_str(value: &str) -> Self {
        let rest = value.strip_prefix('<').unwrap_or(value);
        let candidates =
            [(rest.strip_prefix("a:"), true), (rest.strip_prefix(':'), false), (Some(rest), false)];
        for (text, animated) in candidates {
            let Some((name, tail)) = text.and_then(|text| text.split_once(':')) else { continue };
            if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                continue;
            }
            let digits = tail.bytes().take(20).take_while(u8::is_ascii_digit).count();
            if digits >= 13
                && let Ok(id) = tail[..digits].parse()
            {
                return Self::new(name).id(id).animated(animated);
            }
        }
        Self::new(value)
    }

    /// Converts to Discord's JSON.
    pub fn to_dict(&self) -> Value {
        let mut payload = JsonMap::new();
        payload.put("id", self.id.map(|id| id.to_string())).put("name", &self.name);
        if self.animated {
            payload.put("animated", true);
        }
        payload.into()
    }

    /// Whether this is a custom emoji.
    pub fn is_custom_emoji(&self) -> bool {
        self.id.is_some()
    }

    /// Whether this is a Unicode emoji.
    pub fn is_unicode_emoji(&self) -> bool {
        self.id.is_none()
    }

    /// When the emoji was created, or `None` for a Unicode emoji.
    pub fn created_at(&self) -> Option<DateTime> {
        self.id.map(snowflake_time)
    }

    /// The address of the image. Empty for a Unicode emoji.
    pub fn url(&self) -> String {
        self.id.map_or_else(String::new, |id| emoji_url(id, self.animated))
    }

    /// The form that reaction routes use.
    pub(crate) fn as_reaction(&self) -> String {
        self.id.map_or_else(|| self.name.clone(), |id| format!("{}:{id}", self.name))
    }

    fn connection(&self) -> Result<&HTTPClient> {
        if self.is_unicode_emoji() {
            return Err(Error::value("PartialEmoji is not a custom emoji"));
        }
        self.http.get()
    }
}
asset_mixin!(PartialEmoji);

pub(crate) fn emoji_url(id: u64, animated: bool) -> String {
    let end = if animated { "webp?animated=true" } else { "png" };
    format!("{}/emojis/{id}.{end}", Asset::BASE)
}

impl fmt::Display for PartialEmoji {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // An empty name would not render in the client.
        let name = if self.name.is_empty() { "_" } else { &self.name };
        match self.id {
            None => f.write_str(name),
            Some(id) => write!(f, "<{}:{name}:{id}>", if self.animated { "a" } else { "" }),
        }
    }
}
impl fmt::Debug for PartialEmoji {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<PartialEmoji animated={} name={:?} id={:?}>", self.animated, self.name, self.id)
    }
}
/// Custom emojis are equal if they have the same ID, Unicode emojis if they have the same name.
impl PartialEq for PartialEmoji {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && (self.id.is_some() || self.name == other.name)
    }
}
impl Eq for PartialEmoji {}
impl Hash for PartialEmoji {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self.id {
            Some(id) => id.hash(state),
            None => self.name.hash(state),
        }
    }
}
impl PartialEq<Emoji> for PartialEmoji {
    fn eq(&self, other: &Emoji) -> bool {
        self.id == Some(other.id)
    }
}
impl Serialize for PartialEmoji {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        self.to_dict().serialize(s)
    }
}

impl From<&str> for PartialEmoji {
    fn from(value: &str) -> Self {
        Self::from_str(value)
    }
}
impl From<String> for PartialEmoji {
    fn from(value: String) -> Self {
        Self::from_str(&value)
    }
}
impl From<&String> for PartialEmoji {
    fn from(value: &String) -> Self {
        Self::from_str(value)
    }
}
impl From<&PartialEmoji> for PartialEmoji {
    fn from(value: &PartialEmoji) -> Self {
        value.clone()
    }
}
impl From<&Emoji> for PartialEmoji {
    fn from(emoji: &Emoji) -> Self {
        let http = Http::from(&emoji.state.http);
        Self { name: emoji.name.clone(), animated: emoji.animated, id: Some(emoji.id), http }
    }
}
impl From<Emoji> for PartialEmoji {
    fn from(emoji: Emoji) -> Self {
        Self::from(&emoji)
    }
}
impl From<&EmojiInputType> for PartialEmoji {
    fn from(emoji: &EmojiInputType) -> Self {
        match emoji {
            EmojiInputType::Emoji(emoji) => emoji.into(),
            EmojiInputType::PartialEmoji(emoji) => emoji.clone(),
            EmojiInputType::Str(text) => Self::from_str(text),
        }
    }
}
impl From<EmojiInputType> for PartialEmoji {
    fn from(emoji: EmojiInputType) -> Self {
        Self::from(&emoji)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_str_reads_every_form() {
        let id = 1234567890123;
        for (text, expected) in [
            ("<:name:1234567890123>", PartialEmoji::new("name").id(id)),
            ("<a:name:1234567890123>", PartialEmoji::new("name").id(id).animated(true)),
            ("a:name:1234567890123", PartialEmoji::new("name").id(id).animated(true)),
            (":name:1234567890123", PartialEmoji::new("name").id(id)),
            ("na_me2:1234567890123 and more", PartialEmoji::new("na_me2").id(id)),
            // Not an animation prefix but an emoji called "a".
            ("a:1234567890123", PartialEmoji::new("a").id(id)),
            // Not IDs: too short, too large for a snowflake, not a number.
            ("name:123", PartialEmoji::new("name:123")),
            ("name:99999999999999999999", PartialEmoji::new("name:99999999999999999999")),
            ("a:b:c", PartialEmoji::new("a:b:c")),
            ("🍞", PartialEmoji::new("🍞")),
            ("", PartialEmoji::new("")),
        ] {
            let emoji = PartialEmoji::from_str(text);
            assert_eq!(
                (emoji.name, emoji.id, emoji.animated),
                (expected.name, expected.id, expected.animated),
                "{text}"
            );
        }
    }

    #[test]
    fn text_json_and_comparison() {
        let custom = PartialEmoji::new("x").id(80351110224678912).animated(true);
        assert_eq!(custom.to_string(), "<a:x:80351110224678912>");
        assert_eq!(PartialEmoji::new("").id(5).to_string(), "<:_:5>");
        assert_eq!(custom.url(), "https://cdn.discordapp.com/emojis/80351110224678912.webp?animated=true");
        assert!(custom.is_custom_emoji() && !custom.is_unicode_emoji());
        assert_eq!(custom.created_at().unwrap().timestamp(), 1439227597);
        let json = serde_json::json!({ "id": "80351110224678912", "name": "x", "animated": true });
        assert_eq!(custom.to_dict(), json);
        assert_eq!(PartialEmoji::from_dict(&json), custom);
        // The name of a custom emoji does not matter, that of a Unicode emoji does.
        assert_eq!(custom, PartialEmoji::new("renamed").id(80351110224678912));
        assert_ne!(PartialEmoji::new("🍞"), PartialEmoji::new("🥐"));
        let bread = PartialEmoji::from_dict(&serde_json::json!({ "id": null, "name": "🍞" }));
        assert_eq!((bread.url(), bread.created_at()), (String::new(), None));
        assert_eq!(bread.to_dict(), serde_json::json!({ "id": null, "name": "🍞" }));
    }

    #[tokio::test]
    async fn only_custom_emojis_with_a_client_can_be_downloaded() {
        let error = PartialEmoji::new("🍞").read().await.unwrap_err();
        assert!(matches!(&error, Error::ValueError(m) if m == "PartialEmoji is not a custom emoji"));
        let error = PartialEmoji::new("x").id(5).to_file().await.unwrap_err();
        assert_eq!(error.to_string(), "Invalid state (no ConnectionState provided)");
    }
}
