//! Application commands against the mock server.

mod common;

use std::sync::{Arc, LazyLock, Mutex};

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

/// Two levels of groups in a cog.
struct Nested;

#[commands::cog]
impl Nested {
    #[app_commands::group]
    fn first() -> app_commands::Group {
        app_commands::Group::new("first", "Test 1")
    }

    #[app_commands::group(parent = first)]
    fn second() -> app_commands::Group {
        app_commands::Group::new("second", "Test 2")
    }

    #[app_commands::command(parent = first, name = "cmd")]
    async fn test_cmd(&self, interaction: Interaction) {
        interaction.response.send_message("cmd").await?;
    }

    /// The second one
    #[app_commands::command(parent = second, name = "cmd2")]
    async fn test2_cmd(&self, interaction: Interaction, number: i64) {
        interaction.response.send_message(format!("cmd2 {number}")).await?;
    }
}

#[tokio::test]
async fn groups_in_a_cog_can_be_nested() {
    let mut world = bot_world().await;
    world.bot.add_cog(Nested).await.unwrap();
    let cog = world.bot.get_cog("Nested").unwrap();
    assert_eq!(cog.get_app_commands().len(), 1);
    assert_eq!(cog.walk_app_commands().len(), 4);

    let first = world.bot.tree().get_command("first").await.unwrap().unwrap();
    let first = first.as_group().unwrap();
    assert!(first.parent().is_none());
    let app_commands::AnyCommand::Command(cmd) = first.get_command("cmd").unwrap() else { panic!() };
    assert_eq!((cmd.qualified_name(), &*cmd.description()), ("first cmd".into(), "…"));
    let second = first.get_command("second").unwrap();
    let second = second.as_group().unwrap();
    assert_eq!(second.parent().unwrap().name(), "first");
    let app_commands::AnyCommand::Command(cmd2) = second.get_command("cmd2").unwrap() else { panic!() };
    assert_eq!((cmd2.qualified_name(), &*cmd2.description()), ("first second cmd2".into(), "The second one"));
    assert_eq!(cmd2.parent().unwrap().name(), "second");
    assert_eq!(cmd2.root_parent().unwrap().name(), "first");
    assert_eq!(cmd2.binding().unwrap().qualified_name(), "Nested");

    let cmd2 = json!({ "name": "cmd2", "type": 1, "options": [option("number", 4, 5)] });
    let second = json!({ "name": "second", "type": 2, "options": [cmd2] });
    assert_eq!(world.slash(1, "first", vec![second]).await["data"]["content"], "cmd2 5");
}

struct GroupedGroup;

#[commands::group_cog]
impl GroupedGroup {
    #[app_commands::group]
    fn sub_group() -> app_commands::Group {
        app_commands::Group::new("mysubgroup", "My sub-group")
    }

    #[app_commands::command(parent = sub_group)]
    async fn my_command(&self, interaction: Interaction) {
        interaction.response.send_message("mine").await?;
    }
}

#[tokio::test]
async fn a_group_in_a_group_cog_is_in_its_group() {
    let world = bot_world().await;
    world.bot.add_cog(GroupedGroup).await.unwrap();
    let group = world.bot.get_cog("GroupedGroup").unwrap().app_command().unwrap();
    assert!(group.parent().is_none());
    let sub_group = group.get_command("mysubgroup").unwrap();
    let my_command = sub_group.as_group().unwrap().get_command("my_command").unwrap();
    assert_eq!(my_command.qualified_name(), "grouped-group mysubgroup my_command");
}

// Enums as parameters

/// The number is what Discord sends.
#[derive(app_commands::Enum, Debug, PartialEq)]
enum Size {
    Small = 1,
    Large = 5,
}

#[derive(app_commands::Enum, Debug)]
enum Topping {
    Cheese,
    Ham,
}

#[derive(app_commands::Union, Debug)]
enum Target {
    Role(Role),
    User(User),
}

#[bot::tree::command]
async fn pizza(interaction: Interaction, size: Size, topping: Option<Topping>, target: Option<Target>) {
    let target = match target {
        Some(Target::Role(role)) => format!("role {}", role.id),
        Some(Target::User(user)) => format!("user {}", user.id),
        None => "nobody".into(),
    };
    interaction.response.send_message(format!("{size:?} {topping:?} {target}")).await?;
}

