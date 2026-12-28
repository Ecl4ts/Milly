//! Users and the bot's own account.

use std::fmt;
use std::sync::Arc;

use compact_str::CompactString;
use serde::{Deserialize, Deserializer};
use serde_json::value::RawValue;

use crate::asset::{Asset, AssetHash};
use crate::collectible::CollectibleData;
use crate::errors::Result;
use crate::flags::PublicUserFlags;
use crate::http::HTTPClient;
use crate::internal::{self, JsonMap};
use crate::primary_guild::PrimaryGuildData;
use crate::state::State;
use crate::utils::{DateTime, image_field, snowflake_time};
use crate::{Colour, DMChannel, Guild, Message};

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
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(from = "UserPayload")]
#[non_exhaustive]
pub struct UserData {
    /// The user's unique ID.
    pub id: u64,
    /// The username. A [`CompactString`] is used like a `String`, but short text needs no allocation.
    pub name: CompactString,
    /// The display name chosen for the whole account.
    pub global_name: Option<CompactString>,
    /// The legacy discriminator.
    pub discriminator: Discriminator,
    /// Whether the user is a bot.
    pub bot: bool,
    /// Whether the user represents Discord officially.
    pub system: bool,
    pub(crate) avatar: Option<AssetHash>,
    pub(crate) public_flags: u64,
    /// `None` if all of it is empty, as for most users in the cache.
    profile: Option<Box<Profile>>,
}

/// What few cached users have. It is boxed to keep the others small.
#[derive(Clone, Debug, Default, PartialEq)]
struct Profile {
    banner: Option<AssetHash>,
    accent_color: Option<u32>,
    decoration: Option<AvatarDecorationData>,
    primary_guild: Option<PrimaryGuildData>,
    collectibles: Box<[CollectibleData]>,
}

/// A user as Discord sends it.
#[derive(Deserialize)]
struct UserPayload {
    #[serde(deserialize_with = "internal::id")]
    id: u64,
    #[serde(default)]
    username: CompactString,
    #[serde(default)]
    global_name: Option<CompactString>,
    #[serde(default)]
    discriminator: Discriminator,
    #[serde(default, deserialize_with = "internal::nullable")]
    bot: bool,
    #[serde(default, deserialize_with = "internal::nullable")]
    system: bool,
    #[serde(default)]
    avatar: Option<AssetHash>,
    #[serde(default, deserialize_with = "internal::bits")]
    public_flags: u64,
    #[serde(default)]
    banner: Option<AssetHash>,
    #[serde(default)]
    accent_color: Option<u32>,
    #[serde(default)]
    avatar_decoration_data: Option<AvatarDecorationData>,
    #[serde(default)]
    primary_guild: Option<PrimaryGuildData>,
    #[serde(default, deserialize_with = "crate::collectible::collectibles")]
    collectibles: Box<[CollectibleData]>,
}

