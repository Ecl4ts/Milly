//! Teams that own applications.

use std::fmt;
use std::sync::Arc;

use serde::Deserialize;

use crate::asset::{Asset, AssetHash};
use crate::enums::{TeamMemberRole, TeamMembershipState};
use crate::internal;
use crate::state::State;
use crate::user::{User, UserData};

#[derive(Deserialize)]
pub(crate) struct TeamPayload {
    #[serde(deserialize_with = "internal::id")]
    id: u64,
    #[serde(default, deserialize_with = "internal::nullable")]
    name: String,
    #[serde(default)]
    icon: Option<AssetHash>,
    #[serde(default, deserialize_with = "internal::opt_id")]
    owner_user_id: Option<u64>,
    #[serde(default, deserialize_with = "internal::lenient")]
    members: Vec<TeamMemberPayload>,
}

#[derive(Deserialize)]
struct TeamMemberPayload {
    user: UserData,
    membership_state: TeamMembershipState,
    #[serde(default, deserialize_with = "internal::nullable")]
    permissions: Vec<String>,
    role: TeamMemberRole,
}

/// A team that owns an application.
#[derive(Clone)]
#[non_exhaustive]
pub struct Team {
    state: State,
    /// The team's unique ID.
    pub id: u64,
    /// The name of the team.
    pub name: String,
    /// The ID of the owner of the team.
    pub owner_id: Option<u64>,
    /// The members of the team, invited ones included.
    pub members: Vec<TeamMember>,
    icon: Option<AssetHash>,
}
handle!(@id Team);

impl Team {
    pub(crate) fn new(state: &State, data: TeamPayload) -> Self {
        let member = |member: TeamMemberPayload| TeamMember {
            user: User::new(state, Arc::new(member.user)),
            team_id: data.id,
            membership_state: member.membership_state,
            permissions: member.permissions,
            role: member.role,
        };
        Self {
            state: state.clone(),
            id: data.id,
            name: data.name,
            owner_id: data.owner_user_id,
            members: data.members.into_iter().map(member).collect(),
            icon: data.icon,
        }
    }

    /// The icon of the team.
    pub fn icon(&self) -> Option<Asset> {
        Some(Asset::from_icon(&self.state.http, self.id, self.icon.as_ref()?, "team"))
    }

    /// The owner of the team.
    pub fn owner(&self) -> Option<&TeamMember> {
        self.members.iter().find(|member| Some(member.id) == self.owner_id)
    }
}

impl fmt::Debug for Team {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<Team id={} name={}>", self.id, self.name)
    }
}

/// A member of a [`Team`]. Dereferences to the [`User`].
///
/// Two members are equal if they are the same user.
#[derive(Clone)]
#[non_exhaustive]
pub struct TeamMember {
    user: User,
    /// The ID of the team that the member is in.
    pub team_id: u64,
    /// Whether the member has accepted the invite to the team.
    pub membership_state: TeamMembershipState,
    /// The permissions of the member in the team. Discord always sends `["*"]`.
    pub permissions: Vec<String>,
    /// The role of the member in the team.
    pub role: TeamMemberRole,
}

impl std::ops::Deref for TeamMember {
    type Target = User;
    fn deref(&self) -> &User {
        &self.user
    }
}

impl PartialEq for TeamMember {
    fn eq(&self, other: &Self) -> bool {
        self.user == other.user
    }
}
impl Eq for TeamMember {}
impl std::hash::Hash for TeamMember {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.user.hash(state);
    }
}

impl fmt::Display for TeamMember {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.user.fmt(f)
    }
}

impl fmt::Debug for TeamMember {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<TeamMember id={} name={:?} global_name={:?} membership_state={:?}>",
            self.id, self.name, self.global_name, self.membership_state
        )
    }
}
