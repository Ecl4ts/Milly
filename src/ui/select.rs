//! Select menus.

use std::fmt;
use std::sync::Arc;

use serde_json::Value;

use super::item::{Component, Inner, item_callback, item_fields, item_methods, random_id};
use crate::abc::Snowflake;
use crate::app_commands::namespace::{self, OptionValue};
use crate::app_commands::{AppCommandChannel, AppCommandThread};
use crate::components::{self, SelectDefaultValue, SelectMenu, SelectOption};
use crate::enums::{ChannelType, ComponentType, SelectDefaultValueType};
use crate::errors::{Error, Result};
use crate::interactions::{InteractionData, SubmittedComponent};
use crate::{Attachment, Interaction, Member, MemberOrUser, Role, User};

/// A component with what the user entered in it.
pub(crate) struct Input<C> {
    pub(crate) component: C,
    pub(crate) values: Values,
}

impl<C> Input<C> {
    pub(crate) fn new(component: C) -> Self {
        Self { component, values: Values::default() }
    }
}

/// What the user entered.
#[derive(Default)]
pub(crate) struct Values {
    /// Whether the component was submitted, since an empty answer is an answer too.
    pub(crate) submitted: bool,
    pub(crate) value: Option<Value>,
    pub(crate) raw: Vec<String>,
    /// The models behind the IDs.
    pub(crate) selected: Vec<OptionValue>,
}

impl Values {
    fn select(
        kind: ComponentType,
        interaction: &Interaction,
        data: &InteractionData,
        raw: &[String],
    ) -> Self {
        let user = |id| namespace::user(interaction, data, id).map(OptionValue::User);
        let role = |id| namespace::role(interaction, data, id);
        let resolve = |id: &String| {
            let id = id.parse().ok()?;
            match kind {
                ComponentType::UserSelect => user(id),
                ComponentType::RoleSelect => role(id),
                ComponentType::MentionableSelect => user(id).or_else(|| role(id)),
                ComponentType::ChannelSelect => namespace::channel(interaction, data, id),
                _ => None,
            }
        };
        let selected = raw.iter().filter_map(resolve).collect();
        Self { submitted: true, value: None, raw: raw.to_vec(), selected }
    }

    pub(crate) fn submit(data: &InteractionData, submitted: &SubmittedComponent) -> Self {
        let file = |id: &String| Some(data.resolved.attachments.get(&id.parse().ok()?)?.clone());
        let files = submitted.values.iter().filter_map(file).map(OptionValue::Attachment);
        Self {
            submitted: true,
            value: submitted.value.clone(),
            raw: submitted.values.clone(),
            selected: files.collect(),
        }
    }

    pub(crate) fn files(&self) -> Vec<Attachment> {
        let file = |value: &OptionValue| match value {
            OptionValue::Attachment(file) => Some(file.clone()),
            _ => None,
        };
        self.selected.iter().filter_map(file).collect()
    }
}

impl Component for Input<SelectMenu> {
    fn type_(&self) -> ComponentType {
        self.component.type_
    }
    fn custom_id(&self) -> Option<&str> {
        Some(&self.component.custom_id)
    }
    fn width(&self) -> u8 {
        5
    }
    fn is_dispatchable(&self) -> bool {
        true
    }
    fn to_dict(&self) -> Value {
        self.component.to_dict()
    }
    fn refresh_state(&mut self, interaction: &Interaction, data: &InteractionData) {
        self.values = Values::select(self.component.type_, interaction, data, &data.values);
    }
    fn handle_submit(
        &mut self,
        interaction: &Interaction,
        data: &InteractionData,
        submitted: &SubmittedComponent,
    ) {
        self.values = Values::select(self.component.type_, interaction, data, &submitted.values);
    }
    fn refresh_component(&mut self, component: &components::Component) {
        if let components::Component::SelectMenu(menu) = component {
            self.component = menu.clone();
        }
    }
}

/// A user or role that was picked in a [`MentionableSelect`].
#[derive(Clone, Debug)]
pub enum Mentionable {
    /// A user, which is a member if the message is in a guild that they are in.
    User(MemberOrUser),
    /// A role.
    Role(Role),
}

/// A channel or thread that was picked in a [`ChannelSelect`].
#[derive(Clone, Debug)]
pub enum SelectedChannel {
    /// A channel.
    Channel(AppCommandChannel),
    /// A thread.
    Thread(AppCommandThread),
}

impl Snowflake for Mentionable {
    fn id(&self) -> u64 {
        match self {
            Self::User(user) => user.id(),
            Self::Role(role) => role.id(),
        }
    }
}

