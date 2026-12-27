//! The connection of one voice client: the handshake, the voice websocket, encryption and DAVE.

use std::collections::{HashMap, VecDeque};
use std::future::pending;
use std::net::Ipv4Addr;
use std::num::NonZeroU16;
use std::sync::Arc;
use std::time::Duration;

use aes_gcm::aead::{AeadInOut as _, KeyInit as _};
use aes_gcm::{Aes256Gcm, Nonce};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use davey::{DaveSession, ProposalsOperationType};
use futures_util::{SinkExt as _, StreamExt as _};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, watch};
use tokio::task::{AbortHandle, JoinHandle};
use tokio::time::{Instant, Interval, MissedTickBehavior};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;

use crate::abc::GuildChannel as _;
use crate::backoff::ExponentialBackoff;
use crate::errors::{ConnectionClosed, Error, Result};
use crate::gateway::{WebSocket, ws_connect};
use crate::guild_requests::ChangeVoiceState;
use crate::internal::Mutex;
use crate::member::VoiceStateData;
use crate::opus::Encoder;
use crate::player::AudioPlayer;
use crate::voice_client::VoiceServerUpdate;
use crate::{Client, SpeakingState, VocalGuildChannel};

const RESUMABLE: u16 = 4015;
/// The connection broke without a close frame.
const ABNORMAL: u16 = 1006;

mod op {
    pub(super) const IDENTIFY: u8 = 0;
    pub(super) const SELECT_PROTOCOL: u8 = 1;
    pub(super) const READY: u8 = 2;
    pub(super) const HEARTBEAT: u8 = 3;
    pub(super) const SESSION_DESCRIPTION: u8 = 4;
    pub(super) const SPEAKING: u8 = 5;
    pub(super) const HEARTBEAT_ACK: u8 = 6;
    pub(super) const RESUME: u8 = 7;
    pub(super) const HELLO: u8 = 8;
    pub(super) const RESUMED: u8 = 9;
    pub(super) const DAVE_PREPARE_TRANSITION: u8 = 21;
    pub(super) const DAVE_EXECUTE_TRANSITION: u8 = 22;
    pub(super) const DAVE_TRANSITION_READY: u8 = 23;
    pub(super) const DAVE_PREPARE_EPOCH: u8 = 24;
    pub(super) const MLS_EXTERNAL_SENDER: u8 = 25;
    pub(super) const MLS_KEY_PACKAGE: u8 = 26;
    pub(super) const MLS_PROPOSALS: u8 = 27;
    pub(super) const MLS_COMMIT_WELCOME: u8 = 28;
    pub(super) const MLS_ANNOUNCE_COMMIT_TRANSITION: u8 = 29;
    pub(super) const MLS_WELCOME: u8 = 30;
    pub(super) const MLS_INVALID_COMMIT_WELCOME: u8 = 31;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Flow {
    Disconnected,
    SetGuildVoiceState,
    GotVoiceStateUpdate,
    GotVoiceServerUpdate,
    GotBothVoiceUpdates,
    WebsocketConnected,
    GotWebsocketReady,
    GotIpDiscovery,
    Connected,
}

pub(crate) struct Info {
    pub(crate) channel: VocalGuildChannel,
    /// Differs from `channel` only if the bot is in a channel that it can't see.
    channel_id: u64,
    pub(crate) token: Option<String>,
    pub(crate) session_id: Option<String>,
    pub(crate) endpoint: Option<String>,
    server_id: Option<u64>,
    pub(crate) timeout: Duration,
    reconnect: bool,
    self_deaf: bool,
    self_mute: bool,
    expecting_disconnect: bool,
    /// Counts connection attempts, so that a replaced one can't start its poller.
    attempt: u64,
    connector: Option<AbortHandle>,
    runner: Option<AbortHandle>,
    pub(crate) socket: Option<Arc<SocketHandle>>,
}

impl Info {
    fn cancel_tasks(&mut self) {
        self.attempt += 1;
        for task in [self.connector.take(), self.runner.take()].into_iter().flatten() {
            task.abort();
        }
    }
}

pub(crate) struct Connection {
    pub(crate) client: Client,
    pub(crate) guild_id: u64,
    flow: watch::Sender<Flow>,
    /// Whether Discord confirmed that the bot left the voice channel.
    left: watch::Sender<bool>,
    pub(crate) info: Mutex<Info>,
    pub(crate) media: Mutex<Media>,
    pub(crate) player: Mutex<Option<Arc<AudioPlayer>>>,
    /// For `send_audio_packet`.
    pub(crate) encoder: Mutex<Option<Encoder>>,
}

fn closed(code: u16, reason: impl Into<String>) -> Error {
    Error::ConnectionClosed(ConnectionClosed { code, reason: reason.into(), shard_id: None })
}

impl Connection {
    pub(crate) fn new(client: Client, channel: VocalGuildChannel) -> Arc<Self> {
        let info = Info {
            channel_id: channel.id,
            token: None,
            session_id: None,
            endpoint: None,
            server_id: None,
            timeout: Duration::from_secs(30),
            reconnect: true,
            self_deaf: false,
            self_mute: false,
            expecting_disconnect: false,
            attempt: 0,
            connector: None,
            runner: None,
            socket: None,
            channel,
        };
        Arc::new(Self {
            client,
            guild_id: info.channel.guild().id,
            flow: watch::Sender::new(Flow::Disconnected),
            left: watch::Sender::new(false),
            info: Mutex::new(info),
            media: Mutex::default(),
            player: Mutex::default(),
            encoder: Mutex::default(),
        })
    }

