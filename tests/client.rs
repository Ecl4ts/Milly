//! The client: its options, presence and lookups.

mod common;

use std::time::Duration;

use common::{connect, world};
use discord::prelude::*;
use discord::{ActivityTypes, AllowedMentions, Game, MemberCacheFlags, Status};
use discord_mock::{Mock, Reply, data};
use serde_json::json;

#[tokio::test]
async fn options_reach_the_gateway() {
    let bot = commands::Bot::new("!", Intents::all())
        .status(Status::Idle)
        .activity(Game::new("chess"))
        .shard_id(1)
        .shard_count(2)
        .max_messages(None)
        .application_id(77)
        .assume_unsync_clock(false)
        .max_ratelimit_timeout(Duration::from_secs(60))
        .heartbeat_timeout(Duration::from_secs(30))
        .enable_raw_presences(true)
        .enable_debug_events(false)
        .chunk_guilds_at_startup(false)
        .member_cache_flags(MemberCacheFlags::all())
        .allowed_mentions(AllowedMentions::none());
    assert_eq!(bot.get_status(), Status::Idle);
    assert_eq!(bot.get_activity().unwrap().name(), Some("chess"));
    let mut world = connect(Mock::start().await, bot, vec![data::guild()]).await;

    let identify = world.gateway.identify.clone();
    assert_eq!(identify["shard"], json!([1, 2]));
    assert_eq!(identify["presence"]["status"], "idle");
    assert_eq!(identify["presence"]["activities"][0]["name"], "chess");
    world.bot.wait_until_ready().await;
    assert_eq!(world.bot.get_application_id(), Some(77), "a chosen ID stays");
    assert_eq!(world.bot.application().unwrap().id, data::BOT_ID);
    assert_eq!(world.bot.application_flags().value(), world.bot.application().unwrap().flags().value());

    // `max_messages(None)` turns the cache off.
    let _ = world.event::<events::Message>("MESSAGE_CREATE", data::message(1, "hi")).await;
    assert!(world.bot.cached_messages().is_empty());

    world.channel().send("quiet").await.unwrap();
    let sent = world.mock.requests_to("POST", "/channels/{id}/messages").pop().unwrap().json();
    assert_eq!(sent["allowed_mentions"], json!({ "parse": [] }));
    world.bot.set_allowed_mentions(None);
    assert!(world.bot.get_allowed_mentions().is_none());
}

#[tokio::test]
async fn contradicting_options_fail_at_login() {
    let error = |bot: Bot| async move { bot.start("token").await.unwrap_err().to_string() };
    let new = || commands::Bot::new("!", Intents::none());
    assert_eq!(
        error(new().chunk_guilds_at_startup(true)).await,
        "Intents.members must be enabled to chunk guilds at startup."
    );
    assert_eq!(
        error(new().member_cache_flags(MemberCacheFlags::all())).await,
        "MemberCacheFlags.voice requires Intents.voice_states"
    );
    assert_eq!(
        error(new().shard_id(0)).await,
        "When passing manual shard_id, you must provide a shard_count."
    );
}

#[tokio::test]
async fn change_presence() {
    let mut world = world(vec![data::guild()]).await;
    world.bot.change_presence().activity(Game::new("go")).status(Status::DoNotDisturb).await.unwrap();
    let sent = world.gateway.next().await.unwrap();
    assert_eq!(sent["op"], 3);
    assert_eq!(sent["d"]["status"], "dnd");
    assert_eq!(sent["d"]["activities"][0]["name"], "go");
    let me = world.guild().me().unwrap();
    assert_eq!(me.status(), Status::DoNotDisturb);
    assert!(matches!(me.activity(), Some(ActivityTypes::Game(game)) if game.name == "go"));

    world.bot.change_presence().status(Status::Offline).await.unwrap();
    let sent = world.gateway.next().await.unwrap();
    assert_eq!(sent["d"]["status"], "invisible");
    assert_eq!(sent["d"]["activities"], json!([]));

    world.bot.set_status(Status::Idle);
    world.bot.set_activity(None);
    assert_eq!(world.bot.get_status(), Status::Idle);
}