impl Snowflake for SelectedChannel {
    fn id(&self) -> u64 {
        match self {
            Self::Channel(channel) => channel.id,
            Self::Thread(thread) => thread.id,
        }
    }
}

macro_rules! default_value {
    ($($type:ty => $function:ident),*) => {
        $(
            impl From<$type> for SelectDefaultValue {
                fn from(value: $type) -> Self {
                    Self::$function(value)
                }
            }
            impl From<&$type> for SelectDefaultValue {
                fn from(value: &$type) -> Self {
                    Self::$function(value)
                }
            }
        )*
    };
}
default_value!(User => from_user, Member => from_user, MemberOrUser => from_user, Role => from_role);

macro_rules! selects {
    ($($(#[$doc:meta])* $name:ident($($kind:ident)|+), required: $required:literal;)*) => {
        $(
            $(#[$doc])*
            #[derive(Clone)]
            pub struct $name(pub(crate) Arc<Inner<Input<SelectMenu>>>);
            item_methods!($name(Input<SelectMenu>), |item| matches!(item.type_(), $(ComponentType::$kind)|+));
            item_callback!($name);
            item_fields! {
                $name {
                    /// Sets the ID that identifies the menu in interactions. Needed for persistent views.
                    custom_id custom_id / get_custom_id / set_custom_id: String = component.custom_id;
                    /// Sets the text that is shown while nothing is selected, up to 150 characters.
                    nullable placeholder / get_placeholder / set_placeholder: String = component.placeholder;
                    /// Sets how many choices have to be made, from 0 to 25. The default is 1.
                    plain min_values / get_min_values / set_min_values: u32 = component.min_values;
                    /// Sets how many choices can be made, from 1 to 25. The default is 1.
                    plain max_values / get_max_values / set_max_values: u32 = component.max_values;
                    /// Sets whether the menu is greyed out.
                    plain disabled / is_disabled / set_disabled: bool = component.disabled;
                    /// Sets whether the menu must be filled in. This only matters in modals.
                    plain required / is_required / set_required: bool = component.required;
                }
            }

            impl Default for $name {
                fn default() -> Self {
                    Self::new()
                }
            }

            impl $name {
                /// A menu with a random custom ID, in which one choice can be made.
                pub fn new() -> Self {
                    let [type_, ..] = [$(ComponentType::$kind),+];
                    Self::from_component(Input::new(SelectMenu {
                        type_,
                        custom_id: random_id(),
                        placeholder: None,
                        min_values: 1,
                        max_values: 1,
                        required: $required,
                        options: Vec::new(),
                        disabled: false,
                        channel_types: Vec::new(),
                        default_values: Vec::new(),
                        id: None,
                    }))
                }
            }

            impl fmt::Debug for $name {
                fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                    let state = self.0.component.lock();
                    let menu = &state.component;
                    write!(
                        f,
                        concat!("<", stringify!($name), " custom_id={:?} placeholder={:?} min_values={} max_values={} disabled={}>"),
                        menu.custom_id, menu.placeholder, menu.min_values, menu.max_values, menu.disabled
                    )
                }
            }
        )*
    };
}

selects! {
    /// A menu with options that you write yourself. Cloning it is cheap, and clones are the same menu.
    ///
    /// ```
    /// use discord::prelude::*;
    /// use discord::{SelectOption, ui::Select};
    ///
    /// # #[derive(Default)]
    /// struct Colours;
    ///
    /// #[ui::view]
    /// impl Colours {
    ///     #[ui::select(
    ///         placeholder = "Choose your favourite colour...",
    ///         options = [SelectOption::new("Red").emoji("🟥"), SelectOption::new("Blue").emoji("🟦")],
    ///     )]
    ///     async fn colour(&self, interaction: Interaction, select: Select) {
    ///         let text = format!("Your favourite colour is {}", select.values()[0]);
    ///         interaction.response.send_message(text).await?;
    ///     }
    /// }
    /// ```
    Select(Select), required: true;
    /// A menu of the members of the guild. In a private message it has the user and the bot.
    UserSelect(UserSelect), required: false;
    /// A menu of the roles of the guild.
    RoleSelect(RoleSelect), required: false;
    /// A menu of both the members and the roles of the guild.
    MentionableSelect(MentionableSelect), required: false;
    /// A menu of the channels of the guild.
    ChannelSelect(ChannelSelect), required: false;
}

item_fields! {
    ChannelSelect {
        /// Sets which types of channels are offered. All of them by default.
        into channel_types / get_channel_types / set_channel_types: Vec<ChannelType> = component.channel_types;
    }
}

impl Select {
    /// Sets the options, up to 25.
    #[must_use]
    pub fn options(self, options: impl IntoIterator<Item = impl Into<SelectOption>>) -> Self {
        self.set_options(options);
        self
    }

    /// The options of the menu.
    pub fn get_options(&self) -> Vec<SelectOption> {
        self.0.component.lock().component.options.clone()
    }

    /// Replaces the options. Edit the message to show it.
    pub fn set_options(&self, options: impl IntoIterator<Item = impl Into<SelectOption>>) {
        let options = options.into_iter().map(Into::into).collect();
        self.0.component.lock().component.options = options;
    }

    /// Adds an option: `add_option("Red")`, or `add_option(SelectOption::new("Red").emoji("🟥"))` for more than
    /// a label. Fails if there are 25 already.
    pub fn add_option(&self, option: impl Into<SelectOption>) -> Result<&Self> {
        self.append_option(option.into())
    }

    /// Adds an option. Fails if there are 25 already.
    pub fn append_option(&self, option: SelectOption) -> Result<&Self> {
        let mut state = self.0.component.lock();
        if state.component.options.len() >= 25 {
            return Err(Error::value("maximum number of options already provided (25)"));
        }
        state.component.options.push(option);
        drop(state);
        Ok(self)
    }

    /// The values of the options that the user picked.
    pub fn values(&self) -> Vec<String> {
        self.0.component.lock().values.raw.clone()
    }
}

macro_rules! model_select {
    ($name:ident -> $value:ty, $default:path, $doc:literal, $($pattern:pat => $out:expr),+) => {
        impl $name {
            #[doc = concat!("The ", $doc, " that the user picked.")]
            pub fn values(&self) -> Vec<$value> {
                let state = self.0.component.lock();
                let convert = |value: &OptionValue| match value.clone() {
                    $($pattern => Some($out),)+
                    _ => None,
                };
                state.values.selected.iter().filter_map(convert).collect()
            }

            /// What is selected before the user changes it.
            pub fn get_default_values(&self) -> Vec<SelectDefaultValue> {
                self.0.component.lock().component.default_values.clone()
            }
        }
        model_select!(@defaults $name $default, $doc);
    };
    (@defaults MentionableSelect $default:path, $doc:literal) => {
        impl MentionableSelect {
            /// Sets what is selected before the user changes it: users, members, roles, or a
            /// [`SelectDefaultValue`] for a plain ID.
            #[must_use]
            pub fn default_values(self, values: impl IntoIterator<Item = impl Into<SelectDefaultValue>>) -> Self {
                self.set_default_values(values);
                self
            }

            /// Replaces the default values. Edit the message to show it.
            pub fn set_default_values(&self, values: impl IntoIterator<Item = impl Into<SelectDefaultValue>>) {
                let values = values.into_iter().map(Into::into).collect();
                self.0.component.lock().component.default_values = values;
            }
        }
    };
    (@defaults $name:ident $default:path, $doc:literal) => {
        impl $name {
            #[doc = concat!("Sets which ", $doc, " are selected before the user changes it: models or IDs.")]
            #[must_use]
            pub fn default_values(self, values: impl IntoIterator<Item = impl Snowflake>) -> Self {
                self.set_default_values(values);
                self
            }

            /// Replaces the default values. Edit the message to show it.
            pub fn set_default_values(&self, values: impl IntoIterator<Item = impl Snowflake>) {
                let value = |value| SelectDefaultValue::new(Snowflake::id(&value), $default);
                let values = values.into_iter().map(value).collect();
                self.0.component.lock().component.default_values = values;
            }
        }
    };
}
model_select!(UserSelect -> MemberOrUser, SelectDefaultValueType::User, "users", OptionValue::User(user) => user);
model_select!(RoleSelect -> Role, SelectDefaultValueType::Role, "roles", OptionValue::Role(role) => role);
model_select!(MentionableSelect -> Mentionable, SelectDefaultValueType::User, "users and roles",
    OptionValue::User(user) => Mentionable::User(user), OptionValue::Role(role) => Mentionable::Role(role));
model_select!(ChannelSelect -> SelectedChannel, SelectDefaultValueType::Channel, "channels",
    OptionValue::Channel(channel) => SelectedChannel::Channel(channel),
    OptionValue::Thread(thread) => SelectedChannel::Thread(thread));
