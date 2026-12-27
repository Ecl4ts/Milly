//! What every channel in a guild has in common: `discord.abc.GuildChannel` with its permission rules.

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use crate::GuildChannel as AnyGuildChannel;
use crate::abc::Snowflake;
use crate::channel::{CategoryChannel, GuildChannelData, OverwriteData};
use crate::channel_requests::{ChannelParams, CloneChannel, DeleteChannel, MoveChannel, SetPermissions};
use crate::enums::ChannelType;
use crate::guild::GuildStore;
use crate::member::{Member, MemberData, MemberOrUser};
use crate::role::{Role, RoleData};
use crate::user::{ClientUser, User};
use crate::utils::utcnow;
use crate::{Guild, Object, PermissionOverwrite, Permissions};

/// A role or a member, as the target of a permission overwrite.
///
/// Every method that takes one also accepts roles, members and users directly. In a list of several,
/// convert them with `into()`:
///
/// ```no_run
/// use discord::prelude::*;
///
/// # async fn f(guild: discord::Guild, member: discord::Member, role: discord::Role) -> discord::Result<()> {
/// let hidden = PermissionOverwrite::new().read_messages(false);
/// let visible = PermissionOverwrite::new().read_messages(true);
/// guild
///     .create_text_channel("secret")
///     .overwrites([(role.into(), hidden), (member.into(), visible)])
///     .await?;
/// # Ok(()) }
/// ```
///
/// An [`Object`] counts as a member, as in discord.py. Use `RoleId` for a role that you only have the
/// ID of.
#[derive(Clone, Debug)]
pub enum OverwriteTarget {
    /// A role.
    Role(Role),
    /// A member.
    Member(Member),
    /// A role that is not in the cache.
    RoleId(u64),
    /// A user who is not in the member cache.
    UserId(u64),
}

impl OverwriteTarget {
    /// Whether the target is a role and not a member.
    pub fn is_role(&self) -> bool {
        matches!(self, Self::Role(_) | Self::RoleId(_))
    }
}
impl Snowflake for OverwriteTarget {
    fn id(&self) -> u64 {
        match self {
            Self::Role(role) => role.id,
            Self::Member(member) => member.id,
            Self::RoleId(id) | Self::UserId(id) => *id,
        }
    }
}
impl PartialEq for OverwriteTarget {
    fn eq(&self, other: &Self) -> bool {
        self.is_role() == other.is_role() && self.id() == other.id()
    }
}
impl Eq for OverwriteTarget {}
impl Hash for OverwriteTarget {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id().hash(state);
    }
}

macro_rules! overwrite_target {
    ($($t:ty: $v:ident => $e:expr;)*) => { $(
        impl From<$t> for OverwriteTarget { fn from($v: $t) -> Self { $e } }
        impl From<&$t> for OverwriteTarget { fn from($v: &$t) -> Self { $v.clone().into() } }
    )* };
}
overwrite_target! {
    Role: role => Self::Role(role);
    Member: member => Self::Member(member);
    User: user => Self::UserId(user.id);
    ClientUser: user => Self::UserId(user.id);
    Object: object => Self::UserId(object.id);
    MemberOrUser: user => match user {
        MemberOrUser::Member(member) => Self::Member(member),
        MemberOrUser::User(user) => Self::UserId(user.id),
    };
}

impl OverwriteData {
    pub(crate) fn new(target: &OverwriteTarget, overwrite: PermissionOverwrite) -> Self {
        let (allow, deny) = overwrite.pair();
        let kind = u64::from(!target.is_role());
        Self { id: target.id(), kind, allow: allow.value(), deny: deny.value() }
    }
    pub(crate) fn is_role(&self) -> bool {
        self.kind == 0
    }
    pub(crate) fn overwrite(&self) -> PermissionOverwrite {
        PermissionOverwrite::from_pair(
            Permissions::from_value(self.allow),
            Permissions::from_value(self.deny),
        )
    }
    pub(crate) fn to_json(self) -> serde_json::Value {
        serde_json::json!({
            "id": self.id.to_string(), "type": self.kind,
            "allow": self.allow.to_string(), "deny": self.deny.to_string(),
        })
    }
}

impl GuildChannelData {
    /// The overwrites with the one for `@everyone` first.
    pub(crate) fn sorted_overwrites(&self, guild_id: u64) -> Vec<OverwriteData> {
        let mut overwrites = self.overwrites.to_vec();
        if let Some(index) = overwrites.iter().position(|o| o.is_role() && o.id == guild_id) {
            overwrites.swap(0, index);
        }
        overwrites
    }

