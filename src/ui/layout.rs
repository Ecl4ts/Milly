//! The items of layout views.

use std::fmt;
use std::sync::Arc;

use serde_json::{Value, json};

#[cfg(doc)]
use super::Button;
use super::item::{Component, Inner, IntoItem, IntoItems, Item, item_fields, item_methods};
use super::select::Input;
use crate::components::{self, Component as Model, MediaGalleryItem, UnfurledMediaItem};
use crate::enums::{ComponentType, SeparatorSpacing};
use crate::errors::{Error, Result};
use crate::{Color, Colour};

pub(crate) struct Row;

impl Component for Row {
    fn type_(&self) -> ComponentType {
        ComponentType::ActionRow
    }
    fn width(&self) -> u8 {
        5
    }
    // Not true for Discord, but only layout views can hold rows.
    fn is_v2(&self) -> bool {
        true
    }
    fn to_dict(&self) -> Value {
        json!({ "type": 1 })
    }
}

pub(crate) struct SectionState;

impl Component for SectionState {
    fn type_(&self) -> ComponentType {
        ComponentType::Section
    }
    fn width(&self) -> u8 {
        5
    }
    fn is_v2(&self) -> bool {
        true
    }
    fn to_dict(&self) -> Value {
        json!({ "type": 9 })
    }
}

#[derive(Default)]
pub(crate) struct ContainerState {
    accent_colour: Option<Colour>,
    spoiler: bool,
}

impl Component for ContainerState {
    fn type_(&self) -> ComponentType {
        ComponentType::Container
    }
    fn width(&self) -> u8 {
        5
    }
    fn is_v2(&self) -> bool {
        true
    }
    fn to_dict(&self) -> Value {
        let colour = self.accent_colour.map(|colour| colour.value);
        json!({ "type": 17, "accent_color": colour, "spoiler": self.spoiler })
    }
}

macro_rules! simple_components {
    ($($variant:ident($model:ident) $(, content_length($text:ident))?;)*) => {$(
        impl Component for components::$model {
            fn type_(&self) -> ComponentType {
                self.type_()
            }
            fn width(&self) -> u8 {
                5
            }
            fn is_v2(&self) -> bool {
                true
            }
            fn to_dict(&self) -> Value {
                self.to_dict()
            }
            fn refresh_component(&mut self, component: &Model) {
                if let Model::$variant(model) = component {
                    *self = model.clone();
                }
            }
            $(fn content_length(&self) -> usize {
                self.$text.chars().count()
            })?
        }
    )*};
}
simple_components! {
    TextDisplay(TextDisplay), content_length(content);
    Thumbnail(ThumbnailComponent);
    MediaGallery(MediaGalleryComponent);
    File(FileComponent);
    Separator(SeparatorComponent);
}

/// Declares an item type and prints its fields for `Debug`.
macro_rules! declare {
    ($($(#[$doc:meta])* $name:ident($state:ty) $(, $field:ident)*;)*) => {$(
        $(#[$doc])*
        #[derive(Clone)]
        pub struct $name(pub(crate) Arc<Inner<$state>>);
        item_methods!($name($state));

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                let _state = self.0.component.lock();
                write!(f, concat!("<", stringify!($name)))?;
                $(write!(f, concat!(" ", stringify!($field), "={:?}"), _state.$field)?;)*
                f.write_str(">")
            }
        }
    )*};
}
pub(super) use declare;

