//! Guild onboarding: the questions that new members answer.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::PartialEmoji;
use crate::abc::Snowflake;
use crate::enums::{OnboardingMode, OnboardingPromptType};
use crate::internal::{self, JsonMap};
use crate::{Channel, Error, Guild, Result, Role};

fn no_guild() -> Error {
    Error::value("This prompt does not have an associated guild because it was created manually.")
}

fn id_strings(ids: &BTreeSet<u64>) -> Vec<String> {
    ids.iter().map(u64::to_string).collect()
}

/// An answer to an [`OnboardingPrompt`].
///
/// ```
/// use discord::OnboardingPromptOption;
///
/// let option = OnboardingPromptOption::new("Games").emoji("🎮").role_ids([80351110224678912]);
/// ```
#[derive(Clone)]
#[non_exhaustive]
pub struct OnboardingPromptOption {
    /// The ID of the option. 0 if you created it yourself.
    pub id: u64,
    /// The title.
    pub title: String,
    /// The text below the title.
    pub description: Option<String>,
    /// The emoji next to the title.
    pub emoji: Option<PartialEmoji>,
    /// The channels that members who pick the option are added to.
    pub channel_ids: BTreeSet<u64>,
    /// The roles that members who pick the option get.
    pub role_ids: BTreeSet<u64>,
    guild: Option<Guild>,
}
handle!(@id OnboardingPromptOption);

impl OnboardingPromptOption {
    /// Creates an option for [`Guild::edit_onboarding`].
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            id: 0,
            title: title.into(),
            description: None,
            emoji: None,
            channel_ids: BTreeSet::new(),
            role_ids: BTreeSet::new(),
            guild: None,
        }
    }

    /// Sets the emoji: a Unicode emoji, or a custom one such as `<:name:id>`.
    #[must_use]
    pub fn emoji(mut self, emoji: impl Into<PartialEmoji>) -> Self {
        self.emoji = Some(emoji.into());
        self
    }

    /// Sets the text below the title.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Sets the channels that members who pick the option are added to. This is the `channels`
    /// argument in discord.py, a name that [`channels`](Self::channels) already has here.
    #[must_use]
    pub fn channel_ids(mut self, channels: impl IntoIterator<Item = impl Snowflake>) -> Self {
        self.channel_ids = channels.into_iter().map(|channel| channel.id()).collect();
        self
    }

    /// Sets the roles that members who pick the option get. This is the `roles` argument in
    /// discord.py, a name that [`roles`](Self::roles) already has here.
    #[must_use]
    pub fn role_ids(mut self, roles: impl IntoIterator<Item = impl Snowflake>) -> Self {
        self.role_ids = roles.into_iter().map(|role| role.id()).collect();
        self
    }

    fn new_from(payload: OptionPayload, guild: &Guild) -> Self {
        Self {
            id: payload.id,
            title: payload.title,
            description: payload.description,
            emoji: payload.emoji.filter(|emoji| emoji.id.is_some() || !emoji.name.is_empty()),
            channel_ids: payload.channel_ids,
            role_ids: payload.role_ids,
            guild: Some(guild.clone()),
        }
    }

    /// Converts from Discord's JSON.
    pub fn from_dict(data: &Value, guild: &Guild) -> Result<Self> {
        Ok(Self::new_from(serde_json::from_str(&data.to_string())?, guild))
    }

    /// Converts to the JSON that Discord expects in an edit, which has no ID.
    pub fn to_dict(&self) -> Value {
        let mut data = json!({
            "title": self.title,
            "description": self.description,
            "channel_ids": id_strings(&self.channel_ids),
            "role_ids": id_strings(&self.role_ids),
        });
        if let Some(emoji) = &self.emoji {
            data["emoji_name"] = emoji.name.as_str().into();
            if let Some(id) = emoji.id {
                data["emoji_id"] = id.to_string().into();
                data["emoji_animated"] = emoji.animated.into();
            }
        }
        data
    }

    /// The guild the option belongs to. Fails with `ValueError` if you created the option yourself.
    pub fn guild(&self) -> Result<Guild> {
        self.guild.clone().ok_or_else(no_guild)
    }

    /// The channels that members who pick the option are added to. Leaves out channels that are not in
    /// the cache. Fails with `ValueError` if you created the option yourself.
    pub fn channels(&self) -> Result<Vec<Channel>> {
        let guild = self.guild()?;
        Ok(self.channel_ids.iter().filter_map(|id| guild.get_channel_or_thread(*id)).collect())
    }

    /// The roles that members who pick the option get. Leaves out roles that are not in the cache.
    /// Fails with `ValueError` if you created the option yourself.
    pub fn roles(&self) -> Result<Vec<Role>> {
        let guild = self.guild()?;
        Ok(self.role_ids.iter().filter_map(|id| guild.get_role(*id)).collect())
    }
}

impl fmt::Debug for OnboardingPromptOption {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<OnboardingPromptOption id={} title={:?} emoji={:?}>", self.id, self.title, self.emoji)
    }
}