    pub(crate) fn is_connected(&self) -> bool {
        self.flow() == Flow::Connected
    }

    fn flow(&self) -> Flow {
        *self.flow.borrow()
    }

    fn set_flow(&self, flow: Flow) {
        if self.flow.send_replace(flow) != flow {
            log::debug!("Connection state changed to {flow:?}");
        }
    }

    pub(crate) async fn wait_connected(&self, timeout: Duration) -> Result<()> {
        self.wait_for(&[Flow::Connected], timeout).await.map(drop)
    }

    async fn wait_for(&self, flows: &[Flow], timeout: Duration) -> Result<Flow> {
        let mut flow = self.flow.subscribe();
        let reached = tokio::time::timeout(timeout, flow.wait_for(|flow| flows.contains(flow))).await;
        // `self` holds the sender, so the inner result can't be an error.
        reached.ok().and_then(|flow| flow.ok().map(|flow| *flow)).ok_or(Error::TimeoutError)
    }

    async fn ask_for(&self, channel: Option<u64>, self_mute: bool, self_deaf: bool) -> Result<()> {
        let guild = self.info.lock().channel.guild().clone();
        ChangeVoiceState::new(guild, channel).self_mute(self_mute).self_deaf(self_deaf).await
    }

    fn update_channel(&self, channel_id: u64) {
        let mut info = self.info.lock();
        info.channel_id = channel_id;
        if let Some(channel) = info.channel.guild().get_vocal_channel(channel_id) {
            info.channel = channel;
        }
    }

    /// Whether the bot is (deafened, muted), going by its current voice state.
    fn self_flags(&self) -> (bool, bool) {
        let info = self.info.lock();
        let own = self.client.state.self_id().unwrap_or(0);
        let store = info.channel.guild().store.read();
        match store.voice_states.get(&own) {
            Some(state) => (state.self_deaf, state.self_mute),
            None => (info.self_deaf, info.self_mute),
        }
    }

    // Updates from the main gateway.

    pub(crate) async fn voice_state_update(self: &Arc<Self>, data: &VoiceStateData) {
        let Some(channel_id) = data.channel_id else {
            self.left.send_replace(true);
            let expected = std::mem::take(&mut self.info.lock().expecting_disconnect);
            if expected {
                log::debug!("We were intentionally disconnected from voice.");
            } else {
                log::info!("We were externally disconnected from voice.");
                self.end().await;
            }
            return;
        };
        // Otherwise the next move after a reconnect would look like a kick.
        self.left.send_replace(false);
        self.info.lock().session_id = data.session_id.clone();
        match self.flow() {
            Flow::SetGuildVoiceState => {
                self.update_channel(channel_id);
                self.set_flow(Flow::GotVoiceStateUpdate);
            }
            Flow::GotVoiceServerUpdate => {
                self.update_channel(channel_id);
                self.set_flow(Flow::GotBothVoiceUpdates);
            }
            Flow::Connected => self.update_channel(channel_id),
            Flow::Disconnected => log::debug!("Ignoring unexpected voice_state_update event"),
            _ if self.info.lock().channel_id != channel_id => {
                log::info!("Handling channel move while connecting...");
                self.update_channel(channel_id);
                self.soft_disconnect(Flow::GotVoiceStateUpdate);
                self.connect_again();
            }
            _ => log::debug!("Ignoring unexpected voice_state_update event"),
        }
    }

    pub(crate) async fn voice_server_update(self: &Arc<Self>, data: VoiceServerUpdate) {
        let changed = {
            let mut info = self.info.lock();
            let Some(endpoint) = data.endpoint else {
                (info.token, info.server_id) = (Some(data.token), Some(data.guild_id));
                log::warn!(
                    "Awaiting endpoint... This requires waiting. If timeout occurred considering raising the \
                     timeout and reconnecting."
                );
                return;
            };
            let endpoint = endpoint.strip_prefix("wss://").unwrap_or(&endpoint).to_owned();
            let new = (Some(data.token), Some(data.guild_id), Some(endpoint));
            let changed = (&info.token, &info.server_id, &info.endpoint) != (&new.0, &new.1, &new.2);
            (info.token, info.server_id, info.endpoint) = new;
            changed
        };
        match self.flow() {
            Flow::SetGuildVoiceState => self.set_flow(Flow::GotVoiceServerUpdate),
            Flow::GotVoiceStateUpdate => self.set_flow(Flow::GotBothVoiceUpdates),
            Flow::Connected => {
                log::debug!("Voice server update, closing old voice websocket");
                // The poller sees the close code and waits for the rest of the move.
                self.set_flow(Flow::GotVoiceServerUpdate);
                if let Some(socket) = &self.info.lock().socket {
                    socket.send(Command::Close(4014));
                }
            }
            Flow::Disconnected => {}
            _ if changed => {
                log::debug!("Unexpected server update event, attempting to handle");
                self.soft_disconnect(Flow::GotVoiceServerUpdate);
                self.connect_again();
            }
            _ => {}
        }
    }

    // Connecting and disconnecting.

    pub(crate) async fn connect(
        self: &Arc<Self>,
        timeout: Duration,
        reconnect: bool,
        self_deaf: bool,
        self_mute: bool,
    ) -> Result<()> {
        {
            let mut info = self.info.lock();
            (info.timeout, info.reconnect) = (timeout, reconnect);
            (info.self_deaf, info.self_mute) = (self_deaf, self_mute);
        }
        match self.start_connecting().await {
            Ok(result) => result,
            Err(error) if error.is_panic() => Err(Error::msg("connecting to voice panicked")),
            // Another attempt took over because the bot was moved, or `disconnect` was called.
            Err(_) => match self.wait_for(&[Flow::Connected, Flow::Disconnected], timeout).await? {
                Flow::Connected => Ok(()),
                _ => Err(Error::client("Disconnected from voice while connecting.")),
            },
        }
    }

