//! The bot for `MANUAL_TEST.md`: things that need a person to click. It reads `DISCORD_TOKEN` and
//! `TEST_GUILD_ID` from `.env` and replaces the commands it has in that server.
//!
//! `cargo run --example manual_test --features voice`

use std::time::Duration;

use discord::prelude::*;
use discord::{VoiceState, app_commands::Choice, ui::SelectedChannel};

fn setting(key: &str) -> String {
    let text = std::fs::read_to_string(".env").expect("copy .env.example to .env and fill it in");
    let value = text.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix('='));
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| panic!("no {key} in .env"))
        .to_owned()
}

#[bot::event]
async fn setup_hook(bot: Bot) {
    let guild = Object::new(setting("TEST_GUILD_ID").parse()?);
    bot.add_view(View::new(Forever)).await?;
    bot.tree().copy_global_to(guild)?;
    let commands = bot.tree().sync().guild(guild).await?;
    println!("Synced {} commands", commands.len());
}

#[bot::event]
async fn on_ready(bot: Bot) {
    println!("Ready: {}", bot.user());
}

async fn fruits(_: Interaction, current: String) -> Vec<Choice<String>> {
    let fruits = ["Apple", "Banana", "Cherry", "Mango"].into_iter();
    fruits
        .filter(|f| f.to_lowercase().contains(&current.to_lowercase()))
        .map(|f| Choice::new(f, f.to_owned()))
        .collect()
}

/// Every kind of option
#[bot::tree::command]
#[app_commands::autocomplete(fruit = fruits)]
async fn options(
    interaction: Interaction,
    #[describe("Type to search")] fruit: String,
    #[describe("From 1 to 10")] amount: app_commands::Range<i64, 1, 10>,
    #[describe("A member")] member: Option<Member>,
    #[describe("A text channel")] channel: Option<TextChannel>,
) {
    let member = member.map(|member| member.display_name().to_string());
    let channel = channel.map(|channel| channel.name.clone());
    interaction
        .response
        .send_message(format!("{} {fruit}, {member:?}, {channel:?}", *amount))
        .ephemeral(true)
        .await?;
}

/// Works as a slash command and with a mention
#[bot::hybrid_command]
async fn both(ctx: Context) {
    let kind = if ctx.interaction.is_some() { "a slash command" } else { "a message" };
    ctx.send(format!("You used {kind}.")).await?;
}

/// Thinks for four seconds, then follows up
#[bot::tree::command]
async fn slow(interaction: Interaction) {
    interaction.response.defer().thinking(true).await?;
    tokio::time::sleep(Duration::from_secs(4)).await;
    interaction.followup().send("Done.").await?;
}

#[bot::tree::context_menu(name = "Who is this")]
async fn who(interaction: Interaction, member: Member) {
    interaction.response.send_message(member.display_name()).ephemeral(true).await?;
}

#[bot::tree::context_menu(name = "How long")]
async fn how_long(interaction: Interaction, message: Message) {
    let length = message.content.chars().count();
    interaction.response.send_message(format!("{length} characters")).ephemeral(true).await?;
}

#[derive(Default)]
struct Parts {
    clicks: u32,
}

#[ui::view(timeout = 30)]
impl Parts {
    #[ui::button(label = "Count")]
    async fn count(&mut self, interaction: Interaction, button: Button) {
        self.clicks += 1;
        button.set_label(format!("{} clicks", self.clicks));
        interaction.response.edit_message().view(self.view()).await?;
    }

    #[ui::button(label = "Form", style = ButtonStyle::Green)]
    async fn form(&self, interaction: Interaction, button: Button) {
        interaction.response.send_modal(Modal::new(Form::default())).await?;
    }

    #[ui::select(cls = UserSelect, placeholder = "Users", max_values = 3)]
    async fn users(&self, interaction: Interaction, select: UserSelect) {
        let names: Vec<_> = select.values().iter().map(|user| user.display_name().to_string()).collect();
        interaction.response.send_message(names.join(", ")).ephemeral(true).await?;
    }

