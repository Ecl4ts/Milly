//! Gives and takes roles for reactions on a message. Fill in the IDs first.
//! Needs the privileged members intent and the "Manage Roles" permission.

use discord::prelude::*;
use discord::{PartialEmoji, RawReactionActionEvent};

/// The message that can be reacted to to add or remove a role.
const ROLE_MESSAGE_ID: u64 = 0;

/// The role that belongs to an emoji.
fn role_for(emoji: &PartialEmoji) -> Option<u64> {
    match (emoji.id, emoji.name.as_str()) {
        (None, "🔴") => Some(0),
        (None, "🟡") => Some(0),
        // A custom emoji has an ID.
        (Some(0), _) => Some(0),
        _ => None,
    }
}

/// The guild and role of a reaction, if it is on the right message and both still exist.
fn guild_and_role(client: &Client, payload: &RawReactionActionEvent) -> Option<(Guild, Role)> {
    if payload.message_id != ROLE_MESSAGE_ID {
        return None;
    }
    let guild = client.get_guild(payload.guild_id?)?;
    let role = guild.get_role(role_for(&payload.emoji)?)?;
    Some((guild, role))
}

/// Gives a role based on a reaction emoji.
#[client::event]
async fn on_raw_reaction_add(client: Client, payload: RawReactionActionEvent) {
    if let Some((_, role)) = guild_and_role(&client, &payload)
        && let Some(member) = &payload.member
    {
        // The default handler logs the error if Discord refuses.
        member.add_roles([role]).await?;
    }
}

/// Removes a role based on a reaction emoji.
#[client::event]
async fn on_raw_reaction_remove(client: Client, payload: RawReactionActionEvent) {
    // Discord does not send the member here, so it has to come from the cache.
    if let Some((guild, role)) = guild_and_role(&client, &payload)
        && let Some(member) = guild.get_member(payload.user_id)
    {
        member.remove_roles([role]).await?;
    }
}

#[tokio::main]
async fn main() -> discord::Result<()> {
    let mut intents = Intents::default();
    intents.members = true;
    Client::new(intents).run(std::env::var("DISCORD_TOKEN")?).await
}
