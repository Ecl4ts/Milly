//! Requests about a guild itself, its members, bans and roles.

use std::collections::HashMap;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::value::RawValue;

use crate::abc::{Snowflake, SnowflakeTime};
use crate::channel::ChannelPayload;
use crate::channel_requests::guild_channel;
use crate::internal::{self, JsonMap, id_strings};
use crate::member::MemberPayload;
use crate::ready::ChunkQuery;
use crate::role::positions_payload;
use crate::state::State;
use crate::threads::{ThreadData, ThreadMemberData};
use crate::user::UserData;
use crate::utils::{AsyncIterator, DateTime, IntoNullableId, image_field};
use crate::{
    Client, ContentFilter, CreateRole, Error, Guild, GuildChannel, Locale, MFALevel, Member,
    NotificationLevel, Object, OrObject, Result, Role, RoleData, SystemChannelFlags, TextChannel, Thread,
    User, VerificationLevel, VocalGuildChannel, VoiceChannel,
};

fn member(guild: &Guild, payload: MemberPayload) -> Result<Member> {
    if payload.user.is_none() {
        return Err(Error::InvalidData("Discord sent a member without a user".to_owned()));
    }
    Ok(guild.member_from_payload(payload, &Arc::new(UserData::default())))
}

fn id_text(id: Option<Option<u64>>) -> Option<Option<String>> {
    id.map(|id| id.map(|id| id.to_string()))
}

builder! {
    /// The request made by [`Guild::chunk`].
    pub struct Chunk => Vec<Member> {
        [guild: Guild],
        /// Whether to put the members in the cache. On by default.
        cache: [set] bool,
    }
}

impl Chunk {
    async fn run(self) -> Result<Vec<Member>> {
        let state = &self.guild.state;
        if !state.options.read().intents.members {
            return Err(Error::client("Intents.members must be enabled to use this."));
        }
        if state.get_guild(self.guild.id).is_none() {
            return Ok(Vec::new());
        }
        state.chunk_guild(&self.guild, self.cache.unwrap_or(true)).await
    }
}

builder! {
    /// The request made by [`Guild::query_members`].
    pub struct QueryMembers => Vec<Member> {
        [guild: Guild],
        /// What the username or nickname has to start with.
        query: [into] String,
        /// The most members to return, from 5 to 100. 5 by default.
        limit: [set] u32,
        /// Whether to load the members' presences too. Off by default, and needs the `presences` intent.
        presences: [set] bool,
        /// Whether to put the members in the cache. On by default.
        cache: [set] bool,
        /// The IDs of the members to look for, 100 at most, instead of a query.
        user_ids: [ids] u64,
    }
}

impl QueryMembers {
    async fn run(self) -> Result<Vec<Member>> {
        let state = &self.guild.state;
        let presences = self.presences.unwrap_or(false);
        if presences && !state.options.read().intents.presences {
            return Err(Error::client("Intents.presences must be enabled to use this."));
        }
        match (&self.query, &self.user_ids) {
            (Some(query), _) if query.is_empty() => {
                return Err(Error::value("Cannot pass empty query string."));
            }
            (Some(_), Some(_)) => return Err(Error::value("Cannot pass both query and user_ids")),
            (None, None) => return Err(Error::value("Must pass either query or user_ids")),
            (None, Some(ids)) if ids.is_empty() => {
                return Err(Error::value("user_ids must contain at least 1 value"));
            }
            _ => {}
        }
        let limit = match self.limit {
            None | Some(0) => 5,
            Some(limit) => limit.min(100),
        };
        let cache = self.cache.unwrap_or(true);
        let query = ChunkQuery { query: self.query, limit, user_ids: self.user_ids, presences, cache };
        state.query_members(&self.guild, query).await
    }
}

builder! {
    /// The request made by [`Guild::change_voice_state`].
    pub struct ChangeVoiceState => () {
        [guild: Guild, channel_id: Option<u64>],
        /// Whether the bot should be self-muted. Off by default.
        self_mute: [set] bool,
        /// Whether the bot should be self-deafened. Off by default.
        self_deaf: [set] bool,
    }
}

impl ChangeVoiceState {
    async fn run(self) -> Result<()> {
        let shard = self.guild.state.shards.for_guild(Some(self.guild.id));
        let shard = shard.ok_or_else(|| Error::client("The client is not connected"))?;
        let data = serde_json::json!({
            "guild_id": self.guild.id.to_string(),
            "channel_id": self.channel_id.map(|id| id.to_string()),
            "self_mute": self.self_mute.unwrap_or(false),
            "self_deaf": self.self_deaf.unwrap_or(false),
        });
        shard.send(&serde_json::json!({ "op": 4, "d": data })).await
    }
}

