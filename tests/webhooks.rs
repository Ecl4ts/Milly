//! Webhooks with and without a bot, and what a bot sells.

mod common;

use std::time::Duration;

use common::world;
use discord::prelude::*;
use discord::{
    Asset, AuditLogAction, Client, EntitlementOwnerType, EntitlementType, Error, File, Intents, Object,
    PartialWebhookChannel, PartialWebhookGuild, SubscriptionStatus, Webhook, WebhookMessage, WebhookType,
};
use discord_mock::{Mock, Reply, data};
use serde_json::{Value, json};

const ID: u64 = 123456789012345678;
const TOKEN: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_.x";
const WITH_TOKEN: &str = "/webhooks/{id}/{token}";
const MESSAGE: &str = "/webhooks/{id}/{token}/messages/{message}";

/// A parameter of the query, or nothing if it was not sent.
fn param(request: &discord_mock::Request, name: &str) -> String {
    let mut pairs = request.query.split('&').filter_map(|pair| pair.split_once('='));
    pairs.find(|(key, _)| *key == name).map(|(_, value)| value.to_owned()).unwrap_or_default()
}

fn webhook() -> Value {
    json!({
        "id": ID.to_string(), "type": 1, "guild_id": data::GUILD_ID.to_string(),
        "channel_id": data::CHANNEL_ID.to_string(), "name": "Hook", "avatar": null, "token": TOKEN,
        "application_id": null, "user": data::user(data::USER_ID, "alice"),
    })
}

/// A client that is not logged in and only lends its connection.
fn offline(mock: &Mock) -> Client {
    Client::new(Intents::none()).api_base(mock.api_base())
}

fn partial(mock: &Mock) -> Webhook {
    let url = format!("https://discord.com/api/webhooks/{ID}/{TOKEN}");
    Webhook::from_url(&url).unwrap().client(&offline(mock))
}

#[test]
fn urls() {
    let url = format!("https://discord.com/api/webhooks/{ID}/{TOKEN}");
    let hook = Webhook::from_url(&url).unwrap();
    assert_eq!((hook.id, hook.token.as_deref(), hook.url()), (ID, Some(TOKEN), url.clone()));
    assert_eq!(hook.type_, WebhookType::Incoming);
    assert!(hook.is_partial() && !hook.is_authenticated());
    assert!(hook.guild().is_none() && hook.channel().is_none() && hook.avatar().is_none());
    assert_eq!(hook.display_avatar().url(), hook.default_avatar().url());
    assert!(!format!("{hook:?}").contains(TOKEN));
    assert!(Webhook::from_url(&url.replace("discord.com", "canary.discordapp.com")).is_ok());
    for bad in
        ["", "https://example.com/api/webhooks/1/x", &url[..70], &url.replace("discord.com", "evil.com")]
    {
        assert_eq!(Webhook::from_url(bad).unwrap_err().to_string(), "Invalid webhook URL given.");
    }
}

#[tokio::test]
async fn sending_without_a_bot() {
    let mock = Mock::start().await;
    let reply = |request: &discord_mock::Request| {
        Reply::json(data::sent_message(70, &data::CHANNEL_ID.to_string(), &request.json()))
    };
    mock.on("POST", WITH_TOKEN, reply);
    mock.on("PATCH", MESSAGE, reply);
    mock.on("GET", MESSAGE, reply_message);
    mock.on("DELETE", MESSAGE, |_| Reply::empty());
    let hook = partial(&mock);

    assert!(hook.send("one").username("Foo").avatar_url("https://a.b/c.png").await.unwrap().is_none());
    let sent = mock.requests_to("POST", WITH_TOKEN).pop().unwrap();
    assert_eq!((param(&sent, "wait").as_str(), param(&sent, "with_components").as_str()), ("0", "0"));
    assert_eq!(sent.json()["username"], "Foo");
    assert_eq!(sent.json()["avatar_url"], "https://a.b/c.png");
    assert!(sent.header("authorization").is_none());

    let message: WebhookMessage = hook.send("two").wait(true).thread(Object::new(55)).await.unwrap().unwrap();
    let sent = mock.requests_to("POST", WITH_TOKEN).pop().unwrap();
    assert_eq!((param(&sent, "wait").as_str(), param(&sent, "thread_id").as_str()), ("1", "55"));
    assert_eq!((message.id, message.content.as_str()), (70, "two"));

    // The thread is remembered.
    let edited = message.edit().content("three").await.unwrap();
    let request = mock.requests_to("PATCH", MESSAGE).pop().unwrap();
    assert_eq!((edited.content.as_str(), param(&request, "thread_id").as_str()), ("three", "55"));
    let _ = message.add_files([File::from_bytes("hi", "a.txt")]).await.unwrap();
    assert_eq!(mock.requests_to("PATCH", MESSAGE).pop().unwrap().parts().len(), 2);
    message.remove_attachments([]).await.unwrap();
    message.delete().await.unwrap();
    assert_eq!(param(&mock.requests_to("DELETE", MESSAGE).pop().unwrap(), "thread_id"), "55");
    message.delete().delay(Duration::from_millis(1)).await.unwrap();
    mock.expect("DELETE", MESSAGE).await;

    assert_eq!(hook.fetch_message(71).await.unwrap().content, "fetched");
    hook.edit_message(71).content(None).thread(Object::new(9)).await.unwrap();
    assert_eq!(mock.requests_to("PATCH", MESSAGE).pop().unwrap().json()["content"], Value::Null);
    hook.delete_message(71).await.unwrap();

    let forum = hook.send("post").thread_name("Title").applied_tags([Object::new(4)]);
    forum.suppress_embeds(true).silent(true).await.unwrap();
    let body = mock.requests_to("POST", WITH_TOKEN).pop().unwrap().json();
    assert_eq!((&body["thread_name"], &body["flags"]), (&json!("Title"), &json!(4 | 4096)));
}

