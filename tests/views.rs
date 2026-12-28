//! Views: buttons, timeouts, checks, errors, and callbacks that wait for each other.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use discord::prelude::*;
use discord::ui::Item;
use discord_mock::data;
use serde_json::json;

const SOON: Duration = Duration::from_secs(10);

#[derive(Default)]
struct Confirm {
    value: Option<bool>,
}

#[ui::view(timeout = 60)]
impl Confirm {
    #[ui::button(label = "Confirm", style = ButtonStyle::Green)]
    async fn confirm(&mut self, interaction: Interaction, button: Button) {
        interaction.response.send_message("Confirmed").await?;
        self.value = Some(true);
        self.stop();
    }
}

#[tokio::test]
async fn a_button_changes_the_state_and_ends_the_view() {
    let mut world = common::world(vec![data::guild()]).await;
    let view = View::new(Confirm::default());
    assert_eq!(view.timeout(), Some(Duration::from_secs(60)));
    world.channel().send("Are you sure?").view(&view).await.unwrap();
    let sent = world.mock.expect("POST", "/channels/{id}/messages").await.json();
    let id = view.children()[0].custom_id().unwrap();
    let button = json!({ "type": 2, "style": 3, "label": "Confirm", "disabled": false, "custom_id": id });
    assert_eq!(sent["components"], json!([{ "type": 1, "components": [button] }]));
    assert!(view.is_dispatching() && !view.is_finished() && !view.is_persistent());

    world.press(1, "Confirm").await;
    assert!(!tokio::time::timeout(SOON, view.wait()).await.expect("the view did not end"));
    assert_eq!(view.state().await.value, Some(true));
    let expected = json!({ "type": 4, "data": { "content": "Confirmed", "tts": false } });
    assert_eq!(world.response(1).await, expected);
    assert!(view.is_finished() && !view.is_dispatching());
}

struct Counter {
    clicks: u32,
    timeouts: Arc<AtomicU32>,
    errors: Arc<AtomicU32>,
}

#[ui::view(timeout = 0.4)]
impl Counter {
    #[ui::button(label = "0", custom_id = "count", row = 1)]
    async fn count(&mut self, interaction: Interaction, button: Button) {
        self.clicks += 1;
        button.set_label(self.clicks.to_string());
        button.set_disabled(self.clicks > 1);
        interaction.response.edit_message().view(self.view()).await?;
    }

    #[ui::button(label = "Fail")]
    async fn fail(&self) {
        return Err(discord::Error::msg("broken"));
    }

    async fn interaction_check(&self, interaction: Interaction) -> bool {
        interaction.id != 13
    }

    async fn on_error(&self, interaction: Interaction, error: discord::Error, item: Item) {
        assert_eq!((error.to_string().as_str(), item.name()), ("broken", Some("fail")));
        self.errors.fetch_add(1, Ordering::SeqCst);
        interaction.response.send_message("Sorry").ephemeral(true).await?;
    }

    async fn on_timeout(&mut self) {
        self.timeouts.fetch_add(1, Ordering::SeqCst);
        self.clicks = 100;
    }
}

