//! Audit logs: every kind of target, extra and change.

mod common;

use common::World;
use discord::prelude::*;
use discord::{
    Asset, AuditLogAction, AuditLogActionCategory, AuditLogChanges, AuditLogDiff, AuditLogEntry,
    AuditLogExtra, AuditLogFlags, AuditLogOverwriteTarget, AuditLogTarget, AuditLogType,
    AutoModRuleEventType, AutoModRuleTriggerType, Colour, ContentFilter, EntityType, EventStatus,
    ExpireBehaviour, IntegrationAccount, Locale, MFALevel, NotificationLevel, OnboardingMode, OrObject,
    PartialIntegration, PrivacyLevel, StickerFormatType, VerificationLevel, VideoQualityMode,
};
use discord_mock::{Reply, data};
use serde_json::{Value, json};

/// The entries of a page that Discord answers with.
async fn page(world: &World, page: Value) -> Vec<AuditLogEntry> {
    world.mock.on("GET", "/guilds/{id}/audit-logs", move |_| Reply::json(page.clone()));
    world.guild().audit_logs().limit(None).await.unwrap()
}

/// One entry with the given changes, each `(key, old, new)`.
async fn changed(world: &World, action: AuditLogAction, changes: Value) -> AuditLogChanges {
    let changes: Vec<_> = changes
        .as_array()
        .unwrap()
        .iter()
        .map(|change| json!({ "key": change[0], "old_value": change[1], "new_value": change[2] }))
        .collect();
    let entry = json!({ "id": "1", "action_type": action.value(), "target_id": "77", "user_id": "2000",
                        "changes": changes });
    let entry = page(world, json!({ "audit_log_entries": [entry] })).await.remove(0);
    entry.changes().clone()
}

fn id<T: Snowflake>(object: Option<OrObject<T>>) -> Option<u64> {
    object.map(|object| object.id())
}

#[tokio::test]
async fn guild_changes() {
    let mut guild = data::guild();
    guild["channels"].as_array_mut().unwrap().push(data::channel(4100, "logs", 0));
    let world = common::world(vec![guild]).await;
    let changes = changed(
        &world,
        AuditLogAction::GuildUpdate,
        json!([
            ["name", "Old", "New"],
            ["icon_hash", "aa", "bb"],
            ["splash_hash", null, "cc"],
            ["discovery_splash_hash", null, "dd"],
            ["banner_hash", null, "ee"],
            ["owner_id", "2000", "2999"],
            ["afk_channel_id", "4001", null],
            ["system_channel_id", "4000", "4100"],
            ["rules_channel_id", null, "4100"],
            ["public_updates_channel_id", null, "4999"],
            ["widget_channel_id", null, "4000"],
            ["afk_timeout", 300, 900],
            ["mfa_level", 0, 1],
            ["widget_enabled", false, true],
            ["verification_level", 1, 4],
            ["default_message_notifications", 0, 1],
            ["explicit_content_filter", 0, 2],
            ["vanity_url_code", "a", "b"],
            ["preferred_locale", "en-US", "de"],
            ["prune_delete_days", null, 7],
            ["premium_progress_bar_enabled", false, true],
            ["system_channel_flags", 0, 1],
            ["guild_id", "3000", "3000"],
            ["something_new", 1, { "a": 2 }],
        ]),
    )
    .await;
    let (before, after): (&AuditLogDiff, &AuditLogDiff) = (&changes.before, &changes.after);

    assert_eq!((before.name(), after.name()), (Some("Old"), Some("New")));
    let url = |asset: Option<Asset>| asset.unwrap().url().to_owned();
    assert!(url(before.icon()).contains("/icons/3000/aa."));
    assert!(url(after.icon()).contains("/icons/3000/bb."));
    assert!(before.splash().is_none());
    assert!(url(after.splash()).contains("/splashes/3000/cc."));
    assert!(url(after.discovery_splash()).contains("/discovery-splashes/3000/dd."));
    assert!(url(after.banner()).contains("/banners/3000/ee."));
    assert_eq!(before.owner().unwrap().id, 2000);
    assert!(after.owner().is_none());
    assert_eq!((id(before.afk_channel()), id(after.afk_channel())), (Some(4001), None));
    assert!(matches!(before.system_channel(), Some(OrObject::Model(channel)) if channel.id() == 4000));
    assert_eq!(id(after.system_channel()), Some(4100));
    assert_eq!(id(after.rules_channel()), Some(4100));
    assert!(matches!(after.public_updates_channel(), Some(OrObject::Object { id: 4999, .. })));
    assert_eq!(id(after.widget_channel()), Some(4000));
    assert_eq!((before.afk_timeout(), after.afk_timeout()), (Some(300), Some(900)));
    assert_eq!(after.mfa_level(), Some(MFALevel::Require2fa));
    assert_eq!((before.widget_enabled(), after.widget_enabled()), (Some(false), Some(true)));
    assert_eq!(after.verification_level(), Some(VerificationLevel::Highest));
    assert_eq!(after.default_notifications(), Some(NotificationLevel::OnlyMentions));
    assert_eq!(after.explicit_content_filter(), Some(ContentFilter::AllMembers));
    assert_eq!(after.vanity_url_code(), Some("b"));
    assert_eq!(after.preferred_locale(), Some(Locale::German));
    assert_eq!(after.prune_delete_days(), Some(7));
    assert_eq!(after.premium_progress_bar_enabled(), Some(true));
    assert_eq!(after.system_channel_flags().unwrap().value(), 1);
    assert_eq!(after.guild(), Some(world.guild()));

    // Attributes the library does not know stay readable, and missing is not the same as null.
    assert_eq!(after.get("something_new"), Some(&json!({ "a": 2 })));
    assert_eq!((before.get("splash"), before.get("topic")), (Some(&Value::Null), None));
    assert_eq!((after.len(), after.is_empty()), (24, false));
    assert_eq!(after.iter().next(), Some(("name", &json!("New"))));
    assert_eq!(format!("{:?}", AuditLogDiff::clone(before)).get(..13), Some("<AuditLogDiff"));
}

