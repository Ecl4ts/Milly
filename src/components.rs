//! Components as Discord describes them, ported from `discord.components`. The ones to build messages with
//! are in [`ui`](crate::ui).

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};
use serde_json::value::RawValue;
use serde_json::{Value, json};

use crate::Result;
use crate::asset::{Http, asset_mixin};
use crate::colour::Colour;
use crate::enums::{
    ButtonStyle, ChannelType, ComponentType, MediaItemLoadingState, SelectDefaultValueType, SeparatorSpacing,
    TextStyle,
};
use crate::file::File;
use crate::flags::AttachmentFlags;
use crate::http::HTTPClient;
use crate::internal;
use crate::partial_emoji::PartialEmoji;

fn yes() -> bool {
    true
}
fn one() -> u32 {
    1
}
fn is_empty(text: &Option<String>) -> bool {
    text.as_deref().is_none_or(str::is_empty)
}

/// Declares the kinds of components, and [`Component`] with a variant for each.
macro_rules! components {
    ($($(#[$meta:meta])* $variant:ident($name:ident) = $($number:literal)|+ {
        $($(#[$field_meta:meta])* pub $field:ident: $type:ty,)*
    })*) => {
        $(
            $(#[$meta])*
            #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
            #[non_exhaustive]
            pub struct $name {
                $($(#[$field_meta])* pub $field: $type,)*
                /// The number that identifies the component in its message.
                #[serde(default, skip_serializing_if = "Option::is_none")]
                pub id: Option<i32>,
            }

            impl From<$name> for Component {
                fn from(component: $name) -> Self {
                    Self::$variant(component)
                }
            }
        )*

        /// Any component of a message or modal.
        ///
        /// Kinds that this version does not know are left out of messages.
        #[derive(Clone, Debug, PartialEq)]
        #[non_exhaustive]
        pub enum Component {
            $($(#[$meta])* $variant($name),)*
        }

        impl Component {
            /// The number that identifies the component in its message.
            pub fn id(&self) -> Option<i32> {
                match self {
                    $(Self::$variant(component) => component.id,)*
                }
            }

            /// Converts to Discord's JSON.
            pub fn to_dict(&self) -> Value {
                match self {
                    $(Self::$variant(component) => component.to_dict(),)*
                }
            }

            fn from_text(kind: i32, text: &str) -> serde_json::Result<Self> {
                Ok(match kind {
                    $($($number)|+ => Self::$variant(serde_json::from_str(text)?),)*
                    _ => return Err(serde_json::Error::custom(format_args!("unknown component type {kind}"))),
                })
            }
        }
    };
}

/// Gives components with a fixed type `type_` and `to_dict`.
macro_rules! fixed_types {
    ($($name:ident = $type:ident,)*) => {
        $(impl $name {
            /// The type of the component.
            pub fn type_(&self) -> ComponentType {
                ComponentType::$type
            }

            /// Converts to Discord's JSON.
            pub fn to_dict(&self) -> Value {
                let mut dict = json!(self);
                dict["type"] = json!(self.type_());
                dict
            }
        })*
    };
}

components! {
    /// A row of buttons, or with one select menu.
    ActionRow(ActionRow) = 1 {
        /// The components in the row.
        #[serde(rename = "components", default, deserialize_with = "internal::lenient")]
        pub children: Vec<Component>,
    }

    /// A button. To make one, use [`ui::Button`](crate::ui::Button).
    Button(Button) = 2 {
        /// The style of the button.
        pub style: ButtonStyle,
        /// The ID that the button's interactions have. Link and premium buttons have none.
        #[serde(default, skip_serializing_if = "is_empty")]
        pub custom_id: Option<String>,
        /// The address that the button leads to.
        #[serde(default, skip_serializing_if = "is_empty")]
        pub url: Option<String>,
        /// Whether the button is greyed out.
        #[serde(default)]
        pub disabled: bool,
        /// The text on the button.
        #[serde(default, skip_serializing_if = "is_empty")]
        pub label: Option<String>,
        /// The emoji on the button.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub emoji: Option<PartialEmoji>,
        /// The SKU that the button offers.
        #[serde(default, deserialize_with = "internal::opt_id", serialize_with = "id_text",
            skip_serializing_if = "Option::is_none")]
        pub sku_id: Option<u64>,
    }

    /// A select menu of any type. To make one, use [`ui::Select`](crate::ui::Select) or its relatives.
    SelectMenu(SelectMenu) = 3 | 5 | 6 | 7 | 8 {
        /// What can be selected: a `ComponentType` such as `Select` or `UserSelect`.
        #[serde(rename = "type")]
        pub type_: ComponentType,
        /// The ID that the menu's interactions have.
        pub custom_id: String,
        /// The text shown when nothing is selected.
        #[serde(default, skip_serializing_if = "is_empty")]
        pub placeholder: Option<String>,
        /// The least number of items to select, from 0 to 25.
        #[serde(default = "one")]
        pub min_values: u32,
        /// The greatest number of items to select, from 1 to 25.
        #[serde(default = "one")]
        pub max_values: u32,
        /// Whether something has to be selected. Only for menus in modals.
        #[serde(default)]
        pub required: bool,
        /// The options to select from, in menus of type `ComponentType::Select`.
        #[serde(default, deserialize_with = "internal::lenient", skip_serializing_if = "Vec::is_empty")]
        pub options: Vec<SelectOption>,
        /// Whether the menu is greyed out.
        #[serde(default)]
        pub disabled: bool,
        /// The types of channels to select from, in menus of type `ComponentType::ChannelSelect`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub channel_types: Vec<ChannelType>,
        /// What is selected at first, in menus for users, roles and channels.
        #[serde(default, deserialize_with = "internal::lenient", skip_serializing_if = "Vec::is_empty")]
        pub default_values: Vec<SelectDefaultValue>,
    }

    /// A text box in a modal. To make one, use [`ui::TextInput`](crate::ui::TextInput).
    TextInput(TextInput) = 4 {
        /// The ID that the text box has in the submitted modal.
        pub custom_id: String,
        /// The text above the text box.
        #[serde(default)]
        pub label: Option<String>,
        /// Whether the text box has one line or several.
        pub style: TextStyle,
        /// The text shown while the text box is empty.
        #[serde(default, skip_serializing_if = "is_empty")]
        pub placeholder: Option<String>,
        /// The text that is there at first.
        #[serde(default, skip_serializing_if = "is_empty")]
        pub value: Option<String>,
        /// Whether something has to be written.
        #[serde(default = "yes")]
        pub required: bool,
        /// The least number of characters.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub min_length: Option<u32>,
        /// The greatest number of characters.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub max_length: Option<u32>,
    }

    /// Up to three texts with a thumbnail or button next to them.
    Section(SectionComponent) = 9 {
        /// The texts.
        #[serde(rename = "components", default, deserialize_with = "internal::lenient")]
        pub children: Vec<Component>,
        /// What is next to the texts. `None` if this version does not know its type.
        #[serde(default, deserialize_with = "boxed")]
        pub accessory: Option<Box<Component>>,
    }

    /// Text that is formatted like the text of a message.
    TextDisplay(TextDisplay) = 10 {
        /// The text.
        pub content: String,
    }

    /// A small image next to the texts of a section.
    Thumbnail(ThumbnailComponent) = 11 {
        /// The image.
        pub media: UnfurledMediaItem,
        /// The alternative text.
        #[serde(default)]
        pub description: Option<String>,
        /// Whether the image is hidden until it is clicked.
        #[serde(default)]
        pub spoiler: bool,
    }

    /// Up to ten images and videos.
    MediaGallery(MediaGalleryComponent) = 12 {
        /// The images and videos.
        #[serde(default, deserialize_with = "internal::lenient")]
        pub items: Vec<MediaGalleryItem>,
    }

    /// An attached file.
    File(FileComponent) = 13 {
        /// The file.
        #[serde(rename = "file")]
        pub media: UnfurledMediaItem,
        /// Whether the file is hidden until it is clicked.
        #[serde(default)]
        pub spoiler: bool,
        /// The name of the file. Only known for components from Discord.
        #[serde(default, skip_serializing)]
        pub name: Option<String>,
        /// The size in bytes. Only known for components from Discord.
        #[serde(default, skip_serializing)]
        pub size: Option<u64>,
    }

    /// Space between components.
    Separator(SeparatorComponent) = 14 {
        /// How much space there is.
        #[serde(default = "small")]
        pub spacing: SeparatorSpacing,
        /// Whether there is a line in the space.
        #[serde(rename = "divider", default = "yes")]
        pub visible: bool,
    }

    /// A box around other components.
    Container(Container) = 17 {
        /// The components in the box.
        #[serde(rename = "components", default, deserialize_with = "internal::lenient")]
        pub children: Vec<Component>,
        /// Whether the contents are hidden until they are clicked.
        #[serde(default)]
        pub spoiler: bool,
        /// The colour of the edge of the box.
        #[serde(rename = "accent_color", default, skip_serializing_if = "Option::is_none")]
        pub accent_colour: Option<Colour>,
    }

    /// A component of a modal with a text above it.
    Label(LabelComponent) = 18 {
        /// The text above the component.
        pub label: String,
        /// The text below the label.
        #[serde(default, skip_serializing_if = "is_empty")]
        pub description: Option<String>,
        /// The component. `None` if this version does not know its type.
        #[serde(default, deserialize_with = "boxed")]
        pub component: Option<Box<Component>>,
    }

    /// A place for files in a modal.
    FileUpload(FileUploadComponent) = 19 {
        /// The ID that the component has in the submitted modal.
        pub custom_id: String,
        /// The least number of files, from 0 to 10.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub min_values: Option<u32>,
        /// The greatest number of files, from 1 to 10.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub max_values: Option<u32>,
        /// Whether files have to be given.
        #[serde(default = "yes")]
        pub required: bool,
    }

    /// Options in a modal of which one can be chosen.
    RadioGroup(RadioGroupComponent) = 21 {
        /// The ID that the component has in the submitted modal.
        pub custom_id: String,
        /// Whether something has to be chosen.
        #[serde(default = "yes")]
        pub required: bool,
        /// The options.
        #[serde(default, deserialize_with = "internal::lenient", skip_serializing_if = "Vec::is_empty")]
        pub options: Vec<RadioGroupOption>,
    }

    /// Options in a modal of which several can be ticked.
    CheckboxGroup(CheckboxGroupComponent) = 22 {
        /// The ID that the component has in the submitted modal.
        pub custom_id: String,
        /// Whether something has to be ticked.
        #[serde(default = "yes")]
        pub required: bool,
        /// The least number of options to tick.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub min_values: Option<u32>,
        /// The greatest number of options to tick. Discord takes the number of options if it is not given.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub max_values: Option<u32>,
        /// The options.
        #[serde(default, deserialize_with = "internal::lenient", skip_serializing_if = "Vec::is_empty")]
        pub options: Vec<CheckboxGroupOption>,
    }

    /// A single checkbox in a modal.
    Checkbox(CheckboxComponent) = 23 {
        /// The ID that the component has in the submitted modal.
        pub custom_id: String,
        /// Whether the box is ticked at first.
        #[serde(default)]
        pub default: bool,
    }
}

fixed_types! {
    ActionRow = ActionRow,
    Button = Button,
    TextInput = TextInput,
    SectionComponent = Section,
    TextDisplay = TextDisplay,
    ThumbnailComponent = Thumbnail,
    MediaGalleryComponent = MediaGallery,
    FileComponent = File,
    SeparatorComponent = Separator,
    Container = Container,
    LabelComponent = Label,
    FileUploadComponent = FileUpload,
    RadioGroupComponent = RadioGroup,
    CheckboxGroupComponent = CheckboxGroup,
    CheckboxComponent = Checkbox,
}

fn small() -> SeparatorSpacing {
    SeparatorSpacing::Small
}

fn id_text<S: Serializer>(id: &Option<u64>, serializer: S) -> std::result::Result<S::Ok, S::Error> {
    id.map(|id| id.to_string()).serialize(serializer)
}

fn boxed<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Option<Box<Component>>, D::Error> {
    Ok(internal::lenient_opt(d)?.map(Box::new))
}

impl<'de> Deserialize<'de> for Component {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Kind {
            #[serde(rename = "type")]
            kind: i32,
        }
        let text = <&RawValue>::deserialize(d)?.get();
        let Kind { kind } = serde_json::from_str(text).map_err(D::Error::custom)?;
        Self::from_text(kind, text).map_err(D::Error::custom)
    }
}

impl Serialize for Component {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        self.to_dict().serialize(serializer)
    }
}

impl SelectMenu {
    /// Converts to Discord's JSON.
    pub fn to_dict(&self) -> Value {
        json!(self)
    }
}

impl Container {
    /// The colour of the edge of the box.
    pub fn accent_color(&self) -> Option<Colour> {
        self.accent_colour
    }
}

impl TextInput {
    /// The text that is there at first. The same as `value`.
    pub fn default(&self) -> Option<&str> {
        self.value.as_deref()
    }
}

impl Component {
    /// The type of the component.
    pub fn type_(&self) -> ComponentType {
        match self {
            Self::SelectMenu(menu) => menu.type_,
            Self::ActionRow(_) => ComponentType::ActionRow,
            Self::Button(_) => ComponentType::Button,
            Self::TextInput(_) => ComponentType::TextInput,
            Self::Section(_) => ComponentType::Section,
            Self::TextDisplay(_) => ComponentType::TextDisplay,
            Self::Thumbnail(_) => ComponentType::Thumbnail,
            Self::MediaGallery(_) => ComponentType::MediaGallery,
            Self::File(_) => ComponentType::File,
            Self::Separator(_) => ComponentType::Separator,
            Self::Container(_) => ComponentType::Container,
            Self::Label(_) => ComponentType::Label,
            Self::FileUpload(_) => ComponentType::FileUpload,
            Self::RadioGroup(_) => ComponentType::RadioGroup,
            Self::CheckboxGroup(_) => ComponentType::CheckboxGroup,
            Self::Checkbox(_) => ComponentType::Checkbox,
        }
    }

    /// Lets the images and files in the component be downloaded.
    /// The custom ID, for components that have one.
    pub(crate) fn custom_id(&self) -> Option<&str> {
        match self {
            Self::Button(c) => c.custom_id.as_deref(),
            Self::SelectMenu(c) => Some(&c.custom_id),
            Self::TextInput(c) => Some(&c.custom_id),
            Self::FileUpload(c) => Some(&c.custom_id),
            Self::RadioGroup(c) => Some(&c.custom_id),
            Self::CheckboxGroup(c) => Some(&c.custom_id),
            Self::Checkbox(c) => Some(&c.custom_id),
            _ => None,
        }
    }

    pub(crate) fn connect(&mut self, http: &HTTPClient) {
        match self {
            Self::ActionRow(ActionRow { children, .. }) | Self::Container(Container { children, .. }) => {
                children.iter_mut().for_each(|child| child.connect(http));
            }
            Self::Section(section) => {
                section.children.iter_mut().for_each(|child| child.connect(http));
                if let Some(accessory) = &mut section.accessory {
                    accessory.connect(http);
                }
            }
            Self::Thumbnail(thumbnail) => thumbnail.media.http = http.into(),
            Self::MediaGallery(gallery) => {
                gallery.items.iter_mut().for_each(|item| item.media.http = http.into());
            }
            Self::File(file) => file.media.http = http.into(),
            Self::Button(Button { emoji: Some(emoji), .. }) => emoji.http = http.into(),
            _ => {}
        }
    }
}

/// Declares the three kinds of options, which are the same except for the emoji.
macro_rules! options {
    ($($(#[$meta:meta])* $name:ident { $($(#[$emoji_meta:meta])* $emoji:ident)? })*) => {$(
        $(#[$meta])*
        ///
        /// Printing it gives the label, with the description on a second line.
        #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[non_exhaustive]
        pub struct $name {
            /// The text of the option, up to 100 characters.
            pub label: String,
            /// The value that the bot gets, which the user does not see.
            pub value: String,
            /// More text, up to 100 characters.
            #[serde(default, skip_serializing_if = "is_empty")]
            pub description: Option<String>,
            $(
                $(#[$emoji_meta])*
                #[serde(default, skip_serializing_if = "Option::is_none")]
                pub $emoji: Option<PartialEmoji>,
            )?
            /// Whether the option is chosen at first.
            #[serde(default)]
            pub default: bool,
        }

        impl From<&str> for $name {
            fn from(label: &str) -> Self {
                Self::new(label)
            }
        }
        impl From<String> for $name {
            fn from(label: String) -> Self {
                Self::new(label)
            }
        }

        impl $name {
            /// An option with this label. The value is the label too, unless you set another.
            pub fn new(label: impl Into<String>) -> Self {
                let label = label.into();
                Self { value: label.clone(), label, description: None, $($emoji: None,)? default: false }
            }

            /// Sets the value that the bot gets, up to 100 characters.
            #[must_use]
            pub fn value(mut self, value: impl Into<String>) -> Self {
                self.value = value.into();
                self
            }

            /// Adds more text, up to 100 characters.
            #[must_use]
            pub fn description(mut self, description: impl Into<String>) -> Self {
                self.description = Some(description.into());
                self
            }

            $(
                /// Adds an emoji.
                #[must_use]
                pub fn $emoji(mut self, emoji: impl Into<PartialEmoji>) -> Self {
                    self.$emoji = Some(emoji.into());
                    self
                }
            )?

            /// Sets whether the option is chosen at first.
            #[must_use]
            pub fn default(mut self, default: bool) -> Self {
                self.default = default;
                self
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                $(
                    if let Some(emoji) = &self.$emoji {
                        write!(f, "{emoji} ")?;
                    }
                )?
                f.write_str(&self.label)?;
                match self.description.as_deref() {
                    None | Some("") => Ok(()),
                    Some(description) => write!(f, "\n{description}"),
                }
            }
        }
    )*};
}

options! {
    /// An option of a select menu.
    ///
    /// ```
    /// use discord::SelectOption;
    ///
    /// let option = SelectOption::new("Red").value("r").description("Like roses").emoji("🟥");
    /// assert_eq!(option.to_string(), "🟥 Red\nLike roses");
    /// ```
    SelectOption {
        /// The emoji of the option.
        emoji
    }

    /// An option of a radio group.
    RadioGroupOption {}

    /// An option of a checkbox group.
    CheckboxGroupOption {}
}

/// Something that is selected at first in a menu for users, roles or channels.
///
/// Users, members, roles and channels convert into it, and so does an [`Object`](crate::Object) with a type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct SelectDefaultValue {
    /// The ID of the user, role or channel.
    #[serde(deserialize_with = "internal::id", serialize_with = "string_id")]
    pub id: u64,
    /// What the ID belongs to.
    #[serde(rename = "type")]
    pub type_: SelectDefaultValueType,
}

fn string_id<S: Serializer>(id: &u64, serializer: S) -> std::result::Result<S::Ok, S::Error> {
    serializer.collect_str(id)
}

impl SelectDefaultValue {
    /// A default value with this ID and type.
    pub fn new(id: u64, type_: SelectDefaultValueType) -> Self {
        Self { id, type_ }
    }

    /// A channel that is selected at first.
    pub fn from_channel(channel: impl crate::abc::Snowflake) -> Self {
        Self::new(channel.id(), SelectDefaultValueType::Channel)
    }

    /// A role that is selected at first.
    pub fn from_role(role: impl crate::abc::Snowflake) -> Self {
        Self::new(role.id(), SelectDefaultValueType::Role)
    }

    /// A user that is selected at first.
    pub fn from_user(user: impl crate::abc::Snowflake) -> Self {
        Self::new(user.id(), SelectDefaultValueType::User)
    }
}

/// An image, video or file in a component, by its address.
///
/// Text converts into it, and so does a [`File`] that is sent along with the component. The attributes other
/// than `url` are only known in messages from Discord.
#[derive(Clone, Deserialize, PartialEq)]
#[non_exhaustive]
pub struct UnfurledMediaItem {
    /// The address: a link, or `attachment://filename` for a file in the same message.
    pub url: String,
    /// A copy of the image or video on Discord's servers.
    #[serde(default)]
    pub proxy_url: Option<String>,
    /// The height in pixels.
    #[serde(default)]
    pub height: Option<u32>,
    /// The width in pixels.
    #[serde(default)]
    pub width: Option<u32>,
    /// The [media type](https://en.wikipedia.org/wiki/Media_type).
    #[serde(default)]
    pub content_type: Option<String>,
    /// A small, blurred version of the image, as a [ThumbHash](https://evanw.github.io/thumbhash/).
    #[serde(default)]
    pub placeholder: Option<String>,
    /// Whether Discord has loaded the image or video.
    #[serde(default)]
    pub loading_state: Option<MediaItemLoadingState>,
    /// The ID of the attachment, for files in the same message.
    #[serde(default, deserialize_with = "internal::opt_id")]
    pub attachment_id: Option<u64>,
    #[serde(default, deserialize_with = "internal::bits")]
    flags: u64,
    #[serde(skip)]
    http: Http,
}
asset_mixin!(UnfurledMediaItem);

impl UnfurledMediaItem {
    /// An item with this address.
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            proxy_url: None,
            height: None,
            width: None,
            content_type: None,
            placeholder: None,
            loading_state: None,
            attachment_id: None,
            flags: 0,
            http: Http::default(),
        }
    }

    /// The flags of the attachment.
    pub fn flags(&self) -> AttachmentFlags {
        AttachmentFlags::from_value(self.flags)
    }

    fn url(&self) -> &str {
        &self.url
    }

    fn connection(&self) -> Result<&HTTPClient> {
        self.http.get()
    }
}

impl Serialize for UnfurledMediaItem {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        json!({ "url": self.url }).serialize(serializer)
    }
}

impl fmt::Debug for UnfurledMediaItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<UnfurledMediaItem url={}>", self.url)
    }
}

