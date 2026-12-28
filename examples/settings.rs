//! A settings menu made of components. Mention the bot, then say `settings`, and `send` to use them.

use std::sync::Mutex;

use discord::abc::Snowflake as _;
use discord::prelude::*;
use discord::{ChannelType, SeparatorSpacing};

/// What the menu changes. A real bot would have one of these for each guild, in a database.
struct Settings {
    fruit: &'static str,
    channel: Option<u64>,
    members: Vec<u64>,
    count: usize,
    silent: bool,
}

const FRUITS: [(&str, &str); 7] = [
    ("Apple", "🍎"),
    ("Banana", "🍌"),
    ("Orange", "🍊"),
    ("Grape", "🍇"),
    ("Mango", "🥭"),
    ("Watermelon", "🍉"),
    ("Coconut", "🥥"),
];

/// Changes the settings of the bot.
fn change(interaction: &Interaction, change: impl FnOnce(&mut Settings)) {
    change(&mut interaction.client().data::<Mutex<Settings>>().lock().unwrap());
}

/// Shows the message again after one of its items has changed.
async fn update(interaction: &Interaction, view: Option<ui::AnyView>) -> discord::Result<()> {
    if let Some(view) = view {
        interaction.response.edit_message().view(view).await?;
    }
    Ok(())
}

fn count_button(settings: &Settings) -> Button {
    Button::new().label(settings.count.to_string()).style(ButtonStyle::Secondary).callback_with_self(
        |button, interaction| async move {
            interaction.response.send_modal(Modal::new(CountModal::new(button))).await?;
            Ok(())
        },
    )
}

fn show_notifications(button: &Button, silent: bool) {
    let (label, emoji, style) =
        if silent { ("Disabled", "🔕", ButtonStyle::Red) } else { ("Enabled", "🔔", ButtonStyle::Green) };
    button.set_label(label);
    button.set_emoji(emoji);
    button.set_style(style);
}

fn notification_button(settings: &Settings) -> Button {
    let button = Button::new().callback_with_self(|button, interaction| async move {
        let mut silent = false;
        change(&interaction, |settings| {
            settings.silent = !settings.silent;
            silent = settings.silent;
        });
        show_notifications(&button, silent);
        update(&interaction, button.view()).await
    });
    show_notifications(&button, settings.silent);
    button
}

fn fruit_options(selected: &str) -> Vec<SelectOption> {
    let option = |(name, emoji): (&str, &str)| SelectOption::new(name).emoji(emoji).default(name == selected);
    FRUITS.into_iter().map(option).collect()
}

fn fruit_select(settings: &Settings) -> Select {
    Select::new().placeholder("Select a fruit").options(fruit_options(settings.fruit)).callback_with_self(
        |select, interaction| async move {
            let values = select.values();
            if let Some((name, _)) =
                FRUITS.into_iter().find(|(name, _)| values.iter().any(|value| value == name))
            {
                change(&interaction, |settings| settings.fruit = name);
                select.set_options(fruit_options(name));
            }
            update(&interaction, select.view()).await
        },
    )
}

fn channel_select(settings: &Settings) -> ChannelSelect {
    ChannelSelect::new()
        .placeholder("Select a channel")
        .channel_types([ChannelType::Text, ChannelType::PublicThread])
        .min_values(0)
        .max_values(1)
        .default_values(settings.channel)
        .callback_with_self(|select, interaction| async move {
            let channel = select.values().first().map(|channel| channel.id());
            change(&interaction, |settings| settings.channel = channel);
            select.set_default_values(channel);
            update(&interaction, select.view()).await
        })
}

fn member_select(settings: &Settings) -> UserSelect {
    UserSelect::new()
        .placeholder("Select members")
        .min_values(0)
        .max_values(5)
        .default_values(settings.members.clone())
        .callback_with_self(|select, interaction| async move {
            let members: Vec<u64> = select.values().iter().map(|member| member.id()).collect();
            select.set_default_values(members.clone());
            change(&interaction, |settings| settings.members = members);
            update(&interaction, select.view()).await
        })
}

