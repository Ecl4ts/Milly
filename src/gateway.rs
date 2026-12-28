//! The gateway connection.

use std::borrow::Cow;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

#[cfg(feature = "gateway")]
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::json;
use serde_json::value::RawValue;
#[cfg(feature = "gateway")]
use tokio::net::TcpStream;
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
#[cfg(feature = "gateway")]
use tokio_tungstenite::tungstenite::Message as Frame;
#[cfg(feature = "gateway")]
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
#[cfg(feature = "gateway")]
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
#[cfg(feature = "gateway")]
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, WebSocketConfig};
#[cfg(feature = "gateway")]
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream};

use crate::errors::{ConnectionClosed, Error, Result};
use crate::events;
use crate::internal::Mutex;
use crate::state::State;

#[cfg(feature = "gateway")]
pub(crate) type WebSocket = WebSocketStream<MaybeTlsStream<TcpStream>>;

const DISPATCH: u8 = 0;
const HEARTBEAT: u8 = 1;
const IDENTIFY: u8 = 2;
const RESUME: u8 = 6;
const RECONNECT: u8 = 7;
const INVALIDATE_SESSION: u8 = 9;
const HELLO: u8 = 10;
const HEARTBEAT_ACK: u8 = 11;

#[cfg(feature = "gateway")]
/// Opens a WebSocket, going through the client's proxy if one is set.
pub(crate) async fn ws_connect(
    url: &str,
    proxy: Option<(String, Option<(String, String)>)>,
) -> Result<WebSocket> {
    let mut request = url.into_client_request()?;
    request.headers_mut().insert("User-Agent", crate::http::USER_AGENT.parse()?);
    let uri = request.uri().clone();
    let host = uri.host().ok_or_else(|| Error::value("the gateway URL has no host"))?.to_owned();
    let port = uri.port_u16().unwrap_or(if uri.scheme_str() == Some("ws") { 80 } else { 443 });
    let stream = match proxy {
        None => TcpStream::connect((host.as_str(), port)).await?,
        Some((proxy, auth)) => proxy_connect(&proxy, auth, &host, port).await?,
    };
    stream.set_nodelay(true)?;
    let config = WebSocketConfig::default().max_message_size(None).max_frame_size(None);
    let connector = if uri.scheme_str() == Some("ws") {
        Connector::Plain
    } else {
        Connector::Rustls(crate::http::tls_config()?)
    };
    let (socket, _) =
        tokio_tungstenite::client_async_tls_with_config(request, stream, Some(config), Some(connector))
            .await?;
    Ok(socket)
}

#[cfg(feature = "gateway")]
/// Asks an HTTP proxy for a tunnel.
async fn proxy_connect(
    proxy: &str,
    auth: Option<(String, String)>,
    host: &str,
    port: u16,
) -> Result<TcpStream> {
    use base64::Engine;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let url = reqwest::Url::parse(proxy)?;
    let proxy_host = url.host_str().ok_or_else(|| Error::value("the proxy URL has no host"))?;
    let mut stream = TcpStream::connect((proxy_host, url.port_or_known_default().unwrap_or(80))).await?;
    let mut request = format!("CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n");
    if let Some((user, password)) = auth {
        let credentials = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{password}"));
        request.push_str(&format!("Proxy-Authorization: Basic {credentials}\r\n"));
    }
    request.push_str("\r\n");
    stream.write_all(request.as_bytes()).await?;
    let mut response = Vec::new();
    while !response.ends_with(b"\r\n\r\n") {
        if response.len() > 16 * 1024 {
            return Err(Error::client("The proxy sent an oversized response"));
        }
        response.push(stream.read_u8().await?);
    }
    let status = String::from_utf8_lossy(&response);
    if status.split_whitespace().nth(1) != Some("200") {
        let line = status.lines().next().unwrap_or_default();
        return Err(Error::client(format!("The proxy refused the connection: {line}")));
    }
    Ok(stream)
}

