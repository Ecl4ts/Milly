//! A button that counts how often it was pressed: say `$counter`.

use discord::prelude::*;

#[derive(Default)]
struct Counter;

#[ui::view]
impl Counter {
    // The label is what the user sees and also where the number is kept. When it reaches 5, the button turns
    // green and can no longer be pressed.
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

/// Starts a counter for pressing.
#[bot::command]
async fn counter(ctx: Context) {
    ctx.send("Press!").view(View::new(Counter)).await?;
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
