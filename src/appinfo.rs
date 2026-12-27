//! What Discord tells about applications.

use std::fmt;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::asset::{Asset, AssetHash};
use crate::errors::{Error, Result};
use crate::flags::ApplicationFlags;
use crate::internal::{self, JsonMap};
use crate::state::State;
use crate::team::{Team, TeamPayload};
use crate::user::{User, UserData};
use crate::utils::image_field;
use crate::{Client, Guild, Permissions};

/// The scopes and permissions that an application asks for when it is added.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct AppInstallParams {
    /// The [OAuth2 scopes](https://docs.discord.com/developers/topics/oauth2#shared-resources-oauth2-scopes)
    /// that the application is added with.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub scopes: Vec<String>,
    /// The permissions that the application gets.
    #[serde(default)]
    pub permissions: Permissions,
}

/// The settings of an application for one way of installing it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct IntegrationTypeConfig {
    /// The scopes and permissions for this way of installing the application.
    #[serde(default)]
    pub oauth2_install_params: Option<AppInstallParams>,
}

#[derive(Default, Deserialize)]
struct IntegrationTypes {
    #[serde(rename = "0", default, deserialize_with = "internal::lenient_opt")]
    guild: Option<IntegrationTypeConfig>,
    #[serde(rename = "1", default, deserialize_with = "internal::lenient_opt")]
    user: Option<IntegrationTypeConfig>,
}

#[derive(Deserialize)]
struct AppInfoPayload {
    #[serde(deserialize_with = "internal::id")]
    id: u64,
    #[serde(default, deserialize_with = "internal::nullable")]
    name: String,
    #[serde(default, deserialize_with = "internal::nullable")]
    description: String,
    #[serde(default)]
    icon: Option<AssetHash>,
    #[serde(default)]
    rpc_origins: Option<Vec<String>>,
    #[serde(default, deserialize_with = "internal::nullable")]
    bot_public: bool,
    #[serde(default, deserialize_with = "internal::nullable")]
    bot_require_code_grant: bool,
    owner: UserData,
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    team: Option<TeamPayload>,
    #[serde(default, deserialize_with = "internal::nullable")]
    verify_key: String,
    #[serde(default, deserialize_with = "internal::opt_id")]
    guild_id: Option<u64>,
    #[serde(default, deserialize_with = "internal::opt_id")]
    primary_sku_id: Option<u64>,
    #[serde(default)]
    slug: Option<String>,
    #[serde(default, deserialize_with = "internal::bits")]
    flags: u64,
    #[serde(default)]
    cover_image: Option<AssetHash>,
    #[serde(default)]
    terms_of_service_url: Option<String>,
    #[serde(default)]
    privacy_policy_url: Option<String>,
    #[serde(default, deserialize_with = "internal::nullable")]
    tags: Vec<String>,
    #[serde(default)]
    custom_install_url: Option<String>,
    #[serde(default)]
    role_connections_verification_url: Option<String>,
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    install_params: Option<AppInstallParams>,
    #[serde(default)]
    interactions_endpoint_url: Option<String>,
    #[serde(default, deserialize_with = "internal::nullable")]
    redirect_uris: Vec<String>,
    #[serde(default, deserialize_with = "internal::nullable")]
    approximate_guild_count: u32,
    #[serde(default)]
    approximate_user_install_count: Option<u32>,
    #[serde(default, deserialize_with = "internal::nullable")]
    integration_types_config: IntegrationTypes,
}