    /// Voice channels are listed below all others.
    pub(crate) fn sorting_bucket(&self) -> ChannelType {
        match self.kind {
            ChannelType::Voice | ChannelType::StageVoice => ChannelType::Voice,
            ChannelType::Category => ChannelType::Category,
            _ => ChannelType::Text,
        }
    }

    /// Applies the rules that depend on the type of channel.
    fn finish_permissions(&self, mut base: Permissions) -> Permissions {
        let voice = Permissions::voice();
        match self.kind {
            ChannelType::Category => {}
            ChannelType::Voice | ChannelType::StageVoice => {
                apply_implicit_permissions(&mut base, |base| base.send_messages);
                // Voice channels cannot be edited by people who can't connect to them. It also implicitly
                // denies all other voice permissions.
                if !base.connect {
                    base.handle_overwrite(0, voice.manage_channels(true).manage_roles(true).value());
                }
            }
            _ => {
                apply_implicit_permissions(&mut base, |base| base.send_messages);
                base.handle_overwrite(0, voice.value());
            }
        }
        base
    }
}

/// Some permissions are useless without others, so Discord treats them as denied.
fn apply_implicit_permissions(base: &mut Permissions, can_send: impl Fn(&Permissions) -> bool) {
    if !can_send(base) {
        base.send_tts_messages = false;
        base.mention_everyone = false;
        base.embed_links = false;
        base.attach_files = false;
    }
    if !base.read_messages {
        base.handle_overwrite(0, Permissions::all_channel().value());
    }
}

/// Whose permissions to work out.
enum Subject<'a> {
    Role { id: u64, permissions: u64 },
    Member { id: u64, roles: &'a [u64], timed_out: bool },
}

impl<'a> Subject<'a> {
    fn member(member: &'a MemberData) -> Self {
        let timed_out = member.timed_out_until.is_some_and(|until| utcnow() < until);
        Self::Member { id: member.user.id, roles: &member.roles, timed_out }
    }
    fn role(role: &RoleData) -> Self {
        Self::Role { id: role.id, permissions: role.permissions }
    }
    fn id(&self) -> u64 {
        match self {
            Self::Role { id, .. } | Self::Member { id, .. } => *id,
        }
    }
}

/// The part of `permissions_for` that does not depend on the type of channel.
fn base_permissions(
    guild: &Guild,
    store: &GuildStore,
    self_id: Option<u64>,
    overwrites: &[OverwriteData],
    subject: &Subject<'_>,
) -> Permissions {
    if guild.owner_id == Some(subject.id()) {
        return Permissions::all();
    }
    let Some(default) = store.roles.get(&guild.id) else {
        // Without roles, the bot is only installed for a user and not in the guild.
        return if self_id == Some(subject.id()) {
            Permissions::user_installed_permissions(true)
        } else {
            Permissions::none()
        };
    };
    let mut bits = default.permissions;
    match subject {
        Subject::Role { permissions, .. } => bits |= permissions,
        Subject::Member { roles, .. } => {
            for role in roles.iter().filter_map(|id| store.roles.get(id)) {
                bits |= role.permissions;
            }
        }
    }
    let mut base = Permissions::from_value(bits);
    if base.administrator {
        return Permissions::all();
    }

    let is_everyone = |o: &&OverwriteData| o.is_role() && o.id == guild.id;
    if let Some(everyone) = overwrites.iter().find(is_everyone) {
        base.handle_overwrite(everyone.allow, everyone.deny);
    }
    // The overwrites of all roles count together, so that one role can allow what another denies.
    let (mut allow, mut deny) = (0, 0);
    for overwrite in overwrites.iter().filter(|o| o.is_role() && o.id != guild.id) {
        let applies = match subject {
            Subject::Role { id, .. } => *id == overwrite.id,
            Subject::Member { roles, .. } => roles.contains(&overwrite.id),
        };
        if applies {
            allow |= overwrite.allow;
            deny |= overwrite.deny;
        }
    }
    base.handle_overwrite(allow, deny);

    if let Subject::Member { id, timed_out, .. } = subject {
        if let Some(own) = overwrites.iter().find(|o| !o.is_role() && o.id == *id) {
            base.handle_overwrite(own.allow, own.deny);
        }
        // This has to come last, because nothing overrides a timeout.
        if *timed_out {
            base = Permissions::from_value(base.value() & Permissions::timeout_mask());
        }
    }
    base
}

/// What a member can do in a guild, without regard to channels.
pub(crate) fn guild_permissions(guild: &Guild, member: &MemberData) -> Permissions {
    base_permissions(guild, &guild.store.read(), guild.state.self_id(), &[], &Subject::member(member))
}

