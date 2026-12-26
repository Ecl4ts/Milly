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
