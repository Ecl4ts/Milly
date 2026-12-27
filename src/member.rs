//! Members of a guild.

use std::fmt;
use std::sync::Arc;

use serde::Deserialize;

use crate::activity::ActivityTypes;
use crate::asset::{Asset, AssetHash};
use crate::enums::Status;
use crate::internal;
use crate::presences::{ClientStatus, Presence};
use crate::state::State;
use crate::user::{User, UserData, user_methods};
use crate::utils::DateTime;
use crate::{Guild, Role};

/// What is stored about a member. Reach it through [`Member`], which dereferences to it. It in turn
/// dereferences to the [`UserData`], so `member.name` and `member.id` work.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct MemberData {
    pub(crate) user: Arc<UserData>,
    /// The nickname in this guild.
    pub nick: Option<String>,
    /// When the member joined. Can be missing for lurkers.
    pub joined_at: Option<DateTime>,
    /// When the member started boosting the guild.
    pub premium_since: Option<DateTime>,
    /// When the member's timeout ends. This can lie in the past.
    pub timed_out_until: Option<DateTime>,
    /// Whether the member still has to pass membership screening.
    pub pending: bool,
    pub(crate) roles: Box<[u64]>,
    pub(crate) flags: u32,
    pub(crate) avatar: Option<AssetHash>,
    pub(crate) banner: Option<AssetHash>,
    /// Only present on members that come from an interaction.
    pub(crate) permissions: Option<u64>,
    /// `None` while the member is offline, or if the `presences` intent is off.
    pub(crate) presence: Option<Arc<Presence>>,
}

impl std::ops::Deref for MemberData {
    type Target = UserData;
    fn deref(&self) -> &UserData {
        &self.user
    }
}

/// A member as Discord sends it. `user` is missing in messages, where it is the author.
#[derive(Clone, Debug, Default, Deserialize)]
pub(crate) struct MemberPayload {
    #[serde(default)]
    pub(crate) user: Option<UserData>,
    #[serde(default)]
    nick: Option<String>,
    #[serde(default)]
    joined_at: Option<DateTime>,
    #[serde(default)]
    premium_since: Option<DateTime>,
    #[serde(default)]
    communication_disabled_until: Option<DateTime>,
    #[serde(default, deserialize_with = "internal::nullable")]
    pending: bool,
    #[serde(default, deserialize_with = "internal::ids")]
    roles: Vec<u64>,
    #[serde(default, deserialize_with = "internal::bits")]
    flags: u64,
    #[serde(default)]
    avatar: Option<AssetHash>,
    #[serde(default)]
    banner: Option<AssetHash>,
    #[serde(default, deserialize_with = "internal::opt_id")]
    pub(crate) permissions: Option<u64>,
}

impl MemberPayload {
    pub(crate) fn into_data(self, user: Arc<UserData>) -> MemberData {
        MemberData {
            user,
            nick: self.nick,
            joined_at: self.joined_at,
            premium_since: self.premium_since,
            timed_out_until: self.communication_disabled_until,
            pending: self.pending,
            roles: self.roles.into_boxed_slice(),
            flags: self.flags as u32,
            avatar: self.avatar,
            banner: self.banner,
            permissions: self.permissions,
            presence: None,
        }
    }
}

/// A user in a [`Guild`]. Everything on [`User`] is available here too.
#[derive(Clone)]
pub struct Member {
    /// The guild the member belongs to.
    pub guild: Guild,
    pub(crate) data: Arc<MemberData>,
}
handle!(Member => MemberData);
user_methods!(Member);

impl Member {
    pub(crate) fn http(&self) -> &crate::http::HTTPClient {
        &self.guild.state.http
    }

    /// The nickname if there is one, else the global name, else the username.
    pub fn display_name(&self) -> &str {
        self.nick.as_deref().unwrap_or_else(|| self.data.user.display_name())
    }

