//! Audit logs: who did what in a guild.

use std::fmt;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::abc::{Snowflake, SnowflakeTime};
use crate::asset::Asset;
use crate::automod::{AutoModRule, AutoModRuleAction, AutoModRulePayload, AutoModTrigger};
use crate::channel::{DefaultReactionData, ForumTagData, GuildChannel, OverwriteData};
use crate::enums::*;
use crate::flags::{ChannelFlags, InviteFlags, SystemChannelFlags};
use crate::integrations::{IntegrationPayload, PartialIntegration};
use crate::internal;
use crate::invite::InviteChannel;
use crate::member::MemberOrUser;
use crate::onboarding::{OnboardingPrompt, OnboardingPromptOption};
use crate::user::{User, UserData};
use crate::utils::{AsyncIterator, DateTime};
use crate::{
    Channel, Colour, Emoji, ForumTag, Guild, GuildSticker, Invite, PartialEmoji, PermissionOverwrite,
    Permissions, Role, ScheduledEvent, StageInstance, Thread,
};

use stand_ins::{AppCommand, AppCommandPermissions, Webhook};

/// discord.py's `Union[T, Object]`: a model from the cache, or only an ID if it is not there, for
/// example because it was deleted.
#[derive(Clone, Debug)]
pub enum OrObject<T> {
    /// The model.
    Model(T),
    /// Only the ID.
    Object {
        /// The ID of what could not be found.
        id: u64,
        /// The name. Only known for some roles in audit logs.
        name: Option<String>,
    },
}

impl<T> OrObject<T> {
    pub(crate) fn new(model: Option<T>, id: u64) -> Self {
        model.map_or(Self::Object { id, name: None }, Self::Model)
    }

    /// The model, if it was found.
    pub fn as_model(&self) -> Option<&T> {
        match self {
            Self::Model(model) => Some(model),
            Self::Object { .. } => None,
        }
    }
}

impl<T: Snowflake> OrObject<T> {
    /// The ID, which is always known.
    pub fn id(&self) -> u64 {
        match self {
            Self::Model(model) => model.id(),
            Self::Object { id, .. } => *id,
        }
    }
}

impl<T: Snowflake> Snowflake for OrObject<T> {
    fn id(&self) -> u64 {
        self.id()
    }
}
impl<T: Snowflake> PartialEq for OrObject<T> {
    fn eq(&self, other: &Self) -> bool {
        self.id() == other.id()
    }
}
impl<T: Snowflake> Eq for OrObject<T> {}
impl<T: Snowflake> std::hash::Hash for OrObject<T> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.id().hash(state);
    }
}

/// Models that Discord sends along with a page of entries.
#[derive(Default)]
struct Related {
    users: Vec<User>,
    integrations: Vec<PartialIntegration>,
    app_commands: Vec<AppCommand>,
    automod_rules: Vec<AutoModRule>,
    webhooks: Vec<Webhook>,
}

fn by_id<T: Snowflake + Clone>(models: &[T], id: u64) -> Option<T> {
    models.iter().find(|model| model.id() == id).cloned()
}

/// What is needed to turn the IDs in an entry into models.
struct Context {
    guild: Guild,
    action: AuditLogAction,
    target_id: Option<u64>,
    related: Arc<Related>,
}

impl Context {
    fn user(&self, id: u64) -> Option<MemberOrUser> {
        if let Some(member) = self.guild.get_member(id) {
            return Some(member.into());
        }
        by_id(&self.related.users, id).or_else(|| self.guild.state.get_user(id)).map(Into::into)
    }

    fn channel(&self, id: u64) -> OrObject<GuildChannel> {
        OrObject::new(self.guild.get_channel(id), id)
    }

    fn channel_or_thread(&self, id: u64) -> OrObject<Channel> {
        OrObject::new(self.guild.get_channel_or_thread(id), id)
    }

    fn role(&self, id: u64, name: Option<&str>) -> OrObject<Role> {
        match self.guild.get_role(id) {
            Some(role) => OrObject::Model(role),
            None => OrObject::Object { id, name: name.map(ToOwned::to_owned) },
        }
    }

    fn integration_of(&self, application_id: u64) -> Option<PartialIntegration> {
        let mut integrations = self.related.integrations.iter();
        integrations.find(|integration| integration.application_id == Some(application_id)).cloned()
    }

    fn extra(&self, options: &Value) -> Option<AuditLogExtra> {
        use AuditLogAction as Action;
        if options.as_object()?.is_empty() {
            return None;
        }
        let id = |key: &str| internal::opt_id(&options[key]).ok().flatten();
        let number = |key: &str| id(key).map(|number| number as u32);
        let text = |key: &str| options[key].as_str().map(ToOwned::to_owned);
        Some(match self.action {
            Action::MemberPrune => AuditLogExtra::MemberPrune {
                delete_member_days: number("delete_member_days")?,
                members_removed: number("members_removed")?,
            },
            Action::MemberMove | Action::MessageDelete => AuditLogExtra::MemberMoveOrMessageDelete {
                channel: self.channel_or_thread(id("channel_id")?),
                count: number("count")?,
            },
            Action::MemberDisconnect => AuditLogExtra::MemberDisconnect { count: number("count")? },
            Action::MessageBulkDelete => AuditLogExtra::MessageBulkDelete { count: number("count")? },
            Action::Kick | Action::MemberRoleUpdate => {
                AuditLogExtra::MemberKickOrMemberRoleUpdate { integration_type: text("integration_type") }
            }
            Action::MessagePin | Action::MessageUnpin => AuditLogExtra::PinAction {
                channel: self.channel_or_thread(id("channel_id")?),
                message_id: id("message_id")?,
            },
            Action::AutomodBlockMessage
            | Action::AutomodFlagMessage
            | Action::AutomodTimeoutMember
            | Action::AutomodQuarantineUser => AuditLogExtra::AutoModAction {
                automod_rule_name: text("auto_moderation_rule_name")?,
                automod_rule_trigger_type: AutoModRuleTriggerType::deserialize(
                    &options["auto_moderation_rule_trigger_type"],
                )
                .ok()?,
                channel: id("channel_id").map(|id| self.channel_or_thread(id)),
            },
            Action::OverwriteCreate | Action::OverwriteUpdate | Action::OverwriteDelete => {
                match (id("type")?, id("id")?) {
                    (0, id) => AuditLogExtra::Role(self.role(id, options["role_name"].as_str())),
                    (1, id) => AuditLogExtra::Member(OrObject::new(self.user(id), id)),
                    _ => return None,
                }
            }
            Action::StageInstanceCreate | Action::StageInstanceUpdate | Action::StageInstanceDelete => {
                AuditLogExtra::StageInstanceAction { channel: self.channel(id("channel_id")?) }
            }
            Action::AppCommandPermissionUpdate => {
                let id = id("application_id")?;
                AuditLogExtra::Integration(OrObject::new(self.integration_of(id), id))
            }
            _ => return None,
        })
    }
}

