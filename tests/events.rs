//! Gateway events: what handlers receive, and what changes in the cache.

mod common;

use common::{World, world};
use discord::prelude::*;
use discord::{
    AuditLogAction, AuditLogEntry, AutoModAction, AutoModRule, AutoModRuleActionType, AutoModRuleTriggerType,
    BotIntegration, ChannelType, ClientStatus, EntitlementType, EventStatus, ExpireBehaviour, Integration,
    IntegrationAccount, IntegrationApplication, RawAppCommandPermissionsUpdateEvent,
    RawBulkMessageDeleteEvent, RawIntegrationDeleteEvent, RawMemberRemoveEvent, RawMessageDeleteEvent,
    RawMessageUpdateEvent, RawPollVoteActionEvent, RawPresenceUpdateEvent, RawReactionActionEvent,
    RawReactionClearEmojiEvent, RawReactionClearEvent, RawThreadDeleteEvent, RawThreadMembersUpdate,
    RawThreadUpdateEvent, RawTypingEvent, Reaction, ReactionType, ScheduledEvent, SoundboardSound,
    StageChannel, StageInstance, Status, StreamIntegration, SubscriptionStatus,
    VoiceChannelEffectAnimationType,
};
use discord_mock::{
    Reply,
    data::{self, BOT_ID, CHANNEL_ID, GUILD_ID, ROLE_ID, USER_ID, VOICE_ID},
};
use serde_json::{Value, json};

const TIME: &str = "2024-01-02T03:04:05+00:00";

/// Adds keys to a JSON object.
fn with(mut object: Value, extra: Value) -> Value {
    for (key, value) in extra.as_object().unwrap() {
        object[key] = value.clone();
    }
    object
}

/// An event that belongs to the mock guild.
fn in_guild(value: Value) -> Value {
    with(value, json!({ "guild_id": GUILD_ID.to_string() }))
}

/// Waits for the second event while the first type is being waited for as well.
macro_rules! both {
    ($world:ident, $name:literal, $data:expr => $first:ident, $second:ident) => {{
        let first = $world.bot.wait_for::<events::$first>().timeout(std::time::Duration::from_secs(20));
        let first = first.into_future();
        let second = $world.event::<events::$second>($name, $data).await;
        (first.await.expect("the first event was not dispatched"), second)
    }};
}

#[tokio::test]
async fn message_events() {
    let mut world = world(vec![data::guild()]).await;
    for id in 1..=4 {
        world.event::<events::Message>("MESSAGE_CREATE", data::message(id, "hello")).await;
    }

    let edit = json!({ "id": "1", "channel_id": CHANNEL_ID.to_string(), "content": "bye",
        "author": data::user(USER_ID, "alice"), "edited_timestamp": TIME });
    let (raw, (before, after)) =
        both!(world, "MESSAGE_UPDATE", in_guild(edit) => RawMessageEdit, MessageEdit);
    let raw: RawMessageUpdateEvent = raw;
    assert_eq!((raw.message_id, raw.channel_id, raw.guild_id), (1, CHANNEL_ID, Some(GUILD_ID)));
    assert_eq!(raw.data["content"], "bye");
    assert_eq!((&*raw.message.content, &*raw.cached_message.unwrap().content), ("bye", "hello"));
    assert_eq!((&*before.content, &*after.content), ("hello", "bye"));
    assert!(after.edited_at().is_some());
    assert_eq!(world.bot.cached_messages().iter().find(|m| m.id == 1).unwrap().content, "bye");

    let gone = in_guild(json!({ "id": "1", "channel_id": CHANNEL_ID.to_string() }));
    let (raw, message) = both!(world, "MESSAGE_DELETE", gone.clone() => RawMessageDelete, MessageDelete);
    assert_eq!((raw.message_id, raw.cached_message.unwrap().id, message.id), (1, 1, 1));
    assert_eq!((raw.channel_id, raw.guild_id), (CHANNEL_ID, Some(GUILD_ID)));
    let again: RawMessageDeleteEvent = world.event::<events::RawMessageDelete>("MESSAGE_DELETE", gone).await;
    assert!(again.cached_message.is_none());

    let bulk = in_guild(json!({ "ids": ["2", "3", "99"], "channel_id": CHANNEL_ID.to_string() }));
    let (raw, messages) =
        both!(world, "MESSAGE_DELETE_BULK", bulk => RawBulkMessageDelete, BulkMessageDelete);
    let raw: RawBulkMessageDeleteEvent = raw;
    assert_eq!(raw.message_ids, [2, 3, 99].into());
    assert_eq!((raw.channel_id, raw.guild_id), (CHANNEL_ID, Some(GUILD_ID)));
    assert_eq!(raw.cached_messages.len(), 2);
    assert_eq!(messages.iter().map(|m| m.id).collect::<Vec<_>>(), [2, 3]);
    assert_eq!(world.bot.cached_messages().len(), 1);
}

fn reaction(name: &str, extra: Value) -> Value {
    let base = json!({ "message_id": "1", "channel_id": CHANNEL_ID.to_string(),
        "user_id": USER_ID.to_string(), "emoji": { "id": null, "name": name } });
    in_guild(with(base, extra))
}

