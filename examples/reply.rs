//! Replies to a message. Say `!hello`.

use discord::prelude::*;

#[client::event]
async fn on_ready(client: Client) {
    println!("Logged in as {} (ID: {})", client.user(), client.user().id);
}

#[client::event]
async fn on_message(client: Client, message: Message) {
    // The bot must not reply to itself.
    if message.author.id == client.user().id {
        return;
    }
    if message.content.starts_with("!hello") {
        message.reply("Hello!").mention_author(true).await?;
    }
}

#[tokio::main]
async fn main() -> discord::Result<()> {
    let mut intents = Intents::default();
    intents.message_content = true;
    Client::new(intents).run(std::env::var("DISCORD_TOKEN")?).await
}
