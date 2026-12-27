//! Soundboard sounds.

use std::fmt;
use std::ops::Deref;
use std::path::Path;
use std::sync::Arc;

use base64::Engine;
use bytes::Bytes;
use serde::Deserialize;

use crate::asset::{Asset, AssetToFile};
use crate::channel::VoiceChannel;
use crate::errors::{Error, Result};
use crate::internal::{self, JsonMap};
use crate::partial_emoji::PartialEmoji;
use crate::scheduled_event::event_guild;
use crate::state::{ConnectionState, State};
use crate::user::{User, UserData};
use crate::{Client, Guild};

/// Downloading a sound, for types with a `fn asset(&self) -> Asset`.
macro_rules! sound_file {
    ($name:ident) => {
        impl $name {
            /// The address of the sound.
            pub fn url(&self) -> String {
                self.asset().url().to_owned()
            }

            /// Downloads the sound.
            pub async fn read(&self) -> Result<Bytes> {
                self.asset().read().await
            }

            /// Downloads the sound to a file, and returns how many bytes it has.
            pub async fn save(&self, path: impl AsRef<Path>) -> Result<usize> {
                self.asset().save(path).await
            }

            /// Downloads the sound as a [`File`](crate::File) that can be sent.
            pub fn to_file(&self) -> AssetToFile {
                self.asset().to_file()
            }
        }
    };
}

/// What all soundboard sounds have in common.
#[derive(Clone)]
#[non_exhaustive]
pub struct BaseSoundboardSound {
    /// The sound's ID.
    pub id: u64,
    /// The volume, from 0 to 1.
    pub volume: f64,
    http: crate::http::HTTPClient,
}
handle!(@id BaseSoundboardSound);
sound_file!(BaseSoundboardSound);

impl BaseSoundboardSound {
    pub(crate) fn new(state: &ConnectionState, id: u64, volume: f64) -> Self {
        Self { id, volume, http: state.http.clone() }
    }

    fn asset(&self) -> Asset {
        Asset::new(&self.http, format!("/soundboard-sounds/{}", self.id), self.id.to_string(), false)
    }
}
impl fmt::Debug for BaseSoundboardSound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<BaseSoundboardSound id={} volume={}>", self.id, self.volume)
    }
}

/// A sound that Discord provides everywhere. Get them with [`Client::fetch_soundboard_default_sounds`].
#[derive(Clone)]
#[non_exhaustive]
pub struct SoundboardDefaultSound {
    base: BaseSoundboardSound,
    /// The name of the sound.
    pub name: String,
    /// The emoji of the sound.
    pub emoji: PartialEmoji,
}
impl Deref for SoundboardDefaultSound {
    type Target = BaseSoundboardSound;
    fn deref(&self) -> &BaseSoundboardSound {
        &self.base
    }
}
handle!(@id SoundboardDefaultSound);
impl fmt::Debug for SoundboardDefaultSound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<SoundboardDefaultSound id={} name={:?} volume={} emoji={:?}>",
            self.id, self.name, self.volume, self.emoji
        )
    }
}

fn full_volume() -> f64 {
    1.0
}

/// What is stored about a sound of a guild. Reach it through [`SoundboardSound`], which dereferences
/// to it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct SoundboardSoundData {
    /// The sound's unique ID.
    #[serde(rename = "sound_id", deserialize_with = "internal::id")]
    pub id: u64,
    /// The name of the sound.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub name: String,
    /// The volume, from 0 to 1.
    #[serde(default = "full_volume")]
    pub volume: f64,
    /// Whether the sound can be used. This can be false after the guild lost boosts.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub available: bool,
    #[serde(default, deserialize_with = "internal::opt_id")]
    emoji_id: Option<u64>,
    #[serde(default)]
    emoji_name: Option<String>,
    #[serde(default, deserialize_with = "internal::opt_id")]
    user_id: Option<u64>,
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    user: Option<Arc<UserData>>,
}

/// A sound that was uploaded to a [`Guild`].
///
/// Needs the `expressions` intent to be in the cache.
#[derive(Clone)]
pub struct SoundboardSound {
    /// The guild the sound belongs to.
    pub guild: Guild,
    /// The emoji of the sound, if it has one.
    pub emoji: Option<PartialEmoji>,
    data: Arc<SoundboardSoundData>,
}
handle!(SoundboardSound => SoundboardSoundData);
sound_file!(SoundboardSound);

