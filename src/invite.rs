//! Invites, and the partial guilds and channels they point at.

use std::fmt;
use std::ops::Deref;
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;

use crate::abc::Snowflake;
use crate::appinfo::{PartialAppInfo, PartialAppInfoData};
use crate::asset::{Asset, AssetHash};
use crate::channel::*;
use crate::enums::{ChannelType, InviteTarget, InviteType};
use crate::errors::{Error, Result};
use crate::flags::InviteFlags;
use crate::guild::GuildData;
use crate::internal::{self, JsonMap};
use crate::scheduled_event::{ScheduledEvent, ScheduledEventData};
use crate::state::State;
use crate::user::{User, UserData};
use crate::utils::{DateTime, resolve_invite};
use crate::{Client, Guild, Object};

/// What an invite tells about its channel when the bot is not in the guild.
#[derive(Clone)]
pub struct PartialInviteChannel {
    object: Object,
    /// The name of the channel. Empty for group messages without a name.
    pub name: String,
    /// The type of channel.
    pub type_: ChannelType,
}

impl PartialInviteChannel {
    /// Text that mentions the channel.
    pub fn mention(&self) -> String {
        format!("<#{}>", self.id)
    }
}

impl From<ChannelPayload> for PartialInviteChannel {
    fn from(payload: ChannelPayload) -> Self {
        Self { object: Object::new(payload.id), name: payload.name.unwrap_or_default(), type_: payload.kind }
    }
}
impl Deref for PartialInviteChannel {
    type Target = Object;
    fn deref(&self) -> &Object {
        &self.object
    }
}
handle!(@id PartialInviteChannel);
impl fmt::Display for PartialInviteChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}
impl fmt::Debug for PartialInviteChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<PartialInviteChannel id={} name={} type={:?}>", self.id, self.name, self.type_)
    }
}

/// What an invite tells about its guild when the bot is not in it.
///
/// Dereferences to [`GuildData`], of which only these fields are known: `id`, `name`,
/// `description`, `features`, `verification_level`, `nsfw_level`, `vanity_url_code` and
/// `premium_subscription_count`. The others have their default values.
#[derive(Clone)]
pub struct PartialInviteGuild {
    state: State,
    data: Arc<GuildData>,
}
handle!(PartialInviteGuild => GuildData);

impl PartialInviteGuild {
    fn image(&self, folder: &str, hash: Option<&AssetHash>) -> Option<Asset> {
        let hash = hash?;
        let ext = if hash.is_animated() { "gif" } else { "png" };
        let path = format!("/{folder}/{}/{hash}.{ext}?size=1024", self.id);
        Some(Asset::new(&self.state.http, path, hash.to_string(), hash.is_animated()))
    }

    /// The icon of the guild, if it has one.
    pub fn icon(&self) -> Option<Asset> {
        self.image("icons", self.data.icon.as_ref())
    }

    /// The banner of the guild, if it has one.
    pub fn banner(&self) -> Option<Asset> {
        self.image("banners", self.data.banner.as_ref())
    }

    /// The background of the guild's invite page, if it has one.
    pub fn splash(&self) -> Option<Asset> {
        self.image("splashes", self.data.splash.as_ref())
    }

    /// The vanity invite of the guild, if it has one.
    pub fn vanity_url(&self) -> Option<String> {
        self.vanity_url_code.as_ref().map(|code| format!("{}/{code}", Invite::BASE))
    }
}

impl fmt::Display for PartialInviteGuild {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}
impl fmt::Debug for PartialInviteGuild {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<PartialInviteGuild id={} name={:?} features={:?} description={:?}>",
            self.id, self.name, self.features, self.description
        )
    }
}

/// The guild of an [`Invite`].
///
/// Dereferences to [`GuildData`], so `guild.id` and `guild.name` work without matching.
#[derive(Clone)]
#[non_exhaustive]
pub enum InviteGuild {
    /// A guild the bot is in.
    Guild(Guild),
    /// A guild the bot is not in.
    Partial(PartialInviteGuild),
}

impl Deref for InviteGuild {
    type Target = GuildData;
    fn deref(&self) -> &GuildData {
        match self {
            Self::Guild(guild) => guild,
            Self::Partial(guild) => guild,
        }
    }
}
handle!(@id InviteGuild);
impl fmt::Display for InviteGuild {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}
impl fmt::Debug for InviteGuild {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Guild(guild) => guild.fmt(f),
            Self::Partial(guild) => guild.fmt(f),
        }
    }
}