#[tokio::test]
async fn reaction_events() {
    let mut world = world(vec![data::guild()]).await;
    world.event::<events::Message>("MESSAGE_CREATE", data::message(1, "hello")).await;

    let add = reaction(
        "👍",
        json!({ "member": data::member(USER_ID, "alice", &[]), "message_author_id": USER_ID.to_string(),
            "burst": true, "burst_colors": ["#ff0000"], "type": 1 }),
    );
    let (raw, (added, user)) = both!(world, "MESSAGE_REACTION_ADD", add => RawReactionAdd, ReactionAdd);
    let raw: RawReactionActionEvent = raw;
    assert_eq!((raw.message_id, raw.channel_id, raw.guild_id), (1, CHANNEL_ID, Some(GUILD_ID)));
    assert_eq!(
        (raw.user_id, raw.message_author_id, raw.event_type),
        (USER_ID, Some(USER_ID), "REACTION_ADD")
    );
    assert!(raw.burst && raw.type_ == ReactionType::Burst && raw.emoji.name == "👍");
    assert_eq!((raw.burst_colours[0].value, raw.burst_colors().len()), (0xFF0000, 1));
    let added: Reaction = added;
    assert_eq!((added.burst_count, added.normal_count, added.is_custom_emoji()), (0, 0, false));
    assert_eq!(raw.member.unwrap().id, USER_ID);
    assert_eq!((added.count, added.message.id, user.id), (1, 1, USER_ID));
    world.event::<events::ReactionAdd>("MESSAGE_REACTION_ADD", reaction("👎", json!({}))).await;

    let removed = reaction("👍", json!({}));
    let (raw, (gone, _)) =
        both!(world, "MESSAGE_REACTION_REMOVE", removed => RawReactionRemove, ReactionRemove);
    assert_eq!((raw.event_type, gone.count), ("REACTION_REMOVE", 0));

    let (raw, cleared) = both!(world, "MESSAGE_REACTION_REMOVE_EMOJI", reaction("👎", json!({}))
        => RawReactionClearEmoji, ReactionClearEmoji);
    let raw: RawReactionClearEmojiEvent = raw;
    assert_eq!((raw.message_id, raw.channel_id, raw.guild_id), (1, CHANNEL_ID, Some(GUILD_ID)));
    assert_eq!((&*raw.emoji.name, cleared.emoji.to_string()), ("👎", "👎".to_owned()));

    world.event::<events::ReactionAdd>("MESSAGE_REACTION_ADD", reaction("🎉", json!({}))).await;
    let (raw, (message, reactions)) = both!(world, "MESSAGE_REACTION_REMOVE_ALL", reaction("", json!({}))
        => RawReactionClear, ReactionClear);
    let raw: RawReactionClearEvent = raw;
    assert_eq!((raw.channel_id, raw.guild_id), (CHANNEL_ID, Some(GUILD_ID)));
    assert_eq!((raw.message_id, message.id, reactions.len()), (1, 1, 1));
    assert!(world.bot.cached_messages()[0].reactions().is_empty());
}

#[tokio::test]
async fn poll_votes() {
    let mut world = world(vec![data::guild()]).await;
    let poll = json!({ "question": { "text": "Tea?" }, "allow_multiselect": false, "layout_type": 1,
        "answers": [{ "answer_id": 1, "poll_media": { "text": "Yes" } }], "expiry": null });
    let message = with(data::message(1, ""), json!({ "poll": poll }));
    world.event::<events::Message>("MESSAGE_CREATE", message).await;

    let vote = in_guild(json!({ "message_id": "1", "channel_id": CHANNEL_ID.to_string(),
        "user_id": USER_ID.to_string(), "answer_id": 1 }));
    let (raw, (user, answer)) =
        both!(world, "MESSAGE_POLL_VOTE_ADD", vote.clone() => RawPollVoteAdd, PollVoteAdd);
    let raw: RawPollVoteActionEvent = raw;
    assert_eq!((raw.channel_id, raw.guild_id), (CHANNEL_ID, Some(GUILD_ID)));
    assert_eq!((raw.answer_id, raw.user_id, raw.message_id), (1, USER_ID, 1));
    assert_eq!((user.id, answer.vote_count(), &*answer.media.text), (USER_ID, 1, "Yes"));
    let (_, (_, answer)) =
        both!(world, "MESSAGE_POLL_VOTE_REMOVE", vote => RawPollVoteRemove, PollVoteRemove);
    assert_eq!(answer.vote_count(), 0);
}

#[tokio::test]
async fn member_and_user_events() {
    let mut world = world(vec![data::guild()]).await;
    let bob = in_guild(data::member(2001, "bob", &[]));
    let member = world.event::<events::MemberJoin>("GUILD_MEMBER_ADD", bob.clone()).await;
    assert_eq!((&*member.name, member.guild.member_count()), ("bob", Some(3)));

    let named = with(bob, json!({ "nick": "Bobby", "roles": [ROLE_ID.to_string()] }));
    let (before, after) = world.event::<events::MemberUpdate>("GUILD_MEMBER_UPDATE", named).await;
    assert_eq!((before.nick.as_deref(), after.nick.as_deref()), (None, Some("Bobby")));
    assert_eq!(after.roles().len(), 2);

    // A new name arrives in either event, and replaces the user in every guild.
    let renamed = in_guild(data::member(2001, "robert", &[]));
    let (before, after) = world.event::<events::UserUpdate>("GUILD_MEMBER_UPDATE", renamed).await;
    assert_eq!((&*before.name, &*after.name), ("bob", "robert"));
    assert_eq!(world.guild().get_member(2001).unwrap().name, "robert");

    let online = in_guild(json!({ "user": { "id": "2001" }, "status": "idle", "activities": [],
        "client_status": { "mobile": "idle" } }));
    let (before, after) = world.event::<events::PresenceUpdate>("PRESENCE_UPDATE", online).await;
    assert_eq!((before.status(), after.status()), (Status::Offline, Status::Idle));
    assert!(after.is_on_mobile());

    let left = in_guild(json!({ "user": data::user(2001, "robert") }));
    let (raw, member) = both!(world, "GUILD_MEMBER_REMOVE", left => RawMemberRemove, MemberRemove);
    let raw: RawMemberRemoveEvent = raw;
    assert_eq!((raw.guild_id, raw.user.id, member.id), (GUILD_ID, 2001, 2001));
    assert!(world.guild().get_member(2001).is_none());
    assert_eq!(world.guild().member_count(), Some(2));

    let ban = in_guild(json!({ "user": data::user(USER_ID, "alice") }));
    let (guild, banned) = world.event::<events::MemberBan>("GUILD_BAN_ADD", ban.clone()).await;
    assert!(guild.id == GUILD_ID && matches!(banned, MemberOrUser::Member(_)));
    let (_, unbanned) = world.event::<events::MemberUnban>("GUILD_BAN_REMOVE", ban).await;
    assert_eq!(unbanned.id, USER_ID);

    let me = with(data::bot_user(), json!({ "username": "renamed" }));
    // As in discord.py this has no event of its own, so wait for the one after it.
    world.gateway.event("USER_UPDATE", me).await;
    world.event::<events::Message>("MESSAGE_CREATE", data::message(1, "")).await;
    assert_eq!(world.bot.user().name, "renamed");
}

