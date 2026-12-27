//! Interactions: slash commands, components and modals being used.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::app_commands::models::ResolvedChannel;
use crate::app_commands::tree::CommandTree;
use crate::app_commands::{
    AnyCommand, Choice, ChoiceValue, Namespace, TranslationContext, TranslationContextData,
    TranslationContextLocation, locale_str,
};
use crate::attachment::{Attachment, AttachmentOrFile};
use crate::channel::{Channel, ChannelPayload, MessageableChannel};
use crate::enums::{ChannelType, ComponentType, InteractionResponseType, InteractionType, Locale};
use crate::errors::{Error, Result};
use crate::flags::AppCommandContext;
use crate::http::{Body, MessageParams};
use crate::internal::{self, IdMap, Mutex};
use crate::member::{MemberOrUser, MemberPayload};
use crate::message::{Message, MessageData};
use crate::permissions::Permissions;
use crate::role::RoleData;
use crate::state::State;
use crate::ui::IntoView;
use crate::user::{User, UserData};
use crate::utils::DateTime;
use crate::{Client, File, Guild, Object};

/// How long an interaction's token can be used.
const LIFETIME: chrono::TimeDelta = chrono::TimeDelta::minutes(15);

/// The full objects behind the IDs in an interaction.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct ResolvedData {
    pub(crate) users: IdMap<Arc<UserData>>,
    pub(crate) members: IdMap<MemberPayload>,
    pub(crate) roles: IdMap<Arc<RoleData>>,
    pub(crate) messages: IdMap<Arc<MessageData>>,
    pub(crate) channels: IdMap<ResolvedChannel>,
    pub(crate) attachments: IdMap<Attachment>,
}

/// An option of a slash command that was filled in.
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct OptionData {
    pub(crate) name: String,
    #[serde(rename = "type", default)]
    pub(crate) kind: crate::enums::AppCommandOptionType,
    #[serde(default)]
    pub(crate) value: Option<Value>,
    #[serde(default)]
    pub(crate) options: Vec<OptionData>,
    /// Whether the user is typing in this option, for autocomplete.
    #[serde(default)]
    pub(crate) focused: bool,
}

/// A component of a submitted modal.
#[derive(Clone, Debug, Deserialize)]
#[expect(dead_code, reason = "read by modals")]
pub(crate) struct SubmittedComponent {
    #[serde(rename = "type", default)]
    pub(crate) kind: ComponentType,
    #[serde(default)]
    pub(crate) id: Option<i64>,
    #[serde(default)]
    pub(crate) custom_id: Option<String>,
    #[serde(default)]
    pub(crate) value: Option<Value>,
    #[serde(default, deserialize_with = "internal::nullable")]
    pub(crate) values: Vec<String>,
    #[serde(default)]
    pub(crate) component: Option<Box<SubmittedComponent>>,
    #[serde(default)]
    pub(crate) components: Vec<SubmittedComponent>,
}

/// What the user did: the `data` of an interaction. Which fields are set depends on the type.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct InteractionData {
    /// The ID of the application command.
    #[serde(deserialize_with = "internal::opt_id")]
    pub id: Option<u64>,
    /// The name of the application command.
    pub name: Option<String>,
    #[serde(rename = "type")]
    pub(crate) command_type: Option<crate::enums::AppCommandType>,
    /// The guild that the application command is registered in, if it is not global.
    #[serde(deserialize_with = "internal::opt_id")]
    pub guild_id: Option<u64>,
    /// What a context menu command was used on.
    #[serde(deserialize_with = "internal::opt_id")]
    pub target_id: Option<u64>,
    /// The custom ID of the component or modal.
    pub custom_id: Option<String>,
    /// The type of the component.
    pub component_type: Option<ComponentType>,
    /// The selected values of a select menu.
    #[serde(deserialize_with = "internal::nullable")]
    pub values: Vec<String>,
    #[serde(deserialize_with = "internal::lenient")]
    pub(crate) options: Vec<OptionData>,
    #[serde(deserialize_with = "internal::lenient")]
    pub(crate) components: Vec<SubmittedComponent>,
    #[serde(deserialize_with = "internal::nullable")]
    pub(crate) resolved: ResolvedData,
}

