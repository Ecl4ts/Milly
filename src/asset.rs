//! Images and other files on Discord's CDN.

use std::fmt;

use bytes::Bytes;
use serde::{Deserialize, Deserializer};

use crate::http::HTTPClient;
use crate::utils::valid_icon_size;
use crate::{Error, File, Result};

/// The connection of plain data that can download something. `None` for objects that a user created.
/// It does not take part in comparisons.
#[derive(Clone, Default)]
pub(crate) struct Http(pub(crate) Option<HTTPClient>);

impl Http {
    pub(crate) fn get(&self) -> Result<&HTTPClient> {
        self.0.as_ref().ok_or_else(|| Error::client("Invalid state (no ConnectionState provided)"))
    }
}
impl From<&HTTPClient> for Http {
    fn from(http: &HTTPClient) -> Self {
        Self(Some(http.clone()))
    }
}
impl PartialEq for Http {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl fmt::Debug for Http {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Http")
    }
}

/// Writes a download to disk and returns its size.
pub(crate) async fn save(data: &Bytes, path: impl AsRef<std::path::Path>) -> Result<usize> {
    tokio::fs::write(path, data).await?;
    Ok(data.len())
}

builder! {
    /// The request made by the `to_file` methods of emojis, stickers and other images.
    pub struct AssetToFile => File {
        [http: Result<HTTPClient>, url: String],
        /// Names the file. By default it has the name in the address.
        filename: [into] String,
        /// Sets the alternative text.
        description: [into] String,
        /// Marks the file as a spoiler.
        spoiler: [set] bool,
    }
}

impl AssetToFile {
    async fn run(self) -> Result<File> {
        let data = self.http?.get_from_cdn(&self.url).await?;
        let filename = self.filename.unwrap_or_else(|| {
            let url = reqwest::Url::parse(&self.url).ok();
            let name = url.as_ref().and_then(|url| url.path_segments()?.next_back());
            name.filter(|name| !name.is_empty()).unwrap_or("untitled").to_owned()
        });
        let mut file = File::from_bytes(data, filename).spoiler(self.spoiler.unwrap_or(false));
        file.description = self.description;
        Ok(file)
    }
}

/// discord.py's `AssetMixin`. The type needs `fn url(&self)` and `fn connection(&self) -> Result<&HTTPClient>`,
/// which fails if there is nothing to download.
macro_rules! asset_mixin {
    ($name:ident) => {
        impl $name {
            /// Downloads the image.
            pub async fn read(&self) -> $crate::Result<::bytes::Bytes> {
                self.connection()?.get_from_cdn(&self.url()).await
            }

            /// Downloads the image into a file on disk and returns the number of bytes.
            pub async fn save(&self, path: impl AsRef<::std::path::Path>) -> $crate::Result<usize> {
                $crate::asset::save(&self.read().await?, path).await
            }

            /// Downloads the image so that it can be sent again.
            pub fn to_file(&self) -> $crate::asset::AssetToFile {
                $crate::asset::AssetToFile::new(self.connection().cloned(), self.url().to_string())
            }
        }
    };
}
pub(crate) use asset_mixin;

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

const VALID_STATIC_FORMATS: [&str; 4] = ["webp", "jpeg", "jpg", "png"];
const VALID_ASSET_FORMATS: [&str; 5] = ["webp", "jpeg", "jpg", "png", "gif"];

/// An image or other file on Discord's CDN. It prints as its address.
///
/// ```no_run
/// # async fn f(user: discord::User) -> discord::Result<()> {
/// if let Some(avatar) = user.avatar() {
///     let url = avatar.with_size(256)?.with_static_format("webp")?;
///     println!("{url}");
///     avatar.save("avatar.png").await?;
/// }
/// # Ok(()) }
/// ```
#[derive(Clone)]
pub struct Asset {
    http: HTTPClient,
    url: String,
    key: String,
    animated: bool,
}

