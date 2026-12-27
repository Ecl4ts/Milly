//! Sending messages: what ends up in the request.

mod common;

use std::time::Duration;

use discord::AllowedMentions;
use discord::prelude::*;
use discord_mock::{Reply, data};
use serde_json::json;

#[tokio::test]
async fn send_with_everything() {
    let world = common::world(vec![data::guild()]).await;
    let message = world
        .channel()
        .send("hello")
        .file(File::from_bytes("abc", "a.txt").spoiler(true))
        .allowed_mentions(AllowedMentions::none())
        .silent(true)
        .nonce(12)
        .stickers([5])
        .await
        .unwrap();
    assert_eq!((message.id, message.content.as_str(), message.channel.id), (9000, "hello", data::CHANNEL_ID));
    let request = world.mock.expect("POST", "/channels/{id}/messages").await;
    let expected = json!({
        "content": "hello", "tts": false, "flags": 1 << 12, "nonce": "12", "enforce_nonce": true,
        "allowed_mentions": { "parse": [] }, "sticker_ids": ["5"],
        "attachments": [{ "id": 0, "filename": "SPOILER_a.txt" }],
    });
    assert_eq!(request.json(), expected);
    let file = &request.parts()[1];
    assert_eq!(
        (file.name.as_str(), file.filename.as_deref(), &file.data[..]),
        ("files[0]", Some("SPOILER_a.txt"), &b"abc"[..])
    );
}

#[tokio::test]
async fn messages_can_delete_themselves() {
    let world = common::world(vec![data::guild()]).await;
    world.mock.on("DELETE", "/channels/{c}/messages/{m}", |_| Reply::empty());
    world.channel().send("bye").delete_after(Duration::from_millis(5)).await.unwrap();
    let request = world.mock.expect("DELETE", "/channels/{c}/messages/{m}").await;
    assert_eq!(request.path, format!("/channels/{}/messages/9000", data::CHANNEL_ID));
}

#[tokio::test]
async fn direct_messages_open_a_channel_once() {
    let world = common::world(vec![data::guild()]).await;
    world.mock.on("POST", "/users/@me/channels", |request| {
        assert_eq!(request.json(), json!({ "recipient_id": data::USER_ID.to_string() }));
        Reply::json(json!({ "id": "77", "type": 1, "recipients": [data::user(data::USER_ID, "alice")] }))
    });
    let member = world.member();
    member.send("one").await.unwrap();
    let message = member.send("two").await.unwrap();
    assert_eq!(message.channel.id, 77);
    assert!(message.guild.is_none());
    assert_eq!(world.mock.requests_to("POST", "/users/@me/channels").len(), 1);
}

#[tokio::test]
async fn rate_limits_and_server_errors_are_retried() {
    let world = common::world(vec![data::guild()]).await;
    let ok = || Reply::json(data::sent_message(1, "4000", &json!({ "tts": false })));
    world.mock.on_each(
        "POST",
        "/channels/{id}/messages",
        [Reply::rate_limited(0.05, false), Reply::rate_limited(0.05, true), ok().bucket("abc", 5, 4, 1.0)],
    );
    world.channel().send("x").await.unwrap();
    assert_eq!(world.mock.requests_to("POST", "/channels/{id}/messages").len(), 3);

    world.mock.on("POST", "/channels/{id}/messages", |_| Reply::error(403, 50013, "Missing Permissions"));
    let error = world.channel().send("x").await.unwrap_err();
    assert!(matches!(&error, discord::Error::Forbidden(e) if e.code == 50013), "{error:?}");
    // Without a Via header this is Cloudflare, which must not be retried.
    world.mock.on("POST", "/channels/{id}/messages", |_| Reply::error(429, 0, "banned"));
    assert_eq!(world.channel().send("x").await.unwrap_err().http().unwrap().status, 429);
}

#[tokio::test]
async fn typing_shows_until_the_guard_is_dropped() {
    let world = common::world(vec![data::guild()]).await;
    world.mock.on("POST", "/channels/{id}/typing", |_| Reply::empty());
    let sent = || world.mock.requests_to("POST", "/channels/{id}/typing").len();
    let channel: discord::MessageableChannel = world.channel().into();
    tokio::time::pause();

    channel.typing().await.unwrap();
    tokio::time::sleep(Duration::from_secs(11)).await;
    assert_eq!(sent(), 1, "only once without a guard");

    let typing = world.channel().typing().await.unwrap();
    tokio::time::sleep(Duration::from_millis(5100)).await;
    tokio::time::resume();
    world.mock.expect("POST", "/channels/{id}/typing").await;
    while sent() < 3 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    drop(typing);
}

