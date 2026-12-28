//! Users, members, roles and what they are doing.

mod common;

use std::time::Duration;

use discord::abc::Snowflake as _;
use discord::prelude::*;
use discord::utils::{DateTime, snowflake_time};
use discord::{
    Activity, ActivityAssets, ActivityParty, ActivityTimestamps, ActivityType, ActivityTypes, ClientUser,
    CollectibleType, CustomActivity, DisplayIcon, Game, PartialEmoji, RoleTags, Spotify, Status,
    StatusDisplayType, Streaming, TeamMember, VoiceState, Widget, WidgetMember,
};
use discord_mock::{Reply, data};
use serde_json::{Value, json};

const CDN: &str = "https://cdn.discordapp.com";

/// Adds fields to a JSON object.
fn with(mut object: Value, fields: Value) -> Value {
    object.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
    object
}

/// A user with everything a profile can have.
fn dressed_up(user: Value) -> Value {
    with(
        user,
        json!({
            "global_name": "Shiny", "discriminator": "0042", "avatar": "a_face", "banner": "wall",
            "accent_color": 0x123456, "public_flags": 1 << 6,
            "avatar_decoration_data": { "asset": "crown", "sku_id": "77" },
            "primary_guild": { "identity_guild_id": "3000", "identity_enabled": true, "tag": "RUST", "badge": "crab" },
            "collectibles": { "nameplate": {
                "sku_id": "78", "asset": "nameplates/x/", "label": "Plate", "palette": "crimson", "expires_at": null,
            } },
        }),
    )
}

