//! Members of a guild.

use std::fmt;
use std::sync::Arc;

use compact_str::CompactString;
use serde::Deserialize;

use crate::abc::Snowflake;
use crate::activity::ActivityTypes;
use crate::asset::{Asset, AssetHash};
use crate::enums::Status;
use crate::errors::{Error, Result};
use crate::flags::MemberFlags;
use crate::guild_channel::guild_permissions;
use crate::internal::{self, JsonMap};
use crate::permissions::Permissions;
use crate::presences::{ClientStatus, Presence};
use crate::state::State;
use crate::user::{AvatarDecorationData, User, UserData, user_methods};
use crate::utils::{DateTime, IntoNullable, IntoNullableId, image_field, utcnow};
use crate::{
    BanMember, Colour, DMChannel, DisplayIcon, Guild, KickMember, Message, Role, UnbanMember,
    VocalGuildChannel,
};

/// What is stored about a member. Reach it through [`Member`], which dereferences to it. It in turn
/// dereferences to the [`UserData`], so `member.name` and `member.id` work.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct MemberData {
    pub(crate) user: Arc<UserData>,
    /// The nickname in this guild.
    pub nick: Option<CompactString>,
    /// When the member joined. Can be missing for lurkers.
    pub joined_at: Option<DateTime>,
    /// When the member started boosting the guild.
    pub premium_since: Option<DateTime>,
    /// When the member's timeout ends. This can lie in the past.
    pub timed_out_until: Option<DateTime>,
    /// Whether the member still has to pass membership screening.
    pub pending: bool,
    pub(crate) roles: Box<[u64]>,
    /// The known flags all fit in 16 bits.
    pub(crate) flags: u16,
    /// `None` if all of it is empty, as for most members.
    extras: Option<Box<MemberExtras>>,
    /// `None` while the member is offline, or if the `presences` intent is off.
    pub(crate) presence: Option<Arc<Presence>>,
}

impl std::ops::Deref for MemberData {
    type Target = UserData;
    fn deref(&self) -> &UserData {
        &self.user
    }
}

/// What few members have. It is boxed to keep the others small.
#[derive(Clone, Debug, Default, PartialEq)]
struct MemberExtras {
    avatar: Option<AssetHash>,
    banner: Option<AssetHash>,
    decoration: Option<AvatarDecorationData>,
    /// Only present on members that come from an interaction.
    permissions: Option<u64>,
}

/// A member as Discord sends it. `user` is missing in messages, where it is the author.
#[derive(Clone, Debug, Default, Deserialize)]
pub(crate) struct MemberPayload {
    #[serde(default)]
    pub(crate) user: Option<UserData>,
    #[serde(default)]
    nick: Option<CompactString>,
    #[serde(default)]
    joined_at: Option<DateTime>,
    #[serde(default)]
    premium_since: Option<DateTime>,
    #[serde(default)]
    communication_disabled_until: Option<DateTime>,
    #[serde(default, deserialize_with = "internal::nullable")]
    pending: bool,
    #[serde(default, deserialize_with = "internal::ids")]
    roles: Vec<u64>,
    #[serde(default, deserialize_with = "internal::bits")]
    flags: u64,
    #[serde(default)]
    avatar: Option<AssetHash>,
    #[serde(default)]
    banner: Option<AssetHash>,
    #[serde(default)]
    avatar_decoration_data: Option<AvatarDecorationData>,
    #[serde(default, deserialize_with = "internal::opt_id")]
    pub(crate) permissions: Option<u64>,
}

impl MemberPayload {
    pub(crate) fn into_data(self, user: Arc<UserData>) -> MemberData {
        let extras = MemberExtras {
            avatar: self.avatar,
            banner: self.banner,
            decoration: self.avatar_decoration_data,
            permissions: self.permissions,
        };
        MemberData {
            user,
            nick: self.nick,
            joined_at: self.joined_at,
            premium_since: self.premium_since,
            timed_out_until: self.communication_disabled_until,
            pending: self.pending,
            roles: self.roles.into_boxed_slice(),
            flags: self.flags as u16,
            extras: (extras != MemberExtras::default()).then(|| Box::new(extras)),
            presence: None,
        }
    }
}

