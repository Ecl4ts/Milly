//! Stickers.

use std::fmt;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::value::RawValue;

use crate::abc::Snowflake;
use crate::asset::asset_mixin;
use crate::client::Client;
use crate::emoji::yes;
use crate::enums::{StickerFormatType, StickerType};
use crate::errors::{Error, Result};
use crate::file::File;
use crate::http::{Body, HTTPClient};
use crate::internal::{self, JsonMap};
use crate::state::State;
use crate::user::{User, UserData};
use crate::{Asset, Guild};

fn sticker_url(id: u64, format: StickerFormatType) -> String {
    match format {
        StickerFormatType::Gif => format!("https://media.discordapp.net/stickers/{id}.gif"),
        _ => format!("{}/stickers/{id}.{}", Asset::BASE, format.file_extension()),
    }
}

/// What all sticker types share: identity, the name and downloading.
macro_rules! sticker {
    ($name:ident => $data:ty) => {
        handle!($name => $data);
        asset_mixin!($name);
        impl $name {
            /// The address of the image.
            pub fn url(&self) -> String {
                sticker_url(self.id, self.format)
            }

            fn connection(&self) -> Result<&HTTPClient> {
                if self.format == StickerFormatType::Lottie {
                    return Err(Error::type_("Cannot read stickers of format \"lottie\"."));
                }
                Ok(&self.state.http)
            }
        }
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.name)
            }
        }
    };
}

/// What is stored about a [`StickerItem`], which dereferences to it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct StickerItemData {
    /// The sticker's unique ID.
    #[serde(deserialize_with = "internal::id")]
    pub id: u64,
    /// The name of the sticker.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub name: String,
    /// The format of the image.
    #[serde(rename = "format_type", default)]
    pub format: StickerFormatType,
}

/// A sticker in a message, with only what is needed to show it.
#[derive(Clone)]
pub struct StickerItem {
    pub(crate) state: State,
    pub(crate) data: StickerItemData,
}
sticker!(StickerItem => StickerItemData);

impl StickerItem {
    /// Fetches the full sticker.
    pub async fn fetch(&self) -> Result<AnySticker> {
        AnySticker::fetch(&self.state, self.id).await
    }
}

impl fmt::Debug for StickerItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<StickerItem id={} name={:?} format={}>", self.id, self.name, self.format)
    }
}

/// What every kind of sticker has in common.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct StickerData {
    /// The sticker's unique ID.
    #[serde(deserialize_with = "internal::id")]
    pub id: u64,
    /// The name of the sticker.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub name: String,
    /// The description of the sticker.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub description: String,
    /// The format of the image.
    #[serde(rename = "format_type", default)]
    pub format: StickerFormatType,
}

/// A sticker of a type that this version of the library does not know. Known types are
/// [`StandardSticker`] and [`GuildSticker`].
#[derive(Clone)]
pub struct Sticker {
    pub(crate) state: State,
    pub(crate) data: Arc<StickerData>,
}
sticker!(Sticker => StickerData);

impl fmt::Debug for Sticker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<Sticker id={} name={:?}>", self.id, self.name)
    }
}

/// What is stored about a [`StandardSticker`], which dereferences to it. It in turn dereferences to the
/// [`StickerData`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct StandardStickerData {
    sticker: StickerData,
    /// The position of the sticker in its pack.
    pub sort_value: i32,
    /// The ID of the pack the sticker belongs to.
    pub pack_id: u64,
    /// Words that describe the sticker.
    pub tags: Vec<String>,
}

impl std::ops::Deref for StandardStickerData {
    type Target = StickerData;
    fn deref(&self) -> &StickerData {
        &self.sticker
    }
}

impl<'de> Deserialize<'de> for StandardStickerData {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Extras {
            sort_value: Option<i32>,
            #[serde(deserialize_with = "internal::opt_id")]
            pack_id: Option<u64>,
            tags: Option<String>,
        }
        let (sticker, extras): (_, Extras) = parse_twice(d)?;
        let tags = extras.tags.map(|tags| tags.split(',').map(|tag| tag.trim().to_owned()).collect());
        Ok(Self {
            sticker,
            sort_value: extras.sort_value.unwrap_or(0),
            pack_id: extras.pack_id.unwrap_or(0),
            tags: tags.unwrap_or_default(),
        })
    }
}

/// Reads one JSON object in two ways.
fn parse_twice<'de, D, A, B>(d: D) -> Result<(A, B), D::Error>
where
    D: serde::Deserializer<'de>,
    A: serde::de::DeserializeOwned,
    B: serde::de::DeserializeOwned,
{
    let raw = <&'de RawValue>::deserialize(d)?;
    let read = || Ok((serde_json::from_str(raw.get())?, serde_json::from_str(raw.get())?));
    read().map_err(|e: serde_json::Error| serde::de::Error::custom(e))
}

