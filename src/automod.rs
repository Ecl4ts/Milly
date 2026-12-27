//! AutoMod: rules, what triggers them and what they do.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::abc::Snowflake;
use crate::enums::{AutoModRuleActionType, AutoModRuleEventType, AutoModRuleTriggerType};
use crate::flags::AutoModPresets;
use crate::internal::{self, JsonMap};
use crate::{Channel, Error, Guild, Member, Result, Role};

fn id_strings(ids: impl IntoIterator<Item = u64>) -> Vec<String> {
    ids.into_iter().map(|id| id.to_string()).collect()
}

/// Something that an AutoMod rule does when it triggers.
///
/// Only one of `channel_id`, `duration` and `custom_message` can be used. Setting one also sets the
/// matching type. Without any of them, the message is blocked.
///
/// ```
/// use std::time::Duration;
/// use discord::AutoModRuleAction;
///
/// let block = AutoModRuleAction::new().custom_message("Please be nice.");
/// let alert = AutoModRuleAction::new().channel_id(80351110224678912);
/// let timeout = AutoModRuleAction::new().duration(Duration::from_secs(60));
/// ```
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct AutoModRuleAction {
    /// What to do.
    pub type_: AutoModRuleActionType,
    /// The channel or thread that alerts are sent to.
    pub channel_id: Option<u64>,
    /// How long the member is timed out.
    pub duration: Option<Duration>,
    /// The text shown to the member whose message was blocked.
    pub custom_message: Option<String>,
}

impl Default for AutoModRuleAction {
    fn default() -> Self {
        Self {
            type_: AutoModRuleActionType::BlockMessage,
            channel_id: None,
            duration: None,
            custom_message: None,
        }
    }
}

impl AutoModRuleAction {
    /// Creates an action that blocks the message.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the type. Only needed for types that have no setting, such as `BlockMemberInteractions`.
    #[must_use]
    pub fn type_(mut self, type_: AutoModRuleActionType) -> Self {
        self.type_ = type_;
        self
    }

    /// Sends an alert to this channel or thread.
    #[must_use]
    pub fn channel_id(mut self, channel_id: impl Snowflake) -> Self {
        self.channel_id = Some(channel_id.id());
        self.type_(AutoModRuleActionType::SendAlertMessage)
    }

    /// Times the member out for this long, at most 28 days.
    #[must_use]
    pub fn duration(mut self, duration: Duration) -> Self {
        self.duration = Some(duration);
        self.type_(AutoModRuleActionType::Timeout)
    }

    /// Blocks the message and shows this text to its author.
    #[must_use]
    pub fn custom_message(mut self, custom_message: impl Into<String>) -> Self {
        self.custom_message = Some(custom_message.into());
        self.type_(AutoModRuleActionType::BlockMessage)
    }

    /// Converts from Discord's JSON.
    pub fn from_data(data: &Value) -> Self {
        let metadata = &data["metadata"];
        Self {
            type_: AutoModRuleActionType::deserialize(&data["type"]).unwrap_or_default(),
            channel_id: internal::opt_id(&metadata["channel_id"]).ok().flatten(),
            duration: metadata["duration_seconds"].as_u64().map(Duration::from_secs),
            custom_message: metadata["custom_message"].as_str().map(ToOwned::to_owned),
        }
    }

    /// Converts to Discord's JSON. Leaves out settings that do not belong to the type.
    pub fn to_dict(&self) -> Value {
        let mut metadata = JsonMap::new();
        match self.type_ {
            AutoModRuleActionType::BlockMessage => {
                metadata.opt("custom_message", &self.custom_message);
            }
            AutoModRuleActionType::Timeout => {
                metadata.opt("duration_seconds", &self.duration.map(|duration| duration.as_secs()));
            }
            AutoModRuleActionType::SendAlertMessage => {
                metadata.opt("channel_id", &self.channel_id.map(|id| id.to_string()));
            }
            _ => {}
        }
        json!({ "type": self.type_, "metadata": metadata })
    }

    /// The checks that discord.py makes when an action is created.
    fn check(&self) -> Result<()> {
        let given = [self.channel_id.is_some(), self.duration.is_some(), self.custom_message.is_some()];
        if given.into_iter().filter(|given| *given).count() > 1 {
            return Err(Error::value("Only one of channel_id, duration, or custom_message can be passed."));
        }
        if self.type_ == AutoModRuleActionType::SendAlertMessage && self.channel_id.is_none() {
            return Err(Error::value("channel_id cannot be None if type is send_alert_message"));
        }
        if self.type_ == AutoModRuleActionType::Timeout && self.duration.is_none() {
            return Err(Error::value("duration cannot be None set if type is timeout"));
        }
        Ok(())
    }

