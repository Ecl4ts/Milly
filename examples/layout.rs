//! A message made of components: say `$layout`.

use discord::prelude::*;

// The fields of a layout are shown from top to bottom.
#[derive(ui::Items)]
struct Layout {
    #[item(ActionRow::new(()))]
    action_row: ActionRow,
    #[item(Container::new("Click the above button to receive a **very special** message!").accent_colour(Colour::blurple()))]
    container: Container,
}

#[ui::view]
impl Layout {
    // `parent` is the field that the button goes into.
    #[ui::button(label = "Click Me!", parent = action_row)]
    async fn action_row_button(&self, interaction: Interaction, button: Button) {
        interaction.response.send_message("Hi!").ephemeral(true).await?;
    }
}

/// Sends a very special message!
#[bot::command]
async fn layout(ctx: Context) {
    // A message with a `LayoutView` cannot have text, embeds, stickers or a poll.
    ctx.send("").view(LayoutView::new(Layout::default())).await?;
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
