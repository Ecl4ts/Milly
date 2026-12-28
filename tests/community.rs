//! AutoMod, onboarding, welcome screens, templates, scheduled events, stages, emojis, stickers and sounds.

mod common;

use std::time::Duration;

use discord::prelude::*;
use discord::utils::{snowflake_time, utcnow};
use discord::{
    AutoModPresets, AutoModRule, AutoModRuleAction, AutoModRuleActionType, AutoModRuleEventType,
    AutoModRuleTriggerType, AutoModTrigger, Emoji, EntityType, EventStatus, GuildSticker, Onboarding,
    OnboardingMode, OnboardingPrompt, OnboardingPromptOption, OnboardingPromptType, PrivacyLevel,
    ScheduledEvent, SoundboardSound, StageInstance, StandardSticker, StickerItem, StickerPack, Template,
    WelcomeChannel, WelcomeScreen,
};
use discord_mock::{Reply, data};
use serde_json::{Value, json};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest";

/// `base` with some keys replaced.
fn with(base: &Value, changes: Value) -> Value {
    let mut value = base.clone();
    value.as_object_mut().unwrap().extend(changes.as_object().unwrap().clone());
    value
}

#[test]
fn automod_values_convert_to_json() {
    let check = |action: AutoModRuleAction, json: Value| {
        assert_eq!(action.to_dict(), json);
        assert_eq!(AutoModRuleAction::from_data(&json).to_dict(), json);
    };
    let action = AutoModRuleAction::new;
    check(action(), json!({ "type": 1, "metadata": {} }));
    check(action().custom_message("No"), json!({ "type": 1, "metadata": { "custom_message": "No" } }));
    check(action().channel_id(7u64), json!({ "type": 2, "metadata": { "channel_id": "7" } }));
    let minute = Duration::from_secs(60);
    check(action().duration(minute), json!({ "type": 3, "metadata": { "duration_seconds": 60 } }));
    let block = action().type_(AutoModRuleActionType::BlockMemberInteractions);
    check(block, json!({ "type": 4, "metadata": {} }));

    let check = |trigger: AutoModTrigger, kind: i32, json: Option<Value>| {
        assert_eq!((trigger.type_.value(), trigger.to_metadata_dict()), (kind, json.clone()));
        assert_eq!(AutoModTrigger::from_data(kind, json.as_ref()).to_metadata_dict(), json);
    };
    check(
        AutoModTrigger::new().keyword_filter(["bad*"]).regex_patterns(["b.d"]).allow_list(["badge"]),
        1,
        Some(json!({ "keyword_filter": ["bad*"], "regex_patterns": ["b.d"], "allow_list": ["badge"] })),
    );
    check(AutoModTrigger::new().type_(AutoModRuleTriggerType::Spam), 3, None);
    check(
        AutoModTrigger::new().presets(AutoModPresets::none().slurs(true)),
        4,
        Some(json!({ "presets": [3], "allow_list": [] })),
    );
    check(
        AutoModTrigger::new().mention_limit(5).mention_raid_protection(true),
        5,
        Some(json!({ "mention_total_limit": 5, "mention_raid_protection_enabled": true })),
    );
}