#[derive(Default)]
struct Menu;

#[ui::view(timeout = None)]
impl Menu {
    #[ui::button(label = "Hi", custom_id = "menu:hi")]
    async fn hi(&self, interaction: Interaction) {
        interaction.response.send_message("from before the restart").await?;
    }
}

#[derive(Default)]
struct Short;

#[ui::view(timeout = 5)]
impl Short {
    #[ui::button(label = "Hi", custom_id = "short:hi")]
    async fn hi(&self) {}
}

#[tokio::test]
async fn persistent_views() {
    let mut world = world(vec![data::guild()]).await;
    let error = world.bot.add_view(View::new(Short)).await.unwrap_err();
    assert!(error.to_string().starts_with("View is not persistent."), "{error}");

    let view = View::new(Menu);
    world.bot.add_view(&view).message_id(500).await.unwrap();
    assert_eq!(world.bot.persistent_views().len(), 1);
    world
        .gateway
        .event("INTERACTION_CREATE", data::button_press(1, &data::message(500, ""), "menu:hi"))
        .await;
    assert_eq!(world.response(1).await["data"]["content"], "from before the restart");

    view.stop();
    let error = world.bot.add_view(&view).await.unwrap_err();
    assert_eq!(error.to_string(), "View is already finished.");
}

/// A parameter of a query string.
fn param<'a>(query: &'a str, name: &str) -> Option<&'a str> {
    query.split('&').find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
}

#[tokio::test]
async fn lookups_in_the_cache() {
    let mut other = data::guild();
    other["id"] = json!("3001");
    other["channels"] = json!([data::channel(4100, "lobby", 0)]);
    let mut guild = data::guild();
    guild["stickers"] = json!([{ "id": "44", "name": "wave", "type": 2, "format_type": 1, "description": "",
        "tags": "wave", "guild_id": "3000", "available": true }]);
    let members = guild["members"].as_array().unwrap().len() + other["members"].as_array().unwrap().len();
    let world = world(vec![guild, other]).await;
    let client: &Client = &world.bot;

    let names: Vec<_> = client.get_all_channels().map(|channel| channel.name().to_owned()).collect();
    assert!(names.contains(&"general".into()) && names.contains(&"lobby".into()), "{names:?}");
    // Someone in both guilds is there twice.
    assert_eq!(client.get_all_members().count(), members);
    assert_eq!(client.get_all_members().filter(|member| member.id == data::USER_ID).count(), 2);
    assert_eq!(client.get_user(data::USER_ID).unwrap().name, "alice");
    assert!(client.get_user(1).is_none());
    assert_eq!(client.get_sticker(44).unwrap().name, "wave");
    assert_eq!(client.intents().value(), Intents::all().value());

    // A partial channel sends without anything being cached.
    let channel = client.get_partial_messageable(123456).guild_id(3000).type_(discord::ChannelType::Text);
    channel.send("blind").await.unwrap();
    assert_eq!(world.mock.expect("POST", "/channels/{id}/messages").await.path, "/channels/123456/messages");

    // Private channels are remembered once they are open.
    assert!(client.private_channels().is_empty());
    world.mock.on("POST", "/users/@me/channels", |request| {
        assert_eq!(request.json(), json!({ "recipient_id": "2000" }));
        Reply::json(json!({ "id": "600", "type": 1, "recipients": [data::user(data::USER_ID, "alice")] }))
    });
    let dm = client.create_dm(Object::new(data::USER_ID)).await.unwrap();
    assert_eq!((dm.id, dm.recipient().unwrap().id), (600, data::USER_ID));
    client.create_dm(Object::new(data::USER_ID)).await.unwrap();
    assert_eq!(world.mock.requests_to("POST", "/users/@me/channels").len(), 1);
    assert_eq!(client.private_channels().iter().map(|c| c.id()).collect::<Vec<_>>(), [600]);
}

