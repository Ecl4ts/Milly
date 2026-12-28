//! The basics of commands: arguments, defaults, groups and the help command. Say `?help`.

use discord::prelude::*;

#[bot::event]
async fn on_ready(bot: Bot) {
    println!("Logged in as {} (ID: {})", bot.user(), bot.user().id);
}

/// Adds two numbers together.
#[bot::command]
async fn add(ctx: Context, left: i64, right: i64) {
    ctx.send(left.saturating_add(right)).await?;
}

/// Rolls a dice in NdN format.
#[bot::command]
async fn roll(ctx: Context, dice: String) {
    let parsed =
        dice.split_once('d').and_then(|(rolls, limit)| Some((rolls.parse().ok()?, limit.parse().ok()?)));
    let Some((rolls @ 1..=100, limit @ 1..)) = parsed else {
        ctx.send("Format has to be in NdN!").await?;
        return;
    };
    let results: Vec<String> = (0..rolls).map(|_: u32| fastrand::u32(1..=limit).to_string()).collect();
    ctx.send(results.join(", ")).await?;
}

/// Chooses between multiple choices.
#[bot::command(description = "For when you wanna settle the score some other way")]
async fn choose(ctx: Context, choices: Vec<String>) {
    match fastrand::choice(&choices) {
        Some(choice) => ctx.send(choice).await?,
        None => ctx.send("There is nothing to choose from.").await?,
    };
}

/// Repeats a message multiple times.
#[bot::command]
async fn repeat(ctx: Context, times: u32, #[default("repeating...")] content: String) {
    for _ in 0..times {
        ctx.send(&content).await?;
    }
}

/// Says when a member joined.
#[bot::command]
async fn joined(ctx: Context, member: Member) {
    match member.joined_at {
        Some(joined_at) => ctx.send(format!("{member} joined {}", utils::format_dt(joined_at, None))).await?,
        None => ctx.send(format!("{member} has no join date.")).await?,
    };
}

/// Says if a user is cool.
///
/// In reality this just checks if a subcommand is being invoked.
#[bot::group]
async fn cool(ctx: Context) {
    if ctx.invoked_subcommand().is_none() {
        ctx.send(format!("No, {} is not cool", ctx.subcommand_passed().unwrap_or_default())).await?;
    }
}

/// Is the bot cool?
#[bot::command(name = "bot", parent = cool)]
async fn cool_bot(ctx: Context) {
    ctx.send("Yes, the bot is cool.").await?;
}

const DESCRIPTION: &str = "An example bot to showcase the discord.ext.commands extension module.

There are a number of utility commands being showcased here.";

#[tokio::main]
async fn main() -> discord::Result<()> {
    let mut intents = Intents::default();
    intents.members = true;
    intents.message_content = true;
    commands::Bot::new("?", intents).description(DESCRIPTION).run(std::env::var("DISCORD_TOKEN")?).await
}
