//! A form with a menu, text fields and a file upload that sends a report to a channel.
//! Set `TEST_GUILD` and `REPORTS_CHANNEL_ID` to your own IDs, then use `/report`.

use discord::MediaGalleryItem;
use discord::prelude::*;

const REPORTS_CHANNEL_ID: u64 = 0;
const TEST_GUILD: Object = Object::new(0);

#[bot::event]
async fn setup_hook(bot: Bot) {
    bot.tree().sync().guild(TEST_GUILD).await?;
}

#[bot::event]
async fn on_ready(bot: Bot) {
    println!("Logged in as {} (ID: {})", bot.user(), bot.user().id);
}

fn topics() -> Select {
    Select::new().placeholder("Choose a topic...").options([
        SelectOption::new("Bug").description("Report a bug in the bot"),
        SelectOption::new("Feedback").description("Provide feedback or suggestions"),
        SelectOption::new("Feature Request").description("Request a new feature"),
        SelectOption::new("Performance").description("Report performance issues"),
        SelectOption::new("UI/UX").description("Report user interface or experience issues"),
        SelectOption::new("Security").description("Report security vulnerabilities"),
        SelectOption::new("Other").description("Other types of reports"),
    ])
}

fn title_input() -> TextInput {
    TextInput::new().placeholder("The bot does not respond to commands").max_length(120)
}

fn description_input() -> TextInput {
    TextInput::new()
        .style(TextStyle::Paragraph)
        .placeholder("When I use /ping, the bot does not respond at all. There are no error messages.")
        .max_length(2000)
}

#[derive(ui::Items)]
struct ReportModal {
    #[item(Label::new("Topic", topics()).description("Select the topic of the report."))]
    topic: Label,
    #[item(Label::new("Title", title_input()).description("A short title for the report."))]
    report_title: Label,
    #[item(Label::new("Description", description_input()).description("A detailed description of the report."))]
    description: Label,
    #[item(
        Label::new("Images", FileUpload::new().max_values(10).custom_id("report_images").required(false))
            .description("Upload any relevant images for your report (optional).")
    )]
    images: Label,
    #[item(TextDisplay::new(
        "Please ensure your report follows the server rules. Any kind of abuse will result in a ban."
    ))]
    #[allow(dead_code)]
    footer: TextDisplay,
}

impl ReportModal {
    fn to_view(&self, interaction: &Interaction) -> discord::Result<LayoutView> {
        let topic = Select::from_item(&self.topic.component())?.values().join(", ");
        let title = TextInput::from_item(&self.report_title.component())?.value();
        let description = TextInput::from_item(&self.description.component())?.value();
        let files = FileUpload::from_item(&self.images.component())?.values();

        let container = Container::new([
            TextDisplay::new(format!("-# User Report\n## {topic}")),
            TextDisplay::new(format!("### {title}")),
            TextDisplay::new(format!(">>> {description}")),
        ]);
        if !files.is_empty() {
            container
                .add_item(MediaGallery::new(files.iter().map(|file| MediaGalleryItem::new(&file.url))))?;
        }
        let user = &interaction.user;
        let time = utils::format_dt(interaction.created_at(), utils::TimestampStyle::FullDateShortTime);
        container
            .add_item(TextDisplay::new(format!("-# Reported by {user} (ID: {}) | {time}", user.id())))?;

        let view = LayoutView::new(());
        view.add_item(container)?;
        Ok(view)
    }
}

#[ui::modal(title = "Your Report")]
impl ReportModal {
    async fn on_submit(&self, interaction: Interaction) {
        let view = self.to_view(&interaction)?;
        interaction.client().get_partial_messageable(REPORTS_CHANNEL_ID).send("").view(&view).await?;
        let thanks = "Thank you for your report! We will look into it shortly.";
        interaction.response.send_message(thanks).ephemeral(true).await?;
    }

    async fn on_error(&self, interaction: Interaction, error: discord::Error) {
        interaction.response.send_message("Oops! Something went wrong.").ephemeral(true).await?;
        eprintln!("{error}");
    }
}

/// Report an issue or provide feedback.
#[bot::tree::command(guild = TEST_GUILD)]
async fn report(interaction: Interaction) {
    interaction.response.send_modal(Modal::new(ReportModal::default())).await?;
}

#[tokio::main]
async fn main() -> discord::Result<()> {
    commands::Bot::new(commands::when_mentioned, Intents::default())
        .run(std::env::var("DISCORD_TOKEN")?)
        .await
}
