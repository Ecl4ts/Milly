//! Users and the bot's own account.

use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Deserializer};

use crate::asset::{Asset, AssetHash};
use crate::flags::PublicUserFlags;
use crate::internal;
use crate::state::State;

/// The four digits that used to follow usernames. Prints like `0001`, or `0` for accounts on the
/// current username system.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Discriminator(pub u16);

impl fmt::Display for Discriminator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0 == 0 { f.write_str("0") } else { write!(f, "{:04}", self.0) }
    }
}
impl PartialEq<str> for Discriminator {
    fn eq(&self, other: &str) -> bool {
        let text = self.to_string();
        text.as_str() == other
    }
}
impl PartialEq<&str> for Discriminator {
    fn eq(&self, other: &&str) -> bool {
        *self == **other
    }
}
impl<'de> Deserialize<'de> for Discriminator {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Self(internal::bits(d)? as u16))
    }
}

/// What is stored about a user. Reach it through [`User`], [`Member`](crate::Member) or
/// [`ClientUser`], which dereference to it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct UserData {
    /// The user's unique ID.
    #[serde(deserialize_with = "internal::id")]
    pub id: u64,
    /// The username.
    #[serde(rename = "username", default)]
    pub name: String,
    /// The display name chosen for the whole account.
    #[serde(default)]
    pub global_name: Option<String>,
    /// The legacy discriminator.
    #[serde(default)]
    pub discriminator: Discriminator,
    /// Whether the user is a bot.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub bot: bool,
    /// Whether the user represents Discord officially.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub system: bool,
    #[serde(default)]
    pub(crate) avatar: Option<AssetHash>,
    #[serde(default)]
    pub(crate) banner: Option<AssetHash>,
    #[serde(default)]
    pub(crate) accent_color: Option<u32>,
    #[serde(default, deserialize_with = "internal::bits")]
    pub(crate) public_flags: u64,
}

impl UserData {
    /// Text that mentions the user.
    pub fn mention(&self) -> String {
        format!("<@{}>", self.id)
    }

    /// The name shown in the client: the global name, or else the username.
    pub fn display_name(&self) -> &str {
        self.global_name.as_deref().unwrap_or(&self.name)
    }

    /// The badges and flags on the user's profile.
    pub fn public_flags(&self) -> PublicUserFlags {
        PublicUserFlags::from_value(self.public_flags)
    }

    /// Prints like `str(user)`: the username, with the discriminator for legacy accounts.
    pub(crate) fn fmt_tag(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.discriminator.0 == 0 {
            f.write_str(&self.name)
        } else {
            write!(f, "{}#{}", self.name, self.discriminator)
        }
    }
}

/// Methods on user-like handles that need the connection.
macro_rules! user_methods {
    ($name:ident) => {
        impl $name {
            /// The avatar, or `None` if the user has the default one.
            pub fn avatar(&self) -> Option<Asset> {
                let hash = $crate::user::UserData::avatar_hash(self)?;
                let ext = if hash.is_animated() { "gif" } else { "png" };
                let path = format!("/avatars/{}/{hash}.{ext}?size=1024", self.id);
                Some(Asset::new(self.http(), path, hash.to_string(), hash.is_animated()))
            }
        }
        impl ::std::fmt::Display for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                self.fmt_tag(f)
            }
        }
    };
}
pub(crate) use user_methods;

impl UserData {
    pub(crate) fn avatar_hash(&self) -> Option<&AssetHash> {
        self.avatar.as_ref()
    }
}

/// A Discord user.
#[derive(Clone)]
pub struct User {
    pub(crate) state: State,
    pub(crate) data: Arc<UserData>,
}
handle!(User => UserData);
user_methods!(User);

impl User {
    pub(crate) fn new(state: &State, data: Arc<UserData>) -> Self {
        Self { state: state.clone(), data }
    }
    pub(crate) fn http(&self) -> &crate::http::HTTPClient {
        &self.state.http
    }
}

impl fmt::Debug for User {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<User id={} name={:?} global_name={:?} bot={}>",
            self.id, self.name, self.global_name, self.bot
        )
    }
}

/// What is stored about the bot's own account.
#[derive(Clone, Debug, Deserialize)]
#[non_exhaustive]
pub struct ClientUserData {
    #[serde(skip, default = "ClientUserData::placeholder")]
    pub(crate) user: UserData,
    /// Whether the email address is verified.
    #[serde(default)]
    pub verified: bool,
    /// The language of the account.
    #[serde(default)]
    pub locale: Option<crate::enums::Locale>,
    /// Whether two-factor authentication is on.
    #[serde(default)]
    pub mfa_enabled: bool,
}

impl ClientUserData {
    fn placeholder() -> UserData {
        UserData {
            id: 0,
            name: String::new(),
            global_name: None,
            discriminator: Discriminator(0),
            bot: true,
            system: false,
            avatar: None,
            banner: None,
            accent_color: None,
            public_flags: 0,
        }
    }

    pub(crate) fn from_json(text: &str) -> serde_json::Result<Self> {
        let mut data: Self = serde_json::from_str(text)?;
        data.user = serde_json::from_str(text)?;
        Ok(data)
    }
}

impl std::ops::Deref for ClientUserData {
    type Target = UserData;
    fn deref(&self) -> &UserData {
        &self.user
    }
}

/// The bot's own user.
#[derive(Clone)]
pub struct ClientUser {
    pub(crate) state: State,
    pub(crate) data: Arc<ClientUserData>,
}
handle!(ClientUser => ClientUserData);
user_methods!(ClientUser);

impl ClientUser {
    pub(crate) fn http(&self) -> &crate::http::HTTPClient {
        &self.state.http
    }
}

impl fmt::Debug for ClientUser {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<ClientUser id={} name={:?} verified={}>", self.id, self.name, self.verified)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discriminators_look_like_discord_py_strings() {
        assert_eq!(Discriminator(7).to_string(), "0007");
        assert!(Discriminator(0) == "0" && Discriminator(1234) != "0");
    }
}