declare! {
    /// A row of up to five buttons or one select menu, for layout views.
    ///
    /// ```
    /// use discord::ui::{ActionRow, Button};
    /// let row = ActionRow::new((Button::new().label("Yes"), Button::new().label("No")));
    /// assert_eq!(row.children().len(), 2);
    /// ```
    ActionRow(Row);
    /// Up to three texts with a button or thumbnail next to them.
    ///
    /// ```
    /// use discord::ui::{Section, Thumbnail};
    /// let section = Section::new("Some text", Thumbnail::new("https://example.com/image.png"));
    /// ```
    Section(SectionState);
    /// A box around other items, with an optional colour on its left side.
    ///
    /// ```
    /// use discord::{Colour, ui::{Container, Separator}};
    /// let container = Container::new(("Above", Separator::new(), "Below")).accent_colour(Colour::red());
    /// ```
    Container(ContainerState), accent_colour, spoiler;
    /// Text with markdown.
    TextDisplay(components::TextDisplay), content;
    /// A small image, for the side of a [`Section`].
    Thumbnail(components::ThumbnailComponent), media, description, spoiler;
    /// Up to ten images or videos in a grid.
    ///
    /// ```
    /// use discord::{MediaGalleryItem, ui::MediaGallery};
    /// let gallery = MediaGallery::new([
    ///     MediaGalleryItem::new("https://example.com/image.png").description("A cat"),
    /// ]);
    /// ```
    MediaGallery(components::MediaGalleryComponent), items;
    /// An uploaded file that is shown in the message.
    ///
    /// The file itself has to be sent along: `channel.send("").file(file).view(view)`.
    File(components::FileComponent), media, spoiler;
    /// Space between two items, with or without a line.
    Separator(components::SeparatorComponent), visible, spacing;
}

/// Text can stand for a [`TextDisplay`].
impl IntoItem for &str {
    fn into_item(self) -> Item {
        TextDisplay::new(self).into_item()
    }
}
/// Text can stand for a [`TextDisplay`].
impl IntoItem for String {
    fn into_item(self) -> Item {
        TextDisplay::new(self).into_item()
    }
}

/// Adds the items, or panics where discord.py raises `ValueError`.
#[track_caller]
fn fill(parent: &Item, items: impl IntoItems) {
    for item in items.into_items() {
        if let Err(error) = parent.push(item) {
            panic!("{error}");
        }
    }
}

macro_rules! containers {
    ($($name:ident)*) => {$(
        impl $name {
            /// The items directly inside.
            pub fn children(&self) -> Vec<Item> {
                self.item().children()
            }

            /// All items inside, including those inside other items.
            pub fn walk_children(&self) -> Vec<Item> {
                self.item().walk_children()
            }

            /// How many characters of text are inside.
            pub fn content_length(&self) -> usize {
                self.walk_children().iter().map(Item::content_length).sum()
            }

            /// Adds an item at the end. A [`ValueError`](Error::ValueError) if there is no space.
            pub fn add_item(&self, item: impl IntoItem) -> Result<Self> {
                self.item().push(item.into_item())?;
                Ok(self.clone())
            }

            /// Removes an item. Does nothing if it is not directly inside.
            pub fn remove_item(&self, item: impl IntoItem) {
                self.item().remove(&item.into_item());
            }

            /// Finds an item inside by its number.
            pub fn find_item(&self, id: i32) -> Option<Item> {
                self.walk_children().into_iter().find(|item| item.id() == Some(id))
            }

            /// Removes all items.
            pub fn clear_items(&self) {
                self.item().clear();
            }

            /// Converts to Discord's JSON.
            pub fn to_component_dict(&self) -> Value {
                self.item().to_component_dict()
            }
        }
    )*};
}
containers!(ActionRow Section Container);

impl ActionRow {
    /// A row with these items. Use `ActionRow::new(())` for an empty one.
    ///
    /// # Panics
    ///
    /// Panics if they do not fit into one row.
    #[track_caller]
    pub fn new(items: impl IntoItems) -> Self {
        let row = Self::from_component(Row);
        fill(&row.item(), items);
        row
    }
}

impl Section {
    /// A section with these texts, and a [`Button`] or [`Thumbnail`] next to them.
    ///
    /// # Panics
    ///
    /// Panics if there are more than three items.
    #[track_caller]
    pub fn new(items: impl IntoItems, accessory: impl IntoItem) -> Self {
        let section = Self::from_component(SectionState);
        section.set_accessory(accessory);
        fill(&section.item(), items);
        section
    }

    /// The button or thumbnail at the side.
    pub fn accessory(&self) -> Option<Item> {
        self.item().accessory()
    }

    /// Replaces the button or thumbnail at the side.
    pub fn set_accessory(&self, accessory: impl IntoItem) {
        self.item().set_accessory(accessory.into_item());
    }
}