/// `gif` for hashes of animated images, which start with `a_`, and `png` for others.
fn extension(hash: &str) -> &'static str {
    if hash.starts_with("a_") { "gif" } else { "png" }
}

impl Asset {
    /// The address of Discord's CDN.
    pub const BASE: &'static str = "https://cdn.discordapp.com";

    pub(crate) fn new(http: &HTTPClient, path: String, key: impl Into<String>, animated: bool) -> Self {
        Self { http: http.clone(), url: format!("{}{path}", Self::BASE), key: key.into(), animated }
    }

    /// An image at `{folder}/{hash}.png`, or `.gif` if it is animated.
    fn hashed(http: &HTTPClient, folder: &str, hash: impl fmt::Display, size: u32) -> Self {
        let hash = hash.to_string();
        let path = format!("/{folder}/{hash}.{}?size={size}", extension(&hash));
        let animated = hash.starts_with("a_");
        Self::new(http, path, hash, animated)
    }

    pub(crate) fn from_default_avatar(http: &HTTPClient, index: u64) -> Self {
        Self::new(http, format!("/embed/avatars/{index}.png"), index.to_string(), false)
    }

    pub(crate) fn from_avatar(http: &HTTPClient, user_id: u64, avatar: impl fmt::Display) -> Self {
        Self::hashed(http, &format!("avatars/{user_id}"), avatar, 1024)
    }

    pub(crate) fn from_guild_avatar(
        http: &HTTPClient,
        guild_id: u64,
        member_id: u64,
        avatar: impl fmt::Display,
    ) -> Self {
        Self::hashed(http, &format!("guilds/{guild_id}/users/{member_id}/avatars"), avatar, 1024)
    }

    pub(crate) fn from_guild_banner(
        http: &HTTPClient,
        guild_id: u64,
        member_id: u64,
        banner: impl fmt::Display,
    ) -> Self {
        Self::hashed(http, &format!("guilds/{guild_id}/users/{member_id}/banners"), banner, 1024)
    }

    pub(crate) fn from_avatar_decoration(http: &HTTPClient, decoration: impl fmt::Display) -> Self {
        let path = format!("/avatar-decoration-presets/{decoration}.png?size=96");
        Self::new(http, path, decoration.to_string(), true)
    }

    /// The icon of a role or application; `path` is `role` or `app`.
    pub(crate) fn from_icon(http: &HTTPClient, id: u64, icon: impl fmt::Display, path: &str) -> Self {
        Self::new(http, format!("/{path}-icons/{id}/{icon}.png?size=1024"), icon.to_string(), false)
    }

    pub(crate) fn from_cover_image(http: &HTTPClient, id: u64, cover_image: impl fmt::Display) -> Self {
        let path = format!("/app-assets/{id}/store/{cover_image}.png?size=1024");
        Self::new(http, path, cover_image.to_string(), false)
    }

    /// `path` is `banners`, `splashes` or `discovery-splashes`.
    pub(crate) fn from_guild_image(
        http: &HTTPClient,
        guild_id: u64,
        image: impl fmt::Display,
        path: &str,
    ) -> Self {
        Self::hashed(http, &format!("{path}/{guild_id}"), image, 1024)
    }

    pub(crate) fn from_guild_icon(http: &HTTPClient, guild_id: u64, icon: impl fmt::Display) -> Self {
        Self::hashed(http, &format!("icons/{guild_id}"), icon, 1024)
    }

    pub(crate) fn from_user_banner(http: &HTTPClient, user_id: u64, banner: impl fmt::Display) -> Self {
        Self::hashed(http, &format!("banners/{user_id}"), banner, 512)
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

    fn with_url(&self, url: String) -> Self {
        Self { url, ..self.clone() }
    }

    /// Changes several properties at once. Finish with `build()`.
    ///
    /// ```no_run
    /// # fn f(asset: discord::Asset) -> discord::Result<()> {
    /// let small = asset.replace().size(64).format("gif").static_format("png").build()?;
    /// # Ok(()) }
    /// ```
    pub fn replace(&self) -> Replace<'_> {
        Replace { asset: self, size: None, format: None, static_format: None }
    }

