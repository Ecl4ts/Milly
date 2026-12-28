//! A form with a menu in a label. Set `TEST_GUILD` to the ID of your server, then use `/timeout`.
//! The bot needs the "Timeout Members" permission.

use std::time::Duration;

use discord::prelude::*;

const TEST_GUILD: Object = Object::new(0);

#[bot::event]
async fn setup_hook(bot: Bot) {
    bot.tree().sync().guild(TEST_GUILD).await?;
}

#[bot::event]
async fn on_ready(bot: Bot) {
    println!("Logged in as {} (ID: {})", bot.user(), bot.user().id);
}

#[derive(ui::Items)]
struct TimeoutModal {
    member: Member,
    #[item]
    duration: Label,
    #[item]
    reason: Label,
}

impl TimeoutModal {
    fn new(member: Member) -> Self {
        let durations = Select::new().options([
            SelectOption::new("1 minute").value("60"),
            SelectOption::new("5 minutes").value("300"),
            SelectOption::new("10 minutes").value("600"),
            SelectOption::new("30 minutes").value("1800"),
            SelectOption::new("1 hour").value("3600"),
        ]);
        let reason = TextInput::new().style(TextStyle::Short).max_length(256);
        Self {
            member,
            duration: Label::new("Duration", durations).description("How long to timeout the member for."),
            reason: Label::new("Reason", reason).description("The reason for the timeout."),
        }
    }
}

#[ui::modal(title = "Timeout Member")]
impl TimeoutModal {
    async fn on_submit(&self, interaction: Interaction) {
        let duration = Select::from_item(&self.duration.component())?;
        let reason = TextInput::from_item(&self.reason.component())?.value();

        let seconds = duration.values().first().map_or(Ok(60), |seconds| seconds.parse())?;
        let until = utils::utcnow() + Duration::from_secs(seconds);
        self.member.timeout(until).reason(&reason).await?;

        let (member, time) = (self.member.mention(), utils::format_dt(until, None));
        let message = format!("Timeout {member} until {time} with reason: {reason}");
        interaction.response.send_message(message).ephemeral(true).await?;
    }

    async fn on_error(&self, interaction: Interaction, error: discord::Error) {
        interaction.response.send_message("Oops! Something went wrong.").ephemeral(true).await?;
        eprintln!("{error}");
    }
}

/// Timeout a member
#[bot::tree::command(guild = TEST_GUILD)]
#[app_commands::default_permissions(moderate_members = true)]
async fn timeout(interaction: Interaction, member: Member) {
    interaction.response.send_modal(Modal::new(TimeoutModal::new(member))).await?;
}

#[tokio::main]
async fn main() -> discord::Result<()> {
    commands::Bot::new(commands::when_mentioned, Intents::default())
        .run(std::env::var("DISCORD_TOKEN")?)
        .await
}
