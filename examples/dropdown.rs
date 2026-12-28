//! A select menu: say `$colour`.

use discord::prelude::*;

struct Dropdown;

#[ui::view]
impl Dropdown {
    #[ui::select(placeholder = "Choose your favourite colour...", min_values = 1, max_values = 1, options = [
        SelectOption::new("Red").description("Your favourite colour is red").emoji("🟥"),
        SelectOption::new("Green").description("Your favourite colour is green").emoji("🟩"),
        SelectOption::new("Blue").description("Your favourite colour is blue").emoji("🟦"),
    ])]
    async fn favourite(&self, interaction: Interaction, select: Select) {
        let colour = &select.values()[0];
        interaction.response.send_message(format!("Your favourite colour is {colour}")).await?;
    }
}

/// Sends a message with our dropdown containing colours.
#[bot::command]
async fn colour(ctx: Context) {
    ctx.send("Pick your favourite colour:").view(View::new(Dropdown)).await?;
}

#[bot::event]
async fn on_ready(bot: Bot) {
    println!("Logged in as {} (ID: {})", bot.user(), bot.user().id);
}

#[tokio::main]
async fn main() -> discord::Result<()> {
    let mut intents = Intents::default();
    intents.message_content = true;
    commands::Bot::new(commands::when_mentioned_or(["$"]), intents).run(std::env::var("DISCORD_TOKEN")?).await
}