    fn to_payload(actions: &[Self]) -> Result<Vec<Value>> {
        actions.iter().map(|action| action.check().map(|()| action.to_dict())).collect()
    }
}

impl fmt::Debug for AutoModRuleAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<AutoModRuleAction type={} channel={:?} duration={:?}>",
            self.type_.value(),
            self.channel_id,
            self.duration
        )
    }
}

/// What makes an AutoMod rule trigger.
///
/// | Type | Used settings |
/// |---|---|
/// | `Keyword`, `MemberProfile` | `keyword_filter`, `regex_patterns`, `allow_list` |
/// | `KeywordPreset` | `presets`, `allow_list` |
/// | `MentionSpam` | `mention_limit`, `mention_raid_protection` |
/// | `Spam` | none |
///
/// The type follows from the settings unless you set it.
///
/// ```
/// use discord::{AutoModPresets, AutoModRuleTriggerType, AutoModTrigger};
///
/// let words = AutoModTrigger::new().keyword_filter(["bad*", "worse"]).allow_list(["badminton"]);
/// let presets = AutoModTrigger::new().presets(AutoModPresets::none().slurs(true));
/// let spam = AutoModTrigger::new().type_(AutoModRuleTriggerType::Spam);
/// assert_eq!(words.type_, AutoModRuleTriggerType::Keyword);
/// ```
#[derive(Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct AutoModTrigger {
    /// The type of trigger.
    pub type_: AutoModRuleTriggerType,
    /// Words and phrases to look for. `*` at either end matches anything there. At most 1000, with up
    /// to 60 characters each.
    pub keyword_filter: Vec<String>,
    /// Patterns in the syntax of the [`regex`](https://docs.rs/regex/latest/regex/#syntax) crate. At
    /// most 10, with up to 260 characters each.
    pub regex_patterns: Vec<String>,
    /// The word lists of Discord that are used.
    pub presets: AutoModPresets,
    /// Words that are allowed anyway. At most 100, with up to 60 characters each.
    pub allow_list: Vec<String>,
    /// How many users and roles a message can mention, at most 50.
    pub mention_limit: u32,
    /// Whether Discord also looks for mention raids.
    pub mention_raid_protection: bool,
    /// Whether the type was given instead of derived from the settings.
    explicit: bool,
}

impl AutoModTrigger {
    /// Creates a trigger without settings. Set the type or at least one setting.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the type, whatever the settings are.
    #[must_use]
    pub fn type_(mut self, type_: AutoModRuleTriggerType) -> Self {
        self.type_ = type_;
        self.explicit = true;
        self
    }

    fn derived(mut self, type_: AutoModRuleTriggerType) -> Self {
        if !self.explicit {
            self.type_ = type_;
        }
        self
    }

    /// Triggers on these words and phrases. Can be combined with `regex_patterns`.
    #[must_use]
    pub fn keyword_filter(mut self, keyword_filter: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.keyword_filter = keyword_filter.into_iter().map(Into::into).collect();
        self.derived(AutoModRuleTriggerType::Keyword)
    }

    /// Triggers on text that matches these patterns. Can be combined with `keyword_filter`.
    #[must_use]
    pub fn regex_patterns(mut self, regex_patterns: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.regex_patterns = regex_patterns.into_iter().map(Into::into).collect();
        self.derived(AutoModRuleTriggerType::Keyword)
    }

    /// Triggers on word lists that Discord maintains.
    #[must_use]
    pub fn presets(mut self, presets: AutoModPresets) -> Self {
        self.presets = presets;
        self.derived(AutoModRuleTriggerType::KeywordPreset)
    }

    /// Allows these words even if something else matches them.
    #[must_use]
    pub fn allow_list(mut self, allow_list: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.allow_list = allow_list.into_iter().map(Into::into).collect();
        self
    }

    /// Triggers on messages that mention more users and roles than this.
    #[must_use]
    pub fn mention_limit(mut self, mention_limit: u32) -> Self {
        self.mention_limit = mention_limit;
        self.derived(AutoModRuleTriggerType::MentionSpam)
    }

    /// Whether Discord also looks for mention raids.
    #[must_use]
    pub fn mention_raid_protection(mut self, mention_raid_protection: bool) -> Self {
        self.mention_raid_protection = mention_raid_protection;
        self.derived(AutoModRuleTriggerType::MentionSpam)
    }