#[tokio::test]
async fn every_kind_of_user_has_a_profile() {
    let mut world = common::world(vec![data::guild()]).await;
    world.mock.on("GET", "/users/{id}", |_| Reply::json(dressed_up(data::user(2000, "alice"))));
    world.mock.on("GET", "/guilds/{id}/widget.json", |_| {
        Reply::json(json!({
            "id": "3000", "name": "Mock Guild", "channels": [], "presence_count": 1, "instant_invite": null,
            "members": [with(dressed_up(data::user(2000, "alice")), json!({ "status": "online" }))],
        }))
    });
    world.mock.on("GET", "/oauth2/applications/@me", |_| {
        let member =
            json!({ "membership_state": 2, "role": "admin", "user": dressed_up(data::user(2000, "alice")) });
        let team =
            json!({ "id": "9", "name": "Team", "icon": null, "owner_user_id": "2000", "members": [member] });
        Reply::json(with(data::application(), json!({ "team": team })))
    });
    world.gateway.event("USER_UPDATE", dressed_up(data::bot_user())).await;
    let update = with(data::member(2000, "alice", &[]), json!({ "guild_id": "3000" }));
    let decoration = json!({ "asset": "crown", "sku_id": "77" });
    let update = with(
        update,
        json!({ "user": dressed_up(data::user(2000, "alice")), "avatar_decoration_data": decoration }),
    );
    world.event::<events::MemberUpdate>("GUILD_MEMBER_UPDATE", update).await;

    let user: User = world.bot.fetch_user(2000).await.unwrap();
    let member: Member = world.member();
    let me: ClientUser = world.bot.user();
    let widget: Widget = world.guild().widget().await.unwrap();
    let on_widget: WidgetMember = widget.members[0].clone();
    let team = world.bot.application_info().await.unwrap().team.unwrap();
    let team_member: TeamMember = team.members[0].clone();

    let everyone = with(data::message(10, "@everyone"), json!({ "mention_everyone": true }));
    let everyone: Message = world.event::<events::Message>("MESSAGE_CREATE", everyone).await;
    let nobody: Message = world.event::<events::Message>("MESSAGE_CREATE", data::message(11, "")).await;

    macro_rules! profile {
        ($($user:expr => $id:expr, $bot:expr, $shown:expr);* $(;)?) => { $({
            let user = &$user;
            let id: u64 = $id;
            assert_eq!((user.id(), user.bot, user.system), (id, $bot, false));
            assert_eq!(user.mention(), format!("<@{id}>"));
            assert_eq!(user.created_at(), snowflake_time(id));
            assert_eq!((user.global_name.as_deref(), user.display_name()), (Some("Shiny"), $shown));
            assert_eq!(user.discriminator.to_string(), "0042");
            assert_eq!(user.avatar().unwrap().url(), format!("{CDN}/avatars/{id}/a_face.gif?size=1024"));
            assert_eq!(user.display_avatar(), user.avatar().unwrap());
            assert_eq!(user.default_avatar().url(), format!("{CDN}/embed/avatars/2.png"));
            let decoration = user.avatar_decoration().unwrap();
            assert_eq!(decoration.url(), format!("{CDN}/avatar-decoration-presets/crown.png?size=96"));
            assert_eq!(user.avatar_decoration_sku_id(), Some(77));
            assert_eq!(user.accent_colour().unwrap().value, 0x123456);
            assert_eq!(user.accent_color(), user.accent_colour());
            assert_eq!((user.colour().value, user.color().value), (0, 0));
            assert!(user.public_flags().hypesquad_bravery);
            let guild = user.primary_guild();
            assert_eq!((guild.id, guild.tag.as_deref(), guild.identity_enabled), (Some(3000), Some("RUST"), Some(true)));
            assert_eq!(guild.badge().unwrap().url(), format!("{CDN}/guild-tag-badges/3000/crab.png?size=64"));
            let collectibles = user.collectibles();
            assert_eq!((collectibles[0].type_, collectibles[0].sku_id), (CollectibleType::Nameplate, 78));
            assert_eq!(collectibles[0].label, "Plate");
            assert!(user.mentioned_in(&everyone) && !user.mentioned_in(&nobody));
        })* };
    }
    profile! {
        user => 2000, false, "Shiny";
        member => 2000, false, "Shiny";
        me => 1000, true, "Shiny";
        on_widget => 2000, false, "alice"; // discord.py ignores the global name here
        team_member => 2000, false, "Shiny";
    }
    let banner = format!("{CDN}/banners/2000/wall.png?size=512");
    assert_eq!(user.banner().unwrap().url(), banner);
    assert_eq!(on_widget.banner().unwrap().url(), banner);
    assert_eq!(team_member.banner().unwrap().url(), banner);
    assert_eq!(me.banner().unwrap().url(), format!("{CDN}/banners/1000/wall.png?size=512"));
    assert_eq!(
        (user.name.as_str(), me.name.as_str()),
        ("alice", data::bot_user()["username"].as_str().unwrap())
    );
    assert_eq!(user.mutual_guilds(), [world.guild()]);
    assert_eq!(member.mutual_guilds(), [world.guild()]);
    assert_eq!(me.mutual_guilds(), [world.guild()]);
}

#[tokio::test]
async fn the_client_user_can_change_itself() {
    let mut world = common::world(vec![data::guild()]).await;
    let details = json!({ "verified": true, "mfa_enabled": true, "locale": "de" });
    world.gateway.event("USER_UPDATE", with(data::bot_user(), details)).await;
    world.event::<events::Message>("MESSAGE_CREATE", data::message(10, "")).await;
    let me: ClientUser = world.bot.user();
    assert!(me.verified && me.mfa_enabled);
    assert_eq!(me.locale, Some(discord::Locale::German));

    world.mock.on("PATCH", "/users/@me", |request| {
        Reply::json(with(data::bot_user(), json!({ "username": request.json()["username"] })))
    });
    let renamed = me.edit().username("robot").avatar(None::<Vec<u8>>).await.unwrap();
    assert_eq!(renamed.name, "robot");
    let sent = world.mock.expect("PATCH", "/users/@me").await.json();
    assert_eq!(sent, json!({ "username": "robot", "avatar": null }));
}