#[tokio::test]
async fn channel_and_thread_changes() {
    let mut guild = data::guild();
    let mut forum = data::channel(4200, "forum", 15);
    forum["available_tags"] = json!([{ "id": "61", "name": "solved", "moderated": false }]);
    guild["channels"].as_array_mut().unwrap().push(forum);
    guild["threads"] = json!([{ "id": "77", "guild_id": "3000", "parent_id": "4200", "owner_id": "2000",
        "name": "post", "type": 11, "member_count": 1, "message_count": 1, "rate_limit_per_user": 0,
        "thread_metadata": { "archived": false, "auto_archive_duration": 60, "locked": false,
                             "archive_timestamp": "2024-01-02T03:04:05+00:00" } }]);
    let world = common::world(vec![guild]).await;

    let AuditLogChanges { before, after, .. } = changed(&world, AuditLogAction::ChannelUpdate, json!([
        ["position", 1, 2],
        ["type", 0, 5],
        ["topic", "old", "new"],
        ["bitrate", 64000, 96000],
        ["permission_overwrites",
            [{ "id": "5000", "type": 0, "allow": "1024", "deny": "0" }],
            [{ "id": "2000", "type": 1, "allow": "0", "deny": "2048" }, { "id": "5999", "type": 0, "allow": "0", "deny": "0" }]],
        ["rate_limit_per_user", 0, 5],
        ["default_thread_rate_limit_per_user", 0, 10],
        ["rtc_region", null, "rotterdam"],
        ["video_quality_mode", 1, 2],
        ["nsfw", false, true],
        ["user_limit", 0, 9],
        ["flags", 0, 16],
        ["default_auto_archive_duration", 60, 1440],
        ["available_tags", [], [{ "id": "62", "name": "bug", "moderated": true, "emoji_name": "🐛" }]],
        ["default_reaction_emoji", null, { "emoji_id": null, "emoji_name": "👍" }],
        ["id", "77", "77"],
        ["allow", "1024", "0"],
        ["deny", "0", "1024"],
    ])).await;
    assert_eq!((before.position(), after.position()), (Some(1), Some(2)));
    assert_eq!(after.type_(), Some(AuditLogType::Channel(discord::ChannelType::News)));
    assert_eq!((before.topic(), after.topic()), (Some("old"), Some("new")));
    assert_eq!(after.bitrate(), Some(96000));
    let overwrites = before.overwrites().unwrap();
    assert!(
        matches!(&overwrites[0].0, AuditLogOverwriteTarget::Role(OrObject::Model(role)) if role.id == 5000)
    );
    assert_eq!(overwrites[0].1.read_messages, Some(true));
    let overwrites = after.overwrites().unwrap();
    assert!(
        matches!(&overwrites[0].0, AuditLogOverwriteTarget::Member(OrObject::Model(user)) if user.id == 2000)
    );
    assert_eq!(overwrites[0].1.send_messages, Some(false));
    assert!(matches!(&overwrites[1].0, AuditLogOverwriteTarget::Role(OrObject::Object { id: 5999, .. })));
    assert_eq!((after.slowmode_delay(), after.default_thread_slowmode_delay()), (Some(5), Some(10)));
    assert_eq!(after.rtc_region(), Some("rotterdam"));
    assert_eq!(after.video_quality_mode(), Some(VideoQualityMode::Full));
    assert_eq!((after.nsfw(), after.user_limit()), (Some(true), Some(9)));
    assert!(matches!(after.flags(), Some(AuditLogFlags::Channel(flags)) if flags.require_tag));
    assert_eq!(after.default_auto_archive_duration(), Some(1440));
    let tags = after.available_tags().unwrap();
    assert_eq!((tags[0].id, tags[0].name.as_str(), tags[0].moderated), (62, "bug", true));
    assert_eq!(after.default_reaction_emoji().unwrap().name, "👍");
    assert_eq!(after.id(), Some(77));
    assert_eq!((before.allow().unwrap().value(), after.deny().unwrap().value()), (1024, 1024));

    let AuditLogChanges { before, after, .. } = changed(
        &world,
        AuditLogAction::ThreadUpdate,
        json!([
            ["archived", false, true],
            ["locked", false, true],
            ["auto_archive_duration", 60, 1440],
            ["invitable", true, false],
            ["applied_tags", [], ["61", "69"]],
        ]),
    )
    .await;
    assert_eq!((before.archived(), after.archived()), (Some(false), Some(true)));
    assert_eq!(
        (after.locked(), after.auto_archive_duration(), after.invitable()),
        (Some(true), Some(1440), Some(false))
    );
    let tags = after.applied_tags().unwrap();
    assert!(matches!(&tags[0], OrObject::Model(tag) if tag.name == "solved"));
    assert!(matches!(&tags[1], OrObject::Object { id: 69, .. }));
}