#[cfg(feature = "gateway")]
/// Undoes transport compression. One stream covers the whole connection, so it keeps its state.
enum Inflater {
    #[cfg(feature = "zstd")]
    Zstd(Box<zstd::stream::raw::Decoder<'static>>),
    #[cfg(all(feature = "zlib", not(feature = "zstd")))]
    Zlib { stream: Box<flate2::Decompress>, pending: Vec<u8> },
    #[cfg(not(any(feature = "zlib", feature = "zstd")))]
    None,
}

#[cfg(feature = "gateway")]
impl Inflater {
    #[cfg(feature = "zstd")]
    const COMPRESSION_TYPE: Option<&'static str> = Some("zstd-stream");
    #[cfg(all(feature = "zlib", not(feature = "zstd")))]
    const COMPRESSION_TYPE: Option<&'static str> = Some("zlib-stream");
    #[cfg(not(any(feature = "zlib", feature = "zstd")))]
    const COMPRESSION_TYPE: Option<&'static str> = None;

    fn new() -> Result<Self> {
        #[cfg(feature = "zstd")]
        return Ok(Self::Zstd(Box::new(zstd::stream::raw::Decoder::new()?)));
        #[cfg(all(feature = "zlib", not(feature = "zstd")))]
        return Ok(Self::Zlib { stream: Box::new(flate2::Decompress::new(true)), pending: Vec::new() });
        #[cfg(not(any(feature = "zlib", feature = "zstd")))]
        return Ok(Self::None);
    }

    /// Appends the decompressed data to `out`. Returns false if the message is not complete yet.
    fn inflate(&mut self, data: &[u8], out: &mut Vec<u8>) -> Result<bool> {
        match self {
            #[cfg(feature = "zstd")]
            Self::Zstd(decoder) => {
                use zstd::stream::raw::{InBuffer, Operation, OutBuffer};
                let mut input = InBuffer::around(data);
                let mut chunk = [0u8; 16 * 1024];
                loop {
                    let mut output = OutBuffer::around(&mut chunk[..]);
                    decoder.run(&mut input, &mut output)?;
                    let written = output.pos();
                    out.extend_from_slice(&chunk[..written]);
                    if input.pos() == data.len() && written < chunk.len() {
                        return Ok(true);
                    }
                }
            }
            #[cfg(all(feature = "zlib", not(feature = "zstd")))]
            Self::Zlib { stream, pending } => {
                let complete = data.ends_with(&[0, 0, 0xFF, 0xFF]);
                if !complete || !pending.is_empty() {
                    pending.extend_from_slice(data);
                }
                if !complete {
                    return Ok(false);
                }
                let input: &[u8] = if pending.is_empty() { data } else { pending };
                let mut read = 0;
                while read < input.len() {
                    out.reserve((input.len() - read).saturating_mul(4).max(1024));
                    let before = (stream.total_in(), out.len());
                    stream.decompress_vec(&input[read..], out, flate2::FlushDecompress::Sync)?;
                    read += (stream.total_in() - before.0) as usize;
                    if stream.total_in() == before.0 && out.len() == before.1 {
                        return Err(Error::InvalidData("The gateway sent a broken zlib stream".into()));
                    }
                }
                // Output can lag behind when the buffer filled up exactly at the end of the input.
                while out.len() == out.capacity() {
                    out.reserve(4096);
                    let before = out.len();
                    let _ = stream.decompress_vec(&[], out, flate2::FlushDecompress::Sync)?;
                    if out.len() == before {
                        break;
                    }
                }
                *pending = Vec::new();
                Ok(true)
            }
            #[cfg(not(any(feature = "zlib", feature = "zstd")))]
            Self::None => {
                out.extend_from_slice(data);
                Ok(true)
            }
        }
    }
}

/// Discord allows 120 commands per minute. 110 leaves room for heartbeats.
pub(crate) struct GatewayRatelimiter {
    max: u32,
    remaining: u32,
    window: Option<Instant>,
    per: Duration,
}

impl GatewayRatelimiter {
    fn new(max: u32, per: Duration) -> Self {
        Self { max, remaining: max, window: None, per }
    }

    fn expired(&self) -> bool {
        self.window.is_none_or(|window| window.elapsed() > self.per)
    }

    pub(crate) fn is_ratelimited(&self) -> bool {
        !self.expired() && self.remaining == 0
    }

