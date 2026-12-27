//! Integrations: bots, Twitch and YouTube accounts that are connected to a guild.

use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

use serde::Deserialize;

use crate::abc::Snowflake;
use crate::enums::ExpireBehaviour;
use crate::internal::{self, JsonMap};
use crate::state::State;
use crate::user::{User, UserData};
use crate::utils::{DateTime, utcnow};
use crate::{Guild, Result, Role};

/// The account behind an integration.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct IntegrationAccount {
    /// The ID on the other platform.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub id: String,
    /// The name of the account.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub name: String,
}

#[derive(Debug, Deserialize)]
struct ApplicationPayload {
    #[serde(deserialize_with = "internal::id")]
    id: u64,
    #[serde(default, deserialize_with = "internal::nullable")]
    name: String,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default, deserialize_with = "internal::nullable")]
    description: String,
    #[serde(default, deserialize_with = "internal::nullable")]
    summary: String,
    #[serde(default)]
    bot: Option<UserData>,
}

/// The application behind a [`BotIntegration`].
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct IntegrationApplication {
    /// The ID of the application.
    pub id: u64,
    /// The name of the application.
    pub name: String,
    /// The hash of the application's icon.
    pub icon: Option<String>,
    /// The description. Can be empty.
    pub description: String,
    /// The summary. Discord always leaves it empty now.
    pub summary: String,
    /// The bot of the application.
    pub user: Option<User>,
}

impl IntegrationApplication {
    fn new(state: &State, payload: ApplicationPayload) -> Self {
        Self {
            id: payload.id,
            name: payload.name,
            icon: payload.icon,
            description: payload.description,
            summary: payload.summary,
            user: payload.bot.map(|user| User::new(state, Arc::new(user))),
        }
    }
}

/// Any integration object, with the fields of every type.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct IntegrationPayload {
    #[serde(deserialize_with = "internal::id")]
    id: u64,
    #[serde(rename = "type", deserialize_with = "internal::nullable")]
    type_: String,
    #[serde(deserialize_with = "internal::nullable")]
    name: String,
    #[serde(deserialize_with = "internal::nullable")]
    account: IntegrationAccount,
    user: Option<UserData>,
    #[serde(deserialize_with = "internal::nullable")]
    enabled: bool,
    #[serde(deserialize_with = "internal::nullable")]
    scopes: Vec<String>,
    #[serde(deserialize_with = "internal::nullable")]
    revoked: bool,
    #[serde(rename = "expire_behavior")]
    expire_behaviour: ExpireBehaviour,
    #[serde(deserialize_with = "internal::nullable")]
    expire_grace_period: u32,
    synced_at: Option<DateTime>,
    #[serde(deserialize_with = "internal::opt_id")]
    role_id: Option<u64>,
    #[serde(deserialize_with = "internal::nullable")]
    syncing: bool,
    #[serde(deserialize_with = "internal::nullable")]
    enable_emoticons: bool,
    #[serde(deserialize_with = "internal::nullable")]
    subscriber_count: u32,
    application: Option<ApplicationPayload>,
    #[serde(deserialize_with = "internal::opt_id")]
    application_id: Option<u64>,
}

/// What all integrations have in common. Reach it through [`Integration`], [`StreamIntegration`] or
/// [`BotIntegration`], which dereference to it.
#[derive(Clone)]
#[non_exhaustive]
pub struct IntegrationData {
    /// The integration's unique ID.
    pub id: u64,
    /// The name of the integration.
    pub name: String,
    /// The guild the integration belongs to.
    pub guild: Guild,
    /// The type: `twitch`, `youtube`, `discord` for bots, or `guild_subscription`.
    pub type_: String,
    /// Whether the integration is on.
    pub enabled: bool,
    /// The connected account.
    pub account: IntegrationAccount,
    /// The user who added the integration.
    pub user: Option<User>,
    /// The OAuth2 scopes that the application was authorised for.
    pub scopes: Vec<String>,
}

impl IntegrationData {
    /// Removes the integration from the guild, along with its webhooks and bot. Needs `manage_guild`.
    pub fn delete(&self) -> DeleteIntegration {
        DeleteIntegration::new(self.guild.clone(), self.id)
    }
}

/// An integration of a guild.
///
/// Dereferences to [`IntegrationData`], so `integration.name` works without matching.
#[derive(Clone)]
#[non_exhaustive]
pub enum Integration {
    /// A Twitch or YouTube account.
    Stream(StreamIntegration),
    /// A bot.
    Bot(BotIntegration),
    /// Any other type, such as `guild_subscription`.
    Other(Arc<IntegrationData>),
}

