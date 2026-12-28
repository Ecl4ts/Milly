//! A fake Discord server: a REST API that records requests and answers as told, and a gateway that
//! the test drives by hand.

use std::collections::VecDeque;
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use http_body_util::{BodyExt, Full};
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message as Frame;
use tokio_tungstenite::tungstenite::handshake::server;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;

pub mod data;
pub mod voice;

/// How long anything may take before the test is considered stuck.
pub const PATIENCE: Duration = Duration::from_secs(20);

/// A request the library made.
#[derive(Clone, Debug)]
pub struct Request {
    pub method: String,
    /// The path without `/api/v10`.
    pub path: String,
    pub query: String,
    pub headers: hyper::HeaderMap,
    pub body: Bytes,
}

impl Request {
    /// The JSON body, or the `payload_json` part of a multipart body.
    pub fn json(&self) -> Value {
        if let Ok(value) = serde_json::from_slice(&self.body) {
            return value;
        }
        let part = self.parts().into_iter().find(|p| p.name == "payload_json");
        part.and_then(|p| serde_json::from_slice(&p.data).ok()).unwrap_or(Value::Null)
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name)?.to_str().ok()
    }

    /// The parts of a multipart body.
    pub fn parts(&self) -> Vec<Part> {
        let Some(boundary) = self.header("content-type").and_then(|t| t.split("boundary=").nth(1)) else {
            return Vec::new();
        };
        let marker = format!("--{}", boundary.trim_matches('"')).into_bytes();
        let mut parts = Vec::new();
        for chunk in split(&self.body, &marker) {
            let Some(end) = find(chunk, b"\r\n\r\n") else { continue };
            let head = String::from_utf8_lossy(&chunk[..end]).into_owned();
            let field = |key: &str| {
                let rest = head.split(&format!("{key}=\"")).nth(1)?;
                Some(rest.split('"').next()?.to_owned())
            };
            let data = &chunk[end + 4..];
            parts.push(Part {
                name: head
                    .split("; name=\"")
                    .nth(1)
                    .and_then(|r| r.split('"').next())
                    .unwrap_or_default()
                    .to_owned(),
                filename: field("filename"),
                data: data.strip_suffix(b"\r\n").unwrap_or(data).to_vec(),
            });
        }
        parts
    }
}

/// One part of a multipart body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub name: String,
    pub filename: Option<String>,
    pub data: Vec<u8>,
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn split<'a>(mut body: &'a [u8], marker: &[u8]) -> Vec<&'a [u8]> {
    let mut out = Vec::new();
    while let Some(at) = find(body, marker) {
        out.push(&body[..at]);
        body = &body[at + marker.len()..];
    }
    out
}

/// What the fake API answers.
#[derive(Clone, Debug)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Bytes,
}

impl Reply {
    pub fn json(value: Value) -> Self {
        let headers = vec![("content-type".into(), "application/json".into())];
        Self { status: 200, headers, body: value.to_string().into() }
    }
    pub fn empty() -> Self {
        Self { status: 204, headers: Vec::new(), body: Bytes::new() }
    }
    pub fn bytes(data: impl Into<Bytes>) -> Self {
        Self { status: 200, headers: Vec::new(), body: data.into() }
    }
    pub fn error(status: u16, code: i64, message: &str) -> Self {
        Self { status, ..Self::json(json!({ "code": code, "message": message })) }
    }
    /// A genuine Discord rate limit. Without the `Via` header it would look like a Cloudflare ban.
    pub fn rate_limited(retry_after: f64, global: bool) -> Self {
        let body =
            json!({ "message": "You are being rate limited.", "retry_after": retry_after, "global": global });
        Self { status: 429, ..Self::json(body) }.header("Via", "1.1 google")
    }
    pub fn status(mut self, status: u16) -> Self {
        self.status = status;
        self
    }
    pub fn header(mut self, name: &str, value: impl ToString) -> Self {
        self.headers.push((name.to_owned(), value.to_string()));
        self
    }
    /// Adds the rate limit headers of a bucket.
    pub fn bucket(self, hash: &str, limit: u32, remaining: u32, reset_after: f64) -> Self {
        self.header("X-RateLimit-Bucket", hash)
            .header("X-RateLimit-Limit", limit)
            .header("X-RateLimit-Remaining", remaining)
            .header("X-RateLimit-Reset-After", reset_after)
    }
}