    /// Takes a slot, or returns how long to wait for one.
    fn take(&mut self) -> Option<Duration> {
        if self.expired() {
            self.remaining = self.max;
            self.window = Some(Instant::now());
        }
        if self.remaining == 0 {
            return Some(self.per.saturating_sub(self.window.map_or(Duration::ZERO, |w| w.elapsed())));
        }
        self.remaining -= 1;
        None
    }
}

/// A gateway connection as the rest of the library sees it. It outlives reconnects.
pub(crate) struct Shard {
    pub(crate) id: Option<u16>,
    commands: mpsc::Sender<String>,
    /// Taken by the running connection and given back when it ends.
    queue: Mutex<Option<mpsc::Receiver<String>>>,
    latency: AtomicU64,
    limiter: Mutex<GatewayRatelimiter>,
    /// Whether there is a connection that has identified or resumed.
    pub(crate) open: watch::Sender<bool>,
    /// False while the shard was disconnected by hand.
    pub(crate) wanted: watch::Sender<bool>,
}

impl Shard {
    pub(crate) fn new(id: Option<u16>) -> Arc<Self> {
        let (commands, queue) = mpsc::channel(256);
        Arc::new(Self {
            id,
            commands,
            queue: Mutex::new(Some(queue)),
            latency: AtomicU64::new(f64::INFINITY.to_bits()),
            limiter: Mutex::new(GatewayRatelimiter::new(110, Duration::from_secs(60))),
            open: watch::Sender::new(false),
            wanted: watch::Sender::new(true),
        })
    }

    /// Seconds between the last heartbeat and its acknowledgement; infinite before the first one.
    pub(crate) fn latency(&self) -> f64 {
        f64::from_bits(self.latency.load(Ordering::Relaxed))
    }

    pub(crate) fn is_ws_ratelimited(&self) -> bool {
        self.limiter.lock().is_ratelimited()
    }

    /// Receivers only see real changes, so that a failed attempt does not look like a connection.
    fn set_open(&self, open: bool) {
        self.open.send_if_modified(|current| std::mem::replace(current, open) != open);
    }

    /// Queues a command. Waits if the queue is full.
    pub(crate) async fn send(&self, payload: &serde_json::Value) -> Result<()> {
        let closed = |_| Error::client("The gateway connection is closed");
        self.commands.send(payload.to_string()).await.map_err(closed)
    }

    fn name(&self) -> String {
        self.id.map_or_else(|| "None".to_owned(), |id| id.to_string())
    }
}

/// What is needed to pick up where a connection left off.
#[derive(Clone, Debug, Default)]
pub(crate) struct Session {
    pub(crate) id: Option<String>,
    pub(crate) sequence: Option<u64>,
    /// Where to resume, if Discord said so.
    pub(crate) gateway: Option<String>,
}

/// Why a connection ended, when it should be opened again right away.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Exit {
    /// Reconnect, and resume if possible.
    Reconnect { resume: bool },
    /// The shard was disconnected by hand.
    Disconnected,
    /// The client was closed.
    Shutdown,
}

#[cfg(feature = "gateway")]
#[derive(Deserialize)]
struct Payload<'a> {
    op: u8,
    #[serde(default)]
    s: Option<u64>,
    #[serde(default, borrow)]
    t: Option<Cow<'a, str>>,
    #[serde(default, borrow)]
    d: Option<&'a RawValue>,
}

#[cfg(feature = "gateway")]
struct Connection<'a> {
    state: &'a State,
    shard: &'a Arc<Shard>,
    session: &'a mut Session,
    socket: WebSocket,
    debug: bool,
    last_send: Instant,
    last_recv: Instant,
    heartbeat: Option<tokio::time::Interval>,
}