/// A user in a [`Guild`]. Everything on [`User`] is available here too.
#[derive(Clone)]
pub struct Member {
    /// The guild the member belongs to.
    pub guild: Guild,
    pub(crate) data: Arc<MemberData>,
}
handle!(Member => MemberData);
user_methods!(Member);

impl Member {
    pub(crate) fn http(&self) -> &crate::http::HTTPClient {
        &self.guild.state.http
    }

    pub(crate) fn to_user(&self) -> User {
        User::new(&self.guild.state, self.data.user.clone())
    }

    /// The nickname if there is one, else the global name, else the username.
    pub fn display_name(&self) -> &str {
        self.nick.as_deref().unwrap_or_else(|| self.data.user.display_name())
    }

    pub(crate) fn decoration(&self) -> Option<&AvatarDecorationData> {
        self.data.extras.as_ref()?.decoration.as_ref()
    }

    /// The member's roles, lowest first. `@everyone` is always the first.
    pub fn roles(&self) -> Vec<Role> {
        let mut roles: Vec<_> = self.data.roles.iter().filter_map(|id| self.guild.get_role(*id)).collect();
        roles.push(self.guild.default_role());
        roles.sort_by_key(|role| role.sort_key(self.guild.id));
        roles
    }

    /// Looks up a role by its ID among those that the member has.
    pub fn get_role(&self, role_id: u64) -> Option<Role> {
        self.data.roles.contains(&role_id).then(|| self.guild.get_role(role_id))?
    }

    /// The highest role that the member has. This decides who may moderate whom.
    pub fn top_role(&self) -> Role {
        self.roles().pop().unwrap_or_else(|| self.guild.default_role())
    }

    /// The colour of the member's name: that of the highest role with a colour.
    pub fn colour(&self) -> Colour {
        self.roles().iter().rev().map(Role::colour).find(|colour| colour.value != 0).unwrap_or_default()
    }

    /// Same as [`colour`](Self::colour).
    pub fn color(&self) -> Colour {
        self.colour()
    }

    /// The icon next to the member's name: that of the highest role with an icon.
    pub fn display_icon(&self) -> Option<DisplayIcon> {
        self.roles().iter().rev().find_map(Role::display_icon)
    }

    /// The avatar that the member uses only in this guild.
    pub fn guild_avatar(&self) -> Option<Asset> {
        let hash = self.data.extras.as_ref()?.avatar.as_ref()?;
        Some(Asset::from_guild_avatar(self.http(), self.guild.id, self.id, hash))
    }

    /// The avatar shown in this guild: the guild avatar, else the user's own, else the default one.
    pub fn display_avatar(&self) -> Asset {
        self.guild_avatar().or_else(|| self.avatar()).unwrap_or_else(|| self.default_avatar())
    }

    /// The banner that the member uses only in this guild.
    pub fn guild_banner(&self) -> Option<Asset> {
        let hash = self.data.extras.as_ref()?.banner.as_ref()?;
        Some(Asset::from_guild_banner(self.http(), self.guild.id, self.id, hash))
    }

    /// The banner shown in this guild: the guild banner, else the user's own.
    pub fn display_banner(&self) -> Option<Asset> {
        self.guild_banner().or_else(|| self.banner())
    }

    /// Whether a message mentions the member: directly, with `@everyone` or through one of their roles.
    pub fn mentioned_in(&self, message: &Message) -> bool {
        message.guild.as_ref().is_some_and(|guild| guild.id == self.guild.id)
            && (message.mentions_user(self.id)
                || message.raw_role_mentions().iter().any(|id| self.data.roles.contains(id)))
    }

