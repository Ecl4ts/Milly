//! Sending messages: what ends up in the request.

mod common;

use std::time::Duration;

use discord::prelude::*;
use discord::{
    AllowedMentions, Asset, Attachment, CallMessage, DeletedReferencedMessage, GuildProductPurchase,
    InteractionType, MessageApplication, MessageInteraction, MessageInteractionMetadata, MessageReference,
    MessageReferenceType, MessageSnapshot, MessageType, PartialEmoji, PartialMessage, Poll, PollAnswer,
    PollLayoutType, PollMedia, PurchaseNotification, Reaction, ReactionType, ResolvedMessage,
    RoleSubscriptionInfo,
};
use discord_mock::{Reply, data};
use serde_json::{Value, json};

/// Sends a message event with some fields replaced.
async fn receive(world: &mut common::World, id: u64, fields: Value) -> Message {
    let mut json = data::message(id, "");
    json.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
    world.event::<events::Message>("MESSAGE_CREATE", json).await
}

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

/// The expected texts come from discord.py itself, run on the same messages.
#[tokio::test]
async fn system_messages_read_as_in_discord_py() {
    let cases: Vec<Value> = serde_json::from_str(include_str!("data/system_content.json")).unwrap();
    let mut world = common::world(vec![data::guild()]).await;
    let sent: discord::utils::DateTime = "2024-01-02T03:04:05.678Z".parse().unwrap();
    // The welcome text depends on the millisecond of the ID.
    let id = discord::utils::time_snowflake(sent, false);
    for case in cases {
        let mut fields = case["extra"].clone();
        fields["type"] = case["type"].clone();
        fields["content"] = case["content"].clone();
        fields["mentions"] = json!([data::user(6000, "bob")]);
        let message = receive(&mut world, id, fields).await;
        assert_eq!(message.system_content(), case["expected"].as_str().unwrap(), "{case}");
    }
}

#[tokio::test]
async fn attachments() {
    let mut world = common::world(vec![data::guild()]).await;
    world.mock.on("GET", "/cat.png", |_| Reply::bytes("fresh"));
    world.mock.on("GET", "/proxy/cat.png", |_| Reply::bytes("cached"));
    let base = world.mock.api_base();
    let message = receive(
        &mut world,
        10,
        json!({ "attachments": [{
            "id": "11", "size": 5, "height": 20, "width": 30, "filename": "SPOILER_cat.png",
            "url": format!("{base}/cat.png"), "proxy_url": format!("{base}/proxy/cat.png"),
            "content_type": "image/png", "description": "a cat", "ephemeral": true, "title": "Cat",
            "duration_secs": 1.5, "waveform": "AAEC", "flags": 1 << 2,
        }] }),
    )
    .await;
    let attachment: &Attachment = &message.attachments[0];
    assert_eq!((attachment.id, attachment.size), (11, 5));
    assert_eq!((attachment.height, attachment.width), (Some(20), Some(30)));
    assert_eq!(attachment.filename, "SPOILER_cat.png");
    assert_eq!(attachment.url, format!("{base}/cat.png"));
    assert_eq!(attachment.proxy_url, format!("{base}/proxy/cat.png"));
    assert_eq!(attachment.content_type.as_deref(), Some("image/png"));
    assert_eq!(
        (attachment.description.as_deref(), attachment.title.as_deref()),
        (Some("a cat"), Some("Cat"))
    );
    assert_eq!((attachment.duration, attachment.waveform.as_deref()), (Some(1.5), Some(&[0, 1, 2][..])));
    assert!(attachment.ephemeral && attachment.is_spoiler() && attachment.is_voice_message());
    assert!(attachment.flags().remix);

    assert_eq!(&attachment.read().await.unwrap()[..], b"fresh");
    assert_eq!(&attachment.read().use_cached(true).await.unwrap()[..], b"cached");
    let file: File = attachment.to_file().spoiler(true).await.unwrap();
    assert_eq!((&*file.filename(), file.description.as_deref()), ("SPOILER_cat.png", Some("a cat")));
    let file = attachment.to_file().filename("dog.png").description(None::<String>).await.unwrap();
    assert_eq!((&*file.filename(), file.description.as_deref()), ("dog.png", None));

    let path = std::env::temp_dir().join(format!("discord-attachment-{}", std::process::id()));
    assert_eq!(attachment.save(&path).await.unwrap(), 5);
    assert_eq!(std::fs::read(&path).unwrap(), b"fresh");
    std::fs::remove_file(path).unwrap();
}