fn reply_message(_: &discord_mock::Request) -> Reply {
    Reply::json(data::message(71, "fetched"))
}

#[tokio::test]
async fn mistakes() {
    let mock = Mock::start().await;
    let hook = partial(&mock);
    let error = hook.send("x").ephemeral(true).await.unwrap_err();
    assert_eq!(error.to_string(), "ephemeral messages can only be sent from application webhooks");
    let error = hook.send("x").thread(Object::new(1)).thread_name("y").await.unwrap_err();
    assert_eq!(error.to_string(), "Cannot mix thread_name and thread keyword arguments.");
    let error = hook.edit().channel(Object::new(1)).await.unwrap_err();
    assert_eq!(error.to_string(), "Editing channel requires authenticated webhook");
    assert!(mock.requests().is_empty());
}

#[tokio::test]
async fn managing() {
    let world = world(vec![data::guild()]).await;
    let mock = &world.mock;
    mock.on("POST", "/channels/{id}/webhooks", |_| Reply::json(webhook()));
    mock.on("GET", "/channels/{id}/webhooks", |_| Reply::json(json!([webhook()])));
    mock.on("GET", "/guilds/{id}/webhooks", |_| Reply::json(json!([webhook()])));
    mock.on("PATCH", "/webhooks/{id}", |request| {
        let mut data = webhook();
        data["name"] = request.json()["name"].clone();
        Reply::json(data)
    });
    mock.on("GET", "/webhooks/{id}", |_| Reply::json(webhook()));
    mock.on("DELETE", WITH_TOKEN, |_| Reply::empty());

    let channel = world.channel();
    let hook = channel.create_webhook("Hook").reason("why").await.unwrap();
    let request = mock.requests_to("POST", "/channels/{id}/webhooks").pop().unwrap();
    assert_eq!(
        (request.json(), request.header("x-audit-log-reason")),
        (json!({ "name": "Hook" }), Some("why"))
    );
    assert!(hook.is_authenticated() && !hook.is_partial());
    assert_eq!(hook.user.as_ref().unwrap().name, "alice");
    assert_eq!(hook.guild().unwrap().id, data::GUILD_ID);
    assert_eq!(hook.channel().unwrap().id(), channel.id);
    assert_eq!(channel.webhooks().await.unwrap(), std::slice::from_ref(&hook));
    assert_eq!(world.guild().webhooks().await.unwrap(), std::slice::from_ref(&hook));

    let edited = hook.edit().name("New").avatar(None).channel(Object::new(5)).await.unwrap();
    let request = mock.requests_to("PATCH", "/webhooks/{id}").pop().unwrap();
    assert_eq!(request.json(), json!({ "name": "New", "avatar": null, "channel_id": "5" }));
    assert_eq!(request.header("authorization"), Some("Bot token"));
    assert_eq!(edited.name.as_deref(), Some("New"));
    assert!(edited.fetch().await.unwrap().is_authenticated());
    hook.delete().prefer_auth(false).await.unwrap();
    assert!(mock.requests_to("DELETE", WITH_TOKEN)[0].header("authorization").is_none());

    // The token of another bot.
    let other = partial(mock).bot_token("other");
    other.fetch().await.unwrap();
    assert_eq!(
        mock.requests_to("GET", "/webhooks/{id}").pop().unwrap().header("authorization"),
        Some("Bot other")
    );

    // Audit logs contain webhooks too.
    mock.on("GET", "/guilds/{id}/audit-logs", |_| {
        Reply::json(json!({
            "webhooks": [webhook()], "users": [],
            "audit_log_entries": [{ "id": "1", "action_type": 50, "target_id": ID.to_string(), "user_id": null }],
        }))
    });
    let entry = world.guild().audit_logs().limit(1).await.unwrap().remove(0);
    assert_eq!(entry.action, AuditLogAction::WebhookCreate);
    assert!(format!("{:?}", entry.target()).contains("Hook"));
}