    /// What the member may do in the guild, from their roles. This ignores the overwrites of channels;
    /// use [`permissions_for`](crate::abc::GuildChannel::permissions_for) for those. A member who is
    /// timed out keeps only the permissions to view channels and read their history.
    pub fn guild_permissions(&self) -> Permissions {
        guild_permissions(&self.guild, &self.data)
    }

    /// The permissions in the channel of an interaction, as Discord worked them out. `None` for members
    /// that do not come from an interaction.
    pub fn resolved_permissions(&self) -> Option<Permissions> {
        self.data.extras.as_ref()?.permissions.map(Permissions::from_value)
    }

    /// The flags of the member.
    pub fn flags(&self) -> MemberFlags {
        MemberFlags::from_value(self.data.flags.into())
    }

    /// Whether the member is timed out at the moment.
    pub fn is_timed_out(&self) -> bool {
        self.timed_out_until.is_some_and(|until| utcnow() < until)
    }

    /// The voice state, if the member is connected to a voice channel.
    pub fn voice(&self) -> Option<VoiceState> {
        let data = self.guild.store.read().voice_states.get(&self.id).cloned()?;
        Some(VoiceState::new(&self.guild, data))
    }

    fn is_me(&self) -> bool {
        self.guild.state.self_id() == Some(self.id)
    }
}

/// Requests.
impl Member {
    /// Changes the member. Resolves to the changed member, or `None` if only voice properties or nothing
    /// changed.
    ///
    /// ```no_run
    /// # async fn example(member: discord::Member) -> discord::Result<()> {
    /// member.edit().nick("Bob").mute(true).reason("Too loud").await?;
    /// member.edit().nick(None).await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn edit(&self) -> EditMember {
        EditMember::new(self.clone())
    }

    /// Kicks the member. Same as [`Guild::kick`].
    pub fn kick(&self) -> KickMember {
        self.guild.kick(self)
    }

    /// Bans the member. Same as [`Guild::ban`].
    pub fn ban(&self) -> BanMember {
        self.guild.ban(self)
    }

    /// Lifts the ban of the member. Same as [`Guild::unban`].
    pub fn unban(&self) -> UnbanMember {
        self.guild.unban(self)
    }

    /// Times the member out until a [`DateTime`], or for a [`Duration`](std::time::Duration) of at most
    /// 28 days. `None` ends the timeout.
    pub fn timeout(&self, until: impl IntoNullable<DateTime>) -> TimeoutMember {
        TimeoutMember::new(self.clone(), until.into_nullable())
    }

    /// Moves the member to another voice channel. `None` disconnects them.
    pub fn move_to(&self, channel: impl IntoNullableId<VocalGuildChannel>) -> MoveMember {
        MoveMember::new(self.clone(), channel.into_nullable_id())
    }

    /// Gives the member roles.
    pub fn add_roles(&self, roles: impl IntoIterator<Item = impl Snowflake>) -> AddRoles {
        AddRoles::new(self.clone(), roles.into_iter().map(|role| role.id()).collect())
    }

    /// Takes roles away from the member.
    pub fn remove_roles(&self, roles: impl IntoIterator<Item = impl Snowflake>) -> RemoveRoles {
        RemoveRoles::new(self.clone(), roles.into_iter().map(|role| role.id()).collect())
    }

    /// Asks to speak in a stage channel, or, for another member, invites them to speak.
    pub async fn request_to_speak(&self) -> Result<()> {
        let Some(channel) = self.voice().and_then(|voice| voice.channel) else {
            return Err(Error::client("Cannot request to speak while not connected to a voice channel."));
        };
        let mut payload = JsonMap::new();
        payload.put("channel_id", channel.id.to_string()).put("request_to_speak_timestamp", utcnow());
        if !self.is_me() {
            payload.put("suppress", false);
        }
        self.edit_voice_state(payload).await
    }

    /// Fetches the voice state from Discord. [`voice`](Self::voice) reads it from the cache.
    pub async fn fetch_voice(&self) -> Result<VoiceState> {
        let user_id = if self.is_me() { "@me".to_owned() } else { self.id.to_string() };
        let route =
            route!(GET "/guilds/{guild_id}/voice-states/{user_id}", guild_id = self.guild.id, user_id);
        let data: VoiceStateData = self.http().request(route).await?;
        Ok(VoiceState::new(&self.guild, Arc::new(data)))
    }

    async fn edit_voice_state(&self, payload: JsonMap) -> Result<()> {
        let user_id = if self.is_me() { "@me".to_owned() } else { self.id.to_string() };
        let route =
            route!(PATCH "/guilds/{guild_id}/voice-states/{user_id}", guild_id = self.guild.id, user_id);
        self.http().execute(route.body(payload)).await
    }
}

