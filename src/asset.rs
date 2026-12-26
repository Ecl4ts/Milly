//! Images and other files on Discord's CDN.

use std::fmt;

use serde::{Deserialize, Deserializer};

use crate::http::HTTPClient;

/// The hash that identifies an image. Discord sends 32 hexadecimal digits, which fit in 16 bytes.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) enum AssetHash {
    Md5 { animated: bool, hash: [u8; 16] },
    Other(Box<str>),
}

impl AssetHash {
    pub(crate) fn new(text: &str) -> Self {
        let (animated, digits) = match text.strip_prefix("a_") {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        let lower_hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
        if digits.len() == 32
            && digits.bytes().all(lower_hex)
            && let Ok(value) = u128::from_str_radix(digits, 16)
        {
            return Self::Md5 { animated, hash: value.to_be_bytes() };
        }
        Self::Other(text.into())
    }

    pub(crate) fn is_animated(&self) -> bool {
        match self {
            Self::Md5 { animated, .. } => *animated,
            Self::Other(text) => text.starts_with("a_"),
        }
    }
}

impl fmt::Display for AssetHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Md5 { animated, hash } => {
                let prefix = if *animated { "a_" } else { "" };
                write!(f, "{prefix}{:032x}", u128::from_be_bytes(*hash))
            }
            Self::Other(text) => f.write_str(text),
        }
    }
}

impl fmt::Debug for AssetHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "\"{self}\"")
    }
}

impl<'de> Deserialize<'de> for AssetHash {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Self::new(&<std::borrow::Cow<'de, str>>::deserialize(d)?))
    }
}

/// An image or other file on Discord's CDN.
#[derive(Clone)]
pub struct Asset {
    #[allow(dead_code)]
    http: HTTPClient,
    url: String,
    key: String,
    animated: bool,
}

impl Asset {
    /// The address of Discord's CDN.
    pub const BASE: &'static str = "https://cdn.discordapp.com";

    pub(crate) fn new(http: &HTTPClient, path: String, key: impl Into<String>, animated: bool) -> Self {
        Self { http: http.clone(), url: format!("{}{path}", Self::BASE), key: key.into(), animated }
    }

    /// The address of the image.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The name that identifies the image.
    pub fn key(&self) -> &str {
        &self.key
    }

    /// Whether the image is animated.
    pub fn is_animated(&self) -> bool {
        self.animated
    }
}

impl fmt::Display for Asset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.url)
    }
}

impl fmt::Debug for Asset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<Asset url={:?}>", self.url)
    }
}

impl PartialEq for Asset {
    fn eq(&self, other: &Self) -> bool {
        self.url == other.url
    }
}
impl Eq for Asset {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_round_trip() {
        for text in [
            "a_0123456789abcdef0123456789abcdef",
            "00000000000000000000000000000001",
            "clyde",
            "0123456789ABCDEF0123456789ABCDEF",
        ] {
            assert_eq!(AssetHash::new(text).to_string(), text);
        }
        assert!(AssetHash::new("a_0123456789abcdef0123456789abcdef").is_animated());
        assert_eq!(size_of::<Option<AssetHash>>(), 24);
    }
}
