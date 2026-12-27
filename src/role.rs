//! Roles.

use std::cmp::{Ordering, Reverse};
use std::fmt;
use std::sync::Arc;

use serde::de::IgnoredAny;
use serde::{Deserialize, Deserializer};
use serde_json::json;

use crate::asset::{Asset, AssetHash};
use crate::errors::{Error, Result};
use crate::flags::RoleFlags;
use crate::internal::{self, JsonMap};
use crate::permissions::Permissions;
use crate::utils::{DateTime, IntoNullable, image_to_base64_data, snowflake_time};
use crate::{Colour, Guild, Member};

/// What is stored about a role. Reach it through [`Role`], which dereferences to it.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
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
    /// What the role is for, if Discord or an integration made it for something.
    #[serde(default)]
    pub tags: Option<Box<RoleTags>>,
}

impl RoleData {
    /// Sorts like the role list, from the bottom. At the same position, the newer role is lower.
    pub(crate) fn sort_key(&self, guild_id: u64) -> (bool, i32, Reverse<u64>) {
        (self.id != guild_id, self.position, Reverse(self.id))
    }

    pub(crate) fn primary_colour(&self) -> u32 {
        self.colors.map_or(self.color, |colours| colours.primary_color)
    }
}

/// Says what a managed role belongs to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct RoleTags {
    /// The ID of the bot that the role was made for.
    #[serde(deserialize_with = "internal::opt_id")]
    pub bot_id: Option<u64>,
    /// The ID of the integration that manages the role.
    #[serde(deserialize_with = "internal::opt_id")]
    pub integration_id: Option<u64>,
    /// The ID of the SKU and listing of a role that is sold as a subscription.
    #[serde(deserialize_with = "internal::opt_id")]
    pub subscription_listing_id: Option<u64>,
    #[serde(deserialize_with = "present")]
    premium_subscriber: bool,
    #[serde(deserialize_with = "present")]
    available_for_purchase: bool,
    #[serde(deserialize_with = "present")]
    guild_connections: bool,
}

/// Discord sends these flags as `null` when they are set, and leaves them out when they are not.
fn present<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    IgnoredAny::deserialize(d).map(|_| true)
}

impl RoleTags {
    /// Whether the role belongs to a bot.
    pub fn is_bot_managed(&self) -> bool {
        self.bot_id.is_some()
    }

    /// Whether this is the role of the guild's boosters.
    pub fn is_premium_subscriber(&self) -> bool {
        self.premium_subscriber
    }

    /// Whether an integration manages the role.
    pub fn is_integration(&self) -> bool {
        self.integration_id.is_some()
    }

    /// Whether the role can be bought.
    pub fn is_available_for_purchase(&self) -> bool {
        self.available_for_purchase
    }

