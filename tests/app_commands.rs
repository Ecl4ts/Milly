//! Application commands against the mock server.

mod common;

use std::sync::LazyLock;

use common::{World, world};
use discord::app_commands::Choice;
use discord::ext::commands::{self, AnyCog};
use discord::prelude::*;
use discord::{AppCommandType, Attachment};
use discord_mock::data;
use serde_json::{Value, json};

async fn bot_world() -> World {
    world(vec![data::guild()]).await
}

fn option(name: &str, kind: u8, value: impl Into<Value>) -> Value {
    json!({ "name": name, "type": kind, "value": value.into() })
}

impl World {
    /// Uses a slash command and returns the response of the bot.
    async fn slash(&mut self, id: u64, name: &str, options: Vec<Value>) -> Value {
        self.use_command(id, json!({ "id": "77", "type": 1, "name": name, "options": options })).await
    }
    async fn use_command(&mut self, id: u64, command: Value) -> Value {
        self.gateway.event("INTERACTION_CREATE", data::interaction(id, 2, command)).await;
        self.response(id).await
    }
}

/// Every failure is answered with its text, so the tests can see it.
#[bot::tree::error]
async fn on_app_command_error(interaction: Interaction, error: app_commands::AppCommandError) {
    interaction.response.send_message(format!("error: {error}")).await?;
}

/// Say hello to someone.
#[bot::tree::command]
#[app_commands::checks::has_permissions(manage_messages)]
async fn hello(interaction: Interaction, #[describe("Who to greet")] member: Member) {
    interaction.response.send_message(format!("Hello {}", member.mention())).ephemeral(true).await?;
}

#[tokio::test]
async fn the_example_from_the_brief() {
    let mut world = bot_world().await;
    let tree = world.bot.tree();
    let Some(app_commands::AnyCommand::Command(command)) = tree.get_command("hello").await.unwrap() else {
        panic!("hello is not registered")
    };
    assert_eq!(command.description(), "Say hello to someone.");
    assert_eq!(command.parameters()[0].description(), "Who to greet");

    let resolved = json!({
        "users": { "2000": data::user(2000, "alice") },
        "members": { "2000": { "roles": [], "joined_at": null, "permissions": "0", "flags": 0 } },
    });
    let used = json!({
        "id": "77", "type": 1, "name": "hello", "options": [option("member", 6, "2000")], "resolved": resolved,
    });
    let reply = world.use_command(1, used).await;
    assert_eq!(reply["type"], 4);
    assert_eq!(reply["data"]["content"], "Hello <@2000>");
    assert_eq!(reply["data"]["flags"], 64);
}

// Parameters

#[bot::tree::command(name = "order", description = "Orders food")]
#[app_commands::describe(amount = "How many")]
#[app_commands::rename(note = "remark")]
async fn order_food(
    interaction: Interaction,
    #[choices([Choice::new("Soup", "soup"), Choice::new("Salad", "salad")])] dish: String,
    amount: app_commands::Range<i64, 1, 10>,
    #[default(false)] spicy: bool,
    note: Option<String>,
) {
    let text = format!("{dish} {} {spicy} {note:?}", *amount);
    interaction.response.send_message(text).await?;
}

#[tokio::test]
async fn options_reach_the_function_and_defaults_fill_the_rest() {
    let mut world = bot_world().await;
    let all = vec![
        option("dish", 3, "soup"),
        option("amount", 4, 3),
        option("spicy", 5, true),
        option("remark", 3, "hot"),
    ];
    assert_eq!(world.slash(1, "order", all).await["data"]["content"], "soup 3 true Some(\"hot\")");
    let few = vec![option("dish", 3, "salad"), option("amount", 4, 1)];
    assert_eq!(world.slash(2, "order", few).await["data"]["content"], "salad 1 false None");
}

#[tokio::test]
async fn commands_describe_their_options_to_discord() {
    let world = bot_world().await;
    let command = world.bot.tree().get_command("order").await.unwrap().unwrap();
    let payload = command.to_dict(&world.bot.tree());
    assert_eq!(payload["name"], "order");
    assert_eq!(payload["description"], "Orders food");
    let choices = json!([{ "name": "Soup", "value": "soup" }, { "name": "Salad", "value": "salad" }]);
    assert_eq!(payload["options"][0]["choices"], choices);
    let amount = &payload["options"][1];
    assert_eq!((&amount["type"], &amount["description"]), (&json!(4), &json!("How many")));
    assert_eq!((&amount["min_value"], &amount["max_value"]), (&json!(1), &json!(10)));
    assert_eq!((&amount["required"], &payload["options"][2]["required"]), (&json!(true), &json!(false)));
    assert_eq!(payload["options"][3]["name"], "remark");
}

#[bot::tree::command]
async fn upload(interaction: Interaction, file: Attachment) {
    interaction.response.send_message(file.filename.to_string()).await?;
}