/// What an entry was about. The type depends on the action; see [`AuditLogAction`].
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum AuditLogTarget {
    /// The guild itself.
    Guild(Guild),
    /// A channel.
    Channel(GuildChannel),
    /// A thread.
    Thread(Thread),
    /// A member, or a user who is not in the guild.
    User(MemberOrUser),
    /// A role.
    Role(Role),
    /// An invite. It is put together from the changes, so that it also exists for deleted invites.
    Invite(Box<Invite>),
    /// An integration.
    Integration(PartialIntegration),
    /// An application command.
    AppCommand(AppCommand),
    /// An AutoMod rule.
    AutoModRule(AutoModRule),
    /// A webhook.
    Webhook(Webhook),
    /// An emoji of the guild.
    Emoji(Emoji),
    /// A sticker of the guild.
    Sticker(GuildSticker),
    /// A stage instance.
    StageInstance(StageInstance),
    /// A scheduled event.
    ScheduledEvent(ScheduledEvent),
    /// Something that was deleted or is not in the cache. The action tells what it was.
    Object(crate::Object),
}

impl AuditLogTarget {
    /// The ID of the target. Invites have none.
    pub fn id(&self) -> Option<u64> {
        Some(match self {
            Self::Guild(guild) => guild.id,
            Self::Channel(channel) => channel.id,
            Self::Thread(thread) => thread.id,
            Self::User(user) => user.id,
            Self::Role(role) => role.id,
            Self::Integration(integration) => integration.id,
            Self::AppCommand(command) => command.id,
            Self::AutoModRule(rule) => rule.id,
            Self::Webhook(webhook) => webhook.id,
            Self::Emoji(emoji) => emoji.id,
            Self::Sticker(sticker) => sticker.id,
            Self::StageInstance(instance) => instance.id,
            Self::ScheduledEvent(event) => event.id,
            Self::Object(object) => object.id,
            Self::Invite(_) => return None,
        })
    }
}

/// Information that only some actions have.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum AuditLogExtra {
    /// Members were pruned.
    MemberPrune {
        /// How many days the members had been inactive.
        delete_member_days: u32,
        /// How many members were removed.
        members_removed: u32,
    },
    /// Members were moved to another voice channel, or messages were deleted.
    MemberMoveOrMessageDelete {
        /// Where the members were moved to, or where the messages were.
        channel: OrObject<Channel>,
        /// How many members or messages it were.
        count: u32,
    },
    /// Members were disconnected from voice.
    MemberDisconnect {
        /// How many members it were.
        count: u32,
    },
    /// A message was pinned or unpinned.
    PinAction {
        /// Where the message is.
        channel: OrObject<Channel>,
        /// The message.
        message_id: u64,
    },
    /// A stage instance was started, changed or ended.
    StageInstanceAction {
        /// The stage channel.
        channel: OrObject<GuildChannel>,
    },
    /// Messages were deleted in bulk.
    MessageBulkDelete {
        /// How many messages it were.
        count: u32,
    },
    /// AutoMod did something.
    AutoModAction {
        /// The name of the rule.
        automod_rule_name: String,
        /// The type of trigger of the rule.
        automod_rule_trigger_type: AutoModRuleTriggerType,
        /// Where it happened. `None` if a member was quarantined right after joining.
        channel: Option<OrObject<Channel>>,
    },
    /// A member was kicked, or their roles changed.
    MemberKickOrMemberRoleUpdate {
        /// The type of the integration that did it, if one did.
        integration_type: Option<String>,
    },
    /// The member whose permission overwrite was changed.
    Member(OrObject<MemberOrUser>),
    /// The role whose permission overwrite was changed.
    Role(OrObject<Role>),
    /// The application whose command permissions were changed.
    Integration(OrObject<PartialIntegration>),
}

impl AuditLogExtra {
    /// How many members or messages were affected, for actions that count them.
    pub fn count(&self) -> Option<u32> {
        match self {
            Self::MemberMoveOrMessageDelete { count, .. }
            | Self::MemberDisconnect { count }
            | Self::MessageBulkDelete { count } => Some(*count),
            _ => None,
        }
    }

    /// The ID of the channel in which it happened, for actions that have one.
    pub fn channel_id(&self) -> Option<u64> {
        match self {
            Self::MemberMoveOrMessageDelete { channel, .. } | Self::PinAction { channel, .. } => {
                Some(channel.id())
            }
            Self::StageInstanceAction { channel } => Some(channel.id()),
            Self::AutoModAction { channel, .. } => channel.as_ref().map(OrObject::id),
            _ => None,
        }
    }
}

/// The value of [`AuditLogDiff::type_`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AuditLogType {
    /// The type of a channel or thread. Permission overwrites end up here too: 0 is a role and 1 a
    /// member.
    Channel(ChannelType),
    /// The type of a sticker.
    Sticker(StickerType),
    /// The type of a webhook.
    Webhook(WebhookType),
    /// The type of an integration, such as `twitch`.
    Integration(String),
    /// The type of an onboarding prompt.
    OnboardingPrompt(OnboardingPromptType),
}

/// The value of [`AuditLogDiff::flags`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum AuditLogFlags {
    /// The flags of a channel or thread.
    Channel(ChannelFlags),
    /// The flags of an invite.
    Invite(InviteFlags),
    /// The raw flags of anything else.
    Other(u64),
}

/// Who a permission overwrite in [`AuditLogDiff::overwrites`] is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuditLogOverwriteTarget {
    /// A role.
    Role(OrObject<Role>),
    /// A member.
    Member(OrObject<MemberOrUser>),
}

