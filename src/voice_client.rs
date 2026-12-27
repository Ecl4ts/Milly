//! Voice clients: being in a voice channel and playing audio there.

use std::any::Any;
use std::collections::HashMap;
use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Deserialize;
use tokio::sync::mpsc;

use crate::abc::GuildChannel as _;
use crate::client::Client;
use crate::enums::SpeakingState;
use crate::errors::{Error, Result};
use crate::events::guarded;
use crate::internal::{self, BoxFuture};
use crate::opus::{Application, Bandwidth, Encoder, SignalType};
use crate::player::{After, AudioPlayer, AudioSource, Source};
use crate::state::ConnectionState;
use crate::utils::IntoNullableId;
use crate::voice_state::Connection;
use crate::{ClientUser, Guild, StageChannel, VocalGuildChannel, VoiceChannel, VoiceState};

/// Where to connect for voice, as sent by Discord. Only of interest for a custom [`VoiceProtocol`].
#[derive(Clone, Deserialize)]
#[non_exhaustive]
pub struct VoiceServerUpdate {
    /// The token of the voice connection.
    pub token: String,
    /// The server the voice connection is for.
    #[serde(deserialize_with = "internal::id")]
    pub guild_id: u64,
    /// The host of the voice server. `None` while Discord looks for a new one.
    #[serde(default)]
    pub endpoint: Option<String>,
}

impl fmt::Debug for VoiceServerUpdate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VoiceServerUpdate")
            .field("guild_id", &self.guild_id)
            .field("endpoint", &self.endpoint)
            .finish_non_exhaustive()
    }
}

/// What a voice implementation has to do. [`VoiceClient`] is the one that comes with the library.
///
/// Implement it to use something else for the voice connection, such as Lavalink, and pass the type to
/// [`ConnectVoice::cls`]. The value is a handle that is cloned freely, so keep the state in an `Arc`.
pub trait VoiceProtocol: Clone + Send + Sync + 'static {
    /// Makes the voice client for a channel, without connecting yet.
    fn new(client: Client, channel: VocalGuildChannel) -> Self;

    /// The client that the voice client belongs to.
    fn client(&self) -> Client;

    /// The channel that the voice client is for.
    fn channel(&self) -> VocalGuildChannel;

    /// Called when the bot's own voice state changes. Updates arrive one at a time and in order.
    fn on_voice_state_update(&self, data: VoiceState) -> impl Future<Output = Result<()>> + Send;

    /// Called when Discord says which voice server to use.
    fn on_voice_server_update(&self, data: VoiceServerUpdate) -> impl Future<Output = Result<()>> + Send;

    /// Called by [`Connectable::connect`]. It has to ask Discord to join the channel, with
    /// [`Guild::change_voice_state`], and to wait until the connection stands.
    ///
    /// Return [`Error::TimeoutError`] if it takes longer than `timeout`; then
    /// [`disconnect`](Self::disconnect) is called.
    fn connect(
        &self,
        timeout: Duration,
        reconnect: bool,
        self_deaf: bool,
        self_mute: bool,
    ) -> impl Future<Output = Result<()>> + Send;

    /// Ends the connection. It has to call [`cleanup`](Self::cleanup) when done.
    fn disconnect(&self, force: bool) -> impl Future<Output = Result<()>> + Send;

    /// Makes the library forget the voice client, so that the bot can connect to voice in the server again.
    fn cleanup(&self) {
        self.client().state.remove_voice_client(self.channel().guild().id);
    }
}

/// [`VoiceProtocol`] for a type that is not known.
trait AnyProtocol: Any + Send + Sync {
    fn update(&self, update: Update) -> BoxFuture<'_, Result<()>>;
    fn end(&self) -> BoxFuture<'_, Result<()>>;
}

impl<T: VoiceProtocol> AnyProtocol for T {
    fn update(&self, update: Update) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            match update {
                Update::State(data) => self.on_voice_state_update(data).await,
                Update::Server(data) => self.on_voice_server_update(data).await,
            }
        })
    }

    fn end(&self) -> BoxFuture<'_, Result<()>> {
        Box::pin(self.disconnect(true))
    }
}