#[tokio::test]
async fn following_a_news_channel() {
    let mut guild = data::guild();
    guild["channels"].as_array_mut().unwrap().push(data::channel(4040, "news", 5));
    let world = world(vec![guild]).await;
    world.mock.on("POST", "/channels/{id}/followers", |_| {
        Reply::json(json!({ "channel_id": "4040", "webhook_id": "8" }))
    });
    let Some(Channel::Text(news)) = world.bot.get_channel(4040) else { panic!("no news") };
    let hook = news.follow(&world.channel()).await.unwrap();
    assert_eq!((hook.id, hook.type_), (8, WebhookType::ChannelFollower));
    assert_eq!(hook.name.as_deref(), Some("Mock Guild #general"));
    assert_eq!(hook.user.as_ref().unwrap().id, data::BOT_ID);
    let request = world.mock.requests_to("POST", "/channels/{id}/followers").remove(0);
    assert_eq!(request.json(), json!({ "webhook_channel_id": data::CHANNEL_ID.to_string() }));
    let error = world.channel().follow(&news).await.unwrap_err();
    assert_eq!(error.to_string(), "The channel must be a news channel.");
    assert!(matches!(hook.send("x").await, Err(Error::ValueError(_))));
}

#[tokio::test]
async fn followup_and_entitlements_of_an_interaction() {
    let mut world = world(vec![data::guild()]).await;
    world.mock.on("POST", WITH_TOKEN, |request| {
        Reply::json(data::sent_message(72, &data::CHANNEL_ID.to_string(), &request.json()))
    });
    let mut event = data::interaction(600, 2, json!({ "id": "1", "name": "x", "type": 1 }));
    event["entitlements"] = json!([entitlement(1)]);
    let interaction = world.event::<events::Interaction>("INTERACTION_CREATE", event).await;
    assert_eq!(interaction.entitlements[0].user().unwrap().name, "alice");
    let message = interaction.followup().send("later").ephemeral(true).await.unwrap().unwrap();
    let request = world.mock.requests_to("POST", "/webhooks/{id}/token-600").remove(0);
    assert_eq!((param(&request, "wait").as_str(), &request.json()["flags"]), ("1", &json!(64)));
    assert_eq!(message.id, 72);
}

fn entitlement(id: u64) -> Value {
    json!({
        "id": id.to_string(), "sku_id": "30", "application_id": data::BOT_ID.to_string(), "type": 8,
        "user_id": data::USER_ID.to_string(), "guild_id": data::GUILD_ID.to_string(), "deleted": false,
        "starts_at": "2020-01-01T00:00:00+00:00", "ends_at": "2021-01-01T00:00:00+00:00", "consumed": false,
    })
}