impl Deref for Integration {
    type Target = IntegrationData;
    fn deref(&self) -> &IntegrationData {
        match self {
            Self::Stream(integration) => integration,
            Self::Bot(integration) => integration,
            Self::Other(integration) => integration,
        }
    }
}
handle!(@id Integration);

impl Integration {
    pub(crate) fn new(guild: &Guild, payload: IntegrationPayload) -> Self {
        let common = IntegrationData {
            id: payload.id,
            name: payload.name,
            guild: guild.clone(),
            type_: payload.type_,
            enabled: payload.enabled,
            account: payload.account,
            user: payload.user.map(|user| User::new(&guild.state, Arc::new(user))),
            scopes: payload.scopes,
        };
        match (common.type_.as_str(), payload.application) {
            ("twitch" | "youtube", _) => {
                let data = StreamIntegrationData {
                    common,
                    syncing: payload.syncing,
                    enable_emoticons: payload.enable_emoticons,
                    expire_behaviour: payload.expire_behaviour,
                    expire_grace_period: payload.expire_grace_period,
                    synced_at: payload.synced_at,
                    revoked: payload.revoked,
                    subscriber_count: payload.subscriber_count,
                    role_id: payload.role_id,
                };
                Self::Stream(StreamIntegration { data: Arc::new(data) })
            }
            ("discord", Some(application)) => {
                let application = IntegrationApplication::new(&guild.state, application);
                Self::Bot(BotIntegration { data: Arc::new(BotIntegrationData { common, application }) })
            }
            _ => Self::Other(Arc::new(common)),
        }
    }

    /// For INTEGRATION_CREATE and INTEGRATION_UPDATE.
    pub(crate) fn from_event(guild: &Guild, raw: &str) -> serde_json::Result<Self> {
        Ok(Self::new(guild, serde_json::from_str(raw)?))
    }
}

impl fmt::Debug for Integration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stream(integration) => integration.fmt(f),
            Self::Bot(integration) => integration.fmt(f),
            Self::Other(data) => write!(f, "<Integration id={} name={:?}>", data.id, data.name),
        }
    }
}

macro_rules! integration_type {
    ($name:ident => $data:ident) => {
        handle!($name => $data);
        impl Deref for $data {
            type Target = IntegrationData;
            fn deref(&self) -> &IntegrationData {
                &self.common
            }
        }
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "<{} id={} name={:?}>", stringify!($name), self.id, self.name)
            }
        }
    };
}

/// What is stored about a [`StreamIntegration`], in addition to what all integrations have.
#[derive(Clone)]
#[non_exhaustive]
pub struct StreamIntegrationData {
    common: IntegrationData,
    /// Whether the integration is syncing right now.
    pub syncing: bool,
    /// Whether the emoticons of the account are synced. Only for Twitch.
    pub enable_emoticons: bool,
    /// What happens to members whose subscription ends.
    pub expire_behaviour: ExpireBehaviour,
    /// How many days it takes until that happens.
    pub expire_grace_period: u32,
    /// When the integration was last synced.
    pub synced_at: Option<DateTime>,
    /// Whether the integration was revoked.
    pub revoked: bool,
    /// How many subscribers the account has.
    pub subscriber_count: u32,
    role_id: Option<u64>,
}

/// A Twitch or YouTube account that is connected to a guild.
#[derive(Clone)]
pub struct StreamIntegration {
    data: Arc<StreamIntegrationData>,
}
integration_type!(StreamIntegration => StreamIntegrationData);

impl StreamIntegration {
    /// What happens to members whose subscription ends.
    pub fn expire_behavior(&self) -> ExpireBehaviour {
        self.expire_behaviour
    }

    /// The role that subscribers get.
    pub fn role(&self) -> Option<Role> {
        self.guild.get_role(self.role_id?)
    }

    /// Changes the integration. Needs `manage_guild`.
    pub fn edit(&self) -> EditIntegration {
        EditIntegration::new(self.guild.clone(), self.id)
    }

    /// Syncs the integration and sets `synced_at` to the current time. Needs `manage_guild`.
    pub async fn sync(&mut self) -> Result<()> {
        let route = route!(POST "/guilds/{guild_id}/integrations/{integration_id}/sync",
            guild_id = self.guild.id, integration_id = self.id);
        self.guild.state.http.execute(route).await?;
        Arc::make_mut(&mut self.data).synced_at = Some(utcnow());
        Ok(())
    }
}