/// An image or video in a media gallery.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct MediaGalleryItem {
    /// The image or video.
    pub media: UnfurledMediaItem,
    /// The alternative text, up to 256 characters.
    #[serde(default, skip_serializing_if = "is_empty")]
    pub description: Option<String>,
    /// Whether the image is hidden until it is clicked.
    #[serde(default)]
    pub spoiler: bool,
}

impl MediaGalleryItem {
    /// An item with this address or file. The description and spoiler mark of a file are taken over.
    pub fn new(media: impl Into<Self>) -> Self {
        media.into()
    }

    /// Adds an alternative text, up to 256 characters.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Sets whether the image is hidden until it is clicked.
    #[must_use]
    pub fn spoiler(mut self, spoiler: bool) -> Self {
        self.spoiler = spoiler;
        self
    }
}

impl From<UnfurledMediaItem> for MediaGalleryItem {
    fn from(media: UnfurledMediaItem) -> Self {
        Self { media, description: None, spoiler: false }
    }
}
impl From<&File> for MediaGalleryItem {
    fn from(file: &File) -> Self {
        Self { media: file.into(), description: file.description.clone(), spoiler: file.spoiler }
    }
}
impl From<&File> for UnfurledMediaItem {
    fn from(file: &File) -> Self {
        Self::new(file.uri())
    }
}
macro_rules! from_text {
    ($($type:ty),*) => {$(
        impl From<$type> for UnfurledMediaItem {
            fn from(url: $type) -> Self {
                Self::new(url)
            }
        }
        impl From<$type> for MediaGalleryItem {
            fn from(url: $type) -> Self {
                UnfurledMediaItem::new(url).into()
            }
        }
    )*};
}
from_text!(&str, String, &String);