/// The state of something before or after a change. Which attributes are set depends on the action.
///
/// The methods return `None` both for attributes that did not change and for those that have no value.
/// [`get`](Self::get) tells the two apart, and also finds attributes that this library does not know.
///
/// ```no_run
/// # fn f(entry: discord::AuditLogEntry) {
/// if let (Some(old), Some(new)) = (entry.before().name(), entry.after().name()) {
///     println!("{old} is now called {new}");
/// }
/// # }
/// ```
#[derive(Clone)]
pub struct AuditLogDiff {
    context: Arc<Context>,
    /// Discord's values under discord.py's names, in the order in which they arrived.
    values: Vec<(Box<str>, Value)>,
}

impl AuditLogDiff {
    fn new(context: &Arc<Context>) -> Self {
        Self { context: context.clone(), values: Vec::new() }
    }

    fn set(&mut self, name: &str, value: Value) {
        match self.values.iter_mut().find(|(other, _)| **other == *name) {
            Some((_, old)) => *old = value,
            None => self.values.push((name.into(), value)),
        }
    }

    fn set_colours(&mut self, colours: Option<&Value>) {
        for (key, names) in [
            ("primary_color", ["color", "colour"]),
            ("secondary_color", ["secondary_color", "secondary_colour"]),
            ("tertiary_color", ["tertiary_color", "tertiary_colour"]),
        ] {
            let value = colours.map_or(Value::Null, |colours| colours[key].clone());
            names.into_iter().for_each(|name| self.set(name, value.clone()));
        }
    }

    /// Creates the trigger if there is none yet, and adds words to one of its lists.
    fn extend_trigger(&mut self, type_: i32, list: &str, words: &[Value]) {
        if self.get("trigger").is_none() {
            self.set("trigger", json!({ "type": type_, "metadata": {} }));
        }
        let Some((_, trigger)) = self.values.iter_mut().find(|(name, _)| **name == *"trigger") else {
            return;
        };
        let Some(metadata) = trigger["metadata"].as_object_mut() else { return };
        if !words.is_empty()
            && let Value::Array(list) = metadata.entry(list).or_insert_with(|| json!([]))
        {
            list.extend_from_slice(words);
        }
    }

    /// The raw value of an attribute, by discord.py's name for it. `None` means that the attribute is
    /// not part of the change, and `Some(Value::Null)` that it has no value on this side.
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.values.iter().find(|(other, _)| **other == *name).map(|(_, value)| value)
    }

    /// The names and raw values of all attributes that are set.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.values.iter().map(|(name, value)| (&**name, value))
    }

    /// How many attributes are set.
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// Whether no attribute is set.
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

impl fmt::Debug for AuditLogDiff {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<AuditLogDiff")?;
        for (name, value) in self.iter() {
            write!(f, " {name}={value}")?;
        }
        f.write_str(">")
    }
}

/// Turns raw values into models. Each function gets a value that is not null.
mod transform {
    use super::*;

    pub(super) fn parse<'a, T: Deserialize<'a>>(_: &'a AuditLogDiff, value: &'a Value) -> Option<T> {
        T::deserialize(value).ok()
    }

    fn id(value: &Value) -> Option<u64> {
        internal::id(value).ok()
    }

    pub(super) fn snowflake(_: &AuditLogDiff, value: &Value) -> Option<u64> {
        id(value)
    }

    pub(super) fn colour(_: &AuditLogDiff, value: &Value) -> Option<Colour> {
        Some(Colour::new(u32::deserialize(value).ok()?))
    }

    pub(super) fn guild(diff: &AuditLogDiff, value: &Value) -> Option<Guild> {
        diff.context.guild.state.get_guild(id(value)?)
    }

    pub(super) fn user(diff: &AuditLogDiff, value: &Value) -> Option<MemberOrUser> {
        diff.context.user(id(value)?)
    }

    pub(super) fn channel(diff: &AuditLogDiff, value: &Value) -> Option<OrObject<GuildChannel>> {
        Some(diff.context.channel(id(value)?))
    }

    pub(super) fn channels(diff: &AuditLogDiff, value: &Value) -> Option<Vec<OrObject<Channel>>> {
        Some(value.as_array()?.iter().filter_map(id).map(|id| diff.context.channel_or_thread(id)).collect())
    }

    /// Member updates have objects with `id` and `name`, AutoMod rules only have IDs.
    pub(super) fn roles(diff: &AuditLogDiff, value: &Value) -> Option<Vec<OrObject<Role>>> {
        let role = |role: &Value| {
            let id = id(role).or_else(|| id(&role["id"]))?;
            Some(diff.context.role(id, role["name"].as_str()))
        };
        Some(value.as_array()?.iter().filter_map(role).collect())
    }

    pub(super) fn overwrites(
        diff: &AuditLogDiff,
        value: &Value,
    ) -> Option<Vec<(AuditLogOverwriteTarget, PermissionOverwrite)>> {
        let overwrite = |value: &Value| {
            let data = OverwriteData::deserialize(value).ok()?;
            let target = if data.kind == 0 {
                AuditLogOverwriteTarget::Role(diff.context.role(data.id, None))
            } else {
                AuditLogOverwriteTarget::Member(OrObject::new(diff.context.user(data.id), data.id))
            };
            let (allow, deny) = (Permissions::from_value(data.allow), Permissions::from_value(data.deny));
            Some((target, PermissionOverwrite::from_pair(allow, deny)))
        };
        Some(value.as_array()?.iter().filter_map(overwrite).collect())
    }

    fn asset(diff: &AuditLogDiff, value: &Value, folder: &str, id: u64, can_move: bool) -> Option<Asset> {
        let hash = value.as_str()?;
        let animated = can_move && hash.starts_with("a_");
        let format = if animated { "gif" } else { "png" };
        let path = format!("/{folder}/{id}/{hash}.{format}?size=1024");
        Some(Asset::new(&diff.context.guild.state.http, path, hash, animated))
    }

    fn guild_image(diff: &AuditLogDiff, value: &Value, folder: &str) -> Option<Asset> {
        asset(diff, value, folder, diff.context.guild.id, true)
    }

    pub(super) fn splash(diff: &AuditLogDiff, value: &Value) -> Option<Asset> {
        guild_image(diff, value, "splashes")
    }

    pub(super) fn discovery_splash(diff: &AuditLogDiff, value: &Value) -> Option<Asset> {
        guild_image(diff, value, "discovery-splashes")
    }

    pub(super) fn banner(diff: &AuditLogDiff, value: &Value) -> Option<Asset> {
        guild_image(diff, value, "banners")
    }

