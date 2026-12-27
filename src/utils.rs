//! Helper functions, ported from `discord.utils`.

use std::fmt;
use std::io::{self, IsTerminal, Write};
use std::pin::Pin;
use std::task::{Context, Poll, ready};
use std::time::Duration;

use futures_util::stream::{self, BoxStream, StreamExt, TryStreamExt};
/// Taken by [`setup_logging`] and `run`, so that bots do not need the `log` crate for this.
pub use log::{LevelFilter, Record};

use crate::http::quote;
use crate::internal::Mutex;
use crate::{Error, Permissions, Result};

/// A point in time, always in UTC.
pub type DateTime = chrono::DateTime<chrono::Utc>;

/// The first millisecond of 2015, which Discord counts IDs from.
pub const DISCORD_EPOCH: u64 = 1_420_070_400_000;

/// The current time in UTC.
pub fn utcnow() -> DateTime {
    chrono::Utc::now()
}

/// The time at which an ID was created.
pub fn snowflake_time(id: u64) -> DateTime {
    DateTime::from_timestamp_millis(((id >> 22) + DISCORD_EPOCH) as i64).unwrap_or_default()
}

/// The lowest (or with `high`, the highest) ID that could have been created at a time.
///
/// Useful for `before` and `after` parameters.
pub fn time_snowflake(time: DateTime, high: bool) -> u64 {
    let millis = (time.timestamp_millis().max(0) as u64).saturating_sub(DISCORD_EPOCH);
    (millis << 22) + if high { (1 << 22) - 1 } else { 0 }
}

/// How long it is until a time. Zero if it is in the past.
pub fn compute_timedelta(dt: DateTime) -> Duration {
    (dt - utcnow()).to_std().unwrap_or_default()
}

/// Sleeps until a time. Returns at once if it is in the past.
pub async fn sleep_until(when: DateTime) {
    tokio::time::sleep(compute_timedelta(when)).await;
}

/// Parses an ISO 8601 time as Discord sends it. Nothing in gives nothing out.
///
/// ```
/// use discord::utils;
/// let time = utils::parse_time("2015-08-10T17:26:37.529000+00:00").unwrap();
/// assert_eq!(time, Some(utils::snowflake_time(80351110224678912)));
/// ```
pub fn parse_time<'a>(timestamp: impl Into<Option<&'a str>>) -> Result<Option<DateTime>> {
    let Some(text) = timestamp.into().filter(|text| !text.is_empty()) else { return Ok(None) };
    if let Ok(time) = chrono::DateTime::parse_from_rfc3339(text) {
        return Ok(Some(time.to_utc()));
    }
    let naive = ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%d %H:%M:%S%.f"]
        .iter()
        .find_map(|format| chrono::NaiveDateTime::parse_from_str(text, format).ok())
        .or_else(|| text.parse::<chrono::NaiveDate>().ok()?.and_hms_opt(0, 0, 0));
    match naive {
        Some(time) => Ok(Some(time.and_utc())),
        None => Err(Error::value(format!("Invalid isoformat string: '{text}'"))),
    }
}

/// Whether Discord can scale an image to this size: a power of two from 16 to 4096.
pub fn valid_icon_size(size: u32) -> bool {
    size.is_power_of_two() && (16..=4096).contains(&size)
}

/// Recognises the image formats that Discord accepts by their first bytes.
pub(crate) fn image_mime_type(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if data.starts_with(b"\xff\xd8\xff") || matches!(data.get(6..10), Some(b"JFIF" | b"Exif")) {
        Some("image/jpeg")
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}

/// How long a call took, in words.
pub(crate) fn format_call_duration(duration: std::time::Duration) -> String {
    let seconds = duration.as_secs_f64();
    let (minutes, hours, days) = (seconds / 60.0, seconds / 3600.0, seconds / 86400.0);
    let (months, years) = (days / 30.4375, days / 365.25);
    let units = [
        (minutes < 45.0, minutes, "a minute", "minutes"),
        (hours < 21.5, hours, "an hour", "hours"),
        (days < 25.5, days, "a day", "days"),
        (months < 10.5, months, "a month", "months"),
        (true, years, "a year", "years"),
    ];
    if seconds < 45.0 {
        return "a few seconds".to_owned();
    }
    let (_, count, one, many) = units.into_iter().find(|unit| unit.0).unwrap_or(units[4]);
    match count.round_ties_even() {
        ..=1.0 => one.to_owned(),
        count => format!("{count} {many}"),
    }
}

/// Encodes an image as the data URI that Discord wants for avatars and icons.
pub(crate) fn image_to_base64_data(data: &[u8]) -> Result<String> {
    use base64::Engine;
    let mime = image_mime_type(data).ok_or_else(|| Error::value("Unsupported image type given"))?;
    Ok(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(data)))
}

/// The JSON value of an image argument that can be left out or set to `None`.
pub(crate) fn image_field(data: Option<Option<Vec<u8>>>) -> Result<Option<Option<String>>> {
    data.map(|data| data.as_deref().map(image_to_base64_data).transpose()).transpose()
}