#[tokio::test]
async fn mentions_in_messages() {
    let mut guild = data::guild();
    guild["roles"].as_array_mut().unwrap().push(data::role(500100000000000000, "mods", 2, 0));
    let push = |list: &mut Value, value| list.as_array_mut().unwrap().push(value);
    push(&mut guild["channels"], data::channel(400000000000000001, "rules", 0));
    push(&mut guild["members"], data::member(200000000000000001, "alice", &[]));
    let mut world = common::world(vec![guild]).await;
    let content = "<@200000000000000001> <@!600000000000000000> <@600100000000000000> <@&500100000000000000> <#400000000000000001> <#400000000000000001> <#400000000000000002> @everyone";
    let message = receive(
        &mut world,
        10,
        json!({
            "content": content, "mention_roles": ["500100000000000000", "1"], "mention_everyone": true, "tts": true, "position": 7,
            "mentions": [data::user(200000000000000001, "alice"), data::user(600000000000000000, "bob")],
        }),
    )
    .await;
    assert_eq!(message.raw_mentions(), [200000000000000001, 600000000000000000, 600100000000000000]);
    assert_eq!(message.raw_role_mentions(), [500100000000000000]);
    assert_eq!(message.raw_channel_mentions(), [400000000000000001, 400000000000000001, 400000000000000002]);
    let mentions: Vec<MemberOrUser> = message.mentions();
    assert_eq!(mentions.iter().map(|user| user.name.as_str()).collect::<Vec<_>>(), ["alice", "bob"]);
    assert!(matches!(mentions[..], [MemberOrUser::Member(_), MemberOrUser::User(_)]));
    assert_eq!(message.role_mentions().iter().map(|role| role.name.as_str()).collect::<Vec<_>>(), ["mods"]);
    assert_eq!(
        message.channel_mentions().iter().map(|channel| channel.id()).collect::<Vec<_>>(),
        [400000000000000001]
    );
    assert_eq!(
        message.clean_content(),
        "@alice @bob @deleted-user @mods #rules #rules #deleted-channel @\u{200b}everyone"
    );
    assert!(message.tts && message.mention_everyone && !message.is_system() && message.is_forwardable());
    assert_eq!((message.position, message.webhook_id, message.application_id), (Some(7), None, None));

    let message = receive(&mut world, 11, json!({ "type": 6, "webhook_id": "12" })).await;
    assert!(message.is_system() && !message.is_forwardable());
    assert_eq!(message.webhook_id, Some(12));
}

