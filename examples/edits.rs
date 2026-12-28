//! Edits its own message and reports edited ones. Say `!editme`.

use std::time::Duration;

use discord::prelude::*;

#[client::event]
async fn on_ready(client: Client) {
    println!("Logged in as {} (ID: {})", client.user(), client.user().id);
}

#[client::event]
async fn on_message(message: Message) {
    if message.content.starts_with("!editme") {
        let sent = message.channel.send("10").await?;
        tokio::time::sleep(Duration::from_secs(3)).await;
        sent.edit().content("40").await?;
    }
}

#[client::event]
async fn on_message_edit(before: Message, after: Message) {
    let text =
        format!("**{}** edited their message:\n{} -> {}", before.author, before.content, after.content);
    before.channel.send(text).await?;
}

#[tokio::main]
async fn main() -> discord::Result<()> {
    let mut intents = Intents::default();
    intents.message_content = true;
    Client::new(intents).run(std::env::var("DISCORD_TOKEN")?).await
}
