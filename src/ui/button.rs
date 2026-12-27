//! Buttons.

use std::fmt;
use std::sync::Arc;

use serde_json::Value;

use super::item::{Component, Inner, item_callback, item_fields, item_methods, random_id};
use crate::components::{self, Button as Model};
use crate::enums::{ButtonStyle, ComponentType};
use crate::partial_emoji::PartialEmoji;
use crate::utils::IntoNullable;

impl Component for Model {
    fn type_(&self) -> ComponentType {
        ComponentType::Button
    }
    fn custom_id(&self) -> Option<&str> {
        self.custom_id.as_deref()
    }
    fn is_dispatchable(&self) -> bool {
        self.custom_id.is_some()
    }
    fn to_dict(&self) -> Value {
        self.to_dict()
    }
    fn refresh_component(&mut self, component: &components::Component) {
        if let components::Component::Button(button) = component {
            *self = button.clone();
        }
    }
}

/// A button. Cloning it is cheap, and clones are the same button.
///
/// Usually made with `#[ui::button]` in a view, or by hand with a callback:
///
/// ```
/// use discord::{ButtonStyle, Interaction, ui::Button};
///
/// let button = Button::new().label("Hi").style(ButtonStyle::Green).callback(|interaction: Interaction| async move {
///     interaction.response.send_message("Hello!").await?;
///     Ok(())
/// });
/// ```
#[derive(Clone)]
pub struct Button(pub(crate) Arc<Inner<Model>>);
item_methods!(Button(Model));
item_callback!(Button);
item_fields! {
    Button {
        /// Sets the text, up to 80 characters.
        nullable label / get_label / set_label: String = label;
        /// Sets the style. Link and premium buttons get their style from [`url`](Self::url) and
        /// [`sku_id`](Self::sku_id).
        plain style / get_style / set_style: ButtonStyle = style;
        /// Sets whether the button is greyed out.
        plain disabled / is_disabled / set_disabled: bool = disabled;
        /// Sets the emoji in front of the text: a custom emoji, or the text of a standard one.
        nullable emoji / get_emoji / set_emoji: PartialEmoji = emoji;
    }
}

impl Default for Button {
    fn default() -> Self {
        Self::new()
    }
}

impl Button {
    /// A grey button with a random custom ID.
    pub fn new() -> Self {
        Self::from_component(Model {
            style: ButtonStyle::Secondary,
            label: None,
            disabled: false,
            custom_id: Some(random_id()),
            url: None,
            emoji: None,
            sku_id: None,
            id: None,
        })
    }

    /// Sets the ID that identifies the button in interactions. Needed for persistent views.
    #[must_use]
    pub fn custom_id(self, custom_id: impl IntoNullable<String>) -> Self {
        self.set_custom_id(custom_id);
        self
    }

    /// The ID that identifies the button in interactions. Link and premium buttons have none.
    pub fn get_custom_id(&self) -> Option<String> {
        self.0.component.lock().custom_id.clone()
    }

    /// Changes the custom ID.
    pub fn set_custom_id(&self, custom_id: impl IntoNullable<String>) {
        let custom_id = custom_id.into_nullable();
        *self.0.common.provided_custom_id.lock() = custom_id.is_some();
        self.0.component.lock().custom_id = custom_id;
    }

    /// Makes the button open a link. Such a button causes no interactions.
    #[must_use]
    pub fn url(self, url: impl Into<String>) -> Self {
        self.become_passive(ButtonStyle::Link).url = Some(url.into());
        self
    }

    /// The link that the button opens.
    pub fn get_url(&self) -> Option<String> {
        self.0.component.lock().url.clone()
    }

    /// Changes the link. This does not turn another button into a link button; [`url`](Self::url) does.
    pub fn set_url(&self, url: impl IntoNullable<String>) {
        self.0.component.lock().url = url.into_nullable();
    }

    /// Makes the button offer an SKU. Such a button causes no interactions.
    #[must_use]
    pub fn sku_id(self, sku_id: u64) -> Self {
        self.become_passive(ButtonStyle::Premium).sku_id = Some(sku_id);
        self
    }

    /// The SKU that the button offers.
    pub fn get_sku_id(&self) -> Option<u64> {
        self.0.component.lock().sku_id
    }

    /// Changes the SKU and, unless it is `None`, makes this a premium button.
    pub fn set_sku_id(&self, sku_id: impl IntoNullable<u64>) {
        let sku_id = sku_id.into_nullable();
        let mut button = self.0.component.lock();
        if sku_id.is_some() {
            button.style = ButtonStyle::Premium;
        }
        button.sku_id = sku_id;
    }

    /// Buttons that Discord handles itself cannot have a custom ID.
    fn become_passive(&self, style: ButtonStyle) -> impl std::ops::DerefMut<Target = Model> {
        let mut button = self.0.component.lock();
        button.custom_id = None;
        button.style = style;
        button
    }
}

impl fmt::Debug for Button {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = self.0.component.lock();
        write!(
            f,
            "<Button style={:?} url={:?} disabled={} label={:?} emoji={:?}>",
            state.style, state.url, state.disabled, state.label, state.emoji
        )
    }
}