    /// Converts from the `trigger_type` and `trigger_metadata` in Discord's JSON.
    pub fn from_data(type_: i32, data: Option<&Value>) -> Self {
        let data = data.unwrap_or(&Value::Null);
        let strings = |key: &str| Vec::deserialize(&data[key]).unwrap_or_default();
        Self {
            type_: AutoModRuleTriggerType::from_value(type_),
            keyword_filter: strings("keyword_filter"),
            regex_patterns: strings("regex_patterns"),
            presets: AutoModPresets::from_array(&Vec::deserialize(&data["presets"]).unwrap_or_default()),
            allow_list: strings("allow_list"),
            mention_limit: u32::deserialize(&data["mention_total_limit"]).unwrap_or(0),
            mention_raid_protection: data["mention_raid_protection_enabled"].as_bool().unwrap_or(false),
            explicit: true,
        }
    }

    /// The `trigger_metadata` in Discord's JSON, or `None` for types that have no settings.
    pub fn to_metadata_dict(&self) -> Option<Value> {
        match self.type_ {
            AutoModRuleTriggerType::Keyword | AutoModRuleTriggerType::MemberProfile => Some(json!({
                "keyword_filter": self.keyword_filter,
                "regex_patterns": self.regex_patterns,
                "allow_list": self.allow_list,
            })),
            AutoModRuleTriggerType::KeywordPreset => {
                Some(json!({ "presets": self.presets.to_array(), "allow_list": self.allow_list }))
            }
            AutoModRuleTriggerType::MentionSpam => Some(json!({
                "mention_total_limit": self.mention_limit,
                "mention_raid_protection_enabled": self.mention_raid_protection,
            })),
            _ => None,
        }
    }

    /// The checks that discord.py makes when a trigger is created.
    fn check(&self) -> Result<()> {
        if self.explicit {
            return Ok(());
        }
        let groups = [
            !self.keyword_filter.is_empty() || !self.regex_patterns.is_empty(),
            self.presets.any(),
            self.mention_limit != 0 || self.mention_raid_protection,
        ];
        if groups.into_iter().filter(|used| *used).count() > 1 {
            return Err(Error::value(
                "Please pass only one of keyword_filter/regex_patterns, presets, or mention_limit/mention_raid_protection.",
            ));
        }
        if self.type_ == AutoModRuleTriggerType::default() {
            return Err(Error::value(
                "Please pass the trigger type explicitly if not using keyword_filter, regex_patterns, presets, mention_limit, or mention_raid_protection.",
            ));
        }
        Ok(())
    }
}

impl fmt::Debug for AutoModTrigger {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<AutoModTrigger type={}", self.type_)?;
        for (key, value) in self.to_metadata_dict().iter().filter_map(Value::as_object).flatten() {
            write!(f, " {key}={value}")?;
        }
        f.write_str(">")
    }
}

/// An AutoMod rule as Discord sends it.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct AutoModRulePayload {
    #[serde(deserialize_with = "internal::id")]
    id: u64,
    #[serde(deserialize_with = "internal::nullable")]
    name: String,
    #[serde(deserialize_with = "internal::bits")]
    creator_id: u64,
    event_type: AutoModRuleEventType,
    trigger_type: i32,
    trigger_metadata: Value,
    #[serde(deserialize_with = "internal::nullable")]
    actions: Vec<Value>,
    #[serde(deserialize_with = "internal::nullable")]
    enabled: bool,
    #[serde(deserialize_with = "internal::ids")]
    exempt_roles: BTreeSet<u64>,
    #[serde(deserialize_with = "internal::ids")]
    exempt_channels: BTreeSet<u64>,
}

/// What is stored about an AutoMod rule. Reach it through [`AutoModRule`], which dereferences to it.
#[non_exhaustive]
pub struct AutoModRuleData {
    /// The rule's unique ID.
    pub id: u64,
    /// The guild the rule belongs to.
    pub guild: Guild,
    /// The name of the rule.
    pub name: String,
    /// The user who created the rule.
    pub creator_id: u64,
    /// What makes the rule trigger.
    pub trigger: AutoModTrigger,
    /// Whether the rule is on.
    pub enabled: bool,
    /// The roles whose members are exempt from the rule.
    pub exempt_role_ids: BTreeSet<u64>,
    /// The channels that are exempt from the rule.
    pub exempt_channel_ids: BTreeSet<u64>,
    /// When the rule is checked.
    pub event_type: AutoModRuleEventType,
    actions: Vec<AutoModRuleAction>,
}