#[cfg(test)]
mod tests {
    use super::*;

    fn media(url: &str) -> Value {
        json!({ "url": url })
    }

    #[test]
    fn every_component_survives_a_round_trip() {
        let button = json!({ "type": 2, "style": 1, "custom_id": "go", "disabled": false, "label": "Go",
            "emoji": { "name": "👍", "id": null }, "id": 3 });
        let text = json!({ "type": 10, "content": "Hi" });
        for component in [
            button.clone(),
            json!({ "type": 2, "style": 6, "disabled": true, "sku_id": "7" }),
            json!({ "type": 1, "components": [button] }),
            json!({ "type": 3, "custom_id": "s", "min_values": 1, "max_values": 2, "required": false,
                "disabled": false, "placeholder": "Pick", "options": [
                    { "label": "A", "value": "a", "default": true, "description": "first" }] }),
            json!({ "type": 8, "custom_id": "c", "min_values": 0, "max_values": 1, "required": true,
                "disabled": false, "channel_types": [0, 5], "default_values": [{ "id": "4", "type": "channel" }] }),
            json!({ "type": 4, "custom_id": "t", "label": "Name", "style": 2, "required": true, "min_length": 1 }),
            text.clone(),
            json!({ "type": 9, "components": [text],
                "accessory": { "type": 11, "media": media("a"), "description": null, "spoiler": true } }),
            json!({ "type": 12, "items": [{ "media": media("b"), "description": "alt", "spoiler": false }] }),
            json!({ "type": 13, "file": media("attachment://c.txt"), "spoiler": false }),
            json!({ "type": 14, "spacing": 2, "divider": false }),
            json!({ "type": 17, "components": [text], "spoiler": false, "accent_color": 255, "id": 1 }),
            json!({ "type": 18, "label": "L", "description": "D",
                "component": { "type": 19, "custom_id": "f", "min_values": 1, "max_values": 1, "required": true } }),
            json!({ "type": 21, "custom_id": "r", "required": true, "options": [{ "label": "A", "value": "a", "default": false }] }),
            json!({ "type": 22, "custom_id": "g", "required": true, "options": [{ "label": "B", "value": "b", "default": false }],
                "min_values": 1, "max_values": 1 }),
            json!({ "type": 23, "custom_id": "x", "default": true }),
        ] {
            let parsed: Component = serde_json::from_str(&component.to_string()).unwrap();
            assert_eq!(parsed.type_().value(), component["type"].as_i64().unwrap() as i32);
            let sent = parsed.to_dict();
            for (key, value) in component.as_object().unwrap() {
                assert_eq!(&sent[key], value, "{key} of {component}");
            }
            assert_eq!(serde_json::from_str::<Component>(&sent.to_string()).unwrap(), parsed);
        }
    }