#[tokio::test]
async fn history_and_pins() {
    let world = common::world(vec![data::guild()]).await;
    // 250 messages with the IDs 1 to 250.
    world.mock.on("GET", "/channels/{id}/messages", |request| {
        let query = |name: &str| {
            let mut pairs = request.query.split('&').filter_map(|pair| pair.split_once('='));
            pairs.find(|(key, _)| *key == name).and_then(|(_, value)| value.parse::<u64>().ok())
        };
        let limit = query("limit").unwrap();
        let ids: Vec<u64> = if let Some(after) = query("after") {
            (after + 1..=250.min(after + limit)).rev().collect()
        } else if let Some(around) = query("around") {
            (around - limit / 2..=around + limit / 2).rev().collect()
        } else {
            (1..query("before").unwrap_or(251)).rev().take(limit as usize).collect()
        };
        Reply::json(ids.iter().map(|id| data::message(*id, "x")).collect())
    });
    let channel = world.channel();
    let ids = |messages: Vec<Message>| messages.iter().map(|message| message.id).collect::<Vec<_>>();
    let range = |range: std::ops::RangeInclusive<u64>| range.collect::<Vec<_>>();
    let backwards = |range: std::ops::RangeInclusive<u64>| range.rev().collect::<Vec<_>>();

    assert_eq!(ids(channel.history().await.unwrap()), backwards(151..=250));
    assert_eq!(ids(channel.history().limit(None).await.unwrap()), backwards(1..=250));
    assert_eq!(ids(channel.history().limit(120).after(5).await.unwrap()), range(6..=125));
    assert_eq!(ids(channel.history().after(5).before(9).await.unwrap()), range(6..=8));
    assert_eq!(ids(channel.history().limit(2).before(9).after(7).oldest_first(false).await.unwrap()), [8]);
    assert_eq!(ids(channel.history().limit(3).around(100).await.unwrap()), [101, 100, 99]);
    assert!(channel.history().limit(None).around(100).await.is_err());
    assert!(channel.history().limit(102).around(100).await.is_err());
    let mut stream = channel.history().limit(None).stream();
    assert_eq!(stream.next().await.unwrap().unwrap().id, 250);

    world.mock.on("GET", "/channels/{id}/messages/pins", |request| {
        let first = !request.query.contains("before=");
        let ids = if first { 51..=100 } else { 41..=50 };
        let pin = |id| {
            json!({ "pinned_at": format!("2024-01-01T00:{:02}:00+00:00", id % 60), "message": data::message(id, "x") })
        };
        Reply::json(json!({ "items": ids.rev().map(pin).collect::<Vec<_>>(), "has_more": first }))
    });
    let pins = channel.pins().limit(None).await.unwrap();
    assert_eq!(pins[0].pinned_at.unwrap().to_rfc3339(), "2024-01-01T00:40:00+00:00");
    assert_eq!(ids(pins), backwards(41..=100));
    assert_eq!(
        ids(channel.pins().limit(2).oldest_first(true).await.unwrap()).len(),
        50,
        "the mock ignores it"
    );

    world.mock.on("GET", "/channels/{c}/messages/{m}", |_| Reply::json(data::message(77, "found")));
    assert_eq!(world.member().guild.id, channel.guild.id);
    assert_eq!(channel.fetch_message(77).await.unwrap().content, "found");
}

#[tokio::test]
async fn components_of_received_and_edited_messages() {
    let mut world = common::world(vec![data::guild()]).await;
    world.mock.on("GET", "/file.png", |_| Reply::bytes("image"));
    let url = format!("{}/file.png", world.mock.api_base());
    let mut json = data::message(70, "look");
    json["components"] = json!([
        { "type": 12, "items": [{ "media": { "url": url, "width": 5 }, "spoiler": true }] },
        { "type": 12345 },
    ]);
    let message = world.event::<events::Message>("MESSAGE_CREATE", json.clone()).await;
    let first = |message: &Message| match &message.components[..] {
        [discord::Component::MediaGallery(gallery)] => gallery.items[0].clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!((first(&message).media.width, first(&message).spoiler), (Some(5), true));
    assert_eq!(&first(&message).media.read().await.unwrap()[..], b"image");

    json["components"][0]["items"][0]["spoiler"] = json!(false);
    let (before, after) = world.event::<events::MessageEdit>("MESSAGE_UPDATE", json).await;
    assert_eq!((first(&before).spoiler, first(&after).spoiler), (true, false));
    assert_eq!(&first(&after).media.read().await.unwrap()[..], b"image");
}