/// What [`find`] and [`as_chunks`] accept: everything that can be iterated, and [`AsyncIterator`]s.
pub trait Iterable: Sized {
    /// The type of the elements.
    type Item;
    /// What [`find`] returns: an `Option`, or for an [`AsyncIterator`] a future.
    type Found<P: FnMut(&Self::Item) -> bool>;
    /// What [`as_chunks`] returns: an iterator, or an [`AsyncIterator`].
    type Chunks;
    #[doc(hidden)]
    fn find_first<P: FnMut(&Self::Item) -> bool>(self, predicate: P) -> Self::Found<P>;
    #[doc(hidden)]
    fn into_chunks(self, max_size: usize) -> Self::Chunks;
}

impl<I: IntoIterator> Iterable for I {
    type Item = I::Item;
    type Found<P: FnMut(&I::Item) -> bool> = Option<I::Item>;
    type Chunks = Chunks<I::IntoIter>;
    fn find_first<P: FnMut(&I::Item) -> bool>(self, predicate: P) -> Option<I::Item> {
        self.into_iter().find(predicate)
    }
    fn into_chunks(self, max_size: usize) -> Self::Chunks {
        Chunks { iterator: self.into_iter(), max_size }
    }
}

impl<T: Send + 'static> Iterable for AsyncIterator<T> {
    type Item = T;
    type Found<P: FnMut(&T) -> bool> = Find<T, P>;
    type Chunks = AsyncIterator<Vec<T>>;
    fn find_first<P: FnMut(&T) -> bool>(self, predicate: P) -> Find<T, P> {
        Find { iterator: self, predicate }
    }
    fn into_chunks(self, max_size: usize) -> Self::Chunks {
        // The last chunk ends when the source does, and looking for another one asks the source again.
        let source = Self(self.0.fuse().boxed());
        let chunks = stream::try_unfold(source, move |mut source| async move {
            let mut chunk = Vec::new();
            while chunk.len() < max_size
                && let Some(item) = source.next().await
            {
                chunk.push(item?);
            }
            Ok((!chunk.is_empty()).then_some((chunk, source)))
        });
        AsyncIterator(chunks.boxed())
    }
}

/// The search made by [`find`] in an [`AsyncIterator`]. Await it.
#[must_use = "a search does nothing until it is awaited"]
pub struct Find<T, P> {
    iterator: AsyncIterator<T>,
    predicate: P,
}
// The predicate is never pinned.
impl<T, P> Unpin for Find<T, P> {}
impl<T, P: FnMut(&T) -> bool> Future for Find<T, P> {
    type Output = Result<Option<T>>;
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        loop {
            match ready!(self.iterator.0.as_mut().poll_next(cx)?) {
                Some(item) if !(self.predicate)(&item) => {}
                found => return Poll::Ready(Ok(found)),
            }
        }
    }
}

/// The iterator returned by [`as_chunks`].
#[derive(Clone, Debug)]
pub struct Chunks<I> {
    iterator: I,
    max_size: usize,
}
impl<I: Iterator> Iterator for Chunks<I> {
    type Item = Vec<I::Item>;
    fn next(&mut self) -> Option<Self::Item> {
        let chunk: Vec<_> = self.iterator.by_ref().take(self.max_size).collect();
        (!chunk.is_empty()).then_some(chunk)
    }
}

/// Returns the first element for which the predicate is true.
///
/// ```no_run
/// # use discord::prelude::*;
/// # async fn f(guild: Guild, mut names: utils::AsyncIterator<String>) -> discord::Result<()> {
/// let member = utils::find(|m| m.name == "Mighty", guild.members());
/// // Things that are fetched piece by piece work too. Only as much as needed is fetched.
/// let name = utils::find(|name| name.starts_with('M'), names).await?;
/// # Ok(()) }
/// ```
///
/// To compare attributes, [`get!`](get) is shorter.
pub fn find<I: Iterable, P: FnMut(&I::Item) -> bool>(predicate: P, iterable: I) -> I::Found<P> {
    iterable.find_first(predicate)
}

#[doc(hidden)]
#[macro_export]
macro_rules! __utils_get {
    ($iterable:expr $(, $($attr:ident $(($($arg:tt)*))?).+ = $value:expr)+ $(,)?) => {
        $crate::utils::find(|item| $( item.$($attr $(($($arg)*))?).+ == $value )&&+, $iterable)
    };
}

/// Returns the first element whose attributes all have the given values.
///
/// ```no_run
/// # use discord::prelude::*;
/// # fn f(guild: Guild, messages: Vec<Message>) {
/// let member = utils::get!(guild.members(), name = "Foo");
/// let admins = utils::get!(guild.roles(), name = "admin", position = 3);
/// // Nested attributes and methods work too.
/// let message = utils::get!(messages, author.name = "Dave", flags().get_silent() = false);
/// # }
/// ```
///
/// Like [`find`], it returns an `Option`, or a future if it searches an [`AsyncIterator`].
#[doc(inline)]
pub use crate::__utils_get as get;

/// Splits a sequence into chunks of the given size. The last one may be smaller. Works on iterators and
/// on [`AsyncIterator`]s. Fails if the size is 0.
///
/// ```
/// # fn main() -> discord::Result<()> {
/// let chunks: Vec<_> = discord::utils::as_chunks([1, 2, 3, 4, 5], 2)?.collect();
/// assert_eq!(chunks, [vec![1, 2], vec![3, 4], vec![5]]);
/// # Ok(()) }
/// ```
pub fn as_chunks<I: Iterable>(iterator: I, max_size: usize) -> Result<I::Chunks> {
    if max_size == 0 {
        return Err(Error::value("Chunk sizes must be greater than 0."));
    }
    Ok(iterator.into_chunks(max_size))
}