#[derive(Deserialize)]
struct Payload {
    #[serde(deserialize_with = "internal::id")]
    id: u64,
    #[serde(rename = "type")]
    kind: InteractionType,
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    data: Option<InteractionData>,
    token: String,
    #[serde(default)]
    version: u32,
    #[serde(default, deserialize_with = "internal::opt_id")]
    guild_id: Option<u64>,
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    guild: Option<crate::GuildData>,
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    channel: Option<ChannelPayload>,
    #[serde(deserialize_with = "internal::id")]
    application_id: u64,
    #[serde(default, deserialize_with = "internal::ids")]
    entitlement_skus: Vec<u64>,
    #[serde(default, deserialize_with = "internal::lenient")]
    entitlements: Vec<crate::EntitlementData>,
    #[serde(default)]
    attachment_size_limit: u64,
    #[serde(default)]
    authorizing_integration_owners: HashMap<String, Value>,
    #[serde(default)]
    context: Option<u8>,
    #[serde(default, deserialize_with = "internal::nullable")]
    locale: Locale,
    #[serde(default)]
    guild_locale: Option<Locale>,
    #[serde(default, deserialize_with = "internal::lenient_opt")]
    message: Option<MessageData>,
    #[serde(default, deserialize_with = "internal::bits")]
    app_permissions: u64,
    #[serde(default)]
    member: Option<MemberPayload>,
    #[serde(default)]
    user: Option<UserData>,
}

/// What is stored about an interaction. Reach it through [`Interaction`], which dereferences to it.
#[non_exhaustive]
pub struct InteractionInfo {
    /// The interaction's unique ID.
    pub id: u64,
    /// The type of interaction.
    pub type_: InteractionType,
    /// What the user did.
    pub data: Option<InteractionData>,
    /// The token for responding, valid for 15 minutes. Treat it as a secret.
    pub token: String,
    /// The version of the interaction format, always 1.
    pub version: u32,
    /// The guild the interaction comes from.
    pub guild_id: Option<u64>,
    /// The application the interaction is for.
    pub application_id: u64,
    /// The SKUs the user has access to.
    pub entitlement_sku_ids: Vec<u64>,
    /// What the user or guild has access to.
    pub entitlements: Vec<crate::Entitlement>,
    /// The largest file the bot can upload in response, in bytes.
    pub filesize_limit: u64,
    /// Where the interaction happened.
    pub context: AppCommandContext,
    /// The language of the user.
    pub locale: Locale,
    /// The language of the guild.
    pub guild_locale: Option<Locale>,
    integration_owners: HashMap<u8, u64>,
    permissions: u64,
    app_permissions: u64,
    guild: Option<Guild>,
}

/// The part that responses need, shared between clones of an interaction.
struct Shared {
    state: State,
    id: u64,
    token: String,
    application_id: u64,
    kind: InteractionType,
    locale: Locale,
    channel: Option<Channel>,
    message_id: Option<u64>,
    response_type: Mutex<Option<InteractionResponseType>>,
    original: Mutex<Option<InteractionMessage>>,
    command_failed: AtomicBool,
    /// Set when the command tree runs the interaction.
    command: OnceLock<(AnyCommand, Namespace)>,
    extras: Mutex<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>,
}

/// Something a user did with the bot that needs a response within three seconds.
///
/// Respond through [`response`](Self::response). After that, use
/// [`edit_original_response`](Self::edit_original_response) and the followup webhook.
#[derive(Clone)]
pub struct Interaction {
    /// The user who caused the interaction. A member if it happened in a guild.
    pub user: MemberOrUser,
    /// The channel the interaction happened in.
    pub channel: Option<Channel>,
    /// The message with the component that was used.
    pub message: Option<Message>,
    /// For sending the first response.
    pub response: InteractionResponse,
    info: Arc<InteractionInfo>,
}

impl std::ops::Deref for Interaction {
    type Target = InteractionInfo;
    fn deref(&self) -> &InteractionInfo {
        &self.info
    }
}
handle!(@id Interaction);

impl fmt::Debug for Interaction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<Interaction id={} type={:?} guild_id={:?} user={:?}>",
            self.id, self.type_, self.guild_id, self.user
        )
    }
}

impl Interaction {
    /// Parses an INTERACTION_CREATE event.
    pub(crate) fn from_json(state: &State, raw: &str) -> Result<Self> {
        let invalid = |e: serde_json::Error| Error::InvalidData(format!("Invalid interaction: {e}"));
        let payload: Payload = serde_json::from_str(raw).map_err(invalid)?;

        // Without the bot scope the guild is not in the cache; Discord then sends the basics.
        let guild = payload.guild_id.map(|id| {
            state.get_guild(id).unwrap_or_else(|| {
                let data = payload.guild.unwrap_or_default();
                let data = crate::GuildData { id, unavailable: true, ..data };
                Guild { state: state.clone(), data: Arc::new(data), store: Arc::default() }
            })
        });
        let cached = payload.channel.as_ref().and_then(|channel| match &guild {
            Some(guild) => {
                let thread = || guild.get_thread(channel.id).map(Channel::Thread);
                guild.get_channel(channel.id).map(Channel::from).or_else(thread)
            }
            None => state.get_private_channel(channel.id),
        });
        let channel = cached.or_else(|| {
            #[derive(Deserialize)]
            struct RawChannel<'a> {
                #[serde(borrow)]
                channel: Option<&'a serde_json::value::RawValue>,
            }
            let raw: RawChannel<'_> = serde_json::from_str(raw).ok()?;
            Channel::from_json(state, guild.as_ref(), raw.channel?.get())
        });