impl SoundboardSound {
    fn new(guild: &Guild, data: impl Into<Arc<SoundboardSoundData>>) -> Self {
        let data = data.into();
        let emoji = (data.emoji_id.is_some() || data.emoji_name.is_some()).then(|| {
            let emoji = PartialEmoji::new(data.emoji_name.clone().unwrap_or_default());
            match data.emoji_id {
                Some(id) => emoji.id(id),
                None => emoji,
            }
        });
        Self { guild: guild.clone(), emoji, data }
    }

    fn asset(&self) -> Asset {
        BaseSoundboardSound::new(&self.guild.state, self.id, self.volume).asset()
    }

    /// The user who uploaded the sound, if known.
    pub fn user(&self) -> Option<User> {
        let state = &self.guild.state;
        match &self.data.user {
            Some(user) => Some(User::new(state, user.clone())),
            None => state.get_user(self.user_id?),
        }
    }

    /// Edits the sound, and returns the new version.
    ///
    /// Needs the `manage_expressions` permission, or `create_expressions` if the bot uploaded the sound.
    pub fn edit(&self) -> EditSoundboardSound {
        EditSoundboardSound::new(self.clone())
    }

    /// Deletes the sound.
    ///
    /// Needs the `manage_expressions` permission, or `create_expressions` if the bot uploaded the sound.
    pub fn delete(&self) -> DeleteSoundboardSound {
        DeleteSoundboardSound::new(self.clone())
    }

    // What the gateway events do. Each returns what to dispatch, or `None` to discard the event.

    /// GUILD_SOUNDBOARD_SOUND_CREATE.
    pub(crate) fn gateway_create(state: &State, raw: &str) -> serde_json::Result<Option<Self>> {
        let Some(guild) = event_guild(state, "GUILD_SOUNDBOARD_SOUND_CREATE", raw)? else { return Ok(None) };
        let data: Arc<SoundboardSoundData> = Arc::new(serde_json::from_str(raw)?);
        guild.store.write().soundboard_sounds.insert(data.id, data.clone());
        Ok(Some(Self::new(&guild, data)))
    }

    /// Replaces a sound in the cache. Returns the sound before and after.
    fn update(guild: &Guild, event: &str, mut data: SoundboardSoundData) -> Option<(Self, Self)> {
        let mut store = guild.store.write();
        let Some(slot) = store.soundboard_sounds.get_mut(&data.id) else {
            log::warn!("{event} referencing unknown sound ID: {}. Discarding.", data.id);
            return None;
        };
        // The uploader never changes, and is not always part of the update.
        data.user = data.user.or_else(|| slot.user.clone());
        data.user_id = data.user_id.or(slot.user_id);
        let data = Arc::new(data);
        let old = std::mem::replace(slot, data.clone());
        drop(store);
        Some((Self::new(guild, old), Self::new(guild, data)))
    }

    /// GUILD_SOUNDBOARD_SOUND_UPDATE. Returns the sound before and after.
    pub(crate) fn gateway_update(state: &State, raw: &str) -> serde_json::Result<Option<(Self, Self)>> {
        const EVENT: &str = "GUILD_SOUNDBOARD_SOUND_UPDATE";
        let Some(guild) = event_guild(state, EVENT, raw)? else { return Ok(None) };
        Ok(Self::update(&guild, EVENT, serde_json::from_str(raw)?))
    }

    /// GUILD_SOUNDBOARD_SOUND_DELETE.
    pub(crate) fn gateway_delete(state: &State, raw: &str) -> serde_json::Result<Option<Self>> {
        #[derive(Deserialize)]
        struct Payload {
            #[serde(deserialize_with = "internal::id")]
            sound_id: u64,
        }
        let Some(guild) = event_guild(state, "GUILD_SOUNDBOARD_SOUND_DELETE", raw)? else { return Ok(None) };
        let Payload { sound_id } = serde_json::from_str(raw)?;
        let old = guild.store.write().soundboard_sounds.remove(&sound_id);
        if old.is_none() {
            log::warn!("GUILD_SOUNDBOARD_SOUND_DELETE referencing unknown sound ID: {sound_id}. Discarding.");
        }
        Ok(old.map(|old| Self::new(&guild, old)))
    }

