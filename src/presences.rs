//! Whether users are online, on which devices, and what they are doing.

use std::fmt;
use std::sync::Arc;

use serde::Deserialize;

use crate::Guild;
use crate::activity::ActivityTypes;
use crate::enums::Status;
use crate::internal;
use crate::state::State;
use crate::user::UserData;

/// On which kinds of devices a user is online, and with which status.
#[derive(Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct ClientStatus {
    status: Status,
    /// The status on the desktop client, or `None` if the user is not using it.
    pub desktop: Option<Status>,
    /// The status on a mobile device, or `None` if the user is not using one.
    pub mobile: Option<Status>,
    /// The status on the web client, or `None` if the user is not using it. Bots count as web clients.
    pub web: Option<Status>,
}

/// Offline everywhere.
impl Default for ClientStatus {
    fn default() -> Self {
        Self { status: Status::Offline, desktop: None, mobile: None, web: None }
    }
}

impl ClientStatus {
    /// The overall status.
    pub fn status(&self) -> Status {
        self.status
    }

    /// The overall status as Discord sent it, such as `dnd`.
    pub fn raw_status(&self) -> &'static str {
        self.status.value()
    }

    /// The status on a mobile device, offline if the user is not using one.
    pub fn mobile_status(&self) -> Status {
        self.mobile.unwrap_or(Status::Offline)
    }

    /// The status on the desktop client, offline if the user is not using it.
    pub fn desktop_status(&self) -> Status {
        self.desktop.unwrap_or(Status::Offline)
    }

    /// The status on the web client, offline if the user is not using it.
    pub fn web_status(&self) -> Status {
        self.web.unwrap_or(Status::Offline)
    }

    /// Whether the user is active on a mobile device.
    pub fn is_on_mobile(&self) -> bool {
        self.mobile.is_some()
    }
}

impl fmt::Debug for ClientStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<ClientStatus status={:?} desktop={:?} mobile={:?} web={:?}>",
            self.status, self.desktop, self.mobile, self.web
        )
    }
}

/// The part of a member that comes from presence updates. Members who are offline have none.
#[derive(Debug, PartialEq)]
pub(crate) struct Presence {
    pub(crate) client_status: ClientStatus,
    pub(crate) activities: Arc<[ActivityTypes]>,
}

impl Presence {
    /// The bot's own presence, after changing it.
    pub(crate) fn own(status: Status, activity: Option<ActivityTypes>) -> Arc<Self> {
        let client_status = ClientStatus { status, ..ClientStatus::default() };
        Arc::new(Self { client_status, activities: activity.into_iter().collect() })
    }
}

/// A presence as Discord sends it, in PRESENCE_UPDATE, GUILD_CREATE and GUILD_MEMBERS_CHUNK.
#[derive(Deserialize)]
pub(crate) struct PresencePayload {
    /// Usually just an ID. The name is empty then.
    pub(crate) user: UserData,
    #[serde(default, deserialize_with = "internal::opt_id")]
    guild_id: Option<u64>,
    #[serde(default)]
    status: Option<Status>,
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    client_status: Option<Devices>,
    #[serde(default, deserialize_with = "internal::lenient")]
    activities: Vec<ActivityTypes>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Devices {
    desktop: Option<Status>,
    mobile: Option<Status>,
    web: Option<Status>,
}

impl PresencePayload {
    fn split(self) -> (UserData, Option<u64>, ClientStatus, Arc<[ActivityTypes]>) {
        let devices = self.client_status.unwrap_or_default();
        let client_status = ClientStatus {
            status: self.status.unwrap_or(Status::Offline),
            desktop: devices.desktop,
            mobile: devices.mobile,
            web: devices.web,
        };
        (self.user, self.guild_id, client_status, self.activities.into())
    }

    pub(crate) fn into_presence(self) -> Option<Arc<Presence>> {
        let (_, _, client_status, activities) = self.split();
        Presence::shared(client_status, activities)
    }
}

impl Presence {
    /// Someone who is offline is stored as `None`.
    pub(crate) fn shared(client_status: ClientStatus, activities: Arc<[ActivityTypes]>) -> Option<Arc<Self>> {
        (client_status != ClientStatus::default() || !activities.is_empty())
            .then(|| Arc::new(Self { client_status, activities }))
    }
}

/// What `on_raw_presence_update` receives: a presence, whether or not the member is in the cache.
///
/// Needs the `presences` intent.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct RawPresenceUpdateEvent {
    /// The user whose presence changed.
    pub user_id: u64,
    /// The ID of the guild the update is about.
    pub guild_id: Option<u64>,
    /// The guild the update is about, if it is in the cache.
    pub guild: Option<Guild>,
    /// Where the user is online.
    pub client_status: ClientStatus,
    /// What the user is doing. Songs with a title of more than 128 characters may be missing.
    pub activities: Arc<[ActivityTypes]>,
}

impl RawPresenceUpdateEvent {
    /// Reads a PRESENCE_UPDATE. The second value is the user, if Discord sent more than the ID.
    pub(crate) fn from_json(state: &State, raw: &str) -> serde_json::Result<(Self, Option<UserData>)> {
        let (user, guild_id, client_status, activities) =
            serde_json::from_str::<PresencePayload>(raw)?.split();
        let guild = guild_id.and_then(|id| state.get_guild(id));
        let event = Self { user_id: user.id, guild_id, guild, client_status, activities };
        Ok((event, Some(user).filter(|user| !user.name.is_empty())))
    }
}