        let permissions = payload.member.as_ref().and_then(|member| member.permissions);
        let user = match (guild.as_ref(), payload.member, payload.user) {
            (Some(guild), Some(mut member), _) => {
                let user = member
                    .user
                    .take()
                    .ok_or_else(|| Error::InvalidData("interaction without a user".into()))?;
                let user = state.store_user(user);
                MemberOrUser::Member(guild.member(&Arc::new(member.into_data(user))))
            }
            (_, _, Some(user)) => MemberOrUser::User(User::new(state, state.store_user(user))),
            _ => return Err(Error::InvalidData("interaction without a user".into())),
        };

        let message = payload.message.map(|data| {
            let data = Arc::new(data);
            let mut message = match channel.clone().map(MessageableChannel::try_from) {
                Some(Ok(channel)) => Message::new(state, channel, data),
                _ => Message::resolve(state, data),
            };
            if message.guild.is_none() {
                message.guild.clone_from(&guild);
            }
            message
        });

        let owners = payload.authorizing_integration_owners.into_iter();
        let integration_owners = owners
            .filter_map(|(key, value)| {
                let id = value.as_str().and_then(|v| v.parse().ok()).or_else(|| value.as_u64())?;
                Some((key.parse().ok()?, id))
            })
            .collect();
        let response = InteractionResponse {
            shared: Arc::new(Shared {
                state: state.clone(),
                id: payload.id,
                token: payload.token.clone(),
                application_id: payload.application_id,
                kind: payload.kind,
                locale: payload.locale,
                command: OnceLock::new(),
                channel: channel.clone(),
                message_id: message.as_ref().map(|message| message.id),
                response_type: Mutex::new(None),
                original: Mutex::new(None),
                command_failed: AtomicBool::new(false),
                extras: Mutex::default(),
            }),
        };
        let info = InteractionInfo {
            id: payload.id,
            type_: payload.kind,
            data: payload.data,
            token: payload.token,
            version: payload.version,
            guild_id: payload.guild_id,
            application_id: payload.application_id,
            entitlement_sku_ids: payload.entitlement_skus,
            entitlements: payload
                .entitlements
                .into_iter()
                .map(|data| crate::Entitlement::new(state, data))
                .collect(),
            filesize_limit: payload.attachment_size_limit,
            context: payload
                .context
                .map(|context| AppCommandContext::from_array(&[context]))
                .unwrap_or_default(),
            locale: payload.locale,
            guild_locale: payload.guild_locale,
            integration_owners,
            permissions: permissions.unwrap_or(0),
            app_permissions: payload.app_permissions,
            guild,
        };
        Ok(Self { user, channel, message, response, info: Arc::new(info) })
    }

    pub(crate) fn state(&self) -> &State {
        &self.response.shared.state
    }

    /// The client that received the interaction.
    pub fn client(&self) -> Client {
        self.state().client()
    }

    /// The guild the interaction happened in. If the bot is not in it, only the ID and a few basics
    /// are known.
    pub fn guild(&self) -> Option<Guild> {
        self.info.guild.clone()
    }

    /// The ID of the channel the interaction happened in.
    pub fn channel_id(&self) -> Option<u64> {
        self.channel.as_ref().map(|channel| channel.id)
    }

    /// What the user may do in the channel, including overwrites. Empty in direct messages.
    pub fn permissions(&self) -> Permissions {
        Permissions::from_value(self.info.permissions)
    }

    /// What the bot may do in the channel, including overwrites.
    pub fn app_permissions(&self) -> Permissions {
        Permissions::from_value(self.info.app_permissions)
    }

    /// The custom ID of the component or modal, if the interaction comes from one.
    pub fn custom_id(&self) -> Option<&str> {
        self.info.data.as_ref()?.custom_id.as_deref()
    }

    /// When the interaction happened.
    pub fn created_at(&self) -> DateTime {
        crate::utils::snowflake_time(self.id)
    }

    /// When the token stops working.
    pub fn expires_at(&self) -> DateTime {
        self.created_at() + LIFETIME
    }

    /// Whether the token has stopped working.
    pub fn is_expired(&self) -> bool {
        crate::utils::utcnow() >= self.expires_at()
    }

    /// Whether the app is installed in the guild the interaction happened in.
    pub fn is_guild_integration(&self) -> bool {
        self.guild_id.is_some_and(|guild_id| self.info.integration_owners.get(&0) == Some(&guild_id))
    }

    /// Whether the user installed the app for themselves.
    pub fn is_user_integration(&self) -> bool {
        self.info.integration_owners.get(&1) == Some(&self.user.id)
    }

    /// Whether the application command failed, because of a check or an error.
    pub fn command_failed(&self) -> bool {
        self.response.shared.command_failed.load(Ordering::Relaxed)
    }

    pub(crate) fn set_command(&self, command: AnyCommand, namespace: Namespace) {
        let _ = self.response.shared.command.set((command, namespace));
    }

    /// The command that is being used, from the command tree of the bot. `None` for other interactions and
    /// for commands that the tree does not have.
    pub fn command(&self) -> Option<AnyCommand> {
        match self.response.shared.command.get() {
            Some((command, _)) => Some(command.clone()),
            None => CommandTree::of(self.state())?.command_of(self.data.as_ref()?),
        }
    }

    /// The options that were filled in for the command, by name. Empty for other interactions, and until the
    /// command tree has looked at the interaction.
    pub fn namespace(&self) -> Namespace {
        self.response.shared.command.get().map(|(_, namespace)| namespace.clone()).unwrap_or_default()
    }

    /// Translates a text with the translator of the command tree, into the
    /// [`locale`](InteractionInfo::locale) of the user unless another one is given.
    ///
    /// Gives `None` if there is no translator or no translation.
    pub fn translate(&self, string: impl Into<locale_str>) -> TranslateInteraction {
        TranslateInteraction::new(self.state().clone(), string.into(), self.locale)
    }

    pub(crate) fn set_command_failed(&self) {
        self.response.shared.command_failed.store(true, Ordering::Relaxed);
    }

    /// The ID of the command that was used, for commands and autocompletion.
    pub fn command_id(&self) -> Option<u64> {
        // The `id` in the data of a component is something else.
        let is_command =
            matches!(self.type_, InteractionType::ApplicationCommand | InteractionType::Autocomplete);
        self.data.as_ref().filter(|_| is_command)?.id
    }

    /// Stores a value with the interaction, for example in a check. There is one value per type.
    /// Replaces the `extras` dictionary.
    pub fn set_extra<T: Send + Sync + 'static>(&self, value: T) {
        self.response.shared.extras.lock().insert(TypeId::of::<T>(), Arc::new(value));
    }

    /// Gets a value stored with [`set_extra`](Self::set_extra).
    pub fn extra<T: Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        let value = self.response.shared.extras.lock().get(&TypeId::of::<T>())?.clone();
        value.downcast().ok()
    }

    /// The webhook that sends more messages after the first response.
    ///
    /// ```no_run
    /// # async fn f(interaction: discord::Interaction) -> discord::Result<()> {
    /// interaction.response.defer().await?;
    /// interaction.followup().send("Done!").ephemeral(true).await?;
    /// # Ok(()) }
    /// ```
    pub fn followup(&self) -> crate::Webhook {
        crate::Webhook::followup(&self.response.shared.state, self.application_id, &self.token)
    }

    /// Fetches the first response. The result is remembered.
    pub async fn original_response(&self) -> Result<InteractionMessage> {
        self.response.original_response().await
    }

    /// Edits the first response, or fills in one that was deferred.
    pub fn edit_original_response(&self) -> EditOriginalResponse {
        EditOriginalResponse { response: self.response.clone(), params: MessageParams::default() }
    }

    /// Deletes the first response.
    pub async fn delete_original_response(&self) -> Result<()> {
        self.response.delete_original().await
    }
}

