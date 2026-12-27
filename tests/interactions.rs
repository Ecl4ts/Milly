//! Answering interactions: every kind of first response, and the message it makes.

mod common;

use std::time::Duration;

use common::{World, world};
use discord::app_commands::{self, Choice, TranslationContext, locale_str};
use discord::prelude::*;
use discord::{
    InteractionCallbackActivityInstance, InteractionCallbackResource, InteractionCallbackResponse,
    InteractionMessage, InteractionResponse, InteractionResponseType, Locale,
};
use discord_mock::{Reply, data};
use serde_json::{Value, json};

const CALLBACK: &str = "/interactions/{id}/{token}/callback";
const ORIGINAL: &str = "/webhooks/{id}/{token}/messages/@original";

/// Starts an interaction of the given kind and gives it to the test.
async fn interaction(world: &mut World, id: u64, kind: u8) -> Interaction {
    let payload = match kind {
        3 => data::button_press(id, &data::message(9000, "press"), "nobody:listens"),
        5 => data::interaction(id, 5, json!({ "custom_id": "nobody:listens", "components": [] })),
        _ => data::interaction(id, kind, json!({ "id": "7", "name": "unknown", "type": 1 })),
    };
    world.event::<events::Interaction>("INTERACTION_CREATE", payload).await
}

/// A sent or edited message with two attachments.
fn original(id: u64) -> Value {
    let file = |id: &str, name: &str| json!({ "id": id, "filename": name, "size": 1, "url": "https://x/a", "proxy_url": "https://x/a" });
    let mut message = data::message(id, "first");
    message["attachments"] = json!([file("61", "a.png"), file("62", "b.png")]);
    message
}

#[tokio::test]
async fn deferring() {
    let mut world = world(vec![data::guild()]).await;
    world.mock.on("POST", CALLBACK, |request| {
        let hidden = request.json()["data"]["flags"] == 64;
        let id = request.path.split('/').nth(2).unwrap();
        Reply::json(json!({ "interaction": {
            "id": id, "type": 2, "response_message_loading": true, "response_message_ephemeral": hidden,
        }}))
    });

    // A command always shows "thinking".
    let command = interaction(&mut world, 1, 2).await;
    let response: &InteractionResponse = &command.response;
    assert!(!response.is_done());
    assert_eq!(response.type_(), None);
    let sent: InteractionCallbackResponse = response.defer().ephemeral(true).await.unwrap().unwrap();
    assert_eq!((sent.id, sent.message_id, sent.activity_id.as_deref()), (1, None, None));
    assert_eq!(sent.type_, InteractionResponseType::DeferredChannelMessage);
    assert!(sent.is_thinking() && sent.is_ephemeral() && sent.resource.is_none());
    assert!(response.is_done());
    assert_eq!(response.type_(), Some(InteractionResponseType::DeferredChannelMessage));
    assert_eq!(world.response(1).await, json!({ "type": 5, "data": { "flags": 64 } }));
    let again = response.send_message("too late").await.unwrap_err();
    assert_eq!(again.to_string(), "This interaction has already been responded to before");

    // A component only does if asked to.
    let button = interaction(&mut world, 2, 3).await;
    let sent = button.response.defer().ephemeral(true).await.unwrap().unwrap();
    assert!(!sent.is_ephemeral());
    assert_eq!(world.response(2).await, json!({ "type": 6 }));
    let modal = interaction(&mut world, 3, 5).await;
    modal.response.defer().thinking(true).await.unwrap();
    assert_eq!(world.response(3).await, json!({ "type": 5 }));

    // There is nothing to defer for autocompletion.
    let typing = interaction(&mut world, 4, 4).await;
    assert!(typing.response.defer().await.unwrap().is_none());
    assert!(!typing.response.is_done());
}

