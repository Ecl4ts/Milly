//! The HTTP client: routes, rate limits and retries.

use std::collections::{HashMap, VecDeque};
use std::fmt::{Display, Write as _};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use bytes::Bytes;
use reqwest::Method;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue};
use serde::de::{DeserializeOwned, IgnoredAny};
use serde_json::Value;
use tokio::sync::{Notify, oneshot};
use tokio::time::Instant;

use crate::attachment::AttachmentOrFile;
use crate::errors::{Error, HTTPException, RateLimited, Response, Result};
use crate::file::File;
use crate::internal::{JsonMap, Mutex, RwLock, id_strings};

/// The API version the library speaks.
pub const INTERNAL_API_VERSION: u8 = 10;
pub(crate) const DEFAULT_BASE: &str = "https://discord.com/api/v10";
pub(crate) const USER_AGENT: &str = concat!(
    "DiscordBot (https://crates.io/crates/",
    env!("CARGO_PKG_NAME"),
    ", ",
    env!("CARGO_PKG_VERSION"),
    ")"
);

/// Shared by HTTP and WebSocket connections. Uses the operating system's certificates.
pub(crate) fn tls_config() -> Result<Arc<rustls::ClientConfig>> {
    static CONFIG: LazyLock<Result<Arc<rustls::ClientConfig>, String>> = LazyLock::new(|| {
        use rustls_platform_verifier::BuilderVerifierExt;
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .and_then(BuilderVerifierExt::with_platform_verifier)
            .map_err(|e| e.to_string())?
            .with_no_client_auth();
        Ok(Arc::new(config))
    });
    CONFIG.clone().map_err(|e| Error::client(format!("Could not set up TLS: {e}")))
}