#[cfg(feature = "gateway")]
/// Connects and processes events until the connection ends.
pub(crate) async fn run(
    state: &State,
    shard: &Arc<Shard>,
    session: &mut Session,
    resume: bool,
    initial: bool,
) -> Result<Exit> {
    let (default_url, timeout, debug) = {
        let options = state.options.read();
        (options.gateway_url.clone(), options.heartbeat_timeout, options.enable_debug_events)
    };
    let mut closed = state.closed.subscribe();
    let mut wanted = shard.wanted.subscribe();
    let connect_timeout = *state.shards.connect_timeout.read();
    let base = session.gateway.as_ref().filter(|_| resume).unwrap_or(&default_url);
    let mut url =
        format!("{}/?v={}&encoding=json", base.trim_end_matches('/'), crate::http::INTERNAL_API_VERSION);
    if let Some(compression) = Inflater::COMPRESSION_TYPE {
        url.push_str("&compress=");
        url.push_str(compression);
    }
    let http = state.http.options();
    let proxy = http.proxy.map(|url| (url, http.proxy_auth));
    let connect = tokio::time::timeout(connect_timeout, ws_connect(&url, proxy));
    let socket = tokio::select! {
        socket = connect => socket??,
        _ = closed.wait_for(|closed| *closed) => return Ok(Exit::Shutdown),
    };
    log::debug!("Created websocket connected to {base}");

    let now = Instant::now();
    let mut connection =
        Connection { state, shard, session, socket, debug, last_send: now, last_recv: now, heartbeat: None };
    let Some(mut queue) = shard.queue.lock().take() else {
        return Err(Error::client("This shard is already running"));
    };
    let result = tokio::select! {
        result = connection.poll(&mut queue, timeout, resume, initial) => result,
        _ = closed.wait_for(|closed| *closed) => Ok(Exit::Shutdown),
        _ = wanted.wait_for(|wanted| !*wanted) => Ok(Exit::Disconnected),
    };
    *shard.queue.lock() = Some(queue);
    let code = match &result {
        Ok(Exit::Shutdown | Exit::Disconnected | Exit::Reconnect { resume: false }) => 1000,
        // Anything but 1000 and 1001 keeps the session alive on Discord's side.
        _ => 4000,
    };
    let frame = CloseFrame { code: CloseCode::from(code), reason: "".into() };
    let _ = tokio::time::timeout(Duration::from_secs(5), connection.socket.close(Some(frame))).await;
    shard.set_open(false);
    result
}

