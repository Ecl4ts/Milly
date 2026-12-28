//! Your own methods on the context. Say `!guess 3`.
//!
//! discord.py subclasses `Context` for this. In Rust an extension trait adds the methods.

use discord::prelude::*;

trait ContextExt {
    async fn tick(&self, value: bool);
}

impl ContextExt for Context {
    /// Reacts with a check mark or a cross.
    async fn tick(&self, value: bool) {
        let emoji = if value { "✅" } else { "❌" };
        // The bot may lack the permission to react. That is fine.
        let _ = self.message.add_reaction(emoji).await;
    }
}

/// Guess a random number from 1 to 6.
#[bot::command]
async fn guess(ctx: Context, number: u32) {
    ctx.tick(number == fastrand::u32(1..=6)).await;
}

#[tokio::main]
async fn main() -> discord::Result<()> {
    let mut intents = Intents::default();
    intents.message_content = true;
    commands::Bot::new("!", intents).run(std::env::var("DISCORD_TOKEN")?).await
}