#[tokio::test]
async fn members_combine_their_roles_and_their_profile() {
    let mut guild = data::guild();
    let red = with(
        data::role(5001, "red", 2, 0),
        json!({ "colors": { "primary_color": 0xff0000 }, "unicode_emoji": "🦀" }),
    );
    guild["roles"].as_array_mut().unwrap().push(red);
    guild["channels"].as_array_mut().unwrap().push(data::channel(4013, "stage", 13));
    let mut world = common::world(vec![guild]).await;
    let soon = discord::utils::utcnow() + Duration::from_secs(3600);
    let update = with(
        data::member(2000, "alice", &[5001]),
        json!({
            "guild_id": "3000", "nick": "Al", "avatar": "gface", "banner": "gwall", "pending": true,
            "joined_at": "2021-01-01T00:00:00+00:00", "premium_since": "2022-01-01T00:00:00+00:00",
            "communication_disabled_until": soon.to_rfc3339(),
        }),
    );
    let (_, member): (Member, Member) =
        world.event::<events::MemberUpdate>("GUILD_MEMBER_UPDATE", update).await;
    assert_eq!((member.display_name(), member.nick.as_deref()), ("Al", Some("Al")));
    assert_eq!((member.colour().value, member.color().value), (0xff0000, 0xff0000));
    assert!(matches!(member.display_icon(), Some(DisplayIcon::Emoji(emoji)) if emoji == "🦀"));
    let base = format!("{CDN}/guilds/3000/users/2000");
    assert_eq!(member.guild_avatar().unwrap().url(), format!("{base}/avatars/gface.png?size=1024"));
    assert_eq!(member.display_avatar(), member.guild_avatar().unwrap());
    assert!(member.avatar().is_none());
    assert_eq!(member.guild_banner().unwrap().url(), format!("{base}/banners/gwall.png?size=1024"));
    assert_eq!(member.display_banner(), member.guild_banner());
    let time = |text: &str| Some(text.parse::<DateTime>().unwrap());
    assert_eq!(member.joined_at, time("2021-01-01T00:00:00Z"));
    assert_eq!(member.premium_since, time("2022-01-01T00:00:00Z"));
    assert!(member.pending && member.is_timed_out());
    assert_eq!(member.timed_out_until, Some(soon));
    assert!(member.resolved_permissions().is_none(), "only interactions send them");

    world.mock.on("POST", "/users/@me/channels", |_| {
        Reply::json(json!({ "id": "4500", "type": 1, "recipients": [data::user(2000, "alice")] }))
    });
    assert!(member.dm_channel().is_none());
    assert_eq!(member.create_dm().await.unwrap().id, 4500);
    assert_eq!(member.dm_channel().unwrap().id, 4500);

    let voice = json!({
        "guild_id": "3000", "channel_id": "4013", "user_id": "2000", "session_id": "s", "deaf": true, "mute": true,
        "self_deaf": true, "self_mute": true, "self_stream": true, "self_video": true, "suppress": true,
        "request_to_speak_timestamp": "2024-01-01T00:00:00+00:00",
    });
    let answer = voice.clone();
    world.mock.on("GET", "/guilds/{g}/voice-states/{u}", move |_| Reply::json(answer.clone()));
    let state: VoiceState = member.fetch_voice().await.unwrap();
    assert!(state.deaf && state.mute && state.self_deaf && state.self_mute);
    assert!(state.self_stream && state.self_video && state.suppress && state.afk());
    assert_eq!(state.requested_to_speak_at, time("2024-01-01T00:00:00Z"));
    assert_eq!(state.channel.unwrap().id(), 4013);

    world
        .event::<events::VoiceStateUpdate>("VOICE_STATE_UPDATE", with(voice, json!({ "user_id": "1000" })))
        .await;
    world.mock.on("PATCH", "/guilds/{g}/voice-states/{u}", |_| Reply::empty());
    world.guild().me().unwrap().request_to_speak().await.unwrap();
    let request = world.mock.expect("PATCH", "/guilds/{g}/voice-states/{u}").await;
    assert_eq!(
        (request.path.as_str(), &request.json()["channel_id"]),
        ("/guilds/3000/voice-states/@me", &json!("4013"))
    );
}