pub(crate) enum Update {
    State(VoiceState),
    Server(VoiceServerUpdate),
}

/// The voice client of a server.
pub(crate) struct Registered {
    protocol: Arc<dyn AnyProtocol>,
    updates: mpsc::Sender<Update>,
}

/// The voice clients of a [`Client`], by server ID.
pub(crate) type VoiceClients = internal::Mutex<HashMap<u64, Registered>>;

impl ConnectionState {
    fn add_voice_client<T: VoiceProtocol>(&self, guild_id: u64, voice: T) -> Result<()> {
        let mut clients = self.voice_clients.lock();
        if clients.contains_key(&guild_id) {
            return Err(Error::client("Already connected to a voice channel."));
        }
        let (updates, mut received) = mpsc::channel(32);
        let protocol: Arc<dyn AnyProtocol> = Arc::new(voice);
        clients.insert(guild_id, Registered { protocol: protocol.clone(), updates });
        // Ends when the voice client is removed, which drops the sender.
        tokio::spawn(async move {
            while let Some(update) = received.recv().await {
                if let Err(error) = guarded(protocol.update(update)).await {
                    log::error!("Ignoring exception in a voice client's update handler: {error:?}");
                }
            }
        });
        Ok(())
    }

    pub(crate) fn has_voice_client(&self, guild_id: u64) -> bool {
        self.voice_clients.lock().contains_key(&guild_id)
    }

    pub(crate) fn remove_voice_client(&self, guild_id: u64) {
        // Dropped after the lock is released, because dropping it may run the user's code.
        let removed = self.voice_clients.lock().remove(&guild_id);
        drop(removed);
    }

    fn voice_client<T: VoiceProtocol>(&self, guild_id: u64) -> Option<T> {
        let clients = self.voice_clients.lock();
        let protocol: &dyn Any = &*clients.get(&guild_id)?.protocol;
        protocol.downcast_ref::<T>().cloned()
    }

    pub(crate) fn update_voice_client(&self, guild_id: u64, update: Update) {
        if let Some(client) = self.voice_clients.lock().get(&guild_id)
            && client.updates.try_send(update).is_err()
        {
            log::warn!("The voice client of guild {guild_id} is too slow. Discarding a voice update.");
        }
    }

    pub(crate) async fn disconnect_voice_clients(&self) {
        let clients: Vec<_> = self.voice_clients.lock().values().map(|c| c.protocol.clone()).collect();
        let ends = clients.iter().map(|client| async move {
            if let Err(error) = guarded(client.end()).await {
                log::debug!("Ignoring exception disconnecting a voice client: {error:?}");
            }
        });
        futures_util::future::join_all(ends).await;
    }
}

impl Client {
    /// The bot's voice connections, one for each server where it is in a voice channel.
    ///
    /// Voice clients of a custom [`VoiceProtocol`] are not included; use [`Guild::voice_protocol`].
    pub fn voice_clients(&self) -> Vec<VoiceClient> {
        let clients = self.state.voice_clients.lock();
        let protocols = clients.values().map(|client| &*client.protocol as &dyn Any);
        protocols.filter_map(|protocol| protocol.downcast_ref::<VoiceClient>().cloned()).collect()
    }
}

impl Guild {
    /// The bot's voice connection in this server, if it is in a voice channel.
    pub fn voice_client(&self) -> Option<VoiceClient> {
        self.voice_protocol()
    }

    /// Like [`voice_client`](Self::voice_client), for a custom [`VoiceProtocol`]. `None` if the bot is not
    /// connected or uses another type.
    pub fn voice_protocol<T: VoiceProtocol>(&self) -> Option<T> {
        self.state.voice_client(self.id)
    }
}

