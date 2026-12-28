//! Guilds, members and roles: their properties, and what their requests send.

mod common;

use std::time::Duration;

use discord::prelude::*;
use discord::{
    BaseSoundboardSound, Collectible, CollectibleType, NameplatePalette, OrObject, PrimaryGuild,
    SoundboardDefaultSound, StickerPack,
};
use discord_mock::{Reply, data};
use serde_json::{Value, json};

const GUILD: &str = "/guilds/{guild}";

fn busy_guild() -> Value {
    let mut guild = data::guild();
    guild["roles"] = json!([
        data::role(data::GUILD_ID, "@everyone", 0, 0x311C00),
        data::role(data::ROLE_ID, "admin", 2, 8),
        data::role(5001, "helper", 1, 0),
    ]);
    guild["roles"][2]["color"] = json!(0xFF0000);
    guild["roles"][2]["colors"]["primary_color"] = json!(0xFF0000);
    guild["members"][1] = data::member(data::USER_ID, "alice", &[5001, data::ROLE_ID]);
    guild["members"][1]["nick"] = json!("Ally");
    guild["channels"] = json!([
        data::channel(4010, "stuff", 4),
        data::channel(data::CHANNEL_ID, "general", 0),
        data::channel(data::VOICE_ID, "voice", 2),
        data::channel(4002, "loose", 0),
    ]);
    guild["channels"][1]["parent_id"] = json!("4010");
    guild["channels"][2]["parent_id"] = json!("4010");
    guild["system_channel_id"] = json!(data::CHANNEL_ID.to_string());
    guild["afk_channel_id"] = json!(data::VOICE_ID.to_string());
    guild["voice_states"] = json!([{
        "user_id": data::USER_ID.to_string(), "channel_id": data::VOICE_ID.to_string(), "session_id": "s",
        "deaf": false, "mute": true, "self_deaf": true, "self_mute": false, "self_video": false, "suppress": false,
    }]);
    guild
}

#[tokio::test]
async fn properties_come_from_the_cache() {
    let world = common::world(vec![busy_guild()]).await;
    let (guild, alice): (Guild, Member) = (world.guild(), world.member());
    assert_eq!(
        guild.roles().iter().map(|r| r.name.clone()).collect::<Vec<_>>(),
        ["@everyone", "helper", "admin"]
    );
    assert_eq!(guild.owner().unwrap(), alice);
    assert_eq!(guild.me().unwrap().id, data::BOT_ID);
    assert_eq!(guild.member_count(), Some(2));
    assert!(guild.chunked());
    assert_eq!(guild.system_channel().unwrap().name, "general");
    assert_eq!(guild.afk_channel().unwrap().name, "voice");
    assert_eq!(guild.get_member_named("Ally").unwrap(), alice);
    assert_eq!(guild.get_member_named("alice").unwrap(), alice);
    assert!(guild.get_member_named("nobody").is_none());
    assert_eq!(
        (guild.text_channels().len(), guild.voice_channels().len(), guild.categories().len()),
        (2, 1, 1)
    );
    assert_eq!((guild.emoji_limit(), guild.sticker_limit(), guild.filesize_limit()), (50, 5, 10_485_760));

    let grouped: Vec<_> = guild
        .by_category()
        .into_iter()
        .map(|(category, channels)| {
            (category.map(|c| c.name.clone()), channels.iter().map(|c| c.name.clone()).collect::<Vec<_>>())
        })
        .collect();
    let stuff = vec!["general".to_owned(), "voice".to_owned()];
    assert_eq!(grouped, [(None, vec!["loose".to_owned()]), (Some("stuff".to_owned()), stuff)]);

    assert_eq!((alice.display_name(), alice.mention()), ("Ally", "<@2000>".to_owned()));
    assert_eq!(alice.top_role().name, "admin");
    // `admin` has no colour, so the next role counts.
    assert_eq!(alice.colour().value, 0xFF0000);
    assert!(alice.guild_permissions().administrator);
    assert!(alice.top_role() > alice.roles()[1]);
    let voice = alice.voice().unwrap();
    assert_eq!(voice.channel.as_ref().unwrap().id, data::VOICE_ID);
    assert!(voice.mute && voice.self_deaf && !voice.deaf);
    assert_eq!(world.bot.get_user(data::USER_ID).unwrap().display_name(), "alice");
}

