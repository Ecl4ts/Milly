//! The client: its options, presence and lookups.

mod common;

use std::time::Duration;

use common::{connect, world};
use discord::prelude::*;
use discord::{ActivityTypes, AllowedMentions, Game, MemberCacheFlags, Status};
use discord_mock::{Mock, data};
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