/// The application of the bot, from [`Client::application_info`].
#[derive(Clone)]
#[non_exhaustive]
pub struct AppInfo {
    state: State,
    /// The application's ID.
    pub id: u64,
    /// The name of the application.
    pub name: String,
    /// The description of the application.
    pub description: String,
    /// The RPC origins, if RPC is enabled.
    pub rpc_origins: Option<Vec<String>>,
    /// Whether anyone can add the bot, not only its owner.
    pub bot_public: bool,
    /// Whether adding the bot needs the full OAuth2 code grant.
    pub bot_require_code_grant: bool,
    /// The owner of the application.
    pub owner: User,
    /// The team that owns the application, if a team does.
    pub team: Option<Team>,
    /// The key that signs the interactions sent to the application's own web server.
    pub verify_key: String,
    /// The guild that a game sold on Discord belongs to.
    pub guild_id: Option<u64>,
    /// The ID of the "Game SKU" of a game sold on Discord, if it exists.
    pub primary_sku_id: Option<u64>,
    /// The last part of the store page's URL of a game sold on Discord.
    pub slug: Option<String>,
    /// The URL of the terms of service.
    pub terms_of_service_url: Option<String>,
    /// The URL of the privacy policy.
    pub privacy_policy_url: Option<String>,
    /// The tags that describe what the application does.
    pub tags: Vec<String>,
    /// The custom URL that adds the application, if one is set.
    pub custom_install_url: Option<String>,
    /// The URL that verifies role connections, if one is set.
    pub role_connections_verification_url: Option<String>,
    /// The scopes and permissions the application is added with.
    pub install_params: Option<AppInstallParams>,
    /// The URL that Discord sends interactions to, if they do not come over the gateway.
    pub interactions_endpoint_url: Option<String>,
    /// The URLs that OAuth2 may redirect to.
    pub redirect_uris: Vec<String>,
    /// The approximate number of guilds that have the application.
    pub approximate_guild_count: u32,
    /// The approximate number of users who installed the application for themselves.
    pub approximate_user_install_count: Option<u32>,
    icon: Option<AssetHash>,
    cover_image: Option<AssetHash>,
    flags: u64,
    guild_config: Option<IntegrationTypeConfig>,
    user_config: Option<IntegrationTypeConfig>,
}
handle!(@id AppInfo);

impl AppInfo {
    pub(crate) fn from_json(state: &State, raw: &str) -> Result<Self> {
        crate::state::from_json(raw).map(|data| Self::new(state, data))
    }

    fn new(state: &State, data: AppInfoPayload) -> Self {
        Self {
            state: state.clone(),
            id: data.id,
            name: data.name,
            description: data.description,
            rpc_origins: data.rpc_origins,
            bot_public: data.bot_public,
            bot_require_code_grant: data.bot_require_code_grant,
            owner: User::new(state, Arc::new(data.owner)),
            team: data.team.map(|team| Team::new(state, team)),
            verify_key: data.verify_key,
            guild_id: data.guild_id,
            primary_sku_id: data.primary_sku_id,
            slug: data.slug,
            terms_of_service_url: data.terms_of_service_url,
            privacy_policy_url: data.privacy_policy_url,
            tags: data.tags,
            custom_install_url: data.custom_install_url,
            role_connections_verification_url: data.role_connections_verification_url,
            install_params: data.install_params,
            interactions_endpoint_url: data.interactions_endpoint_url,
            redirect_uris: data.redirect_uris,
            approximate_guild_count: data.approximate_guild_count,
            approximate_user_install_count: data.approximate_user_install_count,
            icon: data.icon,
            cover_image: data.cover_image,
            flags: data.flags,
            guild_config: data.integration_types_config.guild,
            user_config: data.integration_types_config.user,
        }
    }

    /// The icon of the application.
    pub fn icon(&self) -> Option<Asset> {
        Some(Asset::from_icon(&self.state.http, self.id, self.icon.as_ref()?, "app"))
    }

    /// The cover image of a game sold on Discord.
    pub fn cover_image(&self) -> Option<Asset> {
        Some(Asset::from_cover_image(&self.state.http, self.id, self.cover_image.as_ref()?))
    }

    /// The guild that a game sold on Discord belongs to, if it is in the cache.
    pub fn guild(&self) -> Option<Guild> {
        self.state.get_guild(self.guild_id?)
    }

    /// The flags of the application.
    pub fn flags(&self) -> ApplicationFlags {
        ApplicationFlags::from_value(self.flags)
    }

    /// The settings for adding the application to a guild. `None` if that is not possible.
    pub fn guild_integration_config(&self) -> Option<&IntegrationTypeConfig> {
        self.guild_config.as_ref()
    }