/// Presence. All of this needs the `presences` intent; without it, everyone seems to be offline.
impl Member {
    /// The status on each kind of client.
    pub fn client_status(&self) -> ClientStatus {
        self.data.presence.as_ref().map(|presence| presence.client_status).unwrap_or_default()
    }

    /// The overall status.
    pub fn status(&self) -> Status {
        self.client_status().status()
    }

    /// The overall status as the text that Discord sent.
    pub fn raw_status(&self) -> &'static str {
        self.client_status().raw_status()
    }

    /// The status on a mobile device.
    pub fn mobile_status(&self) -> Status {
        self.client_status().mobile_status()
    }

    /// The status in the desktop client.
    pub fn desktop_status(&self) -> Status {
        self.client_status().desktop_status()
    }

    /// The status in the web client.
    pub fn web_status(&self) -> Status {
        self.client_status().web_status()
    }

    /// Whether the member is active on a mobile device.
    pub fn is_on_mobile(&self) -> bool {
        self.client_status().is_on_mobile()
    }

    /// What the member is doing right now.
    pub fn activities(&self) -> &[ActivityTypes] {
        self.data.presence.as_ref().map(|presence| &*presence.activities).unwrap_or_default()
    }

    /// The first of the [`activities`](Self::activities).
    ///
    /// Discord allows custom statuses without text, so an activity can be a
    /// [`CustomActivity`](crate::CustomActivity) even though the member shows none.
    pub fn activity(&self) -> Option<&ActivityTypes> {
        self.activities().first()
    }
}

impl fmt::Debug for Member {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<Member id={} name={:?} global_name={:?} bot={} nick={:?} guild={:?}>",
            self.id, self.name, self.global_name, self.bot, self.nick, self.guild
        )
    }
}

/// discord.py's `Union[Member, User]`: a [`Member`] in guilds, a [`User`] elsewhere.
///
/// Dereferences to [`UserData`], so `author.id` and `author.name` work without matching.
#[derive(Clone)]
pub enum MemberOrUser {
    /// The user in the context of a guild.
    Member(Member),
    /// Just the user.
    User(User),
}

impl std::ops::Deref for MemberOrUser {
    type Target = UserData;
    fn deref(&self) -> &UserData {
        match self {
            Self::Member(member) => member,
            Self::User(user) => user,
        }
    }
}
handle!(@id MemberOrUser);
user_methods!(MemberOrUser);

impl MemberOrUser {
    /// The user behind it, without the guild.
    pub(crate) fn to_user(&self) -> crate::User {
        match self {
            Self::Member(member) => member.to_user(),
            Self::User(user) => user.clone(),
        }
    }

    pub(crate) fn state(&self) -> &State {
        match self {
            Self::Member(member) => &member.guild.state,
            Self::User(user) => &user.state,
        }
    }
    pub(crate) fn http(&self) -> &crate::http::HTTPClient {
        &self.state().http
    }

