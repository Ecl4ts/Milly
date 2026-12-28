//! A button that opens a website: say `$google rust`.

use discord::prelude::*;

/// Returns a google link for a query.
#[bot::command]
async fn google(ctx: Context, #[rest] query: String) {
    let url = reqwest::Url::parse_with_params("https://www.google.com/search", [("q", &query)])?;
    // A link button has no callback and its view needs no type of its own.
    let view = View::new(());
    view.add_item(Button::new().label("Click Here").url(url))?;
    ctx.send(format!("Google Result for: `{query}`")).view(view).await?;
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