#[tokio::test]
async fn other_first_responses() {
    let mut world = world(vec![data::guild()]).await;

    let typing = interaction(&mut world, 1, 4).await;
    typing.response.autocomplete([Choice::<i64>::new("One", 1), Choice::new("Two", 2)]).await.unwrap();
    let choices = json!([{ "name": "One", "value": 1 }, { "name": "Two", "value": 2 }]);
    assert_eq!(world.response(1).await, json!({ "type": 8, "data": { "choices": choices } }));

    // Only autocompletion takes choices, only a component has a message to edit, only a ping is ponged.
    let command = interaction(&mut world, 2, 2).await;
    let error = command.response.autocomplete([Choice::<i64>::new("One", 1)]).await.unwrap_err();
    assert_eq!(error.to_string(), "cannot respond to this interaction with autocomplete.");
    assert!(command.response.edit_message().content("x").await.unwrap().is_none());
    command.response.pong().await.unwrap();
    assert!(!command.response.is_done());

    let ping = interaction(&mut world, 3, 1).await;
    ping.response.pong().await.unwrap();
    assert_eq!(world.response(3).await, json!({ "type": 1 }));

    let button = interaction(&mut world, 4, 3).await;
    let edit = button.response.edit_message().content("new").attachments([File::from_bytes("abc", "c.txt")]);
    let sent = edit.suppress_embeds(true).await.unwrap().unwrap();
    assert_eq!(sent.type_, InteractionResponseType::MessageUpdate);
    let request = world.mock.expect("POST", CALLBACK).await;
    let body = request.json();
    assert_eq!((&body["type"], &body["data"]["content"]), (&json!(7), &json!("new")));
    assert_eq!(body["data"]["flags"], 4);
    assert_eq!(body["data"]["attachments"], json!([{ "id": 0, "filename": "c.txt" }]));

    #[derive(ui::Items)]
    struct Survey {
        #[item(TextInput::new().label("Name").custom_id("name"))]
        name: TextInput,
    }
    #[ui::modal(title = "Survey", custom_id = "survey")]
    impl Survey {}
    let button = interaction(&mut world, 5, 3).await;
    let sent = button.response.send_modal(Modal::new(Survey::default())).await.unwrap();
    assert_eq!(sent.type_, InteractionResponseType::Modal);
    let body = world.response(5).await;
    assert_eq!((&body["type"], &body["data"]["title"]), (&json!(9), &json!("Survey")));
}

#[tokio::test]
async fn launching_an_activity() {
    let mut world = world(vec![data::guild()]).await;
    world.mock.on("POST", CALLBACK, |_| {
        Reply::json(json!({
            "interaction": { "id": "1", "type": 2, "activity_instance_id": "i-1" },
            "resource": { "type": 12, "activity_instance": { "id": "i-1" } },
        }))
    });
    let command = interaction(&mut world, 1, 2).await;
    let sent: InteractionCallbackResponse = command.response.launch_activity().await.unwrap();
    assert_eq!(sent.type_, InteractionResponseType::LaunchActivity);
    assert_eq!(sent.activity_id.as_deref(), Some("i-1"));
    let Some(InteractionCallbackResource::ActivityInstance(activity)) = sent.resource else { panic!() };
    assert_eq!(activity, InteractionCallbackActivityInstance { id: "i-1".into() });
    assert_eq!(world.response(1).await, json!({ "type": 12 }));
}

