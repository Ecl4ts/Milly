//! Hybrid commands against the mock server: every command is used with a prefix and as a slash command.

mod common;

use common::{World, world};
use discord::app_commands::{AnyCommand, Choice, locale_str};
use discord::ext::commands::{self, FlagConverter as _};
use discord::prelude::*;
use discord_mock::data;
use serde_json::{Value, json};

const SENT: &str = "/channels/{id}/messages";

fn option(name: &str, kind: u8, value: impl Into<Value>) -> Value {
    json!({ "name": name, "type": kind, "value": value.into() })
}

/// An interaction that was just made: answers to old ones go to the channel.
fn fresh(number: u64) -> u64 {
    discord::utils::time_snowflake(discord::utils::utcnow(), false) + number
}

impl World {
    async fn say(&mut self, content: &str) -> String {
        self.gateway.event("MESSAGE_CREATE", data::message(1, content)).await;
        self.mock.expect("POST", SENT).await.json()["content"].as_str().unwrap().to_owned()
    }
    async fn slash(&mut self, id: u64, name: &str, options: Vec<Value>) -> Value {
        let id = fresh(id);
        let command = json!({ "id": "77", "type": 1, "name": name, "options": options });
        self.gateway.event("INTERACTION_CREATE", data::interaction(id, 2, command)).await;
        self.response(id).await["data"].clone()
    }
    async fn app(&self, name: &str) -> Value {
        let tree = self.bot.tree();
        tree.get_command(name).await.unwrap().unwrap().to_dict(&tree)
    }
}

async fn bot_world() -> World {
    world(vec![data::guild()]).await
}

/// Failures are answered with their text, so the tests can see them.
#[bot::event]
async fn on_command_error(ctx: Context, error: CommandError) {
    ctx.send(format!("error: {error}")).await?;
}

/// Orders food.
#[bot::hybrid_command(aliases = ["eat"])]
#[app_commands::describe(amount = "How many")]
async fn order(
    ctx: Context,
    #[choices([Choice::new("Soup", "soup"), Choice::new("Salad", "salad")])] dish: String,
    #[default(1)] amount: i64,
    #[describe("Who eats")]
    #[rename("guest")]
    member: Option<Member>,
) {
    let member = member.map(|member| member.display_name().to_owned());
    ctx.send(format!("{dish} {amount} {member:?} {}", ctx.interaction.is_some())).await?;
}

#[tokio::test]
async fn a_hybrid_command_works_both_ways() {
    let mut world = bot_world().await;
    assert_eq!(world.say("!order soup 2 alice").await, "soup 2 Some(\"alice\") false");
    assert_eq!(world.say("!eat soup").await, "soup 1 None false");
    let reply = world.slash(1, "order", vec![option("dish", 3, "salad"), option("amount", 4, 3)]).await;
    assert_eq!(reply["content"], "salad 3 None true");
}

#[tokio::test]
async fn the_slash_side_is_described_by_the_attributes() {
    let world = bot_world().await;
    let command = world.bot.get_command("order").unwrap();
    assert!(command.is_hybrid());
    assert_eq!(command.app_command().unwrap().name(), "order");
    let payload = world.app("order").await;
    assert_eq!(payload["description"], "Orders food.");
    let options = payload["options"].as_array().unwrap();
    assert_eq!(options[0]["choices"][1], json!({ "name": "Salad", "value": "salad" }));
    assert_eq!((&options[1]["type"], &options[1]["description"]), (&json!(4), &json!("How many")));
    assert_eq!(options[1]["required"], false);
    assert_eq!((&options[2]["name"], &options[2]["description"]), (&json!("guest"), &json!("Who eats")));
}

// Names

#[bot::hybrid_command(name = locale_str::new("shown").extra("key", "value"), description = "Shown text")]
#[commands::guild_only]
#[commands::is_nsfw]
#[app_commands::guild_install]
async fn named(ctx: Context) {
    ctx.send("named").await?;
}

#[bot::hybrid_command(with_app_command = false)]
async fn plain(ctx: Context) {
    ctx.send("plain").await?;
}

#[tokio::test]
async fn names_and_limits_apply_to_both_sides() {
    let mut world = bot_world().await;
    let command = world.bot.get_command("shown").unwrap();
    assert_eq!(command.description(), "Shown text");
    let payload = world.app("shown").await;
    assert_eq!((&payload["description"], &payload["nsfw"]), (&json!("Shown text"), &json!(true)));
    assert_eq!(payload["integration_types"], json!([0]));
    assert!(world.bot.get_command("plain").unwrap().app_command().is_none());
    assert!(world.bot.tree().get_command("plain").await.unwrap().is_none());
    assert_eq!(world.say("!plain").await, "plain");
}