    pub(super) fn icon(diff: &AuditLogDiff, value: &Value) -> Option<Asset> {
        if diff.context.action == AuditLogAction::GuildUpdate {
            return guild_image(diff, value, "icons");
        }
        asset(diff, value, "role-icons", diff.context.target_id?, false)
    }

    pub(super) fn avatar(diff: &AuditLogDiff, value: &Value) -> Option<Asset> {
        asset(diff, value, "avatars", diff.context.target_id?, true)
    }

    pub(super) fn cover_image(diff: &AuditLogDiff, value: &Value) -> Option<Asset> {
        asset(diff, value, "guild-events", diff.context.target_id?, false)
    }

    pub(super) fn type_(diff: &AuditLogDiff, value: &Value) -> Option<AuditLogType> {
        let action = diff.context.action.name();
        Some(if action.starts_with("sticker_") {
            AuditLogType::Sticker(parse(diff, value)?)
        } else if action.starts_with("integration_") {
            AuditLogType::Integration(parse(diff, value)?)
        } else if action.starts_with("webhook_") {
            AuditLogType::Webhook(parse(diff, value)?)
        } else if action.starts_with("onboarding_prompt_") {
            AuditLogType::OnboardingPrompt(parse(diff, value)?)
        } else {
            AuditLogType::Channel(parse(diff, value)?)
        })
    }

    pub(super) fn flags(diff: &AuditLogDiff, value: &Value) -> Option<AuditLogFlags> {
        let bits = internal::bits(value).ok()?;
        let action = diff.context.action.name();
        Some(if action.starts_with("channel_") || action.starts_with("thread_") {
            AuditLogFlags::Channel(ChannelFlags::from_value(bits))
        } else if action.starts_with("invite_") {
            AuditLogFlags::Invite(InviteFlags::from_value(bits))
        } else {
            AuditLogFlags::Other(bits)
        })
    }

    pub(super) fn system_channel_flags(_: &AuditLogDiff, value: &Value) -> Option<SystemChannelFlags> {
        Some(SystemChannelFlags::from_value(internal::bits(value).ok()?))
    }

    pub(super) fn app_command_permissions(
        diff: &AuditLogDiff,
        value: &Value,
    ) -> Option<Vec<AppCommandPermissions>> {
        Some(value.as_array()?.iter().filter_map(|value| parse(diff, value)).collect())
    }

    pub(super) fn trigger(_: &AuditLogDiff, value: &Value) -> Option<AutoModTrigger> {
        Some(AutoModTrigger::from_data(i32::deserialize(&value["type"]).ok()?, Some(&value["metadata"])))
    }

    pub(super) fn actions(_: &AuditLogDiff, value: &Value) -> Option<Vec<AutoModRuleAction>> {
        Some(value.as_array()?.iter().map(AutoModRuleAction::from_data).collect())
    }

    pub(super) fn emoji(_: &AuditLogDiff, value: &Value) -> Option<PartialEmoji> {
        Some(PartialEmoji::new(value.as_str()?))
    }

    pub(super) fn default_reaction_emoji(diff: &AuditLogDiff, value: &Value) -> Option<PartialEmoji> {
        parse::<DefaultReactionData>(diff, value)?.emoji()
    }

    pub(super) fn available_tags(diff: &AuditLogDiff, value: &Value) -> Option<Vec<ForumTag>> {
        let tags = value.as_array()?.iter().filter_map(|tag| parse::<ForumTagData>(diff, tag));
        Some(tags.map(|tag| ForumTag::from_data(&tag)).collect())
    }

    pub(super) fn applied_tags(diff: &AuditLogDiff, value: &Value) -> Option<Vec<OrObject<ForumTag>>> {
        let guild = &diff.context.guild;
        let thread = diff.context.target_id.and_then(|id| guild.get_thread(id));
        let parent = thread.and_then(|thread| guild.get_channel(thread.parent_id));
        let known = match &parent {
            Some(GuildChannel::Forum(forum)) => &*forum.available_tags,
            _ => &[],
        };
        let tag = |id| OrObject::new(known.iter().find(|tag| tag.id == id).map(ForumTag::from_data), id);
        Some(value.as_array()?.iter().filter_map(id).map(tag).collect())
    }

    pub(super) fn prompts(diff: &AuditLogDiff, value: &Value) -> Option<Vec<OnboardingPrompt>> {
        let prompts = value.as_array()?.iter();
        Some(prompts.filter_map(|data| OnboardingPrompt::from_dict(data, &diff.context.guild).ok()).collect())
    }

    pub(super) fn options(diff: &AuditLogDiff, value: &Value) -> Option<Vec<OnboardingPromptOption>> {
        let options = value.as_array()?.iter();
        let option = |data| OnboardingPromptOption::from_dict(data, &diff.context.guild).ok();
        Some(options.filter_map(option).collect())
    }
}