/// Creates the link for adding a bot to a guild. The result prints as the link.
///
/// ```
/// use discord::{Permissions, utils};
/// let url = utils::oauth_url(80351110224678912_u64).permissions(Permissions::from_value(8)).to_string();
/// assert_eq!(
///     url,
///     "https://discord.com/oauth2/authorize?client_id=80351110224678912&scope=bot+applications.commands&permissions=8"
/// );
/// ```
pub fn oauth_url(client_id: impl fmt::Display) -> OAuthURL {
    OAuthURL {
        client_id: client_id.to_string(),
        permissions: None,
        guild: None,
        redirect_uri: None,
        scopes: vec!["bot".to_owned(), "applications.commands".to_owned()],
        disable_guild_select: false,
        state: None,
    }
}

/// The link made by [`oauth_url`].
#[derive(Clone, Debug)]
pub struct OAuthURL {
    client_id: String,
    permissions: Option<Permissions>,
    guild: Option<u64>,
    redirect_uri: Option<String>,
    scopes: Vec<String>,
    disable_guild_select: bool,
    state: Option<String>,
}

impl OAuthURL {
    /// The permissions to ask for. None by default.
    #[must_use]
    pub fn permissions(mut self, permissions: Permissions) -> Self {
        self.permissions = Some(permissions);
        self
    }
    /// The guild to select in advance.
    #[must_use]
    pub fn guild(mut self, guild: impl crate::abc::Snowflake) -> Self {
        self.guild = Some(guild.id());
        self
    }
    /// Where to send the user afterwards.
    #[must_use]
    pub fn redirect_uri(mut self, redirect_uri: impl Into<String>) -> Self {
        self.redirect_uri = Some(redirect_uri.into());
        self
    }
    /// The scopes, `bot` and `applications.commands` by default. An empty list leaves them out of the link.
    #[must_use]
    pub fn scopes(mut self, scopes: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.scopes = scopes.into_iter().map(Into::into).collect();
        self
    }
    /// Whether to keep the user from choosing another guild.
    #[must_use]
    pub fn disable_guild_select(mut self, disable_guild_select: bool) -> Self {
        self.disable_guild_select = disable_guild_select;
        self
    }
    /// A value that is passed on to the `redirect_uri`.
    #[must_use]
    pub fn state(mut self, state: impl Into<String>) -> Self {
        self.state = Some(state.into());
        self
    }
}

impl fmt::Display for OAuthURL {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let encode = |text: &str| quote(text, " ").replace(' ', "+");
        write!(f, "https://discord.com/oauth2/authorize?client_id={}", self.client_id)?;
        if !self.scopes.is_empty() {
            write!(f, "&scope={}", self.scopes.join("+"))?;
        }
        if let Some(permissions) = &self.permissions {
            write!(f, "&permissions={}", permissions.value())?;
        }
        if let Some(guild) = self.guild {
            write!(f, "&guild_id={guild}")?;
        }
        if self.disable_guild_select {
            f.write_str("&disable_guild_select=true")?;
        }
        if let Some(redirect_uri) = &self.redirect_uri {
            write!(f, "&response_type=code&redirect_uri={}", encode(redirect_uri))?;
        }
        if let Some(state) = &self.state {
            write!(f, "&state={}", encode(state))?;
        }
        Ok(())
    }
}

/// An invite taken apart by [`resolve_invite`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ResolvedInvite {
    /// The invite code.
    pub code: String,
    /// The scheduled event that the invite is for, if any.
    pub event: Option<u64>,
}

/// Removes the beginning of links such as `https://discord.gg/x` and `discordapp.com/invite/x`.
fn strip_discord_url<'a>(text: &'a str, short: &str, long: &str) -> Option<&'a str> {
    let text = text.strip_prefix("https://").or_else(|| text.strip_prefix("http://")).unwrap_or(text);
    let host = text.strip_prefix("discord")?;
    let rest = host
        .strip_prefix(short)
        .or_else(|| host.strip_prefix("app").unwrap_or(host).strip_prefix(long))?
        .strip_prefix('/')?;
    Some(rest).filter(|rest| !rest.is_empty())
}

/// Gets the code, and the event if there is one, from an invite link or code. Fails if it cannot be an
/// invite.
///
/// ```
/// use discord::utils;
/// let invite = utils::resolve_invite("https://discord.gg/dpy?event=727").unwrap();
/// assert_eq!((invite.code.as_str(), invite.event), ("dpy", Some(727)));
/// ```
pub fn resolve_invite(invite: impl ToString) -> Result<ResolvedInvite> {
    // An `Invite` prints as its URL, which includes the event.
    let invite = &*invite.to_string();
    if let Some(rest) = strip_discord_url(invite, ".gg", ".com/invite").filter(|rest| !rest.starts_with('/'))
    {
        let rest = rest.split('#').next().unwrap_or_default();
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let code = path.trim_end_matches('/').rsplit('/').next().unwrap_or_default().to_owned();
        let event = query.split('&').find_map(|pair| pair.strip_prefix("event=")).filter(|e| !e.is_empty());
        let invalid = |_| Error::value("Invite contains an invalid event ID");
        return Ok(ResolvedInvite { code, event: event.map(str::parse).transpose().map_err(invalid)? });
    }
    let allowed = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    if invite.is_empty() || !invite.chars().all(allowed) {
        return Err(Error::value("Invite contains characters that are not allowed"));
    }
    Ok(ResolvedInvite { code: invite.to_owned(), event: None })
}