/// Sends the first response to an [`Interaction`]. There can only be one.
#[derive(Clone)]
pub struct InteractionResponse {
    shared: Arc<Shared>,
}

impl fmt::Debug for InteractionResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<InteractionResponse id={} type={:?}>", self.shared.id, self.type_())
    }
}

fn wrap(body: Body, kind: InteractionResponseType) -> Body {
    let envelope = |data: Value| json!({ "type": kind.value(), "data": data });
    match body {
        Body::Json(data) => Body::Json(envelope(data)),
        Body::Multipart(data, files) => Body::Multipart(envelope(data), files),
        other => other,
    }
}

impl InteractionResponse {
    /// Whether the interaction was responded to.
    pub fn is_done(&self) -> bool {
        self.type_().is_some()
    }

    /// The type of the response that was sent.
    pub fn type_(&self) -> Option<InteractionResponseType> {
        *self.shared.response_type.lock()
    }

    fn check(&self) -> Result<()> {
        if self.is_done() { Err(Error::InteractionResponded) } else { Ok(()) }
    }

    /// Answers an autocomplete interaction with at most 25 choices.
    ///
    /// The function given to `#[autocomplete(...)]` is the usual way; it calls this for you.
    pub async fn autocomplete<T: Into<ChoiceValue>>(
        &self,
        choices: impl IntoIterator<Item = Choice<T>>,
    ) -> Result<()> {
        self.check()?;
        if self.shared.kind != InteractionType::Autocomplete {
            return Err(Error::value("cannot respond to this interaction with autocomplete."));
        }
        let translator = CommandTree::of(&self.shared.state).and_then(|tree| tree.translator());
        let mut payload = Vec::new();
        for Choice { name, value, name_localizations } in choices {
            let choice = Choice { name, value: value.into(), name_localizations };
            payload.push(match &translator {
                Some(translator) => choice.translated_for(translator, self.shared.locale).await?,
                None => choice.to_dict(),
            });
        }
        let kind = InteractionResponseType::AutocompleteResult;
        let body = json!({ "type": kind.value(), "data": { "choices": payload } });
        self.create(kind, body.into()).await?;
        Ok(())
    }