#[tokio::test]
async fn roles() {
    let fancy = json!({
        "color": 1, "colors": { "primary_color": 1, "secondary_color": 2, "tertiary_color": 3 },
        "hoist": true, "mentionable": true, "managed": true, "icon": "pic", "flags": 1,
        "tags": { "bot_id": "1000", "integration_id": "6", "subscription_listing_id": "7",
            "premium_subscriber": null, "available_for_purchase": null, "guild_connections": null },
    });
    let mut guild = data::guild();
    let list = guild["roles"].as_array_mut().unwrap();
    list.push(with(data::role(5001, "fancy", 7, 1 << 1), fancy));
    list.push(data::role(5002, "plain", 1, 0));
    let world = common::world(vec![guild]).await;
    let guild: Guild = world.guild();
    let role: Role = guild.get_role(5001).unwrap();
    assert_eq!((role.colour().value, role.color().value), (1, 1));
    assert_eq!((role.secondary_colour().unwrap().value, role.secondary_color().unwrap().value), (2, 2));
    assert_eq!((role.tertiary_colour().unwrap().value, role.tertiary_color().unwrap().value), (3, 3));
    assert!(role.hoist && role.mentionable && role.managed && role.flags().in_prompt);
    assert_eq!((role.position, role.mention()), (7, "<@&5001>".to_owned()));
    assert!(role.permissions().kick_members && !role.permissions().ban_members);
    assert_eq!(role.created_at(), snowflake_time(5001));
    assert_eq!(role.icon().unwrap().url(), format!("{CDN}/role-icons/5001/pic.png?size=1024"));
    assert!(matches!(role.display_icon(), Some(DisplayIcon::Asset(asset)) if asset == role.icon().unwrap()));
    assert!(role.is_bot_managed() && role.is_integration() && role.is_premium_subscriber());
    assert!(!role.is_default() && !role.is_assignable());
    let tags: &RoleTags = role.tags.as_deref().unwrap();
    assert_eq!(
        (tags.bot_id, tags.integration_id, tags.subscription_listing_id),
        (Some(1000), Some(6), Some(7))
    );
    assert!(tags.is_bot_managed() && tags.is_integration() && tags.is_premium_subscriber());
    assert!(tags.is_available_for_purchase() && tags.is_guild_connection());
    let plain = guild.get_role(5002).unwrap();
    assert!(plain.unicode_emoji.is_none() && plain.tags.is_none() && plain.display_icon().is_none());
    assert!(guild.default_role().is_default());

    world.mock.on("DELETE", "/guilds/{g}/roles/{r}", |_| Reply::empty());
    role.delete().reason("old").await.unwrap();
    let request = world.mock.expect("DELETE", "/guilds/{g}/roles/{r}").await;
    assert_eq!(
        (request.path.as_str(), request.header("x-audit-log-reason")),
        ("/guilds/3000/roles/5001", Some("old"))
    );
    world.mock.on("PATCH", "/guilds/{g}/roles", |_| Reply::json(json!([])));
    plain.move_().above(&role).await.unwrap();
    let sent = world.mock.expect("PATCH", "/guilds/{g}/roles").await.json();
    let order: Vec<_> = sent.as_array().unwrap().iter().map(|role| role["id"].as_str().unwrap()).collect();
    assert_eq!(order[order.len() - 2..], ["5002", "5001"]);
}

/// Sends a presence with one activity and returns the member.
async fn doing(world: &mut common::World, activity: Value) -> Member {
    let presence = json!({
        "guild_id": "3000", "user": { "id": "2000" }, "status": "idle", "activities": [activity],
        "client_status": { "desktop": "dnd", "mobile": "idle" },
    });
    world.event::<events::PresenceUpdate>("PRESENCE_UPDATE", presence).await.1
}

