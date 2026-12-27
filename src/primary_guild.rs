//! The guild whose tag a user shows next to their name.

use std::fmt;

use serde::Deserialize;

use crate::asset::{Asset, AssetHash};
use crate::http::HTTPClient;
use crate::internal;
use crate::utils::{DateTime, snowflake_time};

/// What is stored about a [`PrimaryGuild`].
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub(crate) struct PrimaryGuildData {
    #[serde(rename = "identity_guild_id", deserialize_with = "internal::opt_id")]
    pub(crate) id: Option<u64>,
    pub(crate) identity_enabled: Option<bool>,
    pub(crate) tag: Option<String>,
    pub(crate) badge: Option<AssetHash>,
}

/// The guild whose tag a user shows next to their name.
#[derive(Clone)]
#[non_exhaustive]
pub struct PrimaryGuild {
    /// The ID of the guild, if the user chose one.
    pub id: Option<u64>,
    /// The tag of the guild.
    pub tag: Option<String>,
    /// Whether the tag is shown. `None` means that Discord removed it, for example because the guild
    /// changed its tag and the user has not agreed to the new one yet.
    ///
    /// This can be `Some(true)` even though [`id`](Self::id) is `None`.
    pub identity_enabled: Option<bool>,
    badge: Option<AssetHash>,
    http: HTTPClient,
}

impl PrimaryGuild {
    pub(crate) fn new(http: &HTTPClient, data: Option<&PrimaryGuildData>) -> Self {
        let data = data
            .cloned()
            .unwrap_or_else(|| PrimaryGuildData { identity_enabled: Some(false), ..Default::default() });
        Self {
            id: data.id,
            tag: data.tag,
            identity_enabled: data.identity_enabled,
            badge: data.badge,
            http: http.clone(),
        }
    }

    /// The badge shown next to the tag.
    pub fn badge(&self) -> Option<Asset> {
        let (id, badge) = (self.id?, self.badge.as_ref()?);
        let path = format!("/guild-tag-badges/{id}/{badge}.png?size=64");
        Some(Asset::new(&self.http, path, badge.to_string(), false))
    }

    /// When the guild was created.
    pub fn created_at(&self) -> Option<DateTime> {
        self.id.map(snowflake_time)
    }
}

impl fmt::Debug for PrimaryGuild {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<PrimaryGuild id={:?} identity_enabled={:?} tag={:?}>",
            self.id, self.identity_enabled, self.tag
        )
    }
}