#[tokio::test]
async fn references_and_snapshots() {
    let mut world = common::world(vec![data::guild()]).await;
    let original = receive(&mut world, 10, json!({ "content": "original" })).await;
    let link = json!({ "type": 0, "message_id": "10", "channel_id": "4000", "guild_id": "3000" });
    let reply =
        json!({ "type": 19, "message_reference": link, "referenced_message": data::message(10, "original") });
    let message = receive(&mut world, 11, reply).await;
    let reference: MessageReference = message.reference().unwrap();
    assert_eq!(reference.type_, MessageReferenceType::Reply);
    assert_eq!(
        (reference.message_id, reference.channel_id, reference.guild_id),
        (Some(10), 4000, Some(3000))
    );
    assert_eq!(reference.jump_url(), "https://discord.com/channels/3000/4000/10");
    assert_eq!(reference.cached_message().unwrap(), original);
    let Some(ResolvedMessage::Message(resolved)) = &reference.resolved else { panic!("{reference:?}") };
    assert_eq!(resolved.content, "original");

    let gone = json!({ "type": 19, "message_reference": link, "referenced_message": null });
    let reference = receive(&mut world, 12, gone).await.reference().unwrap();
    let Some(ResolvedMessage::Deleted(deleted)) = reference.resolved else { panic!("{reference:?}") };
    let deleted: DeletedReferencedMessage = deleted;
    assert_eq!((deleted.id(), deleted.channel_id(), deleted.guild_id()), (10, 4000, Some(3000)));

    let made: MessageReference = MessageReference::new(1, 2).guild_id(3).fail_if_not_exists(false);
    assert_eq!(
        made.to_dict(),
        json!({ "type": 0, "message_id": "1", "channel_id": "2", "guild_id": "3", "fail_if_not_exists": false })
    );
    assert_eq!(MessageReference::from_message(&original).message_id, Some(10));
    assert_eq!(original.to_reference().channel_id, 4000);

    let forwarded = json!({
        "message_reference": { "type": 1, "message_id": "10", "channel_id": "4000", "guild_id": "3000" },
        "message_snapshots": [{ "message": {
            "type": 0, "content": "original", "embeds": [], "attachments": [], "components": [],
            "timestamp": original.created_at().to_rfc3339(), "edited_timestamp": null, "flags": 0,
        } }, { "message": {
            "type": 0, "content": "<@100000000000000001> <@&100000000000000002> <#100000000000000003>", "embeds": [{ "type": "rich", "title": "T" }],
            "attachments": [{ "id": "9", "filename": "a.txt", "size": 1, "url": "u", "proxy_url": "p" }],
            "timestamp": "2024-01-01T00:00:00+00:00", "edited_timestamp": "2024-01-02T00:00:00+00:00", "flags": 4,
            "components": [{ "type": 1, "components": [{ "type": 2, "style": 1, "label": "B", "custom_id": "b" }] }],
            "sticker_items": [{ "id": "8", "name": "wave", "format_type": 1 }],
        } }],
    });
    let message = receive(&mut world, 13, forwarded).await;
    assert_eq!(message.reference().unwrap().type_, MessageReferenceType::Forward);
    let snapshots: Vec<MessageSnapshot> = message.message_snapshots();
    assert_eq!(snapshots[0].cached_message().unwrap(), original);
    let snapshot = &snapshots[1];
    assert_eq!(
        (snapshot.type_, snapshot.created_at.to_rfc3339().as_str()),
        (MessageType::Default, "2024-01-01T00:00:00+00:00")
    );
    assert_eq!(snapshot.edited_at().unwrap().to_rfc3339(), "2024-01-02T00:00:00+00:00");
    assert_eq!(snapshot.content, "<@100000000000000001> <@&100000000000000002> <#100000000000000003>");
    assert_eq!(snapshot.raw_mentions(), [100000000000000001]);
    assert_eq!(snapshot.raw_role_mentions(), [100000000000000002]);
    assert_eq!(snapshot.raw_channel_mentions(), [100000000000000003]);
    assert_eq!(snapshot.embeds[0].title.as_deref(), Some("T"));
    assert_eq!((snapshot.attachments[0].filename.as_str(), snapshot.components.len()), ("a.txt", 1));
    assert_eq!(snapshot.stickers()[0].name, "wave");
    assert!(snapshot.flags().suppress_embeds && snapshot.cached_message().is_none());
}

#[tokio::test]
#[allow(deprecated, reason = "discord.py still has Message.interaction")]
async fn messages_from_interactions() {
    let mut world = common::world(vec![data::guild()]).await;
    for id in 10..=12 {
        receive(&mut world, id, json!({})).await;
    }
    let message = receive(
        &mut world,
        20,
        json!({
            "interaction": { "id": "30", "type": 2, "name": "ping", "user": data::user(2000, "alice") },
            "interaction_metadata": {
                "id": "31", "type": 5, "user": data::user(2000, "alice"),
                "authorizing_integration_owners": { "0": "3000", "1": "2000" },
                "original_response_message_id": "10", "interacted_message_id": "11", "target_message_id": "12",
                "target_user": data::user(6000, "bob"),
                "triggering_interaction_metadata": {
                    "id": "32", "type": 3, "user": data::user(6000, "bob"),
                    "authorizing_integration_owners": { "0": "1" },
                },
            },
        }),
    )
    .await;
    let interaction: MessageInteraction = message.interaction().unwrap();
    assert_eq!((interaction.id, interaction.name.as_str()), (30, "ping"));
    assert_eq!((interaction.type_, interaction.user.id), (InteractionType::ApplicationCommand, 2000));
    assert_eq!(interaction.created_at(), discord::utils::snowflake_time(30));

    let metadata: MessageInteractionMetadata = message.interaction_metadata().unwrap();
    assert_eq!((metadata.id, metadata.type_), (31, InteractionType::ModalSubmit));
    assert_eq!(metadata.user.name, "alice");
    assert_eq!(metadata.created_at(), discord::utils::snowflake_time(31));
    assert_eq!(metadata.original_response_message_id, Some(10));
    assert_eq!(metadata.original_response_message().unwrap().id, 10);
    assert_eq!(metadata.interacted_message_id, Some(11));
    assert_eq!(metadata.interacted_message().unwrap().id, 11);
    assert_eq!(metadata.target_message_id, Some(12));
    assert_eq!(metadata.target_message().unwrap().id, 12);
    assert_eq!(metadata.target_user.as_ref().unwrap().name, "bob");
    assert!(metadata.is_guild_integration() && metadata.is_user_integration());
    let modal = metadata.modal_interaction.as_ref().unwrap();
    assert_eq!((modal.id, modal.type_), (32, InteractionType::Component));
    assert!(!modal.is_guild_integration() && !modal.is_user_integration());
}