    /// The member's roles, lowest first. `@everyone` is always the first.
    pub fn roles(&self) -> Vec<Role> {
        let mut roles: Vec<_> = self.data.roles.iter().filter_map(|id| self.guild.get_role(*id)).collect();
        roles.sort_by_key(|role| (role.position, role.id));
        if let Some(default) = self.guild.get_role(self.guild.id) {
            roles.insert(0, default);
        }
        roles
    }
}

/// Presence. All of this needs the `presences` intent; without it, everyone seems to be offline.
impl Member {
    fn client_status(&self) -> ClientStatus {
        self.data.presence.as_ref().map(|presence| presence.client_status).unwrap_or_default()
    }

    /// The overall status.
    pub fn status(&self) -> Status {
        self.client_status().status()
    }

    /// The overall status as the text that Discord sent.
    pub fn raw_status(&self) -> &'static str {
        self.client_status().raw_status()
    }

    /// The status on a mobile device.
    pub fn mobile_status(&self) -> Status {
        self.client_status().mobile_status()
    }

    /// The status in the desktop client.
    pub fn desktop_status(&self) -> Status {
        self.client_status().desktop_status()
    }

    /// The status in the web client.
    pub fn web_status(&self) -> Status {
        self.client_status().web_status()
    }

    /// Whether the member is active on a mobile device.
    pub fn is_on_mobile(&self) -> bool {
        self.client_status().is_on_mobile()
    }

    /// What the member is doing right now.
    pub fn activities(&self) -> &[ActivityTypes] {
        self.data.presence.as_ref().map(|presence| &*presence.activities).unwrap_or_default()
    }

    /// The first of the [`activities`](Self::activities).
    ///
    /// Discord allows custom statuses without text, so an activity can be a
    /// [`CustomActivity`](crate::CustomActivity) even though the member shows none.
    pub fn activity(&self) -> Option<&ActivityTypes> {
        self.activities().first()
    }
}

impl fmt::Debug for Member {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<Member id={} name={:?} global_name={:?} bot={} nick={:?} guild={:?}>",
            self.id, self.name, self.global_name, self.bot, self.nick, self.guild
        )
    }
}

/// discord.py's `Union[Member, User]`: a [`Member`] in guilds, a [`User`] elsewhere.
///
/// Dereferences to [`UserData`], so `author.id` and `author.name` work without matching.
#[derive(Clone)]
pub enum MemberOrUser {
    /// The user in the context of a guild.
    Member(Member),
    /// Just the user.
    User(User),
}

impl std::ops::Deref for MemberOrUser {
    type Target = UserData;
    fn deref(&self) -> &UserData {
        match self {
            Self::Member(member) => member,
            Self::User(user) => user,
        }
    }
}
handle!(@id MemberOrUser);
user_methods!(MemberOrUser);

impl MemberOrUser {
    /// The user behind it, without the guild.
    pub(crate) fn to_user(&self) -> crate::User {
        match self {
            Self::Member(member) => crate::User::new(&member.guild.state, member.data.user.clone()),
            Self::User(user) => user.clone(),
        }
    }

    pub(crate) fn state(&self) -> &State {
        match self {
            Self::Member(member) => &member.guild.state,
            Self::User(user) => &user.state,
        }
    }
    pub(crate) fn http(&self) -> &crate::http::HTTPClient {
        &self.state().http
    }

    /// The member, if this is one. Like `isinstance(author, discord.Member)`.
    pub fn as_member(&self) -> Option<&Member> {
        match self {
            Self::Member(member) => Some(member),
            Self::User(_) => None,
        }
    }

    /// The nickname if there is one, else the global name, else the username.
    pub fn display_name(&self) -> &str {
        match self {
            Self::Member(member) => member.display_name(),
            Self::User(user) => user.display_name(),
        }
    }
}

impl fmt::Debug for MemberOrUser {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Member(member) => member.fmt(f),
            Self::User(user) => user.fmt(f),
        }
    }
}
impl From<Member> for MemberOrUser {
    fn from(member: Member) -> Self {
        Self::Member(member)
    }
}
impl From<User> for MemberOrUser {
    fn from(user: User) -> Self {
        Self::User(user)
    }
}
