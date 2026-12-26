//! Embeds.

use serde::{Deserialize, Serialize};

use crate::colour::Colour;
use crate::flags::EmbedFlags;
use crate::internal::{lenient, nullable};
use crate::utils::DateTime;

macro_rules! part {
    ($(#[$m:meta])* $name:ident { $( $(#[$fm:meta])* $f:ident: $t:ty ),* $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
        #[serde(default)]
        pub struct $name { $( $(#[$fm])* #[serde(skip_serializing_if = "Option::is_none")] pub $f: Option<$t>, )* }
        impl $name {
            #[allow(dead_code)]
            fn is_empty(&self) -> bool { *self == Self::default() }
        }
    };
}

part! {
    /// The footer of an [`Embed`].
    EmbedFooter {
        /// The text, up to 2048 characters.
        text: String,
        /// The address of the icon.
        icon_url: String,
        /// A proxied address of the icon.
        proxy_icon_url: String,
    }
}
part! {
    /// An image, thumbnail or video of an [`Embed`].
    EmbedMedia {
        /// The address of the media.
        url: String,
        /// A proxied address of the media.
        proxy_url: String,
        /// The height in pixels.
        height: u32,
        /// The width in pixels.
        width: u32,
    }
}
part! {
    /// The provider of an [`Embed`].
    EmbedProvider {
        /// The name of the provider.
        name: String,
        /// The address of the provider.
        url: String,
    }
}
part! {
    /// The author of an [`Embed`].
    EmbedAuthor {
        /// The name, up to 256 characters.
        name: String,
        /// Where the name links to.
        url: String,
        /// The address of the icon.
        icon_url: String,
        /// A proxied address of the icon.
        proxy_icon_url: String,
    }
}

impl EmbedFooter {
    /// A footer with text. An empty text is left out.
    pub fn new(text: impl ToString) -> Self {
        Self { text: Some(text.to_string()).filter(|t| !t.is_empty()), ..Self::default() }
    }
    /// Sets the address of the icon.
    #[must_use]
    pub fn icon_url(mut self, url: impl ToString) -> Self {
        self.icon_url = Some(url.to_string());
        self
    }
}
impl<T: ToString> From<T> for EmbedFooter {
    fn from(text: T) -> Self {
        Self::new(text)
    }
}

impl EmbedAuthor {
    /// An author with a name.
    pub fn new(name: impl ToString) -> Self {
        Self { name: Some(name.to_string()), ..Self::default() }
    }
    /// Sets where the name links to.
    #[must_use]
    pub fn url(mut self, url: impl ToString) -> Self {
        self.url = Some(url.to_string());
        self
    }
    /// Sets the address of the icon.
    #[must_use]
    pub fn icon_url(mut self, url: impl ToString) -> Self {
        self.icon_url = Some(url.to_string());
        self
    }
}
impl<T: ToString> From<T> for EmbedAuthor {
    fn from(name: T) -> Self {
        Self::new(name)
    }
}

/// A name and value shown in an [`Embed`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EmbedField {
    /// The name, up to 256 characters.
    pub name: String,
    /// The value, up to 1024 characters.
    pub value: String,
    /// Whether the field is shown next to others.
    pub inline: bool,
}

/// A rich embed.
///
/// ```
/// use discord::{Colour, Embed, EmbedFooter};
///
/// let embed = Embed::new()
///     .title("Weather")
///     .description("Sunny")
///     .colour(Colour::blurple())
///     .add_field("Wind", "3 km/h")
///     .add_field("Forecast", "More sun")
///     .inline(false)
///     .set_footer(EmbedFooter::new("Source: window").icon_url("https://example.com/sun.png"));
/// assert_eq!(embed.fields.len(), 2);
/// ```
///
/// Every part is also a public field that can be read and assigned.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Embed {
    /// The title, up to 256 characters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The type, which is `rich` for embeds sent by bots.
    #[serde(rename = "type", deserialize_with = "nullable")]
    pub type_: EmbedType,
    /// The description, up to 4096 characters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Where the title links to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The time shown next to the footer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<DateTime>,
    /// The colour of the bar on the left.
    #[serde(rename = "color", with = "raw_colour", skip_serializing_if = "Option::is_none")]
    pub colour: Option<Colour>,
    /// The footer.
    #[serde(deserialize_with = "nullable", skip_serializing_if = "EmbedFooter::is_empty")]
    pub footer: EmbedFooter,
    /// The large image.
    #[serde(deserialize_with = "nullable", skip_serializing_if = "EmbedMedia::is_empty")]
    pub image: EmbedMedia,
    /// The small image on the right.
    #[serde(deserialize_with = "nullable", skip_serializing_if = "EmbedMedia::is_empty")]
    pub thumbnail: EmbedMedia,
    /// The video. Only Discord can set this.
    #[serde(deserialize_with = "nullable", skip_serializing)]
    pub video: EmbedMedia,
    /// The provider. Only Discord can set this.
    #[serde(deserialize_with = "nullable", skip_serializing)]
    pub provider: EmbedProvider,
    /// The author.
    #[serde(deserialize_with = "nullable", skip_serializing_if = "EmbedAuthor::is_empty")]
    pub author: EmbedAuthor,
    /// The fields, up to 25.
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<EmbedField>,
    #[serde(skip_serializing)]
    flags: Option<u64>,
}

str_enum! {
    /// The type of an [`Embed`]. Discord considers it deprecated.
    display value;
    pub enum EmbedType {
        /// A regular embed.
        Rich = "rich" => "rich",
        /// An image.
        Image = "image" => "image",
        /// A video.
        Video = "video" => "video",
        /// An animated image shown as a video.
        Gifv = "gifv" => "gifv",
        /// An article.
        Article = "article" => "article",
        /// A link.
        Link = "link" => "link",
        /// The result of a poll.
        PollResult = "poll_result" => "poll_result",
    }
}

mod raw_colour {
    use super::Colour;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub(super) fn serialize<S: Serializer>(colour: &Option<Colour>, s: S) -> Result<S::Ok, S::Error> {
        colour.map(|c| c.value).serialize(s)
    }
    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Colour>, D::Error> {
        Ok(Option::<u32>::deserialize(d)?.map(Colour::new))
    }
}

impl Embed {
    /// An empty embed.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the title.
    #[must_use]
    pub fn title(mut self, title: impl ToString) -> Self {
        self.title = Some(title.to_string());
        self
    }

    /// Sets the description.
    #[must_use]
    pub fn description(mut self, description: impl ToString) -> Self {
        self.description = Some(description.to_string());
        self
    }

    /// Sets where the title links to.
    #[must_use]
    pub fn url(mut self, url: impl ToString) -> Self {
        self.url = Some(url.to_string());
        self
    }

    /// Sets the timestamp.
    #[must_use]
    pub fn timestamp(mut self, timestamp: DateTime) -> Self {
        self.timestamp = Some(timestamp);
        self
    }

    /// Sets the colour, from a [`Colour`] or `0xRRGGBB`.
    #[must_use]
    pub fn colour(mut self, colour: impl Into<Colour>) -> Self {
        self.colour = Some(colour.into());
        self
    }

    /// An alias for [`colour`](Self::colour).
    #[must_use]
    pub fn color(self, color: impl Into<Colour>) -> Self {
        self.colour(color)
    }

    /// The flags that Discord set on the embed.
    pub fn flags(&self) -> EmbedFlags {
        EmbedFlags::from_value(self.flags.unwrap_or(0))
    }

    /// Sets the footer, from text or an [`EmbedFooter`].
    #[must_use]
    pub fn set_footer(mut self, footer: impl Into<EmbedFooter>) -> Self {
        self.footer = footer.into();
        self
    }

    /// Removes the footer.
    #[must_use]
    pub fn remove_footer(mut self) -> Self {
        self.footer = EmbedFooter::default();
        self
    }

    /// Sets the image. Pass `None` to remove it.
    #[must_use]
    pub fn set_image(mut self, url: impl crate::utils::IntoNullable<String>) -> Self {
        self.image = EmbedMedia { url: url.into_nullable(), ..Default::default() };
        self
    }

    /// Sets the thumbnail. Pass `None` to remove it.
    #[must_use]
    pub fn set_thumbnail(mut self, url: impl crate::utils::IntoNullable<String>) -> Self {
        self.thumbnail = EmbedMedia { url: url.into_nullable(), ..Default::default() };
        self
    }

    /// Sets the author, from a name or an [`EmbedAuthor`].
    #[must_use]
    pub fn set_author(mut self, author: impl Into<EmbedAuthor>) -> Self {
        self.author = author.into();
        self
    }

    /// Removes the author.
    #[must_use]
    pub fn remove_author(mut self) -> Self {
        self.author = EmbedAuthor::default();
        self
    }

    /// Adds a field, which is inline unless followed by `.inline(false)`.
    #[must_use]
    pub fn add_field(mut self, name: impl ToString, value: impl ToString) -> Self {
        self.fields.push(EmbedField { name: name.to_string(), value: value.to_string(), inline: true });
        self
    }

    /// Changes whether the most recently added field is inline.
    #[must_use]
    pub fn inline(mut self, inline: bool) -> Self {
        if let Some(field) = self.fields.last_mut() {
            field.inline = inline;
        }
        self
    }

    /// Inserts a field before the one at `index`, or at the end if there is none.
    #[must_use]
    pub fn insert_field_at(
        mut self,
        index: usize,
        name: impl ToString,
        value: impl ToString,
        inline: bool,
    ) -> Self {
        let field = EmbedField { name: name.to_string(), value: value.to_string(), inline };
        self.fields.insert(index.min(self.fields.len()), field);
        self
    }

    /// Replaces the field at `index`. Fails if there is none.
    pub fn set_field_at(
        mut self,
        index: usize,
        name: impl ToString,
        value: impl ToString,
        inline: bool,
    ) -> crate::Result<Self> {
        let field =
            self.fields.get_mut(index).ok_or_else(|| crate::Error::value("field index out of range"))?;
        *field = EmbedField { name: name.to_string(), value: value.to_string(), inline };
        Ok(self)
    }

    /// Removes the field at `index`. Does nothing if there is none.
    #[must_use]
    pub fn remove_field(mut self, index: usize) -> Self {
        if index < self.fields.len() {
            self.fields.remove(index);
        }
        self
    }

    /// Removes all fields.
    #[must_use]
    pub fn clear_fields(mut self) -> Self {
        self.fields.clear();
        self
    }

    /// Converts from Discord's JSON. Unknown keys are ignored.
    pub fn from_dict(data: &serde_json::Value) -> crate::Result<Self> {
        Ok(serde_json::from_str(&data.to_string())?)
    }

    /// Converts to Discord's JSON.
    pub fn to_dict(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or_default()
    }

    /// The number of characters that count towards the limit of 6000.
    pub fn len(&self) -> usize {
        let count = |text: &Option<String>| text.as_deref().map_or(0, |t| t.chars().count());
        count(&self.title)
            + count(&self.description)
            + count(&self.footer.text)
            + count(&self.author.name)
            + self.fields.iter().map(|f| f.name.chars().count() + f.value.chars().count()).sum::<usize>()
    }

    /// Whether the embed has nothing to show.
    pub fn is_empty(&self) -> bool {
        *self == Self { type_: self.type_, flags: self.flags, ..Self::default() }
    }
}
