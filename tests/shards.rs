//! Sharding, requesting members, and the voice state.

mod common;

use std::sync::Mutex;
use std::time::Duration;

use common::{connect, world};
use discord::prelude::*;
use discord::{AutoShardedClient, SessionStartLimits, ShardInfo, Status};
use discord_mock::data::{self, GUILD_ID, USER_ID, VOICE_ID};
use discord_mock::{Gateway, Mock, Reply};
use serde_json::{Value, json};

const WAIT: Duration = Duration::from_secs(20);

/// The hook is shared by all bots in this file, so it only keeps what the shard test looks for.
static IDENTIFIED: Mutex<Vec<(Option<u16>, bool)>> = Mutex::new(Vec::new());

#[bot::event]
async fn before_identify_hook(shard_id: Option<u16>, initial: bool) {
    IDENTIFIED.lock().unwrap().push((shard_id, initial));
}

/// The ID of the guild belongs to shard 0 of 2, this one to shard 1.
const OTHER_GUILD: u64 = 1 << 22;

fn other_guild() -> Value {
    let mut guild = data::guild();
    guild["id"] = OTHER_GUILD.to_string().into();
    guild["roles"][0]["id"] = OTHER_GUILD.to_string().into();
    guild
}

async fn sharded(mock: &Mock) -> (commands::AutoShardedBot, Gateway, Gateway) {
    let url = mock.gateway_url();
    mock.on("GET", "/gateway/bot", move |_| {
        let limit = json!({ "total": 1000, "remaining": 998, "reset_after": 5, "max_concurrency": 1 });
        Reply::json(json!({ "url": url, "shards": 2, "session_start_limit": limit }))
    });
    let bot = commands::AutoShardedBot::new("!", Intents::all())
        .api_base(mock.api_base())
        .guild_ready_timeout(Duration::from_millis(100));
    let runner = bot.clone();
    tokio::spawn(async move { runner.start("token").await });
    let first = mock.session(vec![data::guild()]).await;
    let second = mock.session(vec![other_guild()]).await;
    tokio::time::timeout(WAIT, bot.wait_until_ready()).await.expect("never ready");
    (bot, first, second)
}

#[tokio::test]
async fn shards_launch_and_reconnect() {
    let mock = Mock::start().await;
    let (bot, first, mut second) = sharded(&mock).await;
    assert_eq!(first.identify["shard"], json!([0, 2]));
    assert_eq!(second.identify["shard"], json!([1, 2]));
    assert_eq!(IDENTIFIED.lock().unwrap().iter().filter(|call| **call == (Some(1), false)).count(), 1);
    assert_eq!(bot.guilds().len(), 2, "the shards share one cache");
    assert_eq!(bot.get_guild(GUILD_ID).unwrap().shard_id(), 0);
    assert_eq!(bot.get_guild(OTHER_GUILD).unwrap().shard_id(), 1);
    assert_eq!(bot.shards().keys().copied().collect::<Vec<_>>(), [0, 1]);
    assert_eq!(bot.latencies().len(), 2);
    assert!(bot.latency() > 0.0 && !bot.is_ws_ratelimited());
    let limits: SessionStartLimits = bot.fetch_session_start_limits().await.unwrap();
    assert_eq!(
        (limits.total, limits.remaining, limits.reset_after, limits.max_concurrency),
        (1000, 998, 5, 1)
    );

    bot.change_presence().status(Status::Dnd).shard_id(1).await.unwrap();
    assert_eq!(second.expect_op(3).await["d"]["status"], "dnd");
    let own_status = |id| bot.get_guild(id).unwrap().me().unwrap().status();
    assert_eq!((own_status(OTHER_GUILD), own_status(GUILD_ID)), (Status::Dnd, Status::Offline));
    assert!(bot.change_presence().shard_id(9).await.is_err());

    assert!(bot.get_shard(2).is_none());
    let shard: ShardInfo = bot.get_shard(1).unwrap();
    assert!(
        (shard.id, shard.shard_count) == (1, Some(2)) && !shard.is_closed() && !shard.is_ws_ratelimited()
    );
    assert!(shard.latency() > 0.0);
    let gone = bot.wait_for::<events::ShardDisconnect>().timeout(WAIT).into_future();
    let (_, code) = tokio::join!(shard.disconnect(), second.wait_closed());
    assert_eq!((code, gone.await.unwrap()), (Some(1000), 1));
    assert!(shard.is_closed() && !bot.get_shard(0).unwrap().is_closed());

    let ready = bot.wait_for::<events::ShardReady>().timeout(WAIT).into_future();
    let (connected, second) = tokio::join!(shard.connect(), mock.session(vec![other_guild()]));
    connected.unwrap();
    assert_eq!((ready.await.unwrap(), &second.identify["shard"]), (1, &json!([1, 2])));

    let ready = bot.wait_for::<events::ShardConnect>().timeout(WAIT).into_future();
    let (reconnected, second) = tokio::join!(shard.reconnect(), mock.session(vec![other_guild()]));
    reconnected.unwrap();
    assert_eq!((ready.await.unwrap(), &second.identify["shard"]), (1, &json!([1, 2])));

    let resumed = bot.wait_for::<events::ShardResumed>().timeout(WAIT).into_future();
    second.abort();
    let mut second = mock.gateway().await;
    second.hello(45_000).await;
    second.expect_op(6).await;
    second.event("RESUMED", json!({})).await;
    assert_eq!(resumed.await.unwrap(), 1);

    // Closing the client ends every shard.
    let (mut first, mut second) = (first, second);
    let (_, one, two) = tokio::join!(bot.close(), first.wait_closed(), second.wait_closed());
    assert_eq!((one, two), (Some(1000), Some(1000)));
    assert!(shard.connect().await.is_err());
}