    /// GUILD_SOUNDBOARD_SOUNDS_UPDATE. Returns each changed sound before and after; dispatch a sound
    /// update for each.
    pub(crate) fn gateway_bulk_update(state: &State, raw: &str) -> serde_json::Result<Vec<(Self, Self)>> {
        #[derive(Deserialize)]
        struct Payload {
            #[serde(default, deserialize_with = "internal::lenient")]
            soundboard_sounds: Vec<SoundboardSoundData>,
        }
        const EVENT: &str = "GUILD_SOUNDBOARD_SOUNDS_UPDATE";
        let Some(guild) = event_guild(state, EVENT, raw)? else { return Ok(Vec::new()) };
        let Payload { soundboard_sounds } = serde_json::from_str(raw)?;
        Ok(soundboard_sounds.into_iter().filter_map(|data| Self::update(&guild, EVENT, data)).collect())
    }
}

impl fmt::Debug for SoundboardSound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<SoundboardSound id={} name={:?} volume={} emoji={:?} user={:?}>",
            self.id,
            self.name,
            self.volume,
            self.emoji,
            self.user()
        )
    }
}

/// The `data:` URL of a sound file.
fn sound_to_base64_data(data: &[u8]) -> Result<String> {
    let mime = if data.starts_with(b"ID3") || data.starts_with(b"\xff\xfb") {
        "audio/mpeg"
    } else if data.starts_with(b"OggS") {
        "audio/ogg"
    } else {
        return Err(Error::value("Unsupported audio type given"));
    };
    Ok(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(data)))
}

fn put_emoji(body: &mut JsonMap, emoji: PartialEmoji) {
    match emoji.id {
        Some(id) => body.put("emoji_id", id.to_string()),
        None => body.put("emoji_name", emoji.name),
    };
}