#[tokio::test]
async fn enums_are_choices_and_unions() {
    let mut world = bot_world().await;
    let command = world.bot.tree().get_command("pizza").await.unwrap().unwrap();
    let options = command.to_dict(&world.bot.tree())["options"].clone();
    assert_eq!(options[0]["type"], 4);
    let sizes = json!([{ "name": "Small", "value": 1 }, { "name": "Large", "value": 5 }]);
    assert_eq!(options[0]["choices"], sizes);
    assert_eq!(options[1]["type"], 3);
    assert_eq!(options[1]["choices"][1], json!({ "name": "Ham", "value": "Ham" }));
    assert_eq!(options[2]["type"], 9);

    let given = vec![option("size", 4, 5), option("topping", 3, "Ham")];
    assert_eq!(world.slash(1, "pizza", given).await["data"]["content"], "Large Some(Ham) nobody");
    let role = json!({
        "id": "77", "type": 1, "name": "pizza", "options": [option("size", 4, 1), option("target", 9, "5000")],
        "resolved": { "roles": { "5000": data::role(5000, "Admins", 1, 0) } },
    });
    assert_eq!(world.use_command(2, role).await["data"]["content"], "Small None role 5000");
    let user = json!({
        "id": "77", "type": 1, "name": "pizza", "options": [option("size", 4, 1), option("target", 9, "2000")],
        "resolved": { "users": { "2000": data::user(2000, "alice") } },
    });
    assert_eq!(world.use_command(3, user).await["data"]["content"], "Small None user 2000");
}

#[tokio::test]
async fn an_unknown_option_is_a_signature_mismatch() {
    let mut world = bot_world().await;
    let reply = world.slash(1, "pizza", vec![option("dimension", 4, 5)]).await;
    let text = reply["data"]["content"].as_str().unwrap();
    assert!(text.starts_with("error: The signature for command 'pizza' is different"), "{text}");
}

// Transformers with suggestions

#[derive(Debug)]
struct Word<const LOUD: bool>(String);

impl<const LOUD: bool> app_commands::Transformer for Word<LOUD> {
    type Output = Self;
    const AUTOCOMPLETE: bool = true;

    async fn transform(_: &Interaction, value: app_commands::OptionValue) -> discord::Result<Self> {
        Ok(Self(value.to_string()))
    }

    async fn autocomplete(_: &Interaction, current: String) -> discord::Result<Vec<Choice>> {
        let word = if LOUD { current.to_uppercase() } else { current };
        Ok(vec![Choice::new(word.clone(), word)])
    }
}

#[bot::tree::command]
async fn say_words(interaction: Interaction, quiet: Word<false>, loud: Word<true>) {
    interaction.response.send_message(format!("{} {}", quiet.0, loud.0)).await?;
}

#[tokio::test]
async fn transformers_keep_their_own_suggestions() {
    let mut world = bot_world().await;
    for (id, name, expected) in [(1, "quiet", "hey"), (2, "loud", "HEY")] {
        let focused = json!({ "name": name, "type": 3, "value": "hey", "focused": true });
        let typing = json!({ "id": "77", "type": 1, "name": "say_words", "options": [focused] });
        world.gateway.event("INTERACTION_CREATE", data::interaction(id, 4, typing)).await;
        let choices = world.response(id).await["data"]["choices"].clone();
        assert_eq!(choices, json!([{ "name": expected, "value": expected }]));
    }
    let reply = world.slash(3, "say_words", vec![option("quiet", 3, "a"), option("loud", 3, "b")]).await;
    assert_eq!(reply["data"]["content"], "a b");
}

// Installs and contexts

#[tokio::test]
async fn contexts_and_installs_of_the_bot_apply_to_its_commands() {
    use discord::app_commands::{AppCommandContext, AppInstallationType};

    let dms = AppCommandContext::from_array(&[AppCommandContext::DM_CHANNEL]);
    let contexts = AppCommandContext::none().guild(true).merge(dms);
    assert_eq!(contexts.to_array(), [AppCommandContext::GUILD, AppCommandContext::DM_CHANNEL]);
    assert!(!contexts.private_channel && AppCommandContext::PRIVATE_CHANNEL == 2);
    let user = AppInstallationType::from_array(&[AppInstallationType::USER]);
    assert!(user.user && !user.guild);
    let everywhere = user.merge(AppInstallationType::from_array(&[AppInstallationType::GUILD]));
    assert_eq!(everywhere, AppInstallationType::all());

    let bot = Bot::new("!", Intents::default()).allowed_contexts(contexts).allowed_installs(user);
    assert_eq!(bot.tree().allowed_contexts(), Some(contexts));
    let command = app_commands::Group::new("group", "A group");
    let payload = app_commands::AnyCommand::Group(command).to_dict(&bot.tree());
    assert_eq!((&payload["contexts"], &payload["integration_types"]), (&json!([0, 1]), &json!([1])));
}

// Descriptions from doc comments

