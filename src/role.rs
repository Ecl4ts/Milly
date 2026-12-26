//! Roles.

use std::fmt;
use std::sync::Arc;

use serde::Deserialize;

use crate::Guild;
use crate::asset::AssetHash;
use crate::internal;
use crate::permissions::Permissions;

/// What is stored about a role. Reach it through [`Role`], which dereferences to it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct RoleData {
    /// The role's unique ID.
    #[serde(deserialize_with = "internal::id")]
    pub id: u64,
    /// The name of the role.
    #[serde(default)]
    pub name: String,
    #[serde(default, deserialize_with = "internal::bits")]
    pub(crate) permissions: u64,
    /// The position in the role list. The bottom role is 0.
    #[serde(default)]
    pub position: i32,
    #[serde(default)]
    pub(crate) color: u32,
    #[serde(default)]
    pub(crate) colors: Option<RoleColours>,
    /// Whether members with the role are listed separately.
    #[serde(default)]
    pub hoist: bool,
    /// Whether an integration manages the role.
    #[serde(default)]
    pub managed: bool,
    /// Whether everyone can mention the role.
    #[serde(default)]
    pub mentionable: bool,
    #[serde(default)]
    pub(crate) icon: Option<AssetHash>,
    /// The emoji used as the role icon.
    #[serde(default)]
    pub unicode_emoji: Option<String>,
    #[serde(default, deserialize_with = "internal::bits")]
    pub(crate) flags: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub(crate) struct RoleColours {
    #[serde(default)]
    pub(crate) primary_color: u32,
    #[serde(default)]
    pub(crate) secondary_color: Option<u32>,
    #[serde(default)]
    pub(crate) tertiary_color: Option<u32>,
}

/// A role in a [`Guild`].
#[derive(Clone)]
pub struct Role {
    /// The guild the role belongs to.
    pub guild: Guild,
    pub(crate) data: Arc<RoleData>,
}
handle!(Role => RoleData);

impl Role {
    /// What the role allows.
    pub fn permissions(&self) -> Permissions {
        Permissions::from_value(self.data.permissions)
    }

    /// Text that mentions the role.
    pub fn mention(&self) -> String {
        if self.is_default() { "@everyone".to_owned() } else { format!("<@&{}>", self.id) }
    }

    /// Whether this is the `@everyone` role.
    pub fn is_default(&self) -> bool {
        self.id == self.guild.id
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}
impl fmt::Debug for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<Role id={} name={:?}>", self.id, self.name)
    }
}