    fn connect_again(self: &Arc<Self>) {
        let (deaf, mute) = self.self_flags();
        {
            let mut info = self.info.lock();
            (info.self_deaf, info.self_mute) = (deaf, mute);
        }
        drop(self.start_connecting());
    }

    fn start_connecting(self: &Arc<Self>) -> JoinHandle<Result<()>> {
        let mut info = self.info.lock();
        info.cancel_tasks();
        let task = tokio::spawn(self.clone().run_connector(info.attempt));
        info.connector = Some(task.abort_handle());
        task
    }

    async fn run_connector(self: Arc<Self>, attempt: u64) -> Result<()> {
        match self.establish(false).await {
            Ok(socket) => {
                let mut info = self.info.lock();
                if info.attempt == attempt {
                    info.connector = None;
                    info.runner = Some(tokio::spawn(self.clone().run_poller(socket)).abort_handle());
                }
                Ok(())
            }
            Err(error) => {
                match &error {
                    Error::TimeoutError => log::info!("Timed out connecting to voice"),
                    error => log::error!("Error connecting to voice... disconnecting: {error:?}"),
                }
                self.disconnect(true).await;
                Err(error)
            }
        }
    }

    async fn establish(self: &Arc<Self>, resume: bool) -> Result<VoiceSocket> {
        log::info!("Connecting to voice...");
        let timeout = self.info.lock().timeout;
        let connected = tokio::time::timeout(timeout, async {
            // Discord sends no voice updates for a resume, the old session is used.
            if resume { self.open_socket(true).await } else { self.full_handshake().await }
        });
        let socket = connected.await.map_err(|_| Error::TimeoutError)??;
        log::info!("Voice connection complete.");
        Ok(socket)
    }

    async fn full_handshake(self: &Arc<Self>) -> Result<VoiceSocket> {
        let mut attempt = 0;
        loop {
            log::info!("Starting voice handshake... (connection attempt {})", attempt + 1);
            let (channel, deaf, mute) = {
                let info = self.info.lock();
                (info.channel_id, info.self_deaf, info.self_mute)
            };
            // Before asking, because the answer may arrive at once.
            if self.flow() == Flow::Disconnected {
                self.set_flow(Flow::SetGuildVoiceState);
            }
            self.ask_for(Some(channel), mute, deaf).await?;
            self.wait_for(&[Flow::GotBothVoiceUpdates], Duration::MAX).await?;
            log::info!("Voice handshake complete.");
            match self.open_socket(false).await {
                Err(error @ Error::ConnectionClosed(_)) if attempt < 4 && self.info.lock().reconnect => {
                    let wait = 1 + attempt * 2;
                    log::error!("Failed to connect to voice... Retrying in {wait}s... {error:?}");
                    self.disconnect(false).await;
                    tokio::time::sleep(Duration::from_secs(wait)).await;
                    attempt += 1;
                }
                result => return result,
            }
        }
    }

    /// Connects the voice websocket and sets up the UDP connection and encryption.
    async fn open_socket(self: &Arc<Self>, resume: bool) -> Result<VoiceSocket> {
        let user_id = self.client.state.self_id().unwrap_or(0).to_string();
        let (url, seq_ack, login) = {
            let info = self.info.lock();
            let endpoint = info.endpoint.as_deref().unwrap_or_default();
            // An endpoint has no scheme. One that asks for an unencrypted connection is a test server.
            let scheme = if endpoint.starts_with("ws://") { "" } else { "wss://" };
            let server_id = info.server_id.unwrap_or(self.guild_id).to_string();
            let seq_ack = info.socket.as_ref().filter(|_| resume).map_or(-1, |socket| *socket.seq_ack.lock());
            let login = if resume {
                json!({ "op": op::RESUME, "d": {
                    "token": info.token,
                    "server_id": server_id,
                    "session_id": info.session_id,
                    "seq_ack": seq_ack,
                }})
            } else {
                json!({ "op": op::IDENTIFY, "d": {
                    "server_id": server_id,
                    "user_id": user_id,
                    "session_id": info.session_id,
                    "token": info.token,
                    "max_dave_protocol_version": davey::DAVE_PROTOCOL_VERSION,
                }})
            };
            (format!("{scheme}{endpoint}/?v=8"), seq_ack, login)
        };
        let http = self.client.state.http.options();
        let proxy = http.proxy.map(|url| (url, http.proxy_auth));
        let ws = ws_connect(&url, proxy).await?;
        let (sender, commands) = mpsc::channel(32);
        let handle = Arc::new(SocketHandle {
            commands: sender,
            latencies: Mutex::default(),
            seq_ack: Mutex::new(seq_ack),
        });
        let mut socket = VoiceSocket {
            ws: Some(ws),
            connection: self.clone(),
            handle: handle.clone(),
            commands,
            heartbeat: None,
            heartbeat_sent: Instant::now(),
            set_up: false,
        };
        socket.send_json(&login).await?;
        self.info.lock().socket = Some(handle);
        self.set_flow(Flow::WebsocketConnected);
        while !socket.set_up {
            socket.poll().await?;
        }
        self.set_flow(Flow::Connected);
        Ok(socket)
    }