/// A channel that the bot can join to play audio.
pub trait Connectable: Clone + Into<VocalGuildChannel> {
    /// Joins the channel and returns the [`VoiceClient`]. This needs the `voice_states` intent.
    ///
    /// ```no_run
    /// use discord::abc::Connectable as _;
    /// use discord::{FFmpegPCMAudio, Result, VoiceChannel};
    ///
    /// async fn play(channel: VoiceChannel) -> Result<()> {
    ///     let voice = channel.connect().self_deaf(true).await?;
    ///     voice.play(FFmpegPCMAudio::new("song.mp3")).await
    /// }
    /// ```
    ///
    /// # Errors
    ///
    /// [`Error::TimeoutError`] if it took too long, [`Error::ClientException`] if the bot is already
    /// connected to voice in the server.
    fn connect(&self) -> ConnectVoice {
        ConnectVoice {
            channel: self.clone().into(),
            timeout: Duration::from_secs(30),
            reconnect: true,
            self_deaf: false,
            self_mute: false,
            cls: PhantomData,
        }
    }
}

impl Connectable for VoiceChannel {}
impl Connectable for StageChannel {}
impl Connectable for VocalGuildChannel {}

/// The request made by [`Connectable::connect`].
#[must_use = "a request does nothing until it is awaited"]
pub struct ConnectVoice<T = VoiceClient> {
    channel: VocalGuildChannel,
    timeout: Duration,
    reconnect: bool,
    self_deaf: bool,
    self_mute: bool,
    cls: PhantomData<fn() -> T>,
}

impl<T> ConnectVoice<T> {
    /// How long connecting may take. 30 seconds by default.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Whether to connect again when the connection is lost. On by default.
    pub fn reconnect(mut self, reconnect: bool) -> Self {
        self.reconnect = reconnect;
        self
    }

    /// Whether the bot should be self-deafened. Off by default.
    pub fn self_deaf(mut self, self_deaf: bool) -> Self {
        self.self_deaf = self_deaf;
        self
    }

    /// Whether the bot should be self-muted. Off by default.
    pub fn self_mute(mut self, self_mute: bool) -> Self {
        self.self_mute = self_mute;
        self
    }

    /// The type to connect with instead of [`VoiceClient`]: `channel.connect().cls::<Lavalink>()`.
    pub fn cls<U: VoiceProtocol>(self) -> ConnectVoice<U> {
        ConnectVoice {
            channel: self.channel,
            timeout: self.timeout,
            reconnect: self.reconnect,
            self_deaf: self.self_deaf,
            self_mute: self.self_mute,
            cls: PhantomData,
        }
    }
}

impl<T> fmt::Debug for ConnectVoice<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConnectVoice").field("channel", &self.channel.id).finish_non_exhaustive()
    }
}

impl<T: VoiceProtocol> IntoFuture for ConnectVoice<T> {
    type Output = Result<T>;
    type IntoFuture = BoxFuture<'static, Result<T>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let guild = self.channel.guild();
            let (guild_id, state) = (guild.id, guild.state.clone());
            let voice = T::new(state.client(), self.channel);
            // Before connecting, because the answers to it go to the registered voice client.
            state.add_voice_client(guild_id, voice.clone())?;
            let connected = voice.connect(self.timeout, self.reconnect, self.self_deaf, self.self_mute).await;
            if let Err(Error::TimeoutError) = connected {
                // The timeout is the error to report.
                let _ = voice.disconnect(true).await;
            }
            connected.map(|()| voice)
        })
    }
}

/// The bot's connection to a voice channel. [`Connectable::connect`] returns one, and
/// [`Guild::voice_client`] finds it again.
///
/// The connection is encrypted end to end (DAVE) when everyone in the channel supports it. If it is lost,
/// it is made again in the background and playing goes on. Receiving audio is not supported.
#[derive(Clone)]
pub struct VoiceClient {
    connection: Arc<Connection>,
}

impl fmt::Debug for VoiceClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VoiceClient")
            .field("channel", &self.channel().id)
            .field("connected", &self.is_connected())
            .finish_non_exhaustive()
    }
}

impl VoiceProtocol for VoiceClient {
    fn new(client: Client, channel: VocalGuildChannel) -> Self {
        Self { connection: Connection::new(client, channel) }
    }

