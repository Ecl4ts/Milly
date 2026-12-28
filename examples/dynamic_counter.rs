//! A counter that keeps working after a restart, because the button carries its state: say `@bot counter`.

use discord::prelude::*;
use discord::ui::{DynamicItem, Match};

/// The custom ID holds the count and the user who may press. It can have up to 100 characters.
struct DynamicCounter {
    user_id: u64,
    count: u32,
    item: Button,
}

impl DynamicCounter {
    fn new(user_id: u64, count: u32) -> Self {
        let item = Button::new().emoji("👍");
        let counter = Self { user_id, count, item };
        counter.update();
        counter
    }

    fn update(&self) {
        self.item.set_label(format!("Total: {}", self.count));
        self.item.set_custom_id(format!("counter:{}:user:{}", self.count, self.user_id));
        self.item.set_style(match self.count {
            0..10 => ButtonStyle::Grey,
            10..15 => ButtonStyle::Red,
            15..20 => ButtonStyle::Blurple,
            _ => ButtonStyle::Green,
        });
    }
}

impl DynamicItem for DynamicCounter {
    type Item = Button;
    const TEMPLATE: &'static str = "counter:(?P<count>[0-9]+):user:(?P<id>[0-9]+)";

    fn item(&self) -> Button {
        self.item.clone()
    }

    // Called for a press, to make the state again from the custom ID.
    async fn from_custom_id(_: Interaction, item: Button, match_: Match) -> discord::Result<Self> {
        Ok(Self { user_id: match_["id"].parse()?, count: match_["count"].parse()?, item })
    }

    async fn interaction_check(&mut self, interaction: Interaction) -> discord::Result<bool> {
        Ok(interaction.user.id == self.user_id)
    }

    async fn callback(&mut self, interaction: Interaction) -> discord::Result<()> {
        self.count += 1;
        self.update();
        interaction.response.edit_message().view(self.item.view()).await?;
        Ok(())
    }
}

#[bot::event]
async fn setup_hook(bot: Bot) {
    bot.add_dynamic_items::<DynamicCounter>();
}

/// Starts a dynamic counter.
#[bot::command]
async fn counter(ctx: Context) {
    let view = View::new(());
    view.set_timeout(None);
    view.add_item(DynamicCounter::new(ctx.author.id, 0).item())?;
    ctx.send("Here is your very own button!").view(view).await?;
}

#[bot::event]
async fn on_ready(bot: Bot) {
    println!("Logged in as {} (ID: {})", bot.user(), bot.user().id);
}

#[tokio::main]
async fn main() -> discord::Result<()> {
    let intents = Intents::default();
    commands::Bot::new(commands::when_mentioned, intents).run(std::env::var("DISCORD_TOKEN")?).await
}