    /// Leaves the channel. With `cleanup` the voice client is finished; otherwise it will connect again.
    /// Returns whether Discord was told.
    async fn disconnect(&self, cleanup: bool) -> bool {
        self.set_flow(Flow::Disconnected);
        self.left.send_replace(false);
        self.info.lock().expecting_disconnect = true;
        let told = self.ask_for(None, false, false).await;
        if let Err(error) = &told {
            log::debug!("Ignoring exception disconnecting from voice: {error:?}");
        }
        self.close_sockets();
        if cleanup {
            self.stop();
            self.client.state.remove_voice_client(self.guild_id);
        }
        told.is_ok()
    }

    fn close_sockets(&self) {
        if let Some(socket) = self.info.lock().socket.take() {
            socket.send(Command::Close(1000));
        }
        self.media.lock().udp = None;
    }

    fn soft_disconnect(&self, flow: Flow) {
        log::debug!("Soft disconnecting from voice");
        self.info.lock().cancel_tasks();
        self.close_sockets();
        self.set_flow(flow);
    }

    /// Stops everything and leaves the channel. Not for the connection's own tasks, which it ends.
    async fn end(&self) -> bool {
        self.info.lock().cancel_tasks();
        self.disconnect(true).await
    }

    /// What `VoiceClient.disconnect` does.
    pub(crate) async fn leave(&self, force: bool) {
        if !force && !self.is_connected() {
            return;
        }
        let mut left = self.left.subscribe();
        let registered = self.client.state.has_voice_client(self.guild_id);
        self.info.lock().cancel_tasks();
        // Removed only after the confirmation: a new voice client would mistake it for its own.
        let told = self.disconnect(false).await;
        self.stop();
        if registered && told {
            let timeout = self.info.lock().timeout;
            if tokio::time::timeout(timeout, left.wait_for(|left| *left)).await.is_err() {
                log::debug!("Timed out waiting for voice disconnection confirmation");
            }
        }
        self.client.state.remove_voice_client(self.guild_id);
    }

    pub(crate) async fn move_to(&self, channel_id: u64, timeout: Duration) -> Result<()> {
        if self.info.lock().channel_id == channel_id {
            return Ok(());
        }
        let previous = self.flow();
        self.set_flow(Flow::SetGuildVoiceState);
        if let Err(error) = self.ask_for(Some(channel_id), false, false).await {
            self.set_flow(previous);
            return Err(error);
        }
        if self.wait_connected(timeout).await.is_err() {
            let guild = self.guild_id;
            log::warn!("Timed out trying to move to channel {channel_id} in guild {guild}");
            if self.flow() == Flow::SetGuildVoiceState {
                self.set_flow(previous);
            }
        }
        Ok(())
    }

    /// Stops the audio.
    pub(crate) fn stop(&self) {
        if let Some(player) = self.player.lock().take() {
            player.stop();
        }
    }

    pub(crate) fn speak(&self, state: SpeakingState) {
        let ssrc = self.media.lock().ssrc;
        if let Some(socket) = &self.info.lock().socket {
            let data = json!({ "speaking": state.value(), "delay": 0, "ssrc": ssrc });
            socket.send(Command::Send(json!({ "op": op::SPEAKING, "d": data })));
        }
    }

    // While connected.

    async fn run_poller(self: Arc<Self>, mut socket: VoiceSocket) {
        let mut backoff = ExponentialBackoff::new(1.0);
        loop {
            let error = match socket.poll().await {
                Ok(()) => continue,
                Err(error) => error,
            };
            let code = match &error {
                Error::ConnectionClosed(closed) => Some(closed.code),
                _ => None,
            };
            match code {
                Some(1000) => {
                    if !self.info.lock().expecting_disconnect {
                        log::info!("Disconnecting from voice normally, close code 1000.");
                        self.disconnect(true).await;
                    }
                    return;
                }
                // 4014: disconnected or moved. 4022: the call ended.
                Some(code @ (4014 | 4022)) => {
                    if *self.left.borrow() {
                        log::info!("Disconnected from voice by discord, close code {code}.");
                        self.disconnect(true).await;
                        return;
                    }
                    log::info!("Disconnected from voice by force... potentially reconnecting.");
                    match self.follow_move().await {
                        Some(new) => socket = new,
                        None => {
                            log::info!("Reconnect was unsuccessful, disconnecting from voice normally...");
                            if self.flow() != Flow::Disconnected {
                                self.disconnect(true).await;
                            }
                            return;
                        }
                    }
                    continue;
                }
                Some(4021) => {
                    log::warn!("We are being ratelimited while trying to connect to voice. Disconnecting...");
                    if self.flow() != Flow::Disconnected {
                        self.disconnect(true).await;
                    }
                    return;
                }
                Some(RESUMABLE) => {
                    log::info!("Disconnected from voice, attempting a resume...");
                    match self.establish(true).await {
                        Ok(new) => {
                            log::info!("Successfully resumed voice connection");
                            socket = new;
                            continue;
                        }
                        Err(error) => log::info!("Could not resume the voice connection: {error:?}"),
                    }
                }
                _ => log::debug!("Not handling {error:?}"),
            }
            if !self.info.lock().reconnect {
                log::error!("Disconnected from voice: {error:?}");
                self.disconnect(true).await;
                return;
            }
            let mut error = error;
            socket = loop {
                let delay = backoff.delay();
                log::error!(
                    "Disconnected from voice... Reconnecting in {:.2}s. {error:?}",
                    delay.as_secs_f64()
                );
                tokio::time::sleep(delay).await;
                let (deaf, mute) = self.self_flags();
                {
                    let mut info = self.info.lock();
                    (info.self_deaf, info.self_mute) = (deaf, mute);
                }
                self.disconnect(false).await;
                match self.establish(false).await {
                    Ok(socket) => break socket,
                    Err(new) => {
                        log::warn!("Could not connect to voice... Retrying...");
                        error = new;
                    }
                }
            };
        }
    }