#[tokio::test]
async fn member_requests() {
    let world = common::world(vec![busy_guild()]).await;
    let alice = world.member();
    let mock = &world.mock;
    mock.on("DELETE", "/guilds/{g}/members/{m}", |_| Reply::empty());
    mock.on("PUT", "/guilds/{g}/bans/{m}", |_| Reply::empty());
    mock.on("DELETE", "/guilds/{g}/bans/{m}", |_| Reply::empty());
    mock.on("PUT", "/guilds/{g}/members/{m}/roles/{r}", |_| Reply::empty());
    mock.on("DELETE", "/guilds/{g}/members/{m}/roles/{r}", |_| Reply::empty());
    mock.on("PATCH", "/guilds/{g}/members/{m}", |request| {
        let mut member = data::member(data::USER_ID, "alice", &[]);
        member["nick"] = request.json()["nick"].clone();
        Reply::json(member)
    });

    alice.kick().reason("spam & eggs").await.unwrap();
    let kick = mock.expect("DELETE", "/guilds/{g}/members/{m}").await;
    assert_eq!(kick.path, "/guilds/3000/members/2000");
    assert_eq!(kick.header("X-Audit-Log-Reason"), Some("spam %26 eggs"));

    alice.ban().delete_message_days(2).await.unwrap();
    let ban = mock.expect("PUT", "/guilds/{g}/bans/{m}").await;
    assert!(ban.query.contains("delete_message_seconds=172800"), "{}", ban.query);
    let error = alice.ban().delete_message_days(1).delete_message_seconds(5).await.unwrap_err();
    assert!(error.to_string().starts_with("Cannot mix"), "{error}");
    alice.unban().await.unwrap();
    mock.expect("DELETE", "/guilds/{g}/bans/{m}").await;

    let edited = alice.edit().nick("Al").mute(true).roles([5001]).voice_channel(None).await.unwrap().unwrap();
    assert_eq!(edited.nick.as_deref(), Some("Al"));
    let edit = mock.expect("PATCH", "/guilds/{g}/members/{m}").await.json();
    assert_eq!(edit, json!({ "nick": "Al", "mute": true, "roles": ["5001"], "channel_id": null }));

    alice.timeout(Duration::from_secs(60)).await.unwrap();
    let timeout = mock.expect("PATCH", "/guilds/{g}/members/{m}").await.json();
    assert!(timeout["communication_disabled_until"].is_string());
    alice.move_to(None).await.unwrap();
    let moved = mock.expect("PATCH", "/guilds/{g}/members/{m}").await.json();
    assert_eq!(moved, json!({ "channel_id": null }));

    alice.add_roles([Object::new(5001), Object::new(5002)]).await.unwrap();
    assert_eq!(mock.requests_to("PUT", "/guilds/{g}/members/{m}/roles/{r}").len(), 2);
    alice.remove_roles([Object::new(5001)]).await.unwrap();
    mock.expect("DELETE", "/guilds/{g}/members/{m}/roles/{r}").await;
}