    /// The same image in another size. Fails unless the size is a power of two from 16 to 4096.
    pub fn with_size(&self, size: u32) -> Result<Self> {
        self.replace().size(size).build()
    }

    /// The same image in another format: `webp`, `jpeg`, `jpg`, `png`, or `gif` if it is animated.
    pub fn with_format(&self, format: &str) -> Result<Self> {
        self.replace().format(format).build()
    }

    /// The same image in another format, unless it is animated. Then nothing changes.
    pub fn with_static_format(&self, format: &str) -> Result<Self> {
        self.replace().static_format(format).build()
    }
}

asset_mixin!(Asset);
impl Asset {
    fn connection(&self) -> Result<&HTTPClient> {
        Ok(&self.http)
    }
}

/// The changes made by [`Asset::replace`].
#[derive(Clone, Debug)]
#[must_use = "nothing changes until `build` is called"]
pub struct Replace<'a> {
    asset: &'a Asset,
    size: Option<u32>,
    format: Option<&'a str>,
    static_format: Option<&'a str>,
}

impl<'a> Replace<'a> {
    /// The new size, a power of two from 16 to 4096.
    pub fn size(mut self, size: u32) -> Self {
        self.size = Some(size);
        self
    }
    /// The new format: `webp`, `jpeg`, `jpg`, `png`, or `gif` if the image is animated.
    pub fn format(mut self, format: &'a str) -> Self {
        self.format = Some(format);
        self
    }
    /// The new format if the image is not animated. It is preferred over [`format`](Self::format) then.
    pub fn static_format(mut self, static_format: &'a str) -> Self {
        self.static_format = Some(static_format);
        self
    }

    /// Creates the new asset. Fails if the size or a format is not valid.
    pub fn build(self) -> Result<Asset> {
        let animated = self.asset.animated;
        let mut extension = None;
        if let Some(format) = self.format {
            let valid = if animated { &VALID_ASSET_FORMATS[..] } else { &VALID_STATIC_FORMATS };
            if !valid.contains(&format) && (animated || self.static_format.is_none()) {
                return Err(Error::value(format!("format must be one of {valid:?}")));
            }
            extension = Some(format);
        }
        if let Some(format) = self.static_format.filter(|_| !animated) {
            if !VALID_STATIC_FORMATS.contains(&format) {
                let message = format!("static_format must be one of {VALID_STATIC_FORMATS:?}");
                return Err(Error::value(message));
            }
            extension = Some(format);
        }
        let (path, query) = self.asset.url.split_once('?').unwrap_or((&self.asset.url, ""));
        let mut url = match (extension, path.rfind('.').filter(|dot| !path[*dot..].contains('/'))) {
            (Some(extension), dot) => format!("{}.{extension}", &path[..dot.unwrap_or(path.len())]),
            (None, _) => path.to_owned(),
        };
        if let Some(size) = self.size {
            if !valid_icon_size(size) {
                return Err(Error::value("size must be a power of 2 between 16 and 4096"));
            }
            url.push_str(&format!("?size={size}"));
        } else if !query.is_empty() {
            url.push('?');
            url.push_str(query);
        }
        Ok(self.asset.with_url(url))
    }
}

impl fmt::Display for Asset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.url)
    }
}

impl fmt::Debug for Asset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<Asset url={:?}>", self.url.strip_prefix(Self::BASE).unwrap_or(&self.url))
    }
}

