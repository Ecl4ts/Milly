//! Components that look like an embed. Mention the bot, then say `embed`.

use discord::prelude::*;

/// The address of a random picture of a dog.
async fn random_dog(web: &reqwest::Client) -> discord::Result<String> {
    let text = web.get("https://random.dog/woof.json").send().await?.error_for_status()?.text().await?;
    let json: serde_json::Value = serde_json::from_str(&text)?;
    json["url"].as_str().map(str::to_owned).ok_or_else(|| discord::Error::msg("random.dog sent no address"))
}

// Only fields with `#[item]` go into the message by themselves. The others are inside `container`, and are
// here so that the buttons can change them.
#[derive(ui::Items)]
struct EmbedLikeView {
    #[item]
    container: Container,
    text: TextDisplay,
    thumbnail: Thumbnail,
    row: ActionRow,
}

impl EmbedLikeView {
    fn new(url: String) -> Self {
        let text =
            TextDisplay::new("This is a random dog image! Press the button to change it and this text!");
        let thumbnail = Thumbnail::new(url);
        let row = ActionRow::new(());
        let container =
            Container::new((Section::new(&text, &thumbnail), &row)).accent_colour(Colour::blurple());
        Self { container, text, thumbnail, row }
    }
}

#[ui::view]
impl EmbedLikeView {
    #[ui::button(label = "New Image", style = ButtonStyle::Gray, parent = row)]
    async fn new_image(&self, interaction: Interaction, button: Button) {
        let url = random_dog(&interaction.client().data::<reqwest::Client>()).await?;
        self.thumbnail.set_media(url);
        interaction.response.edit_message().view(self.view()).await?;
    }

    #[ui::button(label = "Change Text", style = ButtonStyle::Primary, parent = row)]
    async fn change_text(&self, interaction: Interaction, button: Button) {
        interaction.response.send_modal(Modal::new(ChangeTextModal::new(&self.text, self.view()))).await?;
    }
}

#[derive(ui::Items)]
struct ChangeTextModal {
    #[item]
    new_text: TextInput,
    text: TextDisplay,
    view: ui::AnyView,
}

impl ChangeTextModal {
    fn new(text: &TextDisplay, view: ui::AnyView) -> Self {
        let new_text =
            TextInput::new().label("The new text").style(TextStyle::Long).default(text.get_content());
        Self { new_text, text: text.clone(), view }
    }
}

#[ui::modal(title = "Change Text")]
impl ChangeTextModal {
    async fn on_submit(&self, interaction: Interaction) {
        self.text.set_content(self.new_text.value());
        interaction.response.edit_message().view(&self.view).await?;
    }
}

/// Sends a random picture of a dog.
#[bot::command]
async fn embed(ctx: Context) {
    let url = random_dog(&ctx.bot.data::<reqwest::Client>()).await?;
    ctx.send("").view(LayoutView::new(EmbedLikeView::new(url))).await?;
}

#[bot::event]
async fn on_ready(bot: Bot) {
    println!("Logged in as {} (ID: {})", bot.user(), bot.user().id);
}

#[tokio::main]
async fn main() -> discord::Result<()> {
    // Only needed because this library builds reqwest without a default TLS library.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

    let bot = commands::Bot::new(commands::when_mentioned, Intents::default());
    // One HTTP client for the whole bot.
    bot.set_data(reqwest::Client::new());
    bot.run(std::env::var("DISCORD_TOKEN")?).await
}