    fn client(&self) -> Client {
        self.connection.client.clone()
    }

    fn channel(&self) -> VocalGuildChannel {
        VoiceClient::channel(self)
    }

    async fn on_voice_state_update(&self, data: VoiceState) -> Result<()> {
        self.connection.voice_state_update(&data).await;
        Ok(())
    }

    async fn on_voice_server_update(&self, data: VoiceServerUpdate) -> Result<()> {
        self.connection.voice_server_update(data).await;
        Ok(())
    }

    async fn connect(
        &self,
        timeout: Duration,
        reconnect: bool,
        self_deaf: bool,
        self_mute: bool,
    ) -> Result<()> {
        self.connection.connect(timeout, reconnect, self_deaf, self_mute).await
    }

    async fn disconnect(&self, force: bool) -> Result<()> {
        self.connection.leave(force).await;
        Ok(())
    }
}

impl VoiceClient {
    /// The client that the voice client belongs to.
    pub fn client(&self) -> Client {
        self.connection.client.clone()
    }

    /// The channel that the bot is in. It changes when the bot is moved.
    pub fn channel(&self) -> VocalGuildChannel {
        self.connection.info.lock().channel.clone()
    }

    /// The server that the bot is connected in.
    pub fn guild(&self) -> Guild {
        self.channel().guild().clone()
    }

    /// The bot's user.
    pub fn user(&self) -> ClientUser {
        self.connection.client.user()
    }

    /// The ID of the voice session, once Discord sent it.
    pub fn session_id(&self) -> Option<String> {
        self.connection.info.lock().session_id.clone()
    }

    /// The token of the voice connection, once Discord sent it. Keep it secret.
    pub fn token(&self) -> Option<String> {
        self.connection.info.lock().token.clone()
    }

    /// The host of the voice server, once Discord sent it.
    pub fn endpoint(&self) -> Option<String> {
        self.connection.info.lock().endpoint.clone()
    }

    /// The number that marks the bot's audio packets.
    pub fn ssrc(&self) -> u32 {
        self.connection.media.lock().ssrc
    }

    /// The name of the encryption between the bot and the voice server, once it was chosen.
    pub fn mode(&self) -> Option<String> {
        self.connection.media.lock().mode.clone()
    }

    /// The key of the encryption between the bot and the voice server. Empty until it was received.
    pub fn secret_key(&self) -> Vec<u8> {
        self.connection.media.lock().secret_key.clone()
    }

    /// How long connecting may take.
    pub fn timeout(&self) -> Duration {
        self.connection.info.lock().timeout
    }

    /// The code that people in the channel can compare to make sure that the call is encrypted end to end.
    /// `None` if it is not.
    pub fn voice_privacy_code(&self) -> Option<String> {
        self.connection.media.lock().dave.as_ref()?.voice_privacy_code().map(str::to_owned)
    }

    /// The time between the last heartbeat to the voice server and its answer, in seconds. Infinite if
    /// there was none yet.
    pub fn latency(&self) -> f64 {
        self.connection.info.lock().socket.as_ref().map_or(f64::INFINITY, |socket| socket.latency())
    }

    /// The average of the last 20 [latencies](Self::latency), in seconds.
    pub fn average_latency(&self) -> f64 {
        self.connection.info.lock().socket.as_ref().map_or(f64::INFINITY, |socket| socket.average_latency())
    }

    /// Whether the connection stands. It does not while the bot is being moved or reconnects.
    pub fn is_connected(&self) -> bool {
        self.connection.is_connected()
    }

    /// Waits until the connection stands, for at most `timeout`, and returns whether it does.
    pub async fn wait_until_connected(&self, timeout: Duration) -> bool {
        self.connection.wait_connected(timeout).await.is_ok()
    }

    /// Stops playing and leaves the voice channel.
    ///
    /// ```no_run
    /// # async fn example(voice: discord::VoiceClient) -> discord::Result<()> {
    /// voice.disconnect().await
    /// # }
    /// ```
    pub fn disconnect(&self) -> DisconnectVoice {
        DisconnectVoice::new(self.clone())
    }