fn base_permissions_for(channel: &AnyGuildChannel, target: &OverwriteTarget) -> Permissions {
    let guild = channel.guild();
    let self_id = guild.state.self_id();
    let store = guild.store.read();
    let subject = match target {
        OverwriteTarget::Role(role) => Subject::role(role),
        OverwriteTarget::Member(member) => Subject::member(member),
        OverwriteTarget::RoleId(id) => match store.roles.get(id) {
            Some(role) => Subject::role(role),
            None => Subject::Role { id: *id, permissions: 0 },
        },
        OverwriteTarget::UserId(id) => match store.members.get(id) {
            Some(member) => Subject::member(member),
            None => Subject::Member { id: *id, roles: &[], timed_out: false },
        },
    };
    base_permissions(guild, &store, self_id, &channel.overwrites, &subject)
}

/// The permissions in a thread, which come from its parent.
pub(crate) fn thread_permissions(parent: &AnyGuildChannel, target: &OverwriteTarget) -> Permissions {
    let mut base = base_permissions_for(parent, target);
    apply_implicit_permissions(&mut base, |base| base.send_messages_in_threads);
    base
}

/// The cached members who can see a channel.
pub(crate) fn members_who_can_read(guild: &Guild, channel: &GuildChannelData) -> Vec<Member> {
    let self_id = guild.state.self_id();
    let store = guild.store.read();
    let can_read = |member: &&Arc<MemberData>| {
        let base = base_permissions(guild, &store, self_id, &channel.overwrites, &Subject::member(member));
        channel.finish_permissions(base).read_messages
    };
    store.members.values().filter(can_read).map(|member| guild.member(member)).collect()
}

/// What the channels in a guild have in common. Threads are not included.
///
/// It is implemented by every channel type and by the [`GuildChannel`](crate::GuildChannel) enum, which
/// is what [`Guild::get_channel`] returns. The prelude brings it into scope.
pub trait GuildChannel: Snowflake + Clone + Into<AnyGuildChannel> {
    /// The guild the channel belongs to.
    fn guild(&self) -> &Guild;

    #[doc(hidden)]
    fn channel_data(&self) -> &GuildChannelData;

    #[doc(hidden)]
    fn from_guild_channel(channel: AnyGuildChannel) -> Option<Self>;

    /// The name of the channel.
    fn name(&self) -> &str {
        &self.channel_data().name
    }

    /// The position in the channel list, starting at 0.
    fn position(&self) -> i32 {
        self.channel_data().position
    }

    /// Text that mentions the channel.
    fn mention(&self) -> String {
        format!("<#{}>", self.id())
    }

    /// A link that opens the channel in the client.
    fn jump_url(&self) -> String {
        format!("https://discord.com/channels/{}/{}", self.guild().id, self.id())
    }

    /// The category the channel is in, if any.
    fn category(&self) -> Option<CategoryChannel> {
        match self.guild().get_channel(self.channel_data().category_id?)? {
            AnyGuildChannel::Category(category) => Some(category),
            _ => None,
        }
    }

    /// Whether the overwrites are the same as those of the category. False without a category.
    fn permissions_synced(&self) -> bool {
        let sorted = |channel: &GuildChannelData| {
            let mut list: Vec<_> =
                channel.overwrites.iter().map(|o| (o.id, o.kind, o.overwrite().pair())).collect();
            list.sort_by_key(|(id, kind, _)| (*id, *kind));
            list
        };
        self.category().is_some_and(|category| sorted(&category) == sorted(self.channel_data()))
    }

    /// The roles with an overwrite in this channel, with the permissions they have here.
    fn changed_roles(&self) -> Vec<Role> {
        let guild = self.guild();
        let overwrites = self.channel_data().sorted_overwrites(guild.id);
        let changed = overwrites.iter().filter(|o| o.is_role()).filter_map(|overwrite| {
            let role = guild.get_role(overwrite.id)?;
            let mut permissions = role.permissions();
            permissions.handle_overwrite(overwrite.allow, overwrite.deny);
            let data = RoleData { permissions: permissions.value(), ..(*role.data).clone() };
            Some(guild.role(&Arc::new(data)))
        });
        changed.collect()
    }