// Groups

/// Manages tags.
#[bot::hybrid_group(fallback = "show")]
async fn tag(ctx: Context, name: String) {
    ctx.send(format!("show {name}")).await?;
}

/// Makes a tag.
#[bot::hybrid_command(parent = tag)]
async fn create(ctx: Context, name: String, #[rest] text: String) {
    ctx.send(format!("create {name}: {text}")).await?;
}

#[bot::hybrid_group(parent = tag)]
async fn alias(ctx: Context) {
    ctx.send("alias").await?;
}

#[bot::hybrid_command(parent = alias)]
async fn remove(ctx: Context, name: String) {
    ctx.send(format!("{} {name}", ctx.command().unwrap().qualified_name())).await?;
}

#[bot::tree::command(parent = tag)]
async fn slash_only(interaction: Interaction) {
    interaction.response.send_message("slash only").await?;
}

#[tokio::test]
async fn groups_run_their_fallback_and_subcommands() {
    let mut world = bot_world().await;
    assert_eq!(world.say("!tag hi").await, "show hi");
    assert_eq!(world.say("!tag create hi some text").await, "create hi: some text");
    assert_eq!(world.say("!tag alias remove hi").await, "tag alias remove hi");
    let sub = |name: &str, options: Value| vec![json!({ "name": name, "type": 1, "options": options })];
    let name = || option("name", 3, "hi");
    assert_eq!(world.slash(1, "tag", sub("show", json!([name()]))).await["content"], "show hi");
    let create = sub("create", json!([name(), option("text", 3, "a b")]));
    assert_eq!(world.slash(2, "tag", create).await["content"], "create hi: a b");
    let remove = json!([{ "name": "alias", "type": 2, "options": sub("remove", json!([name()])) }]);
    let reply = world.slash(3, "tag", remove.as_array().unwrap().clone()).await;
    assert_eq!(reply["content"], "tag alias remove hi");
    assert_eq!(world.slash(4, "tag", sub("slash_only", json!([]))).await["content"], "slash only");

    let payload = world.app("tag").await;
    assert_eq!(payload["description"], "Manages tags.");
    let mut names: Vec<_> =
        payload["options"].as_array().unwrap().iter().map(|o| o["name"].clone()).collect();
    names.sort_by_key(Value::to_string);
    assert_eq!(names, ["alias", "create", "show", "slash_only"]);
}

// Conversion

#[derive(commands::FlagConverter)]
struct BanFlags {
    /// Who it is.
    member: Member,
    #[flag(default = 1)]
    days: i64,
    reason: Option<String>,
}

/// Not a real ban.
#[bot::hybrid_command]
async fn pretend(ctx: Context, #[rest] flags: BanFlags) {
    let BanFlags { member, days, reason } = flags;
    ctx.send(format!("{} {days} {reason:?}", member.display_name())).await?;
}

#[tokio::test]
async fn flags_become_options() {
    assert_eq!(BanFlags::get_flags().len(), 3);
    let mut world = bot_world().await;
    assert_eq!(world.say("!pretend member: alice days: 3").await, "alice 3 None");
    let options = world.app("pretend").await["options"].clone();
    let kinds: Vec<_> = options.as_array().unwrap().iter().map(|o| (&o["name"], &o["type"])).collect();
    assert_eq!(
        kinds,
        [(&json!("member"), &json!(6)), (&json!("days"), &json!(4)), (&json!("reason"), &json!(3))]
    );
    // Not in the cache: Discord sends the member along with the command.
    let id = fresh(1);
    let command = json!({
        "id": "77", "type": 1, "name": "pretend",
        "options": [option("member", 6, "200000000000000000"), option("reason", 3, "two words")],
        "resolved": {
            "users": { "200000000000000000": data::user(200000000000000000, "dave") },
            "members": { "200000000000000000": { "roles": [], "joined_at": null, "permissions": "0", "flags": 0 } },
        },
    });
    world.gateway.event("INTERACTION_CREATE", data::interaction(id, 2, command)).await;
    assert_eq!(world.response(id).await["data"]["content"], "dave 1 Some(\"two words\")");
}

#[derive(commands::Literal, Debug)]
enum Size {
    Small,
    Large,
}

#[derive(commands::Union, Debug)]
enum Target {
    Member(Member),
    Role(Role),
}