/// A sticker from one of Discord's own packs.
#[derive(Clone)]
pub struct StandardSticker {
    state: State,
    data: Arc<StandardStickerData>,
}
sticker!(StandardSticker => StandardStickerData);

impl StandardSticker {
    /// The type, which is always [`StickerType::Standard`].
    pub fn type_(&self) -> StickerType {
        StickerType::Standard
    }

    /// Fetches the pack that the sticker belongs to.
    pub async fn pack(&self) -> Result<StickerPack> {
        StickerPack::fetch(&self.state, self.pack_id).await
    }
}

impl fmt::Debug for StandardSticker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<StandardSticker id={} name={:?} pack_id={}>", self.id, self.name, self.pack_id)
    }
}

/// What is stored about a [`GuildSticker`], which dereferences to it. It in turn dereferences to the
/// [`StickerData`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct GuildStickerData {
    sticker: StickerData,
    /// Whether the sticker can be used. It cannot if the guild lost the boosts for it.
    pub available: bool,
    /// The guild the sticker belongs to.
    pub guild_id: u64,
    /// The name of a Unicode emoji that stands for the sticker.
    pub emoji: String,
    pub(crate) user: Option<Arc<UserData>>,
}

impl std::ops::Deref for GuildStickerData {
    type Target = StickerData;
    fn deref(&self) -> &StickerData {
        &self.sticker
    }
}

impl<'de> Deserialize<'de> for GuildStickerData {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Extras {
            #[serde(default = "yes")]
            available: bool,
            #[serde(default, deserialize_with = "internal::bits")]
            guild_id: u64,
            #[serde(default, deserialize_with = "internal::nullable")]
            tags: String,
            #[serde(default, deserialize_with = "internal::lenient_opt")]
            user: Option<Arc<UserData>>,
        }
        let (sticker, extras): (_, Extras) = parse_twice(d)?;
        let Extras { available, guild_id, tags: emoji, user } = extras;
        Ok(Self { sticker, available, guild_id, emoji, user })
    }
}

/// A sticker that belongs to a guild.
#[derive(Clone)]
pub struct GuildSticker {
    pub(crate) state: State,
    pub(crate) data: Arc<GuildStickerData>,
}
sticker!(GuildSticker => GuildStickerData);

impl GuildSticker {
    pub(crate) fn cached(state: &State, id: u64) -> Option<Self> {
        let guilds = state.cache.guilds.read();
        let data = guilds.values().find_map(|guild| guild.store.read().stickers.get(&id).cloned())?;
        Some(Self { state: state.clone(), data })
    }

    pub(crate) fn new(state: &State, data: GuildStickerData) -> Self {
        Self { state: state.clone(), data: Arc::new(data) }
    }

    /// The type, which is always [`StickerType::Guild`].
    pub fn type_(&self) -> StickerType {
        StickerType::Guild
    }

    /// The guild the sticker belongs to, if it is in the cache.
    pub fn guild(&self) -> Option<Guild> {
        self.state.get_guild(self.guild_id)
    }

    /// The user who created the sticker. Only known for stickers from [`Guild::fetch_sticker`] and
    /// [`Guild::fetch_stickers`], and only with the `manage_expressions` permission.
    pub fn user(&self) -> Option<User> {
        self.data.user.as_ref().map(|user| User::new(&self.state, user.clone()))
    }

    /// Changes the sticker and returns the new version. Needs the `manage_expressions` permission.
    pub fn edit(&self) -> EditSticker {
        EditSticker::new(self.state.clone(), self.guild_id, self.id)
    }

    /// Deletes the sticker. Needs the `manage_expressions` permission.
    pub fn delete(&self) -> DeleteSticker {
        DeleteSticker::new(self.state.clone(), self.guild_id, self.id)
    }
}

impl fmt::Debug for GuildSticker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<GuildSticker name={:?} id={} guild_id={} user={:?}>",
            self.name,
            self.id,
            self.guild_id,
            self.user()
        )
    }
}

/// discord.py's `Union[StandardSticker, GuildSticker]`: a sticker that was fetched by its ID.
///
/// Dereferences to [`StickerData`], so `sticker.name` works without matching.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum AnySticker {
    /// A sticker from one of Discord's own packs.
    Standard(StandardSticker),
    /// A sticker that belongs to a guild.
    Guild(GuildSticker),
    /// A sticker of an unknown type.
    Other(Sticker),
}

impl std::ops::Deref for AnySticker {
    type Target = StickerData;
    fn deref(&self) -> &StickerData {
        match self {
            Self::Standard(sticker) => sticker,
            Self::Guild(sticker) => sticker,
            Self::Other(sticker) => sticker,
        }
    }
}
handle!(@id AnySticker);