    /// After a forced disconnect: connects to the new server if the bot was moved.
    async fn follow_move(self: &Arc<Self>) -> Option<VoiceSocket> {
        let timeout = self.info.lock().timeout;
        let flows = [Flow::GotVoiceServerUpdate, Flow::GotBothVoiceUpdates, Flow::Disconnected];
        if self.wait_for(&flows, timeout).await.ok()? == Flow::Disconnected {
            return None;
        }
        self.media.lock().udp = None;
        let connected = tokio::time::timeout(timeout, self.open_socket(false)).await.ok()?;
        connected.inspect_err(|error| log::debug!("Could not follow the move: {error:?}")).ok()
    }
}

// The voice websocket.

enum Command {
    Send(Value),
    Close(u16),
}

/// How other tasks reach the websocket, which belongs to the task that polls it.
pub(crate) struct SocketHandle {
    commands: mpsc::Sender<Command>,
    /// The last 20, in seconds.
    latencies: Mutex<VecDeque<f64>>,
    /// Kept for a resume.
    seq_ack: Mutex<i64>,
}

impl SocketHandle {
    fn send(&self, command: Command) {
        if self.commands.try_send(command).is_err() {
            log::debug!("The voice websocket is closed or does not keep up. Dropped a message.");
        }
    }

    pub(crate) fn latency(&self) -> f64 {
        self.latencies.lock().back().copied().unwrap_or(f64::INFINITY)
    }

    pub(crate) fn average_latency(&self) -> f64 {
        let latencies = self.latencies.lock();
        if latencies.is_empty() {
            return f64::INFINITY;
        }
        latencies.iter().sum::<f64>() / latencies.len() as f64
    }
}

struct VoiceSocket {
    /// `None` once closed.
    ws: Option<WebSocket>,
    connection: Arc<Connection>,
    handle: Arc<SocketHandle>,
    commands: mpsc::Receiver<Command>,
    heartbeat: Option<Interval>,
    heartbeat_sent: Instant,
    /// Whether audio can be sent.
    set_up: bool,
}

impl Drop for VoiceSocket {
    fn drop(&mut self) {
        let (Some(mut ws), Ok(runtime)) = (self.ws.take(), tokio::runtime::Handle::try_current()) else {
            return;
        };
        runtime.spawn(async move {
            let frame = CloseFrame { code: 1000.into(), reason: "".into() };
            let _ = tokio::time::timeout(Duration::from_secs(5), ws.close(Some(frame))).await;
        });
    }
}

#[derive(Deserialize)]
struct Payload {
    op: u8,
    #[serde(default)]
    d: Value,
    seq: Option<i64>,
}

#[derive(Deserialize)]
struct Ready {
    ssrc: u32,
    ip: String,
    port: u16,
    modes: Vec<String>,
}

#[derive(Deserialize)]
struct SessionDescription {
    mode: String,
    secret_key: Vec<u8>,
    #[serde(default)]
    dave_protocol_version: u16,
}

#[derive(Deserialize)]
struct Transition {
    #[serde(default)]
    transition_id: u16,
    #[serde(default)]
    protocol_version: u16,
    #[serde(default)]
    epoch: u64,
}

async fn tick(interval: &mut Option<Interval>) {
    match interval {
        Some(interval) => drop(interval.tick().await),
        None => pending().await,
    }
}

impl VoiceSocket {
    /// Handles one message from Discord, and sends heartbeats and what other tasks want to send meanwhile.
    async fn poll(&mut self) -> Result<()> {
        let deadline = tokio::time::sleep(Duration::from_secs(30));
        tokio::pin!(deadline);
        loop {
            let ws = self.ws.as_mut().ok_or_else(|| closed(ABNORMAL, ""))?;
            tokio::select! {
                message = ws.next() => match message {
                    Some(Ok(Message::Text(text))) => return self.received(&text).await,
                    Some(Ok(Message::Binary(data))) => return self.received_binary(&data).await,
                    Some(Ok(Message::Close(frame))) => {
                        self.ws = None;
                        let (code, reason) = frame.map_or((1005, String::new()), |frame| {
                            (frame.code.into(), frame.reason.to_string())
                        });
                        return Err(closed(code, reason));
                    }
                    Some(Ok(_)) => {}
                    Some(Err(error)) => {
                        self.ws = None;
                        return Err(closed(ABNORMAL, error.to_string()));
                    }
                    None => {
                        self.ws = None;
                        return Err(closed(ABNORMAL, ""));
                    }
                },
                () = tick(&mut self.heartbeat) => {
                    let seq_ack = *self.handle.seq_ack.lock();
                    let time = chrono::Utc::now().timestamp_millis();
                    self.heartbeat_sent = Instant::now();
                    self.send_op(op::HEARTBEAT, json!({ "t": time, "seq_ack": seq_ack })).await?;
                }
                Some(command) = self.commands.recv() => match command {
                    Command::Send(value) => self.send_json(&value).await?,
                    Command::Close(code) => {
                        let frame = CloseFrame { code: code.into(), reason: "".into() };
                        // It is gone either way.
                        let _ = ws.close(Some(frame)).await;
                        self.ws = None;
                        return Err(closed(code, ""));
                    }
                },
                () = &mut deadline => return Err(Error::TimeoutError),
            }
        }
    }