    /// The overwrites of the channel. The one for `@everyone` comes first, if there is one.
    ///
    /// The list can be changed and passed to `edit` or to one of the `create_*_channel` methods.
    fn overwrites(&self) -> Vec<(OverwriteTarget, PermissionOverwrite)> {
        let guild = self.guild();
        let overwrites = self.channel_data().sorted_overwrites(guild.id);
        let resolve = |overwrite: &OverwriteData| {
            let id = overwrite.id;
            let target = if overwrite.is_role() {
                guild.get_role(id).map_or(OverwriteTarget::RoleId(id), OverwriteTarget::Role)
            } else {
                guild.get_member(id).map_or(OverwriteTarget::UserId(id), OverwriteTarget::Member)
            };
            (target, overwrite.overwrite())
        };
        overwrites.iter().map(resolve).collect()
    }

    /// The overwrite for a role or member. It is empty if there is none.
    fn overwrites_for(&self, obj: impl Into<OverwriteTarget>) -> PermissionOverwrite {
        let id = obj.into().id();
        let found = self.channel_data().overwrites.iter().find(|overwrite| overwrite.id == id);
        found.map(OverwriteData::overwrite).unwrap_or_default()
    }

    /// Works out what a member or role can do in this channel.
    ///
    /// This takes into account:
    ///
    /// - the owner of the guild and administrators, who can do everything
    /// - the roles of the member
    /// - the overwrites of the channel for `@everyone`, the roles and the member
    /// - permissions that are useless without another one, such as attaching files without being able
    ///   to send messages
    /// - timeouts
    /// - bots that are installed for a user and not in the guild
    ///
    /// For a role, it is what someone with only that role could do. For a plain user it is what the
    /// cached member can do, or someone without any roles.
    ///
    /// ```no_run
    /// # use discord::prelude::*;
    /// # async fn f(channel: discord::TextChannel, message: discord::Message) -> discord::Result<()> {
    /// if channel.permissions_for(&message.author).manage_messages {
    ///     channel.purge().limit(10).await?;
    /// }
    /// # Ok(()) }
    /// ```
    fn permissions_for(&self, obj: impl Into<OverwriteTarget>) -> Permissions {
        let base = base_permissions_for(&self.clone().into(), &obj.into());
        self.channel_data().finish_permissions(base)
    }

    /// Replaces the overwrite for a role or member.
    ///
    /// Needs the `manage_roles` permission. Every permission is a method on the returned builder:
    ///
    /// ```no_run
    /// # use discord::prelude::*;
    /// # async fn f(channel: discord::TextChannel, member: discord::Member) -> discord::Result<()> {
    /// channel.set_permissions(&member).read_messages(true).send_messages(false).await?;
    /// // Deletes the overwrite.
    /// channel.set_permissions(&member).overwrite(None).await?;
    /// // Changes the existing overwrite instead of replacing it.
    /// let mut overwrite = channel.overwrites_for(&member);
    /// overwrite.add_reactions = Some(false);
    /// channel.set_permissions(&member).overwrite(overwrite).await?;
    /// # Ok(()) }
    /// ```
    fn set_permissions(&self, target: impl Into<OverwriteTarget>) -> SetPermissions {
        SetPermissions::new(self.guild().state.clone(), self.id(), target.into(), None)
    }

    /// Moves the channel relative to others; `move` in discord.py. Use `edit().position(..)` for an
    /// exact position.
    ///
    /// Needs the `manage_channels` permission. Exactly one of `beginning`, `end`, `before` and `after`
    /// has to be set.
    ///
    /// ```no_run
    /// # use discord::prelude::*;
    /// # async fn f(channel: discord::TextChannel, other: discord::TextChannel) -> discord::Result<()> {
    /// channel.move_().after(&other).category(other.category()).sync_permissions(true).await?;
    /// # Ok(()) }
    /// ```
    fn move_(&self) -> MoveChannel {
        MoveChannel::new(self.clone().into(), None, None, None)
    }

    /// Creates a channel with the same settings; `clone` in discord.py, which has another meaning in
    /// Rust.
    ///
    /// Needs the `manage_channels` permission.
    fn clone_channel(&self) -> CloneChannel<Self> {
        CloneChannel { channel: self.clone(), params: ChannelParams::default() }
    }

    /// Deletes the channel. Needs the `manage_channels` permission.
    fn delete(&self) -> DeleteChannel {
        DeleteChannel::new(self.guild().state.clone(), self.id())
    }
}

/// What direct messages and group chats have in common.
pub trait PrivateChannel: Snowflake {
    /// The bot's own user.
    fn me(&self) -> ClientUser;
}
impl PrivateChannel for crate::DMChannel {
    fn me(&self) -> ClientUser {
        self.state.client().user()
    }
}
impl PrivateChannel for crate::GroupChannel {
    fn me(&self) -> ClientUser {
        self.state.client().user()
    }
}
