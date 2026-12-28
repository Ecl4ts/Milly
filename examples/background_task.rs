//! Counts in a channel, one message a minute. Fill in the channel ID first.

use std::sync::atomic::{AtomicU64, Ordering};

use discord::prelude::*;

const CHANNEL_ID: u64 = 1234567;

/// The number of the last message.
static COUNTER: AtomicU64 = AtomicU64::new(0);

// This task runs every 60 seconds.
#[tasks::loop_(seconds = 60)]
async fn my_background_task(client: Client) {
    let number = COUNTER.fetch_add(1, Ordering::Relaxed) + 1;
    client.get_partial_messageable(CHANNEL_ID).send(number).await?;
}

#[tasks::before_loop(my_background_task)]
async fn before_my_task(client: Client) {
    client.wait_until_ready().await;
}

#[client::event]
async fn setup_hook(client: Client) {
    my_background_task.start(client);
}

#[client::event]
async fn on_ready(client: Client) {
    println!("Logged in as {} (ID: {})", client.user(), client.user().id);
}

#[tokio::main]
async fn main() -> discord::Result<()> {
    Client::new(Intents::default()).run(std::env::var("DISCORD_TOKEN")?).await
}