/// Gets the code from a template link such as `https://discord.new/x`. Anything else is returned as it is.
pub fn resolve_template(code: impl AsRef<str>) -> String {
    let code = code.as_ref();
    strip_discord_url(code, ".new", ".com/template").unwrap_or(code).to_owned()
}

// discord.py uses regular expressions for Markdown. These functions match what those match; the tests
// compare them with results from discord.py.

fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// The length of the link at the start of the text, if there is one.
fn match_url(text: &str) -> Option<usize> {
    if let Some(rest) = text.strip_prefix('<') {
        let colon = rest.find([':', ' ', '>']).filter(|colon| *colon > 0)?;
        let path = rest[colon..].strip_prefix(":/")?;
        let end = path.find([' ', '>']).filter(|end| *end > 0 && path[*end..].starts_with('>'))?;
        return Some(1 + colon + 2 + end + 1);
    }
    let scheme = ["https://", "http://", "steam://"].into_iter().find(|scheme| text.starts_with(scheme))?;
    let rest = &text[scheme.len()..];
    let rest = &rest[..rest.find(|c| c == '<' || is_space(c)).unwrap_or(rest.len())];
    // Punctuation at the end belongs to the sentence around the link.
    let link = rest.trim_end_matches(['.', ',', ':', ';', '"', '\'', ']']);
    link.chars().nth(1).map(|_| scheme.len() + link.len())
}

/// The length of a quote, masked link, heading or list marker at the start of the text.
fn match_block(text: &str, line_start: bool) -> Option<usize> {
    if text.starts_with('[') {
        let line = text.split('\n').next().unwrap_or_default();
        let end = line.rfind(')')?;
        let label = 1 + line[1..].chars().next()?.len_utf8();
        let middle = label + line[label..].find("](")?;
        return (end > middle + 2).then_some(end + 1);
    }
    if !line_start {
        return None;
    }
    for quote in [">>>", ">"] {
        if let Some(space) = text.strip_prefix(quote).and_then(|t| t.chars().next()).filter(|c| is_space(*c))
        {
            return Some(quote.len() + space.len_utf8());
        }
    }
    if text.starts_with('#') {
        return Some(text.bytes().take(3).take_while(|b| *b == b'#').count());
    }
    let marker = text.trim_start_matches(is_space);
    marker.starts_with('-').then(|| text.len() - marker.len() + 1)
}

/// Copies the text, passing each piece of Markdown to `replace`. `special` tells whether the character
/// at a position is Markdown on its own.
fn replace_markdown(
    text: &str,
    ignore_links: bool,
    special: impl Fn(usize, char) -> bool,
    replace: impl Fn(&mut String, &str),
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        let rest = &text[at..];
        let line_start = at == 0 || text.as_bytes()[at - 1] == b'\n';
        let length;
        if let Some(link) = match_url(rest).filter(|_| ignore_links) {
            length = link;
            out.push_str(&rest[..length]);
        } else if special(at, c) {
            length = c.len_utf8();
            replace(&mut out, &rest[..length]);
        } else if let Some(block) = match_block(rest, line_start) {
            length = block;
            replace(&mut out, &rest[..length]);
        } else {
            length = c.len_utf8();
            out.push(c);
        }
        at += length;
    }
    out
}

fn is_markdown(_: usize, c: char) -> bool {
    matches!(c, '_' | '\\' | '~' | '|' | '*' | '`')
}

/// Removes Markdown characters from a text. The result prints like a string; use `to_string` to get one.
///
/// This does not understand Markdown, so it can remove too much: `10 * 5` becomes `10  5`.
///
/// ```
/// use discord::utils;
/// assert_eq!(utils::remove_markdown("**hi** https://a.bc/d_e").to_string(), "hi https://a.bc/d_e");
/// ```
pub fn remove_markdown(text: &str) -> RemoveMarkdown<'_> {
    RemoveMarkdown { text, ignore_links: true }
}

/// The text made by [`remove_markdown`].
#[derive(Clone, Copy, Debug)]
#[must_use = "this is the text without Markdown"]
pub struct RemoveMarkdown<'a> {
    text: &'a str,
    ignore_links: bool,
}

impl RemoveMarkdown<'_> {
    /// Whether to leave links alone, which can contain characters such as `_`. On by default.
    pub fn ignore_links(mut self, ignore_links: bool) -> Self {
        self.ignore_links = ignore_links;
        self
    }
}

impl fmt::Display for RemoveMarkdown<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&replace_markdown(self.text, self.ignore_links, is_markdown, |_, _| {}))
    }
}