#[tokio::test]
async fn edit_guild_sends_only_what_was_given() {
    let world = common::world(vec![busy_guild()]).await;
    let (guild, mock) = (world.guild(), &world.mock);
    mock.on("PATCH", GUILD, |_| {
        let mut guild = data::guild();
        guild["name"] = json!("Renamed");
        Reply::json(guild)
    });
    mock.on("PATCH", "/guilds/{g}/widget", |_| Reply::json(json!({})));
    mock.on("PUT", "/guilds/{g}/incident-actions", |_| Reply::json(json!({})));

    let edited = guild
        .edit()
        .name("Renamed")
        .afk_channel(None)
        .invites_disabled(true)
        .widget_enabled(true)
        .dms_disabled_until(None)
        .reason("why")
        .await
        .unwrap();
    assert_eq!(edited.name, "Renamed");
    assert_eq!(mock.expect("PATCH", "/guilds/{g}/widget").await.json(), json!({ "enabled": true }));
    let incidents = mock.expect("PUT", "/guilds/{g}/incident-actions").await;
    assert_eq!(incidents.json(), json!({ "dms_disabled_until": null }));
    let edit = mock.expect("PATCH", GUILD).await;
    assert_eq!(edit.header("X-Audit-Log-Reason"), Some("why"));
    let features = json!(["COMMUNITY", "INVITES_DISABLED"]);
    assert_eq!(edit.json(), json!({ "name": "Renamed", "afk_channel_id": null, "features": features }));

    // The bot does not own the guild, and turning on community needs two channels.
    assert!(guild.edit().owner(5).await.unwrap_err().to_string().contains("you must be the owner"));
    assert!(guild.edit().community(true).await.unwrap_err().to_string().contains("rules_channel"));
}

#[tokio::test]
async fn bans_are_paged() {
    let world = common::world(vec![data::guild()]).await;
    let ban = |id: u64| json!({ "user": data::user(id, "x"), "reason": null });
    world.mock.on("GET", "/guilds/{g}/bans", move |request| {
        let first = if request.query.contains("after=1000") { 1001 } else { 1 };
        let last = if first == 1 { 1000 } else { 1010 };
        Reply::json((first..=last).map(ban).collect())
    });
    let bans: Vec<discord::BanEntry> = world.guild().bans().limit(None).await.unwrap();
    assert_eq!((bans.len(), bans[1009].user.id), (1010, 1010));
    let requests = world.mock.requests_to("GET", "/guilds/{g}/bans");
    assert_eq!(requests.len(), 2);
    assert!(!requests[0].query.contains("after"), "{}", requests[0].query);
    assert!(world.guild().bans().before(1).after(2).await.is_err());
    assert_eq!(world.guild().bans().limit(0).await.unwrap().len(), 0);
}

#[tokio::test]
async fn fetching_members_and_channels() {
    let world = common::world(vec![data::guild()]).await;
    let (guild, mock) = (world.guild(), &world.mock);
    mock.on("GET", "/guilds/{g}/members", |_| {
        Reply::json(json!([data::member(1, "one", &[]), data::member(2, "two", &[])]))
    });
    mock.on("GET", "/guilds/{g}/members/{m}", |_| Reply::error(404, 10007, "Unknown Member"));
    mock.on("GET", "/guilds/{g}/channels", |_| Reply::json(json!([data::channel(1, "stage", 13)])));
    mock.on("GET", "/guilds/{g}/bans/{u}", |_| {
        Reply::json(json!({ "user": data::user(9, "z"), "reason": "bad" }))
    });
    // Each page is reversed, as in discord.py.
    let names: Vec<_> =
        guild.fetch_members().limit(5).await.unwrap().iter().map(|m| m.name.clone()).collect();
    assert_eq!(names, ["two", "one"]);
    assert!(mock.expect("GET", "/guilds/{g}/members").await.query.contains("limit=5"));
    assert!(guild.fetch_member(7).await.unwrap_err().to_string().contains("10007"));
    let channels = guild.fetch_channels().await.unwrap();
    assert_eq!((channels[0].name.as_str(), channels[0].type_()), ("stage", discord::ChannelType::StageVoice));
    let ban = guild.fetch_ban(9).await.unwrap();
    assert_eq!((ban.user.name.as_str(), ban.reason.as_deref()), ("z", Some("bad")));
}