#[derive(ui::Items)]
struct SettingsView {
    #[item]
    container: Container,
    #[item]
    row: ActionRow,
}

impl SettingsView {
    fn new(settings: &Settings) -> Self {
        let large = || Separator::new().spacing(SeparatorSpacing::Large);
        let container = Container::new((
            "# Settings\n-# This is an example to showcase how to do settings.",
            large(),
            Section::new(
                "## Emoji Count\n-# This is the number of times the emoji will be repeated in the message.",
                count_button(settings),
            ),
            Separator::new().spacing(SeparatorSpacing::Small),
            Section::new(
                "## Notification Settings\n-# This controls whether the bot will use silent messages or not.",
                notification_button(settings),
            ),
            large(),
            "## Fruit Selection\n-# This is the fruit that is shown in the message.",
            ActionRow::new(fruit_select(settings)),
            "## Channel Selection\n-# This is the channel where the message will be sent.",
            ActionRow::new(channel_select(settings)),
            "## Member Selection\n-# These are the members that will be mentioned in the message.",
            ActionRow::new(member_select(settings)),
        ));
        Self { container, row: ActionRow::new(()) }
    }
}

#[ui::view]
impl SettingsView {
    #[ui::button(label = "Finish", style = ButtonStyle::Green, parent = row)]
    async fn finish(&self, interaction: Interaction, button: Button) {
        // The menu has been saving all along, so this only removes it.
        interaction.response.edit_message().view(self.view()).await?;
        interaction.followup().send("Settings saved.").ephemeral(true).await?;
        self.stop();
        interaction.delete_original_response().await?;
    }
}

#[derive(ui::Items)]
struct CountModal {
    #[item]
    count: TextInput,
    button: Button,
}

impl CountModal {
    fn new(button: Button) -> Self {
        let count = TextInput::new().label("Count").style(TextStyle::Short).default("1").required(true);
        Self { count, button }
    }
}

#[ui::modal(title = "Set emoji count")]
impl CountModal {
    async fn on_submit(&self, interaction: Interaction) {
        // More than this would not fit into a message.
        let Some(count @ 0..=100) = self.count.value().parse::<usize>().ok() else {
            interaction
                .response
                .send_message("Invalid count. Please enter a number.")
                .ephemeral(true)
                .await?;
            return;
        };
        change(&interaction, |settings| settings.count = count);
        self.button.set_label(count.to_string());
        update(&interaction, self.button.view()).await?;
    }
}

/// Shows the settings menu.
#[bot::command]
async fn settings(ctx: Context) {
    let view = SettingsView::new(&ctx.bot.data::<Mutex<Settings>>().lock().unwrap());
    ctx.send("").view(LayoutView::new(view)).await?;
}

/// Sends the message with the current settings.
#[bot::command]
async fn send(ctx: Context) {
    let (channel, text, silent) = {
        let settings = ctx.bot.data::<Mutex<Settings>>();
        let settings = settings.lock().unwrap();
        let mentions: Vec<String> = settings.members.iter().map(|id| format!("<@{id}>")).collect();
        let emoji =
            FRUITS.into_iter().find(|(name, _)| *name == settings.fruit).map_or("", |(_, emoji)| emoji);
        (
            settings.channel,
            format!("{} {}", mentions.join(" "), emoji.repeat(settings.count)),
            settings.silent,
        )
    };
    let Some(channel) = channel else {
        ctx.send("No channel is configured. Please use the settings command to set one.").await?;
        return;
    };
    ctx.bot.get_partial_messageable(channel).send(text).silent(silent).await?;
}

#[bot::event]
async fn on_ready(bot: Bot) {
    println!("Logged in as {} (ID: {})", bot.user(), bot.user().id);
}

#[tokio::main]
async fn main() -> discord::Result<()> {
    let bot = commands::Bot::new(commands::when_mentioned, Intents::default());
    bot.set_data(Mutex::new(Settings {
        fruit: "Apple",
        channel: None,
        members: Vec::new(),
        count: 1,
        silent: false,
    }));
    bot.run(std::env::var("DISCORD_TOKEN")?).await
}
