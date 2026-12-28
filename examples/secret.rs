//! Makes channels and emojis that only some members and roles can use. Mention the bot, then say
//! `secret text name @someone`.

use std::time::Duration;

use discord::prelude::*;
use discord::{OverwriteTarget, PartialEmoji};

/// What is this "secret" you speak of?
#[bot::group(hidden)]
async fn secret(ctx: Context) {
    if ctx.invoked_subcommand().is_none() {
        ctx.send("Shh!").delete_after(Duration::from_secs(5)).await?;
    }
}

/// Converters are tried in the order of the variants.
#[derive(commands::Union)]
enum RoleOrMember {
    Role(Role),
    Member(Member),
}

/// Hides the channel from everyone but the bot and `objects`.
fn create_overwrites(
    guild: &Guild,
    objects: Vec<RoleOrMember>,
) -> Vec<(OverwriteTarget, PermissionOverwrite)> {
    let view_channel = |allowed| PermissionOverwrite::new().view_channel(allowed);
    let mut overwrites = vec![(guild.default_role().into(), view_channel(false))];
    overwrites.extend(guild.me().map(|me| (me.into(), view_channel(true))));
    overwrites.extend(objects.into_iter().map(|object| {
        let target = match object {
            RoleOrMember::Role(role) => role.into(),
            RoleOrMember::Member(member) => member.into(),
        };
        (target, view_channel(true))
    }));
    overwrites
}

/// This makes a text channel with a specified name that is only visible to roles or members that are
/// specified.
#[bot::command(parent = secret)]
#[commands::guild_only]
async fn text(ctx: Context, name: String, objects: Vec<RoleOrMember>) {
    let Some(guild) = ctx.guild else { return };
    guild
        .create_text_channel(name)
        .overwrites(create_overwrites(&guild, objects))
        .topic("Top secret text channel. Any leakage of this channel may result in serious trouble.")
        .reason("Very secret business.")
        .await?;
}

/// This does the same thing as the `text` subcommand but instead creates a voice channel.
#[bot::command(parent = secret)]
#[commands::guild_only]
async fn voice(ctx: Context, name: String, objects: Vec<RoleOrMember>) {
    let Some(guild) = ctx.guild else { return };
    guild
        .create_voice_channel(name)
        .overwrites(create_overwrites(&guild, objects))
        .reason("Very secret business.")
        .await?;
}

/// This clones a specified emoji that only specified roles are allowed to use.
#[bot::command(parent = secret)]
#[commands::guild_only]
async fn emoji(ctx: Context, emoji: PartialEmoji, roles: Vec<Role>) {
    let Some(guild) = ctx.guild else { return };
    let image = emoji.read().await?;
    guild.create_custom_emoji(&emoji.name, image).roles(roles).reason("Very secret business.").await?;
}

#[tokio::main]
async fn main() -> discord::Result<()> {
    // Mentioning the bot shows it the message, so this does not need the message content intent.
    commands::Bot::new(commands::when_mentioned, Intents::default())
        .description("Nothing to see here!")
        .run(std::env::var("DISCORD_TOKEN")?)
        .await
}
