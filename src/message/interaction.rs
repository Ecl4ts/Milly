//! What a message says about the interaction that it responds to.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;

use super::Message;
use crate::Guild;
use crate::enums::InteractionType;
use crate::internal;
use crate::member::{MemberOrUser, MemberPayload};
use crate::state::State;
use crate::user::{User, UserData};

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct InteractionData {
    #[serde(deserialize_with = "internal::id")]
    pub(crate) id: u64,
    #[serde(rename = "type")]
    type_: InteractionType,
    #[serde(default, deserialize_with = "internal::nullable")]
    name: String,
    user: Arc<UserData>,
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    member: Option<MemberPayload>,
}

/// The interaction that a message responds to, in the format that Discord replaced by
/// [`MessageInteractionMetadata`].
#[derive(Clone)]
#[non_exhaustive]
pub struct MessageInteraction {
    /// The ID of the interaction.
    pub id: u64,
    /// The type of interaction.
    pub type_: InteractionType,
    /// The name of the command.
    pub name: String,
    /// Who used the command.
    pub user: MemberOrUser,
}
handle!(@id MessageInteraction);

impl MessageInteraction {
    pub(super) fn new(state: &State, guild: Option<&Guild>, data: &InteractionData) -> Self {
        let user = match (guild, &data.member) {
            (Some(guild), Some(member)) => {
                guild.member(&Arc::new(member.clone().into_data(data.user.clone()))).into()
            }
            _ => User::new(state, data.user.clone()).into(),
        };
        Self { id: data.id, type_: data.type_, name: data.name.clone(), user }
    }
}

impl fmt::Debug for MessageInteraction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<MessageInteraction id={} name={:?} type={:?} user={:?}>",
            self.id, self.name, self.type_, self.user
        )
    }
}

#[derive(Clone, Debug, Deserialize)]
pub(super) struct InteractionMetadataData {
    #[serde(deserialize_with = "internal::id")]
    id: u64,
    #[serde(rename = "type")]
    type_: InteractionType,
    user: Arc<UserData>,
    #[serde(default, deserialize_with = "internal::nullable")]
    authorizing_integration_owners: HashMap<String, Value>,
    #[serde(default, deserialize_with = "internal::opt_id")]
    original_response_message_id: Option<u64>,
    #[serde(default, deserialize_with = "internal::opt_id")]
    interacted_message_id: Option<u64>,
    #[serde(default)]
    triggering_interaction_metadata: Option<Box<InteractionMetadataData>>,
    #[serde(default)]
    target_user: Option<Arc<UserData>>,
    #[serde(default, deserialize_with = "internal::opt_id")]
    target_message_id: Option<u64>,
}

/// The interaction that a message responds to, from [`Message::interaction_metadata`].
#[derive(Clone)]
#[non_exhaustive]
pub struct MessageInteractionMetadata {
    /// The ID of the interaction.
    pub id: u64,
    /// The type of interaction.
    pub type_: InteractionType,
    /// Who caused the interaction.
    pub user: User,
    /// The original response, if the message is a followup.
    pub original_response_message_id: Option<u64>,
    /// The message with the component that was used, if a component caused the interaction.
    pub interacted_message_id: Option<u64>,
    /// The interaction that opened the modal, if submitting a modal caused the interaction.
    pub modal_interaction: Option<Box<MessageInteractionMetadata>>,
    /// Who the user command was used on.
    pub target_user: Option<User>,
    /// The message that the message command was used on.
    pub target_message_id: Option<u64>,
    owners: HashMap<i32, u64>,
    guild_id: Option<u64>,
    state: State,
}
handle!(@id MessageInteractionMetadata);

impl MessageInteractionMetadata {
    pub(super) fn new(state: &State, guild: Option<&Guild>, data: &InteractionMetadataData) -> Self {
        let owners = data.authorizing_integration_owners.iter().filter_map(|(kind, owner)| {
            let owner = owner.as_str().and_then(|id| id.parse().ok()).or_else(|| owner.as_u64())?;
            Some((kind.parse().ok()?, owner))
        });
        let modal = data.triggering_interaction_metadata.as_deref();
        Self {
            id: data.id,
            type_: data.type_,
            user: User::new(state, data.user.clone()),
            original_response_message_id: data.original_response_message_id,
            interacted_message_id: data.interacted_message_id,
            modal_interaction: modal.map(|data| Box::new(Self::new(state, guild, data))),
            target_user: data.target_user.clone().map(|user| User::new(state, user)),
            target_message_id: data.target_message_id,
            owners: owners.collect(),
            guild_id: guild.map(|guild| guild.id),
            state: state.clone(),
        }
    }

    /// The original response from the cache, if the message is a followup.
    pub fn original_response_message(&self) -> Option<Message> {
        self.state.get_message(self.original_response_message_id?)
    }

    /// The message with the component that was used, from the cache.
    pub fn interacted_message(&self) -> Option<Message> {
        self.state.get_message(self.interacted_message_id?)
    }

    /// The message that the message command was used on, from the cache.
    pub fn target_message(&self) -> Option<Message> {
        self.state.get_message(self.target_message_id?)
    }

    /// Whether the app that responded is installed in the guild of the message.
    pub fn is_guild_integration(&self) -> bool {
        self.guild_id.is_some_and(|guild_id| self.owners.get(&0) == Some(&guild_id))
    }

    /// Whether the app that responded is installed for the user who caused the interaction.
    pub fn is_user_integration(&self) -> bool {
        self.owners.get(&1) == Some(&self.user.id)
    }
}

impl fmt::Debug for MessageInteractionMetadata {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<MessageInteraction id={} type={:?} user={:?}>", self.id, self.type_, self.user)
    }
}