    async fn create(&self, kind: InteractionResponseType, body: Body) -> Result<InteractionCallbackResponse> {
        #[derive(Deserialize)]
        struct Callback {
            interaction: CallbackInteraction,
            #[serde(default)]
            resource: Option<Resource>,
        }
        #[derive(Deserialize)]
        struct CallbackInteraction {
            #[serde(deserialize_with = "internal::id")]
            id: u64,
            #[serde(default, deserialize_with = "internal::nullable")]
            response_message_loading: bool,
            #[serde(default, deserialize_with = "internal::nullable")]
            response_message_ephemeral: bool,
            #[serde(default, deserialize_with = "internal::opt_id")]
            response_message_id: Option<u64>,
            #[serde(default)]
            activity_instance_id: Option<String>,
        }
        #[derive(Deserialize)]
        struct Resource {
            #[serde(rename = "type")]
            kind: InteractionResponseType,
            #[serde(default)]
            message: Option<MessageData>,
            #[serde(default)]
            activity_instance: Option<ActivityInstance>,
        }
        #[derive(Deserialize)]
        struct ActivityInstance {
            id: String,
        }

        let shared = &self.shared;
        let route = route!(POST "/interactions/{webhook_id}/{webhook_token}/callback",
            webhook_id = shared.id, webhook_token = shared.token);
        let request = route.body(body).query("with_response", true).no_auth();
        let callback: Callback = shared.state.http.request(request).await?;
        *shared.response_type.lock() = Some(kind);
        let mut response = InteractionCallbackResponse {
            id: callback.interaction.id,
            type_: kind,
            message_id: callback.interaction.response_message_id,
            activity_id: callback.interaction.activity_instance_id,
            resource: None,
            thinking: callback.interaction.response_message_loading,
            ephemeral: callback.interaction.response_message_ephemeral,
        };
        if let Some(resource) = callback.resource {
            response.type_ = resource.kind;
            response.resource =
                match (resource.message, resource.activity_instance) {
                    (Some(data), _) => Some(InteractionCallbackResource::Message(self.message(data))),
                    (None, Some(instance)) => Some(InteractionCallbackResource::ActivityInstance(
                        InteractionCallbackActivityInstance { id: instance.id },
                    )),
                    (None, None) => None,
                };
        }
        Ok(response)
    }

    fn message(&self, data: MessageData) -> InteractionMessage {
        let shared = &self.shared;
        let data = Arc::new(data);
        let message = match shared.channel.clone().map(MessageableChannel::try_from) {
            Some(Ok(channel)) => Message::new(&shared.state, channel, data),
            _ => Message::resolve(&shared.state, data),
        };
        InteractionMessage { message, response: self.clone() }
    }

    /// Acknowledges the interaction, to respond later.
    ///
    /// For slash commands this shows "thinking"; fill it in with
    /// [`edit_original_response`](Interaction::edit_original_response) or a followup. For components
    /// nothing is shown unless `thinking(true)` is set.
    pub fn defer(&self) -> Defer {
        Defer::new(self.clone())
    }

    pub(crate) fn send_params(&self, params: MessageParams) -> SendInteractionMessage {
        SendInteractionMessage { response: self.clone(), params }
    }

    /// Answers a ping. Only useful for interactions received over HTTP.
    pub async fn pong(&self) -> Result<()> {
        self.check()?;
        if self.shared.kind == InteractionType::Ping {
            let body = json!({ "type": InteractionResponseType::Pong.value() });
            self.create(InteractionResponseType::Pong, body.into()).await?;
        }
        Ok(())
    }