#[tokio::test]
async fn premium_apps() {
    const ENTITLEMENTS: &str = "/applications/{id}/entitlements";
    let world = world(vec![data::guild()]).await;
    let mock = &world.mock;
    mock.on("GET", "/applications/{id}/skus", |_| {
        Reply::json(json!([{
            "id": "30", "type": 5, "application_id": data::BOT_ID.to_string(), "name": "Gold", "slug": "gold",
            "flags": 256,
        }]))
    });
    let sku = world.bot.fetch_skus().await.unwrap().remove(0);
    assert_eq!((sku.name.as_str(), sku.slug.as_str()), ("Gold", "gold"));
    assert!(sku.flags().user_subscription);

    let subscription = |id: u64| {
        json!({
            "id": id.to_string(), "user_id": data::USER_ID.to_string(), "sku_ids": ["30"],
            "entitlement_ids": ["1"], "renewal_sku_ids": null, "status": 1, "canceled_at": null,
            "current_period_start": "2024-01-01T00:00:00+00:00", "current_period_end": "2024-02-01T00:00:00+00:00",
        })
    };
    mock.on("GET", "/skus/{id}/subscriptions/{subscription}", move |_| Reply::json(subscription(5)));
    mock.on("GET", "/skus/{id}/subscriptions", move |_| Reply::json(json!([subscription(6)])));
    let one = sku.fetch_subscription(5).await.unwrap();
    assert_eq!((one.status, one.user().unwrap().id), (SubscriptionStatus::Ending, data::USER_ID));
    assert!(one.renewal_sku_ids.is_empty());
    assert_eq!(sku.subscriptions(world.member()).await.unwrap()[0].id, 6);
    let request = mock.requests_to("GET", "/skus/{id}/subscriptions").remove(0);
    assert_eq!((param(&request, "limit").as_str(), param(&request, "user_id").as_str()), ("50", "2000"));
    let both = sku.subscriptions(Object::new(1)).before(Object::new(1)).after(Object::new(2)).await;
    assert!(matches!(both, Err(Error::TypeError(_))));

    // Two pages, going up.
    mock.on("GET", ENTITLEMENTS, |request| {
        let after: u64 = param(request, "after").parse().unwrap_or(0);
        let limit: u64 = param(request, "limit").parse().unwrap();
        Reply::json((after + 1..=after + limit).map(entitlement).collect())
    });
    let all = world.bot.entitlements().limit(150).skus([Object::new(30)]).exclude_ended(true).await.unwrap();
    assert_eq!((all.len(), all[149].id), (150, 150));
    assert_eq!((all[0].type_, all[0].is_expired()), (EntitlementType::ApplicationSubscription, true));
    assert_eq!(all[0].guild().unwrap().id, data::GUILD_ID);
    let pages = mock.requests_to("GET", ENTITLEMENTS);
    assert_eq!((param(&pages[1], "after").as_str(), param(&pages[1], "limit").as_str()), ("100", "50"));
    assert_eq!(
        (param(&pages[0], "sku_ids").as_str(), param(&pages[0], "exclude_deleted").as_str()),
        ("30", "1")
    );

    mock.on("GET", "/applications/{id}/entitlements/{entitlement}", |_| Reply::json(entitlement(7)));
    mock.on("DELETE", "/applications/{id}/entitlements/{entitlement}", |_| Reply::empty());
    mock.on("POST", "/applications/{id}/entitlements/{entitlement}/consume", |_| Reply::empty());
    mock.on("POST", ENTITLEMENTS, |_| Reply::json(entitlement(8)));
    let one = world.bot.fetch_entitlement(7).await.unwrap();
    one.consume().await.unwrap();
    one.delete().await.unwrap();
    world.bot.create_entitlement(&sku, world.guild(), EntitlementOwnerType::Guild).await.unwrap();
    let body = mock.requests_to("POST", ENTITLEMENTS).remove(0).json();
    assert_eq!(body, json!({ "sku_id": "30", "owner_id": "3000", "owner_type": 1 }));

    let offline = Client::new(Intents::none());
    assert!(matches!(offline.entitlements().await, Err(Error::MissingApplicationID)));
}

#[cfg(feature = "blocking")]
#[test]
fn without_async() {
    use discord::{SyncWebhook, SyncWebhookMessage};
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let mock = runtime.block_on(Mock::start());
    mock.on("POST", WITH_TOKEN, |request| Reply::json(data::sent_message(70, "1", &request.json())));
    mock.on("DELETE", MESSAGE, |_| Reply::empty());
    let hook: SyncWebhook = partial(&mock);
    let message: SyncWebhookMessage = hook.send("hi").wait(true).call().unwrap().unwrap();
    assert_eq!(message.content, "hi");
    message.delete().call().unwrap();
    // Blocking the thread of a runtime would freeze everything on it.
    let error = runtime.block_on(async { message.delete().call().unwrap_err() });
    assert!(error.to_string().contains(".await"));
}

#[tokio::test]
async fn follower_webhooks_know_their_source() {
    let mock = Mock::start().await;
    mock.on("GET", WITH_TOKEN, |_| {
        let mut hook = webhook();
        hook["type"] = json!(2);
        hook["source_guild"] = json!({ "id": "9", "name": "News", "icon": "abc" });
        hook["source_channel"] = json!({ "id": "10", "name": "updates" });
        Reply::json(hook)
    });
    let hook: Webhook = partial(&mock).fetch().await.unwrap();
    assert_eq!((hook.guild_id, hook.channel_id), (Some(data::GUILD_ID), Some(data::CHANNEL_ID)));
    assert_eq!(hook.created_at(), discord::utils::snowflake_time(ID));
    let guild: PartialWebhookGuild = hook.source_guild.clone().unwrap();
    let icon: Asset = guild.icon().unwrap();
    assert_eq!((guild.id(), guild.name.as_str()), (9, "News"));
    assert!(icon.url().contains("/icons/9/abc"));
    let channel: PartialWebhookChannel = hook.source_channel.clone().unwrap();
    assert_eq!((channel.id(), channel.name.as_str(), channel.mention().as_str()), (10, "updates", "<#10>"));
}