#[tokio::test]
async fn special_parts_of_messages() {
    let mut world = common::world(vec![data::guild()]).await;
    let start = discord::utils::snowflake_time(10);
    let end = start + Duration::from_secs(90);
    let message = receive(
        &mut world,
        10,
        json!({
            "activity": { "type": 1, "party_id": "p" },
            "application": { "id": "40", "name": "Game", "description": "Fun", "icon": "abc", "cover_image": "def" },
            "role_subscription_data": {
                "role_subscription_listing_id": "41", "tier_name": "Gold", "total_months_subscribed": 2, "is_renewal": true,
            },
            "purchase_notification": { "type": 0, "guild_product_purchase": { "listing_id": "42", "product_name": "Mug" } },
            "call": { "participants": ["2000", "1000"], "ended_timestamp": end.to_rfc3339() },
        }),
    )
    .await;
    let activity = message.activity.as_ref().unwrap();
    assert_eq!((activity.type_, activity.party_id.as_deref()), (1, Some("p")));

    let application: &MessageApplication = message.application.as_ref().unwrap();
    assert_eq!(
        (application.id, application.name.as_str(), application.description.as_str()),
        (40, "Game", "Fun")
    );
    let (icon, cover): (Asset, Asset) = (application.icon().unwrap(), application.cover().unwrap());
    assert_eq!(icon.url(), "https://cdn.discordapp.com/app-icons/40/abc.png?size=1024");
    assert_eq!(cover.url(), "https://cdn.discordapp.com/app-icons/40/def.png?size=1024");

    let role: &RoleSubscriptionInfo = message.role_subscription.as_ref().unwrap();
    assert_eq!((role.role_subscription_listing_id, role.tier_name.as_str()), (41, "Gold"));
    assert_eq!((role.total_months_subscribed, role.is_renewal), (2, true));

    let purchase: &PurchaseNotification = message.purchase_notification.as_ref().unwrap();
    let product: &GuildProductPurchase = purchase.guild_product_purchase.as_ref().unwrap();
    assert_eq!((product.listing_id, product.product_name.as_str()), (42, "Mug"));

    let call: CallMessage = message.call().unwrap();
    assert_eq!((call.is_ended(), call.duration().as_secs()), (true, 90));
    assert_eq!(call.ended_timestamp.unwrap().timestamp(), end.timestamp());
    assert_eq!(call.participants.iter().map(|user| user.id).collect::<Vec<_>>(), [2000, 1000]);
    assert!(!message.is_forwardable(), "calls cannot be forwarded");
}

