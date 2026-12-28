//! Deletes its own message and reports deleted ones. Say `!deleteme`.

use std::time::Duration;

use discord::prelude::*;

#[client::event]
async fn on_ready(client: Client) {
    println!("Logged in as {} (ID: {})", client.user(), client.user().id);
}

#[client::event]
async fn on_message(message: Message) {
    if message.content.starts_with("!deleteme") {
        let sent = message.channel.send("I will delete myself now...").await?;
        sent.delete().await?;
        // This also works.
        message.channel.send("Goodbye in 3 seconds...").delete_after(Duration::from_secs(3)).await?;
    }
}

#[client::event]
async fn on_message_delete(message: Message) {
    let text = format!("{} has deleted the message: {}", message.author, message.content);
    message.channel.send(text).await?;
}

#[tokio::main]
async fn main() -> discord::Result<()> {
    let mut intents = Intents::default();
    intents.message_content = true;
    Client::new(intents).run(std::env::var("DISCORD_TOKEN")?).await
}
