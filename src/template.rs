//! Guild templates.

use std::fmt;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::value::RawValue;

use crate::internal::{self, JsonMap};
use crate::state::{State, from_json};
use crate::user::{User, UserData};
use crate::utils::DateTime;
use crate::utils::{image_to_base64_data, resolve_template};
use crate::{Client, Guild, Result};

#[derive(Deserialize)]
struct TemplatePayload {
    code: String,
    #[serde(default, deserialize_with = "internal::nullable")]
    usage_count: u32,
    #[serde(default, deserialize_with = "internal::nullable")]
    name: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    creator: Option<UserData>,
    #[serde(default)]
    created_at: Option<DateTime>,
    #[serde(default)]
    updated_at: Option<DateTime>,
    #[serde(deserialize_with = "internal::id")]
    source_guild_id: u64,
    serialized_source_guild: Box<RawValue>,
    #[serde(default)]
    is_dirty: Option<bool>,
}

/// What is stored about a template. Reach it through [`Template`], which dereferences to it.
#[non_exhaustive]
pub struct TemplateData {
    /// The code that identifies the template.
    pub code: String,
    /// How often the template was used.
    pub uses: u32,
    /// The name of the template.
    pub name: String,
    /// The description of the template.
    pub description: Option<String>,
    /// The user who created the template.
    pub creator: Option<User>,
    /// When the template was created.
    pub created_at: Option<DateTime>,
    /// When the template was last synced with its guild.
    pub updated_at: Option<DateTime>,
    /// The guild as the template has it: a snapshot with its channels and roles, which have made-up
    /// IDs. Only the ID of the guild itself is real.
    pub source_guild: Guild,
    /// Whether the guild has changed since the last sync.
    pub is_dirty: Option<bool>,
}

/// A template that guilds can be created from.
#[derive(Clone)]
pub struct Template {
    state: State,
    data: Arc<TemplateData>,
}

impl std::ops::Deref for Template {
    type Target = TemplateData;
    fn deref(&self) -> &TemplateData {
        &self.data
    }
}

/// Lets `Client::fetch_template` take a template.
impl AsRef<str> for Template {
    fn as_ref(&self) -> &str {
        &self.code
    }
}

impl Template {
    fn from_json(state: &State, raw: &RawValue) -> Result<Self> {
        let payload: TemplatePayload = from_json(raw.get())?;
        let source = payload.serialized_source_guild.get();
        let data = TemplateData {
            source_guild: Guild::detached(state, source, Some(payload.source_guild_id))?,
            code: payload.code,
            uses: payload.usage_count,
            name: payload.name,
            description: payload.description,
            creator: payload.creator.map(|user| User::new(state, Arc::new(user))),
            created_at: payload.created_at,
            updated_at: payload.updated_at,
            is_dirty: payload.is_dirty,
        };
        Ok(Self { state: state.clone(), data: Arc::new(data) })
    }

    /// Creates a guild from the template. The returned guild is not the one in the cache.
    ///
    /// Fails with `ValueError` if the icon is not a PNG, JPEG, GIF or WebP image.
    #[deprecated(note = "discord.py deprecated this in version 2.6 and will remove it in a future version")]
    pub fn create_guild(&self, name: impl Into<String>) -> CreateGuild {
        CreateGuild::new(self.state.clone(), name.into()).code(&self.code)
    }

    /// Updates the template to the current state of its guild and returns the new version. Needs
    /// `manage_guild` in that guild.
    pub async fn sync(&self) -> Result<Template> {
        let route = route!(PUT "/guilds/{guild_id}/templates/{code}",
            guild_id = self.source_guild.id, code = &self.code);
        let data: Box<RawValue> = self.state.http.request(route).await?;
        Self::from_json(&self.state, &data)
    }

    /// Changes the name or description and returns the new version. Needs `manage_guild` in the
    /// template's guild.
    pub fn edit(&self) -> EditTemplate {
        EditTemplate::new(self.clone())
    }

    /// Deletes the template. Needs `manage_guild` in its guild.
    pub async fn delete(&self) -> Result<()> {
        let route = route!(DELETE "/guilds/{guild_id}/templates/{code}",
            guild_id = self.source_guild.id, code = &self.code);
        self.state.http.execute(route).await
    }