#[tokio::test]
async fn fetching_users_channels_and_guilds() {
    let world = world(vec![data::guild()]).await;
    let (client, mock): (&Client, _) = (&world.bot, &world.mock);

    mock.on("GET", "/users/{id}", |_| Reply::json(data::user(2050, "zed")));
    assert_eq!(client.fetch_user(2050).await.unwrap().name, "zed");
    assert_eq!(mock.requests_to("GET", "/users/{id}").last().unwrap().path, "/users/2050");
    mock.on("GET", "/users/{id}", |_| Reply::error(404, 10013, "Unknown User"));
    assert!(matches!(client.fetch_user(1).await, Err(discord::Error::NotFound(_))));

    mock.on("GET", "/channels/{id}", |request| {
        let mut channel = data::channel(4200, "hidden", 0);
        if request.path.ends_with("4200") {
            channel["guild_id"] = json!("3000");
        } else {
            channel = json!({ "id": "600", "type": 1, "recipients": [data::user(2000, "alice")] });
        }
        Reply::json(channel)
    });
    assert!(matches!(client.fetch_channel(4200).await.unwrap(), Channel::Text(c) if c.name == "hidden"));
    assert!(matches!(client.fetch_channel(600).await.unwrap(), Channel::DM(_)));

    mock.on("GET", "/guilds/{id}", |_| Reply::json(data::guild()));
    assert_eq!(client.fetch_guild(3000).await.unwrap().name, "Mock Guild");
    assert_eq!(mock.expect("GET", "/guilds/{id}").await.query, "with_counts=1");
    client.fetch_guild(3000).with_counts(false).await.unwrap();
    assert_eq!(mock.expect("GET", "/guilds/{id}").await.query, "with_counts=0");

    mock.on("GET", "/users/@me/guilds", |request| {
        let after = param(&request.query, "after").map_or(0, |after| after.parse::<u64>().unwrap());
        let last = if after == 0 { 200 } else { 230 };
        let guild = |id: u64| json!({ "id": id.to_string(), "name": format!("g{id}"), "features": [] });
        Reply::json((after + 1..=last).map(guild).collect())
    });
    let guilds = client.fetch_guilds().limit(None).await.unwrap();
    assert_eq!((guilds.len(), guilds[229].name.as_str()), (230, "g230"));
    let pages = mock.requests_to("GET", "/users/@me/guilds");
    assert_eq!(pages.len(), 2);
    assert_eq!(param(&pages[1].query, "after"), Some("200"));

    mock.on("GET", "/guilds/{id}/preview", |_| {
        let mut preview = data::guild();
        preview["approximate_member_count"] = json!(12);
        preview["approximate_presence_count"] = json!(3);
        preview["discovery_splash"] = json!(null);
        Reply::json(preview)
    });
    let preview = client.fetch_guild_preview(3000).await.unwrap();
    assert_eq!((preview.id, preview.approximate_member_count), (3000, 12));
    mock.on("GET", "/guilds/{id}/widget.json", |_| {
        Reply::json(json!({ "id": "3000", "name": "Mock Guild", "instant_invite": null, "channels": [],
            "members": [], "presence_count": 5 }))
    });
    assert_eq!(client.fetch_widget(3000).await.unwrap().presence_count, 5);
    mock.on("GET", "/stage-instances/{id}", |_| {
        Reply::json(json!({ "id": "70", "guild_id": "3000", "channel_id": "4021", "topic": "Talk",
            "privacy_level": 2, "discoverable_disabled": true }))
    });
    assert_eq!(client.fetch_stage_instance(4021).await.unwrap().topic, "Talk");
}