#[tokio::test]
async fn member_and_role_changes() {
    let world = common::world(vec![data::guild()]).await;
    let AuditLogChanges { before, after, .. } = changed(
        &world,
        AuditLogAction::MemberRoleUpdate,
        json!([
            ["$add", null, [{ "id": "5000", "name": "Mods" }]],
            ["$remove", null, [{ "id": "5001", "name": "Gone" }]],
        ]),
    )
    .await;
    assert!(matches!(&after.roles().unwrap()[..], [OrObject::Model(role)] if role.id == 5000));
    assert!(matches!(&before.roles().unwrap()[..],
                     [OrObject::Object { id: 5001, name: Some(name) }] if name == "Gone"));

    let AuditLogChanges { before, after, .. } = changed(
        &world,
        AuditLogAction::MemberUpdate,
        json!([
            ["nick", null, "al"],
            ["deaf", false, true],
            ["mute", true, false],
            ["communication_disabled_until", null, "2024-01-02T03:04:05+00:00"],
        ]),
    )
    .await;
    assert_eq!((before.nick(), after.nick()), (None, Some("al")));
    assert_eq!((after.deaf(), before.mute(), after.mute()), (Some(true), Some(true), Some(false)));
    assert_eq!(after.timed_out_until().unwrap().to_rfc3339(), "2024-01-02T03:04:05+00:00");

    let AuditLogChanges { before, after, .. } = changed(
        &world,
        AuditLogAction::RoleUpdate,
        json!([
            ["permissions", "0", "8"],
            ["color", 1, 2],
            ["hoist", false, true],
            ["mentionable", true, false],
            ["unicode_emoji", null, "🦀"],
            ["icon_hash", null, "ff"],
        ]),
    )
    .await;
    assert!(after.permissions().unwrap().administrator);
    assert_eq!((before.colour(), after.color()), (Some(Colour::new(1)), Some(Colour::new(2))));
    assert_eq!(
        (after.hoist(), after.mentionable(), after.unicode_emoji()),
        (Some(true), Some(false), Some("🦀"))
    );
    assert!(after.icon().unwrap().url().contains("/role-icons/77/ff."));

    let AuditLogChanges { before, after, .. } = changed(
        &world,
        AuditLogAction::RoleUpdate,
        json!([
            ["colors", { "primary_color": 1, "secondary_color": null, "tertiary_color": null },
                       { "primary_color": 1, "secondary_color": 2, "tertiary_color": 3 }],
        ]),
    )
    .await;
    assert_eq!((before.colour(), before.secondary_colour()), (Some(Colour::new(1)), None));
    assert_eq!(
        (after.secondary_colour(), after.secondary_color()),
        (Some(Colour::new(2)), Some(Colour::new(2)))
    );
    assert_eq!(
        (after.tertiary_colour(), after.tertiary_color()),
        (Some(Colour::new(3)), Some(Colour::new(3)))
    );
}

