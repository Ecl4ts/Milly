//! Shared helpers for tests that run a bot against the mock server.
#![allow(dead_code)]

use std::time::Duration;

use discord::prelude::*;
use discord_mock::{Gateway, Mock, Reply, data};
use serde_json::Value;

/// A logged-in bot with a filled cache, and the fake server it is connected to.
pub struct World {
    pub mock: Mock,
    pub gateway: Gateway,
    pub bot: Bot,
}

/// Starts a bot with every intent in the given guilds. Sent messages are answered automatically with
/// ID 9000.
pub async fn world(guilds: Vec<Value>) -> World {
    let mock = Mock::start().await;
    let bot = commands::Bot::new("!", Intents::all());
    let world = connect(mock, bot, guilds).await;
    tokio::time::timeout(Duration::from_secs(20), world.bot.wait_until_ready()).await.expect("never ready");
    world
}

/// Points a bot at the mock server and starts it.
pub async fn connect(mock: Mock, bot: Bot, guilds: Vec<Value>) -> World {
    let client = bot.clone().api_base(mock.api_base()).gateway_url(mock.gateway_url());
    let _ = client.guild_ready_timeout(Duration::from_millis(100));
    mock.on("POST", "/channels/{id}/messages", |request| {
        let channel = request.path.split('/').nth(2).unwrap().to_owned();
        Reply::json(data::sent_message(9000, &channel, &request.json()))
    });
    mock.on("POST", "/interactions/{id}/{token}/callback", |request| {
        Reply::json(data::callback(request.path.split('/').nth(2).unwrap(), 9001))
    });
    let runner = bot.clone();
    tokio::spawn(async move {
        if let Err(error) = runner.start("token").await {
            eprintln!("the bot stopped: {error}");
        }
    });
    let gateway = mock.session(guilds).await;
    World { mock, gateway, bot }
}

impl World {
    pub fn guild(&self) -> Guild {
        self.bot.get_guild(data::GUILD_ID).expect("no guild")
    }
    pub fn member(&self) -> Member {
        self.guild().get_member(data::USER_ID).expect("no member")
    }
    pub fn channel(&self) -> TextChannel {
        match self.bot.get_channel(data::CHANNEL_ID) {
            Some(Channel::Text(channel)) => channel,
            other => panic!("no text channel: {other:?}"),
        }
    }
    /// Presses the button with this label under the message that was sent last.
    pub async fn press(&mut self, interaction_id: u64, label: &str) {
        let sent = self.mock.requests_to("POST", "/channels/{id}/messages").pop().expect("no message").json();
        let rows = sent["components"].as_array().expect("no components");
        let mut buttons = rows.iter().flat_map(|row| row["components"].as_array().unwrap());
        let button = buttons.find(|b| b["label"] == label).unwrap_or_else(|| panic!("no button {label}"));
        let message = data::sent_message(9000, &data::CHANNEL_ID.to_string(), &sent);
        let press = data::button_press(interaction_id, &message, button["custom_id"].as_str().unwrap());
        self.gateway.event("INTERACTION_CREATE", press).await;
    }
    /// Waits for the response to an interaction and returns its JSON.
    pub async fn response(&self, interaction_id: u64) -> Value {
        let path = format!("/interactions/{interaction_id}/token-{interaction_id}/callback");
        self.mock.expect("POST", &path).await.json()
    }
    /// Sends an event and waits until the bot has dispatched it.
    pub async fn event<E: events::Event>(&mut self, name: &str, data: Value) -> E::Args {
        let waiting = self.bot.wait_for::<E>().timeout(Duration::from_secs(20)).into_future();
        self.gateway.event(name, data).await;
        waiting.await.unwrap_or_else(|error| panic!("{name} was not dispatched: {error}"))
    }
}
