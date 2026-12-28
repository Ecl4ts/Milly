//! Webhooks in a build without the `gateway` feature: `cargo test --no-default-features --test webhook_only`.

use discord::{Client, Intents, Webhook};
use discord_mock::{Mock, Reply, data};

#[tokio::test]
async fn sends_and_edits_without_the_gateway() {
    let mock = Mock::start().await;
    let reply = |request: &discord_mock::Request| {
        Reply::json(data::sent_message(70, &data::CHANNEL_ID.to_string(), &request.json()))
    };
    mock.on("POST", "/webhooks/{id}/{token}", reply);
    mock.on("PATCH", "/webhooks/{id}/{token}/messages/{message}", reply);
    let client = Client::new(Intents::none()).api_base(mock.api_base());
    let hook = Webhook::partial(123456789012345678, "token").client(&client);

    let message = hook.send("one").wait(true).await.unwrap().expect("asked to wait");
    assert_eq!(message.edit().content("two").await.unwrap().content, "two");
}