#[tokio::test]
async fn pruning_and_bulk_bans() {
    let world = common::world(vec![data::guild()]).await;
    let (guild, mock) = (world.guild(), &world.mock);
    mock.on("POST", "/guilds/{g}/prune", |_| Reply::json(json!({ "pruned": null })));
    mock.on("GET", "/guilds/{g}/prune", |_| Reply::json(json!({ "pruned": 3 })));
    mock.on("POST", "/guilds/{g}/bulk-ban", |_| {
        Reply::json(json!({ "banned_users": ["1"], "failed_users": ["2"] }))
    });
    assert_eq!(guild.estimate_pruned_members(7).roles([5000]).await.unwrap(), Some(3));
    let estimate = mock.expect("GET", "/guilds/{g}/prune").await;
    assert!(estimate.query.contains("days=7") && estimate.query.contains("include_roles=5000"));
    assert_eq!(guild.prune_members(7).compute_prune_count(false).await.unwrap(), None);
    mock.expect("POST", "/guilds/{g}/prune").await;
    let result: discord::BulkBanResult = guild.bulk_ban([1, 2]).await.unwrap();
    assert_eq!((result.banned[0].id, result.failed[0].id), (1, 2));
    let body = mock.expect("POST", "/guilds/{g}/bulk-ban").await.json();
    assert_eq!(body, json!({ "user_ids": ["1", "2"], "delete_message_seconds": 86400 }));
}

#[tokio::test]
#[allow(clippy::mutable_key_type)] // roles hash by ID
async fn role_requests() {
    let world = common::world(vec![busy_guild()]).await;
    let (guild, mock) = (world.guild(), &world.mock);
    mock.on("POST", "/guilds/{g}/roles", |request| {
        let mut role = data::role(5009, "new", 1, 0);
        role["name"] = request.json()["name"].clone();
        Reply::json(role)
    });
    mock.on("PATCH", "/guilds/{g}/roles", |_| {
        Reply::json(json!([data::role(5001, "helper", 2, 0), data::role(data::ROLE_ID, "admin", 1, 8)]))
    });
    mock.on("PATCH", "/guilds/{g}/roles/{r}", |_| Reply::json(data::role(5001, "renamed", 1, 0)));
    mock.on("DELETE", "/guilds/{g}/roles/{r}", |_| Reply::empty());
    mock.on("GET", "/guilds/{g}/roles", |_| Reply::json(json!([data::role(1, "a", 1, 0)])));
    mock.on("GET", "/guilds/{g}/roles/{r}", |_| Reply::json(data::role(1, "a", 1, 0)));
    mock.on("GET", "/guilds/{g}/roles/member-counts", |_| Reply::json(json!({ "5001": 4, "77": 1 })));

    let role = guild.create_role().name("Helpers").hoist(true).await.unwrap();
    assert_eq!((role.id, role.name.as_str()), (5009, "Helpers"));
    let body = mock.expect("POST", "/guilds/{g}/roles").await.json();
    assert_eq!((&body["name"], &body["hoist"]), (&json!("Helpers"), &json!(true)));

    let helper = guild.get_role(5001).unwrap();
    assert_eq!(helper.members(), [world.member()]);
    assert_eq!(helper.edit().name("renamed").await.unwrap().name, "renamed");
    helper.delete().await.unwrap();
    mock.expect("DELETE", "/guilds/{g}/roles/{r}").await;

    let counts = guild.role_member_counts().await.unwrap();
    assert_eq!(counts[&OrObject::Model(helper.clone())], 4);
    assert_eq!(counts[&OrObject::Object { id: 77, name: None }], 1);
    assert_eq!(guild.fetch_roles().await.unwrap()[0].name, "a");
    assert_eq!(guild.fetch_role(1).await.unwrap().id, 1);

    guild.edit_role_positions([(helper, 2)]).await.unwrap();
    let body = mock.expect("PATCH", "/guilds/{g}/roles").await.json();
    assert_eq!(body, json!([{ "id": "5001", "position": 2 }]));
    assert_eq!(guild.roles().last().unwrap().id, 5001);
}

