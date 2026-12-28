//! A bot with its own log file, shared data and extensions.

use std::fs::File;

use discord::prelude::*;

// Each extension is a module, usually in a file of its own. They are part of the program: unlike
// discord.py, `load_extension` cannot load code that was not compiled in.
mod general {
    use discord::prelude::*;

    use crate::Database;

    struct General;

    #[commands::cog]
    impl General {
        /// Says who the bot works for.
        #[commands::command]
        async fn about(&self, ctx: Context) {
            // Everything that has the bot can reach the shared data.
            ctx.send(format!("I use the database {}.", ctx.bot.data::<Database>().url)).await?;
        }
    }

    #[commands::setup]
    async fn setup(bot: Bot) {
        bot.add_cog(General).await?;
    }
}

mod dice {
    use discord::prelude::*;

    /// Rolls a dice.
    #[commands::hybrid_command]
    async fn roll(ctx: Context) {
        ctx.send(fastrand::u32(1..=6)).await?;
    }

    #[commands::setup]
    async fn setup(bot: Bot) {
        bot.add_command(roll)?;
    }
}

/// This would be the connection pool of your database.
struct Database {
    url: String,
}

/// Slash commands are synced to this guild only, which is good for testing.
struct TestingGuild(Option<u64>);

// This runs once, after the login and before the connection to the gateway.
#[bot::event]
async fn setup_hook(bot: Bot) {
    // Load extensions before syncing, so that their slash commands are there.
    for extension in ["general", "dice"] {
        bot.load_extension(extension).await?;
    }
    if let Some(id) = bot.data::<TestingGuild>().0 {
        let guild = Object::new(id);
        // Copies the global commands that are to be tested into the guild.
        bot.tree().copy_global_to(guild)?;
        bot.tree().sync().guild(guild).await?;
    }
}

#[tokio::main]
async fn main() -> discord::Result<()> {
    // `run` sets up logging and `start` does not. Use another `log::Log` for more, such as rotating files.
    let handler = utils::LogHandler::new(File::create("discord.log")?);
    utils::setup_logging().handler(handler).level(log::LevelFilter::Info).init();

    let mut intents = Intents::default();
    intents.message_content = true;
    let bot = commands::Bot::new(commands::when_mentioned, intents);

    bot.set_data(Database { url: "postgres://localhost".to_owned() });
    bot.set_data(TestingGuild(std::env::var("TEST_GUILD_ID").ok().and_then(|id| id.parse().ok())));
    bot.start(std::env::var("DISCORD_TOKEN")?).await
}