    /// Responds with a message. Pass `""` for a message without text.
    pub fn send_message(&self, content: impl ToString) -> SendInteractionMessage {
        let mut params = MessageParams::default();
        params.set_content(content);
        SendInteractionMessage { response: self.clone(), params }
    }

    /// Responds by editing the message with the component. Does nothing for other interactions.
    pub fn edit_message(&self) -> EditInteractionMessage {
        EditInteractionMessage { response: self.clone(), params: MessageParams::default() }
    }

    /// Responds by showing a modal. Not possible in response to a modal.
    pub async fn send_modal(&self, modal: impl IntoView) -> Result<InteractionCallbackResponse> {
        self.check()?;
        let modal = modal.into_view().ok_or_else(|| Error::type_("expected a modal"))?;
        let data = modal.0.to_modal()?;
        let body = json!({ "type": InteractionResponseType::Modal.value(), "data": data });
        let response = self.create(InteractionResponseType::Modal, body.into()).await?;
        modal.0.attached(&self.shared.state, None);
        Ok(response)
    }

    /// Responds by launching the activity that belongs to the application.
    pub async fn launch_activity(&self) -> Result<InteractionCallbackResponse> {
        self.check()?;
        let kind = InteractionResponseType::LaunchActivity;
        self.create(kind, json!({ "type": kind.value() }).into()).await
    }

    async fn original_response(&self) -> Result<InteractionMessage> {
        if let Some(message) = &*self.shared.original.lock() {
            return Ok(message.clone());
        }
        if self.shared.channel.is_none() {
            return Err(Error::client("Channel for message could not be resolved"));
        }
        let data = self.shared.state.http.request(self.original_route(reqwest::Method::GET)).await?;
        let message = self.message(data);
        *self.shared.original.lock() = Some(message.clone());
        Ok(message)
    }

    fn original_route(&self, method: reqwest::Method) -> crate::http::Request {
        let template = "/webhooks/{webhook_id}/{webhook_token}/messages/@original";
        let mut route = crate::http::Route::new(method, template);
        route.param("webhook_id", &self.shared.application_id);
        route.param("webhook_token", &self.shared.token);
        crate::http::Request::from(route).no_auth()
    }

    async fn edit_original(&self, params: MessageParams) -> Result<InteractionMessage> {
        let view = params.view.clone().flatten();
        let state = &self.shared.state;
        let body = params.into_body(state.allowed_mentions().as_ref())?;
        let data = state.http.request(self.original_route(reqwest::Method::PATCH).body(body)).await?;
        let message = self.message(data);
        if let Some(view) = view.filter(|view| !view.0.is_finished() && view.0.is_dispatchable()) {
            view.0.attached(state, Some(message.id));
        }
        Ok(message)
    }

    async fn delete_original(&self) -> Result<()> {
        self.shared.state.http.execute(self.original_route(reqwest::Method::DELETE)).await
    }

    fn delete_later(&self, delay: Option<Duration>) {
        let Some(delay) = delay else { return };
        let response = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            let _ = response.delete_original().await;
        });
    }
}

builder! {
    /// The request made by [`InteractionResponse::defer`]. Gives `None` if there was nothing to defer.
    pub struct Defer => Option<InteractionCallbackResponse> {
        [response: InteractionResponse]
        /// Whether only the user can see the response.
        ephemeral: [set] bool,
        /// For components: whether to show "thinking" in a new message.
        thinking: [set] bool,
    }
}

impl Defer {
    async fn run(self) -> Result<Option<InteractionCallbackResponse>> {
        self.response.check()?;
        let (ephemeral, thinking) = (self.ephemeral.unwrap_or(false), self.thinking.unwrap_or(false));
        let (kind, hidden) = match self.response.shared.kind {
            InteractionType::Component | InteractionType::ModalSubmit if thinking => {
                (InteractionResponseType::DeferredChannelMessage, ephemeral)
            }
            InteractionType::Component | InteractionType::ModalSubmit => {
                (InteractionResponseType::DeferredMessageUpdate, false)
            }
            InteractionType::ApplicationCommand => {
                (InteractionResponseType::DeferredChannelMessage, ephemeral)
            }
            _ => return Ok(None),
        };
        let mut body = json!({ "type": kind.value() });
        if hidden {
            body["data"] = json!({ "flags": 64 });
        }
        self.response.create(kind, body.into()).await.map(Some)
    }
}

/// The request made by [`InteractionResponse::send_message`].
#[must_use = "a request does nothing until it is awaited"]
pub struct SendInteractionMessage {
    response: InteractionResponse,
    params: MessageParams,
}
message_setters!(SendInteractionMessage: tts, embed, embeds, file, files, view, allowed_mentions, suppress_embeds,
    silent, delete_after, poll);