#[cfg(feature = "gateway")]
impl Connection<'_> {
    async fn send_raw(&mut self, payload: String) -> Result<()> {
        if self.debug {
            self.state.dispatch::<events::SocketRawSend>(payload.clone());
        }
        self.socket.send(Frame::text(payload)).await?;
        Ok(())
    }

    async fn send_heartbeat(&mut self) -> Result<()> {
        log::debug!(
            "Keeping shard ID {} websocket alive with sequence {:?}.",
            self.shard.name(),
            self.session.sequence
        );
        self.last_send = Instant::now();
        self.send_raw(json!({ "op": HEARTBEAT, "d": self.session.sequence }).to_string()).await
    }

    async fn identify(&mut self, initial: bool) -> Result<()> {
        let count = *self.state.shards.shard_count.read();
        self.state.client().call_before_identify_hook(self.shard.id, initial).await?;
        let mut data = json!({
            "token": self.state.http.token().as_deref().unwrap_or_default(),
            "properties": {
                "os": std::env::consts::OS,
                "browser": env!("CARGO_PKG_NAME"),
                "device": env!("CARGO_PKG_NAME"),
            },
            "compress": false,
            "large_threshold": 250,
        });
        {
            let options = self.state.options.read();
            data["intents"] = options.intents.value().into();
            if let Some(presence) = options.presence() {
                data["presence"] = presence;
            }
        }
        if let (Some(id), Some(count)) = (self.shard.id, count) {
            data["shard"] = json!([id, count]);
        }
        self.send_limited(json!({ "op": IDENTIFY, "d": data }).to_string()).await?;
        log::debug!("Shard ID {} has sent the IDENTIFY payload.", self.shard.name());
        Ok(())
    }

    async fn resume(&mut self) -> Result<()> {
        let data = json!({
            "token": self.state.http.token().as_deref().unwrap_or_default(),
            "session_id": self.session.id,
            "seq": self.session.sequence,
        });
        self.send_limited(json!({ "op": RESUME, "d": data }).to_string()).await?;
        log::debug!("Shard ID {} has sent the RESUME payload.", self.shard.name());
        Ok(())
    }

    async fn send_limited(&mut self, payload: String) -> Result<()> {
        loop {
            let wait = self.shard.limiter.lock().take();
            let Some(wait) = wait else { return self.send_raw(payload).await };
            self.warn_limited(wait);
            tokio::time::sleep(wait).await;
        }
    }

    fn warn_limited(&self, wait: Duration) {
        log::warn!(
            "WebSocket in shard ID {} is ratelimited, waiting {:.2} seconds",
            self.shard.name(),
            wait.as_secs_f64()
        );
    }

    async fn poll(
        &mut self,
        queue: &mut mpsc::Receiver<String>,
        timeout: Duration,
        resume: bool,
        initial: bool,
    ) -> Result<Exit> {
        let mut inflater = Inflater::new()?;
        let mut buffer = Vec::new();
        let mut waiting: VecDeque<String> = VecDeque::new();
        let mut limited_until: Option<Instant> = None;
        loop {
            let heartbeat = async {
                match &mut self.heartbeat {
                    Some(interval) => drop(interval.tick().await),
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                frame = tokio::time::timeout(timeout, self.socket.next()) => {
                    let frame = match frame {
                        Ok(Some(Ok(frame))) => frame,
                        Ok(Some(Err(error))) => {
                            log::debug!("Received error {error}");
                            return Ok(Exit::Reconnect { resume: true });
                        }
                        Ok(None) => return Ok(Exit::Reconnect { resume: true }),
                        Err(_) => {
                            log::debug!("Timed out receiving packet. Attempting a reconnect.");
                            return Ok(Exit::Reconnect { resume: true });
                        }
                    };
                    let text: &str = match &frame {
                        Frame::Text(text) => text,
                        Frame::Binary(data) => {
                            if !inflater.inflate(data, &mut buffer)? {
                                continue;
                            }
                            std::str::from_utf8(&buffer)?
                        }
                        Frame::Close(close) => return self.handle_close(close.as_ref()),
                        _ => continue,
                    };
                    if let Some(exit) = self.received_message(text, resume, initial).await? {
                        return Ok(exit);
                    }
                    buffer.clear();
                    // One huge guild should not pin a huge buffer forever.
                    buffer.shrink_to(64 * 1024);
                }
                () = heartbeat => {
                    if self.last_recv.elapsed() > timeout {
                        log::warn!(
                            "Shard ID {} has stopped responding to the gateway. Closing and restarting.",
                            self.shard.name()
                        );
                        return Ok(Exit::Reconnect { resume: true });
                    }
                    self.send_heartbeat().await?;
                }
                // Commands wait until the session is up; until then they would be rejected.
                Some(command) = queue.recv(), if waiting.is_empty() && self.session.id.is_some() => {
                    waiting.push_back(command);
                }
                () = tokio::time::sleep_until(limited_until.unwrap_or_else(Instant::now)), if !waiting.is_empty() => {
                    let wait = self.shard.limiter.lock().take();
                    limited_until = wait.map(|wait| Instant::now() + wait);
                    if let Some(wait) = wait {
                        self.warn_limited(wait);
                    } else if let Some(command) = waiting.pop_front() {
                        self.send_raw(command).await?;
                    }
                }
            }
        }
    }

    fn handle_close(&self, frame: Option<&CloseFrame>) -> Result<Exit> {
        let code = frame.map_or(1006, |frame| u16::from(frame.code));
        // We never get here after closing the socket ourselves, so 1000 is Discord being improper.
        if matches!(code, 4004 | 4010..=4014) {
            log::debug!("Websocket closed with {code}, cannot reconnect.");
            let reason = frame.map(|frame| frame.reason.to_string()).unwrap_or_default();
            return Err(ConnectionClosed { code, reason, shard_id: self.shard.id }.into());
        }
        log::debug!("Websocket closed with {code}, attempting a reconnect.");
        Ok(Exit::Reconnect { resume: true })
    }

    async fn received_message(&mut self, text: &str, resume: bool, initial: bool) -> Result<Option<Exit>> {
        if self.debug {
            self.state.dispatch::<events::SocketRawReceive>(text.to_owned());
        }
        let payload: Payload<'_> = match serde_json::from_str(text) {
            Ok(payload) => payload,
            Err(error) => {
                log::error!("Shard ID {} received a malformed payload: {error}", self.shard.name());
                return Ok(None);
            }
        };
        self.last_recv = Instant::now();
        if let Some(sequence) = payload.s {
            self.session.sequence = Some(sequence);
        }
        let raw = payload.d.map_or("null", RawValue::get);
        match payload.op {
            DISPATCH => {
                let Some(event) = payload.t else { return Ok(None) };
                if self.state.dispatcher.is_wanted("socket_event_type") {
                    self.state.dispatch::<events::SocketEventType>(event.clone().into_owned());
                }
                self.received_dispatch(&event, raw);
            }
            RECONNECT => {
                log::debug!("Received RECONNECT opcode.");
                return Ok(Some(Exit::Reconnect { resume: true }));
            }
            HEARTBEAT_ACK => {
                let latency = self.last_send.elapsed().as_secs_f64();
                self.shard.latency.store(latency.to_bits(), Ordering::Relaxed);
                if latency > 10.0 {
                    log::warn!(
                        "Can't keep up, shard ID {} websocket is {latency:.1}s behind.",
                        self.shard.name()
                    );
                }
            }
            HEARTBEAT => self.send_heartbeat().await?,
            HELLO => {
                #[derive(Deserialize)]
                struct Hello {
                    heartbeat_interval: u64,
                }
                let hello: Hello = serde_json::from_str(raw)?;
                let period = Duration::from_millis(hello.heartbeat_interval.max(1));
                let mut interval = tokio::time::interval_at(Instant::now() + period, period);
                interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                self.heartbeat = Some(interval);
                self.send_heartbeat().await?;
                if resume && self.session.id.is_some() {
                    self.resume().await?;
                } else {
                    self.identify(initial).await?;
                }
                self.shard.set_open(true);
            }
            INVALIDATE_SESSION => {
                if raw.trim() == "true" {
                    return Ok(Some(Exit::Reconnect { resume: true }));
                }
                *self.session = Session::default();
                log::info!("Shard ID {} session has been invalidated.", self.shard.name());
                return Ok(Some(Exit::Reconnect { resume: false }));
            }
            op => log::warn!("Unknown OP code {op}."),
        }
        Ok(None)
    }

    fn received_dispatch(&mut self, event: &str, raw: &str) {
        match event {
            "READY" => {
                #[derive(Deserialize)]
                struct Ready {
                    session_id: String,
                    resume_gateway_url: Option<String>,
                }
                match serde_json::from_str::<Ready>(raw) {
                    Ok(ready) => {
                        log::info!(
                            "Shard ID {} has connected to Gateway (Session ID: {}).",
                            self.shard.name(),
                            ready.session_id
                        );
                        self.session.id = Some(ready.session_id);
                        self.session.gateway = ready.resume_gateway_url;
                    }
                    Err(error) => log::error!("READY did not contain a session: {error}"),
                }
            }
            "RESUMED" => log::info!(
                "Shard ID {} has successfully RESUMED session {}.",
                self.shard.name(),
                self.session.id.as_deref().unwrap_or("None")
            ),
            _ => {}
        }
        self.state.parse_event(self.shard, event, raw);
    }
}