#[tokio::test]
async fn raw_presences_replace_the_normal_event() {
    let mock = discord_mock::Mock::start().await;
    let bot = commands::Bot::new("!", Intents::all()).enable_raw_presences(true);
    let mut world = common::connect(mock, bot, vec![data::guild()]).await;
    world.bot.wait_until_ready().await;
    let online = in_guild(json!({ "user": { "id": USER_ID.to_string() }, "status": "dnd",
        "activities": [{ "name": "chess", "type": 0 }], "client_status": { "web": "dnd" } }));
    let raw: RawPresenceUpdateEvent =
        world.event::<events::RawPresenceUpdate>("PRESENCE_UPDATE", online).await;
    assert_eq!((raw.user_id, raw.guild_id), (USER_ID, Some(GUILD_ID)));
    assert_eq!(raw.guild, Some(world.guild()));
    let status: &ClientStatus = &raw.client_status;
    assert_eq!((status.status(), status.raw_status()), (Status::Dnd, "dnd"));
    assert_eq!((status.web, status.web_status()), (Some(Status::Dnd), Status::Dnd));
    assert_eq!((status.mobile, status.mobile_status()), (None, Status::Offline));
    assert_eq!(
        (status.desktop, status.desktop_status(), status.is_on_mobile()),
        (None, Status::Offline, false)
    );
    assert_eq!(raw.activities[0].name(), Some("chess"));
}

#[tokio::test]
async fn guild_role_and_emoji_events() {
    let mut world = world(vec![data::guild()]).await;
    let (before, after) = {
        let new = with(data::guild(), json!({ "name": "Renamed" }));
        world.event::<events::GuildUpdate>("GUILD_UPDATE", new).await
    };
    assert_eq!((&*before.name, &*after.name), ("Mock Guild", "Renamed"));
    assert_eq!(after.members().len(), 2, "an update has no members, so the cached ones stay");

    let role = |name: &str| in_guild(json!({ "role": data::role(5001, name, 2, 0) }));
    let created = world.event::<events::GuildRoleCreate>("GUILD_ROLE_CREATE", role("new")).await;
    assert_eq!((&*created.name, world.guild().roles().len()), ("new", 3));
    let (before, after) = world.event::<events::GuildRoleUpdate>("GUILD_ROLE_UPDATE", role("newer")).await;
    assert_eq!((&*before.name, &*after.name), ("new", "newer"));
    let gone = in_guild(json!({ "role_id": "5001" }));
    let deleted = world.event::<events::GuildRoleDelete>("GUILD_ROLE_DELETE", gone).await;
    assert_eq!((&*deleted.name, world.guild().get_role(5001).is_none()), ("newer", true));

    let emoji = json!({ "id": "61", "name": "party", "roles": [], "require_colons": true,
        "managed": false, "animated": false, "available": true });
    let (_, before, after) = world
        .event::<events::GuildEmojisUpdate>("GUILD_EMOJIS_UPDATE", in_guild(json!({ "emojis": [emoji] })))
        .await;
    assert_eq!((before.len(), &*after[0].name, world.guild().emojis().len()), (0, "party", 1));
    let sticker = in_guild(json!({ "id": "71", "name": "wave", "description": "", "tags": "wave", "type": 2,
        "format_type": 1, "available": true }));
    let stickers = in_guild(json!({ "stickers": [sticker] }));
    let (_, before, after) =
        world.event::<events::GuildStickersUpdate>("GUILD_STICKERS_UPDATE", stickers).await;
    assert_eq!((before.len(), &*after[0].name, world.guild().stickers().len()), (0, "wave", 1));

    let outage = json!({ "id": GUILD_ID.to_string(), "unavailable": true });
    let guild = world.event::<events::GuildUnavailable>("GUILD_DELETE", outage).await;
    assert_eq!(guild.id, GUILD_ID);
    let guild = world.event::<events::GuildAvailable>("GUILD_CREATE", data::guild()).await;
    assert_eq!(&*guild.name, "Mock Guild");
    let kicked = json!({ "id": GUILD_ID.to_string() });
    let guild = world.event::<events::GuildRemove>("GUILD_DELETE", kicked).await;
    assert_eq!((guild.id, world.bot.guilds().len()), (GUILD_ID, 0));
    let mut joined = data::guild();
    joined.as_object_mut().unwrap().remove("unavailable");
    let guild = world.event::<events::GuildJoin>("GUILD_CREATE", joined).await;
    assert_eq!((guild.id, world.bot.guilds().len()), (GUILD_ID, 1));
}

