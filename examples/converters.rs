//! How arguments become members, channels and your own types. Say `!userinfo @someone`.

use discord::abc::GuildChannel as _;
use discord::ext::commands::{BadArgument, run_converters};
use discord::prelude::*;

// A `User` parameter accepts an ID, a mention or a name.
#[bot::command]
async fn userinfo(ctx: Context, user: User) {
    ctx.send(format!("User found: {} -- {}\n{}", user.id, user.name, user.display_avatar().url())).await?;
}

#[bot::error(userinfo)]
async fn userinfo_error(ctx: Context, error: CommandError) {
    // The conversion failed, so the user does not exist or the bot cannot find it.
    if let CommandError::BadArgument(_) = error {
        ctx.send("Couldn't find that user.").await?;
    }
}

/// Your own converter: a type that knows how to make itself from text.
enum ChannelOrMember {
    Member(Member),
    Channel(TextChannel),
}

impl commands::Converter for ChannelOrMember {
    async fn convert(ctx: &Context, argument: &str) -> discord::Result<Self> {
        if let Ok(member) = run_converters::<Member>(ctx, argument).await {
            return Ok(Self::Member(member));
        }
        if let Ok(channel) = run_converters::<TextChannel>(ctx, argument).await {
            return Ok(Self::Channel(channel));
        }
        let text = format!("No Member or TextChannel could be converted from {argument:?}");
        Err(BadArgument::Message(text).into())
    }
}

#[bot::command]
async fn notify(ctx: Context, target: ChannelOrMember) {
    let mention = match target {
        ChannelOrMember::Member(member) => member.mention(),
        ChannelOrMember::Channel(channel) => channel.mention(),
    };
    ctx.send(format!("Hello, {mention}!")).await?;
}

/// The derive macro does the same without any code. It tries the variants from top to bottom.
#[derive(commands::Union)]
enum Target {
    Member(Member),
    Channel(TextChannel),
}

#[bot::command]
async fn ignore(ctx: Context, target: Target) {
    let text = match target {
        Target::Member(member) => {
            format!("Member found: {}, adding them to the ignore list.", member.mention())
        }
        Target::Channel(channel) => {
            format!("Channel found: {}, adding it to the ignore list.", channel.mention())
        }
    };
    ctx.send(text).await?;
}

// Built-in types work too. A `bool` accepts yes and no, true and false, on and off, 1 and 0 and more.
#[bot::command]
async fn multiply(ctx: Context, number: i64, maybe: bool) {
    ctx.send(number.saturating_mul(if maybe { 5 } else { 2 })).await?;
}

#[bot::event]
async fn on_ready(bot: Bot) {
    println!("Logged in as {} (ID: {})", bot.user(), bot.user().id);
}

#[tokio::main]
async fn main() -> discord::Result<()> {
    let mut intents = Intents::default();
    intents.members = true;
    intents.message_content = true;
    commands::Bot::new("!", intents).run(std::env::var("DISCORD_TOKEN")?).await
}