#[tokio::test]
async fn fetching_everything_else() {
    let world = world(vec![data::guild()]).await;
    let (client, mock): (&Client, _) = (&world.bot, &world.mock);

    let info = client.application_info().await.unwrap();
    assert_eq!((info.id, info.name.as_str(), info.owner.name.as_str()), (data::BOT_ID, "mockbot", "alice"));

    let invite = |request: &discord_mock::Request| {
        Reply::json(json!({ "type": 0, "code": request.path.rsplit('/').next().unwrap(),
            "channel": data::channel(4000, "general", 0), "guild": { "id": "3000", "name": "Mock Guild",
            "features": [] }, "approximate_member_count": 9 }))
    };
    mock.on("GET", "/invites/{code}", invite);
    mock.on("DELETE", "/invites/{code}", invite);
    let link = "https://discord.gg/abc?event=77";
    let fetched = client.fetch_invite(link).with_counts(true).await.unwrap();
    assert_eq!((fetched.code.as_str(), fetched.approximate_member_count), ("abc", Some(9)));
    let request = mock.expect("GET", "/invites/{code}").await;
    assert_eq!(param(&request.query, "with_counts"), Some("1"));
    assert_eq!(param(&request.query, "guild_scheduled_event_id"), Some("77"));
    let error = client.fetch_invite(link).scheduled_event_id(78).await.unwrap_err();
    assert_eq!(error.to_string(), "Cannot specify scheduled_event_id and contain an event_id in the url.");
    let deleted = client.delete_invite("https://discord.gg/abc").reason("spam").await.unwrap();
    assert_eq!(deleted.code, "abc");
    let request = mock.expect("DELETE", "/invites/{code}").await;
    assert_eq!(request.header("x-audit-log-reason"), Some("spam"));

    let emoji = json!({ "id": "50", "name": "bread", "animated": false, "user": data::bot_user() });
    let (one, new) = (emoji.clone(), emoji.clone());
    mock.on("GET", "/applications/{id}/emojis", move |_| Reply::json(json!({ "items": [emoji] })));
    mock.on("GET", "/applications/{id}/emojis/{emoji}", move |_| Reply::json(one.clone()));
    mock.on("POST", "/applications/{id}/emojis", move |_| Reply::json(new.clone()));
    let png = b"\x89PNG\r\n\x1a\n";
    let created = client.create_application_emoji("bread", png).await.unwrap();
    assert_eq!((created.id, created.is_application_owned()), (50, true));
    let body = mock.expect("POST", "/applications/{id}/emojis").await.json();
    assert_eq!(body, json!({ "name": "bread", "image": "data:image/png;base64,iVBORw0KGgo=" }));
    assert_eq!(client.fetch_application_emojis().await.unwrap()[0].id, 50);
    assert_eq!(client.fetch_application_emoji(50).await.unwrap().name, "bread");

    mock.on("GET", "/sticker-packs", |_| {
        Reply::json(json!({ "sticker_packs": [{ "id": "80", "stickers": [], "name": "Wumpus", "sku_id": "81",
            "cover_sticker_id": "82", "description": "Hi", "banner_asset_id": "83" }] }))
    });
    let packs = client.fetch_premium_sticker_packs().await.unwrap();
    assert_eq!((packs[0].name.as_str(), packs[0].cover_sticker_id), ("Wumpus", Some(82)));
    mock.on("GET", "/soundboard-default-sounds", |_| {
        Reply::json(json!([{ "sound_id": "1", "name": "quack", "volume": 1.0, "emoji_id": null, "emoji_name": "🦆" }]))
    });
    let sounds = client.fetch_soundboard_default_sounds().await.unwrap();
    assert_eq!((sounds[0].name.as_str(), sounds[0].emoji.name.as_str()), ("quack", "🦆"));
    mock.on("GET", "/webhooks/{id}", |_| {
        Reply::json(json!({ "id": "90", "type": 1, "name": "hook", "channel_id": "4000", "guild_id": "3000",
            "token": "t", "avatar": null, "application_id": null }))
    });
    let hook = client.fetch_webhook(90).await.unwrap();
    assert_eq!((hook.id, hook.name.as_deref()), (90, Some("hook")));
}

