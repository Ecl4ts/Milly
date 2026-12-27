//! Collectibles that decorate a user's profile.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Deserializer};

use crate::asset::Asset;
use crate::enums::{CollectibleType, NameplatePalette};
use crate::http::HTTPClient;
use crate::internal;
use crate::utils::DateTime;

/// What is stored about a [`Collectible`].
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub(crate) struct CollectibleData {
    /// The key of the object, which is not part of it.
    #[serde(skip)]
    type_: CollectibleType,
    asset: Box<str>,
    #[serde(deserialize_with = "internal::id")]
    sku_id: u64,
    #[serde(default)]
    label: Box<str>,
    #[serde(default)]
    expires_at: Option<DateTime>,
    #[serde(default)]
    palette: Option<NameplatePalette>,
}

/// Reads the object of `type: collectible or null` that Discord sends.
pub(crate) fn collectibles<'de, D: Deserializer<'de>>(d: D) -> Result<Box<[CollectibleData]>, D::Error> {
    let map = Option::<BTreeMap<String, Box<serde_json::value::RawValue>>>::deserialize(d)?;
    let parse = |(key, raw): (String, Box<serde_json::value::RawValue>)| match serde_json::from_str::<
        Option<CollectibleData>,
    >(raw.get())
    {
        Ok(data) => data.map(|data| CollectibleData { type_: CollectibleType::from_value(&key), ..data }),
        Err(error) => {
            log::warn!("Ignoring a malformed {key} collectible from Discord: {error}");
            None
        }
    };
    Ok(map.unwrap_or_default().into_iter().filter_map(parse).collect())
}

/// Something from the shop that decorates a user's profile, such as a nameplate.
#[derive(Clone)]
#[non_exhaustive]
pub struct Collectible {
    /// What kind of collectible this is.
    pub type_: CollectibleType,
    /// The SKU of the collectible.
    pub sku_id: u64,
    /// The label, which describes the collectible to screen readers.
    pub label: String,
    /// When the collectible expires, if it does.
    pub expires_at: Option<DateTime>,
    /// The background colour. Only nameplates have one.
    pub palette: Option<NameplatePalette>,
    asset: String,
    http: HTTPClient,
}

impl Collectible {
    pub(crate) fn new(http: &HTTPClient, data: &CollectibleData) -> Self {
        Self {
            type_: data.type_,
            sku_id: data.sku_id,
            label: data.label.to_string(),
            expires_at: data.expires_at,
            palette: data.palette,
            asset: data.asset.to_string(),
            http: http.clone(),
        }
    }

    fn file(&self, name: &str, animated: bool) -> Asset {
        let path = format!("/assets/collectibles/{}{name}", self.asset);
        Asset::new(&self.http, path, self.asset.clone(), animated)
    }

    /// The image of the collectible.
    pub fn static_(&self) -> Asset {
        self.file("static.png", false)
    }

    /// The animation of the collectible.
    pub fn animated(&self) -> Asset {
        self.file("asset.webm", true)
    }
}

impl fmt::Debug for Collectible {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<Collectible type={} sku_id={}", self.type_.name(), self.sku_id)?;
        if let Some(palette) = self.palette {
            write!(f, " palette={palette:?}")?;
        }
        f.write_str(">")
    }
}