impl SendInteractionMessage {
    /// Whether only the user can see the message.
    pub fn ephemeral(mut self, ephemeral: bool) -> Self {
        self.params.flags_mut().ephemeral = ephemeral;
        self
    }

    async fn run(mut self) -> Result<InteractionCallbackResponse> {
        self.response.check()?;
        let state = self.response.shared.state.clone();
        // Flags that are all off are left out, as in discord.py.
        self.params.flags = self.params.flags.filter(|flags| flags.any());
        let ephemeral = self.params.flags.is_some_and(|flags| flags.ephemeral);
        let (view, delay) = (self.params.view.clone().flatten(), self.params.delete_after);
        let kind = InteractionResponseType::ChannelMessage;
        let body = wrap(self.params.into_body(state.allowed_mentions().as_ref())?, kind);
        let response = self.response.create(kind, body).await?;
        if let Some(view) = view.filter(|view| !view.0.is_finished()) {
            // Nobody can use the message once the token has expired.
            if ephemeral && view.0.timeout().is_none() {
                view.0.set_timeout(Some(Duration::from_secs(15 * 60)));
            }
            view.0.attached(&state, response.message_id);
        }
        self.response.delete_later(delay);
        Ok(response)
    }
}

/// The request made by [`InteractionResponse::edit_message`].
#[must_use = "a request does nothing until it is awaited"]
pub struct EditInteractionMessage {
    response: InteractionResponse,
    params: MessageParams,
}
message_setters!(EditInteractionMessage: content, edit_embed, embeds, attachments, view, allowed_mentions,
    suppress_embeds, delete_after);

impl EditInteractionMessage {
    async fn run(self) -> Result<Option<InteractionCallbackResponse>> {
        self.response.check()?;
        let shared = self.response.shared.clone();
        if !matches!(shared.kind, InteractionType::Component | InteractionType::ModalSubmit) {
            return Ok(None);
        }
        let (view, delay) = (self.params.view.clone(), self.params.delete_after);
        if let (Some(_), Some(message_id)) = (&view, shared.message_id) {
            // The edit is about to change the components; do not let the event overwrite them.
            shared.state.view_store.remove_message_tracking(message_id);
        }
        let kind = InteractionResponseType::MessageUpdate;
        let body = wrap(self.params.into_body(shared.state.allowed_mentions().as_ref())?, kind);
        let response = self.response.create(kind, body).await?;
        let view = view.flatten().filter(|view| !view.0.is_finished() && view.0.is_dispatchable());
        if let Some(view) = view {
            view.0.attached(&shared.state, shared.message_id.or(response.message_id));
        }
        self.response.delete_later(delay);
        Ok(Some(response))
    }
}

/// The request made by [`Interaction::edit_original_response`].
#[must_use = "a request does nothing until it is awaited"]
pub struct EditOriginalResponse {
    response: InteractionResponse,
    params: MessageParams,
}
message_setters!(EditOriginalResponse: content, edit_embed, embeds, attachments, view, allowed_mentions, poll,
    delete_after);

impl EditOriginalResponse {
    async fn run(self) -> Result<InteractionMessage> {
        let delay = self.params.delete_after;
        let message = self.response.edit_original(self.params).await?;
        self.response.delete_later(delay);
        Ok(message)
    }
}

macro_rules! awaitable {
    ($($name:ident => $out:ty),* $(,)?) => { $(
        impl IntoFuture for $name {
            type Output = Result<$out>;
            type IntoFuture = internal::BoxFuture<'static, Self::Output>;
            fn into_future(self) -> Self::IntoFuture { Box::pin(self.run()) }
        }
    )* };
}
awaitable!(SendInteractionMessage => InteractionCallbackResponse,
    EditInteractionMessage => Option<InteractionCallbackResponse>, EditOriginalResponse => InteractionMessage);

/// What Discord says about a response that was sent.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct InteractionCallbackResponse {
    /// The ID of the interaction.
    pub id: u64,
    /// The type of the response.
    pub type_: InteractionResponseType,
    /// The ID of the message that was created or edited.
    pub message_id: Option<u64>,
    /// The ID of the activity that was launched or joined.
    pub activity_id: Option<String>,
    /// What was created.
    pub resource: Option<InteractionCallbackResource>,
    thinking: bool,
    ephemeral: bool,
}

impl InteractionCallbackResponse {
    /// Whether the response shows "thinking".
    pub fn is_thinking(&self) -> bool {
        self.thinking
    }

    /// Whether only the user can see the response.
    pub fn is_ephemeral(&self) -> bool {
        self.ephemeral
    }
}

