//! Slash commands and context menus. Set `MY_GUILD` to the ID of your server first.

use discord::EmbedAuthor;
use discord::prelude::*;

/// Commands of one guild show up at once. Global ones can take a while.
const MY_GUILD: Object = Object::new(0);
const LOG_CHANNEL: u64 = 0;

#[bot::event]
async fn setup_hook(bot: Bot) {
    // Copies the global commands to the guild, so you do not have to name the guild on every command.
    bot.tree().copy_global_to(MY_GUILD)?;
    bot.tree().sync().guild(MY_GUILD).await?;
}

#[bot::event]
async fn on_ready(bot: Bot) {
    println!("Logged in as {} (ID: {})", bot.user(), bot.user().id);
}

/// Says hello!
#[bot::tree::command]
async fn hello(interaction: Interaction) {
    interaction.response.send_message(format!("Hi, {}", interaction.user.mention())).await?;
}

/// Adds two numbers together.
#[bot::tree::command]
async fn add(
    interaction: Interaction,
    #[describe("The first value you want to add something to")] first_value: i64,
    #[describe("The value you want to add to the first value")] second_value: i64,
) {
    let sum = first_value.saturating_add(second_value);
    interaction.response.send_message(format!("{first_value} + {second_value} = {sum}")).await?;
}

/// Sends the text into the current channel.
#[bot::tree::command]
#[app_commands::rename(text_to_send = "text")]
#[app_commands::describe(text_to_send = "Text to send in the current channel")]
async fn send(interaction: Interaction, text_to_send: String) {
    interaction.response.send_message(text_to_send).await?;
}

/// Says when a member joined.
#[bot::tree::command]
#[app_commands::guild_only]
async fn joined(
    interaction: Interaction,
    #[describe("The member you want to get the joined date from; defaults to the user who uses the command")]
    member: Option<Member>,
) {
    // The check above makes sure that the user is a member.
    let Some(member) = member.or_else(|| interaction.user.as_member().cloned()) else { return };
    interaction.response.send_message(join_date(&member)).await?;
}

fn join_date(member: &Member) -> String {
    match member.joined_at {
        Some(joined_at) => format!("{member} joined {}", utils::format_dt(joined_at, None)),
        None => format!("{member} has no join date."),
    }
}

// A context menu command is an app command that can be run on a member or on a message by
// accessing a menu within the client, usually via right clicking.
// It always takes an interaction as its first parameter and a Member or Message as its second parameter.

#[bot::tree::context_menu(name = "Show Join Date")]
async fn show_join_date(interaction: Interaction, member: Member) {
    interaction.response.send_message(join_date(&member)).await?;
}

#[bot::tree::context_menu(name = "Report to Moderators")]
async fn report_message(interaction: Interaction, message: Message) {
    let Some(log_channel) = interaction.guild().and_then(|guild| guild.get_channel(LOG_CHANNEL)) else {
        interaction.response.send_message("Log channel not found.").ephemeral(true).await?;
        return;
    };
    // Only this user can see the answer.
    let thanks =
        format!("Thanks for reporting this message by {} to our moderators.", message.author.mention());
    interaction.response.send_message(thanks).ephemeral(true).await?;

    let embed = Embed::new()
        .title("Reported Message")
        .description(&message.content)
        .set_author(
            EmbedAuthor::new(message.author.display_name()).icon_url(message.author.display_avatar().url()),
        )
        .timestamp(message.created_at());
    let button = Button::new().label("Go to Message").style(ButtonStyle::Url).url(message.jump_url());
    let view = View::new(());
    view.add_item(button)?;
    interaction.client().get_partial_messageable(log_channel.id()).send("").embed(embed).view(&view).await?;
}

#[tokio::main]
async fn main() -> discord::Result<()> {
    commands::Bot::new(commands::when_mentioned, Intents::default())
        .run(std::env::var("DISCORD_TOKEN")?)
        .await
}