impl Guild {
    /// Loads all members that are not in the cache yet, and returns every member. Needs the `members`
    /// intent.
    pub fn chunk(&self) -> Chunk {
        Chunk::new(self.clone())
    }

    /// Asks for members by the start of their name, or by ID. Give either
    /// [`query`](QueryMembers::query) or [`user_ids`](QueryMembers::user_ids).
    ///
    /// Fails with `Error::TimeoutError` if Discord does not answer within 30 seconds.
    pub fn query_members(&self) -> QueryMembers {
        QueryMembers::new(self.clone())
    }

    /// Moves the bot to a voice channel, or disconnects it with `None`. This only tells Discord; to play
    /// audio, connect to the channel instead.
    pub fn change_voice_state(&self, channel: impl IntoNullableId<VocalGuildChannel>) -> ChangeVoiceState {
        ChangeVoiceState::new(self.clone(), channel.into_nullable_id())
    }
}

builder! {
    /// The request made by [`Guild::edit`].
    pub struct EditGuild => Guild {
        [guild: Guild]
        /// The name.
        name: [into] String,
        /// The description. Only for community guilds.
        description: [nullable] String,
        /// The icon, as the bytes of an image. Animated ones need the `ANIMATED_ICON` feature.
        icon: [nullable] Vec<u8>,
        /// The banner, as the bytes of an image. Needs the `BANNER` feature.
        banner: [nullable] Vec<u8>,
        /// The background of invites, as the bytes of an image. Needs the `INVITE_SPLASH` feature.
        splash: [nullable] Vec<u8>,
        /// The image in server discovery, as the bytes of an image. Needs the `DISCOVERABLE` feature.
        discovery_splash: [nullable] Vec<u8>,
        /// Whether the guild is a community guild. Turning it on needs `rules_channel` and
        /// `public_updates_channel` in the same request.
        community: [set] bool,
        /// The channel that idle users are moved to.
        afk_channel: [nullable_id] VoiceChannel,
        /// Transfers the guild to this member. The bot must own the guild.
        owner: [id] u64,
        /// How many seconds until a user counts as idle.
        afk_timeout: [set] u32,
        /// Which messages notify members by default.
        default_notifications: [set] NotificationLevel,
        /// What members need before they can write.
        verification_level: [set] VerificationLevel,
        /// Whose messages are searched for explicit content.
        explicit_content_filter: [set] ContentFilter,
        /// The code of the vanity invite.
        vanity_code: [into] String,
        /// The channel for system messages.
        system_channel: [nullable_id] TextChannel,
        /// Which system messages are shown.
        system_channel_flags: [set] SystemChannelFlags,
        /// The language of a community guild.
        preferred_locale: [set] Locale,
        /// The channel with the rules.
        rules_channel: [nullable_id] TextChannel,
        /// The channel for notices from Discord.
        public_updates_channel: [nullable_id] TextChannel,
        /// Whether the boost progress bar is shown.
        premium_progress_bar_enabled: [set] bool,
        /// Whether the guild is listed in server discovery.
        discoverable: [set] bool,
        /// Whether invites are paused, for an unlimited time.
        invites_disabled: [set] bool,
        /// Whether the widget is on.
        widget_enabled: [set] bool,
        /// The channel that the widget invites to.
        widget_channel: [nullable_id] GuildChannel,
        /// Whether moderators need two-factor authentication. The bot must own the guild.
        mfa_level: [set] MFALevel,
        /// Whether alerts about raids are turned off.
        raid_alerts_disabled: [set] bool,
        /// The channel for safety alerts from Discord.
        safety_alerts_channel: [nullable_id] TextChannel,
        /// Pauses invites until then, at most for a day.
        invites_disabled_until: [nullable] DateTime,
        /// Pauses direct messages between members until then, at most for a day.
        dms_disabled_until: [nullable] DateTime,
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl EditGuild {
    async fn run(self) -> Result<Guild> {
        let (guild, reason) = (self.guild, self.reason);
        let (state, http) = (&guild.state, &guild.state.http);
        if let Some(code) = self.vanity_code {
            let route = route!(PATCH "/guilds/{guild_id}/vanity-url", guild_id = guild.id);
            http.execute(route.body(serde_json::json!({ "code": code })).reason(reason.clone())).await?;
        }
        if self.owner.is_some() && guild.owner_id != state.self_id() {
            return Err(Error::value("To transfer ownership you must be the owner of the guild."));
        }

        let mut features = guild.features.clone();
        let mut toggle = |name: &str, on: Option<bool>| {
            if let Some(on) = on {
                features.retain(|feature| feature.as_str() != name);
                if on {
                    features.push(name.into());
                }
            }
        };
        if self.community == Some(true)
            && (self.rules_channel.is_none() || self.public_updates_channel.is_none())
        {
            return Err(Error::value(
                "community field requires both rules_channel and public_updates_channel fields to be provided",
            ));
        }
        let toggles = [
            ("COMMUNITY", self.community),
            ("DISCOVERABLE", self.discoverable),
            ("INVITES_DISABLED", self.invites_disabled),
            ("RAID_ALERTS_DISABLED", self.raid_alerts_disabled),
        ];
        let features_changed = toggles.iter().any(|(_, on)| on.is_some());
        toggles.into_iter().for_each(|(name, on)| toggle(name, on));

        let mut fields = JsonMap::new();
        fields
            .opt("name", &self.name)
            .opt("description", &self.description)
            .opt("icon", &image_field(self.icon)?)
            .opt("banner", &image_field(self.banner)?)
            .opt("splash", &image_field(self.splash)?)
            .opt("discovery_splash", &image_field(self.discovery_splash)?)
            .opt("afk_timeout", &self.afk_timeout)
            .opt("default_message_notifications", &self.default_notifications.map(|level| level.value()))
            .opt("verification_level", &self.verification_level.map(|level| level.value()))
            .opt("explicit_content_filter", &self.explicit_content_filter.map(|level| level.value()))
            .opt("system_channel_flags", &self.system_channel_flags.map(|flags| flags.value()))
            .opt("preferred_locale", &self.preferred_locale.as_ref().map(|locale| locale.value()))
            .opt("premium_progress_bar_enabled", &self.premium_progress_bar_enabled)
            .opt("owner_id", &self.owner.map(|id| id.to_string()))
            .opt("afk_channel_id", &id_text(self.afk_channel))
            .opt("system_channel_id", &id_text(self.system_channel))
            .opt("rules_channel_id", &id_text(self.rules_channel))
            .opt("public_updates_channel_id", &id_text(self.public_updates_channel))
            .opt("safety_alerts_channel_id", &id_text(self.safety_alerts_channel))
            .opt("features", &features_changed.then_some(features));

        if self.widget_enabled.is_some() || self.widget_channel.is_some() {
            let mut widget = guild.edit_widget();
            widget.enabled = self.widget_enabled;
            widget.channel = self.widget_channel;
            widget.reason = reason.clone();
            widget.await?;
        }
        if let Some(level) = self.mfa_level {
            let route = route!(POST "/guilds/{guild_id}/mfa", guild_id = guild.id);
            http.execute(route.body(serde_json::json!({ "level": level.value() })).reason(reason.clone()))
                .await?;
        }
        let mut incidents = JsonMap::new();
        incidents
            .opt("invites_disabled_until", &self.invites_disabled_until)
            .opt("dms_disabled_until", &self.dms_disabled_until);
        if !incidents.is_empty() {
            let route = route!(PUT "/guilds/{guild_id}/incident-actions", guild_id = guild.id);
            http.execute(route.body(incidents)).await?;
        }
        let route = route!(PATCH "/guilds/{guild_id}", guild_id = guild.id);
        let raw: Box<RawValue> = http.request(route.body(fields).reason(reason)).await?;
        Guild::detached(state, raw.get(), None)
    }
}

builder! {
    /// The request made by [`Guild::edit_widget`].
    pub struct EditWidget => () {
        [guild: Guild]
        /// Whether the widget is on.
        enabled: [set] bool,
        /// The channel that the widget invites to.
        channel: [nullable_id] GuildChannel,
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl EditWidget {
    async fn run(self) -> Result<()> {
        let mut body = JsonMap::new();
        body.opt("channel_id", &id_text(self.channel)).opt("enabled", &self.enabled);
        if body.is_empty() {
            return Ok(());
        }
        let route = route!(PATCH "/guilds/{guild_id}/widget", guild_id = self.guild.id);
        self.guild.state.http.execute(route.body(body).reason(self.reason)).await
    }
}

builder! {
    /// The request made by [`Guild::kick`] and [`Member::kick`].
    pub struct KickMember => () {
        [guild: Guild, user_id: u64]
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl KickMember {
    async fn run(self) -> Result<()> {
        let route = route!(DELETE "/guilds/{guild_id}/members/{user_id}",
            guild_id = self.guild.id, user_id = self.user_id);
        self.guild.state.http.execute(route.reason(self.reason)).await
    }
}

builder! {
    /// The request made by [`Guild::ban`] and [`Member::ban`].
    pub struct BanMember => () {
        [guild: Guild, user_id: u64]
        /// How many days of the user's messages to delete, up to 7. Deprecated by Discord: use
        /// [`delete_message_seconds`](Self::delete_message_seconds).
        delete_message_days: [set] u32,
        /// How many seconds of the user's messages to delete, up to 604800 (7 days). A day by default.
        delete_message_seconds: [set] u32,
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl BanMember {
    async fn run(self) -> Result<()> {
        let seconds = match (self.delete_message_days, self.delete_message_seconds) {
            (Some(_), Some(_)) => {
                return Err(Error::type_(
                    "Cannot mix delete_message_days and delete_message_seconds keyword arguments.",
                ));
            }
            (Some(days), None) => days.saturating_mul(86400),
            (None, seconds) => seconds.unwrap_or(86400),
        };
        let route = route!(PUT "/guilds/{guild_id}/bans/{user_id}",
            guild_id = self.guild.id, user_id = self.user_id);
        let request = route.query("delete_message_seconds", seconds).reason(self.reason);
        self.guild.state.http.execute(request).await
    }
}

builder! {
    /// The request made by [`Guild::unban`] and [`Member::unban`].
    pub struct UnbanMember => () {
        [guild: Guild, user_id: u64]
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl UnbanMember {
    async fn run(self) -> Result<()> {
        let route = route!(DELETE "/guilds/{guild_id}/bans/{user_id}",
            guild_id = self.guild.id, user_id = self.user_id);
        self.guild.state.http.execute(route.reason(self.reason)).await
    }
}

/// What [`Guild::bulk_ban`] did.
#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct BulkBanResult {
    /// The users who were banned.
    pub banned: Vec<Object>,
    /// The users who could not be banned.
    pub failed: Vec<Object>,
}

builder! {
    /// The request made by [`Guild::bulk_ban`].
    pub struct BulkBan => BulkBanResult {
        [guild: Guild, users: Vec<u64>]
        /// How many seconds of the users' messages to delete, up to 604800 (7 days). A day by default.
        delete_message_seconds: [set] u32,
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl BulkBan {
    async fn run(self) -> Result<BulkBanResult> {
        #[derive(Deserialize)]
        struct Outcome {
            #[serde(default, deserialize_with = "internal::ids")]
            banned_users: Vec<u64>,
            #[serde(default, deserialize_with = "internal::ids")]
            failed_users: Vec<u64>,
        }
        let mut body = JsonMap::new();
        body.put("user_ids", id_strings(self.users))
            .put("delete_message_seconds", self.delete_message_seconds.unwrap_or(86400));
        let route = route!(POST "/guilds/{guild_id}/bulk-ban", guild_id = self.guild.id);
        let request = route.body(body).reason(self.reason);
        let outcome: Outcome = self.guild.state.http.request(request).await?;
        let objects = |ids: Vec<u64>| ids.into_iter().map(Object::new).collect();
        Ok(BulkBanResult { banned: objects(outcome.banned_users), failed: objects(outcome.failed_users) })
    }
}

/// A ban, from [`Guild::bans`] or [`Guild::fetch_ban`].
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct BanEntry {
    /// The banned user.
    pub user: User,
    /// Why they were banned.
    pub reason: Option<String>,
}

#[derive(Deserialize)]
struct BanPayload {
    user: UserData,
    #[serde(default)]
    reason: Option<String>,
}

impl BanEntry {
    fn new(state: &State, data: BanPayload) -> Self {
        Self { user: User::new(state, state.store_user(data.user)), reason: data.reason }
    }
}

builder! {
    /// The bans returned by [`Guild::bans`].
    pub struct Bans => stream BanEntry {
        [guild: Guild]
        /// How many bans to fetch, 1000 by default. `None` fetches all of them.
        limit: [nullable] usize,
        /// Only fetches bans of users with a lower ID.
        before: [id] u64,
        /// Only fetches bans of users with a higher ID.
        after: [id] u64,
    }
}

impl Bans {
    /// Fetches the bans page by page, when they are needed.
    pub fn stream(self) -> AsyncIterator<BanEntry> {
        let Self { guild, before, after, .. } = self;
        let backwards = before.is_some();
        let start = (before.or(after), self.limit.unwrap_or(Some(1000)));
        AsyncIterator::pages(start, move |(cursor, limit)| {
            let guild = guild.clone();
            async move {
                if before.is_some() && after.is_some() {
                    return Err(Error::type_("bans pagination does not support both before and after"));
                }
                let retrieve = limit.map_or(1000, |limit| limit.min(1000));
                if retrieve == 0 {
                    return Ok((Vec::new(), None));
                }
                let request = route!(GET "/guilds/{guild_id}/bans", guild_id = guild.id)
                    .query("limit", retrieve)
                    .opt_query(if backwards { "before" } else { "after" }, cursor);
                let page: Vec<BanPayload> = guild.state.http.request(request).await?;
                // Discord sorts by user ID, lowest first, in both directions.
                let edge = if backwards { page.first() } else { page.last() };
                let limit = limit.map(|limit| limit.saturating_sub(page.len()));
                let next = edge.filter(|_| page.len() >= 1000).map(|ban| (Some(ban.user.id), limit));
                Ok((page.into_iter().map(|ban| BanEntry::new(&guild.state, ban)).collect(), next))
            }
        })
    }
}

builder! {
    /// The members returned by [`Guild::fetch_members`].
    pub struct FetchMembers => stream Member {
        [guild: Guild]
        /// How many members to fetch, 1000 by default. `None` fetches all of them.
        limit: [nullable] usize,
        /// Only fetches members with a higher ID, or whose account was made after this time.
        after: [into] SnowflakeTime,
    }
}

impl FetchMembers {
    /// Fetches the members page by page, when they are needed.
    pub fn stream(self) -> AsyncIterator<Member> {
        let guild = self.guild;
        let after = self.after.map_or(0, |after| after.to_id(true));
        AsyncIterator::pages((after, self.limit.unwrap_or(Some(1000))), move |(after, limit)| {
            let guild = guild.clone();
            async move {
                if !guild.state.options.read().intents.members {
                    return Err(Error::client("Intents.members must be enabled to use this."));
                }
                let retrieve = limit.map_or(1000, |limit| limit.min(1000));
                if retrieve == 0 {
                    return Ok((Vec::new(), None));
                }
                let request = route!(GET "/guilds/{guild_id}/members", guild_id = guild.id)
                    .query("limit", retrieve)
                    .query("after", after);
                let page: Vec<MemberPayload> = guild.state.http.request(request).await?;
                let full = page.len() >= 1000;
                let limit = limit.map(|limit| limit.saturating_sub(page.len()));
                let mut members =
                    page.into_iter().map(|data| member(&guild, data)).collect::<Result<Vec<_>>>()?;
                let next = members.last().filter(|_| full).map(|member| (member.id, limit));
                // discord.py goes through each page from its end.
                members.reverse();
                Ok((members, next))
            }
        })
    }
}

builder! {
    /// The request made by [`Guild::prune_members`].
    pub struct PruneMembers => Option<u32> {
        [guild: Guild, days: u32]
        /// Whether to return how many members were kicked. On by default; turn it off for big guilds.
        compute_prune_count: [set] bool,
        /// Also kicks members who only have these roles. Members with any role are spared otherwise.
        roles: [ids] u64,
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

#[derive(Deserialize)]
struct Pruned {
    pruned: Option<u32>,
}

impl PruneMembers {
    async fn run(self) -> Result<Option<u32>> {
        let mut body = JsonMap::new();
        body.put("days", self.days)
            .put("compute_prune_count", self.compute_prune_count.unwrap_or(true))
            .opt("include_roles", &self.roles.map(id_strings));
        let route = route!(POST "/guilds/{guild_id}/prune", guild_id = self.guild.id);
        let pruned: Pruned = self.guild.state.http.request(route.body(body).reason(self.reason)).await?;
        Ok(pruned.pruned)
    }
}

builder! {
    /// The request made by [`Guild::estimate_pruned_members`].
    pub struct EstimatePrunedMembers => Option<u32> {
        [guild: Guild, days: u32]
        /// Also counts members who only have these roles.
        roles: [ids] u64,
    }
}

impl EstimatePrunedMembers {
    async fn run(self) -> Result<Option<u32>> {
        let route = route!(GET "/guilds/{guild_id}/prune", guild_id = self.guild.id);
        let roles = self.roles.filter(|roles| !roles.is_empty()).map(|roles| id_strings(roles).join(","));
        let request = route.query("days", self.days).opt_query("include_roles", roles);
        Ok(self.guild.state.http.request::<Pruned>(request).await?.pruned)
    }
}

builder! {
    /// The request made by [`Guild::edit_role_positions`].
    pub struct EditRolePositions => Vec<Role> {
        [guild: Guild, positions: Vec<(u64, i32)>]
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl EditRolePositions {
    async fn run(self) -> Result<Vec<Role>> {
        let guild = self.guild;
        let route = route!(PATCH "/guilds/{guild_id}/roles", guild_id = guild.id);
        let request = route.body(positions_payload(self.positions)).reason(self.reason);
        let roles: Vec<RoleData> = guild.state.http.request(request).await?;
        let roles: Vec<Arc<RoleData>> = roles.into_iter().map(Arc::new).collect();
        let mut store = guild.store.write();
        store.roles.extend(roles.iter().map(|role| (role.id, role.clone())));
        drop(store);
        Ok(roles.iter().map(|role| guild.role(role)).collect())
    }
}

impl Guild {
    /// Changes the guild. Only what you set is changed. Needs the `manage_guild` permission.
    ///
    /// ```no_run
    /// # async fn example(guild: discord::Guild) -> discord::Result<()> {
    /// guild.edit().name("New name").afk_channel(None).reason("Spring cleaning").await?;
    /// # Ok(()) }
    /// ```
    pub fn edit(&self) -> EditGuild {
        EditGuild::new(self.clone())
    }

    /// Leaves the guild. The owner cannot leave; see [`delete`](Self::delete).
    pub async fn leave(&self) -> Result<()> {
        let route = route!(DELETE "/users/@me/guilds/{guild_id}", guild_id = self.id);
        self.state.http.execute(route).await
    }

    /// Deletes the guild. The bot must own it, which Discord no longer allows for new guilds.
    pub async fn delete(&self) -> Result<()> {
        self.state.http.execute(route!(DELETE "/guilds/{guild_id}", guild_id = self.id)).await
    }

    /// Changes the widget. Needs the `manage_guild` permission.
    pub fn edit_widget(&self) -> EditWidget {
        EditWidget::new(self.clone())
    }

    /// Fetches all channels. [`channels`](Self::channels) does not need a request.
    pub async fn fetch_channels(&self) -> Result<Vec<GuildChannel>> {
        let route = route!(GET "/guilds/{guild_id}/channels", guild_id = self.id);
        let channels: Vec<ChannelPayload> = self.state.http.request(route).await?;
        channels.into_iter().map(|channel| guild_channel(self, channel)).collect()
    }

    /// Fetches the active threads that the bot can see.
    pub async fn active_threads(&self) -> Result<Vec<Thread>> {
        #[derive(Deserialize)]
        struct Active {
            threads: Vec<Box<RawValue>>,
            #[serde(default)]
            members: Vec<ThreadMemberData>,
        }
        let route = route!(GET "/guilds/{guild_id}/threads/active", guild_id = self.id);
        let active: Active = self.state.http.request(route).await?;
        // These are the bot's own memberships, matched by the ID of the thread.
        let mut own: HashMap<_, _> = active.members.into_iter().map(|member| (member.id, member)).collect();
        let build = |raw: Box<RawValue>| {
            let mut data = ThreadData::from_json(raw.get())?;
            data.me = own.remove(&Some(data.id)).or(data.me);
            Ok(Thread { guild: self.clone(), data: Arc::new(data) })
        };
        active.threads.into_iter().map(build).collect()
    }

    /// Fetches the members, 1000 by default. Needs the `members` intent.
    /// [`members`](Self::members) does not need a request.
    ///
    /// ```no_run
    /// # async fn example(guild: discord::Guild) -> discord::Result<()> {
    /// let mut members = guild.fetch_members().limit(None).stream();
    /// while let Some(member) = members.next().await {
    ///     println!("{}", member?.name);
    /// }
    /// # Ok(()) }
    /// ```
    pub fn fetch_members(&self) -> FetchMembers {
        FetchMembers::new(self.clone())
    }

    /// Fetches a member. [`get_member`](Self::get_member) does not need a request.
    ///
    /// Fails with `NotFound` if the user is not in the guild.
    pub async fn fetch_member(&self, member_id: u64) -> Result<Member> {
        let route = route!(GET "/guilds/{guild_id}/members/{member_id}", guild_id = self.id, member_id);
        member(self, self.state.http.request(route).await?)
    }

    /// Fetches the ban of a user. Fails with `NotFound` if they are not banned.
    ///
    /// Needs the `ban_members` permission.
    pub async fn fetch_ban(&self, user: impl Snowflake) -> Result<BanEntry> {
        let route = route!(GET "/guilds/{guild_id}/bans/{user_id}", guild_id = self.id, user_id = user.id());
        Ok(BanEntry::new(&self.state, self.state.http.request(route).await?))
    }

    /// Fetches the bans, 1000 by default. Needs the `ban_members` permission.
    ///
    /// ```no_run
    /// # async fn example(guild: discord::Guild) -> discord::Result<()> {
    /// for ban in guild.bans().limit(150).await? {
    ///     println!("{}: {:?}", ban.user, ban.reason);
    /// }
    /// # Ok(()) }
    /// ```
    pub fn bans(&self) -> Bans {
        Bans::new(self.clone())
    }

    /// Kicks the members who were not online for this many days (1 to 30) and have no role.
    ///
    /// Returns how many were kicked, unless that was turned off. Needs the `kick_members` and
    /// `manage_guild` permissions.
    pub fn prune_members(&self, days: u32) -> PruneMembers {
        PruneMembers::new(self.clone(), days)
    }

    /// How many members [`prune_members`](Self::prune_members) would kick.
    pub fn estimate_pruned_members(&self, days: u32) -> EstimatePrunedMembers {
        EstimatePrunedMembers::new(self.clone(), days)
    }

    /// Kicks a user. Needs the `kick_members` permission.
    pub fn kick(&self, user: impl Snowflake) -> KickMember {
        KickMember::new(self.clone(), user.id())
    }

    /// Bans a user, who does not have to be a member. Needs the `ban_members` permission.
    pub fn ban(&self, user: impl Snowflake) -> BanMember {
        BanMember::new(self.clone(), user.id())
    }

    /// Lifts the ban of a user. Needs the `ban_members` permission.
    pub fn unban(&self, user: impl Snowflake) -> UnbanMember {
        UnbanMember::new(self.clone(), user.id())
    }

    /// Bans up to 200 users at once. Needs the `ban_members` and `manage_guild` permissions.
    pub fn bulk_ban(&self, users: impl IntoIterator<Item = impl Snowflake>) -> BulkBan {
        BulkBan::new(self.clone(), users.into_iter().map(|user| user.id()).collect())
    }

    /// Fetches the roles. [`roles`](Self::roles) does not need a request.
    pub async fn fetch_roles(&self) -> Result<Vec<Role>> {
        let route = route!(GET "/guilds/{guild_id}/roles", guild_id = self.id);
        let roles: Vec<RoleData> = self.state.http.request(route).await?;
        Ok(roles.into_iter().map(|role| self.role(&Arc::new(role))).collect())
    }

    /// Fetches a role. [`get_role`](Self::get_role) does not need a request.
    pub async fn fetch_role(&self, role_id: u64) -> Result<Role> {
        let route = route!(GET "/guilds/{guild_id}/roles/{role_id}", guild_id = self.id, role_id);
        let role: RoleData = self.state.http.request(route).await?;
        Ok(self.role(&Arc::new(role)))
    }

    /// Fetches how many members each role has. `@everyone` is not included.
    pub async fn role_member_counts(&self) -> Result<HashMap<OrObject<Role>, u32>> {
        let route = route!(GET "/guilds/{guild_id}/roles/member-counts", guild_id = self.id);
        let counts: HashMap<String, u32> = self.state.http.request(route).await?;
        let role = |id| self.get_role(id).map_or(OrObject::Object { id, name: None }, OrObject::Model);
        Ok(counts.into_iter().filter_map(|(id, count)| Some((role(id.parse().ok()?), count))).collect())
    }

    /// Creates a role. Needs the `manage_roles` permission.
    ///
    /// ```no_run
    /// # async fn example(guild: discord::Guild) -> discord::Result<()> {
    /// let role = guild.create_role().name("Helpers").hoist(true).await?;
    /// # Ok(()) }
    /// ```
    pub fn create_role(&self) -> CreateRole {
        CreateRole::new(self.clone())
    }

    /// Moves several roles at once. Needs the `manage_roles` permission.
    ///
    /// ```no_run
    /// # async fn example(guild: discord::Guild, helper: discord::Role, admin: discord::Role) -> discord::Result<()> {
    /// guild.edit_role_positions([(helper, 1), (admin, 2)]).await?;
    /// # Ok(()) }
    /// ```
    pub fn edit_role_positions(
        &self,
        positions: impl IntoIterator<Item = (impl Snowflake, i32)>,
    ) -> EditRolePositions {
        let positions = positions.into_iter().map(|(role, position)| (role.id(), position)).collect();
        EditRolePositions::new(self.clone(), positions)
    }
}

builder! {
    /// The guilds returned by [`Client::fetch_guilds`].
    pub struct FetchGuilds => stream Guild {
        [state: State]
        /// How many guilds to fetch, 200 by default. `None` fetches all of them.
        limit: [nullable] usize,
        /// Only fetches guilds from before this guild or time.
        before: [into] SnowflakeTime,
        /// Only fetches guilds from after this guild or time.
        after: [into] SnowflakeTime,
        /// Whether to fill `approximate_member_count` and `approximate_presence_count`. On by default.
        with_counts: [set] bool,
    }
}

impl FetchGuilds {
    /// Fetches the guilds page by page, when they are needed.
    pub fn stream(self) -> AsyncIterator<Guild> {
        let state = self.state;
        let before = self.before.map(|before| before.to_id(false));
        let after = self.after.map(|after| after.to_id(true));
        let with_counts = u8::from(self.with_counts.unwrap_or(true));
        let start = (before.or(after), self.limit.unwrap_or(Some(200)));
        AsyncIterator::pages(start, move |(cursor, limit)| {
            let state = state.clone();
            async move {
                let retrieve = limit.map_or(200, |limit| limit.min(200));
                if retrieve == 0 {
                    return Ok((Vec::new(), None));
                }
                let request = route!(GET "/users/@me/guilds")
                    .query("limit", retrieve)
                    .query("with_counts", with_counts)
                    .opt_query(if before.is_some() { "before" } else { "after" }, cursor);
                let page: Vec<Box<RawValue>> = state.http.request(request).await?;
                let mut guilds = Vec::with_capacity(page.len());
                for raw in &page {
                    guilds.push(Guild::detached(&state, raw.get(), None)?);
                }
                let edge = if before.is_some() { guilds.first() } else { guilds.last() };
                let limit = limit.map(|limit| limit.saturating_sub(guilds.len()));
                let next = edge.filter(|_| guilds.len() >= 200).map(|guild| (Some(guild.id), limit));
                if before.is_some() {
                    guilds.retain(|guild| after.is_none_or(|after| guild.id > after));
                }
                Ok((guilds, next))
            }
        })
    }
}

builder! {
    /// The request made by [`Client::fetch_guild`].
    pub struct FetchGuild => Guild {
        [state: State, guild_id: u64]
        /// Whether to fill `approximate_member_count` and `approximate_presence_count`. On by default.
        with_counts: [set] bool,
    }
}

impl FetchGuild {
    async fn run(self) -> Result<Guild> {
        let request = route!(GET "/guilds/{guild_id}", guild_id = self.guild_id)
            .query("with_counts", u8::from(self.with_counts.unwrap_or(true)));
        let raw: Box<RawValue> = self.state.http.request(request).await?;
        Guild::detached(&self.state, raw.get(), None)
    }
}

impl Client {
    /// Fetches the guilds the bot is in, 200 by default. They only have an ID, a name, an icon, features
    /// and the owner if that is the bot. [`guilds`](Self::guilds) does not need a request.
    pub fn fetch_guilds(&self) -> FetchGuilds {
        FetchGuilds::new(self.state.clone())
    }

    /// Fetches a guild. The result has no channels and members.
    /// [`get_guild`](Self::get_guild) does not need a request.
    pub fn fetch_guild(&self, guild_id: u64) -> FetchGuild {
        FetchGuild::new(self.state.clone(), guild_id)
    }

    /// Fetches a user, who does not have to share a guild with the bot.
    /// [`get_user`](Self::get_user) does not need a request.
    pub async fn fetch_user(&self, user_id: u64) -> Result<User> {
        let data: UserData = self.state.http.request(route!(GET "/users/{user_id}", user_id)).await?;
        Ok(User::new(&self.state, Arc::new(data)))
    }
}
