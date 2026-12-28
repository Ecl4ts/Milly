//! A form with text fields. Set `TEST_GUILD` to the ID of your server, then use `/feedback`.

use discord::prelude::*;

const TEST_GUILD: Object = Object::new(0);

#[bot::event]
async fn setup_hook(bot: Bot) {
    bot.tree().sync().guild(TEST_GUILD).await?;
}

#[bot::event]
async fn on_ready(bot: Bot) {
    println!("Logged in as {} (ID: {})", bot.user(), bot.user().id);
}

#[derive(ui::Items)]
struct Feedback {
    #[item(TextInput::new().label("Name").placeholder("Your name here..."))]
    name: TextInput,

    // A longer field. It is not required and holds up to 300 characters.
    #[item(
        TextInput::new()
            .label("What do you think of this new feature?")
            .style(TextStyle::Long)
            .placeholder("Type your feedback here...")
            .required(false)
            .max_length(300)
    )]
    #[allow(dead_code)]
    feedback: TextInput,
}

#[ui::modal(title = "Feedback")]
impl Feedback {
    async fn on_submit(&self, interaction: Interaction) {
        let thanks = format!("Thanks for your feedback, {}!", self.name.value());
        interaction.response.send_message(thanks).ephemeral(true).await?;
    }

    async fn on_error(&self, interaction: Interaction, error: discord::Error) {
        interaction.response.send_message("Oops! Something went wrong.").ephemeral(true).await?;
        eprintln!("{error}");
    }
}

/// Submit feedback
#[bot::tree::command(guild = TEST_GUILD)]
async fn feedback(interaction: Interaction) {
    // A modal must be the first answer to an interaction.
    interaction.response.send_modal(Modal::new(Feedback::default())).await?;
}

#[tokio::main]
async fn main() -> discord::Result<()> {
    commands::Bot::new(commands::when_mentioned, Intents::default())
        .run(std::env::var("DISCORD_TOKEN")?)
        .await
}