#[tokio::test]
async fn automod_rules() {
    let world = common::world(vec![data::guild()]).await;
    let (guild, mock): (Guild, _) = (world.guild(), &world.mock);
    let json = json!({
        "id": "60", "guild_id": "3000", "name": "Words", "creator_id": "2000", "event_type": 1, "trigger_type": 1,
        "trigger_metadata": { "keyword_filter": ["bad"], "regex_patterns": [], "allow_list": [] },
        "actions": [{ "type": 1, "metadata": {} }], "enabled": true,
        "exempt_roles": ["5000"], "exempt_channels": ["4000", "1"],
    });
    let one = json.clone();
    mock.on("GET", "/guilds/{g}/auto-moderation/rules/{r}", move |_| Reply::json(one.clone()));
    let one = json.clone();
    mock.on("GET", "/guilds/{g}/auto-moderation/rules", move |_| Reply::json(json!([one])));
    let one = json.clone();
    mock.on("POST", "/guilds/{g}/auto-moderation/rules", move |_| Reply::json(one.clone()));
    mock.on("PATCH", "/guilds/{g}/auto-moderation/rules/{r}", move |r| Reply::json(with(&json, r.json())));
    mock.on("DELETE", "/guilds/{g}/auto-moderation/rules/{r}", |_| Reply::empty());

    let rule: AutoModRule = guild.fetch_automod_rule(60).await.unwrap();
    assert_eq!((rule.id(), rule.name.as_str(), rule.enabled, &rule.guild), (60, "Words", true, &guild));
    assert_eq!((rule.creator_id, rule.creator()), (2000, Some(world.member())));
    assert_eq!(
        (rule.event_type, rule.trigger.type_),
        (AutoModRuleEventType::MessageSend, AutoModRuleTriggerType::Keyword)
    );
    assert_eq!(rule.actions()[0].type_, AutoModRuleActionType::BlockMessage);
    assert_eq!((rule.exempt_role_ids.len(), rule.exempt_roles()[0].name.as_str()), (1, "admin"));
    assert_eq!((rule.exempt_channel_ids.len(), rule.exempt_channels().len()), (2, 1));
    assert!(rule.is_exempt(world.channel()) && !rule.is_exempt(world.member()));
    let dict = rule.to_dict();
    assert_eq!(
        (&dict["name"], &dict["trigger_metadata"]["keyword_filter"]),
        (&json!("Words"), &json!(["bad"]))
    );
    assert_eq!(guild.fetch_automod_rules().await.unwrap(), std::slice::from_ref(&rule));

    let trigger = AutoModTrigger::new().mention_limit(3);
    let actions = [AutoModRuleAction::new().channel_id(world.channel())];
    guild
        .create_automod_rule("Mentions", AutoModRuleEventType::MessageSend, trigger, actions)
        .enabled(true)
        .exempt_roles([5000u64])
        .await
        .unwrap();
    assert_eq!(
        mock.requests_to("POST", "/guilds/{g}/auto-moderation/rules")[0].json(),
        json!({
            "name": "Mentions", "event_type": 1, "trigger_type": 5, "enabled": true, "exempt_roles": ["5000"],
            "trigger_metadata": { "mention_total_limit": 3, "mention_raid_protection_enabled": false },
            "actions": [{ "type": 2, "metadata": { "channel_id": "4000" } }],
        })
    );
    let edited = rule.edit().name("New").enabled(false).reason("why").await.unwrap();
    assert_eq!((edited.name.as_str(), edited.enabled), ("New", false));
    let sent = &mock.requests_to("PATCH", "/guilds/{g}/auto-moderation/rules/{r}")[0];
    assert_eq!(
        (sent.json(), sent.header("x-audit-log-reason")),
        (json!({ "name": "New", "enabled": false }), Some("why"))
    );
    rule.delete().await.unwrap();
    assert_eq!(mock.requests_to("DELETE", "/guilds/{g}/auto-moderation/rules/{r}").len(), 1);

    let both = AutoModTrigger::new().mention_limit(3).keyword_filter(["x"]);
    let none: [AutoModRuleAction; 0] = [];
    let error =
        guild.create_automod_rule("x", AutoModRuleEventType::MessageSend, both, none).await.unwrap_err();
    assert!(error.to_string().starts_with("Please pass only one of keyword_filter"), "{error}");
}