    #[ui::select(cls = ChannelSelect, placeholder = "A channel")]
    async fn channel(&self, interaction: Interaction, select: ChannelSelect) {
        let name = match select.values().into_iter().next() {
            Some(SelectedChannel::Channel(channel)) => channel.name.clone(),
            Some(SelectedChannel::Thread(thread)) => thread.name.clone(),
            None => "nothing".to_owned(),
        };
        interaction.response.send_message(name).ephemeral(true).await?;
    }

    async fn on_timeout(&mut self) {
        println!("The view timed out after {} clicks", self.clicks);
    }
}

#[derive(ui::Items)]
struct Form {
    #[item(TextInput::new().label("Name"))]
    name: TextInput,
    #[item(TextInput::new().label("Story").style(TextStyle::Paragraph).required(false))]
    story: TextInput,
}

#[ui::modal(title = "A form")]
impl Form {
    async fn on_submit(&self, interaction: Interaction) {
        let text = format!("{}: {}", self.name.value(), self.story.value());
        interaction.response.send_message(text).ephemeral(true).await?;
    }
}

/// Buttons, menus and a form
#[bot::tree::command]
async fn parts(interaction: Interaction) {
    interaction.response.send_message("Try these").view(View::new(Parts::default())).await?;
}

/// The newer layout components
#[bot::tree::command]
async fn layout(interaction: Interaction) {
    let view = LayoutView::new(());
    let container =
        Container::new(TextDisplay::new("# Title\nInside a box")).accent_colour(Colour::blurple());
    container.add_item(Separator::new())?;
    container.add_item(TextDisplay::new("Under the line"))?;
    view.add_item(container)?;
    interaction.response.send_message("").view(view).await?;
}

struct Forever;

#[ui::view(timeout = None)]
impl Forever {
    #[ui::button(label = "Still here?", custom_id = "manual_test:forever")]
    async fn press(&self, interaction: Interaction, button: Button) {
        interaction.response.send_message("Yes.").ephemeral(true).await?;
    }
}

/// A button that works after a restart
#[bot::tree::command]
async fn forever(interaction: Interaction) {
    interaction.response.send_message("Restart the bot, then press").view(View::new(Forever)).await?;
}

#[bot::event]
async fn on_voice_state_update(member: Member, before: VoiceState, after: VoiceState) {
    println!("{} voice: {} -> {}", member.display_name(), before.channel.is_some(), after.channel.is_some());
}

/// Joins your voice channel, plays five seconds of a tone and leaves
#[cfg(feature = "voice")]
#[bot::tree::command]
#[app_commands::guild_only]
async fn tone(interaction: Interaction) {
    use discord::abc::Connectable as _;

    let state = interaction.user.as_member().and_then(|member| member.voice());
    let Some(channel) = state.and_then(|state| state.channel) else {
        interaction.response.send_message("Join a voice channel first.").ephemeral(true).await?;
        return;
    };
    interaction.response.defer().await?;
    let voice = channel.connect().await?;
    // 48 kHz, stereo, 16 bits
    let samples = (0..48_000 * 5).flat_map(|n| {
        let sample = (f64::from(n) * 440.0 * std::f64::consts::TAU / 48_000.0).sin() * 6000.0;
        [sample as i16; 2]
    });
    let bytes: Vec<u8> = samples.flat_map(i16::to_le_bytes).collect();
    let (ended, end) = tokio::sync::oneshot::channel();
    voice
        .play(discord::PCMAudio::new(std::io::Cursor::new(bytes)))
        .after(|error| drop(ended.send(error)))
        .await?;
    let error = end.await?;
    voice.disconnect().await?;
    interaction.followup().send(error.map_or("Played.".to_owned(), |error| error.to_string())).await?;
}

#[tokio::main]
async fn main() -> discord::Result<()> {
    commands::Bot::new(commands::when_mentioned, Intents::default()).run(setting("DISCORD_TOKEN")).await
}