#[derive(Deserialize)]
struct OptionPayload {
    #[serde(deserialize_with = "internal::id")]
    id: u64,
    #[serde(default, deserialize_with = "internal::nullable")]
    title: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    emoji: Option<PartialEmoji>,
    #[serde(default, deserialize_with = "internal::ids")]
    channel_ids: BTreeSet<u64>,
    #[serde(default, deserialize_with = "internal::ids")]
    role_ids: BTreeSet<u64>,
}

/// A question that new members are asked.
///
/// ```
/// use discord::{OnboardingPrompt, OnboardingPromptOption, OnboardingPromptType};
///
/// let options = [OnboardingPromptOption::new("Games"), OnboardingPromptOption::new("Music")];
/// let prompt = OnboardingPrompt::new(OnboardingPromptType::MultipleChoice, "What do you like?", options)
///     .single_select(false);
/// ```
#[derive(Clone)]
#[non_exhaustive]
pub struct OnboardingPrompt {
    /// The ID of the prompt. 0 if you created it yourself.
    pub id: u64,
    /// How the options are shown.
    pub type_: OnboardingPromptType,
    /// The question.
    pub title: String,
    /// The answers to choose from.
    pub options: Vec<OnboardingPromptOption>,
    /// Whether only one option can be picked.
    pub single_select: bool,
    /// Whether an answer is required to finish the onboarding.
    pub required: bool,
    /// Whether the prompt is part of the onboarding. If not, it is only in "Channels & Roles".
    pub in_onboarding: bool,
    guild: Option<Guild>,
}

impl OnboardingPrompt {
    /// Creates a prompt for [`Guild::edit_onboarding`]. It takes a single answer, is required and is
    /// part of the onboarding.
    pub fn new(
        type_: OnboardingPromptType,
        title: impl Into<String>,
        options: impl IntoIterator<Item = OnboardingPromptOption>,
    ) -> Self {
        Self {
            id: 0,
            type_,
            title: title.into(),
            options: options.into_iter().collect(),
            single_select: true,
            required: true,
            in_onboarding: true,
            guild: None,
        }
    }

    /// Whether only one option can be picked.
    #[must_use]
    pub fn single_select(mut self, single_select: bool) -> Self {
        self.single_select = single_select;
        self
    }

    /// Whether an answer is required to finish the onboarding.
    #[must_use]
    pub fn required(mut self, required: bool) -> Self {
        self.required = required;
        self
    }

    /// Whether the prompt is part of the onboarding.
    #[must_use]
    pub fn in_onboarding(mut self, in_onboarding: bool) -> Self {
        self.in_onboarding = in_onboarding;
        self
    }

    fn new_from(payload: PromptPayload, guild: &Guild) -> Self {
        Self {
            id: payload.id,
            type_: payload.type_,
            title: payload.title,
            options: payload
                .options
                .into_iter()
                .map(|option| OnboardingPromptOption::new_from(option, guild))
                .collect(),
            single_select: payload.single_select,
            required: payload.required,
            in_onboarding: payload.in_onboarding,
            guild: Some(guild.clone()),
        }
    }

    /// Converts from Discord's JSON.
    pub fn from_dict(data: &Value, guild: &Guild) -> Result<Self> {
        Ok(Self::new_from(serde_json::from_str(&data.to_string())?, guild))
    }

    /// Converts to the JSON that Discord expects in an edit. `id` only has to differ between the
    /// prompts of one edit.
    pub fn to_dict(&self, id: u64) -> Value {
        json!({
            "id": id.to_string(),
            "type": self.type_,
            "title": self.title,
            "options": self.options.iter().map(OnboardingPromptOption::to_dict).collect::<Vec<_>>(),
            "single_select": self.single_select,
            "required": self.required,
            "in_onboarding": self.in_onboarding,
        })
    }

    /// The guild the prompt belongs to. Fails with `ValueError` if you created the prompt yourself.
    pub fn guild(&self) -> Result<Guild> {
        self.guild.clone().ok_or_else(no_guild)
    }

    /// Looks up an option.
    pub fn get_option(&self, option_id: u64) -> Option<&OnboardingPromptOption> {
        self.options.iter().find(|option| option.id == option_id)
    }
}

impl fmt::Debug for OnboardingPrompt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<OnboardingPrompt id={} title={:?}, type={:?}>", self.id, self.title, self.type_)
    }
}

#[derive(Deserialize)]
struct PromptPayload {
    #[serde(deserialize_with = "internal::id")]
    id: u64,
    #[serde(rename = "type", default)]
    type_: OnboardingPromptType,
    #[serde(default, deserialize_with = "internal::nullable")]
    title: String,
    #[serde(default, deserialize_with = "internal::lenient")]
    options: Vec<OptionPayload>,
    #[serde(default, deserialize_with = "internal::nullable")]
    single_select: bool,
    #[serde(default, deserialize_with = "internal::nullable")]
    required: bool,
    #[serde(default, deserialize_with = "internal::nullable")]
    in_onboarding: bool,
}