#[tokio::test]
async fn onboarding() {
    let world = common::world(vec![data::guild()]).await;
    let (guild, mock) = (world.guild(), &world.mock);
    let option = json!({ "id": "82", "title": "Rust", "description": "Crabs", "channel_ids": ["4000"],
                         "role_ids": ["5000"], "emoji": { "id": null, "name": "🦀", "animated": false } });
    let prompt = json!({ "id": "81", "type": 1, "title": "Language?", "single_select": false, "required": true,
                         "in_onboarding": true, "options": [option] });
    let json = json!({ "guild_id": "3000", "prompts": [prompt], "default_channel_ids": ["4000", "4001"],
                       "enabled": true, "mode": 1 });
    let reply = json.clone();
    mock.on("GET", "/guilds/{g}/onboarding", move |_| Reply::json(reply.clone()));
    mock.on("PUT", "/guilds/{g}/onboarding", move |_| Reply::json(json.clone()));

    let onboarding: Onboarding = guild.onboarding().await.unwrap();
    assert_eq!(
        (&onboarding.guild, onboarding.enabled, onboarding.mode),
        (&guild, true, OnboardingMode::Advanced)
    );
    assert_eq!((onboarding.default_channel_ids.len(), onboarding.default_channels().len()), (2, 2));
    assert_eq!(onboarding.prompts.len(), 1);
    let got: &OnboardingPrompt = onboarding.get_prompt(81).unwrap();
    assert_eq!((got.id, got.title.as_str(), got.type_), (81, "Language?", OnboardingPromptType::Dropdown));
    assert!(!got.single_select && got.required && got.in_onboarding && onboarding.get_prompt(1).is_none());
    assert_eq!((got.guild().unwrap(), got.options.len()), (guild.clone(), 1));
    let chosen: &OnboardingPromptOption = got.get_option(82).unwrap();
    assert_eq!(
        (chosen.id(), chosen.title.as_str(), chosen.description.as_deref()),
        (82, "Rust", Some("Crabs"))
    );
    assert_eq!(
        (chosen.emoji.as_ref().unwrap().name.as_str(), chosen.guild().unwrap()),
        ("🦀", guild.clone())
    );
    assert_eq!((chosen.channel_ids.len(), chosen.channels().unwrap()[0].id()), (1, 4000));
    assert_eq!((chosen.role_ids.len(), chosen.roles().unwrap()[0].id), (1, 5000));

    let fresh = OnboardingPromptOption::new("Go")
        .description("Gophers")
        .emoji("🐹")
        .channel_ids([world.channel()])
        .role_ids([5000u64]);
    let expected = json!({ "title": "Go", "description": "Gophers", "emoji_name": "🐹", "channel_ids": ["4000"],
                           "role_ids": ["5000"] });
    assert_eq!(fresh.to_dict(), expected);
    assert!(fresh.guild().is_err(), "an option made by the bot has no guild");
    let question = OnboardingPrompt::new(OnboardingPromptType::MultipleChoice, "Which?", [fresh])
        .single_select(false)
        .required(false)
        .in_onboarding(false);
    let expected = json!({ "id": "0", "type": 0, "title": "Which?", "single_select": false, "required": false,
                           "in_onboarding": false, "options": [expected] });
    assert_eq!(question.to_dict(0), expected);
    assert_eq!(OnboardingPrompt::from_dict(&prompt, &guild).unwrap().title, "Language?");
    assert_eq!(OnboardingPromptOption::from_dict(&option, &guild).unwrap().title, "Rust");

    guild
        .edit_onboarding()
        .prompts([question])
        .default_channels([4000u64])
        .enabled(false)
        .mode(OnboardingMode::Default)
        .await
        .unwrap();
    let mut sent = mock.requests_to("PUT", "/guilds/{g}/onboarding")[0].json();
    sent["prompts"][0]["id"] = json!("0");
    let want = json!({ "prompts": [expected], "default_channel_ids": ["4000"], "enabled": false, "mode": 0 });
    assert_eq!(sent, want);
}