#[tokio::test]
async fn other_changes() {
    let world = common::world(vec![data::guild()]).await;
    let after = |action, changes: Value| {
        let world = &world;
        async move { changed(world, action, changes).await.after }
    };

    let diff = after(
        AuditLogAction::IntegrationUpdate,
        json!([
            ["type", null, "twitch"],
            ["enable_emoticons", false, true],
            ["expire_behavior", 0, 1],
            ["expire_grace_period", 1, 3],
        ]),
    )
    .await;
    assert_eq!(diff.type_(), Some(AuditLogType::Integration("twitch".into())));
    assert_eq!(diff.enable_emoticons(), Some(true));
    assert_eq!(diff.expire_behaviour(), Some(ExpireBehaviour::Kick));
    assert_eq!((diff.expire_behavior(), diff.expire_grace_period()), (Some(ExpireBehaviour::Kick), Some(3)));

    let diff = after(
        AuditLogAction::StickerCreate,
        json!([
            ["type", null, 2],
            ["format_type", null, 4],
            ["tags", null, "🦀"],
            ["description", null, "crab"],
            ["available", null, true],
        ]),
    )
    .await;
    assert_eq!(diff.type_(), Some(AuditLogType::Sticker(discord::StickerType::Guild)));
    assert_eq!((diff.format_type(), diff.available()), (Some(StickerFormatType::Gif), Some(true)));
    assert_eq!((diff.emoji().unwrap().name.as_str(), diff.description()), ("🦀", Some("crab")));

    let diff = after(
        AuditLogAction::WebhookCreate,
        json!([["type", null, 1], ["avatar_hash", null, "ab"], ["channel_id", null, "4000"],]),
    )
    .await;
    assert_eq!(diff.type_(), Some(AuditLogType::Webhook(discord::WebhookType::Incoming)));
    assert!(diff.avatar().unwrap().url().contains("/avatars/77/ab."));
    assert_eq!(id(diff.channel()), Some(4000));

    let diff = after(
        AuditLogAction::ScheduledEventCreate,
        json!([
            ["status", null, 2],
            ["entity_type", null, 3],
            ["image_hash", null, "cd"],
            ["privacy_level", null, 2],
        ]),
    )
    .await;
    assert_eq!((diff.status(), diff.entity_type()), (Some(EventStatus::Active), Some(EntityType::External)));
    assert!(diff.cover_image().unwrap().url().contains("/guild-events/77/cd."));
    assert_eq!(diff.privacy_level(), Some(PrivacyLevel::GuildOnly));

    let diff = after(
        AuditLogAction::SoundboardSoundCreate,
        json!([["volume", null, 0.5], ["user_id", null, "2000"], ["emoji_name", null, "🔊"],]),
    )
    .await;
    assert_eq!((diff.volume(), diff.user().unwrap().id), (Some(0.5), 2000));
    assert_eq!(diff.emoji().unwrap().name, "🔊");

    let option = json!({ "id": "82", "title": "Rust", "description": "Crabs", "channel_ids": ["4000"],
                         "role_ids": ["5000"], "emoji": { "id": null, "name": "🦀", "animated": false } });
    let prompt = json!({ "id": "81", "type": 1, "title": "Language?", "single_select": false, "required": true,
                         "in_onboarding": true, "options": [option] });
    let diff = after(
        AuditLogAction::OnboardingPromptCreate,
        json!([
            ["type", null, 1],
            ["title", null, "Language?"],
            ["options", null, [option]],
            ["single_select", null, false],
            ["required", null, true],
            ["in_onboarding", null, true],
        ]),
    )
    .await;
    assert_eq!(diff.type_(), Some(AuditLogType::OnboardingPrompt(discord::OnboardingPromptType::Dropdown)));
    assert_eq!((diff.title(), diff.single_select()), (Some("Language?"), Some(false)));
    assert_eq!((diff.required(), diff.in_onboarding()), (Some(true), Some(true)));
    assert_eq!(diff.options().unwrap()[0].title, "Rust");
    let diff = after(
        AuditLogAction::OnboardingUpdate,
        json!([
            ["prompts", [], [prompt]],
            ["default_channel_ids", [], ["4000", "4999"]],
            ["mode", 0, 1],
            ["enabled", false, true],
        ]),
    )
    .await;
    assert_eq!(diff.prompts().unwrap()[0].title, "Language?");
    let channels = diff.default_channels().unwrap();
    assert!(matches!(&channels[..], [OrObject::Model(_), OrObject::Object { id: 4999, .. }]));
    assert_eq!((diff.mode(), diff.enabled()), (Some(OnboardingMode::Advanced), Some(true)));

    // The key of a changed permission is the role, member or channel that it is for.
    let changes = changed(&world, AuditLogAction::AppCommandPermissionUpdate, json!([
        ["5000", null, { "id": "5000", "type": 1, "permission": true }],
        ["2000", { "id": "2000", "type": 2, "permission": true }, { "id": "2000", "type": 2, "permission": false }],
    ])).await;
    let list = |diff: &AuditLogDiff| {
        let list = diff.app_command_permissions().unwrap();
        list.iter().map(|permission| (permission.id, permission.permission)).collect::<Vec<_>>()
    };
    assert_eq!(list(&changes.before), [(2000, true)]);
    assert_eq!(list(&changes.after), [(5000, true), (2000, false)]);
}

