//! A first bot: `DISCORD_TOKEN=... cargo run --example ping`, then say `!ping` or `!ping 3`.

use discord::prelude::*;
use tokio::sync::Mutex;

#[bot::event]
async fn on_ready(bot: Bot) {
    println!("Logged in as {}", bot.user());
}

/// Replies with pong.
#[bot::command]
async fn ping(ctx: Context, #[default(1)] times: i64) {
    if times > 5 {
        ctx.send("Too many!").await?;
        return;
    }
    let embed = Embed::new().title("Pong!").color(Color::blurple());
    ctx.send(format!("Hi {}", ctx.author.mention())).embed(embed).await?;
}

#[bot::error(ping)]
async fn ping_error(ctx: Context, error: CommandError) {
    if let CommandError::BadArgument(_) = error {
        ctx.send("That isn't a number.").await?;
    }
}

pub struct Music {
    queue: Mutex<Vec<String>>,
}

impl Music {
    fn new() -> Self {
        Self { queue: Mutex::new(Vec::new()) }
    }
}

/// Things about music.
#[commands::cog]
impl Music {
    /// Adds a song to the queue.
    #[commands::command(aliases = ["p"])]
    #[commands::guild_only]
    #[commands::cooldown(1, 5.0, BucketType::User)]
    async fn play(&self, ctx: Context, #[rest] query: String) {
        self.queue.lock().await.push(query);
        ctx.send("Queued.").await?;
    }

    #[commands::listener]
    async fn on_member_join(&self, member: Member) {
        println!("{} joined", member.name);
    }
}

#[tokio::main]
async fn main() -> discord::Result<()> {
    let mut intents = Intents::default();
    intents.message_content = true;

    let bot = commands::Bot::new("!", intents);
    bot.add_cog(Music::new()).await?;
    bot.run(std::env::var("DISCORD_TOKEN")?).await
}