#[tokio::test]
async fn welcome_screens() {
    let mut guild = data::guild();
    guild["features"] = json!(["WELCOME_SCREEN_ENABLED"]);
    let world = common::world(vec![guild]).await;
    let (guild, mock) = (world.guild(), &world.mock);
    let json = json!({ "description": "Hi", "welcome_channels": [
        { "channel_id": "4000", "description": "Talk", "emoji_id": null, "emoji_name": "👋" }] });
    let reply = json.clone();
    mock.on("GET", "/guilds/{g}/welcome-screen", move |_| Reply::json(reply.clone()));
    mock.on("PATCH", "/guilds/{g}/welcome-screen", move |_| Reply::json(json.clone()));
    let screen: WelcomeScreen = guild.welcome_screen().await.unwrap();
    assert_eq!((screen.description.as_deref(), screen.enabled()), (Some("Hi"), true));
    let channel: &WelcomeChannel = &screen.welcome_channels[0];
    assert_eq!((channel.channel.id(), channel.description.as_str()), (4000, "Talk"));
    assert_eq!(channel.emoji.as_ref().unwrap().name, "👋");
    let rules = WelcomeChannel::new(world.channel(), "Rules").emoji("📜");
    let dict = json!({ "channel_id": "4000", "description": "Rules", "emoji_id": null, "emoji_name": "📜" });
    assert_eq!(rules.to_dict(), dict);
    screen.edit().description("New").welcome_channels([rules]).reason("why").await.unwrap();
    guild.edit_welcome_screen().enabled(false).await.unwrap();
    let sent = mock.requests_to("PATCH", "/guilds/{g}/welcome-screen");
    assert_eq!(sent[0].json(), json!({ "description": "New", "welcome_channels": [dict] }));
    assert_eq!(sent[1].json(), json!({ "enabled": false }));
}

#[tokio::test]
async fn templates() {
    let world = common::world(vec![data::guild()]).await;
    let (guild, mock) = (world.guild(), &world.mock);
    let json = json!({
        "code": "abc", "name": "Base", "description": "A start", "usage_count": 4, "is_dirty": true,
        "creator": data::user(data::USER_ID, "alice"), "creator_id": "2000", "source_guild_id": "3000",
        "created_at": "2024-01-02T03:04:05+00:00", "updated_at": "2024-02-02T03:04:05+00:00",
        "serialized_source_guild": { "name": "Mock Guild" },
    });
    let reply = move |_: &discord_mock::Request| Reply::json(json.clone());
    mock.on("GET", "/guilds/templates/{code}", reply.clone());
    mock.on("GET", "/guilds/{g}/templates", |_| Reply::json(json!([])));
    mock.on("POST", "/guilds/{g}/templates", reply.clone());
    mock.on("PUT", "/guilds/{g}/templates/{code}", reply.clone());
    mock.on("PATCH", "/guilds/{g}/templates/{code}", reply.clone());
    mock.on("DELETE", "/guilds/{g}/templates/{code}", |_| Reply::empty());
    let new_guild = |_: &discord_mock::Request| Reply::json(with(&data::guild(), json!({ "id": "3100" })));
    mock.on("POST", "/guilds/templates/{code}", new_guild);
    mock.on("POST", "/guilds", new_guild);

    let template: Template = world.bot.fetch_template("https://discord.new/abc").await.unwrap();
    assert_eq!((template.code.as_str(), template.name.as_str(), template.uses), ("abc", "Base", 4));
    assert_eq!((template.description.as_deref(), template.is_dirty), (Some("A start"), Some(true)));
    assert_eq!((template.creator.as_ref().unwrap().id, &template.source_guild), (2000, &guild));
    assert_eq!(template.created_at.unwrap().to_rfc3339(), "2024-01-02T03:04:05+00:00");
    assert!(template.updated_at > template.created_at);
    assert_eq!(template.url(), "https://discord.new/abc");
    assert!(guild.templates().await.unwrap().is_empty());

    guild.create_template("Base").description("A start").await.unwrap();
    let sent = mock.requests_to("POST", "/guilds/{g}/templates")[0].json();
    assert_eq!(sent, json!({ "name": "Base", "description": "A start" }));
    assert_eq!(template.sync().await.unwrap().code, "abc");
    template.edit().name("Other").description(None).await.unwrap();
    let sent = mock.requests_to("PATCH", "/guilds/{g}/templates/{code}")[0].json();
    assert_eq!(sent, json!({ "name": "Other", "description": null }));
    template.delete().await.unwrap();

    #[allow(deprecated)]
    let copy = template.create_guild("Copy").icon(PNG).await.unwrap();
    assert_eq!(copy.id, 3100);
    let sent = &mock.requests_to("POST", "/guilds/templates/{code}");
    let sent = sent.iter().find(|r| r.path == "/guilds/templates/abc").unwrap().json();
    assert_eq!(sent["name"], "Copy");
    assert!(sent["icon"].as_str().unwrap().starts_with("data:image/png;base64,"));
    let client: &Client = &world.bot;
    #[allow(deprecated)]
    let created = client.create_guild("Fresh").await.unwrap();
    assert_eq!(created.id, 3100);
    assert_eq!(mock.requests_to("POST", "/guilds")[0].json(), json!({ "name": "Fresh" }));
}