/// Escapes Markdown so that Discord shows the text as it is.
///
/// The result prints like a string; use `to_string` to get one.
///
/// ```
/// use discord::utils;
/// assert_eq!(utils::escape_markdown("**hello**").to_string(), r"\*\*hello\*\*");
/// assert_eq!(utils::escape_markdown("**hello**").as_needed(true).to_string(), r"\*\*hello**");
/// ```
pub fn escape_markdown(text: &str) -> EscapeMarkdown<'_> {
    EscapeMarkdown { text, as_needed: false, ignore_links: true }
}

/// The text made by [`escape_markdown`].
#[derive(Clone, Copy, Debug)]
#[must_use = "this is the escaped text"]
pub struct EscapeMarkdown<'a> {
    text: &'a str,
    as_needed: bool,
    ignore_links: bool,
}

impl EscapeMarkdown<'_> {
    /// Whether to only escape characters that would have an effect. Clever input can get around this.
    /// Off by default.
    pub fn as_needed(mut self, as_needed: bool) -> Self {
        self.as_needed = as_needed;
        self
    }
    /// Whether to leave links alone. On by default, and without effect together with `as_needed`.
    pub fn ignore_links(mut self, ignore_links: bool) -> Self {
        self.ignore_links = ignore_links;
        self
    }
}

impl fmt::Display for EscapeMarkdown<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let escape = |out: &mut String, found: &str| {
            out.push('\\');
            out.push_str(found);
        };
        if !self.as_needed {
            return f.write_str(&replace_markdown(self.text, self.ignore_links, is_markdown, escape));
        }
        let text = self.text.replace('\\', r"\\");
        // A character has an effect if the same one follows, but not directly after itself.
        let last =
            |c: char| text.char_indices().rev().find(|(at, found)| *found == c && !text[..*at].ends_with(c));
        let last = ['*', '`', '_', '~', '|'].map(|c| (c, last(c).map_or(0, |(at, _)| at)));
        let special = |at, c| last.iter().any(|(found, last)| *found == c && at < *last);
        f.write_str(&replace_markdown(&text, false, special, escape))
    }
}

/// Makes mentions of everyone, here, roles and users harmless. Channel mentions still work.
///
/// For finer control, use [`AllowedMentions`](crate::AllowedMentions).
pub fn escape_mentions(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (index, part) in text.split('@').enumerate() {
        if index > 0 {
            out.push('@');
            let id = part.strip_prefix(['!', '&']).unwrap_or(part);
            let is_id = id.bytes().take_while(u8::is_ascii_digit).count() >= 17;
            if is_id || part.starts_with("everyone") || part.starts_with("here") {
                out.push('\u{200b}');
            }
        }
        out.push_str(part);
    }
    out
}

str_enum! {
    /// How [`format_dt`] shows a time. `format_dt` also takes discord.py's letters, such as `"R"`.
    display value;
    pub enum TimestampStyle {
        /// 22:57
        ShortTime = "t" => "t",
        /// 22:57:58
        MediumTime = "T" => "T",
        /// 17/05/2016
        ShortDate = "d" => "d",
        /// May 17, 2016
        LongDate = "D" => "D",
        /// May 17, 2016 at 22:57. This is what Discord does without a style.
        LongDateShortTime = "f" => "f",
        /// Tuesday, May 17, 2016 at 22:57
        FullDateShortTime = "F" => "F",
        /// 17/05/2016, 22:57
        ShortDateShortTime = "s" => "s",
        /// 17/05/2016, 22:57:58
        ShortDateMediumTime = "S" => "S",
        /// 5 years ago
        RelativeTime = "R" => "R",
    }
}
impl IntoNullable<TimestampStyle> for &str {
    fn into_nullable(self) -> Option<TimestampStyle> {
        Some(TimestampStyle::from_value(self))
    }
}

/// Formats a time so that everyone sees it in their own language and time zone.
///
/// The style is one of discord.py's letters, a [`TimestampStyle`] or `None`.
///
/// ```
/// use discord::utils;
/// let time = utils::snowflake_time(80351110224678912);
/// assert_eq!(utils::format_dt(time, None), "<t:1439227597>");
/// assert_eq!(utils::format_dt(time, "R"), "<t:1439227597:R>");
/// ```
pub fn format_dt(dt: DateTime, style: impl IntoNullable<TimestampStyle>) -> String {
    match style.into_nullable() {
        Some(style) => format!("<t:{}:{style}>", dt.timestamp()),
        None => format!("<t:{}>", dt.timestamp()),
    }
}

/// Whether the program runs in a Docker container.
pub fn is_docker() -> bool {
    std::path::Path::new("/.dockerenv").exists()
        || std::fs::read_to_string("/proc/self/cgroup").is_ok_and(|text| text.contains("docker"))
}

/// Whether colours can be written to an output such as [`std::io::stderr`].
pub fn stream_supports_colour(stream: &impl IsTerminal) -> bool {
    let is_a_tty = stream.is_terminal();
    let set = |name| std::env::var_os(name).is_some();
    // PyCharm and Visual Studio Code show colours in their own terminals.
    if set("PYCHARM_HOSTED") || std::env::var_os("TERM_PROGRAM").is_some_and(|name| name == "vscode") {
        return is_a_tty;
    }
    if cfg!(windows) {
        // Set by ConEmu and Windows Terminal.
        return is_a_tty && (set("ANSICON") || set("WT_SESSION"));
    }
    // Docker does not always attach a terminal.
    is_a_tty || is_docker()
}