#[tokio::test]
async fn channel_and_invite_events() {
    let mut world = world(vec![data::guild()]).await;
    let channel = |name: &str| in_guild(data::channel(4100, name, 0));
    let created = world.event::<events::GuildChannelCreate>("CHANNEL_CREATE", channel("new")).await;
    assert_eq!(created.name, "new");
    let (before, after) = world.event::<events::GuildChannelUpdate>("CHANNEL_UPDATE", channel("newer")).await;
    assert_eq!((&*before.name, &*after.name), ("new", "newer"));

    let pins = in_guild(json!({ "channel_id": "4100", "last_pin_timestamp": TIME }));
    let (channel_, at) = world.event::<events::GuildChannelPinsUpdate>("CHANNEL_PINS_UPDATE", pins).await;
    assert_eq!((channel_.id(), at.unwrap().to_rfc3339()), (4100, TIME.to_owned()));
    let hooks = in_guild(json!({ "channel_id": "4100" }));
    let changed = world.event::<events::WebhooksUpdate>("WEBHOOKS_UPDATE", hooks).await;
    assert_eq!(changed.id, 4100);

    let typing = in_guild(json!({ "channel_id": "4100", "user_id": USER_ID.to_string(),
        "timestamp": 1_700_000_000, "member": data::member(USER_ID, "alice", &[]) }));
    let (raw, (place, user, when)) = both!(world, "TYPING_START", typing => RawTyping, Typing);
    assert_eq!((raw.channel_id, raw.user_id, raw.user.unwrap().id), (4100, USER_ID, USER_ID));
    assert_eq!((place.id(), user.id, when.timestamp()), (4100, USER_ID, 1_700_000_000));

    let invite = in_guild(json!({ "code": "abc", "channel_id": "4100", "created_at": TIME, "max_age": 60,
        "max_uses": 5, "uses": 0, "temporary": false, "inviter": data::user(USER_ID, "alice") }));
    let made = world.event::<events::InviteCreate>("INVITE_CREATE", invite).await;
    assert_eq!((&*made.code, made.max_uses, made.inviter.unwrap().id), ("abc", Some(5), USER_ID));
    let gone = in_guild(json!({ "code": "abc", "channel_id": "4100" }));
    assert_eq!(world.event::<events::InviteDelete>("INVITE_DELETE", gone).await.code, "abc");

    let deleted = world.event::<events::GuildChannelDelete>("CHANNEL_DELETE", channel("newer")).await;
    assert_eq!((deleted.id, world.bot.get_channel(4100).is_none()), (4100, true));
}

fn thread(name: &str) -> Value {
    let metadata = json!({ "archived": false, "auto_archive_duration": 60, "archive_timestamp": TIME,
        "locked": false });
    in_guild(json!({ "id": "4200", "name": name, "type": 11, "parent_id": CHANNEL_ID.to_string(),
        "owner_id": USER_ID.to_string(), "message_count": 0, "member_count": 1, "rate_limit_per_user": 0,
        "thread_metadata": metadata }))
}

#[tokio::test]
async fn thread_events() {
    let mut world = world(vec![data::guild()]).await;
    let created = with(thread("talk"), json!({ "newly_created": true }));
    let made = world.event::<events::ThreadCreate>("THREAD_CREATE", created).await;
    assert_eq!((&*made.name, made.parent().unwrap().id), ("talk", CHANNEL_ID));

    let (raw, (before, after)) =
        both!(world, "THREAD_UPDATE", thread("chat") => RawThreadUpdate, ThreadUpdate);
    let raw: RawThreadUpdateEvent = raw;
    assert_eq!((raw.guild_id, raw.thread_type), (GUILD_ID, ChannelType::PublicThread));
    assert_eq!(raw.thread.unwrap().id, 4200);
    assert_eq!((raw.thread_id, raw.parent_id, &raw.data["name"]), (4200, CHANNEL_ID, &json!("chat")));
    assert_eq!((&*before.name, &*after.name), ("talk", "chat"));

    let joins = in_guild(json!({ "id": "4200", "member_count": 2, "added_members": [
        { "id": "4200", "user_id": USER_ID.to_string(), "join_timestamp": TIME, "flags": 0 }] }));
    let joined = world.event::<events::ThreadMemberJoin>("THREAD_MEMBERS_UPDATE", joins).await;
    assert_eq!((joined.id, joined.thread_id, joined.thread.members().len()), (USER_ID, 4200, 1));
    let leaves = in_guild(json!({ "id": "4200", "member_count": 1,
        "removed_member_ids": [USER_ID.to_string()] }));
    let (raw, left) =
        both!(world, "THREAD_MEMBERS_UPDATE", leaves => RawThreadMemberRemove, ThreadMemberRemove);
    let raw: RawThreadMembersUpdate = raw;
    assert_eq!((raw.guild_id, &raw.data["member_count"]), (GUILD_ID, &json!(1)));
    assert_eq!((raw.thread_id, raw.member_count, left.id), (4200, 1, USER_ID));

    let me_out = in_guild(json!({ "id": "4200", "member_count": 0,
        "removed_member_ids": [BOT_ID.to_string()] }));
    assert_eq!(world.event::<events::ThreadRemove>("THREAD_MEMBERS_UPDATE", me_out).await.id, 4200);
    let other = with(thread("other"), json!({ "id": "4201" }));
    let sync = in_guild(json!({ "channel_ids": [CHANNEL_ID.to_string()], "threads": [thread("chat"), other],
        "members": [{ "id": "4201", "user_id": BOT_ID.to_string(), "join_timestamp": TIME, "flags": 0 }] }));
    let joined = world.event::<events::ThreadJoin>("THREAD_LIST_SYNC", sync).await;
    assert_eq!((joined.id, joined.me().is_some()), (4201, true));
    let sync = in_guild(json!({ "threads": [thread("chat")], "members": [] }));
    assert_eq!(world.event::<events::ThreadRemove>("THREAD_LIST_SYNC", sync).await.id, 4201);

    let gone = in_guild(json!({ "id": "4200", "type": 11, "parent_id": CHANNEL_ID.to_string() }));
    let (raw, deleted) = both!(world, "THREAD_DELETE", gone => RawThreadDelete, ThreadDelete);
    let raw: RawThreadDeleteEvent = raw;
    assert_eq!((raw.guild_id, raw.parent_id), (GUILD_ID, CHANNEL_ID));
    assert_eq!(raw.thread_type, ChannelType::PublicThread);
    assert_eq!((raw.thread_id, raw.thread.unwrap().id, deleted.id), (4200, 4200, 4200));
    assert!(world.guild().get_thread(4200).is_none());
}