/// What is stored about a [`BotIntegration`], in addition to what all integrations have.
#[derive(Clone)]
#[non_exhaustive]
pub struct BotIntegrationData {
    common: IntegrationData,
    /// The application of the bot.
    pub application: IntegrationApplication,
}

/// A bot in a guild.
#[derive(Clone)]
pub struct BotIntegration {
    data: Arc<BotIntegrationData>,
}
integration_type!(BotIntegration => BotIntegrationData);

/// What is stored about a [`PartialIntegration`], which dereferences to it.
#[non_exhaustive]
pub struct PartialIntegrationData {
    /// The integration's unique ID.
    pub id: u64,
    /// The name of the integration.
    pub name: String,
    /// The guild the integration belongs to.
    pub guild: Guild,
    /// The type: `twitch`, `youtube`, `discord` for bots, or `guild_subscription`.
    pub type_: String,
    /// The connected account.
    pub account: IntegrationAccount,
    /// The application the integration belongs to, for bots.
    pub application_id: Option<u64>,
}

/// The little that audit logs say about an integration.
#[derive(Clone)]
pub struct PartialIntegration {
    data: Arc<PartialIntegrationData>,
}
handle!(PartialIntegration => PartialIntegrationData);

impl PartialIntegration {
    pub(crate) fn new(guild: &Guild, payload: IntegrationPayload) -> Self {
        let data = PartialIntegrationData {
            id: payload.id,
            name: payload.name,
            guild: guild.clone(),
            type_: payload.type_,
            account: payload.account,
            application_id: payload.application_id,
        };
        Self { data: Arc::new(data) }
    }
}

impl fmt::Debug for PartialIntegration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<PartialIntegration id={} name={:?}>", self.id, self.name)
    }
}

/// An integration was deleted, from the `raw_integration_delete` event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct RawIntegrationDeleteEvent {
    /// The integration.
    #[serde(rename = "id", deserialize_with = "internal::id")]
    pub integration_id: u64,
    /// The application the integration belonged to, for bots.
    #[serde(default, deserialize_with = "internal::opt_id")]
    pub application_id: Option<u64>,
    /// The guild the integration belonged to.
    #[serde(deserialize_with = "internal::id")]
    pub guild_id: u64,
}

builder! {
    /// The request made by [`IntegrationData::delete`].
    pub struct DeleteIntegration => () {
        [guild: Guild, id: u64]
        /// The reason that is shown in the audit log.
        reason: [into] String,
    }
}

impl DeleteIntegration {
    async fn run(self) -> Result<()> {
        let route = route!(DELETE "/guilds/{guild_id}/integrations/{integration_id}",
            guild_id = self.guild.id, integration_id = self.id);
        self.guild.state.http.execute(route.reason(self.reason)).await
    }
}

builder! {
    /// The request made by [`StreamIntegration::edit`].
    pub struct EditIntegration => () {
        [guild: Guild, id: u64]
        /// Changes what happens to members whose subscription ends.
        expire_behaviour: [set] ExpireBehaviour,
        /// Changes how many days it takes until that happens.
        expire_grace_period: [set] u32,
        /// Changes whether the emoticons of the account are synced. Only for Twitch.
        enable_emoticons: [set] bool,
    }
}

impl EditIntegration {
    async fn run(self) -> Result<()> {
        let mut payload = JsonMap::new();
        payload
            .opt("expire_behavior", &self.expire_behaviour)
            .opt("expire_grace_period", &self.expire_grace_period)
            .opt("enable_emoticons", &self.enable_emoticons);
        let route = route!(PATCH "/guilds/{guild_id}/integrations/{integration_id}",
            guild_id = self.guild.id, integration_id = self.id);
        self.guild.state.http.execute(route.body(payload)).await
    }
}

impl Guild {
    /// Fetches the integrations of the guild. Needs `manage_guild`.
    pub async fn integrations(&self) -> Result<Vec<Integration>> {
        let route = route!(GET "/guilds/{guild_id}/integrations", guild_id = self.id);
        let data: Vec<IntegrationPayload> = self.state.http.request(route).await?;
        Ok(data.into_iter().map(|integration| Integration::new(self, integration)).collect())
    }

    /// Attaches an integration, such as one of type `twitch`, to the guild. Needs `manage_guild`.
    pub async fn create_integration(&self, type_: impl Into<String>, id: impl Snowflake) -> Result<()> {
        let mut payload = JsonMap::new();
        payload.put("type", type_.into()).put("id", id.id().to_string());
        let route = route!(POST "/guilds/{guild_id}/integrations", guild_id = self.id);
        self.state.http.execute(route.body(payload)).await
    }
}