#[tokio::test]
async fn activities_of_members() {
    let mut world = common::world(vec![data::guild()]).await;
    let member = doing(
        &mut world,
        json!({
            "type": 0, "name": "Chess", "details": "Ranked", "state": "Winning", "application_id": "88", "platform": "desktop",
            "details_url": "https://d", "state_url": "https://s", "status_display_type": 1, "created_at": 1700000000000_u64,
            "timestamps": { "start": 1700000000000_u64, "end": 1700000060000_u64 }, "buttons": ["Join"],
            "assets": { "large_image": "big", "large_text": "Big", "small_image": "mp:some/path", "small_text": "Small" },
            "party": { "id": "p", "size": [1, 2] }, "emoji": { "name": "♟️" },
        }),
    )
    .await;
    assert_eq!((member.status(), member.raw_status()), (Status::Idle, "idle"));
    assert_eq!((member.desktop_status(), member.mobile_status()), (Status::Dnd, Status::Idle));
    assert_eq!(member.web_status(), Status::Offline);
    assert_eq!(member.client_status().raw_status(), "idle");
    let Some(ActivityTypes::Activity(activity)) = member.activity() else {
        panic!("{:?}", member.activity())
    };
    let activity: &Activity = activity;
    let time = |seconds: i64| DateTime::from_timestamp(seconds, 0);
    assert_eq!(member.activity().unwrap().created_at(), time(1_700_000_000));
    assert_eq!((activity.type_, activity.name.as_deref()), (ActivityType::Playing, Some("Chess")));
    assert_eq!((activity.details.as_deref(), activity.state.as_deref()), (Some("Ranked"), Some("Winning")));
    assert_eq!((activity.application_id, activity.platform.as_deref()), (Some(88), Some("desktop")));
    assert_eq!(
        (activity.details_url.as_deref(), activity.state_url.as_deref()),
        (Some("https://d"), Some("https://s"))
    );
    assert_eq!(activity.status_display_type, Some(StatusDisplayType::State));
    assert_eq!((activity.start(), activity.end()), (time(1_700_000_000), time(1_700_000_060)));
    assert_eq!(activity.timestamps.start, Some(1_700_000_000_000));
    assert_eq!(activity.large_image_url().unwrap(), format!("{CDN}/app-assets/88/big.png"));
    assert_eq!(activity.small_image_url().unwrap(), "https://media.discordapp.net/some/path");
    assert_eq!((activity.large_image_text(), activity.small_image_text()), (Some("Big"), Some("Small")));
    assert_eq!((activity.party.size, activity.buttons.as_slice()), (Some((1, 2)), &["Join".to_owned()][..]));
    assert_eq!((activity.emoji.as_ref().unwrap().name.as_str(), activity.url.as_deref()), ("♟️", None));
    assert_eq!(activity.assets.large_image.as_deref(), Some("big"));

    let song = json!({
        "type": 2, "name": "Spotify", "id": "spotify:1", "sync_id": "track", "session_id": "s", "state": "A; B",
        "details": "Song", "created_at": 1700000000000_u64, "party": { "id": "spotify:2000" },
        "timestamps": { "start": 1700000000000_u64, "end": 1700000060000_u64 },
        "assets": { "large_image": "spotify:cover", "large_text": "Album" },
    });
    let member = doing(&mut world, song).await;
    let Some(ActivityTypes::Spotify(song)) = member.activity() else { panic!("{:?}", member.activity()) };
    let song: &Spotify = song;
    assert_eq!((song.type_(), song.name()), (ActivityType::Listening, "Spotify"));
    assert_eq!((song.title(), song.album(), song.artist()), ("Song", "Album", "A; B"));
    assert_eq!(song.artists(), ["A", "B"]);
    assert_eq!(song.album_cover_url(), "https://i.scdn.co/image/cover");
    assert_eq!(
        (song.track_id(), song.track_url()),
        ("track", "https://open.spotify.com/track/track".to_owned())
    );
    assert_eq!((song.start(), song.end()), (time(1_700_000_000), time(1_700_000_060)));
    assert_eq!((song.duration(), song.party_id()), (Some(Duration::from_secs(60)), "spotify:2000"));
    assert_eq!((song.colour().value, song.color().value), (0x1db954, 0x1db954));
    assert_eq!(song.created_at(), time(1_700_000_000));
    let sent = song.to_dict();
    assert_eq!(
        (&sent["sync_id"], &sent["details"], &sent["state"]),
        (&json!("track"), &json!("Song"), &json!("A; B"))
    );

    let custom = json!({ "type": 4, "name": "Custom Status", "state": "busy", "emoji": { "name": "🔧" } });
    let member = doing(&mut world, custom).await;
    let Some(ActivityTypes::CustomActivity(custom)) = member.activity() else {
        panic!("{:?}", member.activity())
    };
    let custom: &CustomActivity = custom;
    assert_eq!((custom.type_(), custom.name.as_deref()), (ActivityType::Custom, Some("busy")));
    assert_eq!(custom.emoji.as_ref().unwrap().name, "🔧");
    assert_eq!(custom.to_string(), "🔧 busy");

    let stream = json!({ "type": 1, "name": "Twitch", "url": "https://twitch.tv/me", "details": "Live", "state": "Chess",
        "assets": { "large_image": "twitch:me" } });
    let member = doing(&mut world, stream).await;
    let Some(ActivityTypes::Streaming(stream)) = member.activity() else { panic!("{:?}", member.activity()) };
    let stream: &Streaming = stream;
    assert_eq!((stream.type_(), stream.url.as_str()), (ActivityType::Streaming, "https://twitch.tv/me"));
    assert_eq!((stream.platform.as_deref(), stream.game.as_deref()), (Some("Twitch"), Some("Chess")));
    assert_eq!((stream.name.as_deref(), stream.twitch_name()), (Some("Live"), Some("me")));
}