#[tokio::test]
async fn sharding_options() {
    let client = AutoShardedClient::new(Intents::none()).shard_ids([1]);
    let error = client.start("token").await.unwrap_err().to_string();
    assert_eq!(error, "When passing manual shard_ids, you must provide a shard_count.");

    let mock = Mock::start().await;
    let client = AutoShardedClient::new(Intents::none())
        .shard_ids([3])
        .shard_count(4)
        .shard_connect_timeout(Duration::from_secs(10))
        .guild_ready_timeout(Duration::from_millis(10))
        .api_base(mock.api_base())
        .gateway_url(mock.gateway_url());
    let runner = client.clone();
    let running = tokio::spawn(async move { runner.start("token").await });
    let gateway = mock.session(vec![]).await;
    assert_eq!(gateway.identify["shard"], json!([3, 4]));
    tokio::time::timeout(WAIT, client.wait_until_ready()).await.unwrap();
    // An error that ends one shard ends the client.
    gateway.close(4014).await;
    let error = running.await.unwrap().unwrap_err();
    assert!(error.to_string().contains("privileged intents"), "{error}");
    assert!(client.is_closed());
}

fn chunk(nonce: &Value, ids: &[u64], index: u8, count: u8) -> Value {
    let members: Vec<_> = ids.iter().map(|&id| data::member(id, "someone", &[])).collect();
    json!({ "guild_id": GUILD_ID.to_string(), "members": members, "chunk_index": index,
        "chunk_count": count, "nonce": nonce })
}

#[tokio::test]
async fn members_are_requested() {
    let mut world = world(vec![data::guild()]).await;
    let guild = world.guild();

    let query = guild.query_members().query("some").limit(500).cache(false).into_future();
    let answer = async {
        let request = world.gateway.expect_op(8).await["d"].clone();
        assert_eq!((&request["query"], &request["limit"]), (&json!("some"), &json!(100)));
        world.gateway.event("GUILD_MEMBERS_CHUNK", chunk(&request["nonce"], &[1, 2], 0, 1)).await;
    };
    let (found, ()) = tokio::join!(query, answer);
    assert_eq!(found.unwrap().len(), 2);
    assert!(guild.get_member(1).is_none(), "`cache(false)` keeps them out of the cache");

    let query = guild.query_members().user_ids([USER_ID]).presences(true).into_future();
    let answer = async {
        let request = world.gateway.expect_op(8).await["d"].clone();
        assert_eq!((&request["user_ids"], &request["presences"]), (&json!(["2000"]), &json!(true)));
        world.gateway.event("GUILD_MEMBERS_CHUNK", chunk(&request["nonce"], &[USER_ID], 0, 1)).await;
    };
    assert_eq!(tokio::join!(query, answer).0.unwrap()[0].id, USER_ID);

    // Several pieces make up one answer.
    let all = guild.chunk().cache(true).into_future();
    let answer = async {
        let request = world.gateway.expect_op(8).await["d"].clone();
        assert_eq!((&request["query"], &request["limit"]), (&json!(""), &json!(0)));
        world.gateway.event("GUILD_MEMBERS_CHUNK", chunk(&request["nonce"], &[1000, 2000], 0, 2)).await;
        world.gateway.event("GUILD_MEMBERS_CHUNK", chunk(&request["nonce"], &[2001], 1, 2)).await;
    };
    assert_eq!(tokio::join!(all, answer).0.unwrap().len(), 3);
    assert!(guild.get_member(2001).is_some());

    let error = |request: discord::QueryMembers| async move { request.await.unwrap_err().to_string() };
    assert_eq!(error(guild.query_members()).await, "Must pass either query or user_ids");
    assert_eq!(error(guild.query_members().query("")).await, "Cannot pass empty query string.");
    let both = guild.query_members().query("a").user_ids([1u64]);
    assert_eq!(error(both).await, "Cannot pass both query and user_ids");
    let none = guild.query_members().user_ids([0u64; 0]);
    assert_eq!(error(none).await, "user_ids must contain at least 1 value");

    guild.change_voice_state(VOICE_ID).self_mute(true).self_deaf(true).await.unwrap();
    let state = world.gateway.expect_op(4).await["d"].clone();
    let expected = json!({ "guild_id": "3000", "channel_id": "4001", "self_mute": true, "self_deaf": true });
    assert_eq!(state, expected);
    guild.change_voice_state(None).await.unwrap();
    assert_eq!(world.gateway.expect_op(4).await["d"]["channel_id"], Value::Null);
}

#[tokio::test]
async fn large_guilds_are_chunked_before_ready() {
    let mut guild = data::guild();
    guild["member_count"] = 300.into();
    guild["large"] = true.into();
    let mock = Mock::start().await;
    let bot = commands::Bot::new("!", Intents::all());
    let mut world = connect(mock, bot, vec![guild]).await;
    let request = world.gateway.expect_op(8).await["d"].clone();
    assert!(!world.bot.is_ready());
    let ids: Vec<u64> = (1..=300).collect();
    world.gateway.event("GUILD_MEMBERS_CHUNK", chunk(&request["nonce"], &ids, 0, 1)).await;
    tokio::time::timeout(WAIT, world.bot.wait_until_ready()).await.unwrap();
    assert!(world.guild().members().len() >= 300);

    let without = commands::Bot::empty("!", Intents::default());
    let world = connect(Mock::start().await, without, vec![data::guild()]).await;
    world.bot.wait_until_ready().await;
    let error = world.guild().chunk().await.unwrap_err().to_string();
    assert_eq!(error, "Intents.members must be enabled to use this.");
    let error = world.guild().query_members().query("a").presences(true).await.unwrap_err().to_string();
    assert_eq!(error, "Intents.presences must be enabled to use this.");
}