#[tokio::test]
async fn automod_changes() {
    let world = common::world(vec![data::guild()]).await;
    let AuditLogChanges { before, after, .. } = changed(
        &world,
        AuditLogAction::AutomodRuleCreate,
        json!([
            ["event_type", null, 1],
            ["trigger_type", null, 1],
            ["trigger_metadata", null, { "keyword_filter": ["bad"] }],
            ["actions", null, [{ "type": 1, "metadata": { "custom_message": "no" } }]],
            ["exempt_roles", null, ["5000"]],
            ["exempt_channels", null, ["4000", "4999"]],
            ["enabled", null, true],
        ]),
    )
    .await;
    assert_eq!((before.trigger_type(), after.trigger_type()), (None, Some(AutoModRuleTriggerType::Keyword)));
    assert_eq!(after.event_type(), Some(AutoModRuleEventType::MessageSend));
    assert_eq!(after.trigger().unwrap().keyword_filter, ["bad"]);
    assert_eq!(after.actions().unwrap()[0].custom_message.as_deref(), Some("no"));
    assert_eq!(
        (after.exempt_roles().unwrap()[0].id(), after.exempt_channels().unwrap()[1].id()),
        (5000, 4999)
    );

    // An update names the words that were added and removed; the rule itself says which trigger it is.
    let rule = json!({ "id": "77", "guild_id": "3000", "name": "Words", "creator_id": "2000", "event_type": 1,
        "trigger_type": 1, "trigger_metadata": { "keyword_filter": ["b"] }, "actions": [], "enabled": true,
        "exempt_roles": [], "exempt_channels": [] });
    let entry = json!({ "id": "1", "action_type": 141, "target_id": "77", "user_id": "2000", "changes": [
        { "key": "$add_keyword_filter", "new_value": ["b"] },
        { "key": "$remove_keyword_filter", "new_value": ["a"] },
    ] });
    let entry = page(&world, json!({ "audit_log_entries": [entry], "auto_moderation_rules": [rule] }))
        .await
        .remove(0);
    let (before, after) = (entry.before().trigger().unwrap(), entry.after().trigger().unwrap());
    assert_eq!(
        (before.type_, &before.keyword_filter[..]),
        (AutoModRuleTriggerType::Keyword, &["a".to_owned()][..])
    );
    assert_eq!(after.keyword_filter, ["b"]);
    assert!(matches!(entry.target(), Some(AuditLogTarget::AutoModRule(rule)) if rule.name == "Words"));
}