#[test]
fn activities_are_sent_as_in_discord_py() {
    let activity = Activity::new()
        .type_(ActivityType::Competing)
        .name("Cup")
        .url("https://u")
        .state("s")
        .details("d")
        .platform("ps5")
        .application_id(5)
        .timestamps(ActivityTimestamps { start: Some(1), end: Some(2) })
        .assets(ActivityAssets { large_text: Some("t".into()), ..Default::default() })
        .party(ActivityParty { id: Some("p".into()), size: Some((1, 4)) })
        .buttons(["b"])
        .emoji(PartialEmoji::new("👍"))
        .details_url("https://d")
        .state_url("https://s")
        .status_display_type(StatusDisplayType::Details);
    let sent = activity.to_dict();
    for (key, value) in [
        ("type", json!(5)),
        ("name", json!("Cup")),
        ("url", json!("https://u")),
        ("state", json!("s")),
        ("details", json!("d")),
        ("platform", json!("ps5")),
        ("timestamps", json!({ "start": 1, "end": 2 })),
        ("assets", json!({ "large_text": "t" })),
        ("party", json!({ "id": "p", "size": [1, 4] })),
        ("buttons", json!(["b"])),
        ("details_url", json!("https://d")),
        ("state_url", json!("https://s")),
        ("status_display_type", json!(2)),
    ] {
        assert_eq!(sent[key], value, "{key}");
    }
    let game = Game::new("Chess").platform("steam").assets(ActivityAssets::default());
    assert_eq!(
        (game.type_(), game.end(), game.platform.as_deref()),
        (ActivityType::Playing, None, Some("steam"))
    );
    assert_eq!((&game.to_dict()["type"], &game.to_dict()["name"]), (&json!(0), &json!("Chess")));
    let stream = Streaming::new("Live", "https://twitch.tv/me").assets(ActivityAssets::default());
    let detailed = Streaming::new("Live", "https://twitch.tv/me").details("d");
    assert_eq!(detailed.name.as_deref(), Some("d"), "as in discord.py, the details win");
    let sent = stream.to_dict();
    assert_eq!(
        (&sent["type"], &sent["name"], &sent["url"]),
        (&json!(1), &json!("Live"), &json!("https://twitch.tv/me"))
    );
    let custom = CustomActivity::new("busy").emoji(PartialEmoji::new("🔧"));
    let sent = custom.to_dict();
    assert_eq!(
        (&sent["type"], &sent["name"], &sent["state"]),
        (&json!(4), &json!("Custom Status"), &json!("busy"))
    );
}

#[tokio::test]
async fn emojis_with_state_can_be_downloaded() {
    let bot = common::world(vec![data::guild()]).await.bot;
    let emoji = PartialEmoji::from_str("<:crab:300000000000000>");
    assert!(emoji.read().await.is_err(), "there is no connection to use");
    let emoji: PartialEmoji = emoji.with_state(&bot);
    assert_eq!(
        (emoji.id, emoji.url().as_str()),
        (Some(300000000000000), "https://cdn.discordapp.com/emojis/300000000000000.png")
    );
}
