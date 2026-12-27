//! Events, as types.
//!
//! discord.py names events with strings. Here each one is a type, so that
//! [`Client::wait_for`](crate::Client::wait_for) knows what to return:
//! `on_message` becomes [`events::Message`](Message).

use std::any::Any;
use std::collections::HashMap;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use futures_util::FutureExt;

use crate::client::Client;
use crate::errors::{Error, Result};
use crate::internal::{BoxFuture, Mutex, RwLock};

/// An event that handlers and `wait_for` can receive.
///
/// Implement it on your own types for custom events, and send them with
/// [`Client::dispatch`](crate::Client::dispatch).
pub trait Event: 'static {
    /// The name without the `on_` prefix.
    const NAME: &'static str;
    /// What handlers receive: a single value, or a tuple of several.
    type Args: Clone + Send + Sync + 'static;
}

macro_rules! events {
    ($( $(#[$m:meta])* $name:ident = $text:literal => $args:ty; )*) => { $(
        $(#[$m])*
        #[derive(Clone, Copy, Debug)]
        pub struct $name;
        impl Event for $name { const NAME: &'static str = $text; type Args = $args; }
    )* };
}

events! {
    /// The client has connected to Discord. This is not the same as being ready.
    Connect = "connect" => ();
    /// The client has lost its connection, or an attempt to connect failed.
    Disconnect = "disconnect" => ();
    /// The client has filled its cache. This can happen more than once.
    Ready = "ready" => ();
    /// The client has resumed a session.
    Resumed = "resumed" => ();
    /// A guild became available again, or did so for the first time after connecting.
    GuildAvailable = "guild_available" => crate::Guild;
    /// The bot was added to a guild.
    GuildJoin = "guild_join" => crate::Guild;
    /// A shard connected to Discord.
    ShardConnect = "shard_connect" => u16;
    /// A shard lost its connection.
    ShardDisconnect = "shard_disconnect" => u16;
    /// A shard has filled its part of the cache.
    ShardReady = "shard_ready" => u16;
    /// A shard resumed its session.
    ShardResumed = "shard_resumed" => u16;
    /// A guild became unavailable, for example in an outage.
    GuildUnavailable = "guild_unavailable" => crate::Guild;
    /// The bot left a guild or was removed from it, or the guild was deleted.
    GuildRemove = "guild_remove" => crate::Guild;
    /// A guild changed, for example its name. Receives it before and after.
    GuildUpdate = "guild_update" => (crate::Guild, crate::Guild);
    /// A guild's emojis changed. Receives the lists before and after.
    GuildEmojisUpdate = "guild_emojis_update" => (crate::Guild, Vec<crate::Emoji>, Vec<crate::Emoji>);
    /// A guild's stickers changed. Receives the lists before and after.
    GuildStickersUpdate = "guild_stickers_update" => (crate::Guild, Vec<crate::GuildSticker>, Vec<crate::GuildSticker>);
    /// An entry was added to the audit log. Needs the `moderation` intent and the permission to view the log.
    AuditLogEntryCreate = "audit_log_entry_create" => crate::AuditLogEntry;
    /// Someone was banned. Receives a member if they were in the cache.
    MemberBan = "member_ban" => (crate::Guild, crate::MemberOrUser);
    /// Someone was unbanned.
    MemberUnban = "member_unban" => (crate::Guild, crate::User);
    /// Someone joined a guild.
    MemberJoin = "member_join" => crate::Member;
    /// A member who was in the cache left a guild.
    MemberRemove = "member_remove" => crate::Member;
    /// Someone left a guild. Fires for members who are not in the cache, too.
    RawMemberRemove = "raw_member_remove" => crate::RawMemberRemoveEvent;
    /// A member changed: nickname, roles, timeout and so on.
    MemberUpdate = "member_update" => (crate::Member, crate::Member);
    /// A user changed: name, avatar and so on.
    UserUpdate = "user_update" => (crate::User, crate::User);
    /// A member's status or activities changed.
    PresenceUpdate = "presence_update" => (crate::Member, crate::Member);
    /// A presence arrived. Only if `enable_raw_presences` is on.
    RawPresenceUpdate = "raw_presence_update" => crate::RawPresenceUpdateEvent;
    /// A role was created.
    GuildRoleCreate = "guild_role_create" => crate::Role;
    /// A role was deleted.
    GuildRoleDelete = "guild_role_delete" => crate::Role;
    /// A role changed.
    GuildRoleUpdate = "guild_role_update" => (crate::Role, crate::Role);
    /// A channel was created.
    GuildChannelCreate = "guild_channel_create" => crate::GuildChannel;
    /// A channel was deleted.
    GuildChannelDelete = "guild_channel_delete" => crate::GuildChannel;
    /// A channel changed.
    GuildChannelUpdate = "guild_channel_update" => (crate::GuildChannel, crate::GuildChannel);
    /// A message was pinned or unpinned. Receives the channel or thread and when the newest pin was made.
    GuildChannelPinsUpdate = "guild_channel_pins_update" => (crate::Channel, Option<crate::utils::DateTime>);
    /// A group changed.
    PrivateChannelUpdate = "private_channel_update" => (crate::GroupChannel, crate::GroupChannel);
    /// A message was pinned or unpinned in a private channel.
    PrivateChannelPinsUpdate = "private_channel_pins_update" => (crate::Channel, Option<crate::utils::DateTime>);
    /// An integration was created, changed or removed.
    GuildIntegrationsUpdate = "guild_integrations_update" => crate::Guild;
    /// An integration was created.
    IntegrationCreate = "integration_create" => crate::Integration;
    /// An integration changed.
    IntegrationUpdate = "integration_update" => crate::Integration;
    /// An integration was removed.
    RawIntegrationDelete = "raw_integration_delete" => crate::RawIntegrationDeleteEvent;
    /// A webhook of a channel was created, changed or removed.
    WebhooksUpdate = "webhooks_update" => crate::GuildChannel;
    /// The permissions of an application command changed.
    RawAppCommandPermissionsUpdate = "raw_app_command_permissions_update" => crate::RawAppCommandPermissionsUpdateEvent;
    /// An automatic moderation rule was created.
    AutomodRuleCreate = "automod_rule_create" => crate::AutoModRule;
    /// An automatic moderation rule changed.
    AutomodRuleUpdate = "automod_rule_update" => crate::AutoModRule;
    /// An automatic moderation rule was deleted.
    AutomodRuleDelete = "automod_rule_delete" => crate::AutoModRule;
    /// Automatic moderation did something.
    AutomodAction = "automod_action" => crate::AutoModAction;
    /// Someone started typing in a channel that is in the cache.
    Typing = "typing" => (crate::MessageableChannel, crate::MemberOrUser, crate::utils::DateTime);
    /// Someone started typing.
    RawTyping = "raw_typing" => crate::RawTypingEvent;
    /// A cached message was edited. Receives it before and after.
    MessageEdit = "message_edit" => (crate::Message, crate::Message);
    /// A cached message was deleted.
    MessageDelete = "message_delete" => crate::Message;
    /// Several messages were deleted at once. Receives those that were in the cache.
    BulkMessageDelete = "bulk_message_delete" => Vec<crate::Message>;
    /// A message was edited, whether it is in the cache or not.
    RawMessageEdit = "raw_message_edit" => crate::RawMessageUpdateEvent;
    /// A message was deleted, whether it is in the cache or not.
    RawMessageDelete = "raw_message_delete" => crate::RawMessageDeleteEvent;
    /// Several messages were deleted at once, whether they are in the cache or not.
    RawBulkMessageDelete = "raw_bulk_message_delete" => crate::RawBulkMessageDeleteEvent;
    /// Someone reacted to a cached message.
    ReactionAdd = "reaction_add" => (crate::Reaction, crate::MemberOrUser);
    /// Someone's reaction was removed from a cached message.
    ReactionRemove = "reaction_remove" => (crate::Reaction, crate::MemberOrUser);
    /// All reactions were removed from a cached message.
    ReactionClear = "reaction_clear" => (crate::Message, Vec<crate::Reaction>);
    /// All reactions with one emoji were removed from a cached message.
    ReactionClearEmoji = "reaction_clear_emoji" => crate::Reaction;
    /// Someone reacted to a message.
    RawReactionAdd = "raw_reaction_add" => crate::RawReactionActionEvent;
    /// Someone's reaction was removed from a message.
    RawReactionRemove = "raw_reaction_remove" => crate::RawReactionActionEvent;
    /// All reactions were removed from a message.
    RawReactionClear = "raw_reaction_clear" => crate::RawReactionClearEvent;
    /// All reactions with one emoji were removed from a message.
    RawReactionClearEmoji = "raw_reaction_clear_emoji" => crate::RawReactionClearEmojiEvent;
    /// Someone voted in the poll of a cached message.
    PollVoteAdd = "poll_vote_add" => (crate::MemberOrUser, crate::PollAnswer);
    /// Someone took back a vote in the poll of a cached message.
    PollVoteRemove = "poll_vote_remove" => (crate::MemberOrUser, crate::PollAnswer);
    /// Someone voted in a poll.
    RawPollVoteAdd = "raw_poll_vote_add" => crate::RawPollVoteActionEvent;
    /// Someone took back a vote in a poll.
    RawPollVoteRemove = "raw_poll_vote_remove" => crate::RawPollVoteActionEvent;
    /// An invite was created.
    InviteCreate = "invite_create" => crate::Invite;
    /// An invite was deleted.
    InviteDelete = "invite_delete" => crate::Invite;
    /// A thread was created.
    ThreadCreate = "thread_create" => crate::Thread;
    /// The bot joined a thread or can see it now.
    ThreadJoin = "thread_join" => crate::Thread;
    /// The bot was removed from a thread or cannot see it any more.
    ThreadRemove = "thread_remove" => crate::Thread;
    /// A cached thread was deleted.
    ThreadDelete = "thread_delete" => crate::Thread;
    /// A cached thread changed.
    ThreadUpdate = "thread_update" => (crate::Thread, crate::Thread);
    /// A thread changed, whether it is in the cache or not.
    RawThreadUpdate = "raw_thread_update" => crate::RawThreadUpdateEvent;
    /// A thread was deleted, whether it is in the cache or not.
    RawThreadDelete = "raw_thread_delete" => crate::RawThreadDeleteEvent;
    /// Someone joined a thread.
    ThreadMemberJoin = "thread_member_join" => crate::ThreadMember;
    /// Someone left a thread.
    ThreadMemberRemove = "thread_member_remove" => crate::ThreadMember;
    /// Someone left a thread, whether they are in the cache or not.
    RawThreadMemberRemove = "raw_thread_member_remove" => crate::RawThreadMembersUpdate;
    /// A stage instance started.
    StageInstanceCreate = "stage_instance_create" => crate::StageInstance;
    /// A stage instance ended.
    StageInstanceDelete = "stage_instance_delete" => crate::StageInstance;
    /// A stage instance changed.
    StageInstanceUpdate = "stage_instance_update" => (crate::StageInstance, crate::StageInstance);
    /// A scheduled event was created.
    ScheduledEventCreate = "scheduled_event_create" => crate::ScheduledEvent;
    /// A scheduled event was deleted.
    ScheduledEventDelete = "scheduled_event_delete" => crate::ScheduledEvent;
    /// A scheduled event changed.
    ScheduledEventUpdate = "scheduled_event_update" => (crate::ScheduledEvent, crate::ScheduledEvent);
    /// Someone is interested in a scheduled event.
    ScheduledEventUserAdd = "scheduled_event_user_add" => (crate::ScheduledEvent, crate::User);
    /// Someone is no longer interested in a scheduled event.
    ScheduledEventUserRemove = "scheduled_event_user_remove" => (crate::ScheduledEvent, crate::User);
    /// A soundboard sound was created.
    SoundboardSoundCreate = "soundboard_sound_create" => crate::SoundboardSound;
    /// A soundboard sound was deleted.
    SoundboardSoundDelete = "soundboard_sound_delete" => crate::SoundboardSound;
    /// A soundboard sound changed.
    SoundboardSoundUpdate = "soundboard_sound_update" => (crate::SoundboardSound, crate::SoundboardSound);
    /// Someone joined, left or moved between voice channels, or was muted, deafened and so on.
    VoiceStateUpdate = "voice_state_update" => (crate::Member, crate::VoiceState, crate::VoiceState);
    /// Someone sent an emoji or a soundboard sound in the bot's voice channel.
    VoiceChannelEffect = "voice_channel_effect" => crate::VoiceChannelEffect;
    /// Someone bought something or was given access to it.
    EntitlementCreate = "entitlement_create" => crate::Entitlement;
    /// An entitlement changed, for example because a subscription ended.
    EntitlementUpdate = "entitlement_update" => crate::Entitlement;
    /// An entitlement was deleted, for example after a refund.
    EntitlementDelete = "entitlement_delete" => crate::Entitlement;
    /// A subscription was created.
    SubscriptionCreate = "subscription_create" => crate::Subscription;
    /// A subscription changed.
    SubscriptionUpdate = "subscription_update" => crate::Subscription;
    /// A subscription was deleted.
    SubscriptionDelete = "subscription_delete" => crate::Subscription;
    /// Someone used a command, component or modal. Prefer the higher-level ways of handling them.
    Interaction = "interaction" => crate::Interaction;
    /// A message was sent.
    Message = "message" => crate::Message;
    /// A command was found and is about to run.
    Command = "command" => crate::ext::commands::Context;
    /// A command finished without an error.
    CommandCompletion = "command_completion" => crate::ext::commands::Context;
    /// A command failed, whether from user input, a check or its own code.
    CommandError = "command_error" => (crate::ext::commands::Context, crate::ext::commands::CommandError);
    /// An application command finished without an error.
    AppCommandCompletion = "app_command_completion" => (crate::Interaction, crate::app_commands::AnyCommand);
    /// The type of any event that arrives over the gateway.
    SocketEventType = "socket_event_type" => String;
    /// A raw gateway message arrived. Needs `enable_debug_events`.
    SocketRawReceive = "socket_raw_receive" => String;
    /// A raw gateway message is about to be sent. Needs `enable_debug_events`.
    SocketRawSend = "socket_raw_send" => String;
}

pub(crate) type Handler =
    Arc<dyn Fn(&Client, &(dyn Any + Send + Sync)) -> BoxFuture<'static, Result<()>> + Send + Sync>;
pub(crate) type ErrorHandler =
    Arc<dyn Fn(&Client, &'static str, Error) -> BoxFuture<'static, Result<()>> + Send + Sync>;
/// Returns whether the waiter is finished and can be removed.
type Waiter = Box<dyn FnMut(&(dyn Any + Send + Sync)) -> bool + Send>;

/// Identifies a listener so that it can be removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ListenerId(pub(crate) u64);

/// Routes events to handlers, listeners and `wait_for`.
#[derive(Default)]
pub(crate) struct Dispatcher {
    /// `on_*` handlers. Registering one replaces the previous one, as in discord.py.
    events: RwLock<HashMap<&'static str, Handler>>,
    /// Extra listeners, of which there can be any number.
    listeners: RwLock<HashMap<&'static str, Vec<(ListenerId, Handler)>>>,
    waiters: Mutex<HashMap<&'static str, Vec<Waiter>>>,
    on_error: RwLock<Option<ErrorHandler>>,
    next_id: AtomicU64,
}

/// Runs a handler so that a panic becomes an error instead of taking anything else down.
pub(crate) async fn guarded<T>(future: impl Future<Output = Result<T>>) -> Result<T> {
    let result = AssertUnwindSafe(future).catch_unwind().await;
    result.unwrap_or_else(|panic| Err(panic_error("handler", &*panic)))
}

/// The error for a panic in user code; `who` says which code it was.
pub(crate) fn panic_error(who: &str, panic: &(dyn Any + Send)) -> Error {
    let text = panic.downcast_ref::<&str>().copied();
    let text = text.or_else(|| panic.downcast_ref::<String>().map(String::as_str));
    Error::msg(format!("{who} panicked: {}", text.unwrap_or("unknown panic")))
}

impl Dispatcher {
    pub(crate) fn set_event(&self, name: &'static str, handler: Handler) {
        self.events.write().insert(name, handler);
    }

    pub(crate) fn has_listeners(&self, name: &str) -> bool {
        self.listeners.read().contains_key(name)
    }

    pub(crate) fn set_on_error(&self, handler: ErrorHandler) {
        *self.on_error.write() = Some(handler);
    }

    pub(crate) fn add_listener(&self, name: &'static str, handler: Handler) -> ListenerId {
        let id = ListenerId(self.next_id.fetch_add(1, Ordering::Relaxed));
        self.listeners.write().entry(name).or_default().push((id, handler));
        id
    }

    pub(crate) fn remove_listener(&self, id: ListenerId) {
        self.listeners.write().retain(|_, list| {
            list.retain(|(other, _)| *other != id);
            !list.is_empty()
        });
    }

    pub(crate) fn add_waiter(&self, name: &'static str, waiter: Waiter) {
        let mut waiters = self.waiters.lock();
        waiters.entry(name).or_default().push(waiter);
    }

    /// Whether anything would notice the event.
    pub(crate) fn is_wanted(&self, name: &str) -> bool {
        self.events.read().contains_key(name)
            || self.listeners.read().contains_key(name)
            || self.waiters.lock().contains_key(name)
    }

    pub(crate) fn dispatch<E: Event>(&self, client: &Client, args: &E::Args) {
        log::debug!("Dispatching event {}", E::NAME);
        {
            let mut waiters = self.waiters.lock();
            if let Some(list) = waiters.get_mut(E::NAME) {
                list.retain_mut(|waiter| !waiter(args));
                if list.is_empty() {
                    waiters.remove(E::NAME);
                }
            }
        }
        let event = self.events.read().get(E::NAME).cloned();
        if let Some(handler) = event {
            self.spawn(client, E::NAME, handler(client, args));
        }
        let listeners: Vec<_> = self
            .listeners
            .read()
            .get(E::NAME)
            .into_iter()
            .flatten()
            .map(|(_, handler)| handler.clone())
            .collect();
        for handler in listeners {
            self.spawn(client, E::NAME, handler(client, args));
        }
    }

    /// Runs a handler in its own task, sending errors and panics to `on_error`.
    pub(crate) fn spawn(&self, client: &Client, name: &'static str, future: BoxFuture<'static, Result<()>>) {
        let client = client.clone();
        tokio::spawn(async move {
            if let Err(error) = guarded(future).await {
                client.state.dispatcher.report(&client, name, error).await;
            }
        });
    }

    pub(crate) async fn report(&self, client: &Client, name: &'static str, error: Error) {
        let handler = self.on_error.read().clone();
        match handler {
            Some(handler) => {
                if let Err(error) = guarded(handler(client, name, error)).await {
                    log::error!("Ignoring exception in on_error: {error:?}");
                }
            }
            None => log::error!("Ignoring exception in on_{name}: {error:?}"),
        }
    }
}

/// Lets handlers take the client, the bot or shared data as a parameter.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be taken by an event handler here",
    note = "handlers can take `Bot`, `Client` and the arguments of the event"
)]
pub trait FromClient: Sized {
    /// Gets the value. Fails when, for example, a plain `Client` is running and the handler wants a `Bot`.
    fn from_client(client: &Client) -> Result<Self>;
}

impl FromClient for Client {
    fn from_client(client: &Client) -> Result<Self> {
        Ok(client.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn panics_become_errors() {
        let error = guarded(async { if true { panic!("boom {}", 1) } else { Ok(()) } }).await.unwrap_err();
        assert_eq!(error.to_string(), "handler panicked: boom 1");
        assert!(guarded(async { Ok(1) }).await.is_ok());
    }
}

/// Carries the arguments of `before_identify_hook`, which is a hook and never dispatched.
#[doc(hidden)]
#[derive(Debug)]
pub struct BeforeIdentifyHook;
impl Event for BeforeIdentifyHook {
    const NAME: &'static str = "before_identify_hook";
    type Args = (Option<u16>, bool);
}