/// Percent-encodes everything outside the unreserved set, like `urllib.parse.quote(value, safe=safe)`.
pub(crate) fn quote(value: &str, safe: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"_.-~".contains(&byte) || safe.as_bytes().contains(&byte) {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// An endpoint with its parameters filled in.
#[derive(Clone, Debug)]
pub(crate) struct Route {
    method: Method,
    /// The path template. It identifies the route and, unlike the final URL, never holds secrets.
    template: &'static str,
    path: String,
    major: String,
    /// Tells apart sub rate limits that Discord does not expose.
    pub(crate) metadata: Option<&'static str>,
}

impl Route {
    pub(crate) fn new(method: Method, template: &'static str) -> Self {
        Self { method, template, path: template.to_owned(), major: String::new(), metadata: None }
    }

    pub(crate) fn param(&mut self, name: &str, value: &dyn Display) {
        let value = value.to_string();
        self.path = self.path.replace(&format!("{{{name}}}"), &quote(&value, "@"));
        if matches!(name, "channel_id" | "guild_id" | "webhook_id" | "webhook_token") {
            if !self.major.is_empty() {
                self.major.push('+');
            }
            self.major.push_str(&value);
        }
    }

    fn key(&self) -> String {
        match self.metadata {
            Some(metadata) => format!("{} {}:{metadata}", self.method, self.template),
            None => format!("{} {}", self.method, self.template),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) enum Body {
    #[default]
    None,
    Json(Value),
    /// `payload_json` plus `files[n]`.
    Multipart(Value, Vec<File>),
    /// Plain form fields plus one file, used by guild stickers.
    Form(Vec<(&'static str, String)>, File),
}

impl From<JsonMap> for Body {
    fn from(map: JsonMap) -> Self {
        Self::Json(map.into())
    }
}
impl From<Value> for Body {
    fn from(value: Value) -> Self {
        Self::Json(value)
    }
}

/// What a request is authorised with.
enum Auth {
    /// The token of the client, if it has one.
    Client,
    None,
    Token(Arc<str>),
}

/// A request that has not been sent yet.
pub(crate) struct Request {
    route: Route,
    body: Body,
    query: Vec<(&'static str, String)>,
    reason: Option<String>,
    auth: Auth,
}

impl From<Route> for Request {
    fn from(route: Route) -> Self {
        Self { route, body: Body::None, query: Vec::new(), reason: None, auth: Auth::Client }
    }
}

impl Route {
    pub(crate) fn body(self, body: impl Into<Body>) -> Request {
        Request::from(self).body(body)
    }
    pub(crate) fn query(self, name: &'static str, value: impl Display) -> Request {
        Request::from(self).query(name, value)
    }
    pub(crate) fn reason(self, reason: Option<String>) -> Request {
        Request::from(self).reason(reason)
    }
}

impl Request {
    pub(crate) fn body(mut self, body: impl Into<Body>) -> Self {
        self.body = body.into();
        self
    }
    pub(crate) fn query(mut self, name: &'static str, value: impl Display) -> Self {
        self.query.push((name, value.to_string()));
        self
    }
    pub(crate) fn opt_query(self, name: &'static str, value: Option<impl Display>) -> Self {
        match value {
            Some(value) => self.query(name, value),
            None => self,
        }
    }
    /// The text for the server's audit log.
    pub(crate) fn reason(mut self, reason: Option<String>) -> Self {
        self.reason = reason;
        self
    }
    /// Sends the request without the bot token, for endpoints authorised by a webhook or interaction token.
    pub(crate) fn no_auth(mut self) -> Self {
        self.auth = Auth::None;
        self
    }
    /// Sends the request with another bot's token.
    pub(crate) fn auth(mut self, token: Arc<str>) -> Self {
        self.auth = Auth::Token(token);
        self
    }
}

/// One rate limit bucket.
///
/// It resembles a semaphore, but knows when the window ends and how many tokens are left, so that
/// requests to one route can run concurrently instead of queueing behind each other.
struct Ratelimit {
    state: Mutex<BucketState>,
    /// Held by whichever task is sleeping until the window resets. Only one should.
    sleeping: tokio::sync::Mutex<()>,
    max_timeout: Option<f64>,
}

struct BucketState {
    limit: i64,
    remaining: i64,
    outgoing: i64,
    reset_after: f64,
    expires: Option<Instant>,
    dirty: bool,
    last_request: Instant,
    pending: VecDeque<oneshot::Sender<Result<(), RateLimited>>>,
}

impl BucketState {
    fn reset(&mut self) {
        self.remaining = self.limit - self.outgoing;
        self.expires = None;
        self.reset_after = 0.0;
        self.dirty = false;
    }

    fn wake(&mut self, count: i64, error: Option<RateLimited>) {
        let mut awoken = 0;
        while let Some(waiter) = self.pending.pop_front() {
            // Waiters that gave up do not count.
            if waiter.send(error.map_or(Ok(()), Err)).is_ok() {
                awoken += 1;
            }
            if awoken >= count {
                break;
            }
        }
    }
}

fn header<T: std::str::FromStr>(headers: &HeaderMap, name: &str) -> Option<T> {
    headers.get(name)?.to_str().ok()?.parse().ok()
}

fn seconds(value: f64) -> Duration {
    Duration::try_from_secs_f64(value).unwrap_or(Duration::ZERO)
}

impl Ratelimit {
    fn new(max_timeout: Option<f64>) -> Self {
        Self {
            state: Mutex::new(BucketState {
                limit: 1,
                remaining: 1,
                outgoing: 0,
                reset_after: 0.0,
                expires: None,
                dirty: false,
                last_request: Instant::now(),
                pending: VecDeque::new(),
            }),
            sleeping: tokio::sync::Mutex::new(()),
            max_timeout,
        }
    }

    /// Learns from the response headers. Returns whether the bucket is now exhausted.
    fn update(&self, headers: &HeaderMap, use_clock: bool) -> bool {
        let mut state = self.state.lock();
        state.limit = header(headers, "X-Ratelimit-Limit").unwrap_or(1);
        let remaining = header(headers, "X-Ratelimit-Remaining").unwrap_or(0);
        if state.dirty {
            state.remaining = remaining.min(state.limit - state.outgoing);
        } else {
            state.remaining = remaining;
            state.dirty = true;
        }
        let reset_after =
            header::<f64>(headers, "X-Ratelimit-Reset-After").filter(|_| !use_clock).or_else(|| {
                let reset = header::<f64>(headers, "X-Ratelimit-Reset")?;
                Some(reset - chrono::Utc::now().timestamp_micros() as f64 / 1e6)
            });
        state.reset_after = reset_after.unwrap_or(0.0).max(0.0);
        state.expires = Some(Instant::now() + seconds(state.reset_after));
        state.remaining == 0
    }

    /// Sleeps until the window ends, then lets waiting requests through.
    async fn refresh(&self) {
        let reset_after = self.state.lock().reset_after;
        let error = self
            .max_timeout
            .filter(|max| reset_after > *max)
            .map(|_| RateLimited { retry_after: reset_after });
        {
            let _guard = self.sleeping.lock().await;
            if error.is_none() {
                // Read again: whoever held the lock before us may have reset the window already.
                let reset_after = self.state.lock().reset_after;
                tokio::time::sleep(seconds(reset_after)).await;
            }
        }
        let mut state = self.state.lock();
        state.reset();
        let remaining = state.remaining;
        state.wake(remaining, error);
    }

    fn is_inactive(&self) -> bool {
        let state = self.state.lock();
        state.last_request.elapsed() >= Duration::from_secs(300)
            && state.outgoing == 0
            && state.pending.is_empty()
    }

    async fn acquire(self: &Arc<Self>) -> Result<Permit, RateLimited> {
        {
            let mut state = self.state.lock();
            let now = Instant::now();
            state.last_request = now;
            if state.expires.is_some_and(|expires| now > expires) {
                state.reset();
            }
            // Fail early if the wait is already known to be too long.
            if let (Some(max), Some(expires)) = (self.max_timeout, state.expires) {
                let retry_after = expires.saturating_duration_since(now).as_secs_f64();
                if retry_after > max {
                    return Err(RateLimited { retry_after });
                }
            }
        }
        loop {
            let mut waiter = {
                let mut state = self.state.lock();
                if state.remaining > 0 {
                    state.remaining -= 1;
                    state.outgoing += 1;
                    return Ok(Permit(self.clone()));
                }
                let (tx, rx) = oneshot::channel();
                state.pending.push_back(tx);
                Waiter { rx, limit: self, armed: true }
            };
            loop {
                let expires = self.state.lock().expires;
                // 30 seconds matches the smallest allowed max_ratelimit_timeout.
                let wait =
                    expires.map_or(Duration::from_secs(30), |e| e.saturating_duration_since(Instant::now()));
                match tokio::time::timeout(wait, &mut waiter.rx).await {
                    Ok(result) => {
                        waiter.armed = false;
                        result.unwrap_or(Ok(()))?;
                        break;
                    }
                    Err(_) => self.refresh().await,
                }
            }
        }
    }
}

/// Hands a wake-up on to the next request if this one is cancelled after being woken.
struct Waiter<'a> {
    rx: oneshot::Receiver<Result<(), RateLimited>>,
    limit: &'a Ratelimit,
    armed: bool,
}

impl Drop for Waiter<'_> {
    fn drop(&mut self) {
        if self.armed && matches!(self.rx.try_recv(), Ok(Ok(()))) {
            self.limit.state.lock().wake(1, None);
        }
    }
}

/// A slot in a bucket for one request in flight.
struct Permit(Arc<Ratelimit>);

impl Drop for Permit {
    fn drop(&mut self) {
        let tokens = {
            let mut state = self.0.state.lock();
            state.outgoing -= 1;
            state.remaining - state.outgoing
        };
        if self.0.sleeping.try_lock().is_err() {
            return;
        }
        if tokens <= 0 {
            // discord.py makes the caller wait for the window here. Doing it in the background gives
            // the same throughput while returning the response straight away.
            if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                let limit = self.0.clone();
                runtime.spawn(async move { limit.refresh().await });
            }
        } else {
            let mut state = self.0.state.lock();
            let reset_after = state.reset_after;
            let error = self
                .0
                .max_timeout
                .filter(|max| reset_after > *max)
                .map(|_| RateLimited { retry_after: reset_after });
            state.wake(tokens, error);
        }
    }
}

#[derive(Default)]
struct GlobalLimit {
    closed: AtomicBool,
    opened: Notify,
}

impl GlobalLimit {
    async fn wait(&self) {
        loop {
            let opened = self.opened.notified();
            if !self.closed.load(Ordering::Acquire) {
                return;
            }
            opened.await;
        }
    }
    fn set(&self, closed: bool) {
        self.closed.store(closed, Ordering::Release);
        if !closed {
            self.opened.notify_waiters();
        }
    }
}

/// Settings for [`HTTPClient`]; see the methods of the same names on `Client`.
#[derive(Clone, Debug)]
pub(crate) struct HTTPOptions {
    pub(crate) base: String,
    pub(crate) proxy: Option<String>,
    pub(crate) proxy_auth: Option<(String, String)>,
    pub(crate) use_clock: bool,
    pub(crate) max_ratelimit_timeout: Option<f64>,
}

impl Default for HTTPOptions {
    fn default() -> Self {
        Self {
            base: DEFAULT_BASE.to_owned(),
            proxy: None,
            proxy_auth: None,
            use_clock: false,
            max_ratelimit_timeout: None,
        }
    }
}

struct Inner {
    options: RwLock<HTTPOptions>,
    /// Created on first use, so that options can still be changed after the client is created.
    ///
    /// Holds a `reqwest::Client`. Its type is erased because it is nested so deeply that checking whether a
    /// model is `Send` would otherwise hit the recursion limit, here and in the crates of users.
    session: Mutex<Option<Arc<dyn std::any::Any + Send + Sync>>>,
    token: RwLock<Option<Arc<str>>>,
    bucket_hashes: Mutex<HashMap<String, String>>,
    /// Keyed by bucket hash (or route, until the hash is known) and major parameters.
    buckets: Mutex<HashMap<String, Arc<Ratelimit>>>,
    global: GlobalLimit,
}

/// Sends requests to the Discord API. Cloning is cheap.
#[derive(Clone)]
pub struct HTTPClient(Arc<Inner>);

impl std::fmt::Debug for HTTPClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HTTPClient").finish_non_exhaustive()
    }
}

impl HTTPClient {
    pub(crate) fn new(options: HTTPOptions) -> Self {
        Self(Arc::new(Inner {
            options: RwLock::new(options),
            session: Mutex::new(None),
            token: RwLock::new(None),
            bucket_hashes: Mutex::default(),
            buckets: Mutex::default(),
            global: GlobalLimit::default(),
        }))
    }

    pub(crate) fn options(&self) -> HTTPOptions {
        self.0.options.read().clone()
    }

    pub(crate) fn configure(&self, change: impl FnOnce(&mut HTTPOptions)) {
        change(&mut self.0.options.write());
        *self.0.session.lock() = None;
    }

    pub(crate) fn token(&self) -> Option<Arc<str>> {
        self.0.token.read().clone()
    }

    pub(crate) fn set_token(&self, token: Option<&str>) {
        *self.0.token.write() = token.map(Arc::from);
    }

    fn session(&self) -> Result<reqwest::Client> {
        let mut session = self.0.session.lock();
        if let Some(session) = session.as_ref().and_then(|s| s.downcast_ref::<reqwest::Client>()) {
            return Ok(session.clone());
        }
        let options = self.0.options.read();
        let mut builder = reqwest::Client::builder()
            .tls_backend_preconfigured((*tls_config()?).clone())
            .user_agent(USER_AGENT)
            .redirect(reqwest::redirect::Policy::limited(10));
        if let Some(url) = &options.proxy {
            let mut proxy = reqwest::Proxy::all(url)?;
            if let Some((user, password)) = &options.proxy_auth {
                proxy = proxy.basic_auth(user, password);
            }
            builder = builder.proxy(proxy);
        }
        let client = builder.build()?;
        *session = Some(Arc::new(client.clone()));
        Ok(client)
    }

    fn bucket(&self, key: &str) -> Arc<Ratelimit> {
        let mut buckets = self.0.buckets.lock();
        if let Some(bucket) = buckets.get(key) {
            return bucket.clone();
        }
        if buckets.len() >= 256 {
            buckets.retain(|_, bucket| !bucket.is_inactive());
        }
        let max_timeout = self.0.options.read().max_ratelimit_timeout.map(|max| max.max(30.0));
        let bucket = Arc::new(Ratelimit::new(max_timeout));
        buckets.insert(key.to_owned(), bucket.clone());
        bucket
    }

    /// Sends a request and parses the response.
    pub(crate) async fn request<T: DeserializeOwned>(&self, request: impl Into<Request>) -> Result<T> {
        let body = self.send(request.into()).await?;
        let text: &[u8] = if body.is_empty() { b"null" } else { &body };
        serde_json::from_slice(text)
            .map_err(|e| Error::InvalidData(format!("Could not parse a response: {e}")))
    }

    /// Sends a request and ignores what comes back.
    pub(crate) async fn execute(&self, request: impl Into<Request>) -> Result<()> {
        self.send(request.into()).await.map(drop)
    }

    async fn send(&self, request: Request) -> Result<Bytes> {
        let Request { route, body, query, reason, auth } = request;
        let route_key = route.key();
        let bucket_hash = self.0.bucket_hashes.lock().get(&route_key).cloned();
        let key = format!("{}:{}", bucket_hash.as_deref().unwrap_or(&route_key), route.major);
        let ratelimit = self.bucket(&key);

        let options = self.options();
        let mut headers = HeaderMap::new();
        let token = match auth {
            Auth::Client => self.token(),
            Auth::None => None,
            Auth::Token(token) => Some(token),
        };
        if let Some(token) = token {
            let mut value = HeaderValue::try_from(format!("Bot {token}"))?;
            value.set_sensitive(true);
            headers.insert(AUTHORIZATION, value);
        }
        if let Some(reason) = reason.filter(|reason| !reason.is_empty()) {
            headers.insert("X-Audit-Log-Reason", HeaderValue::try_from(quote(&reason, "/ "))?);
        }
        let mut url = reqwest::Url::parse(&format!("{}{}", options.base, route.path))?;
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(&query);
        }

        self.0.global.wait().await;
        let permit = ratelimit.acquire().await?;
        let session = self.session()?;
        let mut last: Option<HTTPException> = None;
        for tries in 0..5u64 {
            let mut builder = session.request(route.method.clone(), url.clone()).headers(headers.clone());
            match &body {
                Body::None => {}
                Body::Json(json) => {
                    builder =
                        builder.header(CONTENT_TYPE, "application/json").body(serde_json::to_vec(json)?);
                }
                Body::Multipart(json, files) => {
                    let mut form =
                        reqwest::multipart::Form::new().text("payload_json", serde_json::to_string(json)?);
                    for (index, file) in files.iter().enumerate() {
                        form = form.part(format!("files[{index}]"), file.part().await?);
                    }
                    builder = builder.multipart(form);
                }
                Body::Form(fields, file) => {
                    let mut form = reqwest::multipart::Form::new();
                    for (name, value) in fields {
                        form = form.text(*name, value.clone());
                    }
                    // Discord checks the type of a sticker, so it has to be right.
                    let data = file.read().await?;
                    let mime = crate::utils::image_mime_type(&data).unwrap_or(match data.first() {
                        Some(b'{') => "application/json",
                        _ => "application/octet-stream",
                    });
                    let length = data.len() as u64;
                    let part = reqwest::multipart::Part::stream_with_length(data, length);
                    let part = part.file_name(file.filename()).mime_str(mime)?;
                    builder = builder.multipart(form.part("file", part));
                }
            }

            let response = match builder.send().await {
                Ok(response) => response,
                Err(error) if tries < 4 && is_connection_reset(&error) => {
                    tokio::time::sleep(Duration::from_secs(1 + tries * 2)).await;
                    continue;
                }
                // The URL may contain a webhook or interaction token.
                Err(error) => return Err(error.without_url().into()),
            };
            let status = response.status();
            let headers = response.headers().clone();
            let data = response.bytes().await.map_err(reqwest::Error::without_url)?;
            log::debug!("{route_key} has returned {}", status.as_u16());

            if let Some(hash) = header::<String>(&headers, "X-Ratelimit-Bucket") {
                self.learn_bucket(&route, &route_key, &key, bucket_hash.as_deref(), hash, &ratelimit);
            }
            if headers.contains_key("X-Ratelimit-Remaining")
                && status.as_u16() != 429
                && ratelimit.update(&headers, options.use_clock)
            {
                log::debug!("A rate limit bucket ({key}) has been exhausted. Pre-emptively rate limiting...");
            }
            if status.is_success() {
                return Ok(data);
            }

            let exception = || {
                let reason = status.canonical_reason().unwrap_or_default().to_owned();
                let response = Response { status: status.as_u16(), reason, headers: headers.clone() };
                HTTPException::new(response, &String::from_utf8_lossy(&data))
            };
            match status.as_u16() {
                429 => {
                    let body = serde_json::from_slice::<Value>(&data).unwrap_or_default();
                    let retry_after = body.get("retry_after").and_then(Value::as_f64);
                    let Some(retry_after) = retry_after.filter(|_| headers.contains_key("Via")) else {
                        // Banned by Cloudflare more than likely.
                        return Err(exception().into_error());
                    };
                    if options.max_ratelimit_timeout.is_some_and(|max| retry_after > max.max(30.0)) {
                        log::warn!(
                            "We are being rate limited. {route_key} responded with 429. \
                             Timeout of {retry_after:.2} was too long, erroring instead."
                        );
                        return Err(Error::RateLimited(RateLimited { retry_after }));
                    }
                    log::warn!(
                        "We are being rate limited. {route_key} responded with 429. Retrying in {retry_after:.2} seconds."
                    );
                    let global = body.get("global").and_then(Value::as_bool).unwrap_or(false);
                    let _guard = global.then(|| {
                        log::warn!("Global rate limit has been hit. Retrying in {retry_after:.2} seconds.");
                        self.0.global.set(true);
                        // Reopens even if this request is cancelled while it sleeps.
                        GlobalGuard(&self.0.global)
                    });
                    last = Some(exception());
                    tokio::time::sleep(seconds(retry_after)).await;
                }
                500 | 502 | 504 | 524 => {
                    last = Some(exception());
                    tokio::time::sleep(Duration::from_secs(1 + tries * 2)).await;
                }
                _ => return Err(exception().into_error()),
            }
        }
        drop(permit);
        Err(last.map_or_else(|| Error::client("Ran out of retries"), HTTPException::into_error))
    }

    /// Remembers which bucket Discord says a route belongs to, so that routes sharing one share its limit.
    fn learn_bucket(
        &self,
        route: &Route,
        route_key: &str,
        key: &str,
        old: Option<&str>,
        hash: String,
        ratelimit: &Arc<Ratelimit>,
    ) {
        if old == Some(hash.as_str()) {
            return;
        }
        let mut hashes = self.0.bucket_hashes.lock();
        let new_key = format!("{hash}:{}", route.major);
        if let Some(old) = old {
            // Either a sub rate limit or a genuine change; there is no way to tell which.
            log::debug!("A route ({route_key}) has changed hashes: {old} -> {hash}.");
            let mut buckets = self.0.buckets.lock();
            buckets.insert(new_key, ratelimit.clone());
            buckets.remove(key);
            hashes.insert(route_key.to_owned(), hash);
        } else if !hashes.contains_key(route_key) {
            log::debug!("{route_key} has found its initial rate limit bucket hash ({hash}).");
            self.0.buckets.lock().insert(new_key, ratelimit.clone());
            hashes.insert(route_key.to_owned(), hash);
        }
    }

    /// Downloads a file from Discord's CDN.
    pub(crate) async fn get_from_cdn(&self, url: &str) -> Result<Bytes> {
        #[cfg(test)]
        let url =
            &CDN.with_borrow(|cdn| cdn.iter().fold(url.to_owned(), |url, (from, to)| url.replace(from, to)));
        let response = self.session()?.get(url).send().await?;
        let status = response.status();
        if status.as_u16() == 200 {
            return Ok(response.bytes().await?);
        }
        let text = match status.as_u16() {
            404 => "asset not found",
            403 => "cannot retrieve asset",
            _ => "failed to get asset",
        };
        let reason = status.canonical_reason().unwrap_or_default().to_owned();
        let response = Response { status: status.as_u16(), reason, headers: response.headers().clone() };
        Err(HTTPException::new(response, text).into_error())
    }

    /// Checks the token and returns the bot's own user. The token is kept only if it works.
    pub(crate) async fn static_login<T: DeserializeOwned>(&self, token: &str) -> Result<T> {
        let old = self.token();
        self.set_token(Some(token));
        let result = self.request(route!(GET "/users/@me")).await;
        if let Err(error) = &result {
            self.set_token(old.as_deref());
            if error.http().is_some_and(|e| e.status == 401) {
                return Err(Error::LoginFailure("Improper token has been passed.".into()));
            }
        }
        result
    }
}

/// The parts of a message that `send`, `edit` and their relatives have in common; discord.py's
/// `handle_message_parameters`.
///
/// The outer `None` means "not given". For fields with a second `Option`, the inner `None` clears
/// the value when editing. Builders get their methods from `message_setters!`.
#[derive(Clone, Debug, Default)]
pub(crate) struct MessageParams {
    pub(crate) content: Option<Option<String>>,
    pub(crate) username: Option<String>,
    pub(crate) avatar_url: Option<String>,
    pub(crate) tts: bool,
    pub(crate) nonce: Option<String>,
    pub(crate) flags: Option<crate::MessageFlags>,
    pub(crate) embeds: Option<Vec<crate::Embed>>,
    pub(crate) attachments: Option<Vec<AttachmentOrFile>>,
    pub(crate) view: Option<Option<crate::ui::AnyView>>,
    pub(crate) allowed_mentions: Option<crate::AllowedMentions>,
    /// The `message_reference` object.
    pub(crate) reference: Option<Value>,
    pub(crate) mention_author: Option<bool>,
    pub(crate) stickers: Option<Vec<u64>>,
    pub(crate) poll: Option<crate::Poll>,
    pub(crate) thread_name: Option<String>,
    pub(crate) applied_tags: Option<Vec<u64>>,
    /// Creates a thread in a forum: the message goes into the `message` key next to these.
    pub(crate) channel_payload: Option<JsonMap>,
    pub(crate) delete_after: Option<Duration>,
}

impl MessageParams {
    /// Sets the content like `str(content)`. An empty text counts as not given.
    pub(crate) fn set_content(&mut self, content: impl ToString) {
        self.content = Some(content.to_string()).filter(|text| !text.is_empty()).map(Some);
    }

    pub(crate) fn flags_mut(&mut self) -> &mut crate::MessageFlags {
        self.flags.get_or_insert_default()
    }

    pub(crate) fn add_file(&mut self, file: File) {
        self.attachments.get_or_insert_default().push(file.into());
    }

    /// Builds the request body. `defaults` are the client's allowed mentions.
    pub(crate) fn into_body(mut self, defaults: Option<&crate::AllowedMentions>) -> Result<Body> {
        if self.embeds.as_ref().is_some_and(|embeds| embeds.len() > 10) {
            return Err(Error::value("embeds has a maximum of 10 elements."));
        }
        let mut payload = JsonMap::new();
        payload.opt("embeds", &self.embeds).opt("content", &self.content);
        if let Some(view) = &self.view {
            let components = view.as_ref().map(|view| view.0.to_components()).unwrap_or_default();
            payload.put("components", components);
            if view.as_ref().is_some_and(|view| view.0.has_components_v2()) {
                self.flags_mut().components_v2 = true;
            }
        }
        if let Some(nonce) = &self.nonce {
            payload.put("nonce", nonce).put("enforce_nonce", true);
        }
        payload
            .opt("message_reference", &self.reference)
            .opt("sticker_ids", &self.stickers.map(id_strings))
            .put("tts", self.tts)
            .opt("avatar_url", &self.avatar_url.filter(|url| !url.is_empty()))
            .opt("username", &self.username.filter(|name| !name.is_empty()))
            .opt("flags", &self.flags.map(|flags| flags.value()))
            .opt("thread_name", &self.thread_name);

        let mentions = match (defaults, &self.allowed_mentions) {
            (Some(defaults), Some(given)) => Some(defaults.merge(given)),
            (defaults, given) => given.as_ref().or(defaults).cloned(),
        };
        let mut mentions = mentions.map(|mentions| mentions.to_dict());
        if let Some(mention_author) = self.mention_author {
            let mentions = mentions.get_or_insert_with(|| crate::AllowedMentions::new().to_dict());
            mentions["replied_user"] = mention_author.into();
        }
        payload.opt("allowed_mentions", &mentions);

        let mut files = Vec::new();
        if let Some(attachments) = self.attachments {
            let mut list = Vec::with_capacity(attachments.len());
            for attachment in attachments {
                match attachment {
                    AttachmentOrFile::Attachment(attachment) => list.push(attachment.to_dict()),
                    AttachmentOrFile::File(file) => {
                        list.push(file.to_payload(files.len()).into());
                        files.push(file);
                    }
                }
            }
            payload.put("attachments", list);
        }
        payload.opt("applied_tags", &self.applied_tags.map(id_strings));
        if let Some(channel) = self.channel_payload {
            let message = std::mem::replace(&mut payload, channel);
            payload.put("message", message);
        }
        if let Some(poll) = &self.poll {
            payload.put("poll", poll.to_payload()?);
        }
        Ok(if files.is_empty() { payload.into() } else { Body::Multipart(payload.into(), files) })
    }
}

struct GlobalGuard<'a>(&'a GlobalLimit);
impl Drop for GlobalGuard<'_> {
    fn drop(&mut self) {
        self.0.set(false);
        log::debug!("Global rate limit is now over.");
    }
}

