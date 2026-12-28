//! Parameters of slash commands: ranges, unions, choices and your own types.
//! Set `MY_GUILD` to the ID of your server first.

use discord::app_commands::{OptionValue, Range, Transform, Transformer};
use discord::prelude::*;

const MY_GUILD: Object = Object::new(0);

#[bot::event]
async fn setup_hook(bot: Bot) {
    bot.tree().copy_global_to(MY_GUILD)?;
    bot.tree().sync().guild(MY_GUILD).await?;
}

#[bot::event]
async fn on_ready(bot: Bot) {
    println!("Logged in as {} (ID: {})", bot.user(), bot.user().id);
}

// A transformer converts what the user typed before the command runs. Discord enforces the limits of a
// `Range`, whose upper limit can be left out.
/// Adds two numbers together
#[bot::tree::command]
async fn add(
    interaction: Interaction,
    #[describe("The first number to add")] first: Range<i64, 0, 100>,
    #[describe("The second number to add")] second: Range<i64, 0>,
) {
    let sum = first.saturating_add(*second);
    interaction.response.send_message(format!("{} + {} = {sum}", *first, *second)).ephemeral(true).await?;
}

/// The channel types of the variants are the ones that users can pick.
#[derive(app_commands::Union)]
enum VoiceOrText {
    Voice(VoiceChannel),
    Text(TextChannel),
}

/// Shows basic channel info for a text or voice channel.
#[bot::tree::command(name = "channel-info")]
async fn channel_info(
    interaction: Interaction,
    #[describe("The channel to get info of")] channel: VoiceOrText,
) {
    let (type_, name, id, created_at) = match &channel {
        VoiceOrText::Voice(channel) => ("Voice", &channel.name, channel.id, channel.created_at()),
        VoiceOrText::Text(channel) => ("Text", &channel.name, channel.id, channel.created_at()),
    };
    let embed = Embed::new()
        .title("Channel Info")
        .add_field("Name", name)
        .add_field("ID", id)
        .add_field("Type", type_)
        .set_footer("Created")
        .timestamp(created_at);
    interaction.response.send_message("").embed(embed).await?;
}

/// `Literal['Buy', 'Sell']`: Discord offers the names as choices.
#[derive(Debug, commands::Literal)]
enum Action {
    Buy,
    Sell,
}

/// Interact with the shop
#[bot::tree::command]
async fn shop(
    interaction: Interaction,
    #[describe("The action to do in the shop")] action: Action,
    #[describe("The target item")] item: String,
) {
    interaction.response.send_message(format!("Action: {action:?}\nItem: {item}")).await?;
}

/// The command gets the variant, users see its name.
#[derive(Debug, app_commands::Enum)]
enum Fruits {
    Apple,
    Banana,
    Cherry,
    Dragonfruit,
}

/// Choose a fruit!
#[bot::tree::command]
async fn fruit(interaction: Interaction, #[describe("The fruit to choose")] fruit: Fruits) {
    interaction.response.send_message(format!("{fruit:?}")).await?;
}

/// The numbers of a text such as `1, 2`.
fn numbers<const N: usize>(value: &OptionValue) -> discord::Result<[i64; N]> {
    let numbers = value.to_string().split(',').map(|x| x.trim().parse()).collect::<Result<Vec<i64>, _>>()?;
    numbers.try_into().map_err(|_| discord::Error::msg(format!("expected {N} numbers")))
}

#[derive(Debug)]
struct Point {
    x: i64,
    y: i64,
}

struct PointTransformer;

impl Transformer for PointTransformer {
    type Output = Point;

    async fn transform(_: &Interaction, value: OptionValue) -> discord::Result<Point> {
        let [x, y] = numbers(&value)?;
        Ok(Point { x, y })
    }
}

#[bot::tree::command]
async fn graph(interaction: Interaction, point: Transform<Point, PointTransformer>) {
    interaction.response.send_message(format!("x = {}, y = {}", point.x, point.y)).await?;
}

/// A type of your own can also be its own transformer.
#[derive(Debug)]
struct Point3D {
    x: i64,
    y: i64,
    z: i64,
}

impl Transformer for Point3D {
    type Output = Self;

    async fn transform(_: &Interaction, value: OptionValue) -> discord::Result<Self> {
        let [x, y, z] = numbers(&value)?;
        Ok(Self { x, y, z })
    }
}

#[bot::tree::command]
async fn graph3d(interaction: Interaction, point: Point3D) {
    let Point3D { x, y, z } = point;
    interaction.response.send_message(format!("x = {x}, y = {y}, z = {z}")).await?;
}

#[tokio::main]
async fn main() -> discord::Result<()> {
    commands::Bot::new(commands::when_mentioned, Intents::default())
        .run(std::env::var("DISCORD_TOKEN")?)
        .await
}