#[tokio::test]
async fn scheduled_events() {
    let world = common::world(vec![data::guild()]).await;
    let (guild, mock) = (world.guild(), &world.mock);
    let json = json!({
        "id": "90", "guild_id": "3000", "channel_id": null, "creator_id": "2000", "name": "Picnic",
        "creator": data::user(data::USER_ID, "alice"), "description": "Food", "image": "cover",
        "scheduled_start_time": "2030-01-01T10:00:00+00:00", "scheduled_end_time": "2030-01-01T12:00:00+00:00",
        "privacy_level": 2, "status": 1, "entity_type": 3, "entity_id": "7",
        "entity_metadata": { "location": "Park" }, "user_count": 2,
    });
    let (path, one) = ("/guilds/{g}/scheduled-events", "/guilds/{g}/scheduled-events/{e}");
    let reply = json.clone();
    mock.on("GET", one, move |_| Reply::json(reply.clone()));
    let reply = json.clone();
    mock.on("GET", path, move |_| Reply::json(json!([reply])));
    let reply = json.clone();
    mock.on("POST", path, move |_| Reply::json(reply.clone()));
    mock.on("PATCH", one, move |r| Reply::json(with(&json, r.json())));
    mock.on("DELETE", one, |_| Reply::empty());
    mock.on("GET", "/guilds/{g}/scheduled-events/{e}/users", |_| {
        let entry = |id, name| json!({ "guild_scheduled_event_id": "90", "user": data::user(id, name) });
        Reply::json(json!([entry(1, "one"), entry(2, "two")]))
    });

    let event: ScheduledEvent = guild.fetch_scheduled_event(90).with_counts(true).await.unwrap();
    assert!(mock.requests_to("GET", one)[0].query.contains("with_user_count=1"));
    assert_eq!((event.id, event.name.as_str(), event.description.as_deref()), (90, "Picnic", Some("Food")));
    assert_eq!((event.entity_type, event.privacy_level), (EntityType::External, PrivacyLevel::GuildOnly));
    assert_eq!((event.creator_id, event.entity_id, event.user_count), (Some(2000), Some(7), 2));
    assert_eq!((event.status, event.location.as_deref()), (EventStatus::Scheduled, Some("Park")));
    assert_eq!(event.start_time.to_rfc3339(), "2030-01-01T10:00:00+00:00");
    assert_eq!(event.end_time.unwrap().to_rfc3339(), "2030-01-01T12:00:00+00:00");
    assert_eq!(guild.fetch_scheduled_events().await.unwrap(), std::slice::from_ref(&event));
    let users = event.users().await.unwrap();
    assert_eq!(users.iter().map(|u| u.name.as_str()).collect::<Vec<_>>(), ["one", "two"]);

    guild
        .create_scheduled_event("Picnic", event.start_time)
        .location("Park")
        .end_time(event.end_time.unwrap())
        .privacy_level(PrivacyLevel::GuildOnly)
        .await
        .unwrap();
    let sent = mock.requests_to("POST", path)[0].json();
    assert_eq!((&sent["entity_type"], &sent["entity_metadata"]), (&json!(3), &json!({ "location": "Park" })));
    assert_eq!((&sent["name"], &sent["privacy_level"]), (&json!("Picnic"), &json!(2)));

    let started = event.start().await.unwrap();
    assert_eq!(started.status, EventStatus::Active);
    assert_eq!(started.end().reason("over").await.unwrap().status, EventStatus::Completed);
    assert_eq!(event.cancel().await.unwrap().status, EventStatus::Cancelled);
    let statuses: Vec<_> =
        mock.requests_to("PATCH", one).iter().map(|r| r.json()["status"].clone()).collect();
    assert_eq!(statuses, [2, 3, 4]);
    event.delete().await.unwrap();
    assert_eq!(mock.requests_to("DELETE", one).len(), 1);
}