/// This is the short description that will appear.
///
/// This extended description will not appear in the command description.
///
/// Args:
///     interaction: discord.Interaction
///         The interaction object.
///     arg: Docstring description of arg.
///         This is the second line of the arg docstring.
///     arg2 (int): Docstring description of arg2.
///
/// Returns:
///     NoneType
///         This function does not return anything.
#[bot::tree::command]
async fn google(_interaction: Interaction, arg: String, arg2: i64) {
    let _ = (arg, arg2);
}

/// This is the short description that will appear.
///
/// This extended description will not appear in the command description.
///
/// :param interaction: The interaction object.
/// :type interaction: :class:`discord.Interaction`
/// :param arg: Docstring description of arg.
///     This is the second line of the arg docstring.
/// :type arg: :class:`str`
/// :param arg2: Docstring description of arg2.
/// :type arg2: :class:`int`
/// :return: None
/// :rtpye: NoneType
#[bot::tree::command]
async fn sphinx(_interaction: Interaction, arg: String, arg2: i64) {
    let _ = (arg, arg2);
}

/// This is the short description that will appear.
///
/// This extended description will not appear in the command description.
///
/// Parameters
/// -----------
/// interaction: discord.Interaction
///     The interaction object.
/// arg: str
///     Docstring description of arg.
///     This is the second line of the arg docstring.
/// arg2: int
///     Docstring description of arg2.
///
/// Returns
/// --------
/// NoneType
///     This function does not return anything.
#[bot::tree::command]
async fn numpy(_interaction: Interaction, arg: String, arg2: i64) {
    let _ = (arg, arg2);
}

/// This description will not appear since it is overriden by the attribute.
///
/// Args:
///     arg: Docstring description of arg.
///         This will not be used since the attribute overrides it.
///     arg2 (int): Docstring description of arg2.
#[bot::tree::command(description = "This is the short description that will appear.")]
#[app_commands::describe(arg = "Attribute description of arg.")]
async fn overridden(_interaction: Interaction, arg: String, arg2: i64) {
    let _ = (arg, arg2);
}

#[tokio::test]
async fn doc_comments_describe_commands_and_parameters() {
    let bot = Bot::new("!", Intents::default());
    let from_doc = "Docstring description of arg. This is the second line of the arg docstring.";
    let expected = [
        ("google", from_doc),
        ("sphinx", from_doc),
        ("numpy", from_doc),
        ("overridden", "Attribute description of arg."),
    ];
    for (name, arg) in expected {
        let app_commands::AnyCommand::Command(command) = bot.tree().get_command(name).await.unwrap().unwrap()
        else {
            panic!()
        };
        assert_eq!(command.description(), "This is the short description that will appear.", "{name}");
        assert_eq!(command.get_parameter("arg").unwrap().description(), arg, "{name}");
        let arg2 = command.get_parameter("arg2").unwrap();
        assert_eq!(arg2.description(), "Docstring description of arg2.", "{name}");
    }
}

/// A cog where everything that can handle errors does.
struct Handled(Arc<Mutex<Vec<&'static str>>>);

#[commands::cog]
impl Handled {
    #[app_commands::group]
    fn outer() -> app_commands::Group {
        app_commands::Group::new("outer", "Outer")
    }

    #[app_commands::group(parent = outer)]
    fn inner() -> app_commands::Group {
        app_commands::Group::new("inner", "Inner")
    }

    #[app_commands::command(parent = inner)]
    async fn fails(&self, _interaction: Interaction) {
        return Err(std::io::Error::other("bang").into());
    }

    #[app_commands::error(fails)]
    async fn of_command(&self, _interaction: Interaction, _error: app_commands::AppCommandError) {
        self.0.lock().unwrap().push("command");
    }

    #[app_commands::error(inner)]
    async fn of_inner(&self, _interaction: Interaction, _error: app_commands::AppCommandError) {
        self.0.lock().unwrap().push("inner");
    }

    #[app_commands::error(outer)]
    async fn of_outer(&self, _interaction: Interaction, _error: app_commands::AppCommandError) {
        self.0.lock().unwrap().push("outer");
    }

    async fn cog_app_command_error(&self, interaction: Interaction, _error: app_commands::AppCommandError) {
        self.0.lock().unwrap().push("cog");
        interaction.response.send_message("handled").await?;
    }
}

#[tokio::test]
async fn errors_go_from_the_command_to_its_groups_and_then_the_cog() {
    let mut world = bot_world().await;
    let log = Arc::default();
    world.bot.add_cog(Handled(Arc::clone(&log))).await.unwrap();
    let fails = json!([{ "name": "fails", "type": 1, "options": [] }]);
    let reply = world.slash(1, "outer", vec![json!({ "name": "inner", "type": 2, "options": fails })]).await;
    assert_eq!(reply["data"]["content"], "handled");
    assert_eq!(*log.lock().unwrap(), ["command", "inner", "outer", "cog"]);
}