#[tokio::test]
async fn requests_on_partial_messages() {
    let world = common::world(vec![data::guild()]).await;
    let channel = world.channel();
    let message: PartialMessage = channel.get_partial_message(50);
    assert_eq!((message.id, message.guild.as_ref().unwrap().id), (50, 3000));
    assert_eq!(message.channel.id(), 4000);
    assert_eq!(message.jump_url(), "https://discord.com/channels/3000/4000/50");
    assert_eq!(message.created_at(), discord::utils::snowflake_time(50));
    assert_eq!(message.to_reference().message_id, Some(50));
    use discord::ToMessageReference as _;
    assert_eq!(message.to_message_reference_dict()["message_id"], "50");

    for (method, path) in [
        ("POST", "/channels/{c}/messages/{m}/crosspost"),
        ("PUT", "/channels/{c}/messages/pins/{m}"),
        ("DELETE", "/channels/{c}/messages/pins/{m}"),
        ("DELETE", "/channels/{c}/messages/{m}/reactions"),
        ("DELETE", "/channels/{c}/messages/{m}/reactions/{e}"),
        ("DELETE", "/channels/{c}/messages/{m}/reactions/{e}/{u}"),
        ("PUT", "/channels/{c}/messages/{m}/reactions/{e}/{u}"),
        ("DELETE", "/channels/{c}/messages/{m}"),
    ] {
        world.mock.on(method, path, |_| Reply::empty());
    }
    message.publish().await.unwrap();
    assert_eq!(
        world.mock.expect("POST", "/channels/{c}/messages/{m}/crosspost").await.path,
        "/channels/4000/messages/50/crosspost"
    );
    message.pin().reason("good").await.unwrap();
    assert_eq!(
        world.mock.expect("PUT", "/channels/{c}/messages/pins/{m}").await.header("x-audit-log-reason"),
        Some("good")
    );
    message.unpin().await.unwrap();
    world.mock.expect("DELETE", "/channels/{c}/messages/pins/{m}").await;
    message.add_reaction("👍").await.unwrap();
    world.mock.expect("PUT", "/channels/{c}/messages/{m}/reactions/{e}/{u}").await;
    message.remove_reaction("👍", world.member()).await.unwrap();
    assert!(
        world
            .mock
            .expect("DELETE", "/channels/{c}/messages/{m}/reactions/{e}/{u}")
            .await
            .path
            .ends_with("/2000")
    );
    message.clear_reaction("👍").await.unwrap();
    world.mock.expect("DELETE", "/channels/{c}/messages/{m}/reactions/{e}").await;
    message.clear_reactions().await.unwrap();
    world.mock.expect("DELETE", "/channels/{c}/messages/{m}/reactions").await;

    message.forward(&channel).await.unwrap();
    let sent = world.mock.expect("POST", "/channels/{c}/messages").await.json();
    assert_eq!(
        (&sent["message_reference"]["type"], &sent["message_reference"]["message_id"]),
        (&json!(1), &json!("50"))
    );

    let thread = json!({
        "id": "50", "parent_id": "4000", "guild_id": "3000", "owner_id": "1000", "name": "talk", "type": 11,
        "message_count": 0, "member_count": 1, "thread_metadata": {
            "archived": false, "auto_archive_duration": 60, "archive_timestamp": "2024-01-01T00:00:00+00:00", "locked": false,
        },
    });
    let created = thread.clone();
    world.mock.on("POST", "/channels/{c}/messages/{m}/threads", move |_| Reply::json(created.clone()));
    let made: Thread =
        message.create_thread("talk").auto_archive_duration(60).slowmode_delay(5).await.unwrap();
    let asked = world.mock.expect("POST", "/channels/{c}/messages/{m}/threads").await.json();
    assert_eq!(asked, json!({ "name": "talk", "auto_archive_duration": 60, "rate_limit_per_user": 5 }));
    assert_eq!((made.id, message.thread()), (50, None));
    world.mock.on("GET", "/channels/{c}", move |_| Reply::json(thread.clone()));
    assert_eq!(message.fetch_thread().await.unwrap().name, "talk");

    world.mock.on("GET", "/channels/{c}/messages/{m}", |_| Reply::json(data::message(50, "whole")));
    assert_eq!(message.fetch().await.unwrap().content, "whole");
    message.delete().await.unwrap();
    world.mock.expect("DELETE", "/channels/{c}/messages/{m}").await;
}

