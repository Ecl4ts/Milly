//! What each gateway event does to the cache, and what it dispatches.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::value::RawValue;

use crate::app_commands::models::{AppCommandPermissions, PermissionPayload};
use crate::channel::*;
use crate::enums::{ChannelType, ReactionType};
use crate::events;
use crate::guild::{Guild, GuildData};
use crate::internal;
use crate::member::{Member, MemberData, MemberOrUser, MemberPayload, VoiceStateData};
use crate::message::{Message, MessageData};
use crate::role::RoleData;
use crate::state::{ConnectionState, PrivateChannelData};
use crate::threads::{Thread, ThreadData, ThreadMember, ThreadMemberData};
use crate::user::{ClientUserData, User, UserData};
use crate::utils::DateTime;
use crate::*;

type Parsed = serde_json::Result<()>;

/// Reads the listed fields of an event: required IDs; optional IDs; anything else.
macro_rules! payload {
    ($raw:expr; $($id:ident),*; $($opt:ident),*; $($(#[$m:meta])* $field:ident: $ty:ty),* $(,)?) => {{
        #[derive(Deserialize)]
        struct Payload {
            $( #[serde(deserialize_with = "internal::id")] $id: u64, )*
            $( #[serde(default, deserialize_with = "internal::opt_id")] $opt: Option<u64>, )*
            $( $(#[$m])* $field: $ty, )*
        }
        serde_json::from_str::<Payload>($raw)?
    }};
}

/// The guild of an event, or leaves the handler if it is not cached.
macro_rules! guild {
    ($state:expr, $id:expr) => {
        match $state.get_guild($id) {
            Some(guild) => guild,
            None => {
                log::debug!("Discarding an event that references an unknown guild ID: {}.", $id);
                return Ok(());
            }
        }
    };
}

/// The names of the keys in a JSON object.
fn keys(raw: &str) -> serde_json::Result<HashMap<Cow<'_, str>, IgnoredAny>> {
    serde_json::from_str(raw)
}

/// Whether `on_user_update` should fire. discord.py compares the same fields.
fn user_changed(a: &UserData, b: &UserData) -> bool {
    a.name != b.name
        || a.discriminator != b.discriminator
        || a.avatar != b.avatar
        || a.global_name != b.global_name
        || a.public_flags != b.public_flags
        || a.decoration_data() != b.decoration_data()
        || a.primary_guild_data() != b.primary_guild_data()
}

impl ConnectionState {
    /// Handles every event that is not about the connection itself. Returns false if it is unknown.
    pub(crate) fn parse_model_event(self: &Arc<Self>, name: &str, raw: &str) -> serde_json::Result<bool> {
        match name {
            "MESSAGE_DELETE" => self.parse_message_delete(raw),
            "MESSAGE_DELETE_BULK" => self.parse_message_delete_bulk(raw),
            "MESSAGE_UPDATE" => self.parse_message_update(raw),
            "MESSAGE_REACTION_ADD" => self.parse_message_reaction(raw, true),
            "MESSAGE_REACTION_REMOVE" => self.parse_message_reaction(raw, false),
            "MESSAGE_REACTION_REMOVE_ALL" => self.parse_message_reaction_remove_all(raw),
            "MESSAGE_REACTION_REMOVE_EMOJI" => self.parse_message_reaction_remove_emoji(raw),
            "MESSAGE_POLL_VOTE_ADD" => self.parse_message_poll_vote(raw, true),
            "MESSAGE_POLL_VOTE_REMOVE" => self.parse_message_poll_vote(raw, false),
            "PRESENCE_UPDATE" => self.parse_presence_update(raw),
            "USER_UPDATE" => self.parse_user_update(raw),
            "TYPING_START" => self.parse_typing_start(raw),
            "INVITE_CREATE" => {
                Invite::from_gateway(self, raw).map(|invite| self.dispatch::<events::InviteCreate>(invite))
            }
            "INVITE_DELETE" => {
                Invite::from_gateway(self, raw).map(|invite| self.dispatch::<events::InviteDelete>(invite))
            }
            "CHANNEL_CREATE" => self.parse_channel_create(raw),
            "CHANNEL_UPDATE" => self.parse_channel_update(raw),
            "CHANNEL_DELETE" => self.parse_channel_delete(raw),
            "CHANNEL_PINS_UPDATE" => self.parse_channel_pins_update(raw),
            "THREAD_CREATE" => self.parse_thread_create(raw),
            "THREAD_UPDATE" => self.parse_thread_update(raw),
            "THREAD_DELETE" => self.parse_thread_delete(raw),
            "THREAD_LIST_SYNC" => self.parse_thread_list_sync(raw),
            "THREAD_MEMBER_UPDATE" => self.parse_thread_member_update(raw),
            "THREAD_MEMBERS_UPDATE" => self.parse_thread_members_update(raw),
            "GUILD_MEMBER_ADD" => self.parse_guild_member_add(raw),
            "GUILD_MEMBER_REMOVE" => self.parse_guild_member_remove(raw),
            "GUILD_MEMBER_UPDATE" => self.parse_guild_member_update(raw),
            "GUILD_UPDATE" => self.parse_guild_update(raw),
            "GUILD_DELETE" => self.parse_guild_delete(raw),
            "GUILD_BAN_ADD" => self.parse_guild_ban(raw, true),
            "GUILD_BAN_REMOVE" => self.parse_guild_ban(raw, false),
            "GUILD_ROLE_CREATE" => self.parse_guild_role(raw, true),
            "GUILD_ROLE_UPDATE" => self.parse_guild_role(raw, false),
            "GUILD_ROLE_DELETE" => self.parse_guild_role_delete(raw),
            "GUILD_EMOJIS_UPDATE" => self.parse_guild_emojis_update(raw),
            "GUILD_STICKERS_UPDATE" => self.parse_guild_stickers_update(raw),
            "GUILD_AUDIT_LOG_ENTRY_CREATE" => self.parse_in_guild(raw, AuditLogEntry::from_event, |s, e| {
                s.dispatch::<events::AuditLogEntryCreate>(e)
            }),
            "AUTO_MODERATION_RULE_CREATE" => self.parse_in_guild(raw, AutoModRule::from_event, |s, e| {
                s.dispatch::<events::AutomodRuleCreate>(e)
            }),
            "AUTO_MODERATION_RULE_UPDATE" => self.parse_in_guild(raw, AutoModRule::from_event, |s, e| {
                s.dispatch::<events::AutomodRuleUpdate>(e)
            }),
            "AUTO_MODERATION_RULE_DELETE" => self.parse_in_guild(raw, AutoModRule::from_event, |s, e| {
                s.dispatch::<events::AutomodRuleDelete>(e)
            }),
            "AUTO_MODERATION_ACTION_EXECUTION" => {
                self.parse_in_guild(raw, AutoModAction::from_event, |s, e| {
                    s.dispatch::<events::AutomodAction>(e)
                })
            }
            "INTEGRATION_CREATE" => self.parse_in_guild(raw, Integration::from_event, |s, e| {
                s.dispatch::<events::IntegrationCreate>(e)
            }),
            "INTEGRATION_UPDATE" => self.parse_in_guild(raw, Integration::from_event, |s, e| {
                s.dispatch::<events::IntegrationUpdate>(e)
            }),
            "INTEGRATION_DELETE" => self.parse_integration_delete(raw),
            "GUILD_INTEGRATIONS_UPDATE" => self.parse_in_guild(
                raw,
                |guild, _| Ok(guild.clone()),
                |s, guild| {
                    s.dispatch::<events::GuildIntegrationsUpdate>(guild);
                },
            ),
            "WEBHOOKS_UPDATE" => self.parse_webhooks_update(raw),
            "STAGE_INSTANCE_CREATE" => self.parse_stage_instance_create(raw),
            "STAGE_INSTANCE_UPDATE" => self.parse_stage_instance_update(raw),
            "STAGE_INSTANCE_DELETE" => self.parse_stage_instance_delete(raw),
            "GUILD_SCHEDULED_EVENT_CREATE" => self.parse_scheduled_event_create(raw),
            "GUILD_SCHEDULED_EVENT_UPDATE" => self.parse_scheduled_event_update(raw),
            "GUILD_SCHEDULED_EVENT_DELETE" => self.parse_scheduled_event_delete(raw),
            "GUILD_SCHEDULED_EVENT_USER_ADD" => self.parse_scheduled_event_user(raw, true),
            "GUILD_SCHEDULED_EVENT_USER_REMOVE" => self.parse_scheduled_event_user(raw, false),
            "GUILD_SOUNDBOARD_SOUND_CREATE" => self.parse_soundboard_sound_create(raw),
            "GUILD_SOUNDBOARD_SOUND_UPDATE" => self.parse_soundboard_sound_update(raw),
            "GUILD_SOUNDBOARD_SOUNDS_UPDATE" => self.parse_soundboard_sounds_update(raw),
            "GUILD_SOUNDBOARD_SOUND_DELETE" => self.parse_soundboard_sound_delete(raw),
            "APPLICATION_COMMAND_PERMISSIONS_UPDATE" => self.parse_app_command_permissions_update(raw),
            "VOICE_STATE_UPDATE" => self.parse_voice_state_update(raw),
            #[cfg(feature = "voice")]
            "VOICE_SERVER_UPDATE" => {
                let update: crate::VoiceServerUpdate = serde_json::from_str(raw)?;
                self.update_voice_client(update.guild_id, crate::voice_client::Update::Server(update));
                Ok(())
            }
            "VOICE_CHANNEL_EFFECT_SEND" => self.parse_voice_channel_effect_send(raw),
            "ENTITLEMENT_CREATE" => {
                self.entitlement(raw).map(|e| self.dispatch::<events::EntitlementCreate>(e))
            }
            "ENTITLEMENT_UPDATE" => {
                self.entitlement(raw).map(|e| self.dispatch::<events::EntitlementUpdate>(e))
            }
            "ENTITLEMENT_DELETE" => {
                self.entitlement(raw).map(|e| self.dispatch::<events::EntitlementDelete>(e))
            }
            "SUBSCRIPTION_CREATE" => {
                self.subscription(raw).map(|s| self.dispatch::<events::SubscriptionCreate>(s))
            }
            "SUBSCRIPTION_UPDATE" => {
                self.subscription(raw).map(|s| self.dispatch::<events::SubscriptionUpdate>(s))
            }
            "SUBSCRIPTION_DELETE" => {
                self.subscription(raw).map(|s| self.dispatch::<events::SubscriptionDelete>(s))
            }
            _ => return Ok(false),
        }
        .map(|()| true)
    }

    fn entitlement(self: &Arc<Self>, raw: &str) -> serde_json::Result<Entitlement> {
        Ok(Entitlement::new(self, serde_json::from_str(raw)?))
    }

    fn subscription(self: &Arc<Self>, raw: &str) -> serde_json::Result<Subscription> {
        Ok(Subscription::new(self, serde_json::from_str(raw)?))
    }

    /// For events that only turn into a model of a cached guild.
    fn parse_in_guild<T>(
        self: &Arc<Self>,
        raw: &str,
        read: impl FnOnce(&Guild, &str) -> serde_json::Result<T>,
        dispatch: impl FnOnce(&Arc<Self>, T),
    ) -> Parsed {
        let guild = guild!(self, payload!(raw; guild_id;;).guild_id);
        dispatch(self, read(&guild, raw)?);
        Ok(())
    }

    /// Finds a member in a guild, or a user in a private channel.
    fn member_or_user(self: &Arc<Self>, guild_id: Option<u64>, user_id: u64) -> Option<MemberOrUser> {
        match guild_id {
            Some(guild_id) => self.get_guild(guild_id)?.get_member(user_id).map(MemberOrUser::Member),
            None => self.get_user(user_id).map(MemberOrUser::User),
        }
    }

    // Messages.

    fn remove_messages(&self, remove: impl Fn(&MessageData) -> bool) {
        self.cache.messages.lock().retain(|message| !remove(message));
    }

    fn parse_message_delete(self: &Arc<Self>, raw: &str) -> Parsed {
        let p = payload!(raw; id, channel_id; guild_id;);
        let cached_message = self.get_message(p.id);
        self.dispatch::<events::RawMessageDelete>(RawMessageDeleteEvent {
            message_id: p.id,
            channel_id: p.channel_id,
            guild_id: p.guild_id,
            cached_message: cached_message.clone(),
        });
        if let Some(message) = cached_message {
            self.dispatch::<events::MessageDelete>(message);
            self.remove_messages(|message| message.id == p.id);
        }
        Ok(())
    }

    fn parse_message_delete_bulk(self: &Arc<Self>, raw: &str) -> Parsed {
        let p =
            payload!(raw; channel_id; guild_id; #[serde(deserialize_with = "internal::ids")] ids: Box<[u64]>);
        let message_ids: std::collections::HashSet<u64> = p.ids.iter().copied().collect();
        let found: Vec<_> = {
            let messages = self.cache.messages.lock();
            messages.iter().filter(|message| message_ids.contains(&message.id)).cloned().collect()
        };
        let cached_messages: Vec<_> = found.into_iter().map(|data| Message::resolve(self, data)).collect();
        self.dispatch::<events::RawBulkMessageDelete>(RawBulkMessageDeleteEvent {
            message_ids: message_ids.clone(),
            channel_id: p.channel_id,
            guild_id: p.guild_id,
            cached_messages: cached_messages.clone(),
        });
        if !cached_messages.is_empty() {
            self.dispatch::<events::BulkMessageDelete>(cached_messages);
            self.remove_messages(|message| message_ids.contains(&message.id));
        }
        Ok(())
    }

    fn parse_message_update(self: &Arc<Self>, raw: &str) -> Parsed {
        let new: MessageData = serde_json::from_str(raw)?;
        let before = self.get_message(new.id);
        let new = Arc::new(new);
        if self.dispatcher.is_wanted("raw_message_edit") {
            self.dispatch::<events::RawMessageEdit>(RawMessageUpdateEvent {
                message_id: new.id,
                channel_id: new.channel_id,
                guild_id: new.guild_id,
                data: Arc::new(serde_json::from_str(raw)?),
                message: Message::resolve(self, new.clone()),
                cached_message: before.clone(),
            });
        }
        let keys = keys(raw)?;
        let has = |name: &str| keys.contains_key(name);
        if has("components") {
            // A view sent as the answer to an interaction is tracked by the ID of the interaction.
            let entity_id = new.interaction.as_ref().map_or(new.id, |interaction| interaction.id);
            self.view_store.update_from_message(entity_id, &new.components);
        }
        let Some(before) = before else { return Ok(()) };
        let id = new.id;
        let mut new = Arc::unwrap_or_clone(new);
        let mut after = None;
        self.change_message(id, |cached| {
            // An edit only contains part of a message, so what it leaves out stays.
            macro_rules! take {
                ($($key:literal => $($field:ident).+),* $(,)?) => {
                    $( if has($key) { cached.$($field).+ = std::mem::take(&mut new.$($field).+); } )*
                };
            }
            cached.author = new.author.clone();
            if new.member.is_some() {
                cached.member = new.member.take();
            }
            if has("type") {
                cached.type_ = new.type_;
            }
            take! {
                "content" => content, "embeds" => embeds, "attachments" => attachments, "components" => components, "tts" => tts,
                "pinned" => pinned, "mention_everyone" => mention_everyone, "flags" => flags,
                "edited_timestamp" => edited_timestamp, "application_id" => application_id, "nonce" => nonce,
                "mentions" => mentions, "mention_roles" => mention_roles,
            }
            if has("poll") {
                cached.extras_mut().poll = new.extras_mut().poll.take();
            }
            if has("call") {
                cached.extras_mut().call = new.extras_mut().call.take();
            }
            if has("application") {
                cached.extras_mut().application = new.extras_mut().application.take();
            }
            after = Some(Arc::new(cached.clone()));
        });
        // The message may have dropped out of the cache in the meantime.
        if let Some(after) = after {
            self.dispatch::<events::MessageEdit>((before, Message::resolve(self, after)));
        }
        Ok(())
    }

    fn parse_message_reaction(self: &Arc<Self>, raw: &str, added: bool) -> Parsed {
        let p = payload!(raw; message_id, channel_id, user_id; guild_id, message_author_id;
            emoji: PartialEmoji,
            #[serde(default, deserialize_with = "internal::lenient_opt")] member: Option<MemberPayload>,
            #[serde(default, deserialize_with = "internal::nullable")] burst: bool,
            #[serde(default, deserialize_with = "internal::lenient")] burst_colors: Vec<String>,
            #[serde(default, rename = "type")] kind: Option<ReactionType>,
        );
        let guild = p.guild_id.and_then(|id| self.get_guild(id));
        let member = guild.as_ref().and_then(|guild| {
            let mut payload = p.member.filter(|_| added)?;
            let user = self.store_user(payload.user.take()?);
            Some(guild.member_from_payload(payload, &user))
        });
        let event = RawReactionActionEvent {
            message_id: p.message_id,
            user_id: p.user_id,
            channel_id: p.channel_id,
            guild_id: p.guild_id,
            emoji: p.emoji.with_state(&self.client()),
            member: member.clone(),
            message_author_id: p.message_author_id,
            event_type: if added { "REACTION_ADD" } else { "REACTION_REMOVE" },
            burst: p.burst,
            burst_colours: p.burst_colors.iter().filter_map(|c| Colour::from_str(c).ok()).collect(),
            type_: p.kind.unwrap_or(ReactionType::Normal),
        };
        let emoji = event.emoji.clone();
        if added {
            self.dispatch::<events::RawReactionAdd>(event);
        } else {
            self.dispatch::<events::RawReactionRemove>(event);
        }

        let me = Some(p.user_id) == self.self_id();
        let mut changed = None;
        self.change_message(p.message_id, |message| {
            changed = if added {
                Some(message.add_reaction(&emoji, me))
            } else {
                message.remove_reaction(&emoji, me)
            };
        });
        let (Some(reaction), Some(message)) = (changed, self.get_message(p.message_id)) else {
            return Ok(());
        };
        let user = member.map(MemberOrUser::Member).or_else(|| self.member_or_user(p.guild_id, p.user_id));
        if let Some(user) = user {
            let reaction = Reaction::new(&message, &reaction);
            if added {
                self.dispatch::<events::ReactionAdd>((reaction, user));
            } else {
                self.dispatch::<events::ReactionRemove>((reaction, user));
            }
        }
        Ok(())
    }

    fn parse_message_reaction_remove_all(self: &Arc<Self>, raw: &str) -> Parsed {
        let p = payload!(raw; message_id, channel_id; guild_id;);
        self.dispatch::<events::RawReactionClear>(RawReactionClearEvent {
            message_id: p.message_id,
            channel_id: p.channel_id,
            guild_id: p.guild_id,
        });
        let Some(before) = self.get_message(p.message_id) else { return Ok(()) };
        self.change_message(p.message_id, |message| message.reactions.clear());
        let reactions = before.reactions();
        let message = self.get_message(p.message_id).unwrap_or(before);
        self.dispatch::<events::ReactionClear>((message, reactions));
        Ok(())
    }

    fn parse_message_reaction_remove_emoji(self: &Arc<Self>, raw: &str) -> Parsed {
        let p = payload!(raw; message_id, channel_id; guild_id; emoji: PartialEmoji);
        let emoji = p.emoji.with_state(&self.client());
        self.dispatch::<events::RawReactionClearEmoji>(RawReactionClearEmojiEvent {
            message_id: p.message_id,
            channel_id: p.channel_id,
            guild_id: p.guild_id,
            emoji: emoji.clone(),
        });
        let mut cleared = None;
        self.change_message(p.message_id, |message| cleared = message.clear_emoji(&emoji));
        if let (Some(reaction), Some(message)) = (cleared, self.get_message(p.message_id)) {
            self.dispatch::<events::ReactionClearEmoji>(Reaction::new(&message, &reaction));
        }
        Ok(())
    }

    fn parse_message_poll_vote(self: &Arc<Self>, raw: &str, added: bool) -> Parsed {
        let p = payload!(raw; user_id, channel_id, message_id; guild_id; answer_id: u32);
        let event = RawPollVoteActionEvent {
            user_id: p.user_id,
            channel_id: p.channel_id,
            message_id: p.message_id,
            guild_id: p.guild_id,
            answer_id: p.answer_id,
        };
        if added {
            self.dispatch::<events::RawPollVoteAdd>(event);
        } else {
            self.dispatch::<events::RawPollVoteRemove>(event);
        }
        let Some(user) = self.member_or_user(p.guild_id, p.user_id) else { return Ok(()) };
        let me = Some(p.user_id) == self.self_id();
        self.change_message(p.message_id, |message| {
            // Looked at first, because extras_mut allocates.
            if message.poll.is_some()
                && let Some(poll) = &mut message.extras_mut().poll
            {
                Arc::make_mut(poll).handle_vote(p.answer_id, added, me);
            }
        });
        let answer = self
            .get_message(p.message_id)
            .and_then(|message| message.poll())
            .and_then(|poll| poll.get_answer(p.answer_id));
        if let Some(answer) = answer {
            if added {
                self.dispatch::<events::PollVoteAdd>((user, answer));
            } else {
                self.dispatch::<events::PollVoteRemove>((user, answer));
            }
        }
        Ok(())
    }

    // Users and members.

    /// Stores a newer version of a user everywhere, and announces it if something visible changed.
    fn update_user(self: &Arc<Self>, old: &Arc<UserData>, new: UserData) -> Arc<UserData> {
        if !user_changed(old, &new) {
            return old.clone();
        }
        let new = self.store_user(new);
        for guild in self.guilds() {
            if let Some(member) = guild.store.write().members.get_mut(&new.id) {
                Arc::make_mut(member).user = new.clone();
            }
        }
        self.dispatch::<events::UserUpdate>((User::new(self, old.clone()), User::new(self, new.clone())));
        new
    }

    /// Changes a cached member. Returns the snapshots before and after.
    fn change_member(
        guild: &Guild,
        id: u64,
        change: impl FnOnce(&mut MemberData),
    ) -> Option<(Member, Member)> {
        let (before, after) = {
            let mut store = guild.store.write();
            let member = store.members.get_mut(&id)?;
            let before = member.clone();
            change(Arc::make_mut(member));
            (before, member.clone())
        };
        Some((guild.member(&before), guild.member(&after)))
    }

    fn parse_presence_update(self: &Arc<Self>, raw: &str) -> Parsed {
        let (event, user) = RawPresenceUpdateEvent::from_json(self, raw)?;
        let raw_presences = {
            let options = self.options.read();
            let default = !options.intents.members && options.intents.presences;
            options.enable_raw_presences.unwrap_or(default)
        };
        if raw_presences {
            self.dispatch::<events::RawPresenceUpdate>(event.clone());
        }
        let Some(guild) = &event.guild else { return Ok(()) };
        let Some(old) = guild.get_member(event.user_id) else {
            log::debug!("PRESENCE_UPDATE referencing an unknown member ID: {}. Discarding.", event.user_id);
            return Ok(());
        };
        if let Some(user) = user {
            self.update_user(&old.data.user, user);
        }
        let presence = presences::Presence::shared(event.client_status, event.activities.clone());
        let changed = Self::change_member(guild, event.user_id, |member| member.presence = presence);
        if let Some((_, after)) = changed {
            self.dispatch::<events::PresenceUpdate>((old, after));
        }
        Ok(())
    }

    fn parse_user_update(self: &Arc<Self>, raw: &str) -> Parsed {
        *self.user.write() = Some(Arc::new(ClientUserData::from_json(raw)?));
        Ok(())
    }

    fn parse_typing_start(self: &Arc<Self>, raw: &str) -> Parsed {
        let p = payload!(raw; channel_id, user_id; guild_id;
            timestamp: i64,
            #[serde(default, deserialize_with = "internal::lenient_opt")] member: Option<MemberPayload>,
        );
        let timestamp = DateTime::from_timestamp(p.timestamp, 0).unwrap_or_default();
        let guild = p.guild_id.and_then(|id| self.get_guild(id));
        let user = self.member_or_user(p.guild_id, p.user_id).or_else(|| {
            let mut payload = p.member?;
            let user = self.store_user(payload.user.take()?);
            Some(MemberOrUser::Member(guild.as_ref()?.member_from_payload(payload, &user)))
        });
        if let Some(user) = &user {
            let mut channel = self.messageable(p.channel_id, p.guild_id);
            if let MessageableChannel::DM(dm) = &mut channel
                && dm.data.recipients.is_empty()
            {
                Arc::make_mut(&mut dm.data).recipients.push(user.to_user().data.clone());
            }
            self.dispatch::<events::Typing>((channel, user.clone(), timestamp));
        }
        self.dispatch::<events::RawTyping>(RawTypingEvent {
            channel_id: p.channel_id,
            user_id: p.user_id,
            user,
            timestamp,
            guild_id: p.guild_id,
        });
        Ok(())
    }

    fn parse_guild_member_add(self: &Arc<Self>, raw: &str) -> Parsed {
        let guild = guild!(self, payload!(raw; guild_id;;).guild_id);
        let mut payload: MemberPayload = serde_json::from_str(raw)?;
        let Some(user) = payload.user.take() else { return Ok(()) };
        if guild.get_member(user.id).is_some() {
            log::debug!("GUILD_MEMBER_ADD referencing an already cached member ID: {}. Discarding.", user.id);
            return Ok(());
        }
        let member = Arc::new(payload.into_data(self.store_user(user)));
        let joined = self.options.read().member_cache_flags().joined;
        {
            let mut store = guild.store.write();
            if joined {
                store.members.insert(member.id, member.clone());
            }
            store.member_count = store.member_count.map(|count| count + 1);
        }
        self.dispatch::<events::MemberJoin>(guild.member(&member));
        Ok(())
    }

    fn parse_guild_member_remove(self: &Arc<Self>, raw: &str) -> Parsed {
        let p = payload!(raw; guild_id;; user: UserData);
        let mut user = None;
        if let Some(guild) = self.get_guild(p.guild_id) {
            let member = {
                let mut store = guild.store.write();
                store.member_count = store.member_count.map(|count| count.saturating_sub(1));
                store.members.remove(&p.user.id)
            };
            if let Some(member) = member {
                let member = guild.member(&member);
                self.dispatch::<events::MemberRemove>(member.clone());
                user = Some(MemberOrUser::Member(member));
            }
        } else {
            log::debug!("GUILD_MEMBER_REMOVE referencing an unknown guild ID: {}. Discarding.", p.guild_id);
        }
        let user = user.unwrap_or_else(|| MemberOrUser::User(User::new(self, self.store_user(p.user))));
        self.dispatch::<events::RawMemberRemove>(RawMemberRemoveEvent { user, guild_id: p.guild_id });
        Ok(())
    }

    fn parse_guild_member_update(self: &Arc<Self>, raw: &str) -> Parsed {
        let guild = guild!(self, payload!(raw; guild_id;;).guild_id);
        let mut payload: MemberPayload = serde_json::from_str(raw)?;
        let Some(user) = payload.user.take() else { return Ok(()) };
        let user_id = user.id;
        let Some(old) = guild.get_member(user_id) else {
            if self.options.read().member_cache_flags().joined {
                let member = payload.into_data(match self.cache.users.lock().get(user_id) {
                    Some(old) => old,
                    None => Arc::new(user.clone()),
                });
                let mut member = member;
                member.user = self.update_user(&member.user, user);
                guild.store.write().members.insert(user_id, Arc::new(member));
            }
            log::debug!("GUILD_MEMBER_UPDATE referencing an unknown member ID: {user_id}. Discarding.");
            return Ok(());
        };
        let keys = keys(raw)?;
        let user = self.update_user(&old.data.user, user);
        let changed = Self::change_member(&guild, user_id, |member| {
            let mut new = payload.into_data(user);
            new.presence = member.presence.take();
            new.joined_at = new.joined_at.or(member.joined_at);
            if !keys.contains_key("nick") {
                new.nick = member.nick.take();
            }
            if !keys.contains_key("pending") {
                new.pending = member.pending;
            }
            *member = new;
        });
        if let Some((_, after)) = changed {
            self.dispatch::<events::MemberUpdate>((old, after));
        }
        Ok(())
    }

    // Channels.

    fn parse_channel_create(self: &Arc<Self>, raw: &str) -> Parsed {
        let payload: ChannelPayload = serde_json::from_str(raw)?;
        let Some(guild_id) = payload.guild_id else { return Ok(()) };
        let guild = guild!(self, guild_id);
        let id = payload.id;
        match GuildChannelKind::from_payload(payload) {
            Some(channel) => {
                guild.store.write().channels.insert(id, channel.clone());
                self.dispatch::<events::GuildChannelCreate>(channel.with_guild(&guild));
            }
            None => log::debug!("CHANNEL_CREATE referencing an unknown channel type. Discarding."),
        }
        Ok(())
    }

    fn parse_channel_update(self: &Arc<Self>, raw: &str) -> Parsed {
        let payload: ChannelPayload = serde_json::from_str(raw)?;
        let id = payload.id;
        if payload.kind == ChannelType::Group {
            let Some(Channel::Group(before)) = self.get_private_channel(id) else {
                log::debug!("CHANNEL_UPDATE referencing an unknown channel ID: {id}. Discarding.");
                return Ok(());
            };
            let mut after = before.clone();
            {
                let data = Arc::make_mut(&mut after.data);
                (data.name, data.icon) = (payload.name, payload.icon);
                data.owner_id = payload.owner_id.or(data.owner_id);
                if !payload.recipients.is_empty() {
                    data.recipients = payload.recipients.into_iter().map(|u| self.store_user(u)).collect();
                }
            }
            if let Some(slot) = self.cache.private_channels.lock().iter_mut().find(|c| c.id() == id) {
                *slot = PrivateChannelData::Group(after.data.clone());
            }
            self.dispatch::<events::PrivateChannelUpdate>((before, after));
            return Ok(());
        }
        let Some(guild_id) = payload.guild_id else { return Ok(()) };
        let guild = guild!(self, guild_id);
        let Some(after) = GuildChannelKind::from_payload(payload) else { return Ok(()) };
        let before = {
            let mut store = guild.store.write();
            store.channels.get_mut(&id).map(|slot| std::mem::replace(slot, after.clone()))
        };
        match before {
            Some(before) => self.dispatch::<events::GuildChannelUpdate>((
                before.with_guild(&guild),
                after.with_guild(&guild),
            )),
            None => log::debug!("CHANNEL_UPDATE referencing an unknown channel ID: {id}. Discarding."),
        }
        Ok(())
    }

    fn parse_channel_delete(self: &Arc<Self>, raw: &str) -> Parsed {
        let p = payload!(raw; id; guild_id;);
        let Some(guild_id) = p.guild_id else { return Ok(()) };
        let guild = guild!(self, guild_id);
        let Some(channel) = guild.store.write().channels.remove(&p.id) else { return Ok(()) };
        let (events, threads) = {
            let mut store = guild.store.write();
            let events: Vec<_> = if matches!(channel, GuildChannelKind::Voice(_) | GuildChannelKind::Stage(_))
            {
                store.scheduled_events.extract_if(|_, event| event.channel_id == Some(p.id)).collect()
            } else {
                Vec::new()
            };
            let threads: Vec<_> = store.threads.extract_if(|_, thread| thread.parent_id == p.id).collect();
            (events, threads)
        };
        self.dispatch::<events::GuildChannelDelete>(channel.with_guild(&guild));
        for (_, event) in events {
            self.dispatch::<events::ScheduledEventDelete>(ScheduledEvent::new(self, event));
        }
        for (_, data) in threads {
            let thread = Thread { guild: guild.clone(), data };
            self.dispatch::<events::ThreadDelete>(thread.clone());
            self.dispatch::<events::RawThreadDelete>(RawThreadDeleteEvent {
                thread_id: thread.id,
                thread_type: thread.kind,
                guild_id,
                parent_id: thread.parent_id,
                thread: Some(thread),
            });
        }
        Ok(())
    }

    fn parse_channel_pins_update(self: &Arc<Self>, raw: &str) -> Parsed {
        let p = payload!(raw; channel_id; guild_id; last_pin_timestamp: Option<DateTime>);
        let channel = match p.guild_id {
            Some(guild_id) => guild!(self, guild_id).get_channel_or_thread(p.channel_id),
            None => self.get_private_channel(p.channel_id),
        };
        let Some(channel) = channel else {
            log::debug!(
                "CHANNEL_PINS_UPDATE referencing an unknown channel ID: {}. Discarding.",
                p.channel_id
            );
            return Ok(());
        };
        if p.guild_id.is_some() {
            self.dispatch::<events::GuildChannelPinsUpdate>((channel, p.last_pin_timestamp));
        } else {
            self.dispatch::<events::PrivateChannelPinsUpdate>((channel, p.last_pin_timestamp));
        }
        Ok(())
    }

    fn parse_webhooks_update(self: &Arc<Self>, raw: &str) -> Parsed {
        let p = payload!(raw; guild_id; channel_id;);
        let guild = guild!(self, p.guild_id);
        match p.channel_id.and_then(|id| guild.get_channel(id)) {
            Some(channel) => self.dispatch::<events::WebhooksUpdate>(channel),
            None => log::debug!("WEBHOOKS_UPDATE referencing an unknown channel. Discarding."),
        }
        Ok(())
    }

    // Threads.

    fn parse_thread_create(self: &Arc<Self>, raw: &str) -> Parsed {
        let p = payload!(raw; guild_id;; #[serde(default)] newly_created: bool);
        let guild = guild!(self, p.guild_id);
        let (known, data) = Self::add_thread(&guild, ThreadData::from_json(raw)?);
        if known {
            return Ok(());
        }
        let thread = Thread { guild: guild.clone(), data };
        if !p.newly_created {
            self.dispatch::<events::ThreadJoin>(thread);
            return Ok(());
        }
        if let Some(GuildChannelKind::Forum(forum)) = guild.store.read().channels.get(&thread.parent_id) {
            forum.last_message_id.set(Some(thread.id));
        }
        self.dispatch::<events::ThreadCreate>(thread);
        Ok(())
    }

    /// Stores a thread and returns whether it was there before. What only the old snapshot knows is kept.
    fn add_thread(guild: &Guild, mut thread: ThreadData) -> (bool, Arc<ThreadData>) {
        let mut store = guild.store.write();
        let old = store.threads.get(&thread.object.id);
        if let Some(old) = old {
            thread.members = old.members.clone();
            thread.me = thread.me.take().or_else(|| old.me.clone());
        }
        let known = old.is_some();
        let thread = Arc::new(thread);
        store.threads.insert(thread.object.id, thread.clone());
        (known, thread)
    }

    fn parse_thread_update(self: &Arc<Self>, raw: &str) -> Parsed {
        let p = payload!(raw; guild_id;;);
        let guild = guild!(self, p.guild_id);
        let data = ThreadData::from_json(raw)?;
        let before = guild.get_thread(data.object.id);
        if self.dispatcher.is_wanted("raw_thread_update") {
            self.dispatch::<events::RawThreadUpdate>(RawThreadUpdateEvent {
                thread_id: data.object.id,
                thread_type: data.kind,
                guild_id: p.guild_id,
                parent_id: data.parent_id,
                data: Arc::new(serde_json::from_str(raw)?),
                thread: before.clone(),
            });
        }
        let archived = data.archived;
        if archived && before.is_none() {
            return Ok(());
        }
        let (_, data) = Self::add_thread(&guild, data);
        if archived {
            guild.store.write().threads.remove(&data.object.id);
        }
        let after = Thread { guild, data };
        match before {
            Some(before) => self.dispatch::<events::ThreadUpdate>((before, after)),
            None => self.dispatch::<events::ThreadJoin>(after),
        }
        Ok(())
    }

    fn parse_thread_delete(self: &Arc<Self>, raw: &str) -> Parsed {
        let p = payload!(raw; id, guild_id, parent_id;; #[serde(rename = "type")] kind: ChannelType);
        let guild = guild!(self, p.guild_id);
        let data = guild.store.write().threads.remove(&p.id);
        let thread = data.map(|data| Thread { guild, data });
        self.dispatch::<events::RawThreadDelete>(RawThreadDeleteEvent {
            thread_id: p.id,
            thread_type: p.kind,
            guild_id: p.guild_id,
            parent_id: p.parent_id,
            thread: thread.clone(),
        });
        if let Some(thread) = thread {
            self.dispatch::<events::ThreadDelete>(thread);
        }
        Ok(())
    }

    fn parse_thread_list_sync(self: &Arc<Self>, raw: &str) -> Parsed {
        let p = payload!(raw; guild_id;;
            #[serde(default, deserialize_with = "internal::ids")] channel_ids: Box<[u64]>,
            #[serde(default)] threads: Vec<Box<RawValue>>,
            #[serde(default, deserialize_with = "internal::lenient")] members: Vec<ThreadMemberData>,
        );
        let guild = guild!(self, p.guild_id);
        let mut gone = {
            let mut store = guild.store.write();
            let synced =
                |thread: &ThreadData| p.channel_ids.is_empty() || p.channel_ids.contains(&thread.parent_id);
            store.threads.extract_if(|_, thread| synced(thread)).collect::<internal::IdMap<_>>()
        };
        let mut new = Vec::new();
        for raw in p.threads {
            let mut thread = match ThreadData::from_json(raw.get()) {
                Ok(thread) => thread,
                Err(error) => {
                    log::warn!("Skipping a malformed thread in guild {}: {error}", p.guild_id);
                    continue;
                }
            };
            let id = thread.object.id;
            // These are the bot's own memberships, whose ID is the thread's.
            if let Some(member) = p.members.iter().find(|member| member.id == Some(id)) {
                thread.me = Some(member.clone());
            }
            let old = gone.remove(&id);
            if let Some(old) = &old {
                thread.members = old.members.clone();
            }
            let thread = Arc::new(thread);
            guild.store.write().threads.insert(id, thread.clone());
            if old.is_none() {
                new.push(thread);
            }
        }
        for data in new {
            self.dispatch::<events::ThreadJoin>(Thread { guild: guild.clone(), data });
        }
        for data in gone.into_values() {
            self.dispatch::<events::ThreadRemove>(Thread { guild: guild.clone(), data });
        }
        Ok(())
    }

    fn set_thread_me(guild: &Guild, thread_id: u64, me: Option<ThreadMemberData>) -> Option<Thread> {
        let data = {
            let mut store = guild.store.write();
            let thread = store.threads.get_mut(&thread_id)?;
            Arc::make_mut(thread).me = me;
            thread.clone()
        };
        Some(Thread { guild: guild.clone(), data })
    }

    fn parse_thread_member_update(self: &Arc<Self>, raw: &str) -> Parsed {
        let p = payload!(raw; guild_id, id;;);
        let guild = guild!(self, p.guild_id);
        if Self::set_thread_me(&guild, p.id, Some(serde_json::from_str(raw)?)).is_none() {
            log::debug!("THREAD_MEMBER_UPDATE referencing an unknown thread ID: {}. Discarding.", p.id);
        }
        Ok(())
    }

    fn parse_thread_members_update(self: &Arc<Self>, raw: &str) -> Parsed {
        let p = payload!(raw; guild_id, id;;
            #[serde(default)] member_count: u32,
            #[serde(default, deserialize_with = "internal::lenient")] added_members: Vec<ThreadMemberData>,
            #[serde(default, deserialize_with = "internal::ids")] removed_member_ids: Box<[u64]>,
        );
        let guild = guild!(self, p.guild_id);
        let Some(thread) = guild.get_thread(p.id) else {
            log::debug!("THREAD_MEMBERS_UPDATE referencing an unknown thread ID: {}. Discarding.", p.id);
            return Ok(());
        };
        let raw_event = if p.removed_member_ids.is_empty() {
            None
        } else {
            Some(RawThreadMembersUpdate {
                thread_id: p.id,
                guild_id: p.guild_id,
                member_count: p.member_count,
                data: Arc::new(serde_json::from_str(raw)?),
            })
        };
        let self_id = self.self_id();
        for member in p.added_members {
            let Some(user_id) = member.user_id else { continue };
            if Some(user_id) == self_id {
                if let Some(thread) = Self::set_thread_me(&guild, p.id, Some(member)) {
                    self.dispatch::<events::ThreadJoin>(thread);
                }
            } else {
                thread.data.members.write().insert(user_id, member.clone());
                self.dispatch::<events::ThreadMemberJoin>(ThreadMember::new(&thread, &member));
            }
        }
        for &user_id in &p.removed_member_ids {
            if Some(user_id) == self_id {
                self.dispatch::<events::ThreadRemove>(thread.clone());
                continue;
            }
            let member = thread.data.members.write().remove(&user_id);
            if let Some(event) = &raw_event {
                self.dispatch::<events::RawThreadMemberRemove>(event.clone());
            }
            if let Some(member) = member {
                self.dispatch::<events::ThreadMemberRemove>(ThreadMember::new(&thread, &member));
            }
        }
        Ok(())
    }

    // Guilds.

    /// Swaps the data of a cached guild. Returns the snapshots before and after.
    fn change_guild(
        self: &Arc<Self>,
        id: u64,
        change: impl FnOnce(&mut GuildData),
    ) -> Option<(Guild, Guild)> {
        let mut guilds = self.cache.guilds.write();
        let cached = guilds.get_mut(&id)?;
        let before = self.guild(cached);
        change(Arc::make_mut(&mut cached.data));
        let after = self.guild(cached);
        Some((before, after))
    }

    fn parse_guild_update(self: &Arc<Self>, raw: &str) -> Parsed {
        let data: GuildData = serde_json::from_str(raw)?;
        let id = data.id;
        match self.change_guild(id, |guild| *guild = data) {
            Some(change) => self.dispatch::<events::GuildUpdate>(change),
            None => log::debug!("GUILD_UPDATE referencing an unknown guild ID: {id}. Discarding."),
        }
        Ok(())
    }

    fn parse_guild_delete(self: &Arc<Self>, raw: &str) -> Parsed {
        let p = payload!(raw; id;; #[serde(default)] unavailable: bool);
        if p.unavailable {
            // The bot is still in the guild, which is having an outage.
            match self.change_guild(p.id, |guild| guild.unavailable = true) {
                Some((_, guild)) => self.dispatch::<events::GuildUnavailable>(guild),
                None => log::debug!("GUILD_DELETE referencing an unknown guild ID: {}. Discarding.", p.id),
            }
            return Ok(());
        }
        let guild = guild!(self, p.id);
        self.remove_messages(|message| message.guild_id == Some(p.id));
        self.cache.guilds.write().remove(&p.id);
        self.dispatch::<events::GuildRemove>(guild);
        Ok(())
    }

    fn parse_guild_ban(self: &Arc<Self>, raw: &str, banned: bool) -> Parsed {
        let p = payload!(raw; guild_id;; user: UserData);
        let guild = guild!(self, p.guild_id);
        let member = guild.get_member(p.user.id);
        let user = User::new(self, self.store_user(p.user));
        if banned {
            let user = member.map_or(MemberOrUser::User(user), MemberOrUser::Member);
            self.dispatch::<events::MemberBan>((guild, user));
        } else {
            self.dispatch::<events::MemberUnban>((guild, user));
        }
        Ok(())
    }

    fn parse_guild_role(self: &Arc<Self>, raw: &str, created: bool) -> Parsed {
        let p = payload!(raw; guild_id;; role: RoleData);
        let guild = guild!(self, p.guild_id);
        let role = Arc::new(p.role);
        let before = {
            let mut store = guild.store.write();
            if created || store.roles.contains_key(&role.id) {
                store.roles.insert(role.id, role.clone())
            } else {
                None
            }
        };
        if created {
            self.dispatch::<events::GuildRoleCreate>(guild.role(&role));
        } else if let Some(before) = before {
            self.dispatch::<events::GuildRoleUpdate>((guild.role(&before), guild.role(&role)));
        }
        Ok(())
    }

    fn parse_guild_role_delete(self: &Arc<Self>, raw: &str) -> Parsed {
        let p = payload!(raw; guild_id, role_id;;);
        let guild = guild!(self, p.guild_id);
        let role = guild.store.write().roles.remove(&p.role_id);
        if let Some(role) = role {
            self.dispatch::<events::GuildRoleDelete>(guild.role(&role));
        }
        Ok(())
    }

    fn parse_guild_emojis_update(self: &Arc<Self>, raw: &str) -> Parsed {
        let p = payload!(raw; guild_id;;
            #[serde(deserialize_with = "internal::lenient")] emojis: Vec<EmojiData>);
        let guild = guild!(self, p.guild_id);
        let before = guild.emojis();
        guild.store.write().emojis = p
            .emojis
            .into_iter()
            .map(|mut emoji| {
                emoji.guild_id = p.guild_id;
                (emoji.id, Arc::new(emoji))
            })
            .collect();
        let after = guild.emojis();
        self.dispatch::<events::GuildEmojisUpdate>((guild, before, after));
        Ok(())
    }

    fn parse_guild_stickers_update(self: &Arc<Self>, raw: &str) -> Parsed {
        let p = payload!(raw; guild_id;;
            #[serde(deserialize_with = "internal::lenient")] stickers: Vec<GuildStickerData>);
        let guild = guild!(self, p.guild_id);
        let before = guild.stickers();
        guild.store.write().stickers = p.stickers.into_iter().map(|s| (s.id, Arc::new(s))).collect();
        let after = guild.stickers();
        self.dispatch::<events::GuildStickersUpdate>((guild, before, after));
        Ok(())
    }

    fn parse_integration_delete(self: &Arc<Self>, raw: &str) -> Parsed {
        let event: RawIntegrationDeleteEvent = serde_json::from_str(raw)?;
        let _ = guild!(self, event.guild_id);
        self.dispatch::<events::RawIntegrationDelete>(event);
        Ok(())
    }

    fn parse_app_command_permissions_update(self: &Arc<Self>, raw: &str) -> Parsed {
        let p = payload!(raw; id, application_id, guild_id;;
            #[serde(default, deserialize_with = "internal::lenient")]
            permissions: Vec<PermissionPayload>);
        let guild = self.get_guild(p.guild_id).unwrap_or_else(|| Guild::uncached(self, p.guild_id));
        self.dispatch::<events::RawAppCommandPermissionsUpdate>(RawAppCommandPermissionsUpdateEvent {
            target_id: p.id,
            application_id: p.application_id,
            permissions: AppCommandPermissions::list(&guild, p.permissions),
            guild,
        });
        Ok(())
    }

    // Stages, scheduled events and sounds.

    fn parse_stage_instance_create(self: &Arc<Self>, raw: &str) -> Parsed {
        let guild = guild!(self, payload!(raw; guild_id;;).guild_id);
        let data: Arc<StageInstanceData> = Arc::new(serde_json::from_str(raw)?);
        guild.store.write().stage_instances.insert(data.id, data.clone());
        self.dispatch::<events::StageInstanceCreate>(StageInstance::new(&guild, data));
        Ok(())
    }

    fn parse_stage_instance_update(self: &Arc<Self>, raw: &str) -> Parsed {
        let guild = guild!(self, payload!(raw; guild_id;;).guild_id);
        let data: Arc<StageInstanceData> = Arc::new(serde_json::from_str(raw)?);
        let before =
            guild.store.write().stage_instances.get_mut(&data.id).map(|s| std::mem::replace(s, data.clone()));
        match before {
            Some(before) => self.dispatch::<events::StageInstanceUpdate>((
                StageInstance::new(&guild, before),
                StageInstance::new(&guild, data),
            )),
            None => log::debug!("STAGE_INSTANCE_UPDATE referencing an unknown stage. Discarding."),
        }
        Ok(())
    }

    fn parse_stage_instance_delete(self: &Arc<Self>, raw: &str) -> Parsed {
        let p = payload!(raw; guild_id, id;;);
        let guild = guild!(self, p.guild_id);
        let data = guild.store.write().stage_instances.remove(&p.id);
        if let Some(data) = data {
            self.dispatch::<events::StageInstanceDelete>(StageInstance::new(&guild, data));
        }
        Ok(())
    }

    fn parse_scheduled_event_create(self: &Arc<Self>, raw: &str) -> Parsed {
        let data: ScheduledEventData = serde_json::from_str(raw)?;
        let guild = guild!(self, data.guild_id);
        let data = data.cached(self);
        guild.store.write().scheduled_events.insert(data.id, data.clone());
        self.dispatch::<events::ScheduledEventCreate>(ScheduledEvent::new(self, data));
        Ok(())
    }

    fn parse_scheduled_event_update(self: &Arc<Self>, raw: &str) -> Parsed {
        let mut data: ScheduledEventData = serde_json::from_str(raw)?;
        let guild = guild!(self, data.guild_id);
        let change = {
            let mut store = guild.store.write();
            store.scheduled_events.get_mut(&data.id).map(|slot| {
                // Updates come without the creator.
                data.creator = data.creator.take().or_else(|| slot.creator.clone());
                let data = Arc::new(data);
                (std::mem::replace(slot, data.clone()), data)
            })
        };
        match change {
            Some((before, after)) => self.dispatch::<events::ScheduledEventUpdate>((
                ScheduledEvent::new(self, before),
                ScheduledEvent::new(self, after),
            )),
            None => log::debug!("SCHEDULED_EVENT_UPDATE referencing an unknown event. Discarding."),
        }
        Ok(())
    }

    fn parse_scheduled_event_delete(self: &Arc<Self>, raw: &str) -> Parsed {
        let data: ScheduledEventData = serde_json::from_str(raw)?;
        let guild = guild!(self, data.guild_id);
        let cached = guild.store.write().scheduled_events.remove(&data.id);
        let data = cached.unwrap_or_else(|| Arc::new(data));
        self.dispatch::<events::ScheduledEventDelete>(ScheduledEvent::new(self, data));
        Ok(())
    }

    fn parse_scheduled_event_user(self: &Arc<Self>, raw: &str, added: bool) -> Parsed {
        let p = payload!(raw; guild_id, guild_scheduled_event_id, user_id;;);
        let guild = guild!(self, p.guild_id);
        let Some(event) = guild.get_scheduled_event(p.guild_scheduled_event_id) else {
            log::debug!("A scheduled event user event is about an unknown event. Discarding.");
            return Ok(());
        };
        // Without the members intent, the user table is empty but the member may be cached.
        let user = self.get_user(p.user_id).or_else(|| Some(guild.get_member(p.user_id)?.to_user()));
        match user {
            Some(user) if added => self.dispatch::<events::ScheduledEventUserAdd>((event, user)),
            Some(user) => self.dispatch::<events::ScheduledEventUserRemove>((event, user)),
            None => log::debug!("A scheduled event user event is about an unknown user. Discarding."),
        }
        Ok(())
    }

    fn parse_soundboard_sound_create(self: &Arc<Self>, raw: &str) -> Parsed {
        let guild = guild!(self, payload!(raw; guild_id;;).guild_id);
        let data: Arc<SoundboardSoundData> = Arc::new(serde_json::from_str(raw)?);
        guild.store.write().soundboard_sounds.insert(data.id, data.clone());
        self.dispatch::<events::SoundboardSoundCreate>(SoundboardSound::new(&guild, data));
        Ok(())
    }

    fn update_soundboard_sound(self: &Arc<Self>, guild: &Guild, mut data: SoundboardSoundData) {
        let change = guild.store.write().soundboard_sounds.get_mut(&data.id).map(|slot| {
            // The uploader never changes, and is not always part of the update.
            data.user = data.user.take().or_else(|| slot.user.clone());
            data.user_id = data.user_id.or(slot.user_id);
            let data = Arc::new(data);
            (std::mem::replace(slot, data.clone()), data)
        });
        match change {
            Some((before, data)) => self.dispatch::<events::SoundboardSoundUpdate>((
                SoundboardSound::new(guild, before),
                SoundboardSound::new(guild, data),
            )),
            None => log::warn!("GUILD_SOUNDBOARD_SOUND_UPDATE referencing an unknown sound. Discarding."),
        }
    }

    fn parse_soundboard_sound_update(self: &Arc<Self>, raw: &str) -> Parsed {
        let guild = guild!(self, payload!(raw; guild_id;;).guild_id);
        self.update_soundboard_sound(&guild, serde_json::from_str(raw)?);
        Ok(())
    }

    fn parse_soundboard_sounds_update(self: &Arc<Self>, raw: &str) -> Parsed {
        let p = payload!(raw; guild_id;;
            #[serde(default, deserialize_with = "internal::lenient")]
            soundboard_sounds: Vec<SoundboardSoundData>);
        let guild = guild!(self, p.guild_id);
        for sound in p.soundboard_sounds {
            self.update_soundboard_sound(&guild, sound);
        }
        Ok(())
    }

    fn parse_soundboard_sound_delete(self: &Arc<Self>, raw: &str) -> Parsed {
        let p = payload!(raw; guild_id, sound_id;;);
        let guild = guild!(self, p.guild_id);
        let data = guild.store.write().soundboard_sounds.remove(&p.sound_id);
        match data {
            Some(data) => {
                self.dispatch::<events::SoundboardSoundDelete>(SoundboardSound::new(&guild, data));
            }
            None => log::warn!("GUILD_SOUNDBOARD_SOUND_DELETE referencing an unknown sound. Discarding."),
        }
        Ok(())
    }

    // Voice.

    fn parse_voice_state_update(self: &Arc<Self>, raw: &str) -> Parsed {
        let p = payload!(raw;; guild_id;
            #[serde(default, deserialize_with = "internal::lenient_opt")] member: Option<MemberPayload>);
        let Some(guild_id) = p.guild_id else { return Ok(()) };
        let guild = guild!(self, guild_id);
        let after: Arc<VoiceStateData> = Arc::new(serde_json::from_str(raw)?);
        let user_id = after.user_id;
        let before = {
            let mut store = guild.store.write();
            if after.channel_id.is_some() {
                store.voice_states.insert(user_id, after.clone())
            } else {
                store.voice_states.remove(&user_id)
            }
        };
        #[cfg(feature = "voice")]
        if Some(user_id) == self.self_id() {
            let state = VoiceState::new(&guild, after.clone());
            self.update_voice_client(guild_id, crate::voice_client::Update::State(state));
        }
        let before = before.unwrap_or_else(|| {
            let mut data = (*after).clone();
            data.channel_id = None;
            Arc::new(data)
        });
        let member = guild.get_member(user_id).or_else(|| {
            let mut payload = p.member?;
            let user = self.store_user(payload.user.take()?);
            Some(guild.member_from_payload(payload, &user))
        });
        let Some(member) = member else {
            log::debug!("VOICE_STATE_UPDATE referencing an unknown member ID: {user_id}. Discarding.");
            return Ok(());
        };
        let flags = self.options.read().member_cache_flags();
        if flags.voice {
            let mut store = guild.store.write();
            if after.channel_id.is_some() {
                store.members.entry(user_id).or_insert_with(|| member.data.clone());
            } else if !flags.joined && Some(user_id) != self.self_id() {
                store.members.remove(&user_id);
            }
        }
        self.dispatch::<events::VoiceStateUpdate>((
            member,
            VoiceState::new(&guild, before),
            VoiceState::new(&guild, after),
        ));
        Ok(())
    }

    fn parse_voice_channel_effect_send(self: &Arc<Self>, raw: &str) -> Parsed {
        let guild = guild!(self, payload!(raw; guild_id;;).guild_id);
        match VoiceChannelEffect::from_event(&guild, raw)? {
            Some(effect) => self.dispatch::<events::VoiceChannelEffect>(effect),
            None => log::debug!("VOICE_CHANNEL_EFFECT_SEND referencing an unknown channel. Discarding."),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use crate::abc::Snowflake;
    use crate::state::{ConnectionState, PrivateChannelData};
    use crate::{Channel, Intents, events};

    #[tokio::test]
    async fn private_channel_events() {
        let state = ConnectionState::new(Intents::all());
        let user = r#"{ "id": "2000", "username": "alice", "discriminator": "0", "avatar": null }"#;
        let group = |name: &str| {
            format!(
                r#"{{ "id": "601", "type": 3, "name": "{name}", "owner_id": "2000", "recipients": [{user}] }}"#
            )
        };
        let Ok(Channel::Group(channel)) = state.channel_from_json(&group("old")) else {
            panic!("not a group")
        };
        state.add_private_channel(PrivateChannelData::Group(channel.data.clone()));

        let client = state.client();
        let wait = Duration::from_secs(5);
        let updated = client.wait_for::<events::PrivateChannelUpdate>().timeout(wait).into_future();
        assert!(state.parse_model_event("CHANNEL_UPDATE", &group("new")).unwrap());
        let (before, after) = updated.await.unwrap();
        assert_eq!((before.name.as_deref(), after.name.as_deref()), (Some("old"), Some("new")));

        let pinned = client.wait_for::<events::PrivateChannelPinsUpdate>().timeout(wait).into_future();
        let pins = r#"{ "channel_id": "601", "last_pin_timestamp": "2024-01-02T03:04:05+00:00" }"#;
        assert!(state.parse_model_event("CHANNEL_PINS_UPDATE", pins).unwrap());
        let (channel, at) = pinned.await.unwrap();
        assert_eq!((channel.id(), at.unwrap().timestamp()), (601, 1_704_164_645));
    }
}