#[tokio::test]
async fn client_fetches() {
    let world = common::world(vec![data::guild()]).await;
    let mock = &world.mock;
    mock.on("GET", "/users/{u}", |_| Reply::json(data::user(55, "eve")));
    mock.on("GET", "/users/@me/guilds", |_| {
        Reply::json(json!([{ "id": "1", "name": "One", "icon": null, "owner": false, "permissions": "0",
            "features": [], "approximate_member_count": 12 }]))
    });
    mock.on("GET", GUILD, |_| {
        let mut guild = data::guild();
        guild.as_object_mut().unwrap().remove("members");
        Reply::json(guild)
    });
    assert_eq!(world.bot.fetch_user(55).await.unwrap().name, "eve");
    let guilds = world.bot.fetch_guilds().after(discord::Object::new(0)).await.unwrap();
    assert_eq!((guilds[0].name.as_str(), guilds[0].approximate_member_count), ("One", Some(12)));
    let query = &mock.expect("GET", "/users/@me/guilds").await.query;
    assert!(
        query.contains("limit=200") && query.contains("with_counts=1") && query.contains("after=0"),
        "{query}"
    );
    let guild = world.bot.fetch_guild(data::GUILD_ID).with_counts(false).await.unwrap();
    assert_eq!((guild.name.as_str(), guild.members().len()), ("Mock Guild", 0));
}

#[tokio::test]
async fn shop_and_soundboard_fetches() {
    let world = common::world(vec![data::guild()]).await;
    world.mock.on("GET", "/users/{u}", |_| {
        let mut user = data::user(55, "eve");
        user["primary_guild"] =
            json!({ "identity_guild_id": "1", "identity_enabled": true, "tag": "ABC", "badge": "b" });
        user["collectibles"] =
            json!({ "nameplate": { "sku_id": "9", "asset": "n/x/", "label": "Fern", "palette": "forest",
                "expires_at": "2024-01-02T03:04:05+00:00" } });
        Reply::json(user)
    });
    world.mock.on("GET", "/sticker-packs", |_| {
        Reply::json(json!({ "sticker_packs": [{ "id": "8", "stickers": [], "name": "Cats", "sku_id": "2",
            "description": "Meow", "banner_asset_id": "5" }] }))
    });
    world.mock.on("GET", "/soundboard-default-sounds", |_| {
        Reply::json(json!([{ "sound_id": "3", "name": "quack", "volume": 1.0, "emoji_name": "🦆",
            "emoji_id": null, "available": true }]))
    });
    let cdn = |path: &str| format!("https://cdn.discordapp.com/{path}");

    let user = world.bot.fetch_user(55).await.unwrap();
    let guild: PrimaryGuild = user.primary_guild();
    assert_eq!((guild.id, guild.tag.as_deref(), guild.identity_enabled), (Some(1), Some("ABC"), Some(true)));
    assert_eq!(guild.badge().unwrap().url(), cdn("guild-tag-badges/1/b.png?size=64"));
    assert_eq!(guild.created_at(), Some(discord::utils::snowflake_time(1)));
    let nameplate: Collectible = user.collectibles().remove(0);
    assert_eq!(
        (nameplate.type_, nameplate.sku_id, &*nameplate.label),
        (CollectibleType::Nameplate, 9, "Fern")
    );
    assert_eq!(nameplate.expires_at.unwrap().timestamp(), 1_704_164_645);
    assert_eq!(nameplate.palette, Some(NameplatePalette::Forest));
    assert_eq!(nameplate.static_().url(), cdn("assets/collectibles/n/x/static.png"));
    assert_eq!(nameplate.animated().url(), cdn("assets/collectibles/n/x/asset.webm"));

    let pack: StickerPack = world.bot.fetch_premium_sticker_packs().await.unwrap().remove(0);
    assert_eq!((pack.id, &*pack.name, pack.sku_id, &*pack.description), (8, "Cats", 2, "Meow"));
    assert_eq!(pack.banner().unwrap().url(), cdn("app-assets/710982414301790216/store/5.png"));

    let sound: SoundboardDefaultSound = world.bot.fetch_soundboard_default_sounds().await.unwrap().remove(0);
    assert_eq!((sound.id, &*sound.name, sound.volume, &*sound.emoji.name), (3, "quack", 1.0, "🦆"));
    let base: &BaseSoundboardSound = &sound;
    assert_eq!(base.id, 3);
}