    /// The link to the template.
    pub fn url(&self) -> String {
        format!("https://discord.new/{}", self.code)
    }
}

impl fmt::Debug for Template {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<Template code={:?} uses={} name={:?} creator={:?} source_guild={:?} is_dirty={:?}>",
            self.code, self.uses, self.name, self.creator, self.source_guild, self.is_dirty
        )
    }
}

builder! {
    /// The request made by [`Client::create_guild`] and [`Template::create_guild`].
    pub struct CreateGuild => Guild {
        [state: State, name: String]
        /// The icon of the guild, as the bytes of an image file.
        icon: [into] Vec<u8>,
        /// The code of a [`Template`] to create the guild from.
        code: [into] String,
    }
}

impl CreateGuild {
    async fn run(self) -> Result<Guild> {
        let icon = self.icon.as_deref().map(image_to_base64_data).transpose()?;
        let mut payload = JsonMap::new();
        payload.put("name", &self.name).opt("icon", &icon);
        let route = match &self.code {
            Some(code) => route!(POST "/guilds/templates/{code}", code),
            None => route!(POST "/guilds"),
        };
        let data: Box<RawValue> = self.state.http.request(route.body(payload)).await?;
        Guild::detached(&self.state, data.get(), None)
    }
}

builder! {
    /// The request made by [`Template::edit`].
    pub struct EditTemplate => Template {
        [template: Template]
        /// Renames the template.
        name: [into] String,
        /// Changes the description. `None` removes it.
        description: [nullable] String,
    }
}

impl EditTemplate {
    async fn run(self) -> Result<Template> {
        let mut payload = JsonMap::new();
        payload.opt("name", &self.name).opt("description", &self.description);
        let route = route!(PATCH "/guilds/{guild_id}/templates/{code}",
            guild_id = self.template.source_guild.id, code = &self.template.code);
        let state = &self.template.state;
        let data: Box<RawValue> = state.http.request(route.body(payload)).await?;
        Template::from_json(state, &data)
    }
}

builder! {
    /// The request made by [`Guild::create_template`].
    pub struct CreateTemplate => Template {
        [guild: Guild, name: String]
        /// The description of the template.
        description: [into] String,
    }
}

impl CreateTemplate {
    async fn run(self) -> Result<Template> {
        let mut payload = JsonMap::new();
        payload
            .put("name", &self.name)
            .opt("description", &self.description.filter(|description| !description.is_empty()));
        let route = route!(POST "/guilds/{guild_id}/templates", guild_id = self.guild.id);
        let data: Box<RawValue> = self.guild.state.http.request(route.body(payload)).await?;
        Template::from_json(&self.guild.state, &data)
    }
}

impl Guild {
    /// Fetches the templates of the guild. Needs `manage_guild`.
    pub async fn templates(&self) -> Result<Vec<Template>> {
        let route = route!(GET "/guilds/{guild_id}/templates", guild_id = self.id);
        let data: Vec<Box<RawValue>> = self.state.http.request(route).await?;
        data.iter().map(|template| Template::from_json(&self.state, template)).collect()
    }

    /// Creates a template of the guild. Needs `manage_guild`. A guild can only have one.
    pub fn create_template(&self, name: impl Into<String>) -> CreateTemplate {
        CreateTemplate::new(self.clone(), name.into())
    }
}

impl Client {
    /// Creates a guild, which the bot owns. Discord only allows this for bots in few guilds.
    ///
    /// The returned guild is not the one in the cache. Fails with `ValueError` if the icon is not a PNG,
    /// JPEG, GIF or WebP image.
    #[deprecated(note = "discord.py deprecated this in version 2.6 and will remove it in a future version")]
    pub fn create_guild(&self, name: impl Into<String>) -> CreateGuild {
        CreateGuild::new(self.state.clone(), name.into())
    }

    /// Fetches a template by its code, its `discord.new` link or an older version of itself.
    ///
    /// Fails with `NotFound` if there is no such template.
    pub async fn fetch_template(&self, code: impl AsRef<str>) -> Result<Template> {
        let route = route!(GET "/guilds/templates/{code}", code = resolve_template(code.as_ref()));
        let data: Box<RawValue> = self.state.http.request(route).await?;
        Template::from_json(&self.state, &data)
    }
}