#[tokio::test]
async fn targets() {
    let mut guild = data::guild();
    let object = |id: &str| json!({ "id": id });
    guild["emojis"] = json!([{ "id": "71", "name": "crab" }]);
    guild["stickers"] = json!([{ "id": "72", "name": "s", "description": "", "tags": "x", "type": 2, "format_type": 1,
                                 "available": true, "guild_id": "3000" }]);
    guild["stage_instances"] = json!([{ "id": "73", "guild_id": "3000", "channel_id": "4001", "topic": "t",
                                        "privacy_level": 2, "discoverable_disabled": false }]);
    guild["guild_scheduled_events"] = json!([{ "id": "74", "guild_id": "3000", "name": "party", "channel_id": "4001",
        "scheduled_start_time": "2030-01-01T00:00:00+00:00", "privacy_level": 2, "status": 1, "entity_type": 2 }]);
    let world = common::world(vec![guild]).await;
    let entry = |action: AuditLogAction, target: &str| {
        json!({ "id": action.value().to_string(), "action_type": action.value(), "target_id": target, "user_id": "2001",
                "reason": "why" })
    };
    use AuditLogAction as A;
    let mut invite = entry(A::InviteDelete, "0");
    invite["target_id"] = Value::Null;
    invite["changes"] = json!([
        { "key": "code", "old_value": "abc" }, { "key": "channel_id", "old_value": "4000" },
        { "key": "inviter_id", "old_value": "2000" }, { "key": "max_uses", "old_value": 5 },
        { "key": "uses", "old_value": 2 }, { "key": "max_age", "old_value": 60 },
        { "key": "temporary", "old_value": true },
    ]);
    let entries = page(&world, json!({
        "audit_log_entries": [
            entry(A::GuildUpdate, "3000"), entry(A::ChannelUpdate, "4000"), entry(A::MemberUpdate, "2000"),
            entry(A::Ban, "2001"), entry(A::RoleUpdate, "5000"), entry(A::IntegrationUpdate, "75"),
            entry(A::WebhookUpdate, "76"), entry(A::EmojiUpdate, "71"), entry(A::StickerUpdate, "72"),
            entry(A::StageInstanceUpdate, "73"), entry(A::ScheduledEventUpdate, "74"),
            entry(A::ChannelDelete, "4999"), invite,
        ],
        "users": [data::user(2001, "bob")],
        "integrations": [{ "id": "75", "name": "Stream", "type": "twitch", "account": { "id": "x1", "name": "crab" },
                           "application_id": "1234" }],
        "webhooks": [{ "id": "76", "type": 1, "name": "hook", "guild_id": "3000", "channel_id": "4000" }],
        "threads": [object("1")],
    })).await;

    let ids: Vec<_> = entries.iter().map(|entry| entry.target().unwrap().id()).collect();
    let expected = [3000, 4000, 2000, 2001, 5000, 75, 76, 71, 72, 73, 74, 4999].map(Some);
    assert_eq!((&ids[..12], ids[12]), (&expected[..], None));
    let target = |index: usize| entries[index].target().unwrap();
    assert!(matches!(target(0), AuditLogTarget::Guild(guild) if guild == world.guild()));
    assert!(matches!(target(1), AuditLogTarget::Channel(_)));
    assert!(matches!(target(2), AuditLogTarget::User(discord::MemberOrUser::Member(_))));
    assert!(
        matches!(target(3), AuditLogTarget::User(discord::MemberOrUser::User(user)) if user.name == "bob")
    );
    assert!(matches!(target(4), AuditLogTarget::Role(_)));
    let AuditLogTarget::Integration(integration) = target(5) else { panic!("{:?}", target(5)) };
    let integration: PartialIntegration = integration;
    let account: &IntegrationAccount = &integration.account;
    assert_eq!((account.id.as_str(), account.name.as_str()), ("x1", "crab"));
    assert_eq!(
        (integration.id, integration.name.as_str(), integration.type_.as_str()),
        (75, "Stream", "twitch")
    );
    assert_eq!((integration.application_id, integration.guild.id), (Some(1234), 3000));
    assert!(matches!(target(6), AuditLogTarget::Webhook(_)));
    assert!(matches!(target(7), AuditLogTarget::Emoji(emoji) if emoji.name == "crab"));
    assert!(matches!(target(8), AuditLogTarget::Sticker(_)));
    assert!(matches!(target(9), AuditLogTarget::StageInstance(_)));
    assert!(matches!(target(10), AuditLogTarget::ScheduledEvent(_)));
    assert!(matches!(target(11), AuditLogTarget::Object(_)));
    let AuditLogTarget::Invite(invite) = target(12) else { panic!("{:?}", target(12)) };
    assert_eq!((invite.code.as_str(), invite.max_uses, invite.max_age), ("abc", Some(5), Some(60)));
    assert_eq!((invite.uses, invite.temporary), (Some(2), Some(true)));
    assert_eq!(invite.inviter.as_ref().unwrap().id, 2000);
    let old = entries[12].before();
    assert_eq!((old.code(), old.uses(), old.max_uses()), (Some("abc"), Some(2), Some(5)));
    assert_eq!((old.max_age(), old.temporary(), old.inviter().unwrap().id), (Some(60), Some(true), 2000));

    let kick: &AuditLogEntry = &entries[3];
    assert_eq!((kick.user.as_ref().unwrap().id, kick.user_id), (2001, Some(2001)));
    assert_eq!((kick.reason.as_deref(), kick.guild.id, kick.id), (Some("why"), 3000, 22));
    assert_eq!(kick.category(), None);
    assert_eq!(entries[11].category(), Some(AuditLogActionCategory::Delete));
    assert_eq!(kick.created_at(), discord::utils::snowflake_time(22));
}

