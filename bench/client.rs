//! The Rust side of the memory benchmark and the bot of the soak test. See `bench/README.md`.

use std::time::Duration;

use discord::prelude::*;

/// Answers with buttons that nobody presses, so that views are made and time out all the time.
struct Forgotten;

#[ui::view(timeout = 5)]
impl Forgotten {
    #[ui::button(label = "Press me")]
    async fn press(&mut self, interaction: Interaction, _button: Button) {
        interaction.response.defer().await?;
    }
}

async fn on_message(bot: Bot, message: Message) -> discord::Result<()> {
    if message.id.is_multiple_of(5) {
        message.channel.send("Hello!").view(View::new(Forgotten)).await?;
    }
    let author = message.author.id();
    let answer = bot.wait_for::<events::Message>().check(move |m| m.author.id() == author);
    let _ = answer.timeout(Duration::from_secs(2)).await;
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> discord::Result<()> {
    let mut args = std::env::args().skip(1);
    let (api, gateway) = (args.next().expect("api"), args.next().expect("gateway"));
    let mut intents = Intents::default();
    intents.members = true;
    intents.message_content = true;
    if args.next().is_some() {
        let bot = Bot::new("!", intents).api_base(api).gateway_url(gateway);
        bot.add_listener(on_message, events::Message);
        return bot.start("token").await;
    }
    let client =
        Client::new(intents).api_base(api).gateway_url(gateway).guild_ready_timeout(Duration::from_secs(3));
    let runner = client.clone();
    tokio::spawn(async move { runner.start("token").await });
    client.wait_until_ready().await;
    let guilds = client.guilds();
    let members: usize = guilds.iter().map(|guild| guild.members().len()).sum();
    println!("ready guilds={} members={members}", guilds.len());
    drop(guilds);
    // The benchmark script ends the process.
    std::future::pending::<()>().await;
    Ok(())
}