impl AnySticker {
    async fn fetch(state: &State, id: u64) -> Result<Self> {
        #[derive(Deserialize)]
        struct Kind {
            #[serde(rename = "type", default)]
            kind: StickerType,
        }
        let raw: Box<RawValue> =
            state.http.request(route!(GET "/stickers/{sticker_id}", sticker_id = id)).await?;
        let text = raw.get();
        let kind: Kind = serde_json::from_str(text)?;
        let state = state.clone();
        Ok(match kind.kind {
            StickerType::Standard => {
                Self::Standard(StandardSticker { state, data: serde_json::from_str(text)? })
            }
            StickerType::Guild => Self::Guild(GuildSticker { state, data: serde_json::from_str(text)? }),
            StickerType::Other(_) => Self::Other(Sticker { state, data: serde_json::from_str(text)? }),
        })
    }
}

#[derive(Deserialize)]
struct StickerPackPayload {
    #[serde(deserialize_with = "internal::id")]
    id: u64,
    #[serde(default, deserialize_with = "internal::lenient")]
    stickers: Vec<Arc<StandardStickerData>>,
    #[serde(default, deserialize_with = "internal::nullable")]
    name: String,
    #[serde(default, deserialize_with = "internal::bits")]
    sku_id: u64,
    #[serde(default, deserialize_with = "internal::opt_id")]
    cover_sticker_id: Option<u64>,
    #[serde(default, deserialize_with = "internal::nullable")]
    description: String,
    #[serde(default, deserialize_with = "internal::opt_id")]
    banner_asset_id: Option<u64>,
}

/// A pack of Discord's own stickers.
#[derive(Clone)]
#[non_exhaustive]
pub struct StickerPack {
    /// The pack's unique ID.
    pub id: u64,
    /// The stickers in the pack.
    pub stickers: Vec<StandardSticker>,
    /// The name of the pack.
    pub name: String,
    /// The ID of the SKU of the pack.
    pub sku_id: u64,
    /// The ID of the sticker that is the icon of the pack, if it has one.
    pub cover_sticker_id: Option<u64>,
    /// The description of the pack.
    pub description: String,
    banner_asset_id: Option<u64>,
    http: HTTPClient,
}
handle!(@id StickerPack);

impl StickerPack {
    fn new(state: &State, data: StickerPackPayload) -> Self {
        let stickers = data.stickers.into_iter();
        Self {
            id: data.id,
            stickers: stickers.map(|data| StandardSticker { state: state.clone(), data }).collect(),
            name: data.name,
            sku_id: data.sku_id,
            cover_sticker_id: data.cover_sticker_id,
            description: data.description,
            banner_asset_id: data.banner_asset_id,
            http: state.http.clone(),
        }
    }

    async fn fetch(state: &State, id: u64) -> Result<Self> {
        let route = route!(GET "/sticker-packs/{sticker_pack_id}", sticker_pack_id = id);
        Ok(Self::new(state, state.http.request(route).await?))
    }

    /// The sticker that is the icon of the pack, if it has one.
    pub fn cover_sticker(&self) -> Option<&StandardSticker> {
        self.stickers.iter().find(|sticker| Some(sticker.id) == self.cover_sticker_id)
    }

    /// The banner of the pack.
    pub fn banner(&self) -> Option<Asset> {
        let id = self.banner_asset_id?;
        let path = format!("/app-assets/710982414301790216/store/{id}.png");
        Some(Asset::new(&self.http, path, id.to_string(), false))
    }
}

impl fmt::Display for StickerPack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}
impl fmt::Debug for StickerPack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<StickerPack id={} name={:?} description={:?}>", self.id, self.name, self.description)
    }
}

