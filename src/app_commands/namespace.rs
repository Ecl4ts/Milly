//! The options that a user filled in.

use std::fmt;
use std::sync::Arc;

use serde_json::Value;

use super::models::{AppCommandChannel, AppCommandThread, ResolvedChannel};
use crate::attachment::Attachment;
use crate::enums::AppCommandOptionType;
use crate::interactions::{InteractionData, OptionData};
use crate::member::MemberOrUser;
use crate::message::Message;
use crate::user::User;
use crate::{Interaction, Object, Role};

/// The value of one option of a slash command, before it is turned into the parameter's type.
///
/// Users, channels and the like are complete objects, because Discord sends them along. If one is missing from
/// what Discord sent it is an [`Object`](Self::Object) with just the ID.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum OptionValue {
    /// Text. While an option is being autocompleted this can also be the value of a number option.
    String(String),
    /// A whole number.
    Integer(i64),
    /// A number.
    Number(f64),
    /// True or false.
    Boolean(bool),
    /// A user, which is a member if the command was used in a guild that they are in.
    User(MemberOrUser),
    /// A channel.
    Channel(AppCommandChannel),
    /// A thread.
    Thread(AppCommandThread),
    /// A role.
    Role(Role),
    /// An uploaded file.
    Attachment(Attachment),
    /// A message. Only context menus have these.
    Message(Message),
    /// Something that Discord sent only the ID of.
    Object(Object),
}

impl fmt::Display for OptionValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::String(value) => f.write_str(value),
            Self::Integer(value) => write!(f, "{value}"),
            Self::Number(value) => write!(f, "{}", super::Number::Float(*value)),
            Self::Boolean(value) => f.write_str(if *value { "True" } else { "False" }),
            Self::User(value) => write!(f, "{}", value.to_user()),
            Self::Channel(value) => write!(f, "{value}"),
            Self::Thread(value) => write!(f, "{value}"),
            Self::Role(value) => write!(f, "{value}"),
            Self::Attachment(value) => f.write_str(&value.url),
            Self::Message(value) => write!(f, "{value:?}"),
            Self::Object(value) => write!(f, "{value:?}"),
        }
    }
}

/// The options that a user filled in, by name.
///
/// ```no_run
/// # fn example(interaction: discord::Interaction) {
/// let namespace = interaction.namespace();
/// if let Some(fruit) = namespace.get("fruit") {
///     println!("{fruit}");
/// }
/// # }
/// ```
///
/// This is useful in autocomplete, to look at the options that were filled in before. discord.py gives `None`
/// for every attribute that is missing, and so does [`get`](Self::get).
#[derive(Clone, Default)]
pub struct Namespace(Arc<Vec<(String, OptionValue)>>);

impl Namespace {
    pub(crate) fn new(interaction: &Interaction, data: &InteractionData, options: &[OptionData]) -> Self {
        let mut values = Vec::with_capacity(options.len());
        for option in options {
            if let Some(value) = option_value(interaction, data, option) {
                values.push((option.name.clone(), value));
            }
        }
        Self(Arc::new(values))
    }

    /// The value of an option, or `None` if the user did not fill it in.
    pub fn get(&self, name: &str) -> Option<&OptionValue> {
        self.0.iter().find(|(key, _)| key == name).map(|(_, value)| value)
    }

    /// Whether the user filled in an option.
    pub fn contains(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    /// The names and values of the options.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &OptionValue)> {
        self.0.iter().map(|(name, value)| (name.as_str(), value))
    }

    /// How many options were filled in.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether no options were filled in.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for Namespace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<Namespace")?;
        for (name, value) in self.iter() {
            match value {
                OptionValue::String(value) => write!(f, " {name}={value:?}")?,
                value => write!(f, " {name}={value}")?,
            }
        }
        f.write_str(">")
    }
}

fn option_value(
    interaction: &Interaction,
    data: &InteractionData,
    option: &OptionData,
) -> Option<OptionValue> {
    let value = option.value.as_ref()?;
    match option.kind {
        AppCommandOptionType::String | AppCommandOptionType::Integer | AppCommandOptionType::Boolean => {
            plain_value(value)
        }
        // An empty value or null happens while the option is being typed.
        AppCommandOptionType::Number => match value {
            Value::String(text) if text.is_empty() => Some(OptionValue::Number(f64::NAN)),
            Value::Null => Some(OptionValue::Number(f64::NAN)),
            Value::Number(number) if !option.focused => number.as_f64().map(OptionValue::Number),
            value => plain_value(value),
        },
        kind => {
            let id = match value {
                Value::String(text) => text.parse().ok()?,
                value => value.as_u64()?,
            };
            let resolved = match kind {
                AppCommandOptionType::User => user(interaction, data, id).map(OptionValue::User),
                AppCommandOptionType::Channel => channel(interaction, data, id),
                AppCommandOptionType::Role => role(interaction, data, id),
                AppCommandOptionType::Mentionable => {
                    user(interaction, data, id).map(OptionValue::User).or_else(|| role(interaction, data, id))
                }
                AppCommandOptionType::Attachment => data.resolved.attachments.get(&id).map(|attachment| {
                    let mut attachment = attachment.clone();
                    attachment.http = (&interaction.state().http).into();
                    OptionValue::Attachment(attachment)
                }),
                _ => return None,
            };
            Some(resolved.unwrap_or(OptionValue::Object(Object::new(id))))
        }
    }
}

fn plain_value(value: &Value) -> Option<OptionValue> {
    Some(match value {
        Value::String(value) => OptionValue::String(value.clone()),
        Value::Bool(value) => OptionValue::Boolean(*value),
        Value::Number(value) => match value.as_i64() {
            Some(value) => OptionValue::Integer(value),
            None => OptionValue::Number(value.as_f64()?),
        },
        _ => return None,
    })
}

/// A user that was sent with an interaction: a member if it came with one.
pub(crate) fn user(interaction: &Interaction, data: &InteractionData, id: u64) -> Option<MemberOrUser> {
    let user = data.resolved.users.get(&id)?;
    if let (Some(member), Some(guild)) = (data.resolved.members.get(&id), interaction.guild()) {
        return Some(MemberOrUser::Member(guild.member_from_payload(member.clone(), user)));
    }
    Some(MemberOrUser::User(User::new(interaction.state(), user.clone())))
}

pub(crate) fn role(interaction: &Interaction, data: &InteractionData, id: u64) -> Option<OptionValue> {
    let role = data.resolved.roles.get(&id)?;
    Some(OptionValue::Role(interaction.guild()?.role(role)))
}

pub(crate) fn channel(interaction: &Interaction, data: &InteractionData, id: u64) -> Option<OptionValue> {
    let state = interaction.state();
    Some(match data.resolved.channels.get(&id)? {
        ResolvedChannel::Channel(channel) => {
            OptionValue::Channel(AppCommandChannel::new(state, interaction.guild_id, channel.clone()))
        }
        ResolvedChannel::Thread(thread) => {
            OptionValue::Thread(AppCommandThread::new(state, interaction.guild_id, thread.clone()))
        }
    })
}

pub(crate) fn message(interaction: &Interaction, data: &InteractionData, id: u64) -> Option<Message> {
    let message = data.resolved.messages.get(&id)?;
    let state = interaction.state();
    let mut message = (**message).clone();
    // Discord leaves the guild out of resolved messages.
    message.guild_id = message.guild_id.or(interaction.guild_id);
    let channel = state.messageable(message.channel_id, message.guild_id);
    Some(Message::new(state, channel, Arc::new(message)))
}