/// An AutoMod rule of a guild.
#[derive(Clone)]
pub struct AutoModRule {
    data: Arc<AutoModRuleData>,
}
handle!(AutoModRule => AutoModRuleData);

impl AutoModRule {
    pub(crate) fn new(guild: &Guild, payload: AutoModRulePayload) -> Self {
        let data = AutoModRuleData {
            id: payload.id,
            guild: guild.clone(),
            name: payload.name,
            creator_id: payload.creator_id,
            trigger: AutoModTrigger::from_data(payload.trigger_type, Some(&payload.trigger_metadata)),
            enabled: payload.enabled,
            exempt_role_ids: payload.exempt_roles,
            exempt_channel_ids: payload.exempt_channels,
            event_type: payload.event_type,
            actions: payload.actions.iter().map(AutoModRuleAction::from_data).collect(),
        };
        Self { data: Arc::new(data) }
    }

    /// For AUTO_MODERATION_RULE_CREATE, AUTO_MODERATION_RULE_UPDATE and AUTO_MODERATION_RULE_DELETE.
    pub(crate) fn from_event(guild: &Guild, raw: &str) -> serde_json::Result<Self> {
        Ok(Self::new(guild, serde_json::from_str(raw)?))
    }

    /// Converts to Discord's JSON.
    pub fn to_dict(&self) -> Value {
        json!({
            "id": self.id.to_string(),
            "guild_id": self.guild.id.to_string(),
            "name": self.name,
            "creator_id": self.creator_id.to_string(),
            "event_type": self.event_type,
            "trigger_type": self.trigger.type_,
            "trigger_metadata": self.trigger.to_metadata_dict(),
            "actions": self.data.actions.iter().map(AutoModRuleAction::to_dict).collect::<Vec<_>>(),
            "enabled": self.enabled,
            "exempt_roles": id_strings(self.exempt_role_ids.iter().copied()),
            "exempt_channels": id_strings(self.exempt_channel_ids.iter().copied()),
        })
    }

    /// The member who created the rule, if they are in the cache.
    pub fn creator(&self) -> Option<Member> {
        self.guild.get_member(self.creator_id)
    }

    /// The roles whose members are exempt from the rule. Leaves out roles that are not in the cache.
    pub fn exempt_roles(&self) -> Vec<Role> {
        self.exempt_role_ids.iter().filter_map(|id| self.guild.get_role(*id)).collect()
    }

    /// The channels and threads that are exempt from the rule. Leaves out those that are not in the
    /// cache.
    pub fn exempt_channels(&self) -> Vec<Channel> {
        self.exempt_channel_ids.iter().filter_map(|id| self.guild.get_channel_or_thread(*id)).collect()
    }

    /// What the rule does when it triggers.
    pub fn actions(&self) -> &[AutoModRuleAction] {
        &self.data.actions
    }

    /// Whether a role, channel or thread is exempt from the rule.
    pub fn is_exempt(&self, obj: impl Snowflake) -> bool {
        self.exempt_channel_ids.contains(&obj.id()) || self.exempt_role_ids.contains(&obj.id())
    }

    /// Changes the rule and returns the new version. Needs `manage_guild`.
    ///
    /// ```no_run
    /// # async fn f(rule: discord::AutoModRule) -> discord::Result<()> {
    /// let rule = rule.edit().enabled(false).reason("Too strict").await?;
    /// # Ok(()) }
    /// ```
    pub fn edit(&self) -> EditAutoModRule {
        EditAutoModRule::new(self.clone())
    }

    /// Deletes the rule. Needs `manage_guild`.
    pub fn delete(&self) -> DeleteAutoModRule {
        DeleteAutoModRule::new(self.clone())
    }
}

impl fmt::Debug for AutoModRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<AutoModRule id={} name={:?} guild={:?}>", self.id, self.name, self.guild)
    }
}

builder! {
    /// The request made by [`AutoModRule::edit`].
    pub struct EditAutoModRule => AutoModRule {
        [rule: AutoModRule]
        /// Renames the rule.
        name: [into] String,
        /// Changes when the rule is checked.
        event_type: [set] AutoModRuleEventType,
        /// Replaces the actions.
        actions: [list] AutoModRuleAction,
        /// Replaces the settings of the trigger. Its type cannot change.
        trigger: [set] AutoModTrigger,
        /// Turns the rule on or off.
        enabled: [set] bool,
        /// Replaces the exempt roles, at most 20.
        exempt_roles: [ids] u64,
        /// Replaces the exempt channels, at most 50.
        exempt_channels: [ids] u64,
        /// The reason that is shown in the audit log.
        reason: [into] String,
    }
}