#[bot::hybrid_command]
async fn convert(ctx: Context, size: Size, numbers: commands::Greedy<i64>, colour: Option<Colour>) {
    ctx.send(format!("{size:?} {:?} {:?}", numbers.to_vec(), colour.map(|c| c.value))).await?;
}

#[bot::hybrid_command]
async fn target(ctx: Context, target: Target) {
    let kind = match target {
        Target::Member(member) => member.mention(),
        Target::Role(role) => role.mention(),
    };
    ctx.send(kind).await?;
}

#[tokio::test]
async fn converters_read_the_text_of_an_option() {
    let mut world = bot_world().await;
    let sizes = world.app("convert").await["options"][0]["choices"].clone();
    let all = vec![
        option("size", 3, sizes[0]["value"].clone()),
        option("numbers", 3, "1 2 3"),
        option("colour", 3, "#ff0000"),
    ];
    assert_eq!(world.slash(1, "convert", all).await["content"], "Small [1, 2, 3] Some(16711680)");
    let bad = vec![
        option("size", 3, sizes[1]["value"].clone()),
        option("numbers", 3, "1"),
        option("colour", 3, "nope"),
    ];
    let reply = world.slash(2, "convert", bad).await;
    assert_eq!(reply["content"], "error: Colour \"nope\" is invalid.");
    assert_eq!(world.app("target").await["options"][0]["type"], 9);
}

// Checks and errors

async fn nobody(_ctx: Context) -> discord::Result<bool> {
    Ok(false)
}

#[bot::hybrid_command]
#[commands::check(nobody)]
async fn closed(ctx: Context) {
    ctx.send("open").await?;
}

#[bot::hybrid_command]
async fn broken(ctx: Context) {
    let _ = ctx;
    return Err(discord::Error::msg("oh no"));
}

#[tokio::test]
async fn failures_reach_on_command_error_from_both_sides() {
    let mut world = bot_world().await;
    let text = world.say("!closed").await;
    assert_eq!(text, "error: The check functions for command closed failed.");
    assert_eq!(world.slash(1, "closed", vec![]).await["content"], text.as_str());
    assert!(world.say("!broken").await.contains("oh no"));
    assert!(world.slash(2, "broken", vec![]).await["content"].as_str().unwrap().contains("oh no"));
}

// Answers

#[bot::hybrid_command]
async fn slow(ctx: Context) {
    ctx.defer().ephemeral(true).await?;
    ctx.send("done").await?;
}

#[bot::hybrid_command]
async fn secret(ctx: Context) {
    let message = ctx.send("psst").ephemeral(true).await?;
    message.edit().content("gone").await?;
}

#[tokio::test]
async fn answers_go_through_the_interaction() {
    let mut world = bot_world().await;
    let webhook = "/webhooks/{id}/{token}";
    world.mock.on("POST", webhook, |request| {
        discord_mock::Reply::json(data::sent_message(9000, "4000", &request.json()))
    });
    world.mock.on("GET", "/webhooks/{id}/{token}/messages/{message}", |_| {
        discord_mock::Reply::json(data::sent_message(9000, "4000", &json!({ "content": "psst" })))
    });
    world.mock.on("PATCH", "/webhooks/{id}/{token}/messages/{message}", |request| {
        discord_mock::Reply::json(data::sent_message(9000, "4000", &request.json()))
    });
    assert_eq!(world.slash(1, "secret", vec![]).await["flags"], 64);
    let edit = world.mock.expect("PATCH", "/webhooks/{id}/{token}/messages/{message}").await;
    assert_eq!(edit.json()["content"], "gone");
    assert_eq!(world.slash(2, "slow", vec![]).await["flags"], 64);
    assert_eq!(world.mock.expect("POST", webhook).await.json()["content"], "done");
    // Without an interaction, `defer` does nothing.
    assert_eq!(world.say("!slow").await, "done");
}

// Cogs

struct Shop {
    stock: Vec<&'static str>,
}

#[commands::cog]
impl Shop {
    /// Buys something.
    #[commands::hybrid_command]
    async fn buy(&self, ctx: Context, #[autocomplete(self.items)] item: String) {
        ctx.send(format!("{} {item}", self.stock.contains(&item.as_str()))).await?;
    }

    async fn items(&self, _interaction: Interaction, current: String) -> Vec<Choice<String>> {
        let items = self.stock.iter().filter(|item| item.starts_with(&current));
        items.map(|item| Choice::new(*item, (*item).to_owned())).collect()
    }