fn is_connection_reset(error: &reqwest::Error) -> bool {
    let mut source = std::error::Error::source(error);
    while let Some(inner) = source {
        if let Some(io) = inner.downcast_ref::<std::io::Error>() {
            return io.kind() == std::io::ErrorKind::ConnectionReset;
        }
        source = inner.source();
    }
    false
}

/// Accepts any JSON; for responses that are only checked for success.
#[allow(dead_code)]
pub(crate) type Ignored = IgnoredAny;

#[cfg(test)]
thread_local! {
    /// Addresses that unit tests replace in downloads, since images have fixed addresses.
    pub(crate) static CDN: std::cell::RefCell<Vec<(&'static str, String)>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_fill_in_and_quote_parameters() {
        let route = route!(PUT "/channels/{channel_id}/messages/{message_id}/reactions/{emoji}/@me",
            channel_id = 1u64, message_id = 2u64, emoji = "🍞");
        assert_eq!(route.path, "/channels/1/messages/2/reactions/%F0%9F%8D%9E/@me");
        assert_eq!(route.major, "1");
        assert_eq!(route.key(), "PUT /channels/{channel_id}/messages/{message_id}/reactions/{emoji}/@me");
        let route = route!(DELETE "/webhooks/{webhook_id}/{webhook_token}", webhook_id = 5u64, webhook_token = "a/b"; Some("sub"));
        assert_eq!((route.path.as_str(), route.major.as_str()), ("/webhooks/5/a%2Fb", "5+a/b"));
        assert!(route.key().ends_with(":sub"));
    }

    #[test]
    fn quoting_matches_urllib() {
        assert_eq!(quote("a b/ü~", ""), "a%20b%2F%C3%BC~");
        assert_eq!(quote("a b/ü", "/ "), "a b/%C3%BC");
    }

    fn limits(limit: i64, remaining: i64, reset_after: f64) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in [
            ("X-Ratelimit-Limit", limit.to_string()),
            ("X-Ratelimit-Remaining", remaining.to_string()),
            ("X-Ratelimit-Reset-After", reset_after.to_string()),
        ] {
            headers.insert(name, value.parse().unwrap());
        }
        headers
    }

    #[test]
    fn message_parameters_become_a_payload() {
        let mentions = crate::AllowedMentions::none();
        let mut params =
            MessageParams { nonce: Some("7".into()), mention_author: Some(true), ..Default::default() };
        params.set_content("hi");
        params.flags_mut().suppress_embeds = true;
        let old = serde_json::json!({ "id": "5", "filename": "b", "url": "u", "proxy_url": "p", "size": 3 });
        let old: crate::Attachment = serde_json::from_value(old).unwrap();
        params.attachments = Some(vec![old.into()]);
        params.add_file(File::from_bytes("data", "a.txt"));
        let Body::Multipart(json, files) = params.into_body(Some(&mentions)).unwrap() else {
            panic!("not multipart")
        };
        assert_eq!(files.len(), 1);
        let expected = serde_json::json!({
            "content": "hi", "tts": false, "nonce": "7", "enforce_nonce": true, "flags": 4,
            "allowed_mentions": { "parse": [], "replied_user": true },
            "attachments": [
                { "id": "5", "filename": "b", "url": "u", "proxy_url": "p", "size": 3, "spoiler": false },
                { "id": 0, "filename": "a.txt" },
            ],
        });
        assert_eq!(json, expected);
    }

    #[test]
    fn clearing_differs_from_leaving_out() {
        let params = MessageParams {
            content: Some(None),
            embeds: Some(vec![]),
            view: Some(None),
            ..Default::default()
        };
        let Body::Json(json) = params.into_body(None).unwrap() else { panic!("not json") };
        assert_eq!(
            json,
            serde_json::json!({ "content": null, "embeds": [], "components": [], "tts": false })
        );
        let params = MessageParams { embeds: Some(vec![crate::Embed::new(); 11]), ..Default::default() };
        assert!(matches!(params.into_body(None), Err(Error::ValueError(_))));
    }

    #[tokio::test(start_paused = true)]
    async fn a_new_bucket_lets_one_request_through_first() {
        let bucket = Arc::new(Ratelimit::new(None));
        let first = bucket.acquire().await.unwrap();
        // Nothing is known about the bucket yet, so a second request has to wait for the first.
        assert!(tokio::time::timeout(Duration::from_secs(1), bucket.acquire()).await.is_err());
        bucket.update(&limits(5, 4, 1.0), false);
        drop(first);
        let permits = [bucket.acquire().await.unwrap(), bucket.acquire().await.unwrap()];
        assert_eq!(bucket.state.lock().outgoing, 2);
        drop(permits);
    }

    #[tokio::test(start_paused = true)]
    async fn an_exhausted_bucket_waits_for_the_reset() {
        let bucket = Arc::new(Ratelimit::new(None));
        let permit = bucket.acquire().await.unwrap();
        assert!(bucket.update(&limits(5, 0, 2.0), false));
        drop(permit);
        let start = Instant::now();
        let permit = bucket.acquire().await.unwrap();
        assert!(start.elapsed() >= Duration::from_secs(2));
        drop(permit);
    }

    #[tokio::test(start_paused = true)]
    async fn waits_longer_than_the_maximum_are_errors() {
        let bucket = Arc::new(Ratelimit::new(Some(30.0)));
        let permit = bucket.acquire().await.unwrap();
        bucket.update(&limits(1, 0, 60.0), false);
        let error = bucket.acquire().await.err().unwrap();
        assert!(error.retry_after > 59.0);
        drop(permit);
    }

    #[tokio::test(start_paused = true)]
    async fn many_waiters_all_get_through() {
        let bucket = Arc::new(Ratelimit::new(None));
        let permit = bucket.acquire().await.unwrap();
        bucket.update(&limits(2, 0, 1.0), false);
        let tasks: Vec<_> = (0..6)
            .map(|_| {
                let bucket = bucket.clone();
                tokio::spawn(async move {
                    let permit = bucket.acquire().await.unwrap();
                    drop(permit);
                })
            })
            .collect();
        drop(permit);
        for task in tasks {
            tokio::time::timeout(Duration::from_secs(120), task).await.expect("deadlocked").unwrap();
        }
    }
}