#[tokio::test]
async fn moderation_and_integration_events() {
    let mut world = world(vec![data::guild()]).await;
    let entry =
        in_guild(json!({ "id": "81", "user_id": USER_ID.to_string(), "target_id": BOT_ID.to_string(),
        "action_type": 20, "reason": "spam", "changes": [] }));
    let entry: AuditLogEntry =
        world.event::<events::AuditLogEntryCreate>("GUILD_AUDIT_LOG_ENTRY_CREATE", entry).await;
    assert_eq!((entry.action, entry.reason.as_deref()), (AuditLogAction::Kick, Some("spam")));
    assert_eq!(entry.user.as_ref().unwrap().id, USER_ID);

    let rule = in_guild(json!({ "id": "82", "name": "words", "creator_id": USER_ID.to_string(),
        "event_type": 1, "trigger_type": 1, "trigger_metadata": { "keyword_filter": ["bad"] }, "enabled": true,
        "actions": [{ "type": 1, "metadata": {} }], "exempt_roles": [], "exempt_channels": [] }));
    let made: AutoModRule =
        world.event::<events::AutomodRuleCreate>("AUTO_MODERATION_RULE_CREATE", rule.clone()).await;
    assert_eq!((&*made.name, &made.trigger.keyword_filter[..]), ("words", &["bad".to_owned()][..]));
    let changed = world.event::<events::AutomodRuleUpdate>("AUTO_MODERATION_RULE_UPDATE", rule.clone()).await;
    let deleted = world.event::<events::AutomodRuleDelete>("AUTO_MODERATION_RULE_DELETE", rule).await;
    assert_eq!((changed.id, deleted.id), (82, 82));
    let action = in_guild(json!({ "action": { "type": 1, "metadata": {} }, "rule_id": "82",
        "message_id": "7", "alert_system_message_id": "8", "rule_trigger_type": 1, "user_id": USER_ID.to_string(), "channel_id": CHANNEL_ID.to_string(),
        "content": "bad day", "matched_keyword": "bad", "matched_content": "bad" }));
    let action: AutoModAction =
        world.event::<events::AutomodAction>("AUTO_MODERATION_ACTION_EXECUTION", action).await;
    assert_eq!((action.rule_id, action.user_id, &*action.content), (82, USER_ID, "bad day"));
    assert_eq!(action.rule_trigger_type, AutoModRuleTriggerType::Keyword);
    assert_eq!(action.action.type_, AutoModRuleActionType::BlockMessage);
    assert_eq!((action.message_id, action.alert_system_message_id), (Some(7), Some(8)));
    assert_eq!(
        (action.matched_keyword.as_deref(), action.matched_content.as_deref()),
        (Some("bad"), Some("bad"))
    );
    assert_eq!((action.guild_id, action.guild.id, action.channel_id), (GUILD_ID, GUILD_ID, Some(CHANNEL_ID)));
    assert_eq!((action.channel().unwrap().id(), action.member().unwrap().id), (CHANNEL_ID, USER_ID));
    world.mock.on("GET", "/guilds/{g}/auto-moderation/rules/{r}", |_| {
        Reply::json(json!({ "id": "82", "name": "words", "guild_id": GUILD_ID.to_string(), "event_type": 1,
            "creator_id": USER_ID.to_string(), "trigger_type": 1, "trigger_metadata": {}, "enabled": true,
            "actions": [], "exempt_roles": [], "exempt_channels": [] }))
    });
    assert_eq!(action.fetch_rule().await.unwrap().id, 82);

    let integration = in_guild(json!({ "id": "83", "name": "Helper", "type": "discord", "enabled": true,
        "account": { "id": "9", "name": "Helper" }, "application": { "id": "9", "name": "Helper",
        "icon": null, "description": "" } }));
    let made = world.event::<events::IntegrationCreate>("INTEGRATION_CREATE", integration.clone()).await;
    let changed = world.event::<events::IntegrationUpdate>("INTEGRATION_UPDATE", integration).await;
    assert_eq!((made.id(), changed.id()), (83, 83));
    let Integration::Bot(bot) = made else { panic!("not a bot integration") };
    let bot: BotIntegration = bot;
    assert_eq!((bot.id(), &*bot.name, &*bot.type_, bot.enabled), (83, "Helper", "discord", true));
    assert_eq!((bot.guild.id, bot.user.is_none(), bot.scopes.len()), (GUILD_ID, true, 0));
    let account: &IntegrationAccount = &bot.account;
    assert_eq!((&*account.id, &*account.name), ("9", "Helper"));
    let application: &IntegrationApplication = &bot.application;
    assert_eq!((application.id, &*application.name, &*application.description), (9, "Helper", ""));
    assert!(application.icon.is_none() && application.user.is_none() && application.summary.is_empty());
    let gone = in_guild(json!({ "id": "83", "application_id": "9" }));
    let raw: RawIntegrationDeleteEvent =
        world.event::<events::RawIntegrationDelete>("INTEGRATION_DELETE", gone).await;
    assert_eq!((raw.integration_id, raw.application_id, raw.guild_id), (83, Some(9), GUILD_ID));
    let guild = world
        .event::<events::GuildIntegrationsUpdate>("GUILD_INTEGRATIONS_UPDATE", in_guild(json!({})))
        .await;
    assert_eq!(guild.id, GUILD_ID);

    let permissions = in_guild(json!({ "id": "9", "application_id": "9",
        "permissions": [{ "id": ROLE_ID.to_string(), "type": 1, "permission": true }] }));
    let raw: RawAppCommandPermissionsUpdateEvent = world
        .event::<events::RawAppCommandPermissionsUpdate>(
            "APPLICATION_COMMAND_PERMISSIONS_UPDATE",
            permissions,
        )
        .await;
    assert_eq!((raw.target_id, raw.application_id, raw.permissions.len()), (9, 9, 1));
    assert_eq!(raw.guild.id, GUILD_ID);
}

