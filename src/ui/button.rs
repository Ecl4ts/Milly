//! Buttons.

use std::fmt;
use std::sync::Arc;

use serde_json::{Value, json};

use super::item::{Component, Inner, item_methods, random_id};
use crate::Interaction;
use crate::enums::{ButtonStyle, ComponentType};
use crate::errors::Result;
use crate::utils::IntoNullable;

#[derive(Clone, Debug)]
pub(crate) struct ButtonState {
    style: ButtonStyle,
    label: Option<String>,
    disabled: bool,
    custom_id: Option<String>,
    url: Option<String>,
    sku_id: Option<u64>,
}

impl Component for ButtonState {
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
        let mut dict = json!({ "type": 2, "style": self.style, "disabled": self.disabled });
        for (key, value) in [("label", &self.label), ("custom_id", &self.custom_id), ("url", &self.url)] {
            if let Some(value) = value {
                dict[key] = value.as_str().into();
            }
        }
        if let Some(sku_id) = self.sku_id {
            dict["sku_id"] = sku_id.to_string().into();
        }
        dict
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
pub struct Button(pub(crate) Arc<Inner<ButtonState>>);
item_methods!(Button(ButtonState));

impl Default for Button {
    fn default() -> Self {
        Self::new()
    }
}

impl Button {
    /// A grey button with a random custom ID.
    pub fn new() -> Self {
        Self::from_component(ButtonState {
            style: ButtonStyle::Secondary,
            label: None,
            disabled: false,
            custom_id: Some(random_id()),
            url: None,
            sku_id: None,
        })
    }

    fn change(&self, change: impl FnOnce(&mut ButtonState)) {
        change(&mut self.0.component.lock());
    }

    /// Sets the text, up to 80 characters.
    #[must_use]
    pub fn label(self, label: impl IntoNullable<String>) -> Self {
        self.set_label(label);
        self
    }

    /// Sets the style. Link and premium buttons get their style from [`url`](Self::url) and
    /// [`sku_id`](Self::sku_id).
    #[must_use]
    pub fn style(self, style: ButtonStyle) -> Self {
        self.set_style(style);
        self
    }

    /// Sets whether the button is greyed out.
    #[must_use]
    pub fn disabled(self, disabled: bool) -> Self {
        self.set_disabled(disabled);
        self
    }

    /// Sets the ID that identifies the button in interactions. Needed for persistent views.
    #[must_use]
    pub fn custom_id(self, custom_id: impl Into<String>) -> Self {
        self.change(|b| b.custom_id = Some(custom_id.into()));
        *self.0.common.provided_custom_id.lock() = true;
        self
    }

    /// Makes the button open a link. Such a button causes no interactions.
    #[must_use]
    pub fn url(self, url: impl Into<String>) -> Self {
        self.change(|b| {
            b.url = Some(url.into());
            b.custom_id = None;
            b.style = ButtonStyle::Link;
        });
        self
    }

    /// Makes the button offer an SKU. Such a button causes no interactions.
    #[must_use]
    pub fn sku_id(self, sku_id: u64) -> Self {
        self.change(|b| {
            b.sku_id = Some(sku_id);
            b.custom_id = None;
            b.style = ButtonStyle::Premium;
        });
        self
    }

    /// Sets what happens when the button is pressed.
    #[must_use]
    pub fn callback<Fut>(self, callback: impl Fn(Interaction) -> Fut + Send + Sync + 'static) -> Self
    where
        Fut: Future<Output = Result<()>> + Send + 'static,
    {
        *self.0.common.callback.write() = Some(Arc::new(move |i| Box::pin(callback(i))));
        self
    }

    /// The text of the button.
    pub fn get_label(&self) -> Option<String> {
        self.0.component.lock().label.clone()
    }

    /// Changes the text. Edit the message to show it.
    pub fn set_label(&self, label: impl IntoNullable<String>) {
        self.change(|b| b.label = label.into_nullable());
    }

    /// The style of the button.
    pub fn get_style(&self) -> ButtonStyle {
        self.0.component.lock().style
    }

    /// Changes the style. Edit the message to show it.
    pub fn set_style(&self, style: ButtonStyle) {
        self.change(|b| b.style = style);
    }

    /// Whether the button is greyed out.
    pub fn is_disabled(&self) -> bool {
        self.0.component.lock().disabled
    }

    /// Greys the button out or back in. Edit the message to show it.
    pub fn set_disabled(&self, disabled: bool) {
        self.change(|b| b.disabled = disabled);
    }
}

impl fmt::Debug for Button {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = self.0.component.lock();
        write!(
            f,
            "<Button style={:?} url={:?} disabled={} label={:?}>",
            state.style, state.url, state.disabled, state.label
        )
    }
}