impl PartialEq for Asset {
    fn eq(&self, other: &Self) -> bool {
        self.url == other.url
    }
}
impl Eq for Asset {}
impl std::hash::Hash for Asset {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.url.hash(state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::HTTPOptions;

    fn http() -> HTTPClient {
        HTTPClient::new(HTTPOptions::default())
    }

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

    #[test]
    fn every_kind_of_asset_has_its_address() {
        let http = http();
        let cases = [
            (Asset::from_default_avatar(&http, 3), "/embed/avatars/3.png", false),
            (Asset::from_avatar(&http, 1, "ab"), "/avatars/1/ab.png?size=1024", false),
            (Asset::from_avatar(&http, 1, AssetHash::new("a_ab")), "/avatars/1/a_ab.gif?size=1024", true),
            (
                Asset::from_guild_avatar(&http, 1, 2, "a_b"),
                "/guilds/1/users/2/avatars/a_b.gif?size=1024",
                true,
            ),
            (Asset::from_guild_banner(&http, 1, 2, "b"), "/guilds/1/users/2/banners/b.png?size=1024", false),
            (Asset::from_avatar_decoration(&http, "d"), "/avatar-decoration-presets/d.png?size=96", true),
            (Asset::from_icon(&http, 1, "i", "role"), "/role-icons/1/i.png?size=1024", false),
            (Asset::from_cover_image(&http, 1, "c"), "/app-assets/1/store/c.png?size=1024", false),
            (Asset::from_guild_image(&http, 1, "a_s", "splashes"), "/splashes/1/a_s.gif?size=1024", true),
            (Asset::from_guild_icon(&http, 1, "i"), "/icons/1/i.png?size=1024", false),
            (Asset::from_user_banner(&http, 1, "a_b"), "/banners/1/a_b.gif?size=512", true),
        ];
        for (asset, path, animated) in cases {
            assert_eq!(asset.url(), format!("{}{path}", Asset::BASE));
            assert_eq!(asset.is_animated(), animated, "{path}");
            assert_eq!(format!("{asset:?}"), format!("<Asset url={path:?}>"));
        }
        assert_eq!(Asset::from_icon(&http, 1, "hash", "app").key(), "hash");
    }

    #[test]
    fn assets_change_size_and_format() {
        let (http, base) = (http(), Asset::BASE);
        let still = Asset::from_avatar(&http, 1, "ab");
        let moving = Asset::from_avatar(&http, 1, "a_ab");
        let url = |asset: Result<Asset>| asset.unwrap().to_string();
        assert_eq!(url(still.with_size(64)), format!("{base}/avatars/1/ab.png?size=64"));
        assert_eq!(url(still.with_format("webp")), format!("{base}/avatars/1/ab.webp?size=1024"));
        assert_eq!(url(moving.with_format("gif")), format!("{base}/avatars/1/a_ab.gif?size=1024"));
        assert_eq!(url(still.with_static_format("jpg")), format!("{base}/avatars/1/ab.jpg?size=1024"));
        assert_eq!(moving.with_static_format("jpg").unwrap(), moving);

        // A valid static format makes up for a format that only animated images have.
        let both = |asset: &Asset| asset.replace().size(16).format("gif").static_format("png").build();
        assert_eq!(url(both(&still)), format!("{base}/avatars/1/ab.png?size=16"));
        assert_eq!(url(both(&moving)), format!("{base}/avatars/1/a_ab.gif?size=16"));

        for (result, message) in [
            (still.with_size(100), "size must be a power of 2 between 16 and 4096"),
            (still.with_format("gif"), "format must be one of [\"webp\", \"jpeg\", \"jpg\", \"png\"]"),
            (
                moving.with_format("bmp"),
                "format must be one of [\"webp\", \"jpeg\", \"jpg\", \"png\", \"gif\"]",
            ),
            (
                still.with_static_format("gif"),
                "static_format must be one of [\"webp\", \"jpeg\", \"jpg\", \"png\"]",
            ),
        ] {
            let error = result.unwrap_err();
            assert!(matches!(&error, Error::ValueError(text) if text == message), "{error:?}");
        }
    }

    #[tokio::test]
    async fn assets_are_downloaded() {
        use discord_mock::{Mock, Reply};
        let mock = Mock::start().await;
        mock.on("GET", "/avatars/{id}/{file}", |_| Reply::bytes("picture"));
        let url = format!("{}/avatars/1/ab.png?size=16", mock.api_base());
        let asset = Asset::from_avatar(&http(), 1, "ab").with_url(url);
        assert_eq!(asset.read().await.unwrap(), "picture");

        let path = std::env::temp_dir().join(format!("discord-rs-asset-{}", std::process::id()));
        assert_eq!(asset.save(&path).await.unwrap(), 7);
        assert_eq!(std::fs::read(&path).unwrap(), b"picture");
        std::fs::remove_file(&path).unwrap();

        assert_eq!(asset.to_file().await.unwrap().filename(), "ab.png");
        let file = asset.to_file().filename("me.png").description("my face").spoiler(true).await.unwrap();
        assert_eq!(
            (file.filename().as_str(), file.description.as_deref()),
            ("SPOILER_me.png", Some("my face"))
        );

        let missing = asset.with_url(format!("{}/nothing", mock.api_base()));
        let error = missing.read().await.unwrap_err();
        assert!(matches!(&error, Error::NotFound(e) if e.text == "asset not found"), "{error:?}");
    }

    #[tokio::test]
    async fn everything_with_an_image_or_sound_can_be_downloaded() {
        use crate::{BaseSoundboardSound, Component, Emoji, Sticker, StickerItem, UnfurledMediaItem};
        use discord_mock::{Mock, Reply};
        let mock = Mock::start().await;
        crate::http::CDN.with_borrow_mut(|cdn| {
            *cdn = [Asset::BASE, "https://media.discordapp.net"].map(|host| (host, mock.api_base())).into();
        });
        for (path, data) in [
            ("/emojis/{file}", "emoji"),
            ("/stickers/{file}", "sticker"),
            ("/soundboard-sounds/{id}", "sound"),
            ("/media.png", "media"),
        ] {
            mock.on("GET", path, move |_| Reply::bytes(data));
        }
        let state = crate::state::ConnectionState::new(crate::Intents::none());
        let emoji = Emoji::new(&state, 1, serde_json::from_str(r#"{ "id": "5", "name": "crab" }"#).unwrap());
        let json = r#"{ "id": "7", "name": "Wave", "format_type": 4 }"#;
        let item = StickerItem { state: state.clone(), data: serde_json::from_str(json).unwrap() };
        let sticker = Sticker { state: state.clone(), data: serde_json::from_str(json).unwrap() };
        let sound = BaseSoundboardSound::new(&state, 9, 1.0);
        let mut component: Component = serde_json::from_str(&format!(
            r#"{{ "type": 11, "media": {{ "url": "{}/media.png" }} }}"#,
            mock.api_base()
        ))
        .unwrap();
        component.connect(&state.http);
        let Component::Thumbnail(thumbnail) = component else { panic!("{component:?}") };
        let media: UnfurledMediaItem = thumbnail.media;

        let path = std::env::temp_dir().join(format!("discord-rs-download-{}", std::process::id()));
        macro_rules! check {
            ($($item:ident $data:literal $name:literal,)*) => {$(
                assert_eq!($item.read().await.unwrap(), $data);
                assert_eq!($item.save(&path).await.unwrap(), $data.len());
                assert_eq!(std::fs::read(&path).unwrap(), $data.as_bytes());
                assert_eq!(&*$item.to_file().await.unwrap().filename(), $name);
            )*};
        }
        check! {
            emoji "emoji" "5.png",
            item "sticker" "7.gif",
            sticker "sticker" "7.gif",
            sound "sound" "9",
            media "media" "media.png",
        }
        std::fs::remove_file(&path).unwrap();
    }
}