    #[commands::hybrid_group]
    async fn shelf(&self, ctx: Context) {
        ctx.send("which one?").await?;
    }

    #[commands::hybrid_command(parent = shelf)]
    async fn count(&self, ctx: Context) {
        ctx.send(self.stock.len().to_string()).await?;
    }
}

#[tokio::test]
async fn cogs_can_have_hybrid_commands() {
    let mut world = bot_world().await;
    world.bot.add_cog(Shop { stock: vec!["apple", "bread"] }).await.unwrap();
    assert_eq!(world.say("!buy apple").await, "true apple");
    assert_eq!(world.slash(1, "buy", vec![option("item", 3, "milk")]).await["content"], "false milk");
    let sub = vec![json!({ "name": "count", "type": 1, "options": [] })];
    assert_eq!(world.slash(2, "shelf", sub).await["content"], "2");

    let focused = json!([{ "name": "item", "type": 3, "value": "b", "focused": true }]);
    let command = json!({ "id": "77", "type": 1, "name": "buy", "options": focused });
    world.gateway.event("INTERACTION_CREATE", data::interaction(3, 4, command)).await;
    assert_eq!(world.response(3).await["data"]["choices"], json!([{ "name": "bread", "value": "bread" }]));

    let cog = world.bot.get_cog("Shop").unwrap();
    assert_eq!(cog.get_commands().len(), 2);
    world.bot.remove_cog("Shop").await.unwrap();
    assert!(world.bot.tree().get_command("buy").await.unwrap().is_none());
    assert!(
        !world
            .bot
            .tree()
            .get_commands()
            .await
            .unwrap()
            .iter()
            .any(|c| matches!(c, AnyCommand::Group(g) if g.name() == "shelf"))
    );
}

/// Hybrid groups whose slash side has children of its own.
struct Mixed;

#[commands::cog]
impl Mixed {
    #[commands::hybrid_group(fallback = "fallback")]
    async fn first(&self, ctx: Context) {
        ctx.send("first").await?;
    }

    #[commands::hybrid_command(parent = first, name = "both")]
    async fn second_both(&self, ctx: Context) {
        ctx.send("both").await?;
    }

    #[app_commands::command(parent = first, name = "second")]
    async fn second_app(&self, interaction: Interaction) {
        interaction.response.send_message("app only").await?;
    }

    #[commands::hybrid_group(parent = first)]
    async fn nested(&self, ctx: Context) {
        ctx.send("nested").await?;
    }

    #[app_commands::command(parent = nested)]
    async fn child(&self, interaction: Interaction) {
        interaction.response.send_message("child").await?;
    }
}

#[tokio::test]
async fn hybrid_groups_of_cogs_can_have_children_that_are_only_slash_commands() {
    let mut world = bot_world().await;
    world.bot.add_cog(Mixed).await.unwrap();
    let sub = |name: &str| json!({ "name": name, "type": 1, "options": [] });
    assert_eq!(world.slash(1, "first", vec![sub("fallback")]).await["content"], "first");
    assert_eq!(world.slash(2, "first", vec![sub("both")]).await["content"], "both");
    assert_eq!(world.slash(3, "first", vec![sub("second")]).await["content"], "app only");
    let deep = vec![json!({ "name": "nested", "type": 2, "options": [sub("child")] })];
    assert_eq!(world.slash(4, "first", deep).await["content"], "child");
    assert_eq!(world.say("!first both").await, "both");
    // The slash-only child is just an argument to the prefix side.
    assert_eq!(world.say("!first second").await, "first");
    assert_eq!(world.say("!first nested child").await, "nested");
}

const LONG: &str = "This description has far more than the one hundred characters that Discord accepts for the \
                    description of an option.";

/// Long.
///
/// Parameters
/// ----------
/// documented: str
///     This description has far more than the one hundred characters that Discord accepts for the
///     description of an option.
#[bot::hybrid_command]
async fn long(_ctx: Context, documented: String, #[describe(LONG)] described: String) {
    let _ = (documented, described);
}

#[tokio::test]
async fn long_descriptions_are_shortened_for_the_slash_command_only() {
    let world = bot_world().await;
    let command = world.bot.get_command("long").unwrap();
    assert!(command.clean_params().iter().all(|param| param.get_description() == Some(LONG)));
    let payload = world.app("long").await;
    for option in payload["options"].as_array().unwrap() {
        let text = option["description"].as_str().unwrap();
        assert!(text.chars().count() <= 100 && text.ends_with("accepts for the…"), "{text}");
    }
}