#[tokio::test]
async fn attachments_are_resolved() {
    let mut world = bot_world().await;
    let file = json!({ "id": "9", "filename": "a.png", "size": 1, "url": "https://x/a.png", "proxy_url": "https://x/a.png" });
    let used = json!({
        "id": "77", "type": 1, "name": "upload", "options": [option("file", 11, "9")],
        "resolved": { "attachments": { "9": file } },
    });
    assert_eq!(world.use_command(1, used).await["data"]["content"], "a.png");
}

// Autocomplete

async fn fruits(_: Interaction, current: String) -> Vec<Choice<String>> {
    let fruits = ["Banana", "Pineapple", "Apple"];
    let matching = fruits.into_iter().filter(|fruit| fruit.to_lowercase().contains(&current.to_lowercase()));
    matching.map(|fruit| Choice::new(fruit, fruit)).collect()
}

#[bot::tree::command]
#[app_commands::autocomplete(fruit = fruits)]
async fn fruit(interaction: Interaction, fruit: String) {
    interaction.response.send_message(fruit).await?;
}

#[tokio::test]
async fn autocomplete_suggests_choices() {
    let mut world = bot_world().await;
    let focused = json!({ "name": "fruit", "type": 3, "value": "apple", "focused": true });
    let typing =
        data::interaction(1, 4, json!({ "id": "77", "type": 1, "name": "fruit", "options": [focused] }));
    world.gateway.event("INTERACTION_CREATE", typing).await;
    let reply = world.response(1).await;
    assert_eq!(reply["type"], 8);
    let expected =
        json!([{ "name": "Pineapple", "value": "Pineapple" }, { "name": "Apple", "value": "Apple" }]);
    assert_eq!(reply["data"]["choices"], expected);
}

// Context menus

#[bot::tree::context_menu(name = "Join date")]
async fn joined(interaction: Interaction, member: Member) {
    interaction.response.send_message(format!("{} {}", member.name, member.joined_at.is_some())).await?;
}

#[bot::tree::context_menu]
async fn report_message(interaction: Interaction, message: Message) {
    interaction.response.send_message(message.content.to_string()).await?;
}

#[tokio::test]
async fn context_menus_get_their_target() {
    let mut world = bot_world().await;
    let member =
        json!({ "roles": [], "joined_at": "2020-01-02T03:04:05+00:00", "permissions": "0", "flags": 0 });
    let used = json!({
        "id": "77", "type": 2, "name": "Join date", "target_id": "2000",
        "resolved": { "users": { "2000": data::user(2000, "alice") }, "members": { "2000": member } },
    });
    assert_eq!(world.use_command(1, used).await["data"]["content"], "alice true");
    let used = json!({
        "id": "77", "type": 3, "name": "Report_Message", "target_id": "55",
        "resolved": { "messages": { "55": data::message(55, "bad words") } },
    });
    assert_eq!(world.use_command(2, used).await["data"]["content"], "bad words");
    let menus = world.bot.tree().get_commands().type_(AppCommandType::User).await.unwrap();
    assert_eq!(menus.iter().map(|menu| menu.name()).collect::<Vec<_>>(), ["Join date"]);
}

// Groups

/// Manage permissions
#[bot::tree::command(parent = PERMISSIONS)]
async fn grant(interaction: Interaction, target: String) {
    interaction.response.send_message(format!("granted {target}")).await?;
}

static PERMISSIONS: LazyLock<app_commands::Group> =
    LazyLock::new(|| app_commands::Group::new("permissions", "Permission commands"));

#[tokio::test]
async fn commands_of_a_group() {
    let mut world = bot_world().await;
    let sub = json!({ "name": "grant", "type": 1, "options": [option("target", 3, "bob")] });
    assert_eq!(world.slash(1, "permissions", vec![sub]).await["data"]["content"], "granted bob");
    let group = world.bot.tree().get_command("permissions").await.unwrap().unwrap();
    let command = group.as_group().unwrap().get_command("grant").unwrap();
    assert_eq!(command.qualified_name(), "permissions grant");
}

// Checks

fn only_bob(interaction: Interaction) -> bool {
    interaction.user.name == "bob"
}

#[bot::tree::command]
#[app_commands::check(only_bob)]
async fn secret(interaction: Interaction) {
    interaction.response.send_message("secret").await?;
}

#[bot::tree::command]
#[app_commands::checks::has_role("Admin")]
async fn admin(interaction: Interaction) {
    interaction.response.send_message("admin").await?;
}

#[bot::tree::command]
#[app_commands::checks::cooldown(1, 60.0)]
async fn slow(interaction: Interaction) {
    interaction.response.send_message("done").await?;
}

#[bot::tree::command]
async fn broken(_: Interaction) {
    return Err(std::io::Error::other("no disk").into());
}