#[tokio::test]
async fn stream_integrations() {
    let mut world = world(vec![data::guild()]).await;
    let twitch = in_guild(json!({ "id": "84", "name": "stream", "type": "twitch", "enabled": true,
        "account": { "id": "t1", "name": "streamer" }, "user": data::user(USER_ID, "alice"), "syncing": false,
        "role_id": ROLE_ID.to_string(), "enable_emoticons": true, "expire_behavior": 1, "revoked": false,
        "expire_grace_period": 7, "synced_at": TIME, "subscriber_count": 12, "scopes": ["identify"] }));
    let made = world.event::<events::IntegrationCreate>("INTEGRATION_CREATE", twitch).await;
    let Integration::Stream(stream) = made else { panic!("not a stream integration") };
    let mut stream: StreamIntegration = stream;
    assert_eq!((stream.id(), &*stream.name, &*stream.type_, stream.enabled), (84, "stream", "twitch", true));
    assert_eq!((stream.guild.id, &*stream.account.name, stream.scopes.len()), (GUILD_ID, "streamer", 1));
    assert_eq!((stream.user.as_ref().unwrap().id, stream.role().unwrap().id), (USER_ID, ROLE_ID));
    assert_eq!((stream.expire_behaviour, stream.expire_grace_period), (ExpireBehaviour::Kick, 7));
    assert_eq!(stream.expire_behavior(), stream.expire_behaviour);
    assert!(stream.enable_emoticons && !stream.syncing && stream.synced_at.is_some());

    for (method, path) in [("PATCH", ""), ("POST", "/sync"), ("DELETE", "")] {
        world.mock.on(method, &format!("/guilds/{{g}}/integrations/{{i}}{path}"), |_| Reply::empty());
    }
    stream.edit().expire_behaviour(ExpireBehaviour::RemoveRole).expire_grace_period(1).await.unwrap();
    let body = world.mock.expect("PATCH", "/guilds/{g}/integrations/{i}").await.json();
    assert_eq!(body, json!({ "expire_behavior": 0, "expire_grace_period": 1 }));
    let before = stream.synced_at;
    stream.sync().await.unwrap();
    assert!(stream.synced_at > before);
    stream.delete().reason("done").await.unwrap();
    let request = world.mock.expect("DELETE", "/guilds/{g}/integrations/{i}").await;
    assert_eq!(request.header("x-audit-log-reason"), Some("done"));
}

#[tokio::test]
async fn typing_events() {
    let mut world = world(vec![data::guild()]).await;
    let typing = in_guild(json!({ "channel_id": CHANNEL_ID.to_string(), "user_id": USER_ID.to_string(),
        "timestamp": 1_704_164_645, "member": data::member(USER_ID, "alice", &[]) }));
    let (raw, (channel, user, when)) = both!(world, "TYPING_START", typing => RawTyping, Typing);
    let raw: RawTypingEvent = raw;
    assert_eq!((raw.channel_id, raw.user_id, raw.guild_id), (CHANNEL_ID, USER_ID, Some(GUILD_ID)));
    assert_eq!((raw.timestamp.timestamp(), raw.user.unwrap().id), (1_704_164_645, USER_ID));
    assert_eq!((channel.id(), user.id, when.timestamp()), (CHANNEL_ID, USER_ID, 1_704_164_645));
}

