//! The items of modals.

use std::fmt;
use std::sync::Arc;

use serde_json::{Value, json};

use super::item::{Component, Inner, IntoItem, Item, item_fields, item_methods, random_id};
use super::layout::declare;
use super::select::{Input, Values};
use crate::components::{self, CheckboxGroupOption, RadioGroupOption};
use crate::enums::{ComponentType, TextStyle};
use crate::errors::{Error, Result};
use crate::interactions::{InteractionData, SubmittedComponent};
use crate::{Attachment, Interaction};

macro_rules! inputs {
    ($($variant:ident($model:ident);)*) => {$(
        impl Component for Input<components::$model> {
            fn type_(&self) -> ComponentType {
                self.component.type_()
            }
            fn custom_id(&self) -> Option<&str> {
                Some(&self.component.custom_id)
            }
            fn width(&self) -> u8 {
                5
            }
            fn to_dict(&self) -> Value {
                self.component.to_dict()
            }
            fn handle_submit(&mut self, _: &Interaction, data: &InteractionData, submitted: &SubmittedComponent) {
                self.values = Values::submit(data, submitted);
            }
            fn refresh_component(&mut self, component: &components::Component) {
                if let components::Component::$variant(model) = component {
                    self.component = model.clone();
                }
            }
        }
    )*};
}
inputs! {
    TextInput(TextInput);
    FileUpload(FileUploadComponent);
    RadioGroup(RadioGroupComponent);
    CheckboxGroup(CheckboxGroupComponent);
    Checkbox(CheckboxComponent);
}

pub(crate) struct LabelState {
    text: String,
    description: Option<String>,
}

impl Component for LabelState {
    fn type_(&self) -> ComponentType {
        ComponentType::Label
    }
    fn width(&self) -> u8 {
        5
    }
    fn to_dict(&self) -> Value {
        let mut dict = json!({ "type": 18, "label": self.text });
        if let Some(description) = &self.description {
            dict["description"] = description.as_str().into();
        }
        dict
    }
}

declare! {
    /// A heading and description for an input of a modal.
    ///
    /// ```
    /// use discord::ui::{Label, TextInput};
    /// let label = Label::new("Name", TextInput::new()).description("What should we call you?");
    /// ```
    Label(LabelState), text, description;
    /// A field for text in a modal.
    ///
    /// Put it into a [`Label`] to give it a heading. [`label`](Self::label) does so too, but Discord has
    /// deprecated it.
    TextInput(Input<components::TextInput>), component;
    /// A field for uploading files in a modal. It has to be inside a [`Label`].
    FileUpload(Input<components::FileUploadComponent>), component;
    /// A choice of one option in a modal. It has to be inside a [`Label`].
    ///
    /// ```
    /// use discord::ui::{Label, RadioGroup};
    /// let size = Label::new("Size", RadioGroup::new().options(["Small", "Large"]));
    /// ```
    RadioGroup(Input<components::RadioGroupComponent>), component;
    /// A choice of any number of options in a modal. It has to be inside a [`Label`].
    CheckboxGroup(Input<components::CheckboxGroupComponent>), component;
    /// A box to tick in a modal. It has to be inside a [`Label`].
    Checkbox(Input<components::CheckboxComponent>), component;
}

impl Label {
    /// Puts a heading of up to 45 characters above an input.
    pub fn new(text: impl Into<String>, component: impl IntoItem) -> Self {
        let label = Self::from_component(LabelState { text: text.into(), description: None });
        label.set_component(component);
        label
    }

    /// The input.
    pub fn component(&self) -> Item {
        self.item().accessory().expect("`new` is the only way to make a label, and it needs an input")
    }

    /// Replaces the input.
    pub fn set_component(&self, component: impl IntoItem) {
        self.item().set_accessory(component.into_item());
    }

    /// The input and everything inside it.
    pub fn walk_children(&self) -> Vec<Item> {
        self.item().walk_children()
    }
}
item_fields! {
    Label {
        /// Sets the heading, up to 45 characters.
        into text / get_text / set_text: String = text;
        /// Sets the text below the heading, up to 100 characters.
        nullable description / get_description / set_description: String = description;
    }
}

macro_rules! empty {
    ($($name:ident => $model:ident { $($field:ident: $value:expr),* };)*) => {$(
        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }
        impl $name {
            /// An input with default settings and a random custom ID.
            pub fn new() -> Self {
                Self::from_component(Input::new(components::$model {
                    custom_id: random_id(),
                    $($field: $value,)*
                    id: None,
                }))
            }
        }
        item_fields! {
            $name {
                /// Sets the ID that identifies the input in the modal, up to 100 characters.
                custom_id custom_id / get_custom_id / set_custom_id: String = component.custom_id;
            }
        }
    )*};
}
empty! {
    TextInput => TextInput {
        label: None, style: TextStyle::Short, placeholder: None, value: None, required: true,
        min_length: None, max_length: None
    };
    FileUpload => FileUploadComponent { min_values: None, max_values: None, required: true };
    RadioGroup => RadioGroupComponent { required: true, options: Vec::new() };
    CheckboxGroup => CheckboxGroupComponent {
        required: true, min_values: None, max_values: None, options: Vec::new()
    };
    Checkbox => CheckboxComponent { default: false };
}