#[tokio::test]
async fn hooks_edits_and_timeouts() {
    let mut world = common::world(vec![data::guild()]).await;
    let (timeouts, errors) = (Arc::<AtomicU32>::default(), Arc::<AtomicU32>::default());
    let view = View::new(Counter { clicks: 0, timeouts: timeouts.clone(), errors: errors.clone() });
    world.channel().send("x").view(&view).await.unwrap();

    world.press(13, "0").await; // refused by the check
    world.press(1, "0").await;
    let response = world.response(1).await;
    assert_eq!(response["type"], 7);
    let button = &response["data"]["components"][1]["components"][0];
    assert_eq!((&button["label"], &button["custom_id"]), (&json!("1"), &json!("count")));
    assert_eq!(view.state().await.clicks, 1);

    world.press(2, "Fail").await;
    let response = world.response(2).await;
    assert_eq!(response["data"], json!({ "content": "Sorry", "flags": 64, "tts": false }));
    assert_eq!(errors.load(Ordering::SeqCst), 1);

    assert!(tokio::time::timeout(SOON, view.wait()).await.expect("the view did not time out"));
    tokio::time::timeout(SOON, async {
        while view.state().await.clicks != 100 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("on_timeout did not run");
    assert_eq!(timeouts.load(Ordering::SeqCst), 1);
}

#[derive(Default)]
struct Slow {
    log: Vec<&'static str>,
}

#[ui::view(timeout = None)]
impl Slow {
    /// Holds the state while it waits for another press on the same view.
    #[ui::button(label = "First")]
    async fn first(&mut self, interaction: Interaction) {
        self.log.push("first");
        interaction.response.defer().await?;
        let second = interaction.client().wait_for::<events::Interaction>().check(|i| i.id == 2);
        let second = second.timeout(SOON).await?;
        second.response.send_message("handled by first").await?;
        self.log.push("first saw second");
    }

    #[ui::button(label = "Second")]
    async fn second(&mut self) {
        self.log.push("second");
    }
}

#[tokio::test]
async fn waiting_inside_a_callback_does_not_deadlock() {
    let mut world = common::world(vec![data::guild()]).await;
    let view = View::new(Slow::default());
    world.channel().send("x").view(&view).await.unwrap();
    world.press(1, "First").await;
    assert_eq!(world.response(1).await["type"], 6);
    world.press(2, "Second").await;
    assert_eq!(world.response(2).await["data"]["content"], "handled by first");
    // The second callback got its turn as soon as the first was done.
    tokio::time::timeout(SOON, async {
        while view.state().await.log != ["first", "first saw second", "second"] {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the second callback never ran");
    view.stop();
}

struct Shared {
    both: tokio::sync::Barrier,
}

#[ui::view]
impl Shared {
    #[ui::button(label = "Meet")]
    async fn meet(&self, interaction: Interaction) {
        self.both.wait().await;
        interaction.response.send_message("met").await?;
    }
}

#[tokio::test]
async fn callbacks_with_a_shared_self_run_together() {
    let mut world = common::world(vec![data::guild()]).await;
    let view = View::new(Shared { both: tokio::sync::Barrier::new(2) });
    world.channel().send("x").view(&view).await.unwrap();
    world.press(1, "Meet").await;
    world.press(2, "Meet").await;
    // Neither can get past the barrier without the other.
    assert_eq!(world.response(1).await["data"]["content"], "met");
    assert_eq!(view.timeout(), Some(Duration::from_secs(180)));
}

#[tokio::test]
async fn views_can_be_built_by_hand() {
    let mut world = common::world(vec![data::guild()]).await;
    let view = View::new(());
    for n in 0..25 {
        view.add_item(Button::new().label(n.to_string())).unwrap();
    }
    let full = view.add_item(Button::new().label("x")).unwrap_err();
    assert_eq!(full.to_string(), "maximum number of children exceeded");
    view.clear_items();
    let hello = Button::new().label("Hello").callback(|interaction: Interaction| async move {
        interaction.response.send_message(format!("Hi {}", interaction.user.name)).await?;
        Ok(())
    });
    view.add_item(&hello).unwrap();
    view.add_item(Button::new().label("Docs").url("https://example.com").row(2)).unwrap();
    assert_eq!(hello.view().as_ref(), Some(&*view));
    world.channel().send("x").view(&view).await.unwrap();
    let sent = world.mock.expect("POST", "/channels/{id}/messages").await.json();
    let link =
        json!({ "type": 2, "style": 5, "label": "Docs", "disabled": false, "url": "https://example.com" });
    assert_eq!(sent["components"][1]["components"][0], link);
    world.press(1, "Hello").await;
    assert_eq!(world.response(1).await["data"]["content"], "Hi alice");
    view.remove_item(&hello);
    assert!(hello.view().is_none() && view.children().len() == 1);

    let count =
        Button::new().label("0").callback_with_self(|button: Button, interaction: Interaction| async move {
            button.set_label("1");
            interaction.response.edit_message().view(button.view().unwrap()).await?;
            Ok(())
        });
    view.add_item(count).unwrap();
    world.channel().send("x").view(&view).await.unwrap();
    world.mock.expect("POST", "/channels/{id}/messages").await;
    world.press(2, "0").await;
    let edited = world.response(2).await;
    assert_eq!(edited["data"]["components"][0]["components"][0]["label"], "1", "{edited}");
}

#[tokio::test]
async fn an_interaction_can_only_be_answered_once() {
    let mut world = common::world(vec![data::guild()]).await;
    let press = data::button_press(5, &data::message(1, ""), "nobody listens");
    let interaction = world.event::<events::Interaction>("INTERACTION_CREATE", press).await;
    assert_eq!((interaction.custom_id(), interaction.user.id), (Some("nobody listens"), data::USER_ID));
    assert_eq!(interaction.guild().unwrap().name, "Mock Guild");
    assert_eq!(interaction.locale, discord::Locale::BritishEnglish);
    assert!(interaction.is_guild_integration() && !interaction.is_user_integration());
    assert!(interaction.permissions().send_messages && interaction.app_permissions().administrator);
    assert!(!format!("{interaction:?}").contains("token-5"), "the token must stay secret");

    let response = interaction.response.defer().thinking(true).ephemeral(true).await.unwrap().unwrap();
    assert_eq!((response.id, response.message_id), (5, Some(9001)));
    assert_eq!(world.response(5).await, json!({ "type": 5, "data": { "flags": 64 } }));
    let again = interaction.response.send_message("x").await;
    assert!(matches!(again, Err(discord::Error::InteractionResponded)));

    world.mock.on("PATCH", "/webhooks/{id}/{token}/messages/@original", |request| {
        assert!(request.header("authorization").is_none(), "the bot token does not belong here");
        discord_mock::Reply::json(data::sent_message(
            9001,
            "4000",
            &json!({ "content": "done", "tts": false }),
        ))
    });
    let message = interaction.edit_original_response().content("done").await.unwrap();
    assert_eq!((message.id, message.content.as_str()), (9001, "done"));
}