    pub(crate) fn decoration(&self) -> Option<&AvatarDecorationData> {
        match self {
            Self::Member(member) => member.decoration(),
            Self::User(user) => user.decoration(),
        }
    }

    /// The avatar that the client shows, which for a member can be the guild avatar.
    pub fn display_avatar(&self) -> Asset {
        match self {
            Self::Member(member) => member.display_avatar(),
            Self::User(user) => user.display_avatar(),
        }
    }

    /// The colour of the name. Always the default colour for users, as only members have roles.
    pub fn colour(&self) -> Colour {
        self.as_member().map(Member::colour).unwrap_or_default()
    }

    /// Same as [`colour`](Self::colour).
    pub fn color(&self) -> Colour {
        self.colour()
    }

    /// Whether a message mentions them. For members, mentions of their roles count too.
    pub fn mentioned_in(&self, message: &Message) -> bool {
        match self {
            Self::Member(member) => member.mentioned_in(message),
            Self::User(user) => user.mentioned_in(message),
        }
    }

    /// The member, if this is one. Like `isinstance(author, discord.Member)`.
    pub fn as_member(&self) -> Option<&Member> {
        match self {
            Self::Member(member) => Some(member),
            Self::User(_) => None,
        }
    }

    /// The nickname if there is one, else the global name, else the username.
    pub fn display_name(&self) -> &str {
        match self {
            Self::Member(member) => member.display_name(),
            Self::User(user) => user.display_name(),
        }
    }
}

/// What members share with [`User`] and need its connection for.
macro_rules! user_requests {
    ($($name:ident),*) => { $( impl $name {
        /// The direct message channel with this user, if it is in the cache.
        pub fn dm_channel(&self) -> Option<DMChannel> {
            self.to_user().dm_channel()
        }

        /// Returns the direct message channel with this user, creating it if needed. Sending to the user
        /// does this by itself.
        pub async fn create_dm(&self) -> Result<DMChannel> {
            self.to_user().create_dm().await
        }

        /// The guilds that the user shares with the bot, as far as the member cache knows.
        pub fn mutual_guilds(&self) -> Vec<Guild> {
            self.to_user().mutual_guilds()
        }
    } )* };
}
user_requests!(Member, MemberOrUser);

impl fmt::Debug for MemberOrUser {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Member(member) => member.fmt(f),
            Self::User(user) => user.fmt(f),
        }
    }
}
impl From<Member> for MemberOrUser {
    fn from(member: Member) -> Self {
        Self::Member(member)
    }
}
impl From<User> for MemberOrUser {
    fn from(user: User) -> Self {
        Self::User(user)
    }
}

