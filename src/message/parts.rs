//! Small objects that only some messages have.

use std::fmt;
use std::time::Duration;

use serde::Deserialize;

use super::Message;
use crate::abc::Snowflake;
use crate::asset::{Asset, AssetHash, Http};
use crate::enums::PurchaseNotificationType;
use crate::internal;
use crate::user::User;
use crate::utils::{DateTime, utcnow};

/// The activity in a message that a game sent to invite others, see
/// [`MessageExtras::activity`](super::MessageExtras::activity).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct MessageActivity {
    /// The kind of invite: 1 to join, 2 to spectate, 3 to listen, 5 to ask to join.
    #[serde(rename = "type", default, deserialize_with = "internal::lenient_i32")]
    pub type_: i32,
    /// The party that the invite belongs to.
    #[serde(default)]
    pub party_id: Option<String>,
}

/// The Rich Presence application of a message.
#[derive(Clone, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct MessageApplication {
    /// The ID of the application.
    #[serde(deserialize_with = "internal::id")]
    pub id: u64,
    /// The name of the application.
    pub name: String,
    /// The description of the application.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub description: String,
    #[serde(default)]
    icon: Option<AssetHash>,
    #[serde(default)]
    cover_image: Option<AssetHash>,
    #[serde(skip)]
    pub(crate) http: Http,
}

impl MessageApplication {
    /// The icon of the application.
    pub fn icon(&self) -> Option<Asset> {
        Some(Asset::from_app_icon(self.http.get().ok()?, self.id, self.icon.as_ref()?, "icon"))
    }
    /// The Rich Presence cover image of the application.
    pub fn cover(&self) -> Option<Asset> {
        Some(Asset::from_app_icon(self.http.get().ok()?, self.id, self.cover_image.as_ref()?, "cover_image"))
    }
}

impl fmt::Display for MessageApplication {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}
impl fmt::Debug for MessageApplication {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<MessageApplication id={} name={:?}>", self.id, self.name)
    }
}

/// What was bought in a message of type `MessageType::RoleSubscriptionPurchase`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct RoleSubscriptionInfo {
    /// The ID of the SKU and listing that the user is subscribed to.
    #[serde(deserialize_with = "internal::id")]
    pub role_subscription_listing_id: u64,
    /// The name of the tier that the user is subscribed to.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub tier_name: String,
    /// The number of months that the user has been subscribed for.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub total_months_subscribed: u32,
    /// Whether this renews a subscription instead of starting one.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub is_renewal: bool,
}

/// What a message of type `MessageType::PurchaseNotification` announces.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct PurchaseNotification {
    #[serde(rename = "type", default)]
    pub(crate) type_: PurchaseNotificationType,
    /// The product, if one was bought in the guild's shop.
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    pub guild_product_purchase: Option<GuildProductPurchase>,
}

/// A product that someone bought in a guild. Two are equal if their listings are.
#[derive(Clone, Debug, Deserialize)]
#[non_exhaustive]
pub struct GuildProductPurchase {
    /// The ID of the listing of the product.
    #[serde(deserialize_with = "internal::id")]
    pub listing_id: u64,
    /// The name of the product.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub product_name: String,
}
impl PartialEq for GuildProductPurchase {
    fn eq(&self, other: &Self) -> bool {
        self.listing_id == other.listing_id
    }
}
impl Eq for GuildProductPurchase {}
impl std::hash::Hash for GuildProductPurchase {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.listing_id.hash(state);
    }
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct CallData {
    #[serde(default, deserialize_with = "internal::ids")]
    participants: Box<[u64]>,
    #[serde(default)]
    ended_timestamp: Option<DateTime>,
}

/// The call in a message of type `MessageType::Call`, in a private channel.
#[derive(Clone)]
#[non_exhaustive]
pub struct CallMessage {
    /// When the call ended, if it did.
    pub ended_timestamp: Option<DateTime>,
    /// The users who took part and that the bot knows.
    pub participants: Vec<User>,
    pub(super) participant_ids: Box<[u64]>,
    started_at: DateTime,
}

impl CallMessage {
    pub(super) fn new(data: &CallData, message: &Message) -> Self {
        let participants = data
            .participants
            .iter()
            .filter_map(|&id| {
                if id == message.author.id {
                    Some(message.author.to_user())
                } else {
                    message.state.get_user(id)
                }
            })
            .collect();
        Self {
            ended_timestamp: data.ended_timestamp,
            participants,
            participant_ids: data.participants.clone(),
            started_at: message.created_at(),
        }
    }

    /// How long the call took, or has taken until now if it is still going on.
    pub fn duration(&self) -> Duration {
        (self.ended_timestamp.unwrap_or_else(utcnow) - self.started_at).to_std().unwrap_or_default()
    }

    /// Whether the call has ended.
    pub fn is_ended(&self) -> bool {
        self.ended_timestamp.is_some()
    }
}

impl fmt::Debug for CallMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<CallMessage participants={:?}>", self.participants)
    }
}