    /// Whether the role is given to members with linked accounts.
    pub fn is_guild_connection(&self) -> bool {
        self.guild_connections
    }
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
        format!("<@&{}>", self.id)
    }

    /// Whether this is the `@everyone` role.
    pub fn is_default(&self) -> bool {
        self.id == self.guild.id
    }

    fn has_tag(&self, tag: impl Fn(&RoleTags) -> bool) -> bool {
        self.tags.as_deref().is_some_and(tag)
    }

    /// Whether the role belongs to a bot.
    pub fn is_bot_managed(&self) -> bool {
        self.has_tag(RoleTags::is_bot_managed)
    }

    /// Whether this is the role of the guild's boosters.
    pub fn is_premium_subscriber(&self) -> bool {
        self.has_tag(RoleTags::is_premium_subscriber)
    }

    /// Whether an integration manages the role.
    pub fn is_integration(&self) -> bool {
        self.has_tag(RoleTags::is_integration)
    }

    /// Whether the bot can give the role to members, as far as the role order and the kind of the role
    /// are concerned.
    pub fn is_assignable(&self) -> bool {
        let Some(me) = self.guild.me() else { return false };
        !self.is_default() && !self.managed && (me.top_role() > *self || self.guild.owner_id == Some(me.id))
    }

    /// The colour. The default colour means that the role does not colour names.
    pub fn colour(&self) -> Colour {
        Colour::new(self.primary_colour())
    }

    /// Same as [`colour`](Self::colour).
    pub fn color(&self) -> Colour {
        self.colour()
    }

    /// The second colour of a gradient or holographic role.
    pub fn secondary_colour(&self) -> Option<Colour> {
        self.colors?.secondary_color.map(Colour::new)
    }

    /// Same as [`secondary_colour`](Self::secondary_colour).
    pub fn secondary_color(&self) -> Option<Colour> {
        self.secondary_colour()
    }

    /// The third colour of a holographic role.
    pub fn tertiary_colour(&self) -> Option<Colour> {
        self.colors?.tertiary_color.map(Colour::new)
    }

    /// Same as [`tertiary_colour`](Self::tertiary_colour).
    pub fn tertiary_color(&self) -> Option<Colour> {
        self.tertiary_colour()
    }

    /// The icon, if it is an image.
    pub fn icon(&self) -> Option<Asset> {
        let icon = self.data.icon.as_ref()?;
        Some(Asset::from_icon(&self.guild.state.http, self.id, icon, "role"))
    }

    /// The icon, whether it is an image or an emoji.
    pub fn display_icon(&self) -> Option<DisplayIcon> {
        let emoji = || self.unicode_emoji.clone().map(DisplayIcon::Emoji);
        self.icon().map(DisplayIcon::Asset).or_else(emoji)
    }

    /// The flags of the role.
    pub fn flags(&self) -> RoleFlags {
        RoleFlags::from_value(self.data.flags)
    }

    /// When the role was created.
    pub fn created_at(&self) -> DateTime {
        snowflake_time(self.id)
    }

    /// The members in the cache that have the role.
    pub fn members(&self) -> Vec<Member> {
        let mut members = self.guild.members();
        if !self.is_default() {
            members.retain(|member| member.data.roles.contains(&self.id));
        }
        members
    }

    /// Changes the role and returns the new version of it. Needs the `manage_roles` permission.
    pub fn edit(&self) -> EditRole {
        EditRole::new(self.clone())
    }

    /// Moves the role to a place that is relative to others: `role.move_().above(&other).await?`. Needs
    /// the `manage_roles` permission.
    ///
    /// Without a place, only [`offset`](MoveRole::offset) counts, from where the role is now.
    pub fn move_(&self) -> MoveRole {
        MoveRole::new(self.clone(), None, None)
    }

    /// Deletes the role. Needs the `manage_roles` permission.
    pub fn delete(&self) -> DeleteRole {
        DeleteRole::new(self.clone())
    }

    async fn set_positions(&self, positions: Vec<(u64, i32)>, reason: Option<String>) -> Result<()> {
        let route = route!(PATCH "/guilds/{guild_id}/roles", guild_id = self.guild.id);
        self.guild.state.http.execute(route.body(positions_payload(positions)).reason(reason)).await
    }
}

pub(crate) fn positions_payload(positions: impl IntoIterator<Item = (u64, i32)>) -> serde_json::Value {
    positions
        .into_iter()
        .map(|(id, position)| json!({ "id": id.to_string(), "position": position }))
        .collect()
}

/// Compares places in the role list: `member.top_role() > other.top_role()`. Roles of different guilds
/// cannot be compared, so every comparison between them is false.
impl PartialOrd for Role {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        let guild_id = self.guild.id;
        (guild_id == other.guild.id).then(|| self.sort_key(guild_id).cmp(&other.sort_key(guild_id)))
    }
}

/// The icon of a role, from [`Role::display_icon`].
#[derive(Clone, Debug)]
pub enum DisplayIcon {
    /// An image.
    Asset(Asset),
    /// A standard emoji.
    Emoji(String),
}

/// A new icon for a role. Made from a `&str` or `String` with an emoji, or the bytes of an image.
#[derive(Clone, Debug)]
pub enum RoleIcon {
    /// The contents of a PNG, JPEG, GIF or WebP file.
    Image(Vec<u8>),
    /// A standard emoji.
    Emoji(String),
}
impl IntoNullable<RoleIcon> for Vec<u8> {
    fn into_nullable(self) -> Option<RoleIcon> {
        Some(RoleIcon::Image(self))
    }
}
impl IntoNullable<RoleIcon> for &str {
    fn into_nullable(self) -> Option<RoleIcon> {
        Some(RoleIcon::Emoji(self.to_owned()))
    }
}
impl IntoNullable<RoleIcon> for String {
    fn into_nullable(self) -> Option<RoleIcon> {
        Some(RoleIcon::Emoji(self))
    }
}
impl IntoNullable<Colour> for u32 {
    fn into_nullable(self) -> Option<Colour> {
        Some(Colour::new(self))
    }
}

