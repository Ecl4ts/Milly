//! Buttons that keep working after a restart: say `$prepare` (as the owner) or `$dynamic_button`.

use discord::prelude::*;
use discord::ui::{DynamicItem, Match};

// A view is persistent if it has no timeout and every item has a custom ID. The IDs should be unique enough not
// to clash with other buttons of the bot, so they start with the name of the view.
struct PersistentView;

#[ui::view(timeout = None)]
impl PersistentView {
    #[ui::button(label = "Green", style = ButtonStyle::Green, custom_id = "persistent_view:green")]
    async fn green(&self, interaction: Interaction, button: Button) {
        interaction.response.send_message("This is green.").ephemeral(true).await?;
    }

    #[ui::button(label = "Red", style = ButtonStyle::Red, custom_id = "persistent_view:red")]
    async fn red(&self, interaction: Interaction, button: Button) {
        interaction.response.send_message("This is red.").ephemeral(true).await?;
    }

    #[ui::button(label = "Grey", style = ButtonStyle::Grey, custom_id = "persistent_view:grey")]
    async fn grey(&self, interaction: Interaction, button: Button) {
        interaction.response.send_message("This is grey.").ephemeral(true).await?;
    }
}

/// For more complicated things a custom ID can carry data; here it is the user who may press the button.
struct DynamicButton {
    user_id: u64,
}

impl DynamicItem for DynamicButton {
    type Item = Button;
    const TEMPLATE: &'static str = "button:user:(?P<id>[0-9]+)";

    fn item(&self) -> Button {
        Button::new()
            .label("Do Thing")
            .style(ButtonStyle::Blurple)
            .custom_id(format!("button:user:{}", self.user_id))
            .emoji("👍")
    }

    async fn from_custom_id(_: Interaction, _: Button, match_: Match) -> discord::Result<Self> {
        Ok(Self { user_id: match_["id"].parse()? })
    }

    async fn interaction_check(&mut self, interaction: Interaction) -> discord::Result<bool> {
        Ok(interaction.user.id == self.user_id)
    }

    async fn callback(&mut self, interaction: Interaction) -> discord::Result<()> {
        interaction.response.send_message("This is your very own button!").ephemeral(true).await?;
        Ok(())
    }
}

// Registers the views once, before the bot connects. This does not send them.
#[bot::event]
async fn setup_hook(bot: Bot) {
    bot.add_view(View::new(PersistentView)).await?;
    bot.add_dynamic_items::<DynamicButton>();
}

/// Starts a persistent view.
#[bot::command]
#[commands::is_owner]
async fn prepare(ctx: Context) {
    ctx.send("What's your favourite colour?").view(View::new(PersistentView)).await?;
}

/// Starts a dynamic button.
#[bot::command]
async fn dynamic_button(ctx: Context) {
    let view = View::new(());
    view.set_timeout(None);
    view.add_item(DynamicButton { user_id: ctx.author.id }.item())?;
    ctx.send("Here is your very own button!").view(view).await?;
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