/// Where log lines go, like the `logging.StreamHandler` and `logging.FileHandler` of Python.
pub struct LogHandler {
    stream: Mutex<Box<dyn Write + Send>>,
    colour: bool,
}

impl LogHandler {
    /// Writes to a file or anything else that implements [`Write`], without colours.
    ///
    /// ```no_run
    /// # use discord::prelude::*;
    /// # async fn f(bot: Bot, token: String) -> discord::Result<()> {
    /// let handler = utils::LogHandler::new(std::fs::File::create("discord.log")?);
    /// bot.run(token).log_handler(handler).await
    /// # }
    /// ```
    pub fn new(stream: impl Write + Send + 'static) -> Self {
        Self { stream: Mutex::new(Box::new(stream)), colour: false }
    }
}

impl Default for LogHandler {
    /// Writes to the standard error output, with colours if it supports them.
    fn default() -> Self {
        Self { colour: stream_supports_colour(&io::stderr()), ..Self::new(io::stderr()) }
    }
}

impl fmt::Debug for LogHandler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LogHandler").field("colour", &self.colour).finish_non_exhaustive()
    }
}

pub(crate) type LogFormatter = Box<dyn Fn(&Record<'_>) -> String + Send + Sync>;

/// Formats a record like discord.py, with `time` in the local time zone.
fn format_record(record: &Record<'_>, time: chrono::NaiveDateTime, colour: bool) -> String {
    let (level, level_colour) = match record.level() {
        log::Level::Error => ("ERROR", "\x1b[31m"),
        log::Level::Warn => ("WARNING", "\x1b[33;1m"),
        log::Level::Info => ("INFO", "\x1b[34;1m"),
        log::Level::Debug => ("DEBUG", "\x1b[40;1m"),
        log::Level::Trace => ("TRACE", "\x1b[40;1m"),
    };
    let (time, name) = (time.format("%Y-%m-%d %H:%M:%S"), record.target().replace("::", "."));
    let message = record.args();
    if colour {
        format!("\x1b[30;1m{time}\x1b[0m {level_colour}{level:<8}\x1b[0m \x1b[35m{name}\x1b[0m {message}")
    } else {
        format!("[{time}] [{level:<8}] {name}: {message}")
    }
}

/// Settings made by [`setup_logging`]. Nothing happens until [`init`](Self::init).
#[must_use = "logging is not set up until `init` is called"]
pub struct SetupLogging {
    handler: LogHandler,
    formatter: Option<LogFormatter>,
    level: LevelFilter,
    root: bool,
}

/// Prints log messages the way discord.py does. `run` calls this for you, for messages of this library.
///
/// ```no_run
/// use discord::utils::{self, LevelFilter};
/// utils::setup_logging().level(LevelFilter::Debug).init();
/// ```
///
/// Any other logger for the [`log`] crate works as well; install it before calling `run`.
pub fn setup_logging() -> SetupLogging {
    SetupLogging { handler: LogHandler::default(), formatter: None, level: LevelFilter::Info, root: true }
}

impl SetupLogging {
    /// Where to write. The standard error output by default.
    pub fn handler(mut self, handler: LogHandler) -> Self {
        self.handler = handler;
        self
    }
    /// Turns records into lines, instead of discord.py's format.
    pub fn formatter(mut self, formatter: impl Fn(&Record<'_>) -> String + Send + Sync + 'static) -> Self {
        self.formatter = Some(Box::new(formatter));
        self
    }
    /// The least important level to print. `Info` by default.
    pub fn level(mut self, level: LevelFilter) -> Self {
        self.level = level;
        self
    }
    /// Whether to print the messages of the whole program instead of only this library's. On by default.
    ///
    /// Without it, warnings and errors of the rest are still printed, just like in Python.
    pub fn root(mut self, root: bool) -> Self {
        self.root = root;
        self
    }
    /// Installs the logger. Returns `false` and does nothing if the program already has one.
    #[allow(clippy::must_use_candidate)]
    pub fn init(self) -> bool {
        let level = if self.root { self.level } else { self.level.max(LevelFilter::Warn) };
        let installed = log::set_boxed_logger(Box::new(self)).is_ok();
        if installed {
            log::set_max_level(level);
        }
        installed
    }

    pub(crate) fn boxed_formatter(mut self, formatter: Option<LogFormatter>) -> Self {
        self.formatter = formatter;
        self
    }

    fn handles(&self, target: &str) -> bool {
        self.root || target == "discord" || target.starts_with("discord::")
    }
}

impl log::Log for SetupLogging {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        let level = if self.handles(metadata.target()) { self.level } else { LevelFilter::Warn };
        metadata.level() <= level
    }

    fn log(&self, record: &Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        if !self.handles(record.target()) {
            // Python's `logging.lastResort`, for loggers that were not set up.
            let _ = writeln!(io::stderr(), "{}", record.args());
            return;
        }
        let line = match &self.formatter {
            Some(formatter) => formatter(record),
            None => format_record(record, chrono::Local::now().naive_local(), self.handler.colour),
        };
        // There is nowhere to report that the log cannot be written.
        let mut stream = self.handler.stream.lock();
        let _ = writeln!(stream, "{line}").and_then(|()| stream.flush());
    }

    fn flush(&self) {
        let _ = self.handler.stream.lock().flush();
    }
}

/// A sequence that is fetched piece by piece, where discord.py has an `async for` loop.
///
/// ```no_run
/// # async fn f(mut numbers: discord::utils::AsyncIterator<u64>) -> discord::Result<()> {
/// while let Some(number) = numbers.next().await {
///     println!("{}", number?);
/// }
/// # Ok(()) }
/// ```
///
/// It also implements `futures_core::Stream`.
pub struct AsyncIterator<T>(BoxStream<'static, Result<T>>);

impl<T: Send + 'static> AsyncIterator<T> {
    /// Fetches page after page. `next_page` gets a position and returns a page with the position of
    /// the one after it, or `None` for that if it was the last.
    pub(crate) fn pages<P, F, Fut>(first: P, next_page: F) -> Self
    where
        P: Send + 'static,
        F: Fn(P) -> Fut + Send + Clone + 'static,
        Fut: Future<Output = Result<(Vec<T>, Option<P>)>> + Send + 'static,
    {
        let pages = stream::try_unfold(Some(first), move |position| {
            let next_page = next_page.clone();
            async move {
                let Some(position) = position else { return Ok::<_, crate::Error>(None) };
                let (page, next) = next_page(position).await?;
                Ok(Some((stream::iter(page.into_iter().map(Ok)), next)))
            }
        });
        Self(pages.try_flatten().boxed())
    }

    /// For iterators that need a request before they can start.
    pub(crate) fn later(iterator: impl Future<Output = Result<Self>> + Send + 'static) -> Self {
        Self(stream::once(iterator).try_flatten().boxed())
    }

    /// The next item, or `None` at the end.
    pub async fn next(&mut self) -> Option<Result<T>> {
        self.0.next().await
    }

    /// Fetches everything that is left.
    pub async fn flatten(self) -> Result<Vec<T>> {
        self.0.try_collect().await
    }
}

impl<T> futures_core::Stream for AsyncIterator<T> {
    type Item = Result<T>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.0.as_mut().poll_next(cx)
    }
}