#[derive(Deserialize)]
struct OnboardingPayload {
    #[serde(default, deserialize_with = "internal::lenient")]
    prompts: Vec<PromptPayload>,
    #[serde(default, deserialize_with = "internal::ids")]
    default_channel_ids: BTreeSet<u64>,
    #[serde(default, deserialize_with = "internal::nullable")]
    enabled: bool,
    #[serde(default)]
    mode: OnboardingMode,
}

/// What is stored about a guild's onboarding. Reach it through [`Onboarding`], which dereferences to
/// it.
#[non_exhaustive]
pub struct OnboardingData {
    /// The guild.
    pub guild: Guild,
    /// The prompts of the onboarding and of "Channels & Roles".
    pub prompts: Vec<OnboardingPrompt>,
    /// The channels that every new member sees.
    pub default_channel_ids: BTreeSet<u64>,
    /// Whether onboarding is on.
    pub enabled: bool,
    /// What counts towards the minimum number of channels that onboarding needs.
    pub mode: OnboardingMode,
}

/// How onboarding is set up in a guild.
#[derive(Clone)]
pub struct Onboarding {
    data: Arc<OnboardingData>,
}

impl std::ops::Deref for Onboarding {
    type Target = OnboardingData;
    fn deref(&self) -> &OnboardingData {
        &self.data
    }
}

impl Onboarding {
    fn new(guild: &Guild, payload: OnboardingPayload) -> Self {
        let prompts = payload.prompts.into_iter().map(|prompt| OnboardingPrompt::new_from(prompt, guild));
        let data = OnboardingData {
            guild: guild.clone(),
            prompts: prompts.collect(),
            default_channel_ids: payload.default_channel_ids,
            enabled: payload.enabled,
            mode: payload.mode,
        };
        Self { data: Arc::new(data) }
    }

    /// The channels that every new member sees. Leaves out channels that are not in the cache.
    pub fn default_channels(&self) -> Vec<Channel> {
        self.default_channel_ids.iter().filter_map(|id| self.guild.get_channel_or_thread(*id)).collect()
    }

    /// Looks up a prompt.
    pub fn get_prompt(&self, prompt_id: u64) -> Option<&OnboardingPrompt> {
        self.data.prompts.iter().find(|prompt| prompt.id == prompt_id)
    }
}

impl fmt::Debug for Onboarding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<Onboarding guild={:?} enabled={} mode={:?}>", self.guild, self.enabled, self.mode)
    }
}

builder! {
    /// The request made by [`Guild::edit_onboarding`].
    pub struct EditOnboarding => Onboarding {
        [guild: Guild]
        /// Replaces all prompts and their options.
        prompts: [list] OnboardingPrompt,
        /// Replaces the channels that every new member sees.
        default_channels: [ids] u64,
        /// Turns onboarding on or off.
        enabled: [set] bool,
        /// Changes what counts towards the minimum number of channels.
        mode: [set] OnboardingMode,
        /// The reason that is shown in the audit log.
        reason: [into] String,
    }
}

impl EditOnboarding {
    async fn run(self) -> Result<Onboarding> {
        let prompts = self.prompts.map(|prompts| {
            prompts.iter().zip(0..).map(|(prompt, id)| prompt.to_dict(id)).collect::<Vec<_>>()
        });
        let channels = self.default_channels.map(|ids| ids.iter().map(u64::to_string).collect::<Vec<_>>());
        let mut payload = JsonMap::new();
        payload
            .opt("prompts", &prompts)
            .opt("default_channel_ids", &channels)
            .opt("enabled", &self.enabled)
            .opt("mode", &self.mode);
        let route = route!(PUT "/guilds/{guild_id}/onboarding", guild_id = self.guild.id);
        let data = self.guild.state.http.request(route.body(payload).reason(self.reason)).await?;
        Ok(Onboarding::new(&self.guild, data))
    }
}

impl Guild {
    /// Fetches how onboarding is set up.
    pub async fn onboarding(&self) -> Result<Onboarding> {
        let route = route!(GET "/guilds/{guild_id}/onboarding", guild_id = self.id);
        Ok(Onboarding::new(self, self.state.http.request(route).await?))
    }

    /// Changes the onboarding. Needs `manage_guild` and `manage_roles`.
    ///
    /// ```no_run
    /// # use discord::{Guild, OnboardingPrompt, OnboardingPromptOption, OnboardingPromptType, Role};
    /// # async fn f(guild: Guild, artists: Role) -> discord::Result<()> {
    /// let option = OnboardingPromptOption::new("Art").emoji("🎨").role_ids([artists]);
    /// let prompt = OnboardingPrompt::new(OnboardingPromptType::MultipleChoice, "Interests", [option]);
    /// guild.edit_onboarding().prompts([prompt]).enabled(true).await?;
    /// # Ok(()) }
    /// ```
    pub fn edit_onboarding(&self) -> EditOnboarding {
        EditOnboarding::new(self.clone())
    }
}