#[tokio::test]
async fn stage_scheduled_event_and_voice_events() {
    let mut guild = data::guild();
    guild["channels"].as_array_mut().unwrap().push(data::channel(4300, "stage", 13));
    guild["channels"][2]["topic"] = json!("Talks");
    let mut world = world(vec![guild]).await;
    let guild: Guild = world.guild();
    let stage = |topic: &str| {
        in_guild(json!({ "id": "91", "channel_id": "4300", "topic": topic, "privacy_level": 2 }))
    };
    let made: StageInstance =
        world.event::<events::StageInstanceCreate>("STAGE_INSTANCE_CREATE", stage("news")).await;
    assert_eq!((made.id, &*made.topic, &made.guild), (91, "news", &world.guild()));
    assert_eq!(guild.stage_instances(), [made]);
    assert_eq!(world.guild().get_stage_instance(91).unwrap().topic, "news");
    assert_eq!(world.bot.get_stage_instance(4300).unwrap().topic, "news", "found by the channel's ID");
    assert!(world.bot.get_stage_instance(CHANNEL_ID).is_none());
    let (before, after) =
        world.event::<events::StageInstanceUpdate>("STAGE_INSTANCE_UPDATE", stage("music")).await;
    assert_eq!((&*before.topic, &*after.topic), ("news", "music"));
    // An event about something unknown is dropped: the next one to arrive is the known one.
    let unknown = with(stage("?"), json!({ "id": "90" }));
    world.gateway.event("STAGE_INSTANCE_UPDATE", unknown.clone()).await;
    let (_, after) = world.event::<events::StageInstanceUpdate>("STAGE_INSTANCE_UPDATE", stage("talk")).await;
    assert_eq!(after.id, 91);
    world.gateway.event("STAGE_INSTANCE_DELETE", unknown).await;
    let gone = world.event::<events::StageInstanceDelete>("STAGE_INSTANCE_DELETE", stage("?")).await;
    assert_eq!((gone.id, &*gone.topic), (91, "talk"));
    assert!(world.guild().stage_instances().is_empty());

    let party = |status: u8| {
        in_guild(json!({ "id": "92", "name": "Party", "channel_id": null, "entity_type": 3, "status": status,
            "scheduled_start_time": TIME, "scheduled_end_time": TIME, "privacy_level": 2, "entity_id": null,
            "creator_id": USER_ID.to_string(), "entity_metadata": { "location": "Here" } }))
    };
    let elsewhere = with(party(1), json!({ "guild_id": "1" }));
    world.gateway.event("GUILD_SCHEDULED_EVENT_CREATE", elsewhere).await;
    let made: ScheduledEvent =
        world.event::<events::ScheduledEventCreate>("GUILD_SCHEDULED_EVENT_CREATE", party(1)).await;
    assert_eq!((&*made.name, made.location.as_deref()), ("Party", Some("Here")));
    assert_eq!((made.guild_id, &*made.creator.unwrap().name), (GUILD_ID, "alice"));
    assert_eq!(world.guild().get_scheduled_event(92).unwrap().name, "Party");
    let going = in_guild(json!({ "guild_scheduled_event_id": "92", "user_id": USER_ID.to_string() }));
    for unknown in [json!({ "guild_scheduled_event_id": "90" }), json!({ "user_id": "999" })] {
        world.gateway.event("GUILD_SCHEDULED_EVENT_USER_ADD", with(going.clone(), unknown)).await;
    }
    let (event, user) =
        world.event::<events::ScheduledEventUserAdd>("GUILD_SCHEDULED_EVENT_USER_ADD", going.clone()).await;
    assert_eq!((event.id, user.id), (92, USER_ID));
    world.event::<events::ScheduledEventUserRemove>("GUILD_SCHEDULED_EVENT_USER_REMOVE", going).await;
    world.gateway.event("GUILD_SCHEDULED_EVENT_UPDATE", with(party(3), json!({ "id": "90" }))).await;
    let (before, after) =
        world.event::<events::ScheduledEventUpdate>("GUILD_SCHEDULED_EVENT_UPDATE", party(2)).await;
    assert_eq!((before.status, after.status), (EventStatus::Scheduled, EventStatus::Active));
    let gone = world.event::<events::ScheduledEventDelete>("GUILD_SCHEDULED_EVENT_DELETE", party(4)).await;
    assert_eq!(gone.status, EventStatus::Active, "the cached version is returned");
    assert!(world.guild().scheduled_events().is_empty());
    let unknown = world.event::<events::ScheduledEventDelete>("GUILD_SCHEDULED_EVENT_DELETE", party(4)).await;
    assert_eq!(unknown.status, EventStatus::Canceled);

    for (id, channel_id) in [("93", 4300), ("94", VOICE_ID)] {
        let there = with(
            party(1),
            json!({ "id": id, "channel_id": channel_id.to_string(), "entity_type": 1, "image": "c" }),
        );
        let made = world.event::<events::ScheduledEventCreate>("GUILD_SCHEDULED_EVENT_CREATE", there).await;
        let image = made.cover_image().unwrap();
        assert_eq!(image.url(), format!("https://cdn.discordapp.com/guild-events/{id}/c.png?size=1024"));
    }
    let ids = |events: Vec<ScheduledEvent>| events.iter().map(|event| event.id).collect::<Vec<_>>();
    let stage_channel: StageChannel = match world.bot.get_channel(4300) {
        Some(Channel::Stage(channel)) => channel,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        (stage_channel.topic.as_deref(), ids(stage_channel.scheduled_events())),
        (Some("Talks"), vec![93])
    );
    let voice_channel: VoiceChannel = match world.bot.get_channel(VOICE_ID) {
        Some(Channel::Voice(channel)) => channel,
        other => panic!("{other:?}"),
    };
    assert_eq!(ids(voice_channel.scheduled_events()), [94]);

    let voice = |channel: Option<u64>, mute: bool| {
        in_guild(json!({ "user_id": USER_ID.to_string(), "session_id": "s", "deaf": false, "mute": false,
            "channel_id": channel.map(|id| id.to_string()), "self_deaf": false, "self_mute": mute,
            "self_video": false, "suppress": false, "request_to_speak_timestamp": null,
            "member": data::member(USER_ID, "alice", &[]) }))
    };
    let (member, before, after) =
        world.event::<events::VoiceStateUpdate>("VOICE_STATE_UPDATE", voice(Some(VOICE_ID), false)).await;
    assert_eq!((member.id, before.channel.is_none()), (USER_ID, true));
    assert_eq!(after.channel.unwrap().id(), VOICE_ID);
    let (_, before, after) =
        world.event::<events::VoiceStateUpdate>("VOICE_STATE_UPDATE", voice(Some(VOICE_ID), true)).await;
    assert_eq!((before.self_mute, after.self_mute), (false, true));
    let (_, _, after) =
        world.event::<events::VoiceStateUpdate>("VOICE_STATE_UPDATE", voice(None, false)).await;
    assert!(after.channel.is_none() && world.member().voice().is_none());

    let effect = in_guild(json!({ "channel_id": VOICE_ID.to_string(), "user_id": USER_ID.to_string(),
        "emoji": { "id": null, "name": "🎉" }, "animation_type": 1, "animation_id": 7 }));
    let effect = world.event::<events::VoiceChannelEffect>("VOICE_CHANNEL_EFFECT_SEND", effect).await;
    assert_eq!((effect.channel.id, effect.user.unwrap().id), (VOICE_ID, USER_ID));
    assert_eq!(effect.animation.unwrap().type_, VoiceChannelEffectAnimationType::Basic);
}