#[tokio::test]
async fn reactions_of_messages() {
    let mut world = common::world(vec![data::guild()]).await;
    let message = receive(
        &mut world,
        10,
        json!({ "reactions": [{
            "emoji": { "id": null, "name": "👍" }, "count": 3, "me": true, "me_burst": true,
            "count_details": { "normal": 1, "burst": 2 },
        }] }),
    )
    .await;
    let reaction: Reaction = message.reactions().remove(0);
    assert_eq!((reaction.count, reaction.normal_count, reaction.burst_count), (3, 1, 2));
    assert!(reaction.me && reaction.me_burst && !reaction.is_custom_emoji());
    assert_eq!((reaction.emoji.to_string(), reaction.message.id), ("👍".to_owned(), 10));

    world.mock.on("GET", "/channels/{c}/messages/{m}/reactions/{e}", |_| {
        Reply::json(json!([data::user(2000, "alice"), data::user(6000, "bob"), data::user(6001, "carol")]))
    });
    let users: Vec<MemberOrUser> = reaction.users().type_(ReactionType::Burst).await.unwrap();
    assert_eq!(users.len(), 3);
    assert!(users.iter().any(|user| matches!(user, MemberOrUser::Member(member) if member.id == 2000)));
    let query = world.mock.expect("GET", "/channels/{c}/messages/{m}/reactions/{e}").await.query;
    assert!(query.contains("limit=3") && query.contains("type=1"), "{query}");

    world.mock.on("DELETE", "/channels/{c}/messages/{m}/reactions/{e}/{u}", |_| Reply::empty());
    world.mock.on("DELETE", "/channels/{c}/messages/{m}/reactions/{e}", |_| Reply::empty());
    reaction.remove(world.member()).await.unwrap();
    assert!(
        world
            .mock
            .expect("DELETE", "/channels/{c}/messages/{m}/reactions/{e}/{u}")
            .await
            .path
            .ends_with("/2000")
    );
    reaction.clear().await.unwrap();
    world.mock.expect("DELETE", "/channels/{c}/messages/{m}/reactions/{e}").await;
}

#[tokio::test]
async fn polls_of_messages() {
    let mut world = common::world(vec![data::guild()]).await;
    let made: Poll =
        Poll::new("Tea?", Duration::from_secs(7200)).layout_type(PollLayoutType::Default).add_answer("Yes");
    assert_eq!((made.duration, made.question()), (Duration::from_secs(7200), "Tea?"));
    let media: PollMedia = PollMedia::new("Tea").emoji(PartialEmoji::new("🍵"));
    assert_eq!(media.text, "Tea");
    assert_eq!(media.to_dict()["text"], "Tea");

    let poll = json!({
        "question": { "text": "Tea?" }, "expiry": "2024-01-03T00:00:00+00:00", "allow_multiselect": false, "layout_type": 1,
        "answers": [
            { "answer_id": 1, "poll_media": { "text": "Yes", "emoji": { "id": null, "name": "🍵" } } },
            { "answer_id": 2, "poll_media": { "text": "No" } },
        ],
        "results": { "is_finalized": true, "answer_counts": [
            { "id": 1, "count": 2, "me_voted": true }, { "id": 2, "count": 1, "me_voted": false },
        ] },
    });
    let message = receive(&mut world, 10, json!({ "poll": poll })).await;
    assert!(!message.is_forwardable(), "polls cannot be forwarded");
    let mut poll: Poll = message.poll().unwrap();
    assert!(poll.is_finalised() && poll.is_finalized());
    assert_eq!(poll.total_votes(), 3);
    let answer: PollAnswer = poll.get_answer(1).unwrap();
    assert_eq!((answer.id, answer.text(), answer.media.text.as_str()), (1, "Yes", "Yes"));
    assert_eq!((answer.vote_count(), answer.self_voted, answer.poll().question()), (2, true, "Tea?"));
    assert_eq!(answer.emoji().unwrap().name, "🍵");
    assert!(poll.get_answer(3).is_none());
    assert_eq!(poll.victor_answer().map(|answer| answer.id), poll.victor_answer_id());

    world.mock.on("GET", "/channels/{c}/polls/{m}/answers/{a}", |_| {
        Reply::json(json!({ "users": [data::user(2000, "alice"), data::user(6000, "bob")] }))
    });
    assert_eq!(answer.voters().await.unwrap().len(), 2);

    let mut ended = data::message(10, "");
    ended["poll"] =
        json!({ "question": { "text": "Tea?" }, "answers": [], "expiry": null, "layout_type": 1 });
    world.mock.on("POST", "/channels/{c}/polls/{m}/expire", move |_| Reply::json(ended.clone()));
    poll.end().await.unwrap();
    assert_eq!(
        world.mock.expect("POST", "/channels/{c}/polls/{m}/expire").await.path,
        "/channels/4000/polls/10/expire"
    );
    assert_eq!(message.end_poll().await.unwrap().id, 10);
}