macro_rules! attributes {
    ($( $(#[$m:meta])* $name:ident: $t:ty = $transform:ident; )*) => {
        impl AuditLogDiff { $(
            $(#[$m])*
            pub fn $name(&self) -> Option<$t> {
                let value = self.get(stringify!($name).trim_end_matches('_'))?;
                if value.is_null() { None } else { transform::$transform(self, value) }
            }
        )* }
    };
}

attributes! {
    /// A name of something.
    name: &str = parse;
    /// The guild of something, if the bot is in it.
    guild: Guild = guild;
    /// The icon of the guild or role.
    icon: Asset = icon;
    /// The invite splash of the guild.
    splash: Asset = splash;
    /// The discovery splash of the guild.
    discovery_splash: Asset = discovery_splash;
    /// The banner of the guild.
    banner: Asset = banner;
    /// The owner of the guild.
    owner: MemberOrUser = user;
    /// The AFK channel of the guild.
    afk_channel: OrObject<GuildChannel> = channel;
    /// The channel for system messages.
    system_channel: OrObject<GuildChannel> = channel;
    /// The channel with the rules.
    rules_channel: OrObject<GuildChannel> = channel;
    /// The channel in which Discord posts updates for community guilds.
    public_updates_channel: OrObject<GuildChannel> = channel;
    /// How many seconds until someone is moved to the AFK channel.
    afk_timeout: u32 = parse;
    /// Whether moderators need two-factor authentication.
    mfa_level: MFALevel = parse;
    /// Whether the widget is on.
    widget_enabled: bool = parse;
    /// The channel that the widget invites to.
    widget_channel: OrObject<GuildChannel> = channel;
    /// The verification level of the guild.
    verification_level: VerificationLevel = parse;
    /// Which messages notify members by default.
    default_notifications: NotificationLevel = parse;
    /// Which messages are scanned for explicit content.
    explicit_content_filter: ContentFilter = parse;
    /// The code of the vanity invite.
    vanity_url_code: &str = parse;
    /// The position of a role or channel.
    position: i32 = parse;
    /// The type of a channel, sticker, webhook, integration or onboarding prompt.
    type_: AuditLogType = type_;
    /// The topic of a text or stage channel.
    topic: &str = parse;
    /// The bitrate of a voice channel.
    bitrate: u32 = parse;
    /// The permission overwrites of a channel.
    overwrites: Vec<(AuditLogOverwriteTarget, PermissionOverwrite)> = overwrites;
    /// The privacy level of a stage instance or scheduled event.
    privacy_level: PrivacyLevel = parse;
    /// The roles that were removed from a member (`before`) or added (`after`). Roles that no longer
    /// exist have an ID and a name.
    roles: Vec<OrObject<Role>> = roles;
    /// The nickname of a member.
    nick: &str = parse;
    /// Whether the member is deafened by the server.
    deaf: bool = parse;
    /// Whether the member is muted by the server.
    mute: bool = parse;
    /// The permissions of a role.
    permissions: Permissions = parse;
    /// The colour of a role.
    colour: Colour = colour;
    /// The colour of a role.
    color: Colour = colour;
    /// The second colour of a role with a gradient.
    secondary_colour: Colour = colour;
    /// The second colour of a role with a gradient.
    secondary_color: Colour = colour;
    /// The third colour of a role with a holographic style.
    tertiary_colour: Colour = colour;
    /// The third colour of a role with a holographic style.
    tertiary_color: Colour = colour;
    /// Whether members with the role are listed separately.
    hoist: bool = parse;
    /// Whether everyone can mention the role.
    mentionable: bool = parse;
    /// The code of an invite.
    code: &str = parse;
    /// The channel of an invite, webhook or scheduled event.
    channel: OrObject<GuildChannel> = channel;
    /// The user who created an invite.
    inviter: MemberOrUser = user;
    /// How often an invite can be used. 0 means no limit.
    max_uses: u32 = parse;
    /// How often an invite was used.
    uses: u32 = parse;
    /// How many seconds an invite is valid. 0 means forever.
    max_age: u32 = parse;
    /// Whether an invite only gives temporary membership.
    temporary: bool = parse;
    /// The permissions that an overwrite allows.
    allow: Permissions = parse;
    /// The permissions that an overwrite denies.
    deny: Permissions = parse;
    /// The ID of what was changed.
    id: u64 = snowflake;
    /// The avatar of a webhook.
    avatar: Asset = avatar;
    /// How many seconds members have to wait between messages.
    slowmode_delay: u32 = parse;
    /// The region of a voice channel, or `None` for automatic.
    rtc_region: &str = parse;
    /// The camera quality in a voice channel.
    video_quality_mode: VideoQualityMode = parse;
    /// The file format of a sticker.
    format_type: StickerFormatType = parse;
    /// The emoji of a sticker or soundboard sound.
    emoji: PartialEmoji = emoji;
    /// The emoji that is the icon of a role.
    unicode_emoji: &str = parse;
    /// The description of a guild, sticker or scheduled event.
    description: &str = parse;
    /// Whether a sticker or soundboard sound can be used.
    available: bool = parse;
    /// Whether a thread is archived.
    archived: bool = parse;
    /// Whether a thread is locked.
    locked: bool = parse;
    /// How many minutes of inactivity until a thread is archived.
    auto_archive_duration: u32 = parse;
    /// How many minutes until new threads in a channel are archived, by default.
    default_auto_archive_duration: u32 = parse;
    /// Whether members can add others to a private thread.
    invitable: bool = parse;
    /// When the timeout of a member ends, or `None` if they have none.
    timed_out_until: DateTime = parse;
    /// Whether the emoticons of an integration are synced.
    enable_emoticons: bool = parse;
    /// What an integration does with members whose subscription ends.
    expire_behaviour: ExpireBehaviour = parse;
    /// What an integration does with members whose subscription ends.
    expire_behavior: ExpireBehaviour = parse;
    /// How many days it takes until that happens.
    expire_grace_period: u32 = parse;
    /// The language of a community guild.
    preferred_locale: Locale = parse;
    /// After how many days of inactivity members without roles are kicked.
    prune_delete_days: u32 = parse;
    /// The status of a scheduled event.
    status: EventStatus = parse;
    /// Where a scheduled event takes place.
    entity_type: EntityType = parse;
    /// The cover image of a scheduled event.
    cover_image: Asset = cover_image;
    /// The permissions of an application command that changed.
    app_command_permissions: Vec<AppCommandPermissions> = app_command_permissions;
    /// Whether an AutoMod rule or the onboarding is on.
    enabled: bool = parse;
    /// When an AutoMod rule is checked.
    event_type: AutoModRuleEventType = parse;
    /// The type of trigger of an AutoMod rule.
    trigger_type: AutoModRuleTriggerType = parse;
    /// The trigger of an AutoMod rule.
    ///
    /// Its type can be wrong if Discord does not send it. After an update, `keyword_filter`,
    /// `regex_patterns` and `allow_list` only have what was removed (`before`) or added (`after`).
    trigger: AutoModTrigger = trigger;
    /// What an AutoMod rule does.
    actions: Vec<AutoModRuleAction> = actions;
    /// The roles that are exempt from an AutoMod rule.
    exempt_roles: Vec<OrObject<Role>> = roles;
    /// The channels and threads that are exempt from an AutoMod rule.
    exempt_channels: Vec<OrObject<Channel>> = channels;
    /// Whether the boost progress bar is shown.
    premium_progress_bar_enabled: bool = parse;
    /// Which system messages are sent.
    system_channel_flags: SystemChannelFlags = system_channel_flags;
    /// Whether a channel is age-restricted.
    nsfw: bool = parse;
    /// How many users fit in a voice or stage channel.
    user_limit: u32 = parse;
    /// The flags of a channel, thread or invite.
    flags: AuditLogFlags = flags;
    /// The slowmode delay of new threads in a channel.
    default_thread_slowmode_delay: u32 = parse;
    /// The tags on a forum post.
    applied_tags: Vec<OrObject<ForumTag>> = applied_tags;
    /// The tags that a forum offers.
    available_tags: Vec<ForumTag> = available_tags;
    /// The emoji on the reaction button of forum posts.
    default_reaction_emoji: PartialEmoji = default_reaction_emoji;
    /// The user who uploaded a soundboard sound.
    user: MemberOrUser = user;
    /// The volume of a soundboard sound, from 0 to 1.
    volume: f64 = parse;
    /// The options of an onboarding prompt.
    options: Vec<OnboardingPromptOption> = options;
    /// The channels that every new member sees.
    default_channels: Vec<OrObject<Channel>> = channels;
    /// The prompts of the onboarding.
    prompts: Vec<OnboardingPrompt> = prompts;
    /// The title of an onboarding prompt.
    title: &str = parse;
    /// Whether only one option of an onboarding prompt can be picked.
    single_select: bool = parse;
    /// Whether an onboarding prompt needs an answer.
    required: bool = parse;
    /// Whether a prompt is part of the onboarding.
    in_onboarding: bool = parse;
    /// What counts towards the minimum number of channels that onboarding needs.
    mode: OnboardingMode = parse;
}

/// One change as Discord sends it.
#[derive(Deserialize)]
struct Change {
    key: String,
    #[serde(default)]
    old_value: Option<Value>,
    #[serde(default)]
    new_value: Option<Value>,
}

/// discord.py's name for something that Discord calls differently.
fn attribute_name(key: &str) -> &str {
    match key {
        "color" => "colour",
        "owner_id" => "owner",
        "inviter_id" => "inviter",
        "channel_id" => "channel",
        "afk_channel_id" => "afk_channel",
        "system_channel_id" => "system_channel",
        "widget_channel_id" => "widget_channel",
        "rules_channel_id" => "rules_channel",
        "public_updates_channel_id" => "public_updates_channel",
        "permission_overwrites" => "overwrites",
        "splash_hash" => "splash",
        "banner_hash" => "banner",
        "discovery_splash_hash" => "discovery_splash",
        "icon_hash" => "icon",
        "avatar_hash" => "avatar",
        "rate_limit_per_user" => "slowmode_delay",
        "default_thread_rate_limit_per_user" => "default_thread_slowmode_delay",
        "guild_id" => "guild",
        "tags" | "emoji_name" => "emoji",
        "default_message_notifications" => "default_notifications",
        "communication_disabled_until" => "timed_out_until",
        "image_hash" => "cover_image",
        "user_id" => "user",
        "default_channel_ids" => "default_channels",
        other => other,
    }
}

/// What changed in an entry.
#[derive(Clone)]
#[non_exhaustive]
pub struct AuditLogChanges {
    /// The state before the change. If something was created, all attributes are `None`.
    pub before: AuditLogDiff,
    /// The state after the change. If something was deleted, all attributes are `None`.
    pub after: AuditLogDiff,
}

impl AuditLogChanges {
    fn new(context: &Arc<Context>, changes: Vec<Change>) -> Self {
        let mut before = AuditLogDiff::new(context);
        let mut after = AuditLogDiff::new(context);

        // Here every change is about a different role, member or channel, whose ID is the key.
        if context.action == AuditLogAction::AppCommandPermissionUpdate {
            let (old, new): (Vec<_>, Vec<_>) =
                changes.into_iter().map(|change| (change.old_value, change.new_value)).unzip();
            before.set("app_command_permissions", old.into_iter().flatten().collect());
            after.set("app_command_permissions", new.into_iter().flatten().collect());
            return Self { before, after };
        }

        let rule = context.target_id.and_then(|id| by_id(&context.related.automod_rules, id));
        let rule_type = rule.map(|rule| rule.trigger.type_.value());
        let trigger_type = rule_type.or_else(|| {
            let change = changes.iter().find(|change| change.key == "trigger_type")?;
            i32::deserialize(change.old_value.as_ref().or(change.new_value.as_ref())?).ok()
        });

        for Change { key, old_value, new_value } in changes {
            if let Some((sign, list)) =
                key.strip_prefix('$').map(|key| key.split_once('_').unwrap_or((key, "")))
                && matches!(sign, "add" | "remove")
            {
                let (first, second) =
                    if sign == "add" { (&mut before, &mut after) } else { (&mut after, &mut before) };
                let new_value = new_value.unwrap_or_else(|| json!([]));
                if list.is_empty() {
                    if first.get("roles").is_none() {
                        first.set("roles", json!([]));
                    }
                    second.set("roles", new_value);
                    continue;
                }
                if context.action == AuditLogAction::AutomodRuleUpdate {
                    let type_ = rule_type.unwrap_or(-1);
                    first.extend_trigger(type_, list, &[]);
                    second.extend_trigger(type_, list, new_value.as_array().map_or(&[], Vec::as_slice));
                    continue;
                }
                after.set(&key, new_value);
                continue;
            }
            if key == "trigger_metadata" {
                let type_ = trigger_type
                    .unwrap_or_else(|| guess_trigger_type([old_value.as_ref(), new_value.as_ref()]));
                before.set("trigger", json!({ "type": type_, "metadata": old_value }));
                after.set("trigger", json!({ "type": type_, "metadata": new_value }));
                continue;
            }
            if key == "colors" {
                before.set_colours(old_value.as_ref());
                after.set_colours(new_value.as_ref());
                continue;
            }
            let name = attribute_name(&key);
            before.set(name, old_value.unwrap_or_default());
            after.set(name, new_value.unwrap_or_default());
        }

        for diff in [&mut before, &mut after] {
            for (name, alias) in [("colour", "color"), ("expire_behavior", "expire_behaviour")] {
                if let Some(value) = diff.get(name).cloned() {
                    diff.set(alias, value);
                }
            }
        }
        Self { before, after }
    }
}

/// Tells the type of an AutoMod trigger from its settings.
fn guess_trigger_type(metadata: [Option<&Value>; 2]) -> i32 {
    let has = |key: &str| metadata.iter().flatten().any(|metadata| metadata.get(key).is_some());
    if has("presets") {
        AutoModRuleTriggerType::KeywordPreset.value()
    } else if has("keyword_filter") || has("regex_patterns") {
        AutoModRuleTriggerType::Keyword.value()
    } else if has("mention_total_limit") || has("mention_raid_protection_enabled") {
        AutoModRuleTriggerType::MentionSpam.value()
    } else if metadata.iter().flatten().all(|metadata| metadata.as_object().is_none_or(|map| map.is_empty()))
    {
        AutoModRuleTriggerType::Spam.value()
    } else {
        -1
    }
}

impl fmt::Debug for AuditLogChanges {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<AuditLogChanges before={:?} after={:?}>", self.before, self.after)
    }
}

/// An entry as Discord sends it.
#[derive(Deserialize)]
struct EntryPayload {
    #[serde(deserialize_with = "internal::id")]
    id: u64,
    /// Null in some broken entries.
    #[serde(default)]
    action_type: Option<AuditLogAction>,
    #[serde(default, deserialize_with = "internal::opt_id")]
    user_id: Option<u64>,
    #[serde(default, deserialize_with = "internal::opt_id")]
    target_id: Option<u64>,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    options: Value,
    #[serde(default, deserialize_with = "internal::lenient")]
    changes: Vec<Change>,
}

/// What is stored about an entry. Reach it through [`AuditLogEntry`], which dereferences to it.
#[non_exhaustive]
pub struct AuditLogEntryData {
    /// The entry's unique ID.
    pub id: u64,
    /// What was done.
    pub action: AuditLogAction,
    /// Who did it. A [`User`] if they are no longer in the guild. In the `audit_log_entry_create`
    /// event this depends on the cache.
    pub user: Option<MemberOrUser>,
    /// The ID of the user who did it.
    pub user_id: Option<u64>,
    /// The guild the entry belongs to.
    pub guild: Guild,
    /// The reason that was given.
    pub reason: Option<String>,
    /// Information that only some actions have.
    pub extra: Option<AuditLogExtra>,
    context: Arc<Context>,
    changes: AuditLogChanges,
}

/// An entry in the audit log of a guild.
#[derive(Clone)]
pub struct AuditLogEntry {
    data: Arc<AuditLogEntryData>,
}
handle!(AuditLogEntry => AuditLogEntryData);

impl AuditLogEntry {
    fn new(guild: &Guild, payload: EntryPayload, related: &Arc<Related>) -> Self {
        let action = payload.action_type.unwrap_or_default();
        let context = Arc::new(Context {
            guild: guild.clone(),
            action,
            target_id: payload.target_id,
            related: related.clone(),
        });
        let data = AuditLogEntryData {
            id: payload.id,
            action,
            user: payload.user_id.and_then(|id| context.user(id)),
            user_id: payload.user_id,
            guild: guild.clone(),
            reason: payload.reason,
            extra: context.extra(&payload.options),
            changes: AuditLogChanges::new(&context, payload.changes),
            context,
        };
        Self { data: Arc::new(data) }
    }

    /// For GUILD_AUDIT_LOG_ENTRY_CREATE. Users come from the cache.
    pub(crate) fn from_event(guild: &Guild, raw: &str) -> serde_json::Result<Self> {
        Ok(Self::new(guild, serde_json::from_str(raw)?, &Arc::default()))
    }

    /// Whether the action created, updated or deleted something. `None` for actions such as kicks.
    pub fn category(&self) -> Option<AuditLogActionCategory> {
        self.action.category()
    }

    /// What was changed.
    pub fn changes(&self) -> &AuditLogChanges {
        &self.data.changes
    }

    /// The target before the change.
    pub fn before(&self) -> &AuditLogDiff {
        &self.data.changes.before
    }

    /// The target after the change.
    pub fn after(&self) -> &AuditLogDiff {
        &self.data.changes.after
    }

    /// What the action was done to, as far as it is known.
    ///
    /// ```no_run
    /// # use discord::{AuditLogEntry, AuditLogTarget};
    /// # fn f(entry: AuditLogEntry) {
    /// match entry.target() {
    ///     Some(AuditLogTarget::User(user)) => println!("It was done to {}", user.name),
    ///     Some(target) => println!("Its ID is {:?}", target.id()),
    ///     None => {}
    /// }
    /// # }
    /// ```
    pub fn target(&self) -> Option<AuditLogTarget> {
        use AuditLogTarget as Target;
        let (guild, context) = (&self.guild, &self.data.context);
        let kind = self.action.target_type().unwrap_or_default();
        match kind {
            "guild" => return Some(Target::Guild(guild.clone())),
            "invite" => return Some(Target::Invite(Box::new(self.invite()))),
            _ => {}
        }
        let id = context.target_id?;
        let related = &context.related;
        let command = || by_id(&related.app_commands, id).map(Target::AppCommand);
        let found = match kind {
            "channel" => guild.get_channel(id).map(Target::Channel),
            "thread" => guild.get_thread(id).map(Target::Thread),
            "user" | "message" => context.user(id).map(Target::User),
            "role" => guild.get_role(id).map(Target::Role),
            "integration" => by_id(&related.integrations, id).map(Target::Integration),
            "integration_or_app_command" => {
                context.integration_of(id).map(Target::Integration).or_else(command)
            }
            "auto_moderation" => by_id(&related.automod_rules, id).map(Target::AutoModRule),
            "webhook" => by_id(&related.webhooks, id).map(Target::Webhook),
            "emoji" => Emoji::cached(&guild.state, id).map(Target::Emoji),
            "sticker" => GuildSticker::cached(&guild.state, id).map(Target::Sticker),
            "stage_instance" => guild.get_stage_instance(id).map(Target::StageInstance),
            "guild_scheduled_event" => guild.get_scheduled_event(id).map(Target::ScheduledEvent),
            _ => None,
        };
        Some(found.unwrap_or(Target::Object(crate::Object::new(id))))
    }

    /// Entries about invites have no target ID, but their changes contain the whole invite.
    fn invite(&self) -> Invite {
        let diff = if self.action == AuditLogAction::InviteDelete { self.before() } else { self.after() };
        let mut invite = Invite::from_audit_log(&self.guild, diff.code().unwrap_or_default());
        invite.channel = diff.channel().map(|channel| match channel {
            OrObject::Model(channel) => InviteChannel::Channel(channel),
            OrObject::Object { id, .. } => InviteChannel::Object(crate::Object::new(id)),
        });
        invite.inviter = diff.inviter().map(|inviter| inviter.to_user());
        (invite.max_age, invite.max_uses) = (diff.max_age(), diff.max_uses());
        (invite.uses, invite.temporary) = (diff.uses(), diff.temporary());
        invite
    }
}

impl fmt::Debug for AuditLogEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<AuditLogEntry id={} action={} user={:?}>", self.id, self.action, self.user)
    }
}