/// What a response created.
#[derive(Clone, Debug)]
pub enum InteractionCallbackResource {
    /// A message.
    Message(InteractionMessage),
    /// An activity.
    ActivityInstance(InteractionCallbackActivityInstance),
}

/// A launched activity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InteractionCallbackActivityInstance {
    /// The ID of the activity instance.
    pub id: String,
}

/// The message of the first response. It is edited and deleted through the interaction, which also
/// works where the bot could not edit messages itself.
#[derive(Clone)]
pub struct InteractionMessage {
    message: Message,
    response: InteractionResponse,
}

impl std::ops::Deref for InteractionMessage {
    type Target = Message;
    fn deref(&self) -> &Message {
        &self.message
    }
}
impl fmt::Debug for InteractionMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<InteractionMessage id={}>", self.id)
    }
}

impl InteractionMessage {
    /// Edits the message.
    pub fn edit(&self) -> EditOriginalResponse {
        EditOriginalResponse { response: self.response.clone(), params: MessageParams::default() }
    }

    /// Adds files to the message.
    pub fn add_files(&self, files: impl IntoIterator<Item = File>) -> EditOriginalResponse {
        let old = self.attachments.iter().map(AttachmentOrFile::from);
        self.edit().attachments(old.chain(files.into_iter().map(AttachmentOrFile::from)).collect::<Vec<_>>())
    }

    /// Removes attachments from the message.
    pub fn remove_attachments<'a>(
        &self,
        attachments: impl IntoIterator<Item = &'a crate::Attachment>,
    ) -> EditOriginalResponse {
        let removed: Vec<u64> = attachments.into_iter().map(|attachment| attachment.id).collect();
        self.edit().attachments(self.attachments.iter().filter(|old| !removed.contains(&old.id)))
    }

    /// Deletes the message.
    pub fn delete(&self) -> DeleteInteractionMessage {
        DeleteInteractionMessage::new(self.response.clone())
    }
}

builder! {
    /// The request made by [`InteractionMessage::delete`].
    pub struct DeleteInteractionMessage => () {
        [response: InteractionResponse]
        /// Waits this long in the background before deleting. Errors are then ignored.
        delay: [set] Duration,
    }
}

impl DeleteInteractionMessage {
    async fn run(self) -> Result<()> {
        if self.delay.is_none() {
            return self.response.delete_original().await;
        }
        self.response.delete_later(self.delay);
        Ok(())
    }
}

impl Channel {
    /// Builds a channel that is not in the cache. Guild channels need their guild.
    pub(crate) fn from_json(state: &State, guild: Option<&Guild>, raw: &str) -> Option<Self> {
        use crate::channel::{DMChannel, DMChannelData, GroupChannel, GroupChannelData, GuildChannelKind};
        let payload: ChannelPayload = serde_json::from_str(raw).ok()?;
        let object = Object::new(payload.id);
        match payload.kind {
            ChannelType::Private => {
                let recipients = payload.recipients.into_iter().map(|user| state.store_user(user)).collect();
                let data = Arc::new(DMChannelData { object, recipients });
                Some(Self::DM(DMChannel { state: state.clone(), data }))
            }
            ChannelType::Group => {
                let recipients = payload.recipients.into_iter().map(|user| state.store_user(user)).collect();
                let data = GroupChannelData {
                    object,
                    name: payload.name,
                    owner_id: payload.owner_id,
                    icon: payload.icon,
                    recipients,
                };
                Some(Self::Group(GroupChannel { state: state.clone(), data: Arc::new(data) }))
            }
            ChannelType::NewsThread | ChannelType::PublicThread | ChannelType::PrivateThread => {
                let data = Arc::new(crate::ThreadData::from_json(raw).ok()?);
                Some(Self::Thread(crate::Thread { guild: guild?.clone(), data }))
            }
            _ => Some(GuildChannelKind::from_payload(payload)?.with_guild(guild?).into()),
        }
    }
}

builder! {
    /// What [`Interaction::translate`] gives.
    pub struct TranslateInteraction => Option<String> {
        [state: State, string: locale_str, user_locale: Locale],
        /// The language to translate to.
        locale: [set] Locale,
        /// What the text is for. By default something other than a part of a command.
        data: [set] Value,
    }
}

impl TranslateInteraction {
    async fn run(self) -> Result<Option<String>> {
        let Some(translator) = CommandTree::of(&self.state).and_then(|tree| tree.translator()) else {
            return Ok(None);
        };
        let context = TranslationContext::new(
            TranslationContextLocation::Elsewhere,
            TranslationContextData::Value(self.data.unwrap_or_default()),
        );
        Ok(translator.translate(&self.string, self.locale.unwrap_or(self.user_locale), &context).await?)
    }
}