    /// The settings for installing the application for a user. `None` if that is not possible.
    pub fn user_integration_config(&self) -> Option<&IntegrationTypeConfig> {
        self.user_config.as_ref()
    }

    /// Edits the application. Only what is given changes, and the result is the edited application.
    ///
    /// Fails with a `ValueError` if permissions are given without the matching scopes, or if those
    /// scopes do not contain `bot`.
    pub fn edit(&self) -> EditAppInfo {
        EditAppInfo::new(self.state.clone())
    }
}

impl fmt::Debug for AppInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<AppInfo id={} name={:?} description={:?} public={} owner={:?}>",
            self.id, self.name, self.description, self.bot_public, self.owner
        )
    }
}

builder! {
    /// The request made by [`AppInfo::edit`].
    pub struct EditAppInfo => AppInfo {
        [state: State],
        /// The custom URL that adds the application.
        custom_install_url: [nullable] String,
        /// The description.
        description: [nullable] String,
        /// The URL that verifies role connections.
        role_connections_verification_url: [nullable] String,
        /// The scopes the application is added with.
        install_params_scopes: [nullable] Vec<String>,
        /// The permissions the application is added with. Needs `install_params_scopes` with `bot`.
        install_params_permissions: [nullable] Permissions,
        /// The flags. Only the limited intent flags can be changed.
        flags: [nullable] ApplicationFlags,
        /// The icon, as the bytes of an image file.
        icon: [nullable] Vec<u8>,
        /// The cover image, as the bytes of an image file.
        cover_image: [nullable] Vec<u8>,
        /// The URL that Discord sends interactions to.
        interactions_endpoint_url: [nullable] String,
        /// The tags that describe what the application does.
        tags: [nullable] Vec<String>,
        /// The scopes for adding the application to a guild.
        guild_install_scopes: [nullable] Vec<String>,
        /// The permissions for adding the application to a guild. Needs `guild_install_scopes` with `bot`.
        guild_install_permissions: [nullable] Permissions,
        /// The scopes for installing the application for a user.
        user_install_scopes: [nullable] Vec<String>,
        /// The permissions for installing the application for a user. Needs `user_install_scopes` with `bot`.
        user_install_permissions: [nullable] Permissions,
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

/// The scopes and permissions of one way to install the application, or `None` if neither was given.
fn install_params(
    kind: &str,
    scopes: Option<Option<Vec<String>>>,
    permissions: Option<Option<Permissions>>,
) -> Result<Option<Value>> {
    if scopes.is_none() && permissions.is_none() {
        return Ok(None);
    }
    let scopes = scopes.flatten().unwrap_or_default();
    if permissions.is_some() && !scopes.iter().any(|scope| scope == "bot") {
        return Err(Error::value(format!("'bot' must be in {kind}_scopes if {kind}_permissions is set")));
    }
    Ok(Some(json!({ "scopes": scopes, "permissions": permissions.flatten().unwrap_or_default().value() })))
}

impl EditAppInfo {
    async fn run(self) -> Result<AppInfo> {
        let mut body = JsonMap::new();
        body.opt("custom_install_url", &self.custom_install_url)
            .opt("description", &self.description)
            .opt("role_connections_verification_url", &self.role_connections_verification_url)
            .opt("flags", &self.flags.map(|flags| flags.map(|flags| flags.value())))
            .opt("icon", &image_field(self.icon)?)
            .opt("cover_image", &image_field(self.cover_image)?)
            .opt("interactions_endpoint_url", &self.interactions_endpoint_url)
            .opt("tags", &self.tags);
        match self.install_params_scopes {
            Some(None) => _ = body.put("install_params", Value::Null),
            None if self.install_params_permissions.is_some() => {
                return Err(Error::value(
                    "install_params_scopes must be set if install_params_permissions is set",
                ));
            }
            scopes => {
                let params = install_params("install_params", scopes, self.install_params_permissions)?;
                body.opt("install_params", &params);
            }
        }
        let mut types = JsonMap::new();
        for (key, params) in [
            (
                "0",
                install_params("guild_install", self.guild_install_scopes, self.guild_install_permissions)?,
            ),
            ("1", install_params("user_install", self.user_install_scopes, self.user_install_permissions)?),
        ] {
            types.opt(key, &params.map(|params| json!({ "oauth2_install_params": params })));
        }
        if !types.is_empty() {
            body.put("integration_types_config", types);
        }
        let route = route!(PATCH "/applications/@me").body(body).reason(self.reason);
        Ok(AppInfo::new(&self.state, self.state.http.request(route).await?))
    }
}

impl Client {
    /// Fetches the bot's application, for example to find out who owns the bot.
    pub async fn application_info(&self) -> Result<AppInfo> {
        AppInfo::from_json(&self.state, self.application_text().await?.get())
    }

    pub(crate) async fn application_text(&self) -> Result<Box<serde_json::value::RawValue>> {
        self.state.http.request(route!(GET "/oauth2/applications/@me")).await
    }
}

/// What is stored about a [`PartialAppInfo`], which dereferences to it.
#[derive(Clone, Debug, Deserialize)]
#[non_exhaustive]
pub struct PartialAppInfoData {
    /// The application's ID.
    #[serde(deserialize_with = "internal::id")]
    pub id: u64,
    /// The name of the application.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub name: String,
    /// The description of the application.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub description: String,
    /// The RPC origins, if RPC is enabled.
    #[serde(default)]
    pub rpc_origins: Option<Vec<String>>,
    /// The key that signs the interactions sent to the application's own web server.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub verify_key: String,
    /// The URL of the terms of service.
    #[serde(default)]
    pub terms_of_service_url: Option<String>,
    /// The URL of the privacy policy.
    #[serde(default)]
    pub privacy_policy_url: Option<String>,
    /// The approximate number of guilds that have the application.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub approximate_guild_count: u32,
    /// The URLs that OAuth2 may redirect to.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub redirect_uris: Vec<String>,
    /// The URL that Discord sends interactions to, if they do not come over the gateway.
    #[serde(default)]
    pub interactions_endpoint_url: Option<String>,
    /// The URL that verifies role connections, if one is set.
    #[serde(default)]
    pub role_connections_verification_url: Option<String>,
    #[serde(default)]
    icon: Option<AssetHash>,
    #[serde(default)]
    cover_image: Option<AssetHash>,
    #[serde(default, deserialize_with = "internal::bits")]
    flags: u64,
}

/// The application that an [`Invite`](crate::Invite) leads to.
#[derive(Clone)]
pub struct PartialAppInfo {
    state: State,
    data: Arc<PartialAppInfoData>,
}
handle!(PartialAppInfo => PartialAppInfoData);

impl PartialAppInfo {
    pub(crate) fn new(state: &State, data: PartialAppInfoData) -> Self {
        Self { state: state.clone(), data: Arc::new(data) }
    }

    /// The icon of the application.
    pub fn icon(&self) -> Option<Asset> {
        Some(Asset::from_icon(&self.state.http, self.id, self.data.icon.as_ref()?, "app"))
    }

    /// The cover image on the application's store page.
    pub fn cover_image(&self) -> Option<Asset> {
        Some(Asset::from_cover_image(&self.state.http, self.id, self.data.cover_image.as_ref()?))
    }

    /// The flags of the application.
    pub fn flags(&self) -> ApplicationFlags {
        ApplicationFlags::from_value(self.data.flags)
    }
}

impl fmt::Debug for PartialAppInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<PartialAppInfo id={} name={:?} description={:?}>", self.id, self.name, self.description)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_permissions_need_the_bot_scope() {
        let permissions = Permissions::none().send_messages(true);
        let error = install_params("guild_install", None, Some(Some(permissions))).unwrap_err();
        assert_eq!(
            error.to_string(),
            "'bot' must be in guild_install_scopes if guild_install_permissions is set"
        );
        let scopes = Some(Some(vec!["bot".to_owned()]));
        let params = install_params("guild_install", scopes, Some(Some(permissions))).unwrap();
        assert_eq!(params, Some(json!({ "scopes": ["bot"], "permissions": permissions.value() })));
        assert_eq!(install_params("user_install", None, None).unwrap(), None);
    }
}