/// A page of the audit log.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Page {
    #[serde(deserialize_with = "internal::lenient")]
    audit_log_entries: Vec<EntryPayload>,
    #[serde(deserialize_with = "internal::lenient")]
    users: Vec<UserData>,
    #[serde(deserialize_with = "internal::lenient")]
    integrations: Vec<IntegrationPayload>,
    #[serde(deserialize_with = "internal::lenient")]
    application_commands: Vec<AppCommand>,
    #[serde(deserialize_with = "internal::lenient")]
    auto_moderation_rules: Vec<AutoModRulePayload>,
    #[serde(deserialize_with = "internal::lenient")]
    webhooks: Vec<Webhook>,
}

builder! {
    /// The request made by [`Guild::audit_logs`].
    pub struct AuditLogs => stream AuditLogEntry {
        [guild: Guild]
        /// How many entries to fetch, 100 by default. `None` fetches all of them.
        limit: [nullable] u32,
        /// Only fetches entries from before this entry or time.
        before: [into] SnowflakeTime,
        /// Only fetches entries from after this entry or time.
        after: [into] SnowflakeTime,
        /// Whether to start with the oldest entry. False by default, also when `after` is used, which
        /// is what discord.py does despite its documentation.
        oldest_first: [set] bool,
        /// Only fetches entries of this moderator.
        user: [id] u64,
        /// Only fetches entries with this action.
        action: [set] AuditLogAction,
    }
}