#[tokio::test]
async fn extras() {
    let world = common::world(vec![data::guild()]).await;
    use AuditLogAction as A;
    let entry = |action: AuditLogAction, options: Value| json!({ "id": "1", "action_type": action.value(), "target_id": "2000", "user_id": "2000", "options": options });
    let entries = page(
        &world,
        json!({ "audit_log_entries": [
        entry(A::MemberPrune, json!({ "delete_member_days": "7", "members_removed": "3" })),
        entry(A::MemberMove, json!({ "channel_id": "4001", "count": "2" })),
        entry(A::MemberDisconnect, json!({ "count": "4" })),
        entry(A::MessageBulkDelete, json!({ "count": "50" })),
        entry(A::MessagePin, json!({ "channel_id": "4000", "message_id": "9" })),
        entry(A::OverwriteCreate, json!({ "type": "0", "id": "5000", "role_name": "Mods" })),
        entry(A::OverwriteUpdate, json!({ "type": "1", "id": "2000" })),
        entry(A::StageInstanceCreate, json!({ "channel_id": "4001" })),
        entry(A::AutomodBlockMessage, json!({ "auto_moderation_rule_name": "Words",
            "auto_moderation_rule_trigger_type": "1", "channel_id": "4000" })),
        entry(A::Kick, json!({ "integration_type": "bot" })),
        entry(A::AppCommandPermissionUpdate, json!({ "application_id": "1234" })),
        entry(A::GuildUpdate, Value::Null),
    ] }),
    )
    .await;
    let extra = |index: usize| entries[index].extra.clone().unwrap();
    assert!(matches!(extra(0), AuditLogExtra::MemberPrune { delete_member_days: 7, members_removed: 3 }));
    assert!(matches!(extra(1), AuditLogExtra::MemberMoveOrMessageDelete { count: 2, .. }));
    assert_eq!((extra(1).channel_id(), extra(1).count()), (Some(4001), Some(2)));
    assert_eq!((extra(2).count(), extra(3).count()), (Some(4), Some(50)));
    assert!(matches!(extra(4), AuditLogExtra::PinAction { message_id: 9, .. }));
    assert!(matches!(extra(5), AuditLogExtra::Role(OrObject::Model(role)) if role.id == 5000));
    assert!(matches!(extra(6), AuditLogExtra::Member(OrObject::Model(member)) if member.id == 2000));
    assert_eq!(extra(7).channel_id(), Some(4001));
    let AuditLogExtra::AutoModAction { automod_rule_name, automod_rule_trigger_type, .. } = extra(8) else {
        panic!("{:?}", extra(8))
    };
    assert_eq!(
        (automod_rule_name.as_str(), automod_rule_trigger_type),
        ("Words", AutoModRuleTriggerType::Keyword)
    );
    assert!(
        matches!(extra(9), AuditLogExtra::MemberKickOrMemberRoleUpdate { integration_type: Some(kind) } if kind == "bot")
    );
    assert_eq!((extra(10).channel_id(), extra(10).count()), (None, None));
    assert!(matches!(extra(10), AuditLogExtra::Integration(OrObject::Object { id: 1234, .. })));
    assert!(entries[11].extra.is_none());
}