#[tokio::test]
async fn stage_instance_properties() {
    let mut guild = data::guild();
    guild["channels"].as_array_mut().unwrap().push(data::channel(4021, "stage", 13));
    guild["stage_instances"] = json!([{ "id": "70", "guild_id": "3000", "channel_id": "4021", "topic": "Talk",
        "privacy_level": 2, "discoverable_disabled": true, "guild_scheduled_event_id": "90" }]);
    guild["guild_scheduled_events"] = json!([{ "id": "90", "guild_id": "3000", "channel_id": "4021",
        "name": "Talk", "scheduled_start_time": "2030-01-01T10:00:00+00:00", "scheduled_end_time": null,
        "privacy_level": 2, "status": 2, "entity_type": 1, "entity_id": "70", "entity_metadata": null }]);
    let world = common::world(vec![guild]).await;
    world.mock.on("DELETE", "/stage-instances/{c}", |_| Reply::empty());
    let instance: StageInstance = world.guild().stage_instances().remove(0);
    assert_eq!((instance.id, instance.topic.as_str(), instance.discoverable_disabled), (70, "Talk", true));
    assert_eq!((instance.privacy_level, instance.scheduled_event_id), (PrivacyLevel::GuildOnly, Some(90)));
    assert_eq!(instance.scheduled_event().unwrap().name, "Talk");
    instance.delete().reason("over").await.unwrap();
    assert_eq!(world.mock.requests_to("DELETE", "/stage-instances/{c}")[0].path, "/stage-instances/4021");
}

#[tokio::test]
async fn emojis() {
    let emoji = |id: &str, name: &str, roles: Value| {
        json!({ "id": id, "name": name, "roles": roles, "require_colons": true, "managed": false,
                "animated": false, "available": true, "user": data::user(data::USER_ID, "alice") })
    };
    let mut guild = data::guild();
    guild["emojis"] = json!([emoji("61", "crab", json!([])), emoji("62", "vip", json!(["5000"]))]);
    let world = common::world(vec![guild]).await;
    let (guild, mock) = (world.guild(), &world.mock);
    let crab: Emoji = guild.get_emoji(61).unwrap();
    assert!(crab.available && crab.require_colons && !crab.managed && !crab.animated && crab.is_usable());
    assert_eq!((crab.guild_id, crab.is_application_owned(), crab.roles().len()), (3000, false, 0));
    let vip: Emoji = guild.get_emoji(62).unwrap();
    assert_eq!(vip.roles()[0].name, "admin");
    assert!(vip.is_usable(), "the bot has the role");

    let (path, one) = ("/guilds/{g}/emojis", "/guilds/{g}/emojis/{e}");
    mock.on("GET", one, move |_| Reply::json(emoji("63", "new", json!([]))));
    mock.on("GET", path, move |_| Reply::json(json!([emoji("63", "new", json!([]))])));
    mock.on("POST", path, move |r| Reply::json(emoji("64", r.json()["name"].as_str().unwrap(), json!([]))));
    mock.on("PATCH", one, move |r| Reply::json(emoji("61", r.json()["name"].as_str().unwrap(), json!([]))));
    mock.on("DELETE", one, |_| Reply::empty());
    assert_eq!(guild.fetch_emoji(63).await.unwrap().name, "new");
    assert_eq!(guild.fetch_emojis().await.unwrap()[0].id, 63);
    let made = guild.create_custom_emoji("ferris", PNG).roles([5000u64]).reason("why").await.unwrap();
    assert_eq!(made.name, "ferris");
    let sent = mock.requests_to("POST", path)[0].json();
    assert_eq!((&sent["name"], &sent["roles"]), (&json!("ferris"), &json!(["5000"])));
    assert!(sent["image"].as_str().unwrap().starts_with("data:image/png;base64,"));
    assert_eq!(crab.edit().name("lobster").await.unwrap().name, "lobster");
    crab.delete().await.unwrap();
    guild.delete_emoji(&vip).reason("why").await.unwrap();
    let deleted: Vec<_> = mock.requests_to("DELETE", one).into_iter().map(|r| r.path).collect();
    assert_eq!(deleted, ["/guilds/3000/emojis/61", "/guilds/3000/emojis/62"]);
}