impl AuditLogs {
    /// Fetches the entries piece by piece, up to 100 at a time.
    pub fn stream(self) -> AsyncIterator<AuditLogEntry> {
        let Self { guild, user, action, .. } = self;
        let before = self.before.map(|time| time.to_id(false));
        let after = self.after.map(|time| time.to_id(true));
        let oldest_first = self.oldest_first.unwrap_or(false);
        let start = if oldest_first { Some(after.unwrap_or(0)) } else { before };
        let limit = self.limit.unwrap_or(Some(100));

        AsyncIterator::pages((start, limit), move |(position, limit)| {
            let guild = guild.clone();
            async move {
                let retrieve = limit.map_or(100, |limit| limit.min(100));
                if retrieve == 0 {
                    return Ok((Vec::new(), None));
                }
                let request = route!(GET "/guilds/{guild_id}/audit-logs", guild_id = guild.id)
                    .query("limit", retrieve)
                    .opt_query(if oldest_first { "after" } else { "before" }, position)
                    .opt_query("user_id", user)
                    .opt_query("action_type", action.map(AuditLogAction::value));
                let page: Page = guild.state.http.request(request).await?;

                let state = &guild.state;
                let users = page.users.into_iter().map(|user| User::new(state, Arc::new(user)));
                let integrations = page.integrations.into_iter();
                let rules = page.auto_moderation_rules.into_iter();
                let related = Arc::new(Related {
                    users: users.collect(),
                    integrations: integrations.map(|data| PartialIntegration::new(&guild, data)).collect(),
                    app_commands: page.application_commands,
                    automod_rules: rules.map(|rule| AutoModRule::new(&guild, rule)).collect(),
                    webhooks: page.webhooks,
                });

                let mut entries = page.audit_log_entries;
                let limit = limit.map(|limit| limit.saturating_sub(entries.len() as u32));
                let position = entries.last().map(|entry| entry.id).or(position);
                entries.retain(|entry| match (oldest_first, before, after) {
                    (true, Some(before), _) => entry.id < before,
                    (false, _, Some(after)) => entry.id > after,
                    _ => true,
                });
                // A short page is the last one, and so is one that went past the other end.
                let next = (entries.len() >= 100).then_some((position, limit));
                entries.retain(|entry| entry.action_type.is_some());
                let entries = entries.into_iter().map(|entry| AuditLogEntry::new(&guild, entry, &related));
                Ok((entries.collect(), next))
            }
        })
    }
}

