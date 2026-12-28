//! Gives everyone who presses a button a counter of their own, which only they can see: say `$counter`.

use discord::prelude::*;

struct Counter;

#[ui::view]
impl Counter {
    #[ui::button(label = "0", style = ButtonStyle::Red)]
    async fn count(&self, interaction: Interaction, button: Button) {
        let number = button.get_label().and_then(|label| label.parse().ok()).unwrap_or(0) + 1;
        if number >= 5 {
            button.set_style(ButtonStyle::Green);
            button.set_disabled(true);
        }
        button.set_label(number.to_string());
        interaction.response.edit_message().view(self.view()).await?;
    }
}

struct EphemeralCounter;

#[ui::view]
impl EphemeralCounter {
    // An ephemeral message is only shown to the user who pressed the button.
    #[ui::button(label = "Click", style = ButtonStyle::Blurple)]
    async fn receive(&self, interaction: Interaction, button: Button) {
        interaction.response.send_message("Enjoy!").view(View::new(Counter)).ephemeral(true).await?;
    }
}

/// Starts a counter for pressing.
#[bot::command]
async fn counter(ctx: Context) {
    ctx.send("Press!").view(View::new(EphemeralCounter)).await?;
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