impl EditAutoModRule {
    async fn run(self) -> Result<AutoModRule> {
        let mut payload = JsonMap::new();
        if let Some(actions) = &self.actions {
            payload.put("actions", AutoModRuleAction::to_payload(actions)?);
        }
        if let Some(trigger) = &self.trigger {
            trigger.check()?;
            payload.opt("trigger_metadata", &trigger.to_metadata_dict());
        }
        payload
            .opt("name", &self.name)
            .opt("event_type", &self.event_type)
            .opt("enabled", &self.enabled)
            .opt("exempt_roles", &self.exempt_roles.map(id_strings))
            .opt("exempt_channels", &self.exempt_channels.map(id_strings));
        let guild = &self.rule.guild;
        let route = route!(PATCH "/guilds/{guild_id}/auto-moderation/rules/{rule_id}",
            guild_id = guild.id, rule_id = self.rule.id);
        let data = guild.state.http.request(route.body(payload).reason(self.reason)).await?;
        Ok(AutoModRule::new(guild, data))
    }
}

builder! {
    /// The request made by [`AutoModRule::delete`].
    pub struct DeleteAutoModRule => () {
        [rule: AutoModRule]
        /// The reason that is shown in the audit log.
        reason: [into] String,
    }
}

impl DeleteAutoModRule {
    async fn run(self) -> Result<()> {
        let route = route!(DELETE "/guilds/{guild_id}/auto-moderation/rules/{rule_id}",
            guild_id = self.rule.guild.id, rule_id = self.rule.id);
        self.rule.guild.state.http.execute(route.reason(self.reason)).await
    }
}

builder! {
    /// The request made by [`Guild::create_automod_rule`].
    pub struct CreateAutoModRule => AutoModRule {
        [guild: Guild, name: String, event_type: AutoModRuleEventType, trigger: AutoModTrigger, actions: Vec<AutoModRuleAction>]
        /// Whether the rule is on from the start. It is off by default.
        enabled: [set] bool,
        /// The roles whose members are exempt from the rule, at most 20.
        exempt_roles: [ids] u64,
        /// The channels that are exempt from the rule, at most 50.
        exempt_channels: [ids] u64,
        /// The reason that is shown in the audit log.
        reason: [into] String,
    }
}

impl CreateAutoModRule {
    async fn run(self) -> Result<AutoModRule> {
        self.trigger.check()?;
        let ids = |ids: Option<Vec<u64>>| ids.filter(|ids| !ids.is_empty()).map(id_strings);
        let mut payload = JsonMap::new();
        payload
            .put("name", &self.name)
            .put("event_type", self.event_type)
            .put("trigger_type", self.trigger.type_)
            .opt("trigger_metadata", &self.trigger.to_metadata_dict())
            .put("actions", AutoModRuleAction::to_payload(&self.actions)?)
            .put("enabled", self.enabled.unwrap_or(false))
            .opt("exempt_roles", &ids(self.exempt_roles))
            .opt("exempt_channels", &ids(self.exempt_channels));
        let route = route!(POST "/guilds/{guild_id}/auto-moderation/rules", guild_id = self.guild.id);
        let data = self.guild.state.http.request(route.body(payload).reason(self.reason)).await?;
        Ok(AutoModRule::new(&self.guild, data))
    }
}

impl Guild {
    /// Fetches an AutoMod rule. Needs `manage_guild`.
    pub async fn fetch_automod_rule(&self, automod_rule_id: u64) -> Result<AutoModRule> {
        let route = route!(GET "/guilds/{guild_id}/auto-moderation/rules/{rule_id}",
            guild_id = self.id, rule_id = automod_rule_id);
        Ok(AutoModRule::new(self, self.state.http.request(route).await?))
    }

    /// Fetches all AutoMod rules of the guild. Needs `manage_guild`.
    pub async fn fetch_automod_rules(&self) -> Result<Vec<AutoModRule>> {
        let route = route!(GET "/guilds/{guild_id}/auto-moderation/rules", guild_id = self.id);
        let data: Vec<AutoModRulePayload> = self.state.http.request(route).await?;
        Ok(data.into_iter().map(|rule| AutoModRule::new(self, rule)).collect())
    }