impl Guild {
    /// Fetches the audit log, newest entries first. Needs `view_audit_log`.
    ///
    /// ```no_run
    /// # use discord::{AuditLogAction, Guild};
    /// # async fn f(guild: Guild) -> discord::Result<()> {
    /// let mut bans = guild.audit_logs().action(AuditLogAction::Ban).stream();
    /// while let Some(entry) = bans.next().await {
    ///     let entry = entry?;
    ///     println!("{:?} banned {:?}", entry.user, entry.target());
    /// }
    ///
    /// let entries = guild.audit_logs().limit(5).await?;
    /// # Ok(()) }
    /// ```
    pub fn audit_logs(&self) -> AuditLogs {
        AuditLogs::new(self.clone())
    }
}

/// Small versions of types that other parts of the port own. Replace each with the real type, which
/// has the same name, and delete this module.
pub(crate) mod stand_ins {
    use super::*;

    /// A webhook that an audit log entry is about.
    #[derive(Clone, Debug, Deserialize)]
    pub struct Webhook {
        /// The ID of the webhook.
        #[serde(deserialize_with = "internal::id")]
        pub id: u64,
        /// The type of webhook.
        #[serde(rename = "type", default)]
        pub type_: WebhookType,
        /// The name of the webhook.
        #[serde(default)]
        pub name: Option<String>,
        /// The guild of the webhook.
        #[serde(default, deserialize_with = "internal::opt_id")]
        pub guild_id: Option<u64>,
        /// The channel that the webhook posts to.
        #[serde(default, deserialize_with = "internal::opt_id")]
        pub channel_id: Option<u64>,
    }
    handle!(@id Webhook);

    /// An application command that an audit log entry is about.
    #[derive(Clone, Debug, Deserialize)]
    pub struct AppCommand {
        /// The ID of the command.
        #[serde(deserialize_with = "internal::id")]
        pub id: u64,
        /// The application of the command.
        #[serde(deserialize_with = "internal::id")]
        pub application_id: u64,
        /// The name of the command.
        #[serde(default)]
        pub name: String,
        /// The description of the command.
        #[serde(default)]
        pub description: String,
    }
    handle!(@id AppCommand);

    /// Who can use an application command.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
    pub struct AppCommandPermissions {
        /// The role, member or channel.
        #[serde(deserialize_with = "internal::id")]
        pub id: u64,
        /// What the ID belongs to.
        #[serde(rename = "type")]
        pub type_: AppCommandPermissionType,
        /// Whether the command can be used.
        pub permission: bool,
    }
}