/// The channel of an [`Invite`].
///
/// Dereferences to [`Object`], so `channel.id` works without matching.
#[derive(Clone)]
#[non_exhaustive]
pub enum InviteChannel {
    /// A channel in the cache.
    Channel(GuildChannel),
    /// A channel in a guild the bot is not in, or a group.
    Partial(PartialInviteChannel),
    /// A channel of which only the ID is known, in the events for created and deleted invites.
    Object(Object),
}

impl InviteChannel {
    /// The name of the channel, if known.
    pub fn name(&self) -> Option<&str> {
        match self {
            Self::Channel(channel) => Some(&channel.name),
            Self::Partial(channel) => Some(&channel.name),
            Self::Object(_) => None,
        }
    }
}

impl Deref for InviteChannel {
    type Target = Object;
    fn deref(&self) -> &Object {
        match self {
            Self::Channel(channel) => channel,
            Self::Partial(channel) => channel,
            Self::Object(object) => object,
        }
    }
}
handle!(@id InviteChannel);
impl fmt::Debug for InviteChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Channel(channel) => channel.fmt(f),
            Self::Partial(channel) => channel.fmt(f),
            Self::Object(object) => object.fmt(f),
        }
    }
}

/// Any invite object that Discord sends, over HTTP or the gateway.
#[derive(Default, Deserialize)]
pub(crate) struct InvitePayload {
    code: String,
    #[serde(rename = "type", default, deserialize_with = "internal::nullable")]
    type_: InviteType,
    #[serde(default)]
    max_age: Option<u32>,
    #[serde(default)]
    max_uses: Option<u32>,
    #[serde(default)]
    uses: Option<u32>,
    #[serde(default)]
    temporary: Option<bool>,
    #[serde(default)]
    revoked: Option<bool>,
    #[serde(default)]
    created_at: Option<DateTime>,
    #[serde(default)]
    expires_at: Option<DateTime>,
    #[serde(default)]
    approximate_member_count: Option<u32>,
    #[serde(default)]
    approximate_presence_count: Option<u32>,
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    inviter: Option<UserData>,
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    target_user: Option<UserData>,
    #[serde(default, deserialize_with = "internal::nullable")]
    target_type: InviteTarget,
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    target_application: Option<PartialAppInfoData>,
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    guild_scheduled_event: Option<ScheduledEventData>,
    #[serde(default, deserialize_with = "internal::bits")]
    flags: u64,
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    guild: Option<GuildData>,
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    channel: Option<ChannelPayload>,
    #[serde(default, deserialize_with = "internal::opt_id")]
    guild_id: Option<u64>,
    #[serde(default, deserialize_with = "internal::opt_id")]
    channel_id: Option<u64>,
}

/// An invite to a [`Guild`] or a group.
///
/// Prints as its URL. Some fields are only filled by some methods: `max_age`, `max_uses`, `uses`,
/// `temporary` and `created_at` by [`Guild::invites`] and `invites` on channels, the approximate
/// counts by [`Client::fetch_invite`].
#[derive(Clone)]
#[non_exhaustive]
pub struct Invite {
    /// The type of the invite.
    pub type_: InviteType,
    /// The part of the URL that identifies the invite.
    pub code: String,
    /// The guild the invite is for. `None` for groups.
    pub guild: Option<InviteGuild>,
    /// The channel the invite is for.
    pub channel: Option<InviteChannel>,
    /// How many seconds the invite is valid for after its creation. 0 means forever.
    pub max_age: Option<u32>,
    /// How often the invite can be used. 0 means without limit.
    pub max_uses: Option<u32>,
    /// How often the invite has been used.
    pub uses: Option<u32>,
    /// Whether members who join with this invite are kicked when they disconnect.
    pub temporary: Option<bool>,
    /// Whether the invite has been revoked.
    pub revoked: Option<bool>,
    /// When the invite was created.
    pub created_at: Option<DateTime>,
    /// When the invite expires. `None` if it never does.
    pub expires_at: Option<DateTime>,
    /// Who created the invite.
    pub inviter: Option<User>,
    /// The approximate number of members in the guild.
    pub approximate_member_count: Option<u32>,
    /// The approximate number of members who are online, idle, on do not disturb or invisible.
    pub approximate_presence_count: Option<u32>,
    /// What the invite to a voice channel leads to.
    pub target_type: InviteTarget,
    /// The user whose stream the invite leads to.
    pub target_user: Option<User>,
    /// The embedded application the invite leads to.
    pub target_application: Option<PartialAppInfo>,
    /// The scheduled event that belongs to the invite.
    pub scheduled_event: Option<ScheduledEvent>,
    /// The ID of the scheduled event that belongs to the invite.
    pub scheduled_event_id: Option<u64>,
    flags: u64,
    state: State,
}