#[tokio::test]
async fn stickers() {
    let sticker = json!({ "id": "71", "name": "Wave", "description": "Hello", "tags": "wave", "type": 2,
                          "format_type": 1, "available": true, "guild_id": "3000" });
    let standard = json!({ "id": "72", "name": "Cat", "description": "Meow", "tags": "cat, meow", "type": 1,
                           "format_type": 3, "pack_id": "8", "sort_value": 5 });
    let mut guild = data::guild();
    guild["stickers"] = json!([sticker]);
    let world = common::world(vec![guild]).await;
    let (guild, mock) = (world.guild(), &world.mock);
    let (path, one) = ("/guilds/{g}/stickers", "/guilds/{g}/stickers/{s}");
    let reply = sticker.clone();
    mock.on("GET", one, move |_| Reply::json(reply.clone()));
    let reply = sticker.clone();
    mock.on("GET", path, move |_| Reply::json(json!([reply])));
    let reply = sticker.clone();
    mock.on("POST", path, move |_| Reply::json(reply.clone()));
    let reply = sticker.clone();
    mock.on("PATCH", one, move |r| Reply::json(with(&reply, r.json())));
    mock.on("DELETE", one, |_| Reply::empty());
    let reply = standard.clone();
    mock.on("GET", "/stickers/{s}", move |_| Reply::json(reply.clone()));
    mock.on("GET", "/sticker-packs/{p}", move |_| {
        Reply::json(json!({ "id": "8", "stickers": [standard], "name": "Cats", "sku_id": "2",
            "cover_sticker_id": "72", "description": "Meow", "banner_asset_id": "5" }))
    });

    let wave: GuildSticker = guild.stickers().remove(0);
    assert_eq!(
        (wave.name.as_str(), wave.description.as_str(), wave.emoji.as_str()),
        ("Wave", "Hello", "wave")
    );
    assert_eq!((wave.available, wave.guild_id), (true, 3000));
    assert_eq!(wave.url(), "https://cdn.discordapp.com/stickers/71.png");
    assert_eq!(wave.created_at(), snowflake_time(71));
    assert_eq!(guild.fetch_sticker(71).await.unwrap(), wave);
    assert_eq!(guild.fetch_stickers().await.unwrap(), std::slice::from_ref(&wave));
    guild.create_sticker("Wave", "👋", File::from_bytes(PNG, "wave.png")).description("Hello").await.unwrap();
    let parts = mock.requests_to("POST", path)[0].parts();
    assert!(parts.iter().any(|part| part.name == "name" && &part.data[..] == b"Wave"));
    assert_eq!(wave.edit().name("Hey").await.unwrap().name, "Hey");
    wave.delete().await.unwrap();
    guild.delete_sticker(71u64).reason("why").await.unwrap();
    assert_eq!(mock.requests_to("DELETE", one).len(), 2);

    let pack: StickerPack = world.bot.fetch_premium_sticker_pack(8).await.unwrap();
    assert_eq!((pack.cover_sticker_id, pack.stickers.len()), (Some(72), 1));
    let cat: &StandardSticker = pack.cover_sticker().unwrap();
    assert_eq!((cat.id(), cat.pack_id, cat.sort_value), (72, 8, 5));
    assert_eq!((cat.name.as_str(), cat.description.as_str()), ("Cat", "Meow"));
    assert_eq!(
        (cat.tags.as_slice(), cat.format),
        (&["cat".into(), "meow".into()][..], discord::StickerFormatType::Lottie)
    );
    assert_eq!(cat.pack().await.unwrap().name, "Cats");
}