builder! {
    /// The request made by [`Guild::create_soundboard_sound`].
    pub struct CreateSoundboardSound => SoundboardSound {
        [guild: Guild, name: String, sound: Vec<u8>]
        /// The volume, from 0 to 1. 1 by default.
        volume: [set] f64,
        /// The emoji of the sound.
        emoji: [into] PartialEmoji,
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl CreateSoundboardSound {
    async fn run(self) -> Result<SoundboardSound> {
        let mut body = JsonMap::new();
        body.put("name", self.name)
            .put("sound", sound_to_base64_data(&self.sound)?)
            .put("volume", self.volume.unwrap_or(1.0));
        if let Some(emoji) = self.emoji {
            put_emoji(&mut body, emoji);
        }
        let route = route!(POST "/guilds/{guild_id}/soundboard-sounds", guild_id = self.guild.id);
        let request = route.body(body).reason(self.reason);
        let data: SoundboardSoundData = self.guild.state.http.request(request).await?;
        Ok(SoundboardSound::new(&self.guild, data))
    }
}

builder! {
    /// The request made by [`SoundboardSound::edit`].
    pub struct EditSoundboardSound => SoundboardSound {
        [sound: SoundboardSound]
        /// The new name, from 2 to 32 characters.
        name: [into] String,
        /// The new volume, from 0 to 1. `None` resets it.
        volume: [nullable] f64,
        /// The new emoji. `None` removes it.
        emoji: [nullable] PartialEmoji,
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl EditSoundboardSound {
    async fn run(self) -> Result<SoundboardSound> {
        let mut body = JsonMap::new();
        body.opt("name", &self.name).opt("volume", &self.volume);
        match self.emoji {
            Some(Some(emoji)) => put_emoji(&mut body, emoji),
            Some(None) => {
                body.put("emoji_id", ()).put("emoji_name", ());
            }
            None => {}
        }
        let guild = &self.sound.guild;
        let route = route!(PATCH "/guilds/{guild_id}/soundboard-sounds/{sound_id}",
            guild_id = guild.id, sound_id = self.sound.id);
        let request = route.body(body).reason(self.reason);
        let data: SoundboardSoundData = guild.state.http.request(request).await?;
        Ok(SoundboardSound::new(guild, data))
    }
}

builder! {
    /// The request made by [`SoundboardSound::delete`].
    pub struct DeleteSoundboardSound => () {
        [sound: SoundboardSound]
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl DeleteSoundboardSound {
    async fn run(self) -> Result<()> {
        let guild = &self.sound.guild;
        let route = route!(DELETE "/guilds/{guild_id}/soundboard-sounds/{sound_id}",
            guild_id = guild.id, sound_id = self.sound.id);
        guild.state.http.execute(route.reason(self.reason)).await
    }
}

impl Guild {
    /// The soundboard sounds in the cache, oldest first. Needs the `expressions` intent.
    pub fn soundboard_sounds(&self) -> Vec<SoundboardSound> {
        let store = self.store.read();
        let mut sounds: Vec<_> =
            store.soundboard_sounds.values().map(|data| SoundboardSound::new(self, data.clone())).collect();
        sounds.sort_by_key(|sound| sound.id);
        sounds
    }

    /// Looks up a soundboard sound in the cache.
    pub fn get_soundboard_sound(&self, sound_id: u64) -> Option<SoundboardSound> {
        let store = self.store.read();
        store.soundboard_sounds.get(&sound_id).map(|data| SoundboardSound::new(self, data.clone()))
    }

    /// Fetches one soundboard sound. Its uploader is only known if the bot has the
    /// `create_expressions` or `manage_expressions` permission.
    pub async fn fetch_soundboard_sound(&self, sound_id: u64) -> Result<SoundboardSound> {
        let route =
            route!(GET "/guilds/{guild_id}/soundboard-sounds/{sound_id}", guild_id = self.id, sound_id);
        Ok(SoundboardSound::new(self, self.state.http.request::<SoundboardSoundData>(route).await?))
    }

    /// Fetches all soundboard sounds of the guild. Their uploaders are only known if the bot has the
    /// `create_expressions` or `manage_expressions` permission.
    pub async fn fetch_soundboard_sounds(&self) -> Result<Vec<SoundboardSound>> {
        #[derive(Deserialize)]
        struct Sounds {
            #[serde(deserialize_with = "internal::lenient")]
            items: Vec<SoundboardSoundData>,
        }
        let route = route!(GET "/guilds/{guild_id}/soundboard-sounds", guild_id = self.id);
        let sounds: Sounds = self.state.http.request(route).await?;
        Ok(sounds.items.into_iter().map(|data| SoundboardSound::new(self, data)).collect())
    }

    /// Uploads a sound: the content of an MP3 or Ogg file of at most 5.2 seconds. The name must have 2
    /// to 32 characters.
    ///
    /// Needs the `create_expressions` permission.
    ///
    /// ```no_run
    /// # async fn f(guild: discord::Guild) -> discord::Result<()> {
    /// let airhorn = std::fs::read("airhorn.mp3")?;
    /// let sound = guild.create_soundboard_sound("airhorn", airhorn).volume(0.5).emoji("📯").await?;
    /// # Ok(()) }
    /// ```
    pub fn create_soundboard_sound(
        &self,
        name: impl Into<String>,
        sound: impl Into<Vec<u8>>,
    ) -> CreateSoundboardSound {
        CreateSoundboardSound::new(self.clone(), name.into(), sound.into())
    }
}

impl Client {
    /// The soundboard sounds of all guilds in the cache.
    pub fn soundboard_sounds(&self) -> Vec<SoundboardSound> {
        self.guilds().iter().flat_map(Guild::soundboard_sounds).collect()
    }

    /// Looks up a soundboard sound in the cache.
    pub fn get_soundboard_sound(&self, id: u64) -> Option<SoundboardSound> {
        self.guilds().iter().find_map(|guild| guild.get_soundboard_sound(id))
    }

    /// Fetches the sounds that Discord provides everywhere.
    pub async fn fetch_soundboard_default_sounds(&self) -> Result<Vec<SoundboardDefaultSound>> {
        let sounds: Vec<SoundboardSoundData> =
            self.state.http.request(route!(GET "/soundboard-default-sounds")).await?;
        let build = |data: SoundboardSoundData| SoundboardDefaultSound {
            base: BaseSoundboardSound::new(&self.state, data.id, data.volume),
            name: data.name,
            emoji: PartialEmoji::new(data.emoji_name.unwrap_or_default()),
        };
        Ok(sounds.into_iter().map(build).collect())
    }
}

/// What [`VoiceChannel::send_sound`] accepts: a [`SoundboardSound`] or a [`SoundboardDefaultSound`].
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct SoundToSend {
    id: u64,
    guild_id: Option<u64>,
}
impl From<&SoundboardSound> for SoundToSend {
    fn from(sound: &SoundboardSound) -> Self {
        Self { id: sound.id, guild_id: Some(sound.guild.id) }
    }
}
impl From<SoundboardSound> for SoundToSend {
    fn from(sound: SoundboardSound) -> Self {
        Self::from(&sound)
    }
}
impl From<&SoundboardDefaultSound> for SoundToSend {
    fn from(sound: &SoundboardDefaultSound) -> Self {
        Self { id: sound.id, guild_id: None }
    }
}
impl From<SoundboardDefaultSound> for SoundToSend {
    fn from(sound: SoundboardDefaultSound) -> Self {
        Self::from(&sound)
    }
}

impl VoiceChannel {
    /// Plays a [`SoundboardSound`] or a [`SoundboardDefaultSound`] in the channel. The bot must be
    /// connected to it.
    ///
    /// Needs the `speak` and `use_soundboard` permissions, and `use_external_sounds` for sounds from
    /// other guilds.
    pub async fn send_sound(&self, sound: impl Into<SoundToSend>) -> Result<()> {
        let sound = sound.into();
        let source = sound.guild_id.filter(|id| *id != self.guild.id);
        let mut body = JsonMap::new();
        body.put("sound_id", sound.id.to_string()).opt("source_guild_id", &source.map(|id| id.to_string()));
        let route = route!(POST "/channels/{channel_id}/send-soundboard-sound", channel_id = self.id);
        self.guild.state.http.execute(route.body(body)).await
    }
}

#[cfg(test)]
mod tests {
    use discord_mock::data;
    use serde_json::json;

    use super::*;
    use crate::scheduled_event::tests::state_with_guild;

    #[test]
    fn gateway_events_keep_the_cache_current() {
        let state = state_with_guild();
        let guild = state.get_guild(data::GUILD_ID).unwrap();
        let sound = |id: u64, name: &str| {
            json!({
                "name": name, "sound_id": id.to_string(), "volume": 0.5, "emoji_id": null, "emoji_name": "🎵",
                "guild_id": data::GUILD_ID.to_string(), "available": true,
            })
        };
        let mut first = sound(1, "a");
        first["user"] = data::user(7, "bob");
        let created = SoundboardSound::gateway_create(&state, &first.to_string()).unwrap().unwrap();
        assert_eq!(created.user().unwrap().name, "bob");
        SoundboardSound::gateway_create(&state, &sound(2, "x").to_string()).unwrap();

        let update = sound(1, "b").to_string();
        let (before, after) = SoundboardSound::gateway_update(&state, &update).unwrap().unwrap();
        assert_eq!((before.name.as_str(), after.name.as_str()), ("a", "b"));
        assert_eq!(after.user().unwrap().name, "bob", "the uploader is kept");
        assert!(SoundboardSound::gateway_update(&state, &sound(3, "b").to_string()).unwrap().is_none());

        let bulk = json!({
            "guild_id": data::GUILD_ID.to_string(), "soundboard_sounds": [sound(1, "c"), sound(3, "?"), sound(2, "y")],
        });
        let changed = SoundboardSound::gateway_bulk_update(&state, &bulk.to_string()).unwrap();
        let names: Vec<_> = changed.iter().map(|(old, new)| (old.name.as_str(), new.name.as_str())).collect();
        assert_eq!(names, [("b", "c"), ("x", "y")]);

        let gone = json!({ "guild_id": data::GUILD_ID.to_string(), "sound_id": "1" }).to_string();
        assert_eq!(SoundboardSound::gateway_delete(&state, &gone).unwrap().unwrap().name, "c");
        assert!(SoundboardSound::gateway_delete(&state, &gone).unwrap().is_none());
        assert_eq!(guild.soundboard_sounds().len(), 1);
    }

    #[test]
    fn sound_files_are_recognised() {
        assert_eq!(sound_to_base64_data(b"ID3").unwrap(), "data:audio/mpeg;base64,SUQz");
        assert!(sound_to_base64_data(b"\xff\xfb\x90").unwrap().starts_with("data:audio/mpeg;"));
        assert!(sound_to_base64_data(b"OggS").unwrap().starts_with("data:audio/ogg;"));
        let error = sound_to_base64_data(b"RIFF").unwrap_err();
        assert_eq!(error.to_string(), "Unsupported audio type given");
    }
}