impl Invite {
    /// The start of every invite URL.
    pub const BASE: &'static str = "https://discord.gg";

    fn new(
        state: &State,
        data: InvitePayload,
        guild: Option<InviteGuild>,
        channel: Option<InviteChannel>,
    ) -> Self {
        let user = |user: UserData| User::new(state, Arc::new(user));
        let scheduled_event = data.guild_scheduled_event.map(|event| ScheduledEvent::store(state, event));
        Self {
            type_: data.type_,
            code: data.code,
            guild,
            channel: channel.or_else(|| Some(InviteChannel::Partial(data.channel?.into()))),
            max_age: data.max_age,
            max_uses: data.max_uses,
            uses: data.uses,
            temporary: data.temporary,
            revoked: data.revoked,
            created_at: data.created_at,
            expires_at: data.expires_at,
            inviter: data.inviter.map(user),
            approximate_member_count: data.approximate_member_count,
            approximate_presence_count: data.approximate_presence_count,
            target_type: data.target_type,
            target_user: data.target_user.map(user),
            target_application: data.target_application.map(|app| PartialAppInfo::new(state, app)),
            scheduled_event_id: scheduled_event.as_ref().map(|event| event.id),
            scheduled_event,
            flags: data.flags,
            state: state.clone(),
        }
    }

    /// Builds an invite from an HTTP response, using the cached guild and channel if there are any.
    pub(crate) fn from_incomplete(state: &State, mut data: InvitePayload) -> Self {
        let guild = data.guild.take().map(|guild| match state.get_guild(guild.id) {
            Some(guild) => InviteGuild::Guild(guild),
            None => InviteGuild::Partial(PartialInviteGuild { state: state.clone(), data: Arc::new(guild) }),
        });
        let channel = match (&guild, &data.channel) {
            (Some(InviteGuild::Guild(guild)), Some(channel)) => guild.get_channel(channel.id),
            _ => None,
        };
        Self::new(state, data, guild, channel.map(InviteChannel::Channel))
    }

    /// An invite of which only the code is known. The audit log fills in the rest.
    pub(crate) fn from_audit_log(guild: &Guild, code: &str) -> Self {
        let data = InvitePayload { code: code.to_owned(), ..Default::default() };
        Self::new(&guild.state, data, Some(InviteGuild::Guild(guild.clone())), None)
    }

    /// Builds an invite from the data of an INVITE_CREATE or INVITE_DELETE event.
    pub(crate) fn from_gateway(state: &State, raw: &str) -> serde_json::Result<Self> {
        let data: InvitePayload = serde_json::from_str(raw)?;
        let guild = data.guild_id.map(|id| state.get_guild(id).unwrap_or_else(|| Guild::uncached(state, id)));
        let channel =
            data.channel_id.map(|id| match guild.as_ref().and_then(|guild| guild.get_channel(id)) {
                Some(channel) => InviteChannel::Channel(channel),
                None => InviteChannel::Object(Object::new(id)),
            });
        Ok(Self::new(state, data, guild.map(InviteGuild::Guild), channel))
    }

    /// The code of the invite.
    pub fn id(&self) -> &str {
        &self.code
    }

    /// The address of the invite. Includes the scheduled event if there is one.
    pub fn url(&self) -> String {
        match self.scheduled_event_id {
            Some(event) => format!("{}/{}?event={event}", Self::BASE, self.code),
            None => format!("{}/{}", Self::BASE, self.code),
        }
    }

    /// The flags of the invite.
    pub fn flags(&self) -> InviteFlags {
        InviteFlags::from_value(self.flags)
    }

    /// Links the invite to a scheduled event. This only changes the URL; nothing is sent to Discord.
    pub fn set_scheduled_event(&mut self, scheduled_event: impl Snowflake) -> &mut Self {
        let id = scheduled_event.id();
        self.scheduled_event_id = Some(id);
        self.scheduled_event = match &self.guild {
            Some(InviteGuild::Guild(guild)) => guild.get_scheduled_event(id),
            _ => None,
        };
        self
    }

