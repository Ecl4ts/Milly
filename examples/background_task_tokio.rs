//! `background_task` without the `tasks` module. Fill in the channel ID first.

use std::time::Duration;

use discord::prelude::*;

const CHANNEL_ID: u64 = 1234567;

async fn my_background_task(client: Client) {
    client.wait_until_ready().await;
    let channel = client.get_partial_messageable(CHANNEL_ID);
    let mut counter = 0;
    while !client.is_closed() {
        counter += 1;
        if let Err(error) = channel.send(counter).await {
            eprintln!("Could not send {counter}: {error}");
        }
        tokio::time::sleep(Duration::from_secs(60)).await;
    }
}

#[client::event]
async fn setup_hook(client: Client) {
    tokio::spawn(my_background_task(client));
}

#[client::event]
async fn on_ready(client: Client) {
    println!("Logged in as {} (ID: {})", client.user(), client.user().id);
}

#[tokio::main]
async fn main() -> discord::Result<()> {
    Client::new(Intents::default()).run(std::env::var("DISCORD_TOKEN")?).await
}