type Responder = Box<dyn FnMut(&Request) -> Reply + Send>;

struct Route {
    method: String,
    pattern: String,
    respond: Responder,
}

#[derive(Default)]
struct Shared {
    routes: Mutex<Vec<Route>>,
    requests: Mutex<Vec<Request>>,
}

/// Whether a path fits a pattern such as `/channels/{id}/messages`.
fn fits(pattern: &str, path: &str) -> bool {
    let (mut a, mut b) = (pattern.split('/'), path.split('/'));
    loop {
        match (a.next(), b.next()) {
            (None, None) => return true,
            (Some(p), Some(s)) if p == s || (p.starts_with('{') && !s.is_empty()) => {}
            _ => return false,
        }
    }
}

/// The fake server. It stops when dropped.
pub struct Mock {
    shared: Arc<Shared>,
    http: std::net::SocketAddr,
    ws: std::net::SocketAddr,
    connections: tokio::sync::Mutex<mpsc::UnboundedReceiver<Gateway>>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
    seen: Mutex<usize>,
}

impl Drop for Mock {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

impl Mock {
    pub async fn start() -> Self {
        let shared = Arc::new(Shared::default());
        let http = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ws = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (http_addr, ws_addr) = (http.local_addr().unwrap(), ws.local_addr().unwrap());
        let (tx, connections) = mpsc::unbounded_channel();

        let state = shared.clone();
        let rest = tokio::spawn(async move {
            while let Ok((stream, _)) = http.accept().await {
                let state = state.clone();
                tokio::spawn(async move {
                    let service = service_fn(move |request| answer(state.clone(), request));
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
        });
        let gateway = tokio::spawn(async move {
            while let Ok((stream, _)) = ws.accept().await {
                let tx = tx.clone();
                tokio::spawn(async move {
                    if let Some(gateway) = Gateway::accept(stream).await {
                        let _ = tx.send(gateway);
                    }
                });
            }
        });

        let mock = Self {
            shared,
            http: http_addr,
            ws: ws_addr,
            connections: tokio::sync::Mutex::new(connections),
            tasks: vec![rest, gateway],
            seen: Mutex::new(0),
        };
        mock.on("GET", "/users/@me", |_| Reply::json(data::bot_user()));
        mock.on("GET", "/applications/@me", |_| Reply::json(data::application()));
        mock.on("GET", "/oauth2/applications/@me", |_| Reply::json(data::application()));
        let url = mock.gateway_url();
        mock.on("GET", "/gateway/bot", move |_| {
            let limit = json!({ "total": 1000, "remaining": 999, "reset_after": 0, "max_concurrency": 1 });
            Reply::json(json!({ "url": url, "shards": 1, "session_start_limit": limit }))
        });
        mock
    }

    /// The address to pass to `Client::api_base`.
    pub fn api_base(&self) -> String {
        format!("http://{}/api/v10", self.http)
    }

    /// The address to pass to `Client::gateway_url`.
    pub fn gateway_url(&self) -> String {
        format!("ws://{}", self.ws)
    }

    /// Answers requests to a path. `{x}` stands for any segment. The latest matching route wins.
    pub fn on(&self, method: &str, pattern: &str, respond: impl FnMut(&Request) -> Reply + Send + 'static) {
        let route =
            Route { method: method.to_owned(), pattern: pattern.to_owned(), respond: Box::new(respond) };
        self.shared.routes.lock().unwrap().push(route);
    }

    /// Answers with each reply in turn, then keeps repeating the last one.
    pub fn on_each(&self, method: &str, pattern: &str, replies: impl IntoIterator<Item = Reply>) {
        let mut replies: VecDeque<_> = replies.into_iter().collect();
        self.on(method, pattern, move |_| {
            if replies.len() > 1 { replies.pop_front().unwrap() } else { replies[0].clone() }
        });
    }

    /// Everything requested so far.
    pub fn requests(&self) -> Vec<Request> {
        self.shared.requests.lock().unwrap().clone()
    }

    /// The requests so far to one path pattern.
    pub fn requests_to(&self, method: &str, pattern: &str) -> Vec<Request> {
        self.requests().into_iter().filter(|r| r.method == method && fits(pattern, &r.path)).collect()
    }

    /// Waits for the next request to a path, skipping others.
    pub async fn expect(&self, method: &str, pattern: &str) -> Request {
        let search = async {
            loop {
                {
                    let requests = self.shared.requests.lock().unwrap();
                    let mut seen = self.seen.lock().unwrap();
                    while *seen < requests.len() {
                        let request = &requests[*seen];
                        *seen += 1;
                        if request.method == method && fits(pattern, &request.path) {
                            return request.clone();
                        }
                    }
                }
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        };
        match tokio::time::timeout(PATIENCE, search).await {
            Ok(request) => request,
            Err(_) => panic!("no {method} {pattern}; got {:?}", self.summary()),
        }
    }

    fn summary(&self) -> Vec<String> {
        self.requests().iter().map(|r| format!("{} {}", r.method, r.path)).collect()
    }

    /// Waits for the library to connect to the gateway.
    pub async fn gateway(&self) -> Gateway {
        let mut connections = self.connections.lock().await;
        tokio::time::timeout(PATIENCE, connections.recv()).await.expect("no gateway connection").unwrap()
    }

    /// Waits for a connection and goes through HELLO, IDENTIFY and READY. The guilds are sent in full.
    pub async fn session(&self, guilds: Vec<Value>) -> Gateway {
        let mut gateway = self.gateway().await;
        gateway.hello(45_000).await;
        gateway.identify = gateway.expect_op(2).await["d"].clone();
        gateway.ready(&guilds).await;
        gateway
    }
}

async fn answer(
    shared: Arc<Shared>,
    request: hyper::Request<hyper::body::Incoming>,
) -> Result<hyper::Response<Full<Bytes>>, std::convert::Infallible> {
    let (parts, body) = request.into_parts();
    let path = parts.uri.path();
    let request = Request {
        method: parts.method.to_string(),
        path: path.strip_prefix("/api/v10").unwrap_or(path).to_owned(),
        query: parts.uri.query().unwrap_or_default().to_owned(),
        headers: parts.headers,
        body: body.collect().await.map(|b| b.to_bytes()).unwrap_or_default(),
    };
    let reply = {
        let mut routes = shared.routes.lock().unwrap();
        let route =
            routes.iter_mut().rev().find(|r| r.method == request.method && fits(&r.pattern, &request.path));
        match route {
            Some(route) => (route.respond)(&request),
            None => Reply::error(404, 0, &format!("mock: no route for {} {}", request.method, request.path)),
        }
    };
    shared.requests.lock().unwrap().push(request);
    let mut response = hyper::Response::builder().status(reply.status);
    for (name, value) in &reply.headers {
        response = response.header(name, value);
    }
    Ok(response.body(Full::new(reply.body)).unwrap())
}

enum Deflater {
    None,
    Zlib(Box<flate2::Compress>),
    Zstd(Box<zstd::stream::write::Encoder<'static, Vec<u8>>>),
}

/// One connection to the fake gateway.
pub struct Gateway {
    socket: WebSocketStream<TcpStream>,
    deflater: Deflater,
    pub sequence: u64,
    /// The query string of the connection.
    pub query: String,
    /// The IDENTIFY data, once received by [`Mock::session`].
    pub identify: Value,
}

impl Gateway {
    async fn accept(stream: TcpStream) -> Option<Self> {
        let mut query = String::new();
        #[allow(clippy::result_large_err)] // the signature is given by tungstenite
        let callback = |request: &server::Request, response: server::Response| {
            query = request.uri().query().unwrap_or_default().to_owned();
            Ok(response)
        };
        let socket = tokio_tungstenite::accept_hdr_async(stream, callback).await.ok()?;
        let deflater = if query.contains("compress=zlib-stream") {
            Deflater::Zlib(Box::new(flate2::Compress::new(flate2::Compression::fast(), true)))
        } else if query.contains("compress=zstd-stream") {
            Deflater::Zstd(Box::new(zstd::stream::write::Encoder::new(Vec::new(), 1).ok()?))
        } else {
            Deflater::None
        };
        Some(Self { socket, deflater, sequence: 0, query, identify: Value::Null })
    }

    /// Sends text as it is, which does not have to be valid JSON.
    pub async fn send_text(&mut self, text: &str) {
        let frame = match &mut self.deflater {
            Deflater::None => Frame::text(text.to_owned()),
            Deflater::Zlib(stream) => {
                let mut out = Vec::with_capacity(text.len() + 1024);
                stream.compress_vec(text.as_bytes(), &mut out, flate2::FlushCompress::Sync).unwrap();
                assert!(out.ends_with(&[0, 0, 0xFF, 0xFF]), "the output buffer was too small");
                Frame::binary(out)
            }
            Deflater::Zstd(encoder) => {
                encoder.write_all(text.as_bytes()).unwrap();
                encoder.flush().unwrap();
                Frame::binary(std::mem::take(encoder.get_mut()))
            }
        };
        self.socket.send(frame).await.unwrap();
    }

    pub async fn send(&mut self, payload: Value) {
        self.send_text(&payload.to_string()).await;
    }

    /// Sends a DISPATCH event with the next sequence number.
    pub async fn event(&mut self, name: &str, data: Value) {
        self.sequence += 1;
        self.send(json!({ "op": 0, "s": self.sequence, "t": name, "d": data })).await;
    }

    pub async fn hello(&mut self, heartbeat_interval: u64) {
        self.send(json!({ "op": 10, "d": { "heartbeat_interval": heartbeat_interval } })).await;
    }

    /// Sends READY, then a GUILD_CREATE for each guild.
    pub async fn ready(&mut self, guilds: &[Value]) {
        self.send_ready(guilds).await;
        for guild in guilds {
            self.event("GUILD_CREATE", guild.clone()).await;
        }
    }

    /// Sends only READY, which lists the IDs of the guilds.
    pub async fn send_ready(&mut self, guilds: &[Value]) {
        let unavailable: Vec<_> =
            guilds.iter().map(|g| json!({ "id": g["id"], "unavailable": true })).collect();
        let ready = json!({
            "v": 10,
            "user": data::bot_user(),
            "guilds": unavailable,
            "session_id": "mock-session",
            "resume_gateway_url": format!("ws://{}", self.socket.get_ref().local_addr().unwrap()),
            "application": { "id": data::BOT_ID.to_string(), "flags": 0 },
        });
        self.event("READY", ready).await;
    }

    /// The next payload from the library. Heartbeats are acknowledged and skipped. `None` means
    /// that the connection was closed.
    pub async fn next(&mut self) -> Option<Value> {
        loop {
            let frame = tokio::time::timeout(PATIENCE, self.socket.next()).await.expect("nothing was sent");
            let payload: Value = match frame {
                Some(Ok(Frame::Text(text))) => serde_json::from_str(&text).expect("invalid JSON"),
                Some(Ok(Frame::Close(_)) | Err(_)) | None => return None,
                Some(Ok(_)) => continue,
            };
            if payload["op"] == 1 {
                self.send(json!({ "op": 11 })).await;
                continue;
            }
            return Some(payload);
        }
    }

    /// Waits for the library to close the connection and returns the close code, if there was one.
    pub async fn wait_closed(&mut self) -> Option<u16> {
        loop {
            match tokio::time::timeout(PATIENCE, self.socket.next()).await.expect("not closed") {
                Some(Ok(Frame::Close(frame))) => return frame.map(|f| f.code.into()),
                Some(Ok(_)) => {}
                Some(Err(_)) | None => return None,
            }
        }
    }

    /// The next payload, which must have this op code.
    pub async fn expect_op(&mut self, op: u8) -> Value {
        let payload = self.next().await.expect("the connection was closed");
        assert_eq!(payload["op"], op, "unexpected payload {payload}");
        payload
    }

    pub async fn close(mut self, code: u16) {
        let _ = self.socket.close(Some(CloseFrame { code: code.into(), reason: "".into() })).await;
    }

    /// Breaks the connection without a goodbye.
    pub fn abort(self) {
        drop(self);
    }
}