#[tokio::test]
async fn soundboard_and_shop_events() {
    let mut world = world(vec![data::guild()]).await;
    let guild: Guild = world.guild();
    let sound = |name: &str| {
        in_guild(json!({ "sound_id": "101", "name": name, "volume": 0.5, "emoji_id": null,
            "emoji_name": null, "available": true }))
    };
    type W = World;
    async fn update(world: &mut W, name: &str, data: Value) -> (String, String) {
        let (before, after) = world.event::<events::SoundboardSoundUpdate>(name, data).await;
        (before.name.clone(), after.name.clone())
    }
    let first = with(sound("quack"), json!({ "user": data::user(7, "bob") }));
    let made: SoundboardSound =
        world.event::<events::SoundboardSoundCreate>("GUILD_SOUNDBOARD_SOUND_CREATE", first).await;
    assert_eq!((made.id, &*made.name, made.volume), (101, "quack", 0.5));
    assert_eq!(made.guild, world.guild());
    let unknown = with(sound("?"), json!({ "sound_id": "100" }));
    world.gateway.event("GUILD_SOUNDBOARD_SOUND_UPDATE", unknown.clone()).await;
    let one = update(&mut world, "GUILD_SOUNDBOARD_SOUND_UPDATE", sound("moo")).await;
    assert_eq!(one, ("quack".to_owned(), "moo".to_owned()));
    assert_eq!(guild.soundboard_sounds()[0].user().unwrap().name, "bob", "the uploader is kept");
    let many = in_guild(json!({ "soundboard_sounds": [unknown.clone(), sound("oink")] }));
    let many = update(&mut world, "GUILD_SOUNDBOARD_SOUNDS_UPDATE", many).await;
    assert_eq!(many, ("moo".to_owned(), "oink".to_owned()));
    world.gateway.event("GUILD_SOUNDBOARD_SOUND_DELETE", unknown).await;
    let gone = in_guild(json!({ "sound_id": "101" }));
    let gone = world.event::<events::SoundboardSoundDelete>("GUILD_SOUNDBOARD_SOUND_DELETE", gone).await;
    assert_eq!((gone.id, guild.soundboard_sounds().len()), (101, 0));

    let entitlement = json!({ "id": "111", "sku_id": "112", "application_id": BOT_ID.to_string(),
        "user_id": USER_ID.to_string(), "type": 8, "deleted": false, "consumed": false });
    let made: discord::Entitlement =
        world.event::<events::EntitlementCreate>("ENTITLEMENT_CREATE", entitlement.clone()).await;
    assert_eq!((made.id, made.type_), (111, EntitlementType::ApplicationSubscription));
    world.event::<events::EntitlementUpdate>("ENTITLEMENT_UPDATE", entitlement.clone()).await;
    world.event::<events::EntitlementDelete>("ENTITLEMENT_DELETE", entitlement).await;

    let subscription = json!({ "id": "113", "user_id": USER_ID.to_string(), "sku_ids": ["112"],
        "entitlement_ids": ["111"], "current_period_start": TIME, "current_period_end": TIME, "status": 0,
        "canceled_at": null });
    let made: discord::Subscription =
        world.event::<events::SubscriptionCreate>("SUBSCRIPTION_CREATE", subscription.clone()).await;
    assert_eq!((made.id, made.status), (113, SubscriptionStatus::Active));
    world.event::<events::SubscriptionUpdate>("SUBSCRIPTION_UPDATE", subscription.clone()).await;
    world.event::<events::SubscriptionDelete>("SUBSCRIPTION_DELETE", subscription).await;
}

/// Broken payloads and events that do not exist must not end the connection or stop later events.
#[tokio::test]
async fn broken_events_are_skipped() {
    let mut world = world(vec![data::guild()]).await;
    for (name, data) in [
        ("SOMETHING_NEW", json!({ "id": 1 })),
        ("MESSAGE_CREATE", json!({ "id": "not a number" })),
        ("GUILD_ROLE_CREATE", json!(null)),
        ("CHANNEL_CREATE", in_guild(data::channel(4500, "odd", 250))),
        ("GUILD_MEMBER_ADD", json!({ "guild_id": "1", "user": data::user(1, "x") })),
        ("PRESENCE_UPDATE", json!([])),
    ] {
        world.gateway.event(name, data).await;
    }
    let message = world.event::<events::Message>("MESSAGE_CREATE", data::message(1, "still here")).await;
    assert_eq!(message.content, "still here");
}