item_fields! {
    TextInput {
        /// Sets the heading, up to 45 characters. Discord prefers a [`Label`] around the input.
        nullable label / get_label / set_label: String = component.label;
        /// Sets whether there is one line or several.
        plain style / get_style / set_style: TextStyle = component.style;
        /// Sets the text that is shown while the field is empty, up to 100 characters.
        nullable placeholder / get_placeholder / set_placeholder: String = component.placeholder;
        /// Sets the text that is already in the field, up to 4000 characters.
        nullable default / get_default / set_default: String = component.value;
        /// Sets whether the field must be filled in. It must by default.
        plain required / is_required / set_required: bool = component.required;
        /// Sets the lowest number of characters, from 0 to 4000.
        nullable min_length / get_min_length / set_min_length: u32 = component.min_length;
        /// Sets the highest number of characters, from 1 to 4000.
        nullable max_length / get_max_length / set_max_length: u32 = component.max_length;
    }
}
impl TextInput {
    /// What the user wrote, or the default if the modal was not submitted yet.
    pub fn value(&self) -> String {
        let state = self.0.component.lock();
        let value = match &state.values {
            Values { submitted: true, value, .. } => value.as_ref().and_then(Value::as_str),
            _ => state.component.value.as_deref(),
        };
        value.unwrap_or_default().to_owned()
    }
}
/// The text that was entered.
impl fmt::Display for TextInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.value())
    }
}

item_fields! {
    FileUpload {
        /// Sets how many files are needed at least, from 0 to 10.
        nullable min_values / get_min_values / set_min_values: u32 = component.min_values;
        /// Sets how many files can be uploaded, from 1 to 10.
        nullable max_values / get_max_values / set_max_values: u32 = component.max_values;
        /// Sets whether something must be uploaded. It must by default.
        plain required / is_required / set_required: bool = component.required;
    }
}
impl FileUpload {
    /// The files that were uploaded.
    pub fn values(&self) -> Vec<Attachment> {
        self.0.component.lock().values.files()
    }
}

macro_rules! options {
    ($($name:ident($option:ident);)*) => {$(
        impl $name {
            /// Sets the options, up to ten. Plain text works for options without other settings.
            ///
            /// # Panics
            ///
            /// Panics if there are more than ten.
            #[track_caller]
            #[must_use]
            pub fn options(self, options: impl IntoIterator<Item = impl Into<$option>>) -> Self {
                if let Err(error) = self.set_options(options) {
                    panic!("{error}");
                }
                self
            }

            /// The options.
            pub fn get_options(&self) -> Vec<$option> {
                self.0.component.lock().component.options.clone()
            }

            /// Replaces the options. An error if there are more than ten.
            pub fn set_options(&self, options: impl IntoIterator<Item = impl Into<$option>>) -> Result<()> {
                let options: Vec<_> = options.into_iter().map(Into::into).collect();
                if options.len() > 10 {
                    return Err(Error::value("maximum number of options already provided (10)"));
                }
                self.0.component.lock().component.options = options;
                Ok(())
            }

            /// Adds an option: its label, or the whole option if it needs other settings.
            pub fn add_option(&self, option: impl Into<$option>) -> Result<()> {
                let option = option.into();
                let options = &mut self.0.component.lock().component.options;
                if options.len() >= 10 {
                    return Err(Error::value("maximum number of options already provided (10)"));
                }
                options.push(option);
                Ok(())
            }

            /// Adds an option, like [`add_option`](Self::add_option).
            pub fn append_option(&self, option: $option) -> Result<()> {
                self.add_option(option)
            }
        }
    )*};
}
options! {
    RadioGroup(RadioGroupOption);
    CheckboxGroup(CheckboxGroupOption);
}

item_fields! {
    RadioGroup {
        /// Sets whether an option must be chosen. It must by default.
        plain required / is_required / set_required: bool = component.required;
    }
}
impl RadioGroup {
    /// The value of the chosen option.
    pub fn value(&self) -> Option<String> {
        self.0.component.lock().values.value.as_ref()?.as_str().map(str::to_owned)
    }
}

item_fields! {
    CheckboxGroup {
        /// Sets how many options must be chosen at least, from 0 to 10.
        nullable min_values / get_min_values / set_min_values: u32 = component.min_values;
        /// Sets how many options can be chosen, from 1 to 10.
        nullable max_values / get_max_values / set_max_values: u32 = component.max_values;
        /// Sets whether something must be chosen. It must by default.
        plain required / is_required / set_required: bool = component.required;
    }
}
impl CheckboxGroup {
    /// The values of the chosen options.
    pub fn values(&self) -> Vec<String> {
        self.0.component.lock().values.raw.clone()
    }
}

item_fields! {
    Checkbox {
        /// Sets whether the box starts out ticked.
        plain default / get_default / set_default: bool = component.default;
    }
}
impl Checkbox {
    /// Whether the box is ticked, or the default if the modal was not submitted yet.
    pub fn value(&self) -> bool {
        let state = self.0.component.lock();
        match &state.values {
            Values { submitted: true, value, .. } => value.as_ref().and_then(Value::as_bool).unwrap_or(false),
            _ => state.component.default,
        }
    }
}