    /// Moves the bot to another voice channel of the server, given as a channel or an ID. `None` leaves
    /// the voice channel.
    pub fn move_to(&self, channel: impl IntoNullableId<VocalGuildChannel>) -> MoveVoice {
        MoveVoice::new(self.clone(), channel.into_nullable_id())
    }

    /// Plays audio. Awaiting it starts playing and does not wait for the end; use
    /// [`after`](Play::after) to know about that.
    ///
    /// Audio that is not Opus is encoded with the settings given to the request.
    ///
    /// # Errors
    ///
    /// [`Error::ClientException`] if the bot is not connected or already playing, [`Error::ValueError`]
    /// for a setting out of range, and whatever starting the source gives.
    pub fn play(&self, source: impl AudioSource) -> Play {
        Play::new(self.clone(), Source::new(source), None)
    }

    fn player(&self) -> Option<Arc<AudioPlayer>> {
        self.connection.player.lock().clone()
    }

    /// Whether audio is playing. Paused audio is not.
    pub fn is_playing(&self) -> bool {
        self.player().is_some_and(|player| player.is_playing())
    }

    /// Whether the audio is paused.
    pub fn is_paused(&self) -> bool {
        self.player().is_some_and(|player| player.is_paused())
    }

    /// Stops the audio. It can't be resumed.
    pub fn stop(&self) {
        self.connection.stop();
    }

    /// Pauses the audio.
    pub fn pause(&self) {
        if let Some(player) = self.player() {
            player.pause();
            self.speak(SpeakingState::None);
        }
    }

    /// Goes on with paused audio.
    pub fn resume(&self) {
        if let Some(player) = self.player() {
            player.resume();
            self.speak(SpeakingState::Voice);
        }
    }

    /// What is playing, if anything.
    pub fn source(&self) -> Option<Source> {
        self.player().map(|player| player.source())
    }

    /// Replaces what is playing, without a gap.
    ///
    /// # Errors
    ///
    /// [`Error::ValueError`] if nothing is playing.
    pub fn set_source(&self, source: impl AudioSource) -> Result<()> {
        let player = self.player().ok_or_else(|| Error::value("Not playing anything."))?;
        player.set_source(Source::new(source));
        Ok(())
    }

    /// Sends 20 milliseconds of audio yourself. [`play`](Self::play) does this for you.
    ///
    /// With `encode` the data is 48 kHz 16-bit stereo PCM, 3840 bytes of it; otherwise an Opus packet.
    ///
    /// # Errors
    ///
    /// [`Error::ClientException`] if the bot is not connected, and an error if encoding fails.
    pub fn send_audio_packet(&self, data: &[u8], encode: bool) -> Result<()> {
        if !encode {
            return self.send_opus(data);
        }
        let mut encoder = self.connection.encoder.lock();
        if encoder.is_none() {
            *encoder = Some(Encoder::new(Application::default())?);
        }
        let Some(encoder) = &mut *encoder else { return Ok(()) };
        self.send_opus(&encoder.encode(data, Encoder::SAMPLES_PER_FRAME)?)
    }

    pub(crate) fn send_opus(&self, packet: &[u8]) -> Result<()> {
        self.connection.media.lock().send(packet)
    }

    pub(crate) fn speak(&self, state: SpeakingState) {
        self.connection.speak(state);
    }

    /// Waits for the connection to come back, unless `ended` says that there is no point.
    pub(crate) async fn wait_connected(&self, timeout: Duration, ended: impl Fn() -> bool) -> bool {
        let start = Instant::now();
        while !ended() && start.elapsed() < timeout {
            if self.wait_until_connected(Duration::from_millis(200)).await {
                return true;
            }
        }
        false
    }
}

builder! {
    /// The request made by [`VoiceClient::disconnect`].
    pub struct DisconnectVoice => () {
        [voice: VoiceClient],
        /// Whether to do it even if the connection does not stand at the moment. Off by default.
        force: [set] bool,
    }
}

impl DisconnectVoice {
    async fn run(self) -> Result<()> {
        self.voice.connection.leave(self.force.unwrap_or(false)).await;
        Ok(())
    }
}