#[cfg(all(test, feature = "gateway"))]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn the_limiter_allows_a_burst_then_waits() {
        let mut limiter = GatewayRatelimiter::new(2, Duration::from_secs(60));
        assert!(limiter.take().is_none() && limiter.take().is_none());
        assert!(limiter.is_ratelimited());
        assert_eq!(limiter.take(), Some(Duration::from_secs(60)));
        tokio::time::advance(Duration::from_secs(61)).await;
        assert!(!limiter.is_ratelimited());
        assert!(limiter.take().is_none());
    }

    #[cfg(all(feature = "zlib", not(feature = "zstd")))]
    #[test]
    fn zlib_messages_can_be_split_and_share_a_stream() {
        let mut encoder = flate2::Compress::new(flate2::Compression::default(), true);
        let mut inflater = Inflater::new().unwrap();
        for text in ["{\"op\":10}".to_owned(), "x".repeat(200_000), "end".to_owned()] {
            let mut packed = Vec::with_capacity(text.len() + 1024);
            encoder.compress_vec(text.as_bytes(), &mut packed, flate2::FlushCompress::Sync).unwrap();
            let (first, rest) = packed.split_at(packed.len() / 2);
            let mut out = Vec::new();
            assert!(!inflater.inflate(first, &mut out).unwrap());
            assert!(inflater.inflate(rest, &mut out).unwrap());
            assert_eq!(out, text.as_bytes());
        }
        assert!(inflater.inflate(&[1, 2, 3, 0, 0, 0xFF, 0xFF], &mut Vec::new()).is_err());
    }

    #[cfg(feature = "zstd")]
    #[test]
    fn zstd_messages_share_a_stream() {
        use std::io::Write;
        let mut encoder = zstd::stream::write::Encoder::new(Vec::new(), 3).unwrap();
        let mut inflater = Inflater::new().unwrap();
        for text in ["{\"op\":10}".to_owned(), "x".repeat(200_000), "end".to_owned()] {
            encoder.write_all(text.as_bytes()).unwrap();
            encoder.flush().unwrap();
            let packed = std::mem::take(encoder.get_mut());
            let mut out = Vec::new();
            assert!(inflater.inflate(&packed, &mut out).unwrap());
            assert_eq!(out, text.as_bytes());
        }
    }
}
