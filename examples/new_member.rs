//! Greets new members. Needs the privileged members intent.

use discord::prelude::*;

#[client::event]
async fn on_ready(client: Client) {
    println!("Logged in as {} (ID: {})", client.user(), client.user().id);
}

#[client::event]
async fn on_member_join(member: Member) {
    if let Some(channel) = member.guild.system_channel() {
        channel.send(format!("Welcome {} to {}!", member.mention(), member.guild.name)).await?;
    }
}

#[tokio::main]
async fn main() -> discord::Result<()> {
    let mut intents = Intents::default();
    intents.members = true;
    Client::new(intents).run(std::env::var("DISCORD_TOKEN")?).await
}