impl<T> std::fmt::Debug for AsyncIterator<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AsyncIterator").finish_non_exhaustive()
    }
}

/// A keyword argument that also accepts `None`, which clears the value on Discord's side.
pub trait IntoNullable<T> {
    /// Converts into the stored form.
    fn into_nullable(self) -> Option<T>;
}
impl<T> IntoNullable<T> for Option<T> {
    fn into_nullable(self) -> Option<T> {
        self
    }
}
impl<T> IntoNullable<T> for T {
    fn into_nullable(self) -> Option<T> {
        Some(self)
    }
}
/// A keyword argument that takes a model, an ID or `None`: `edit().afk_channel(None)`.
///
/// `M` is the usual type of the model, so that a plain `None` needs no type.
pub trait IntoNullableId<M> {
    /// Gets the ID.
    fn into_nullable_id(self) -> Option<u64>;
}
impl<T: crate::abc::Snowflake, M> IntoNullableId<M> for T {
    fn into_nullable_id(self) -> Option<u64> {
        Some(self.id())
    }
}
impl<M: crate::abc::Snowflake> IntoNullableId<M> for Option<M> {
    fn into_nullable_id(self) -> Option<u64> {
        self.map(|model| model.id())
    }
}

/// A time from now on: `member.timeout(Duration::from_secs(60))`.
impl IntoNullable<DateTime> for std::time::Duration {
    fn into_nullable(self) -> Option<DateTime> {
        // Longer than chrono can count is far more than Discord accepts, so it only has to be refused.
        let duration = chrono::Duration::from_std(self).unwrap_or(chrono::Duration::MAX);
        Some(utcnow().checked_add_signed(duration).unwrap_or(DateTime::MAX_UTC))
    }
}