builder! {
    /// The request made by [`Role::edit`].
    pub struct EditRole => Role {
        [role: Role]
        /// Renames the role.
        name: [into] String,
        /// Changes the permissions.
        permissions: [set] Permissions,
        /// Changes the colour.
        colour: [into] Colour,
        /// Changes the second colour, which makes a gradient. `None` removes it.
        secondary_colour: [nullable] Colour,
        /// Changes the third colour. Discord only allows its own holographic preset. `None` removes it.
        tertiary_colour: [nullable] Colour,
        /// Whether members with the role are listed separately.
        hoist: [set] bool,
        /// Changes the icon to an emoji or an image. `None` removes it. Needs the `ROLE_ICONS` feature.
        display_icon: [nullable] RoleIcon,
        /// Whether everyone can mention the role.
        mentionable: [set] bool,
        /// Moves the role to this position, counted from the bottom.
        position: [set] i32,
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

builder! {
    /// The request made by [`Guild::create_role`].
    pub struct CreateRole => Role {
        [guild: Guild]
        /// The name. Discord uses "new role" by default.
        name: [into] String,
        /// The permissions. None by default.
        permissions: [set] Permissions,
        /// The colour.
        colour: [into] Colour,
        /// The second colour, which makes a gradient.
        secondary_colour: [nullable] Colour,
        /// The third colour. Discord only allows its own holographic preset.
        tertiary_colour: [nullable] Colour,
        /// Whether members with the role are listed separately.
        hoist: [set] bool,
        /// The icon: an emoji or an image. Needs the `ROLE_ICONS` feature.
        display_icon: [nullable] RoleIcon,
        /// Whether everyone can mention the role.
        mentionable: [set] bool,
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

macro_rules! role_color_aliases {
    ($($name:ident),*) => { $( impl $name {
        /// Same as [`colour`](Self::colour).
        pub fn color(self, color: impl Into<Colour>) -> Self {
            self.colour(color)
        }
        /// Same as [`secondary_colour`](Self::secondary_colour).
        pub fn secondary_color(self, color: impl IntoNullable<Colour>) -> Self {
            self.secondary_colour(color)
        }
        /// Same as [`tertiary_colour`](Self::tertiary_colour).
        pub fn tertiary_color(self, color: impl IntoNullable<Colour>) -> Self {
            self.tertiary_colour(color)
        }

        fn colours(&self) -> JsonMap {
            let value = |colour: Option<Option<Colour>>| colour.map(|colour| colour.map(|c| c.value));
            let mut colours = JsonMap::new();
            colours
                .opt("primary_color", &self.colour.map(|colour| colour.value))
                .opt("secondary_color", &value(self.secondary_colour))
                .opt("tertiary_color", &value(self.tertiary_colour));
            colours
        }
    } )* };
}
role_color_aliases!(EditRole, CreateRole);

impl EditRole {
    async fn run(self) -> Result<Role> {
        let role = &self.role;
        if let Some(position) = self.position {
            self.set_position(position).await?;
        }
        let mut payload = JsonMap::new();
        payload
            .opt("name", &self.name)
            .opt("permissions", &self.permissions.map(|p| p.value().to_string()))
            .opt("hoist", &self.hoist)
            .opt("mentionable", &self.mentionable);
        if let Some(icon) = &self.display_icon {
            let (image, emoji) = match icon {
                Some(RoleIcon::Image(image)) => (Some(image_to_base64_data(image)?), None),
                Some(RoleIcon::Emoji(emoji)) => (None, Some(emoji)),
                None => (None, None),
            };
            payload.put("icon", image).put("unicode_emoji", emoji);
        }
        let colours = self.colours();
        if !colours.is_empty() {
            payload.put("colors", colours);
        }
        let route = route!(PATCH "/guilds/{guild_id}/roles/{role_id}", guild_id = role.guild.id,
            role_id = role.id);
        let data = role.guild.state.http.request(route.body(payload).reason(self.reason)).await?;
        Ok(role.guild.role(&Arc::new(data)))
    }

    async fn set_position(&self, position: i32) -> Result<()> {
        let role = &self.role;
        if position <= 0 {
            return Err(Error::value("Cannot move role to position 0 or below"));
        }
        if role.is_default() {
            return Err(Error::value("Cannot move default role"));
        }
        if role.position == position {
            return Ok(());
        }
        let range = role.position.min(position)..=role.position.max(position);
        let mut roles: Vec<u64> = role
            .guild
            .roles()
            .iter()
            .skip(1)
            .filter(|other| range.contains(&other.position) && other.id != role.id)
            .map(|other| other.id)
            .collect();
        let index = if role.position > position { 0 } else { roles.len() };
        roles.insert(index, role.id);
        role.set_positions(roles.into_iter().zip(range).collect(), self.reason.clone()).await
    }
}

impl CreateRole {
    async fn run(mut self) -> Result<Role> {
        self.colour.get_or_insert_default();
        let mut payload = JsonMap::new();
        payload
            .put("permissions", self.permissions.unwrap_or_default().value().to_string())
            .put("colors", self.colours())
            .opt("hoist", &self.hoist)
            .opt("mentionable", &self.mentionable)
            .opt("name", &self.name);
        match self.display_icon.flatten() {
            Some(RoleIcon::Image(image)) => {
                payload.put("icon", image_to_base64_data(&image)?);
            }
            Some(RoleIcon::Emoji(emoji)) => {
                payload.put("unicode_emoji", emoji);
            }
            None => {}
        }
        let route = route!(POST "/guilds/{guild_id}/roles", guild_id = self.guild.id);
        let data = self.guild.state.http.request(route.body(payload).reason(self.reason)).await?;
        Ok(self.guild.role(&Arc::new(data)))
    }
}

builder! {
    /// The request made by [`Role::move_`].
    pub struct MoveRole => () {
        // `above` and `below` are captures with their own setters, as they take references.
        [role: Role, above: Option<Role>, below: Option<Role>]
        /// Moves the role to the bottom, just above `@everyone`.
        beginning: [set] bool,
        /// Moves the role to the top.
        end: [set] bool,
        /// Moves this many places further up, or down if it is negative.
        offset: [set] i32,
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl MoveRole {
    /// Moves the role to the place of this one.
    ///
    /// As in discord.py, `above` and `below` mean the order of the numbers, not of the list on screen:
    /// the role ends up directly *under* this one in the client.
    pub fn above(mut self, above: &Role) -> Self {
        self.above = Some(above.clone());
        self
    }

    /// Moves the role after this one, which is directly *over* it in the client.
    pub fn below(mut self, below: &Role) -> Self {
        self.below = Some(below.clone());
        self
    }

    async fn run(self) -> Result<()> {
        let role = &self.role;
        let (beginning, end) = (self.beginning.unwrap_or(false), self.end.unwrap_or(false));
        let given = [beginning, end, self.above.is_some(), self.below.is_some()];
        if given.into_iter().filter(|given| *given).count() > 1 {
            return Err(Error::type_("Only one of [beginning, end, above, below] can be used."));
        }
        let mut roles = role.guild.roles();
        let current = roles.iter().position(|other| other == role).unwrap_or(1);
        if let Some(target) = self.above.as_ref().or(self.below.as_ref()) {
            if !roles.contains(target) {
                return Err(Error::value("Target role is from a different guild"));
            }
            if self.above.as_ref().is_some_and(Role::is_default) {
                return Err(Error::value("Role cannot be moved below the default role"));
            }
            if target == role {
                return Err(Error::value("Target role cannot be itself"));
            }
        }
        roles.retain(|other| other != role);
        let place = |target: &Role| roles.iter().position(|other| other == target);
        let index = if beginning {
            1
        } else if end {
            roles.len()
        } else if let Some(above) = self.above.as_ref().and_then(place) {
            above
        } else if let Some(below) = self.below.as_ref().and_then(place) {
            below + 1
        } else {
            current
        };
        let index = (index as i64 + i64::from(self.offset.unwrap_or(0))).max(1) as usize;
        roles.insert(index.min(roles.len()), role.clone());
        role.set_positions(roles.iter().map(|role| role.id).zip(0..).collect(), self.reason).await
    }
}

builder! {
    /// The request made by [`Role::delete`].
    pub struct DeleteRole => () {
        [role: Role]
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl DeleteRole {
    async fn run(self) -> Result<()> {
        let route = route!(DELETE "/guilds/{guild_id}/roles/{role_id}", guild_id = self.role.guild.id,
            role_id = self.role.id);
        self.role.guild.state.http.execute(route.reason(self.reason)).await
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