impl Container {
    /// A container with these items. Use `Container::new(())` for an empty one.
    ///
    /// # Panics
    ///
    /// Panics if the items inside do not fit, see [`LayoutView::new`](super::LayoutView::new).
    #[track_caller]
    pub fn new(items: impl IntoItems) -> Self {
        let container = Self::from_component(ContainerState::default());
        fill(&container.item(), items);
        container
    }

    /// Alias of [`accent_colour`](Self::accent_colour).
    #[must_use]
    pub fn accent_color(self, value: impl crate::utils::IntoNullable<Color>) -> Self {
        self.accent_colour(value)
    }

    /// Alias of [`get_accent_colour`](Self::get_accent_colour).
    pub fn get_accent_color(&self) -> Option<Color> {
        self.get_accent_colour()
    }

    /// Alias of [`set_accent_colour`](Self::set_accent_colour).
    pub fn set_accent_color(&self, value: impl crate::utils::IntoNullable<Color>) {
        self.set_accent_colour(value);
    }
}
item_fields! {
    Container {
        /// Sets the colour on the left side.
        nullable accent_colour / get_accent_colour / set_accent_colour: Colour = accent_colour;
        /// Sets whether the content is hidden until it is clicked.
        plain spoiler / is_spoiler / set_spoiler: bool = spoiler;
    }
}

impl TextDisplay {
    /// Shows this text. All texts of a message can have up to 4000 characters together.
    pub fn new(content: impl Into<String>) -> Self {
        Self::from_component(components::TextDisplay { content: content.into(), id: None })
    }
}
item_fields! {
    TextDisplay {
        /// Sets the text.
        into content / get_content / set_content: String = content;
    }
}

impl Thumbnail {
    /// Shows an image from a URL, or from a file of the same message.
    pub fn new(media: impl Into<UnfurledMediaItem>) -> Self {
        Self::from_component(components::ThumbnailComponent {
            media: media.into(),
            description: None,
            spoiler: false,
            id: None,
        })
    }
}
item_fields! {
    Thumbnail {
        /// Sets the image.
        into media / get_media / set_media: UnfurledMediaItem = media;
        /// Sets the alternative text, up to 256 characters.
        nullable description / get_description / set_description: String = description;
        /// Sets whether the image is hidden until it is clicked.
        plain spoiler / is_spoiler / set_spoiler: bool = spoiler;
    }
}

impl File {
    /// Shows a file of the same message: `File::new(&file)` or `File::new("attachment://cat.png")`.
    pub fn new(media: impl Into<UnfurledMediaItem>) -> Self {
        Self::from_component(components::FileComponent {
            media: media.into(),
            spoiler: false,
            name: None,
            size: None,
            id: None,
        })
    }

    /// The URL of the file.
    pub fn url(&self) -> String {
        self.0.component.lock().media.url.clone()
    }

    /// Shows another file.
    pub fn set_url(&self, url: impl Into<String>) {
        self.set_media(UnfurledMediaItem::new(url));
    }
}
item_fields! {
    File {
        /// Sets the file.
        into media / get_media / set_media: UnfurledMediaItem = media;
        /// Sets whether the file is hidden until it is clicked.
        plain spoiler / is_spoiler / set_spoiler: bool = spoiler;
    }
}

impl Default for Separator {
    fn default() -> Self {
        Self::new()
    }
}
impl Separator {
    /// A line with little space around it.
    pub fn new() -> Self {
        Self::from_component(components::SeparatorComponent {
            spacing: SeparatorSpacing::Small,
            visible: true,
            id: None,
        })
    }
}
item_fields! {
    Separator {
        /// Sets whether there is a line, and not only space.
        plain visible / is_visible / set_visible: bool = visible;
        /// Sets how much space there is.
        plain spacing / get_spacing / set_spacing: SeparatorSpacing = spacing;
    }
}

