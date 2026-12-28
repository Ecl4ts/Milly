//! A game that waits for an answer. Say `$guess`.

use std::time::Duration;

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
    if message.content.starts_with("$guess") {
        message.channel.send("Guess a number between 1 and 10.").await?;
        let answer = fastrand::u32(1..=10);
        let author = message.author.id;
        let guess = client
            .wait_for::<events::Message>()
            .check(move |m| m.author.id == author && m.content.parse::<u32>().is_ok())
            .timeout(Duration::from_secs(5))
            .await;
        let reply = match guess {
            Err(_) => format!("Sorry, you took too long it was {answer}."),
            Ok(guess) if guess.content.parse() == Ok(answer) => "You are right!".to_owned(),
            Ok(_) => format!("Oops. It is actually {answer}."),
        };
        message.channel.send(reply).await?;
    }
}

#[tokio::main]
async fn main() -> discord::Result<()> {
    let mut intents = Intents::default();
    intents.message_content = true;
    Client::new(intents).run(std::env::var("DISCORD_TOKEN")?).await
}