builder! {
    /// The request made by [`Member::edit`].
    pub struct EditMember => Option<Member> {
        [member: Member]
        /// Changes the nickname. `None` removes it.
        nick: [nullable] String,
        /// Whether the member is muted for everyone in voice channels.
        mute: [set] bool,
        /// Whether the member is deafened in voice channels.
        deafen: [set] bool,
        /// Whether the member is only a listener in the stage channel they are in.
        suppress: [set] bool,
        /// Replaces all roles. `@everyone` need not be given.
        roles: [ids] u64,
        /// Moves the member to this voice channel. `None` disconnects them.
        voice_channel: [nullable_id] VocalGuildChannel,
        /// When the timeout of the member ends. `None` ends it now.
        timed_out_until: [nullable] DateTime,
        /// Changes the guild avatar of the bot. Only for the bot's own member.
        avatar: [nullable] Vec<u8>,
        /// Changes the guild banner of the bot. Only for the bot's own member.
        banner: [nullable] Vec<u8>,
        /// Changes the guild bio of the bot. Only for the bot's own member.
        bio: [nullable] String,
        /// Whether the member may skip the verification requirements of the guild.
        bypass_verification: [set] bool,
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl EditMember {
    async fn run(self) -> Result<Option<Member>> {
        let member = &self.member;
        let me = member.is_me();
        let (mut payload, mut own) = (JsonMap::new(), JsonMap::new());
        let nick = self.nick.map(Option::unwrap_or_default);
        if me { &mut own } else { &mut payload }.opt("nick", &nick);
        own.opt("avatar", &image_field(self.avatar)?)
            .opt("banner", &image_field(self.banner)?)
            .opt("bio", &self.bio.map(Option::unwrap_or_default));
        if !me && !own.is_empty() {
            return Err(Error::value("Editing the bio, avatar or banner is only for the bot's own member."));
        }
        payload.opt("deaf", &self.deafen).opt("mute", &self.mute);
        if let Some(suppress) = self.suppress {
            let mut voice = JsonMap::new();
            voice.put("suppress", suppress);
            if let Some(channel) = member.voice().and_then(|voice| voice.channel) {
                voice.put("channel_id", channel.id.to_string());
            }
            if !me && !suppress {
                voice.put("request_to_speak_timestamp", utcnow());
            } else if suppress || member.bot {
                voice.put("request_to_speak_timestamp", None::<DateTime>);
            }
            member.edit_voice_state(voice).await?;
        }
        payload
            .opt("channel_id", &self.voice_channel.map(|id| id.map(|id| id.to_string())))
            .opt("roles", &self.roles.map(internal::id_strings))
            .opt("communication_disabled_until", &self.timed_out_until);
        if let Some(bypass) = self.bypass_verification {
            payload.put("flags", member.flags().bypasses_verification(bypass).value());
        }
        // As in discord.py, changes to the bot's own profile are left out if there are others.
        let (user_id, body) = match (payload.is_empty(), own.is_empty()) {
            (false, _) => (member.id.to_string(), payload),
            (true, false) => ("@me".to_owned(), own),
            (true, true) => return Ok(None),
        };
        let route = route!(PATCH "/guilds/{guild_id}/members/{user_id}", guild_id = member.guild.id, user_id);
        let data: MemberPayload = member.http().request(route.body(body).reason(self.reason)).await?;
        Ok(Some(member.guild.member_from_payload(data, &member.data.user)))
    }
}

builder! {
    /// The request made by [`Member::timeout`].
    pub struct TimeoutMember => () {
        [member: Member, until: Option<DateTime>]
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl TimeoutMember {
    async fn run(self) -> Result<()> {
        let mut edit = self.member.edit().timed_out_until(self.until);
        edit.reason = self.reason;
        edit.await.map(drop)
    }
}

builder! {
    /// The request made by [`Member::move_to`].
    pub struct MoveMember => () {
        [member: Member, channel_id: Option<u64>]
        /// The reason shown in the audit log.
        reason: [into] String,
    }
}

impl MoveMember {
    async fn run(self) -> Result<()> {
        let mut edit = self.member.edit();
        edit.voice_channel = Some(self.channel_id);
        edit.reason = self.reason;
        edit.await.map(drop)
    }
}

builder! {
    /// The request made by [`Member::add_roles`].
    pub struct AddRoles => () {
        [member: Member, roles: Vec<u64>]
        /// The reason shown in the audit log.
        reason: [into] String,
        /// Whether to make one request per role, which is the default. With `false`, a single request
        /// replaces all roles, based on the cache; this can undo changes made at the same time.
        atomic: [set] bool,
    }
}

impl AddRoles {
    async fn run(self) -> Result<()> {
        let member = &self.member;
        if self.atomic == Some(false) {
            let mut roles = member.data.roles.to_vec();
            for role in self.roles {
                if !roles.contains(&role) {
                    roles.push(role);
                }
            }
            let mut edit = member.edit().roles(roles);
            edit.reason = self.reason;
            return edit.await.map(drop);
        }
        for role_id in self.roles {
            let route = route!(
                PUT "/guilds/{guild_id}/members/{user_id}/roles/{role_id}",
                guild_id = member.guild.id, user_id = member.id, role_id
            );
            member.http().execute(route.reason(self.reason.clone())).await?;
        }
        Ok(())
    }
}

builder! {
    /// The request made by [`Member::remove_roles`].
    pub struct RemoveRoles => () {
        [member: Member, roles: Vec<u64>]
        /// The reason shown in the audit log.
        reason: [into] String,
        /// Whether to make one request per role, which is the default. With `false`, a single request
        /// replaces all roles, based on the cache; this can undo changes made at the same time.
        atomic: [set] bool,
    }
}

impl RemoveRoles {
    async fn run(self) -> Result<()> {
        let member = &self.member;
        if self.atomic == Some(false) {
            let roles = member.data.roles.iter().copied().filter(|role| !self.roles.contains(role));
            let mut edit = member.edit().roles(roles);
            edit.reason = self.reason;
            return edit.await.map(drop);
        }
        for role_id in self.roles {
            let route = route!(
                DELETE "/guilds/{guild_id}/members/{user_id}/roles/{role_id}",
                guild_id = member.guild.id, user_id = member.id, role_id
            );
            member.http().execute(route.reason(self.reason.clone())).await?;
        }
        Ok(())
    }
}

/// What is stored about a voice state. Reach it through [`VoiceState`], which dereferences to it.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct VoiceStateData {
    #[serde(deserialize_with = "internal::id")]
    pub(crate) user_id: u64,
    #[serde(deserialize_with = "internal::opt_id")]
    pub(crate) channel_id: Option<u64>,
    /// The ID of the voice session.
    pub session_id: Option<String>,
    /// Whether the guild deafened the user.
    #[serde(deserialize_with = "internal::nullable")]
    pub deaf: bool,
    /// Whether the guild muted the user.
    #[serde(deserialize_with = "internal::nullable")]
    pub mute: bool,
    /// Whether the user muted themselves.
    #[serde(deserialize_with = "internal::nullable")]
    pub self_mute: bool,
    /// Whether the user deafened themselves.
    #[serde(deserialize_with = "internal::nullable")]
    pub self_deaf: bool,
    /// Whether the user is streaming with "Go Live".
    #[serde(deserialize_with = "internal::nullable")]
    pub self_stream: bool,
    /// Whether the user has their camera on.
    #[serde(deserialize_with = "internal::nullable")]
    pub self_video: bool,
    /// Whether the user is only a listener. This only applies to stage channels.
    #[serde(deserialize_with = "internal::nullable")]
    pub suppress: bool,
    /// When the user asked to speak in a stage channel. `None` if they did not, or already speak.
    #[serde(rename = "request_to_speak_timestamp")]
    pub requested_to_speak_at: Option<DateTime>,
}

/// How a member is connected to voice.
#[derive(Clone)]
pub struct VoiceState {
    /// The channel that the user is connected to. `None` if they are not in a voice channel.
    pub channel: Option<VocalGuildChannel>,
    data: Arc<VoiceStateData>,
}

impl std::ops::Deref for VoiceState {
    type Target = VoiceStateData;
    fn deref(&self) -> &VoiceStateData {
        &self.data
    }
}

impl VoiceState {
    pub(crate) fn new(guild: &Guild, data: Arc<VoiceStateData>) -> Self {
        let channel = data.channel_id.and_then(|id| guild.get_vocal_channel(id));
        Self { channel, data }
    }

    /// Same as `suppress`, because that is what discord.py makes of it. To find idle users, compare
    /// `channel` with [`Guild::afk_channel`].
    pub fn afk(&self) -> bool {
        self.suppress
    }
}

impl fmt::Debug for VoiceState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<VoiceState self_mute={} self_deaf={} self_stream={} suppress={} requested_to_speak_at={:?} channel={:?}>",
            self.self_mute,
            self.self_deaf,
            self.self_stream,
            self.suppress,
            self.requested_to_speak_at,
            self.channel
        )
    }
}