builder! {
    /// The request made by [`GuildSticker::edit`].
    pub struct EditSticker => GuildSticker {
        [state: State, guild_id: u64, sticker_id: u64],
        /// Renames the sticker.
        name: [into] String,
        /// Changes the description.
        description: [into] String,
        /// Changes the emoji that stands for the sticker, given by its name, such as `GRINNING_FACE`.
        /// discord.py also takes the emoji itself and looks up its name. Here it is sent as it is.
        emoji: [into] String,
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl EditSticker {
    async fn run(self) -> Result<GuildSticker> {
        let mut payload = JsonMap::new();
        payload.opt("name", &self.name).opt("description", &self.description).opt("tags", &self.emoji);
        let route = route!(PATCH "/guilds/{guild_id}/stickers/{sticker_id}",
            guild_id = self.guild_id, sticker_id = self.sticker_id);
        let data = self.state.http.request(route.body(payload).reason(self.reason)).await?;
        Ok(GuildSticker::new(&self.state, data))
    }
}

builder! {
    /// The request made by [`GuildSticker::delete`] and [`Guild::delete_sticker`].
    pub struct DeleteSticker => () {
        [state: State, guild_id: u64, sticker_id: u64],
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl DeleteSticker {
    async fn run(self) -> Result<()> {
        let route = route!(DELETE "/guilds/{guild_id}/stickers/{sticker_id}",
            guild_id = self.guild_id, sticker_id = self.sticker_id);
        self.state.http.execute(route.reason(self.reason)).await
    }
}

builder! {
    /// The request made by [`Guild::create_sticker`].
    pub struct CreateSticker => GuildSticker {
        [guild: Guild, name: String, emoji: String, file: File],
        /// Describes the sticker.
        description: [into] String,
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl CreateSticker {
    async fn run(self) -> Result<GuildSticker> {
        let guild = self.guild;
        let fields = vec![
            ("name", self.name),
            ("description", self.description.unwrap_or_default()),
            ("tags", self.emoji),
        ];
        let route = route!(POST "/guilds/{guild_id}/stickers", guild_id = guild.id);
        let request = route.body(Body::Form(fields, self.file)).reason(self.reason);
        let sticker = GuildSticker::new(&guild.state, guild.state.http.request(request).await?);
        if guild.state.options.read().intents.expressions {
            guild.store.write().stickers.insert(sticker.id, sticker.data.clone());
        }
        Ok(sticker)
    }
}

/// The stickers of a guild.
impl Guild {
    /// The stickers in the cache, oldest first. Needs the `expressions` intent.
    pub fn stickers(&self) -> Vec<GuildSticker> {
        let mut stickers: Vec<_> = self
            .store
            .read()
            .stickers
            .values()
            .map(|data| GuildSticker { state: self.state.clone(), data: data.clone() })
            .collect();
        stickers.sort_by_key(|sticker| sticker.id);
        stickers
    }

    /// Fetches all stickers of the guild from Discord.
    pub async fn fetch_stickers(&self) -> Result<Vec<GuildSticker>> {
        let route = route!(GET "/guilds/{guild_id}/stickers", guild_id = self.id);
        let data: Vec<GuildStickerData> = self.state.http.request(route).await?;
        Ok(data.into_iter().map(|data| GuildSticker::new(&self.state, data)).collect())
    }

    /// Fetches a sticker of the guild from Discord.
    pub async fn fetch_sticker(&self, sticker_id: u64) -> Result<GuildSticker> {
        let route = route!(GET "/guilds/{guild_id}/stickers/{sticker_id}", guild_id = self.id, sticker_id);
        Ok(GuildSticker::new(&self.state, self.state.http.request(route).await?))
    }

    /// Creates a sticker from a PNG, APNG, GIF or Lottie file. Needs the `create_expressions`
    /// permission.
    ///
    /// `emoji` is the name of a Unicode emoji that stands for the sticker.
    pub fn create_sticker(
        &self,
        name: impl Into<String>,
        emoji: impl Into<String>,
        file: File,
    ) -> CreateSticker {
        CreateSticker::new(self.clone(), name.into(), emoji.into(), file)
    }

    /// Deletes a sticker. Needs the `manage_expressions` permission.
    pub fn delete_sticker(&self, sticker: impl Snowflake) -> DeleteSticker {
        DeleteSticker::new(self.state.clone(), self.id, sticker.id())
    }
}

/// Stickers.
impl Client {
    /// The stickers of all guilds in the cache. Needs the `expressions` intent.
    pub fn stickers(&self) -> Vec<GuildSticker> {
        self.guilds().iter().flat_map(Guild::stickers).collect()
    }

    /// Looks up a guild sticker in the cache. Needs the `expressions` intent.
    pub fn get_sticker(&self, id: u64) -> Option<GuildSticker> {
        GuildSticker::cached(&self.state, id)
    }

    /// Fetches a sticker, whoever it belongs to.
    pub async fn fetch_sticker(&self, sticker_id: u64) -> Result<AnySticker> {
        AnySticker::fetch(&self.state, sticker_id).await
    }

    /// Fetches the packs of Discord's own stickers.
    pub async fn fetch_premium_sticker_packs(&self) -> Result<Vec<StickerPack>> {
        #[derive(Deserialize)]
        struct Packs {
            #[serde(deserialize_with = "internal::lenient")]
            sticker_packs: Vec<StickerPackPayload>,
        }
        let data: Packs = self.state.http.request(route!(GET "/sticker-packs")).await?;
        Ok(data.sticker_packs.into_iter().map(|pack| StickerPack::new(&self.state, pack)).collect())
    }

    /// Fetches one pack of Discord's own stickers.
    pub async fn fetch_premium_sticker_pack(&self, sticker_pack_id: u64) -> Result<StickerPack> {
        StickerPack::fetch(&self.state, sticker_pack_id).await
    }
}