impl MediaGallery {
    /// A gallery with these images or videos.
    ///
    /// # Panics
    ///
    /// Panics if there are more than ten items.
    #[track_caller]
    pub fn new(items: impl IntoIterator<Item = impl Into<MediaGalleryItem>>) -> Self {
        let gallery = Self::from_component(components::MediaGalleryComponent { items: Vec::new(), id: None });
        if let Err(error) = gallery.set_items(items) {
            panic!("{error}");
        }
        gallery
    }

    /// The images and videos.
    pub fn items(&self) -> Vec<MediaGalleryItem> {
        self.0.component.lock().items.clone()
    }

    /// Replaces the images and videos.
    pub fn set_items(&self, items: impl IntoIterator<Item = impl Into<MediaGalleryItem>>) -> Result<()> {
        let items: Vec<_> = items.into_iter().map(Into::into).collect();
        if items.len() > 10 {
            return Err(Error::value("media gallery only accepts up to 10 items"));
        }
        self.0.component.lock().items = items;
        Ok(())
    }

    /// Adds an image or video at the end: a URL, or a [`MediaGalleryItem`] if it needs a description.
    pub fn add_item(&self, item: impl Into<MediaGalleryItem>) -> Result<Self> {
        self.insert_item_at(usize::MAX, item)
    }

    /// Adds an image or video at the end, like [`add_item`](Self::add_item).
    pub fn append_item(&self, item: impl Into<MediaGalleryItem>) -> Result<Self> {
        self.add_item(item)
    }

    /// Adds an image or video at this position, or at the end if there are fewer.
    pub fn insert_item_at(&self, index: usize, item: impl Into<MediaGalleryItem>) -> Result<Self> {
        let item = item.into();
        let items = &mut self.0.component.lock().items;
        if items.len() >= 10 {
            return Err(Error::value("maximum number of items has been exceeded"));
        }
        items.insert(index.min(items.len()), item);
        Ok(self.clone())
    }

    /// Removes an image or video. Does nothing if the gallery does not contain it.
    pub fn remove_item(&self, item: &MediaGalleryItem) {
        let items = &mut self.0.component.lock().items;
        if let Some(index) = items.iter().position(|other| other == item) {
            items.remove(index);
        }
    }

    /// Removes all images and videos.
    pub fn clear_items(&self) {
        self.0.component.lock().items.clear();
    }
}

/// Makes an item from a component of a message. `None` for components that only modals have.
pub(crate) fn from_model(component: &Model) -> Option<Item> {
    fn with<S: Component>(state: S) -> Item {
        Item(Arc::new(Inner { common: Default::default(), component: crate::internal::Mutex::new(state) }))
    }
    // The number moves to the item, which adds it back when it is sent.
    macro_rules! model {
        ($model:expr) => {{
            let mut model = $model.clone();
            model.id = None;
            model
        }};
    }
    let item = match component {
        Model::ActionRow(_) => with(Row),
        Model::Button(button) => with(model!(button)),
        Model::SelectMenu(menu) => with(Input::new(model!(menu))),
        Model::Section(_) => with(SectionState),
        Model::TextDisplay(text) => with(model!(text)),
        Model::Thumbnail(thumbnail) => with(model!(thumbnail)),
        Model::MediaGallery(gallery) => with(model!(gallery)),
        Model::File(file) => with(model!(file)),
        Model::Separator(separator) => with(model!(separator)),
        Model::Container(container) => {
            with(ContainerState { accent_colour: container.accent_colour, spoiler: container.spoiler })
        }
        _ => return None,
    };
    *item.0.common().id.lock() = component.id();
    // Messages come from Discord, so an ID in them is one that the bot chose or can rely on.
    *item.0.common().provided_custom_id.lock() = true;
    let children = match component {
        Model::ActionRow(row) => &row.children,
        Model::Section(section) => {
            if let Some(accessory) = section.accessory.as_deref().and_then(from_model) {
                item.set_accessory(accessory);
            }
            &section.children
        }
        Model::Container(container) => &container.children,
        _ => return Some(item),
    };
    for child in children.iter().filter_map(from_model) {
        if let Err(error) = item.push(child) {
            log::debug!("A message has more components than fit: {error}");
        }
    }
    Some(item)
}