#[tokio::test]
async fn guild_attributes() {
    let soon = discord::utils::utcnow() + Duration::from_secs(3600);
    let mut json = data::guild();
    let changes = json!({
        "rules_channel_id": "4000", "public_updates_channel_id": "4000", "safety_alerts_channel_id": "4000",
        "widget_channel_id": "4001", "system_channel_flags": 1, "premium_tier": 2, "large": true,
        "premium_subscription_count": 7, "premium_progress_bar_enabled": true, "vanity_url_code": "mock",
        "max_members": 500_000, "max_presences": 9, "max_video_channel_users": 25,
        "max_stage_video_channel_users": 50, "mfa_level": 1, "nsfw_level": 3, "verification_level": 4,
        "explicit_content_filter": 2, "default_message_notifications": 1, "preferred_locale": "de",
        "incidents_data": { "invites_disabled_until": soon, "dms_disabled_until": soon,
                            "dm_spam_detected_at": soon, "raid_detected_at": null },
    });
    json.as_object_mut().unwrap().extend(changes.as_object().unwrap().clone());
    let (mut boost, mut own) = (data::role(5002, "boost", 2, 0), data::role(5003, "mockbot", 3, 0));
    boost["tags"] = json!({ "premium_subscriber": null });
    own["tags"] = json!({ "bot_id": data::BOT_ID.to_string() });
    json["roles"].as_array_mut().unwrap().extend([boost, own]);
    json["members"][1]["premium_since"] = json!("2024-01-01T00:00:00+00:00");
    json["threads"] = json!([{ "id": "4030", "guild_id": "3000", "parent_id": "4000", "owner_id": "2000",
        "name": "chat", "type": 11, "message_count": 0, "member_count": 1, "rate_limit_per_user": 0,
        "thread_metadata": { "archived": false, "auto_archive_duration": 60, "locked": false,
                             "archive_timestamp": "2024-01-01T00:00:00+00:00" } }]);
    let world = common::world(vec![json]).await;
    let guild: Guild = world.guild();
    let general = Some(world.channel());
    assert_eq!((guild.rules_channel(), guild.public_updates_channel()), (general.clone(), general.clone()));
    assert_eq!(
        (guild.safety_alerts_channel(), guild.widget_channel().unwrap().id()),
        (general, data::VOICE_ID)
    );
    assert!(
        !guild.system_channel_flags().join_notifications
            && guild.system_channel_flags().premium_subscriptions
    );
    assert_eq!((guild.premium_tier, guild.premium_subscription_count, guild.bitrate_limit()), (2, 7, 256e3));
    assert!(guild.premium_progress_bar_enabled && guild.large());
    assert_eq!((guild.vanity_url_code.as_deref(), guild.afk_timeout), (Some("mock"), 300));
    assert_eq!(guild.vanity_url().as_deref(), Some("https://discord.gg/mock"));
    assert_eq!((guild.max_members, guild.max_presences), (Some(500_000), Some(9)));
    assert_eq!((guild.max_video_channel_users, guild.max_stage_video_users), (Some(25), Some(50)));
    assert_eq!(
        (guild.mfa_level, guild.nsfw_level),
        (discord::MFALevel::Require2fa, discord::NSFWLevel::AgeRestricted)
    );
    assert_eq!(guild.verification_level, discord::VerificationLevel::Highest);
    assert_eq!(guild.explicit_content_filter, discord::ContentFilter::AllMembers);
    assert_eq!(guild.default_notifications, discord::NotificationLevel::OnlyMentions);
    assert_eq!((guild.preferred_locale, guild.shard_id()), (discord::Locale::German, 0));
    assert_eq!(guild.default_role().id, guild.id);
    assert_eq!(guild.premium_subscriber_role().unwrap().name, "boost");
    assert_eq!((guild.self_role().unwrap().id, guild.premium_subscribers()), (5003, vec![world.member()]));
    assert!(
        guild.invites_paused()
            && guild.dms_paused()
            && guild.is_dm_spam_detected()
            && !guild.is_raid_detected()
    );
    assert!(
        guild.invites_paused_until().is_some() && guild.dms_paused_until() == guild.invites_paused_until()
    );
    assert!(guild.dm_spam_detected_at().is_some() && guild.raid_detected_at().is_none());
    assert_eq!(guild.get_channel_or_thread(4030).unwrap().id(), 4030);
    assert_eq!(guild.get_channel_or_thread(4000).unwrap().id(), 4000);

    let mock = &world.mock;
    mock.on("GET", "/guilds/{g}/vanity-url", |_| Reply::json(json!({ "code": "mock", "uses": 12 })));
    mock.on("GET", "/invites/{i}", |_| {
        Reply::json(json!({ "code": "mock", "type": 0, "guild": { "id": "3000", "name": "Mock Guild" },
                            "channel": { "id": "4000", "name": "general", "type": 0 } }))
    });
    let vanity: discord::Invite = guild.vanity_invite().await.unwrap().unwrap();
    assert_eq!((vanity.code.as_str(), vanity.uses), ("mock", Some(12)));
}