#[tokio::test]
async fn checks_and_failures_reach_the_error_handler() {
    let mut world = bot_world().await;
    let content = |reply: Value| reply["data"]["content"].as_str().unwrap().to_owned();
    let failed = content(world.slash(1, "secret", vec![]).await);
    assert_eq!(failed, "error: The check functions for command 'secret' failed.");
    let failed = content(world.slash(2, "admin", vec![]).await);
    assert_eq!(failed, "error: Role 'Admin' is required to run this command.");
    assert_eq!(content(world.slash(3, "slow", vec![]).await), "done");
    let failed = content(world.slash(4, "slow", vec![]).await);
    assert!(failed.starts_with("error: You are on cooldown. Try again in "), "{failed}");
    let failed = content(world.slash(5, "broken", vec![]).await);
    assert!(failed.starts_with("error: Command 'broken' raised an exception: "), "{failed}");
    let failed = content(world.slash(6, "nothing", vec![]).await);
    assert_eq!(failed, "error: Application command 'nothing' not found");
    let failed = content(world.slash(7, "order", vec![]).await);
    assert!(failed.contains("signature"), "{failed}");
}

// Attributes that change the command

#[bot::tree::command(nsfw = true)]
#[app_commands::guild_only]
#[app_commands::default_permissions(manage_messages)]
#[app_commands::allowed_installs(guilds = true, users = false)]
#[app_commands::guilds(3000)]
async fn restricted(interaction: Interaction) {
    interaction.response.send_message("ok").await?;
}

#[tokio::test]
async fn attributes_end_up_in_the_payload_of_sync() {
    let world = bot_world().await;
    world.mock.on("PUT", "/applications/{id}/guilds/{guild}/commands", |request| {
        let mut commands = request.json();
        for (index, command) in commands.as_array_mut().unwrap().iter_mut().enumerate() {
            command["id"] = json!((index + 1).to_string());
            command["application_id"] = json!("1000");
            command["version"] = json!("1");
        }
        discord_mock::Reply::json(commands)
    });
    let synced = world.bot.tree().sync().guild(Object::new(data::GUILD_ID)).await.unwrap();
    assert_eq!(synced.len(), 1);
    assert_eq!(&*synced[0].name, "restricted");
    let sent = world.mock.expect("PUT", "/applications/1000/guilds/3000/commands").await.json();
    let command = &sent[0];
    assert_eq!(command["nsfw"], true);
    assert_eq!(command["default_member_permissions"], "8192");
    assert_eq!(command["integration_types"], json!([0]));
    assert_eq!(command["contexts"], json!([0]));
}

// Cogs

struct Tools {
    greeting: &'static str,
}

#[commands::cog]
impl Tools {
    /// Greets.
    #[app_commands::command]
    async fn greet(&self, interaction: Interaction, name: String) {
        interaction.response.send_message(format!("{} {name}", self.greeting)).await?;
    }

    #[app_commands::command]
    async fn explode(&self, _interaction: Interaction) {
        return Err(std::io::Error::other("bang").into());
    }

    async fn cog_app_command_error(&self, interaction: Interaction, error: app_commands::AppCommandError) {
        interaction.response.send_message(format!("cog: {error}")).await?;
    }
}

struct Settings;

#[commands::group_cog(group_description = "All settings")]
impl Settings {
    #[app_commands::command]
    async fn show(&self, interaction: Interaction) {
        interaction.response.send_message("shown").await?;
    }
}

#[tokio::test]
async fn cogs_bring_their_commands() {
    let mut world = bot_world().await;
    world.bot.add_cog(Tools { greeting: "Hi" }).await.unwrap();
    let reply = world.slash(1, "greet", vec![option("name", 3, "bob")]).await;
    assert_eq!(reply["data"]["content"], "Hi bob");
    // The tree-wide handler answers too, but the cog's comes first.
    let failed = world.slash(2, "explode", vec![]).await;
    let text = failed["data"]["content"].as_str().unwrap();
    assert!(text.starts_with("cog: Command 'explode' raised an exception"), "{text}");
    world.bot.remove_cog("Tools").await.unwrap();
    assert!(world.bot.tree().get_command("greet").await.unwrap().is_none());
}

#[tokio::test]
async fn a_group_cog_is_a_group() {
    let mut world = bot_world().await;
    let cog: AnyCog =
        world.bot.add_cog(Settings).await.map(|()| world.bot.get_cog("Settings").unwrap()).unwrap();
    let group = cog.app_command().unwrap();
    assert_eq!((group.name(), group.description()), ("settings".into(), "All settings".into()));
    let reply = world.slash(1, "settings", vec![json!({ "name": "show", "type": 1, "options": [] })]).await;
    assert_eq!(reply["data"]["content"], "shown");
}