#[tokio::test]
async fn login_checks_the_token() {
    let mock = Mock::start().await;
    let client = Client::new(Intents::none()).api_base(mock.api_base());
    assert!(client.try_user().is_none());
    client.login(" token ").await.unwrap();
    assert_eq!(client.user().id, data::BOT_ID);
    assert_eq!(mock.expect("GET", "/users/@me").await.header("authorization"), Some("Bot token"));

    mock.on("GET", "/users/@me", |_| Reply::error(401, 0, "401: Unauthorized"));
    let refused = Client::new(Intents::none()).api_base(mock.api_base());
    let error = refused.login("wrong").await.unwrap_err();
    assert!(matches!(error, discord::Error::LoginFailure(_)), "{error}");
    assert_eq!(error.to_string(), "Improper token has been passed.");
}

#[tokio::test]
async fn losing_the_connection_is_an_event() {
    let world = world(vec![data::guild()]).await;
    let gone = world.bot.wait_for::<events::Disconnect>().timeout(Duration::from_secs(20)).into_future();
    world.gateway.close(4000).await;
    gone.await.unwrap();
}

#[tokio::test]
async fn dynamic_items_can_be_removed() {
    struct Poke(Button);
    impl ui::DynamicItem for Poke {
        type Item = Button;
        const TEMPLATE: &'static str = "poke:([0-9]+)";
        fn item(&self) -> Button {
            self.0.clone()
        }
        async fn from_custom_id(_: Interaction, item: Button, _: ui::Match) -> discord::Result<Self> {
            Ok(Self(item))
        }
        async fn callback(&mut self, interaction: Interaction) -> discord::Result<()> {
            interaction.response.send_message("poked").await?;
            Ok(())
        }
    }
    let mut world = world(vec![data::guild()]).await;
    let client: Client = (*world.bot).clone();
    let press = |id| {
        let mut message = data::message(9000, "");
        let button = json!({ "type": 2, "style": 1, "label": "Poke", "custom_id": "poke:1" });
        message["components"] = json!([{ "type": 1, "components": [button] }]);
        data::button_press(id, &message, "poke:1")
    };
    client.add_dynamic_items::<Poke>();
    world.gateway.event("INTERACTION_CREATE", press(1)).await;
    assert_eq!(world.response(1).await["data"]["content"], "poked");

    client.remove_dynamic_items::<Poke>();
    world.event::<events::Interaction>("INTERACTION_CREATE", press(2)).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(world.mock.requests_to("POST", "/interactions/{id}/{token}/callback").len(), 1);
}

#[tokio::test]
async fn socket_events_are_opt_in() {
    let bot = commands::Bot::new("!", Intents::all()).enable_debug_events(true);
    let mut world = connect(Mock::start().await, bot, vec![data::guild()]).await;
    let soon = Duration::from_secs(5);
    let kind = world.bot.wait_for::<events::SocketEventType>().check(|kind| kind == "SOMETHING_NEW");
    let raw = world.bot.wait_for::<events::SocketRawReceive>().check(|raw| raw.contains("SOMETHING_NEW"));
    let (kind, raw) = (kind.timeout(soon).into_future(), raw.timeout(soon).into_future());
    world.gateway.event("SOMETHING_NEW", json!({ "a": 1 })).await;
    assert_eq!(kind.await.unwrap(), "SOMETHING_NEW");
    let raw: serde_json::Value = serde_json::from_str(&raw.await.unwrap()).unwrap();
    assert_eq!(raw["d"], json!({ "a": 1 }));

    let sent = world.bot.wait_for::<events::SocketRawSend>().timeout(soon).into_future();
    world.bot.change_presence().status(Status::Idle).await.unwrap();
    let sent: serde_json::Value = serde_json::from_str(&sent.await.unwrap()).unwrap();
    assert_eq!((&sent["op"], &sent["d"]["status"]), (&json!(3), &json!("idle")));
}

#[test]
fn errors_have_the_names_of_discord_py() {
    use discord::Error;
    let error = Error::GatewayNotFound;
    assert_eq!(error.to_string(), "The gateway to connect to discord was not found.");
    assert!(!error.is_client_exception());
    assert!(Error::ClientException("x".into()).is_client_exception());
    assert!(Error::InvalidData("x".into()).is_client_exception());
    assert!(discord::VERSION.split('.').count() >= 3);
}