#[tokio::test]
async fn sticker_items_in_messages() {
    let mut world = common::world(vec![data::guild()]).await;
    let mut message = data::message(50, "");
    message["sticker_items"] = json!([{ "id": "71", "name": "Wave", "format_type": 4 }]);
    let message = world.event::<events::Message>("MESSAGE_CREATE", message).await;
    let item: &StickerItem = &message.stickers()[0];
    assert_eq!((item.id(), item.name.as_str()), (71, "Wave"));
    assert_eq!(item.format, discord::StickerFormatType::Gif);
    assert_eq!(item.url(), "https://media.discordapp.net/stickers/71.gif");
    world.mock.on("GET", "/stickers/{s}", |_| {
        Reply::json(json!({ "id": "71", "name": "Wave", "description": null, "tags": "wave", "type": 2,
                            "format_type": 4, "available": true, "guild_id": "3000" }))
    });
    assert_eq!(item.fetch().await.unwrap().name, "Wave");
}

#[tokio::test]
async fn soundboard_sounds() {
    let sound = json!({ "sound_id": "1106714396018884649", "name": "honk", "volume": 0.5, "emoji_id": null,
                        "emoji_name": "🦆", "available": true, "guild_id": "3000", "user": data::user(2000, "alice") });
    let mut guild = data::guild();
    guild["soundboard_sounds"] = json!([sound]);
    let world = common::world(vec![guild]).await;
    let (guild, mock) = (world.guild(), &world.mock);
    let (path, one) = ("/guilds/{g}/soundboard-sounds", "/guilds/{g}/soundboard-sounds/{s}");
    let reply = sound.clone();
    mock.on("GET", one, move |_| Reply::json(reply.clone()));
    let reply = sound.clone();
    mock.on("GET", path, move |_| Reply::json(json!({ "items": [reply] })));
    mock.on("POST", path, move |_| Reply::json(sound.clone()));
    mock.on("DELETE", one, |_| Reply::empty());
    let honk: SoundboardSound = guild.get_soundboard_sound(1106714396018884649).unwrap();
    assert_eq!((honk.name.as_str(), honk.volume, honk.available), ("honk", 0.5, true));
    assert_eq!(honk.created_at(), snowflake_time(1106714396018884649));
    assert!(honk.created_at() < utcnow());
    assert_eq!(guild.fetch_soundboard_sound(honk.id()).await.unwrap(), honk);
    assert_eq!(guild.fetch_soundboard_sounds().await.unwrap(), std::slice::from_ref(&honk));
    guild.create_soundboard_sound("honk", b"OggSdata".to_vec()).volume(0.5).emoji("🦆").await.unwrap();
    let sent = mock.requests_to("POST", path)[0].json();
    assert_eq!(
        (&sent["name"], &sent["volume"], &sent["emoji_name"]),
        (&json!("honk"), &json!(0.5), &json!("🦆"))
    );
    assert!(sent["sound"].as_str().unwrap().starts_with("data:audio/ogg;base64,"));
    honk.delete().reason("why").await.unwrap();
    assert_eq!(mock.requests_to("DELETE", one).len(), 1);
}
