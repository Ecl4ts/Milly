//! Asks a yes or no question with buttons: say `!ask`.

use discord::prelude::*;

#[derive(Default)]
struct Confirm {
    value: Option<bool>,
}

#[ui::view(timeout = 60)]
impl Confirm {
    #[ui::button(label = "Confirm", style = ButtonStyle::Green)]
    async fn confirm(&mut self, interaction: Interaction, button: Button) {
        interaction.response.send_message("Confirmed").await?;
        self.value = Some(true);
        self.stop();
    }

    #[ui::button(label = "Cancel", style = ButtonStyle::Grey)]
    async fn cancel(&mut self, interaction: Interaction, button: Button) {
        interaction.response.send_message("Cancelled").ephemeral(true).await?;
        self.value = Some(false);
        self.stop();
    }
}

#[bot::command]
async fn ask(ctx: Context) {
    let view = View::new(Confirm::default());
    ctx.send("Are you sure?").view(&view).await?;
    view.wait().await;
    match view.state().await.value {
        Some(true) => ctx.send("You said yes.").await?,
        Some(false) => ctx.send("You said no.").await?,
        None => ctx.send("You took too long.").await?,
    };
}

#[tokio::main]
async fn main() -> discord::Result<()> {
    let mut intents = Intents::default();
    intents.message_content = true;
    commands::Bot::new("!", intents).run(std::env::var("DISCORD_TOKEN")?).await
}