    /// Revokes the invite, and returns it as Discord last knew it.
    ///
    /// Needs the `manage_channels` permission.
    pub fn delete(&self) -> DeleteInvite {
        DeleteInvite::new(self.state.clone(), Ok(self.code.clone()))
    }
}

impl PartialEq for Invite {
    fn eq(&self, other: &Self) -> bool {
        self.code == other.code
    }
}
impl Eq for Invite {}
impl std::hash::Hash for Invite {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.code.hash(state);
    }
}
impl fmt::Display for Invite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.url())
    }
}
impl fmt::Debug for Invite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<Invite type={} code={:?} guild={:?} online={:?} members={:?}>",
            self.type_, self.code, self.guild, self.approximate_presence_count, self.approximate_member_count
        )
    }
}

builder! {
    /// The request made by [`Invite::delete`] and [`Client::delete_invite`].
    pub struct DeleteInvite => Invite {
        [state: State, code: Result<String>]
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl DeleteInvite {
    async fn run(self) -> Result<Invite> {
        let route = route!(DELETE "/invites/{invite_id}", invite_id = self.code?);
        let data = self.state.http.request(route.reason(self.reason)).await?;
        Ok(Invite::from_incomplete(&self.state, data))
    }
}

builder! {
    /// The request made by `create_invite` on guild channels.
    pub struct CreateInvite => Invite {
        [state: State, channel_id: u64, target_user: Option<u64>]
        /// How long the invite is valid. Zero, the default, means forever.
        max_age: [set] Duration,
        /// How often the invite can be used. 0, the default, means without limit.
        max_uses: [set] u32,
        /// Whether members who join with this invite are kicked when they disconnect. Off by default.
        temporary: [set] bool,
        /// Whether to always create a new invite. On by default; when off, Discord may return an
        /// existing invite with the same settings.
        unique: [set] bool,
        /// What an invite to a voice channel leads to.
        target_type: [set] InviteTarget,
        /// The embedded application to open. Needed for `InviteTarget::EmbeddedApplication`.
        target_application_id: [set] u64,
        /// Whether members who join with this invite are guests, who only see the voice channel.
        guest: [set] bool,
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl CreateInvite {
    /// The user whose stream to show. Needed for `InviteTarget::Stream`; the user must be streaming
    /// in the channel.
    pub fn target_user(mut self, target_user: impl Snowflake) -> Self {
        self.target_user = Some(target_user.id());
        self
    }

    async fn run(self) -> Result<Invite> {
        if self.target_type == Some(InviteTarget::Unknown) {
            return Err(Error::value("Cannot create invite with an unknown target type"));
        }
        let guest = self.guest.unwrap_or(false).then(|| InviteFlags::default().guest(true).value());
        let mut body = JsonMap::new();
        body.put("max_age", self.max_age.unwrap_or_default().as_secs())
            .put("max_uses", self.max_uses.unwrap_or(0))
            .put("temporary", self.temporary.unwrap_or(false))
            .put("unique", self.unique.unwrap_or(true))
            .opt("target_type", &self.target_type)
            .opt("target_user_id", &self.target_user.map(|id| id.to_string()))
            .opt("target_application_id", &self.target_application_id.map(|id| id.to_string()))
            .opt("flags", &guest);
        let route = route!(POST "/channels/{channel_id}/invites", channel_id = self.channel_id);
        let data = self.state.http.request(route.body(body).reason(self.reason)).await?;
        Ok(Invite::from_incomplete(&self.state, data))
    }
}

async fn channel_invites(channel: GuildChannel) -> Result<Vec<Invite>> {
    let guild = channel.guild().clone();
    let route = route!(GET "/channels/{channel_id}/invites", channel_id = channel.id);
    let invites: Vec<InvitePayload> = guild.state.http.request(route).await?;
    let (guild_, channel) = (InviteGuild::Guild(guild.clone()), InviteChannel::Channel(channel));
    let build = |data| Invite::new(&guild.state, data, Some(guild_.clone()), Some(channel.clone()));
    Ok(invites.into_iter().map(build).collect())
}

macro_rules! invite_methods {
    ($($name:ident: |$channel:ident| $guild:expr),* $(,)?) => { $( impl $name {
        /// Creates an invite to the channel.
        ///
        /// Needs the `create_instant_invite` permission. Fails with `Error::NotFound` for categories.
        pub fn create_invite(&self) -> CreateInvite {
            let $channel = self;
            CreateInvite::new($guild.state.clone(), self.id, None)
        }

        /// Fetches the active invites of the channel.
        ///
        /// Needs the `manage_channels` permission.
        pub async fn invites(&self) -> Result<Vec<Invite>> {
            channel_invites(self.clone().into()).await
        }
    } )* };
}
invite_methods!(
    GuildChannel: |channel| channel.guild(),
    TextChannel: |channel| channel.guild,
    VoiceChannel: |channel| channel.guild,
    StageChannel: |channel| channel.guild,
    CategoryChannel: |channel| channel.guild,
    ForumChannel: |channel| channel.guild,
);

impl Guild {
    /// A stand-in for a guild that is not in the cache. Only its ID is known.
    pub(crate) fn uncached(state: &State, id: u64) -> Self {
        let data = Arc::new(GuildData { id, unavailable: true, ..GuildData::default() });
        Self { state: state.clone(), data, store: Arc::default() }
    }

    /// Fetches the active invites of the guild.
    ///
    /// Needs the `manage_guild` permission.
    pub async fn invites(&self) -> Result<Vec<Invite>> {
        let route = route!(GET "/guilds/{guild_id}/invites", guild_id = self.id);
        let invites: Vec<InvitePayload> = self.state.http.request(route).await?;
        let build = |data: InvitePayload| {
            let channel = data.channel.as_ref().and_then(|channel| self.get_channel(channel.id));
            let guild = InviteGuild::Guild(self.clone());
            Invite::new(&self.state, data, Some(guild), channel.map(InviteChannel::Channel))
        };
        Ok(invites.into_iter().map(build).collect())
    }

    /// Fetches the vanity invite of the guild. `None` if it does not have one.
    ///
    /// The guild must have the `VANITY_URL` feature. Needs the `manage_guild` permission.
    pub async fn vanity_invite(&self) -> Result<Option<Invite>> {
        #[derive(Deserialize)]
        struct Vanity {
            code: Option<String>,
            uses: Option<u32>,
        }
        let http = &self.state.http;
        let route = route!(GET "/guilds/{guild_id}/vanity-url", guild_id = self.id);
        let Vanity { code, uses } = http.request(route).await?;
        let Some(code) = code.filter(|code| !code.is_empty()) else { return Ok(None) };

        // The first answer does not contain the channel.
        let route = route!(GET "/invites/{invite_id}", invite_id = code);
        let invite: InvitePayload = http.request(route.query("with_counts", 1)).await?;
        let channel = invite.channel.and_then(|channel| self.get_channel(channel.id));
        let data = serde_json::from_value(serde_json::json!({
            "code": code, "uses": uses.unwrap_or(0), "max_uses": 0, "max_age": 0, "temporary": false, "revoked": false,
        }))?;
        let guild = InviteGuild::Guild(self.clone());
        Ok(Some(Invite::new(&self.state, data, Some(guild), channel.map(InviteChannel::Channel))))
    }
}

builder! {
    /// The request made by [`Client::fetch_invite`].
    pub struct FetchInvite => Invite {
        [state: State, url: String]
        /// Whether to fill `approximate_member_count` and `approximate_presence_count`. On by default.
        with_counts: [set] bool,
        /// Has no effect any more: `expires_at` is always filled.
        #[deprecated = "`expires_at` is always filled"]
        with_expiration: [set] bool,
        /// The scheduled event the invite is for. Cannot be used if the URL already contains one.
        scheduled_event_id: [set] u64,
    }
}

impl FetchInvite {
    async fn run(self) -> Result<Invite> {
        let resolved = resolve_invite(self.url)?;
        if self.scheduled_event_id.is_some() && resolved.event.is_some() {
            return Err(Error::value(
                "Cannot specify scheduled_event_id and contain an event_id in the url.",
            ));
        }
        let with_counts = self.with_counts.unwrap_or(true);
        fetch_invite(&self.state, &resolved.code, with_counts, self.scheduled_event_id.or(resolved.event))
            .await
    }
}

pub(crate) async fn fetch_invite(
    state: &State,
    code: &str,
    with_counts: bool,
    scheduled_event_id: Option<u64>,
) -> Result<Invite> {
    let request = route!(GET "/invites/{invite_id}", invite_id = code)
        .query("with_counts", u8::from(with_counts))
        .opt_query("guild_scheduled_event_id", scheduled_event_id);
    Ok(Invite::from_incomplete(state, state.http.request(request).await?))
}

impl Client {
    /// Fetches an invite from its URL or code. An [`Invite`] works too.
    ///
    /// For guilds the bot is not in, the invite has a [`PartialInviteGuild`] and a
    /// [`PartialInviteChannel`].
    ///
    /// ```no_run
    /// # async fn f(client: discord::Client) -> discord::Result<()> {
    /// let invite = client.fetch_invite("https://discord.gg/dpy").await?;
    /// if let Some(guild) = &invite.guild {
    ///     println!("{} has about {:?} members", guild.name, invite.approximate_member_count);
    /// }
    /// # Ok(()) }
    /// ```
    pub fn fetch_invite(&self, url: impl ToString) -> FetchInvite {
        FetchInvite::new(self.state.clone(), url.to_string())
    }

    /// Revokes an invite, given as an [`Invite`], a URL or a code.
    ///
    /// Needs the `manage_channels` permission in the guild.
    pub fn delete_invite(&self, invite: impl ToString) -> DeleteInvite {
        DeleteInvite::new(self.state.clone(), resolve_invite(invite).map(|resolved| resolved.code))
    }
}

#[cfg(test)]
mod tests {
    use discord_mock::data;
    use serde_json::json;

    use super::*;
    use crate::scheduled_event::tests::state_with_guild;
    use crate::utils::ResolvedInvite;

    #[test]
    fn invites_are_resolved_like_in_discord_py() {
        for (url, code, event) in [
            ("https://discordapp.com/invite/dpy", "dpy", None),
            ("https://discord.com/invite/dpy", "dpy", None),
            ("https://discord.gg/dpy", "dpy", None),
            ("https://discordapp.com/invite/dpy?event=22222222", "dpy", Some(22222222)),
            ("https://discord.com/invite/dpy?event=4098", "dpy", Some(4098)),
            ("https://discord.gg/dpy?event=727", "dpy", Some(727)),
            ("http://discord.gg/dpy?x=1&event=5#top", "dpy", Some(5)),
            ("discord.gg/dpy", "dpy", None),
            ("a-b_C9", "a-b_C9", None),
        ] {
            let expected = ResolvedInvite { code: code.into(), event };
            assert_eq!(resolve_invite(url).unwrap(), expected, "for {url}");
        }
        for bad in ["", "https://example.com/dpy", "a b", "discord.gg/", "discord.gg/x?event=y"] {
            assert!(matches!(resolve_invite(bad), Err(Error::ValueError(_))), "for {bad}");
        }
    }

    #[test]
    fn invites_from_the_gateway() {
        let state = state_with_guild();
        let create = json!({
            "channel_id": data::CHANNEL_ID.to_string(), "guild_id": data::GUILD_ID.to_string(), "code": "abc",
            "created_at": "2024-01-02T03:04:05+00:00", "expires_at": null, "max_age": 60, "max_uses": 2,
            "temporary": true, "uses": 0, "inviter": data::user(1, "bob"), "target_type": 77, "flags": 1, "type": 0,
        });
        let invite = Invite::from_gateway(&state, &create.to_string()).unwrap();
        assert!(matches!(&invite.guild, Some(InviteGuild::Guild(guild)) if guild.name == "Mock Guild"));
        assert_eq!(invite.channel.as_ref().and_then(InviteChannel::name), Some("general"));
        assert_eq!((invite.max_age, invite.uses, invite.temporary), (Some(60), Some(0), Some(true)));
        assert_eq!(invite.target_type, InviteTarget::Other(77));
        assert!(invite.flags().guest);

        // A guild and a channel that are not in the cache.
        let delete = json!({ "channel_id": "5", "guild_id": "6", "code": "abc" });
        let gone = Invite::from_gateway(&state, &delete.to_string()).unwrap();
        assert!(gone.guild.as_ref().is_some_and(|guild| guild.id == 6 && guild.unavailable));
        assert!(matches!(&gone.channel, Some(InviteChannel::Object(object)) if object.id == 5));
        assert!(gone.channel.unwrap().name().is_none());
        assert_eq!(gone.code, invite.code);

        let group = Invite::from_gateway(&state, r#"{"channel_id":"5","code":"x"}"#).unwrap();
        assert!(group.guild.is_none());
        assert!(Invite::from_gateway(&state, "{}").is_err());
    }
}