builder! {
    /// The request made by [`VoiceClient::move_to`].
    pub struct MoveVoice => () {
        [voice: VoiceClient, channel_id: Option<u64>],
        /// How long to wait until the bot is connected again. 30 seconds by default. If it takes longer,
        /// there is only a warning in the log.
        timeout: [set] Duration,
    }
}

impl MoveVoice {
    async fn run(self) -> Result<()> {
        let Some(channel_id) = self.channel_id else {
            self.voice.connection.leave(true).await;
            return Ok(());
        };
        let timeout = self.timeout.unwrap_or(Duration::from_secs(30));
        self.voice.connection.move_to(channel_id, timeout).await
    }
}

builder! {
    /// The request made by [`VoiceClient::play`].
    pub struct Play => () {
        [voice: VoiceClient, source: Source, after: Option<After>],
        /// What the audio is encoded for. [`Application::Audio`] by default.
        application: [set] Application,
        /// The bitrate in kbps, from 16 to 512. 128 by default.
        bitrate: [set] u32,
        /// Whether to add data that makes up for lost packets. On by default.
        fec: [set] bool,
        /// The share of packets that is expected to get lost, more than 0 and at most 1. 0.15 by default.
        expected_packet_loss: [set] f64,
        /// The bandwidth of the audio. [`Bandwidth::Full`] by default.
        bandwidth: [set] Bandwidth,
        /// The kind of audio. [`SignalType::Auto`] by default.
        signal_type: [set] SignalType,
    }
}

impl Play {
    /// What to call when the audio ended or was stopped, with the error if there was one. It runs on the
    /// player's thread; spawn a task from it to do something asynchronous.
    ///
    /// ```no_run
    /// # use discord::{FFmpegPCMAudio, VoiceClient};
    /// # async fn example(voice: VoiceClient) -> discord::Result<()> {
    /// voice.play(FFmpegPCMAudio::new("song.mp3")).after(|error| println!("Done: {error:?}")).await
    /// # }
    /// ```
    pub fn after(mut self, after: impl FnOnce(Option<Error>) + Send + 'static) -> Self {
        self.after = Some(Box::new(move |error| {
            after(error);
            Ok(())
        }));
        self
    }

    async fn run(self) -> Result<()> {
        let connection = &self.voice.connection;
        if !self.voice.is_connected() {
            return Err(Error::client("Not connected to voice."));
        }
        if self.voice.is_playing() {
            return Err(Error::client("Already playing audio."));
        }
        let encoder = if self.source.clone().is_opus() { None } else { Some(self.encoder()?) };
        let mut player = connection.player.lock();
        if player.as_ref().is_some_and(|player| player.is_playing()) {
            return Err(Error::client("Already playing audio."));
        }
        // A paused one would keep its thread and process forever.
        if let Some(paused) = player.take() {
            paused.stop();
        }
        *player = Some(AudioPlayer::start(self.source, &self.voice, encoder, self.after)?);
        Ok(())
    }

    fn encoder(&self) -> Result<Encoder> {
        let bitrate = self.bitrate.unwrap_or(128);
        if !(16..=512).contains(&bitrate) {
            return Err(Error::value(format!("bitrate must be between 16 and 512, not {bitrate}")));
        }
        let loss = self.expected_packet_loss.unwrap_or(0.15);
        if !(loss > 0.0 && loss <= 1.0) {
            let message = "expected_packet_loss must be a positive number less than or equal to 1";
            return Err(Error::value(format!("{message}, not {loss}")));
        }
        let mut encoder = Encoder::new(self.application.unwrap_or_default())?;
        encoder.set_bitrate(bitrate)?;
        encoder.set_fec(self.fec.unwrap_or(true))?;
        encoder.set_expected_packet_loss_percent(loss)?;
        encoder.set_bandwidth(self.bandwidth.unwrap_or_default())?;
        encoder.set_signal_type(self.signal_type.unwrap_or_default())?;
        Ok(encoder)
    }
}