impl From<UserPayload> for UserData {
    fn from(user: UserPayload) -> Self {
        let profile = Profile {
            banner: user.banner,
            accent_color: user.accent_color,
            decoration: user.avatar_decoration_data,
            primary_guild: user.primary_guild,
            collectibles: user.collectibles,
        };
        Self {
            id: user.id,
            name: user.username,
            global_name: user.global_name,
            discriminator: user.discriminator,
            bot: user.bot,
            system: user.system,
            avatar: user.avatar,
            public_flags: user.public_flags,
            profile: (profile != Profile::default()).then(|| Box::new(profile)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub(crate) struct AvatarDecorationData {
    pub(crate) asset: AssetHash,
    #[serde(default, deserialize_with = "internal::opt_id")]
    pub(crate) sku_id: Option<u64>,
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

    /// The accent colour of the profile. Only known for users from
    /// [`Client::fetch_user`](crate::Client::fetch_user).
    pub fn accent_colour(&self) -> Option<Colour> {
        self.profile.as_ref()?.accent_color.map(Colour::new)
    }

    /// Same as [`accent_colour`](Self::accent_colour).
    pub fn accent_color(&self) -> Option<Colour> {
        self.accent_colour()
    }

    /// When the account was created.
    pub fn created_at(&self) -> DateTime {
        snowflake_time(self.id)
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
                Some(Asset::from_avatar(self.http(), self.id, hash))
            }

            /// The avatar that users without their own have.
            pub fn default_avatar(&self) -> Asset {
                Asset::from_default_avatar(self.http(), $crate::user::UserData::default_avatar_index(self))
            }

            /// The avatar decoration, if there is one.
            pub fn avatar_decoration(&self) -> Option<Asset> {
                let decoration = self.decoration()?;
                Some(Asset::from_avatar_decoration(self.http(), &decoration.asset))
            }

            /// The SKU of the avatar decoration, if there is one.
            pub fn avatar_decoration_sku_id(&self) -> Option<u64> {
                self.decoration()?.sku_id
            }

            /// The profile banner. Only known for users from
            /// [`Client::fetch_user`](crate::Client::fetch_user).
            pub fn banner(&self) -> Option<Asset> {
                let hash = $crate::user::UserData::banner_hash(self)?;
                Some(Asset::from_user_banner(self.http(), self.id, hash))
            }

            /// The guild whose tag the user shows next to their name.
            pub fn primary_guild(&self) -> $crate::PrimaryGuild {
                let data = $crate::user::UserData::primary_guild_data(self);
                $crate::PrimaryGuild::new(self.http(), data)
            }

            /// The collectibles that the user shows, such as a nameplate.
            pub fn collectibles(&self) -> Vec<$crate::Collectible> {
                let data = $crate::user::UserData::collectibles_data(self);
                data.iter().map(|data| $crate::Collectible::new(self.http(), data)).collect()
            }
        }
        impl $crate::abc::User for $name {
            fn name(&self) -> &str {
                &self.name
            }
            fn discriminator(&self) -> $crate::user::Discriminator {
                self.discriminator
            }
            fn global_name(&self) -> Option<&str> {
                self.global_name.as_deref()
            }
            fn bot(&self) -> bool {
                self.bot
            }
            fn system(&self) -> bool {
                self.system
            }
            fn display_name(&self) -> &str {
                $name::display_name(self)
            }
            fn mention(&self) -> String {
                $crate::user::UserData::mention(self)
            }
            fn avatar(&self) -> Option<Asset> {
                self.avatar()
            }
            fn avatar_decoration(&self) -> Option<Asset> {
                self.avatar_decoration()
            }
            fn avatar_decoration_sku_id(&self) -> Option<u64> {
                self.avatar_decoration_sku_id()
            }
            fn default_avatar(&self) -> Asset {
                self.default_avatar()
            }
            fn display_avatar(&self) -> Asset {
                self.display_avatar()
            }
            fn mentioned_in(&self, message: &$crate::Message) -> bool {
                self.mentioned_in(message)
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

/// What [`User`] and [`ClientUser`] have in common, but members do differently.
macro_rules! account_methods {
    ($name:ident) => {
        impl $name {
            /// The name shown in the client: the global name, or else the username.
            pub fn display_name(&self) -> &str {
                $crate::user::UserData::display_name(self)
            }

            /// The avatar shown in the client: the user's own, or else the default one.
            pub fn display_avatar(&self) -> Asset {
                self.avatar().unwrap_or_else(|| self.default_avatar())
            }

            /// The colour of the name. Always the default colour, as only members have roles.
            pub fn colour(&self) -> Colour {
                Colour::default()
            }

            /// Same as [`colour`](Self::colour).
            pub fn color(&self) -> Colour {
                self.colour()
            }

            /// Whether a message mentions the user, directly or with `@everyone`.
            pub fn mentioned_in(&self, message: &Message) -> bool {
                message.mentions_user(self.id)
            }

            pub(crate) fn http(&self) -> &HTTPClient {
                &self.state.http
            }
            pub(crate) fn decoration(&self) -> Option<&AvatarDecorationData> {
                self.decoration_data()
            }
        }
    };
}

impl UserData {
    pub(crate) fn avatar_hash(&self) -> Option<&AssetHash> {
        self.avatar.as_ref()
    }
    pub(crate) fn banner_hash(&self) -> Option<&AssetHash> {
        self.profile.as_ref()?.banner.as_ref()
    }
    pub(crate) fn primary_guild_data(&self) -> Option<&PrimaryGuildData> {
        self.profile.as_ref()?.primary_guild.as_ref()
    }
    pub(crate) fn decoration_data(&self) -> Option<&AvatarDecorationData> {
        self.profile.as_ref()?.decoration.as_ref()
    }
    pub(crate) fn collectibles_data(&self) -> &[CollectibleData] {
        self.profile.as_ref().map_or(&[], |profile| &profile.collectibles)
    }
    pub(crate) fn default_avatar_index(&self) -> u64 {
        match self.discriminator.0 {
            0 => (self.id >> 22) % 6,
            discriminator => u64::from(discriminator % 5),
        }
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
account_methods!(User);

impl User {
    pub(crate) fn new(state: &State, data: Arc<UserData>) -> Self {
        Self { state: state.clone(), data }
    }

    /// The direct message channel with this user, if it is in the cache.
    pub fn dm_channel(&self) -> Option<DMChannel> {
        self.state.dm_channel(self.id)
    }

    /// Returns the direct message channel with this user, creating it if needed. Sending to the user
    /// does this by itself.
    pub async fn create_dm(&self) -> Result<DMChannel> {
        self.state.open_dm(self.id).await
    }

    /// The guilds that the user shares with the bot, as far as the member cache knows.
    pub fn mutual_guilds(&self) -> Vec<Guild> {
        let mut guilds = self.state.guilds();
        guilds.retain(|guild| guild.store.read().members.contains_key(&self.id));
        guilds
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
    #[serde(skip)]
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
account_methods!(ClientUser);

impl ClientUser {
    pub(crate) fn to_user(&self) -> User {
        User::new(&self.state, Arc::new(self.data.user.clone()))
    }

    /// The guilds that the bot is in.
    pub fn mutual_guilds(&self) -> Vec<Guild> {
        self.state.guilds()
    }

    /// Changes the bot's own profile and returns the new version of it.
    pub fn edit(&self) -> EditClientUser {
        EditClientUser::new(self.state.clone())
    }
}

builder! {
    /// The request made by [`ClientUser::edit`].
    pub struct EditClientUser => ClientUser {
        [state: State]
        /// Changes the username.
        username: [into] String,
        /// Changes the avatar to a PNG, JPEG, GIF or WebP image. `None` removes it.
        avatar: [nullable] Vec<u8>,
        /// Changes the profile banner to an image. `None` removes it.
        banner: [nullable] Vec<u8>,
    }
}

impl EditClientUser {
    async fn run(self) -> Result<ClientUser> {
        let mut payload = JsonMap::new();
        payload
            .opt("username", &self.username)
            .opt("avatar", &image_field(self.avatar)?)
            .opt("banner", &image_field(self.banner)?);
        let raw: Box<RawValue> = self.state.http.request(route!(PATCH "/users/@me").body(payload)).await?;
        let data = Arc::new(ClientUserData::from_json(raw.get())?);
        Ok(ClientUser { state: self.state, data })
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

    /// Bots cache these by the hundred thousand. See `bench/README.md` before making them larger.
    #[test]
    fn users_and_members_stay_small() {
        assert!(size_of::<UserData>() <= 104);
        assert!(size_of::<crate::member::MemberData>() <= 104);
        let plain: UserData =
            serde_json::from_str(r#"{"id": "1", "username": "a", "collectibles": null}"#).unwrap();
        assert!(plain.profile.is_none());
        let rich: UserData =
            serde_json::from_str(r#"{"id": "1", "username": "a", "accent_color": 5}"#).unwrap();
        assert_eq!(rich.accent_colour(), Some(Colour::new(5)));
    }
}