#[tokio::test]
async fn the_original_response() {
    let mut world = world(vec![data::guild()]).await;
    world.mock.on("GET", ORIGINAL, |_| Reply::json(original(8000)));
    world.mock.on("PATCH", ORIGINAL, |_| Reply::json(original(8000)));
    world.mock.on("DELETE", ORIGINAL, |_| Reply::empty());
    world.mock.on("POST", CALLBACK, |_| {
        Reply::json(json!({
            "interaction": { "id": "1", "type": 2, "response_message_id": "8000" },
            "resource": { "type": 4, "message": original(8000) },
        }))
    });

    let command = interaction(&mut world, 1, 2).await;
    let sent = command.response.send_message("first").await.unwrap();
    assert_eq!(sent.message_id, Some(8000));
    let Some(InteractionCallbackResource::Message(message)) = sent.resource else { panic!() };
    assert_eq!((message.id, message.content.as_str()), (8000, "first"));

    // Fetched once, then remembered.
    let message: InteractionMessage = command.original_response().await.unwrap();
    command.original_response().await.unwrap();
    assert_eq!(world.mock.requests_to("GET", ORIGINAL).len(), 1);
    assert_eq!(message.id, 8000);
    assert_eq!(message.channel.id(), data::CHANNEL_ID);

    // Everything goes through the webhook of the interaction, which needs no permissions.
    message.edit().content("second").await.unwrap();
    let request = world.mock.expect("PATCH", ORIGINAL).await;
    assert_eq!(request.path, "/webhooks/1000/token-1/messages/@original");
    assert_eq!(request.header("authorization"), None);
    assert_eq!(request.json()["content"], "second");
    message.add_files([File::from_bytes("abc", "c.txt")]).await.unwrap();
    let body = world.mock.expect("PATCH", ORIGINAL).await.json();
    assert_eq!(body["attachments"].as_array().unwrap().len(), 3);
    assert_eq!(body["attachments"][2]["filename"], "c.txt");
    message.remove_attachments(&message.attachments[..1]).await.unwrap();
    let body = world.mock.expect("PATCH", ORIGINAL).await.json();
    assert_eq!(body["attachments"].as_array().unwrap().len(), 1);
    assert_eq!(body["attachments"][0]["id"], "62");

    message.delete().await.unwrap();
    command.delete_original_response().await.unwrap();
    assert_eq!(world.mock.requests_to("DELETE", ORIGINAL).len(), 2);
    message.delete().delay(Duration::from_millis(1)).await.unwrap();
    command.edit_original_response().content("bye").delete_after(Duration::from_millis(1)).await.unwrap();
    while world.mock.requests_to("DELETE", ORIGINAL).len() < 4 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[derive(Clone)]
struct Shout;
impl app_commands::Translator for Shout {
    async fn translate(
        &self,
        string: &locale_str,
        locale: Locale,
        _: &TranslationContext,
    ) -> discord::Result<Option<String>> {
        Ok((locale != Locale::French).then(|| format!("{} ({locale})", string.message.to_uppercase())))
    }
}

#[tokio::test]
async fn what_an_interaction_knows() {
    let mut world = world(vec![data::guild()]).await;
    let mut payload =
        data::interaction(175928847299117063, 2, json!({ "id": "7", "name": "nope", "type": 1 }));
    payload["entitlement_skus"] = json!(["31", "32"]);
    let command: Interaction = world.event::<events::Interaction>("INTERACTION_CREATE", payload).await;
    assert_eq!(command.client().user().id, data::BOT_ID);
    assert_eq!(command.entitlement_sku_ids, [31, 32]);
    assert_eq!(command.guild_locale, Some(Locale::AmericanEnglish));
    assert_eq!(command.expires_at().to_rfc3339(), "2016-04-30T11:33:25.796+00:00");
    assert!(command.is_expired());

    assert_eq!(command.translate("hi").await.unwrap(), None);
    world.bot.tree().set_translator(Shout).await.unwrap();
    assert_eq!(command.translate("hi").await.unwrap().as_deref(), Some("HI (en-GB)"));
    assert_eq!(command.translate("hi").locale(Locale::German).await.unwrap().as_deref(), Some("HI (de)"));
    assert_eq!(command.translate("hi").locale(Locale::French).await.unwrap(), None);
}

#[tokio::test]
async fn a_failed_command_is_marked() {
    #[bot::tree::command]
    async fn fine(interaction: Interaction) {
        interaction.response.send_message("ok").await?;
    }
    #[bot::tree::command]
    async fn broken(_: Interaction) {
        return Err(discord::Error::msg("no"));
    }
    #[bot::tree::error(broken)]
    async fn on_app_command_error(interaction: Interaction) {
        interaction.response.send_message(format!("failed: {}", interaction.command_failed())).await?;
    }
    let mut world = world(vec![data::guild()]).await;
    let used = data::interaction(1, 2, json!({ "id": "7", "name": "broken", "type": 1 }));
    world.gateway.event("INTERACTION_CREATE", used).await;
    assert_eq!(world.response(1).await["data"]["content"], "failed: true");
    let used = data::interaction(2, 2, json!({ "id": "7", "name": "fine", "type": 1 }));
    world.gateway.event("INTERACTION_CREATE", used).await;
    assert_eq!(world.response(2).await["data"]["content"], "ok");
}
