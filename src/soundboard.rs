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
use crate::state::ConnectionState;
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
    pub(crate) user_id: Option<u64>,
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    pub(crate) user: Option<Arc<UserData>>,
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
    pub(crate) fn new(guild: &Guild, data: impl Into<Arc<SoundboardSoundData>>) -> Self {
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
    use super::*;

    #[test]
    fn sound_files_are_recognised() {
        assert_eq!(sound_to_base64_data(b"ID3").unwrap(), "data:audio/mpeg;base64,SUQz");
        assert!(sound_to_base64_data(b"\xff\xfb\x90").unwrap().starts_with("data:audio/mpeg;"));
        assert!(sound_to_base64_data(b"OggS").unwrap().starts_with("data:audio/ogg;"));
        let error = sound_to_base64_data(b"RIFF").unwrap_err();
        assert_eq!(error.to_string(), "Unsupported audio type given");
    }
}

/// The animation of an emoji that was sent in a voice channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct VoiceChannelEffectAnimation {
    /// The ID of the animation.
    pub id: u64,
    /// The type of the animation.
    pub type_: crate::VoiceChannelEffectAnimationType,
}

/// A sound that was played in a voice channel.
#[derive(Clone)]
pub struct VoiceChannelSoundEffect {
    base: BaseSoundboardSound,
}
impl std::ops::Deref for VoiceChannelSoundEffect {
    type Target = BaseSoundboardSound;
    fn deref(&self) -> &BaseSoundboardSound {
        &self.base
    }
}
handle!(@id VoiceChannelSoundEffect);

impl VoiceChannelSoundEffect {
    /// When the sound was created, or `None` for Discord's default sounds.
    pub fn created_at(&self) -> Option<crate::utils::DateTime> {
        (!self.is_default()).then(|| crate::utils::snowflake_time(self.base.id))
    }

    /// Whether it is one of Discord's default sounds, which have small IDs.
    pub fn is_default(&self) -> bool {
        self.base.id < crate::utils::DISCORD_EPOCH
    }
}
impl fmt::Debug for VoiceChannelSoundEffect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<VoiceChannelSoundEffect id={} volume={}>", self.base.id, self.base.volume)
    }
}

/// An emoji or a sound that someone sent in a voice channel. The payload of `on_voice_channel_effect`.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct VoiceChannelEffect {
    /// The channel it was sent in.
    pub channel: crate::VoiceChannel,
    /// Who sent it, if they are in the cache.
    pub user: Option<crate::Member>,
    /// The animation of the emoji.
    pub animation: Option<VoiceChannelEffectAnimation>,
    /// The emoji.
    pub emoji: Option<crate::PartialEmoji>,
    /// The sound.
    pub sound: Option<VoiceChannelSoundEffect>,
}

impl VoiceChannelEffect {
    /// Whether it is a sound and not an emoji.
    pub fn is_sound(&self) -> bool {
        self.sound.is_some()
    }

    /// `None` if the channel is not in the cache.
    pub(crate) fn from_event(guild: &Guild, raw: &str) -> serde_json::Result<Option<Self>> {
        #[derive(Deserialize)]
        struct Payload {
            #[serde(deserialize_with = "internal::id")]
            channel_id: u64,
            #[serde(deserialize_with = "internal::id")]
            user_id: u64,
            #[serde(default, deserialize_with = "internal::opt_id")]
            animation_id: Option<u64>,
            #[serde(default)]
            animation_type: Option<crate::VoiceChannelEffectAnimationType>,
            #[serde(default)]
            emoji: Option<crate::PartialEmoji>,
            #[serde(default, deserialize_with = "internal::opt_id")]
            sound_id: Option<u64>,
            #[serde(default, deserialize_with = "internal::nullable")]
            sound_volume: f64,
        }
        let p: Payload = serde_json::from_str(raw)?;
        let Some(crate::GuildChannel::Voice(channel)) = guild.get_channel(p.channel_id) else {
            return Ok(None);
        };
        let animation = p.animation_id.zip(p.animation_type);
        Ok(Some(Self {
            channel,
            user: guild.get_member(p.user_id),
            animation: animation.map(|(id, type_)| VoiceChannelEffectAnimation { id, type_ }),
            emoji: p.emoji.map(|emoji| emoji.with_state(&guild.state.client())),
            sound: p.sound_id.map(|id| VoiceChannelSoundEffect {
                base: BaseSoundboardSound::new(&guild.state, id, p.sound_volume),
            }),
        }))
    }
}