    #[test]
    fn unknown_components_are_left_out() {
        let row = json!({ "type": 1, "components": [{ "type": 99 }, { "type": 10, "content": "x" }] });
        let row: ActionRow = serde_json::from_str(&row.to_string()).unwrap();
        assert_eq!(row.children.len(), 1);
        assert_eq!(row.type_(), ComponentType::ActionRow);
    }

    #[test]
    fn options_and_items_can_be_built() {
        let option = SelectOption::new("Red").value("r").description("warm").emoji("🟥").default(true);
        assert_eq!(option.to_string(), "🟥 Red\nwarm");
        assert_eq!(SelectOption::new("Red").value, "Red");
        assert_eq!(RadioGroupOption::new("A").value("a").value, "a");
        assert!(CheckboxGroupOption::new("A").default(true).default);
        assert_eq!(
            SelectDefaultValue::from_user(5),
            SelectDefaultValue::new(5, SelectDefaultValueType::User)
        );
        assert_eq!(SelectDefaultValue::from_role(5).type_, SelectDefaultValueType::Role);
        assert_eq!(SelectDefaultValue::from_channel(5).id, 5);

        let file = File::from_bytes("x", "cat.png").description("a cat").spoiler(true);
        let item = MediaGalleryItem::from(&file);
        assert_eq!(item.media.url, "attachment://SPOILER_cat.png");
        assert_eq!((item.description.as_deref(), item.spoiler), (Some("a cat"), true));
        assert_eq!(
            MediaGalleryItem::new("u").description("d").spoiler(true).description.as_deref(),
            Some("d")
        );
    }
}