impl IntoNullable<String> for &str {
    fn into_nullable(self) -> Option<String> {
        Some(self.to_owned())
    }
}
macro_rules! into_emoji {
    ($($type:ty),*) => {
        $(impl IntoNullable<crate::PartialEmoji> for $type {
            fn into_nullable(self) -> Option<crate::PartialEmoji> {
                Some(self.into())
            }
        })*
    };
}
into_emoji!(&str, String, crate::Emoji, &crate::Emoji, &crate::PartialEmoji);
impl IntoNullable<String> for &String {
    fn into_nullable(self) -> Option<String> {
        Some(self.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snowflakes_and_times_convert_both_ways() {
        let id = 80351110224678912;
        let time = snowflake_time(id);
        assert_eq!(time_snowflake(time, false) >> 22, id >> 22);
        assert!(time_snowflake(time, false) <= id && id <= time_snowflake(time, true));
    }

    #[tokio::test]
    async fn pages_are_fetched_only_when_needed() {
        use std::sync::atomic::{AtomicU64, Ordering};
        static FETCHED: AtomicU64 = AtomicU64::new(0);
        let make = || {
            AsyncIterator::pages(0u64, |page| async move {
                FETCHED.fetch_add(1, Ordering::SeqCst);
                Ok((vec![page * 2, page * 2 + 1], (page < 2).then_some(page + 1)))
            })
        };
        let mut numbers = make();
        assert_eq!(numbers.next().await.unwrap().unwrap(), 0);
        assert_eq!(FETCHED.load(Ordering::SeqCst), 1);
        assert_eq!(numbers.flatten().await.unwrap(), [1, 2, 3, 4, 5]);
        assert_eq!(FETCHED.load(Ordering::SeqCst), 3);

        let mut failing = AsyncIterator::<u8>::pages((), |()| async { Err(crate::Error::TimeoutError) });
        assert!(failing.next().await.unwrap().is_err());
    }

    #[test]
    fn snowflake_times_of_real_ids() {
        for (id, time) in [
            (10000000000000000, "2015-01-28T14:16:25+00:00"),
            (12345678901234567, "2015-02-04T01:37:19+00:00"),
            (100000000000000000, "2015-10-03T22:44:17+00:00"),
            (123456789012345678, "2015-12-07T16:13:12+00:00"),
            (661720302316814366, "2020-01-01T00:00:14+00:00"),
            (1000000000000000000, "2022-07-22T11:22:59+00:00"),
        ] {
            let parsed = parse_time(time).unwrap().unwrap();
            assert_eq!(snowflake_time(id).timestamp(), parsed.timestamp());
        }
        assert_eq!(parse_time(None).unwrap(), None);
        assert!(parse_time("yesterday").is_err());
    }

    #[tokio::test]
    async fn find_and_as_chunks_take_both_kinds_of_iterators() {
        let numbers = || AsyncIterator::pages((), |()| async { Ok((vec![1, 2, 3, 4, 5, 6], None)) });
        assert_eq!(find(|x| *x > 2, [1, 2, 3, 4]), Some(3));
        assert_eq!(find(|x| *x > 9, [1, 2, 3, 4]), None);
        assert_eq!(find(|x| *x > 2, numbers()).await.unwrap(), Some(3));
        for size in 2..6 {
            let expected: Vec<Vec<i32>> = [1, 2, 3, 4, 5, 6].chunks(size).map(<[_]>::to_vec).collect();
            assert_eq!(as_chunks([1, 2, 3, 4, 5, 6], size).unwrap().collect::<Vec<_>>(), expected);
            assert_eq!(as_chunks(numbers(), size).unwrap().flatten().await.unwrap(), expected);
        }
        assert!(as_chunks([1], 0).is_err());
    }

    #[test]
    fn icon_sizes() {
        assert!((4..=12).all(|power| valid_icon_size(1 << power)));
        assert!(![0, 20, 103, 500, 8192].into_iter().any(valid_icon_size));
    }

    #[test]
    fn invites_and_templates() {
        for host in
            ["https://discordapp.com/invite/", "https://discord.com/invite/", "https://discord.gg/", ""]
        {
            assert_eq!(resolve_invite(format!("{host}abc")).unwrap().code, "abc");
        }
        for event in [22222222, 4098, 727] {
            let invite = resolve_invite(format!("https://discord.gg/abc?event={event}")).unwrap();
            assert_eq!((invite.code.as_str(), invite.event), ("abc", Some(event)));
        }
        for host in
            ["https://discordapp.com/template/", "https://discord.com/template/", "https://discord.new/", ""]
        {
            assert_eq!(resolve_template(format!("{host}foobar")), "foobar");
        }
    }

    #[test]
    fn mentions_and_markdown() {
        for mention in
            ["@everyone", "@here", "<@80088516616269824>", "<@!80088516616269824>", "<@&381978264698224660>"]
        {
            let text = format!("one {mention} two");
            assert!(!escape_mentions(mention).contains(mention));
            assert_eq!(escape_mentions(&text), text.replace('@', "@\u{200b}"));
        }
        assert_eq!(remove_markdown("**a** _b_ ~~c~~ `d`").to_string(), "a b c d");
        assert_eq!(escape_markdown("**a** https://x.y/_z_").to_string(), r"\*\*a\*\* https://x.y/_z_");
    }

    #[test]
    fn timestamps() {
        let time = |seconds| DateTime::from_timestamp(seconds, 0).unwrap();
        assert_eq!(format_dt(time(0), None), "<t:0>");
        assert_eq!(format_dt(time(1577836800), None), "<t:1577836800>");
        assert_eq!(format_dt(time(1577836800), TimestampStyle::FullDateShortTime), "<t:1577836800:F>");
        assert_eq!(format_dt(time(2000000000), TimestampStyle::LongDate), "<t:2000000000:D>");
    }

    #[tokio::test(start_paused = true)]
    async fn waiting_until_a_time() {
        assert_eq!(compute_timedelta(utcnow() - chrono::TimeDelta::hours(1)), std::time::Duration::ZERO);
        let start = tokio::time::Instant::now();
        sleep_until(utcnow() + chrono::TimeDelta::seconds(60)).await;
        assert!(start.elapsed().as_secs() >= 59);
    }

    #[test]
    fn oauth_urls() {
        let url =
            oauth_url(5).permissions(crate::Permissions::from_value(8)).guild(7).disable_guild_select(true);
        assert_eq!(
            url.to_string(),
            "https://discord.com/oauth2/authorize?client_id=5&scope=bot+applications.commands&permissions=8\
             &guild_id=7&disable_guild_select=true"
        );
    }

    #[test]
    fn terminals() {
        let file = std::fs::File::open("Cargo.toml").unwrap();
        assert!(is_docker() || !stream_supports_colour(&file));
        assert!(setup_logging().root(false).init());
    }
}