    /// Creates an AutoMod rule. Needs `manage_guild`. The rule is off unless you set
    /// [`enabled`](CreateAutoModRule::enabled).
    ///
    /// ```no_run
    /// # use discord::{AutoModRuleAction, AutoModRuleEventType, AutoModTrigger, Guild};
    /// # async fn f(guild: Guild) -> discord::Result<()> {
    /// let trigger = AutoModTrigger::new().keyword_filter(["free nitro"]);
    /// let actions = [AutoModRuleAction::new().custom_message("No scams here.")];
    /// guild
    ///     .create_automod_rule("Scams", AutoModRuleEventType::MessageSend, trigger, actions)
    ///     .enabled(true)
    ///     .await?;
    /// # Ok(()) }
    /// ```
    pub fn create_automod_rule(
        &self,
        name: impl Into<String>,
        event_type: AutoModRuleEventType,
        trigger: AutoModTrigger,
        actions: impl IntoIterator<Item = AutoModRuleAction>,
    ) -> CreateAutoModRule {
        let actions = actions.into_iter().collect();
        CreateAutoModRule::new(self.clone(), name.into(), event_type, trigger, actions)
    }
}

/// What is stored about an [`AutoModAction`], which dereferences to it.
#[derive(Debug, Deserialize)]
#[non_exhaustive]
pub struct AutoModActionData {
    /// What was done.
    #[serde(default, deserialize_with = "action")]
    pub action: AutoModRuleAction,
    /// The message that triggered the rule. `None` if it was blocked, because then it was never sent.
    #[serde(default, deserialize_with = "internal::opt_id")]
    pub message_id: Option<u64>,
    /// The rule that triggered.
    #[serde(deserialize_with = "internal::id")]
    pub rule_id: u64,
    /// The type of trigger of the rule.
    #[serde(default)]
    pub rule_trigger_type: AutoModRuleTriggerType,
    /// The guild in which it happened.
    #[serde(deserialize_with = "internal::id")]
    pub guild_id: u64,
    /// The user who triggered the rule.
    #[serde(deserialize_with = "internal::id")]
    pub user_id: u64,
    /// The channel in which it happened. `None` if a profile triggered the rule.
    #[serde(default, deserialize_with = "internal::opt_id")]
    pub channel_id: Option<u64>,
    /// The alert that was sent to the alert channel, if one was.
    #[serde(default, deserialize_with = "internal::opt_id")]
    pub alert_system_message_id: Option<u64>,
    /// The text that triggered the rule. Empty without the `message_content` intent.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub content: String,
    /// The word, phrase or pattern of the rule that matched.
    #[serde(default)]
    pub matched_keyword: Option<String>,
    /// The part of the text that matched. `None` or empty without the `message_content` intent.
    #[serde(default)]
    pub matched_content: Option<String>,
}

fn action<'de, D: serde::Deserializer<'de>>(d: D) -> Result<AutoModRuleAction, D::Error> {
    Ok(AutoModRuleAction::from_data(&Value::deserialize(d)?))
}

/// Something that AutoMod did, from the `automod_action` event.
#[derive(Clone)]
pub struct AutoModAction {
    /// The guild in which it happened.
    pub guild: Guild,
    data: Arc<AutoModActionData>,
}

impl std::ops::Deref for AutoModAction {
    type Target = AutoModActionData;
    fn deref(&self) -> &AutoModActionData {
        &self.data
    }
}

impl AutoModAction {
    /// For AUTO_MODERATION_ACTION_EXECUTION.
    pub(crate) fn from_event(guild: &Guild, raw: &str) -> serde_json::Result<Self> {
        Ok(Self { guild: guild.clone(), data: Arc::new(serde_json::from_str(raw)?) })
    }

    /// The channel or thread in which it happened, if it is in the cache.
    pub fn channel(&self) -> Option<Channel> {
        self.guild.get_channel_or_thread(self.channel_id?)
    }

    /// The member who triggered the rule, if they are in the cache.
    pub fn member(&self) -> Option<Member> {
        self.guild.get_member(self.user_id)
    }

    /// Fetches the rule that triggered. Needs `manage_guild`.
    pub async fn fetch_rule(&self) -> Result<AutoModRule> {
        self.guild.fetch_automod_rule(self.rule_id).await
    }
}

impl fmt::Debug for AutoModAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<AutoModRuleExecution rule_id={} action={:?}>", self.rule_id, self.action)
    }
}