    async fn send(&mut self, message: Message) -> Result<()> {
        let ws = self.ws.as_mut().ok_or_else(|| closed(ABNORMAL, ""))?;
        ws.send(message).await.map_err(|error| closed(ABNORMAL, error.to_string()))
    }

    async fn send_json(&mut self, value: &Value) -> Result<()> {
        self.send(Message::text(value.to_string())).await
    }

    async fn send_op(&mut self, op: u8, data: Value) -> Result<()> {
        self.send_json(&json!({ "op": op, "d": data })).await
    }

    async fn send_binary(&mut self, op: u8, data: &[u8]) -> Result<()> {
        let mut message = Vec::with_capacity(data.len() + 1);
        message.push(op);
        message.extend_from_slice(data);
        self.send(Message::binary(message)).await
    }

    async fn received(&mut self, text: &str) -> Result<()> {
        let payload: Payload = match serde_json::from_str(text) {
            Ok(payload) => payload,
            Err(error) => {
                log::debug!("Ignoring an invalid voice websocket message: {error}");
                return Ok(());
            }
        };
        log::debug!("Voice websocket frame received: op {}", payload.op);
        if let Some(seq) = payload.seq {
            *self.handle.seq_ack.lock() = seq;
        }
        let data = payload.d;
        match payload.op {
            op::READY => self.ready(serde_json::from_value(data)?).await?,
            op::HEARTBEAT_ACK => {
                let mut latencies = self.handle.latencies.lock();
                if latencies.len() == 20 {
                    latencies.pop_front();
                }
                latencies.push_back(self.heartbeat_sent.elapsed().as_secs_f64());
            }
            op::RESUMED => {
                log::debug!("Voice RESUME succeeded.");
                self.set_up = true;
            }
            op::SESSION_DESCRIPTION => self.session_description(serde_json::from_value(data)?).await?,
            op::HELLO => {
                let interval = data["heartbeat_interval"].as_f64().unwrap_or(5000.0).clamp(1.0, 5000.0);
                let interval = Duration::from_secs_f64(interval / 1000.0);
                let mut interval = tokio::time::interval_at(Instant::now() + interval, interval);
                interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
                self.heartbeat = Some(interval);
            }
            op::DAVE_PREPARE_TRANSITION => {
                let Transition { transition_id: id, protocol_version, .. } = serde_json::from_value(data)?;
                log::debug!("Preparing for DAVE transition id {id} for protocol version {protocol_version}");
                self.connection.media.lock().prepare_transition(id, protocol_version)?;
                if id != 0 {
                    self.send_op(op::DAVE_TRANSITION_READY, json!({ "transition_id": id })).await?;
                }
            }
            op::DAVE_EXECUTE_TRANSITION => {
                let transition: Transition = serde_json::from_value(data)?;
                self.connection.media.lock().execute_transition(transition.transition_id)?;
            }
            op::DAVE_PREPARE_EPOCH => {
                let Transition { epoch, protocol_version, .. } = serde_json::from_value(data)?;
                log::debug!("Preparing for DAVE epoch {epoch}");
                // Epoch 1 means that a new MLS group is created.
                if epoch == 1 {
                    self.connection.media.lock().dave_version = protocol_version;
                    self.reinit_dave_session().await?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    async fn ready(&mut self, ready: Ready) -> Result<()> {
        log::debug!("Connecting to voice socket");
        let udp = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await?;
        udp.connect((ready.ip.as_str(), ready.port)).await?;
        let (ip, port) = discover_ip(&udp, ready.ssrc).await?;
        {
            let mut media = self.connection.media.lock();
            media.ssrc = ready.ssrc;
            media.udp = Some(udp);
        }
        self.connection.set_flow(Flow::GotWebsocketReady);
        let mode = ready.modes.into_iter().find(|mode| Cipher::MODES.contains(&mode.as_str()));
        let mode = mode.ok_or_else(|| {
            Error::client("Discord's voice server supports none of the encryption modes of this library")
        })?;
        self.connection.set_flow(Flow::GotIpDiscovery);
        log::debug!("selected the voice protocol for use ({mode})");
        let data = json!({ "address": ip, "port": port, "mode": mode });
        self.send_op(op::SELECT_PROTOCOL, json!({ "protocol": "udp", "data": data })).await
    }

    async fn session_description(&mut self, session: SessionDescription) -> Result<()> {
        let ssrc = {
            let mut media = self.connection.media.lock();
            media.cipher = Some(Cipher::new(&session.mode, &session.secret_key)?);
            media.mode = Some(session.mode);
            media.secret_key = session.secret_key;
            media.dave_version = session.dave_protocol_version;
            media.pending_transitions.clear();
            media.ssrc
        };
        // Discord needs to know the SSRC before it accepts audio.
        self.send_op(op::SPEAKING, json!({ "speaking": 0, "delay": 0, "ssrc": ssrc })).await?;
        self.reinit_dave_session().await?;
        self.set_up = true;
        Ok(())
    }

    // DAVE, the end-to-end encryption.

    async fn reinit_dave_session(&mut self) -> Result<()> {
        let user_id = self.connection.client.state.self_id().unwrap_or(0);
        let channel_id = self.connection.info.lock().channel_id;
        let package = self.connection.media.lock().reinit_dave(user_id, channel_id)?;
        match package {
            Some(package) => self.send_binary(op::MLS_KEY_PACKAGE, &package).await,
            None => Ok(()),
        }
    }

    async fn received_binary(&mut self, message: &[u8]) -> Result<()> {
        let &[high, low, op, ref data @ ..] = message else { return Ok(()) };
        let seq = u16::from_be_bytes([high, low]);
        *self.handle.seq_ack.lock() = i64::from(seq);
        log::debug!("Voice websocket binary frame received: {} bytes; seq={seq} op={op}", message.len());
        match (op, data) {
            (op::MLS_EXTERNAL_SENDER, data) => {
                if let Some(dave) = &mut self.connection.media.lock().dave
                    && let Err(error) = dave.set_external_sender(data)
                {
                    log::error!("Could not set the MLS external sender: {error}");
                }
            }
            (op::MLS_PROPOSALS, &[kind, ref proposals @ ..]) => {
                let kind =
                    if kind == 0 { ProposalsOperationType::APPEND } else { ProposalsOperationType::REVOKE };
                let result = match &mut self.connection.media.lock().dave {
                    Some(dave) => dave.process_proposals(kind, proposals, None),
                    None => return Ok(()),
                };
                match result {
                    Ok(Some(answer)) => {
                        let mut data = answer.commit;
                        data.extend(answer.welcome.unwrap_or_default());
                        self.send_binary(op::MLS_COMMIT_WELCOME, &data).await?;
                    }
                    Ok(None) => {}
                    Err(error) => log::error!("Could not process MLS proposals: {error}"),
                }
            }
            (op::MLS_ANNOUNCE_COMMIT_TRANSITION | op::MLS_WELCOME, &[high, low, ref data @ ..]) => {
                let id = u16::from_be_bytes([high, low]);
                let result = {
                    let mut media = self.connection.media.lock();
                    let version = media.dave_version;
                    let Some(dave) = &mut media.dave else { return Ok(()) };
                    let processed = if op == op::MLS_WELCOME {
                        dave.process_welcome(data, None).map(|()| true).map_err(Error::from)
                    } else {
                        dave.process_commit(data).map_err(Error::from)
                    };
                    match processed {
                        // There is no group that the commit could change.
                        Ok(false) => return Ok(()),
                        Ok(true) => media.prepare_transition(id, version),
                        Err(error) => Err(error),
                    }
                };
                match result {
                    Ok(()) if id != 0 => {
                        self.send_op(op::DAVE_TRANSITION_READY, json!({ "transition_id": id })).await?;
                    }
                    Ok(()) => {}
                    Err(error) => {
                        log::debug!("Invalid MLS commit or welcome, asking for a new group: {error}");
                        let data = json!({ "transition_id": id });
                        self.send_op(op::MLS_INVALID_COMMIT_WELCOME, data).await?;
                        self.reinit_dave_session().await?;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

/// Asks the voice server for the public address of the socket.
async fn discover_ip(udp: &UdpSocket, ssrc: u32) -> Result<(String, u16)> {
    let mut packet = [0; 74];
    packet[..2].copy_from_slice(&1_u16.to_be_bytes());
    packet[2..4].copy_from_slice(&70_u16.to_be_bytes());
    packet[4..8].copy_from_slice(&ssrc.to_be_bytes());
    log::debug!("Sending ip discovery packet");
    udp.send(&packet).await?;
    let mut answer = [0; 1500];
    loop {
        let length = udp.recv(&mut answer).await?;
        if length != 74 || answer[1] != 2 {
            continue;
        }
        let ip = answer[8..72].split(|byte| *byte == 0).next().unwrap_or_default();
        return Ok((String::from_utf8_lossy(ip).into_owned(), u16::from_be_bytes([answer[72], answer[73]])));
    }
}

enum Cipher {
    Aes(Box<Aes256Gcm>),
    XChaCha(Box<XChaCha20Poly1305>),
}

impl Cipher {
    const MODES: [&'static str; 2] = ["aead_xchacha20_poly1305_rtpsize", "aead_aes256_gcm_rtpsize"];

    fn new(mode: &str, key: &[u8]) -> Result<Self> {
        let invalid = |_| Error::client("Discord sent a voice encryption key of the wrong length");
        match mode {
            "aead_xchacha20_poly1305_rtpsize" => {
                Ok(Self::XChaCha(Box::new(XChaCha20Poly1305::new_from_slice(key).map_err(invalid)?)))
            }
            "aead_aes256_gcm_rtpsize" => {
                Ok(Self::Aes(Box::new(Aes256Gcm::new_from_slice(key).map_err(invalid)?)))
            }
            _ => Err(Error::client(format!("Unknown voice encryption mode {mode:?}"))),
        }
    }

    /// Encrypts `packet` after its 12-byte header, and appends the tag and the nonce.
    fn encrypt(&self, packet: &mut Vec<u8>, nonce: u32) -> Result<()> {
        let nonce = nonce.to_be_bytes();
        let mut padded = [0; 24];
        padded[..4].copy_from_slice(&nonce);
        let (header, body) = packet.split_at_mut(12);
        let tag: [u8; 16] = match self {
            Self::Aes(cipher) => {
                let mut short = [0; 12];
                short[..4].copy_from_slice(&nonce);
                cipher.encrypt_inout_detached(&Nonce::from(short), header, body.into()).map(Into::into)
            }
            Self::XChaCha(cipher) => {
                cipher.encrypt_inout_detached(&XNonce::from(padded), header, body.into()).map(Into::into)
            }
        }
        .map_err(|_| Error::client("Could not encrypt a voice packet"))?;
        packet.extend_from_slice(&tag);
        packet.extend_from_slice(&nonce);
        Ok(())
    }
}

/// What is needed to send audio. Used by the audio thread for every packet.
#[derive(Default)]
pub(crate) struct Media {
    udp: Option<UdpSocket>,
    pub(crate) ssrc: u32,
    pub(crate) mode: Option<String>,
    pub(crate) secret_key: Vec<u8>,
    cipher: Option<Cipher>,
    sequence: u16,
    timestamp: u32,
    nonce: u32,
    packet: Vec<u8>,
    pub(crate) dave: Option<DaveSession>,
    dave_version: u16,
    pending_transitions: HashMap<u16, u16>,
    dave_downgraded: bool,
}

impl Media {
    /// Sends one Opus frame. Never blocks: a packet that can't be sent now is dropped.
    pub(crate) fn send(&mut self, opus: &[u8]) -> Result<()> {
        self.sequence = self.sequence.wrapping_add(1);
        self.packet.clear();
        self.packet.extend_from_slice(&[0x80, 0x78]);
        self.packet.extend_from_slice(&self.sequence.to_be_bytes());
        self.packet.extend_from_slice(&self.timestamp.to_be_bytes());
        self.packet.extend_from_slice(&self.ssrc.to_be_bytes());
        match &mut self.dave {
            Some(dave) if self.dave_version != 0 && dave.can_encrypt() => {
                self.packet.extend_from_slice(&dave.encrypt_opus(opus)?);
            }
            _ => self.packet.extend_from_slice(opus),
        }
        if let (Some(cipher), Some(udp)) = (&self.cipher, &self.udp) {
            cipher.encrypt(&mut self.packet, self.nonce)?;
            self.nonce = self.nonce.wrapping_add(1);
            if udp.try_send(&self.packet).is_err() {
                log::debug!(
                    "A packet has been dropped (seq: {}, timestamp: {})",
                    self.sequence,
                    self.timestamp
                );
            }
        }
        self.timestamp = self.timestamp.wrapping_add(Encoder::SAMPLES_PER_FRAME as u32);
        Ok(())
    }

    /// Starts over with DAVE. Returns the key package to send, if DAVE is used.
    fn reinit_dave(&mut self, user_id: u64, channel_id: u64) -> Result<Option<Vec<u8>>> {
        let Some(version) = NonZeroU16::new(self.dave_version) else {
            if let Some(dave) = &mut self.dave {
                dave.reset()?;
                dave.set_passthrough_mode(true, Some(10));
            }
            return Ok(None);
        };
        let dave = match &mut self.dave {
            Some(dave) => {
                dave.reinit(version, user_id, channel_id, None)?;
                dave
            }
            dave => dave.insert(DaveSession::new(version, user_id, channel_id, None)?),
        };
        Ok(Some(dave.create_key_package()?))
    }

    /// Gets ready for new keys or another version, which are used once the transition is executed.
    fn prepare_transition(&mut self, id: u16, version: u16) -> Result<()> {
        self.pending_transitions.insert(id, version);
        if let Some(dave) = &mut self.dave {
            if id != 0 && version == 0 {
                dave.set_passthrough_mode(true, Some(120));
            }
            dave.prepare_transition(id, version)?;
        }
        if id == 0 { self.execute_transition(id) } else { Ok(()) }
    }

    fn execute_transition(&mut self, id: u16) -> Result<()> {
        let Some(version) = self.pending_transitions.remove(&id) else {
            log::warn!("Received execute transition, but we don't have a pending transition for id {id}");
            return Ok(());
        };
        if let Some(dave) = &mut self.dave {
            dave.execute_transition(id)?;
        }
        let old = std::mem::replace(&mut self.dave_version, version);
        if old != version && version == 0 {
            self.dave_downgraded = true;
            log::debug!("DAVE Session downgraded");
        } else if id > 0 && self.dave_downgraded {
            self.dave_downgraded = false;
            if let Some(dave) = &mut self.dave {
                dave.set_passthrough_mode(true, Some(10));
            }
            log::debug!("DAVE Session upgraded");
        }
        log::debug!("Transition id {id} executed");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_are_encrypted_with_the_header_as_associated_data() {
        for mode in Cipher::MODES {
            let cipher = Cipher::new(mode, &[7; 32]).unwrap();
            let mut packet = b"header--1234opus".to_vec();
            cipher.encrypt(&mut packet, 258).unwrap();
            assert_eq!(packet.len(), 16 + 16 + 4);
            assert_eq!(&packet[..12], b"header--1234");
            assert_eq!(&packet[32..], &[0, 0, 1, 2]);
            assert_ne!(&packet[12..16], b"opus");
        }
        assert!(Cipher::new("aead_aes256_gcm_rtpsize", &[1; 5]).is_err());
        assert!(Cipher::new("xsalsa20_poly1305", &[1; 32]).is_err());
    }

    #[test]
    fn transitions_change_the_dave_version() {
        let mut media = Media { dave_version: 1, ..Default::default() };
        media.execute_transition(5).unwrap();
        assert_eq!(media.dave_version, 1);
        media.prepare_transition(5, 0).unwrap();
        media.execute_transition(5).unwrap();
        assert!(media.dave_version == 0 && media.dave_downgraded);
        media.prepare_transition(6, 1).unwrap();
        media.execute_transition(6).unwrap();
        assert!(media.dave_version == 1 && !media.dave_downgraded);
    }
}