#[tokio::test]
async fn other_guild_requests() {
    let mut world = common::world(vec![busy_guild()]).await;
    let guild: Guild = world.guild();
    world.mock.on("POST", "/guilds/{g}/integrations", |_| Reply::empty());
    world.mock.on("PATCH", "/guilds/{g}/widget", |_| Reply::json(json!({})));
    world.mock.on("POST", "/guilds/{g}/channels", |_| Reply::json(data::channel(4100, "new", 4)));
    world
        .mock
        .on("GET", "/guilds/{g}/threads/active", |_| Reply::json(json!({ "threads": [], "members": [] })));
    guild.create_integration("twitch", 77u64).await.unwrap();
    let sent = world.mock.requests_to("POST", "/guilds/{g}/integrations")[0].json();
    assert_eq!(sent, json!({ "type": "twitch", "id": "77" }));
    guild.edit_widget().enabled(true).channel(None).reason("why").await.unwrap();
    let sent = world.mock.requests_to("PATCH", "/guilds/{g}/widget")[0].json();
    assert_eq!(sent, json!({ "enabled": true, "channel_id": null }));
    guild.create_category("new").await.unwrap();
    assert_eq!(guild.create_category_channel("new").position(1).await.unwrap().id, 4100);
    let sent = world.mock.requests_to("POST", "/guilds/{g}/channels");
    assert_eq!((&sent[0].json()["type"], &sent[1].json()["position"]), (&json!(4), &json!(1)));
    assert!(guild.active_threads().await.unwrap().is_empty());

    // Both of these go over the gateway.
    let voice = guild.voice_channels().remove(0);
    guild.change_voice_state(&voice).self_mute(true).await.unwrap();
    let sent = world.gateway.expect_op(4).await;
    let expected = json!({ "guild_id": "3000", "channel_id": "4001", "self_mute": true, "self_deaf": false });
    assert_eq!(sent["d"], expected);
    let query = tokio::spawn(guild.query_members().query("al").limit(3).into_future());
    let sent = world.gateway.expect_op(8).await;
    assert_eq!((&sent["d"]["query"], &sent["d"]["limit"]), (&json!("al"), &json!(3)));
    let chunk = json!({ "guild_id": "3000", "members": [data::member(8, "albert", &[])], "chunk_index": 0,
                        "chunk_count": 1, "nonce": sent["d"]["nonce"] });
    world.gateway.event("GUILD_MEMBERS_CHUNK", chunk).await;
    assert_eq!(query.await.unwrap().unwrap()[0].name, "albert");
}
