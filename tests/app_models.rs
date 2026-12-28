//! Commands as Discord describes them, and the attributes, errors and translations of the bot's own.

mod common;

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use common::world;
use discord::app_commands::{
    self, AllChannels, AppCommand, AppCommandChannel, AppCommandError, AppCommandGroup, AppCommandOption,
    AppCommandParent, AppCommandPermissionTarget, AppCommandPermissions, AppCommandThread, Argument,
    CheckFailure, Choice, CommandTree, ContextMenu, Group, GuildAppCommandPermissions, Number, Parameter,
    TranslationContext, TranslationContextData, TranslationContextLocation, Translator, locale_str,
};
use discord::ext::commands::RoleRef;
use discord::prelude::*;
use discord::{
    AppCommandOptionType, AppCommandPermissionType, AppCommandType, Channel, ChannelType, Locale,
    MemberOrUser,
};
use discord_mock::{Reply, data};
use serde_json::{Value, json};

const COMMANDS: &str = "/applications/{id}/commands";
const COMMAND: &str = "/applications/{id}/commands/{command}";
const GUILD_COMMAND: &str = "/applications/{id}/guilds/{guild}/commands/{command}";
const WAIT: Duration = Duration::from_secs(20);

fn command_json() -> Value {
    json!({
        "id": "77", "application_id": "1000", "type": 1, "version": "1", "name": "shop", "description": "The shop",
        "name_localizations": { "nl": "winkel" }, "description_localizations": { "nl": "De winkel" },
        "default_member_permissions": "8192", "dm_permission": false, "nsfw": true,
        "contexts": [0, 2], "integration_types": [1],
        "options": [{
            "type": 2, "name": "items", "description": "The items", "name_localizations": { "nl": "dingen" },
            "options": [{
                "type": 1, "name": "buy", "description": "Buys", "description_localizations": { "nl": "Koopt" },
                "options": [
                    { "type": 3, "name": "item", "description": "Which", "required": true, "min_length": 2,
                      "max_length": 9, "autocomplete": true, "name_localizations": { "nl": "ding" },
                      "description_localizations": { "nl": "Welk" } },
                    { "type": 4, "name": "count", "description": "How many", "min_value": 1, "max_value": 5,
                      "choices": [{ "name": "One", "value": 1 }] },
                    { "type": 7, "name": "where", "description": "Where", "channel_types": [0, 5] },
                ],
            }],
        }],
    })
}

#[tokio::test]
async fn commands_fetched_from_discord() {
    let world = world(vec![data::guild()]).await;
    let tree: CommandTree = world.bot.tree();
    world.mock.on("GET", COMMANDS, |_| Reply::json(json!([command_json()])));
    world.mock.on("GET", GUILD_COMMAND, |_| {
        let mut command = command_json();
        command["guild_id"] = json!("3000");
        Reply::json(command)
    });
    world.mock.on("PATCH", COMMAND, |request| {
        let mut command = command_json();
        command.as_object_mut().unwrap().extend(request.json().as_object().unwrap().clone());
        Reply::json(command)
    });
    world.mock.on("DELETE", GUILD_COMMAND, |_| Reply::empty());

    let commands = tree.fetch_commands().await.unwrap();
    let command: &AppCommand = &commands[0];
    assert_eq!((command.id, command.application_id, command.type_), (77, 1000, AppCommandType::ChatInput));
    assert_eq!((&*command.name, &*command.description), ("shop", "The shop"));
    assert_eq!(command.name_localizations[&Locale::Dutch], "winkel");
    assert_eq!(command.description_localizations[&Locale::Dutch], "De winkel");
    assert!(command.default_member_permissions.unwrap().manage_messages);
    assert!(!command.dm_permission && command.nsfw);
    let contexts = command.allowed_contexts.unwrap();
    assert!(contexts.guild && contexts.private_channel && !contexts.dm_channel);
    let installs = command.allowed_installs.unwrap();
    assert!(installs.user && !installs.guild);
    assert_eq!((command.guild_id, command.guild()), (None, None));
    assert_eq!((command.mention(), command.to_string()), ("</shop:77>".to_owned(), "shop".to_owned()));

    // Options know what they are in.
    let options = command.options();
    let AppCommandOption::Group(items) = &options[0] else { panic!("{options:?}") };
    let items: &AppCommandGroup = items;
    assert_eq!(items.type_, AppCommandOptionType::SubcommandGroup);
    assert_eq!((&*items.name, &*items.description), ("items", "The items"));
    assert_eq!(items.name_localizations[&Locale::Dutch], "dingen");
    assert!(matches!(&items.parent, AppCommandParent::Command(parent) if parent == command));
    let options = items.options();
    let AppCommandOption::Group(buy) = &options[0] else { panic!("{options:?}") };
    assert_eq!(
        (buy.qualified_name(), buy.mention()),
        ("shop items buy".into(), "</shop items buy:77>".into())
    );
    assert_eq!(buy.description_localizations[&Locale::Dutch], "Koopt");
    assert_eq!(buy.to_dict()["options"].as_array().unwrap().len(), 3);

    let arguments: Vec<Argument> = buy
        .options()
        .into_iter()
        .map(|option| match option {
            AppCommandOption::Argument(argument) => argument,
            other => panic!("{other:?}"),
        })
        .collect();
    let [item, count, place] = &arguments[..] else { panic!("{arguments:?}") };
    assert_eq!((&*item.name, &*item.description), ("item", "Which"));
    assert_eq!((item.type_, item.required, item.autocomplete), (AppCommandOptionType::String, true, true));
    assert_eq!((item.min_length, item.max_length), (Some(2), Some(9)));
    assert_eq!(item.name_localizations[&Locale::Dutch], "ding");
    assert_eq!(item.description_localizations[&Locale::Dutch], "Welk");
    assert!(matches!(&item.parent, AppCommandParent::Group(parent) if *parent.name == *"buy"));
    assert_eq!((count.min_value, count.max_value), (Some(Number::Integer(1)), Some(Number::Integer(5))));
    assert_eq!(count.choices, [Choice::<i64>::new("One", 1).into()]);
    assert_eq!(place.channel_types, [ChannelType::Text, ChannelType::News]);
    assert_eq!(item.to_dict()["max_length"], 9);

    let sent = command.to_dict();
    assert_eq!((&sent["id"], &sent["application_id"]), (&json!(77), &json!(1000)));
    for key in ["type", "name", "description", "name_localizations"] {
        assert_eq!(sent[key], command_json()[key], "{key}");
    }
    assert_eq!((&sent["contexts"], &sent["integration_types"]), (&json!([0, 2]), &json!([1])));

    // Changing and deleting
    let edited =
        command.edit().name("store").default_member_permissions(None).dm_permission(true).await.unwrap();
    assert_eq!((&*edited.name, edited.default_member_permissions), ("store", None));
    let body = world.mock.expect("PATCH", COMMAND).await.json();
    assert_eq!(body, json!({ "name": "store", "default_member_permissions": null, "dm_permission": true }));

    let in_guild = tree.fetch_command(77).guild(world.guild()).await.unwrap();
    assert_eq!((in_guild.guild_id, in_guild.guild()), (Some(3000), Some(world.guild())));
    in_guild.delete().await.unwrap();
    assert_eq!(
        world.mock.requests_to("DELETE", GUILD_COMMAND)[0].path,
        "/applications/1000/guilds/3000/commands/77"
    );
}

#[tokio::test]
async fn permissions_of_a_command() {
    let world = world(vec![data::guild()]).await;
    world.mock.on("GET", COMMAND, |_| Reply::json(command_json()));
    world.mock.on("GET", "/applications/{id}/guilds/{guild}/commands/{command}/permissions", |_| {
        Reply::json(json!({ "id": "77", "application_id": "1000", "guild_id": "3000", "permissions": [
            { "id": "2000", "type": 2, "permission": true },
            { "id": "4000", "type": 3, "permission": false },
            { "id": "2999", "type": 3, "permission": true },
            { "id": "3000", "type": 1, "permission": true },
        ] }))
    });
    let command = world.bot.tree().fetch_command(77).await.unwrap();
    let fetched: GuildAppCommandPermissions = command.fetch_permissions(world.guild()).await.unwrap();
    assert_eq!((fetched.id, fetched.application_id, fetched.guild_id), (77, 1000, 3000));
    assert_eq!((&fetched.guild, &fetched.command), (&world.guild(), &command));
    let member: &AppCommandPermissions = &fetched.permissions[0];
    assert_eq!((member.id, member.type_, member.permission), (2000, AppCommandPermissionType::User, true));
    assert_eq!(member.guild, world.guild());
    assert_eq!(member.to_dict(), json!({ "id": 2000, "type": 2, "permission": true }));
    assert!(matches!(member.target(), AppCommandPermissionTarget::Member(alice) if alice.id == 2000));
    let channel = fetched.permissions[1].target();
    assert!(
        matches!(channel, AppCommandPermissionTarget::Channel(channel) if channel.id() == data::CHANNEL_ID)
    );
    let AppCommandPermissionTarget::AllChannels(all) = fetched.permissions[2].target() else {
        panic!("not all")
    };
    let all: AllChannels = all;
    assert_eq!((all.id(), all.guild), (2999, world.guild()));
    assert_eq!(fetched.to_dict()["permissions"].as_array().unwrap().len(), 4);
}

// Channels as options

static CHANNEL_SEEN: Mutex<Option<AppCommandChannel>> = Mutex::new(None);
static THREAD_SEEN: Mutex<Option<AppCommandThread>> = Mutex::new(None);

/// Looks at channels.
#[bot::tree::command]
#[app_commands::describe(channel = "A channel", thread = "A thread")]
#[app_commands::rename(thread = "post")]
async fn look(interaction: Interaction, channel: AppCommandChannel, thread: AppCommandThread) {
    *CHANNEL_SEEN.lock().unwrap() = Some(channel);
    *THREAD_SEEN.lock().unwrap() = Some(thread);
    interaction.response.send_message("seen").await?;
}

#[tokio::test]
async fn channels_from_an_interaction() {
    let mut world = world(vec![data::guild()]).await;
    let used = json!({
        "id": "77", "type": 1, "name": "look",
        "options": [
            { "name": "channel", "type": 7, "value": "4000" }, { "name": "post", "type": 7, "value": "4500" },
        ],
        "resolved": { "channels": {
            "4000": { "id": "4000", "type": 0, "name": "general", "permissions": "2048", "topic": "Talk",
                      "position": 3, "parent_id": "4100", "last_message_id": "9", "rate_limit_per_user": 5,
                      "nsfw": true, "flags": 2 },
            "4500": { "id": "4500", "type": 11, "name": "help", "permissions": "1024", "parent_id": "4000",
                      "guild_id": "3000", "owner_id": "2000", "message_count": 2, "member_count": 3,
                      "total_message_sent": 4, "rate_limit_per_user": 6, "last_message_id": "10", "flags": 2,
                      "thread_metadata": { "archived": true, "locked": true, "invitable": false,
                          "auto_archive_duration": 60, "archive_timestamp": "2024-01-02T03:04:05+00:00",
                          "create_timestamp": "2024-01-01T00:00:00+00:00" } },
        } },
    });
    world.mock.on("GET", "/channels/{id}", |_| Reply::json(data::channel(4000, "general", 0)));
    let completed = world.bot.wait_for::<events::AppCommandCompletion>().timeout(WAIT).into_future();
    world.gateway.event("INTERACTION_CREATE", data::interaction(1, 2, used)).await;
    assert_eq!(world.response(1).await["data"]["content"], "seen");
    let (interaction, command) = completed.await.unwrap();
    assert_eq!((interaction.command_id(), command.qualified_name()), (Some(77), "look".to_owned()));

    let channel: AppCommandChannel = CHANNEL_SEEN.lock().unwrap().take().unwrap();
    assert_eq!((channel.id, &*channel.name, channel.type_()), (4000, "general", ChannelType::Text));
    assert_eq!((channel.guild_id, channel.guild()), (3000, Some(world.guild())));
    assert_eq!((channel.category_id, channel.position, channel.slowmode_delay), (Some(4100), 3, 5));
    assert_eq!((channel.topic.as_deref(), channel.last_message_id), (Some("Talk"), Some(9)));
    assert!(channel.nsfw && channel.is_nsfw() && !channel.is_news());
    assert!(channel.permissions().send_messages && channel.flags().pinned);
    assert_eq!((channel.mention(), channel.to_string()), ("<#4000>".to_owned(), "general".to_owned()));
    assert_eq!(channel.jump_url(), "https://discord.com/channels/3000/4000");
    assert_eq!(channel.created_at(), discord::utils::snowflake_time(4000));
    assert_eq!(channel.resolve().unwrap().id(), 4000);
    assert!(matches!(channel.fetch().await.unwrap(), Channel::Text(text) if text.id == 4000));

    let thread: AppCommandThread = THREAD_SEEN.lock().unwrap().take().unwrap();
    assert_eq!((thread.id, &*thread.name, thread.type_()), (4500, "help", ChannelType::PublicThread));
    assert_eq!((thread.parent_id, thread.parent().unwrap().id()), (4000, 4000));
    assert_eq!((thread.owner_id, thread.owner().unwrap().id), (Some(2000), 2000));
    assert_eq!((thread.guild_id, thread.guild()), (3000, Some(world.guild())));
    assert_eq!((thread.message_count, thread.member_count, thread.total_message_sent), (2, 3, 4));
    assert_eq!((thread.slowmode_delay, thread.last_message_id()), (6, Some(10)));
    assert!(thread.archived && thread.locked && !thread.invitable && thread.flags().pinned);
    assert_eq!((thread.auto_archive_duration, thread.archiver_id), (60, None));
    assert_eq!(thread.archive_timestamp.timestamp(), 1_704_164_645);
    assert_eq!(thread.created_at().unwrap().timestamp(), 1_704_067_200);
    assert!(thread.permissions().read_messages && thread.applied_tags().is_empty());
    assert_eq!(thread.jump_url(), "https://discord.com/channels/3000/4500");
    assert_eq!((thread.mention(), thread.resolve().is_none()), ("<#4500>".to_owned(), true));
    assert_eq!(thread.fetch().await.unwrap().id(), 4000);
}

// The bot's own commands

fn is_alice(interaction: Interaction) -> bool {
    interaction.user.id == data::USER_ID
}

async fn sizes(_: Interaction, _current: String) -> Vec<Choice<String>> {
    vec![Choice::new("Large", "l".to_owned())]
}

/// Orders something.
#[bot::tree::command(extras = HashMap::from([("category".to_owned(), json!("food"))]))]
#[app_commands::describe(size = "The size")]
#[app_commands::rename(size = "how-big")]
#[app_commands::autocomplete(size = sizes)]
#[app_commands::check(is_alice)]
#[app_commands::default_permissions(manage_messages)]
#[app_commands::guild_only]
#[app_commands::guild_install]
async fn order(
    interaction: Interaction,
    size: String,
    #[default(app_commands::Range(2))] count: app_commands::Range<i64, 1, 5>,
) {
    interaction.response.send_message(format!("{size} {}", *count)).await?;
}

#[bot::tree::command]
#[app_commands::dm_only]
#[app_commands::user_install]
async fn private(_: Interaction) {}

#[bot::tree::command]
#[app_commands::private_channel_only]
async fn friends(_: Interaction) {}

#[bot::tree::command]
#[app_commands::guilds(3000)]
async fn local(_: Interaction) {}

#[app_commands::context_menu(name = "Wave at")]
async fn wave(interaction: Interaction, user: MemberOrUser) {
    interaction.response.send_message(format!("Hello {}", user.name)).await?;
}

#[bot::tree::context_menu(name = "Translate this")]
async fn translate_this(_: Interaction, _message: Message) {}

#[tokio::test]
async fn attributes_of_commands() {
    let mut world = world(vec![data::guild()]).await;
    let tree = world.bot.tree();
    let found = tree.get_command("order").await.unwrap().unwrap();
    let command: &app_commands::Command = found.as_command().unwrap();
    assert!(command.guild_only() && !command.nsfw());
    assert!(command.default_permissions().unwrap().manage_messages);
    assert_eq!(command.extras()["category"], "food");
    assert!(command.allowed_installs().unwrap().guild);
    assert_eq!(command.checks().len(), 1);

    let parameters = command.parameters();
    let size: &Parameter = &parameters[0];
    assert_eq!((size.name(), size.display_name(), size.description()), ("size", "how-big", "The size"));
    assert!(size.required() && size.autocomplete() && size.choices().is_empty());
    assert_eq!((size.type_(), size.command.name()), (AppCommandOptionType::String, "order".to_owned()));
    assert_eq!(size.locale_name().unwrap(), "how-big");
    assert_eq!(size.locale_description().unwrap(), "The size");
    let count = command.get_parameter("count").unwrap();
    assert_eq!((count.min_value(), count.max_value()), (Some(Number::Integer(1)), Some(Number::Integer(5))));
    assert!(!count.required() && count.channel_types().is_empty());

    let contexts =
        async |name: &str| tree.get_command(name).await.unwrap().unwrap().to_dict(&tree)["contexts"].clone();
    assert_eq!(contexts("private").await, json!([1]));
    assert_eq!(contexts("friends").await, json!([2]));
    let private = tree.get_command("private").await.unwrap().unwrap();
    assert_eq!(private.to_dict(&tree)["integration_types"], json!([1]));
    assert!(tree.get_command("local").await.unwrap().is_none());
    assert!(tree.get_command("local").guild(world.guild()).await.unwrap().is_some());

    // Checks and suggestions can change while the bot runs.
    command
        .autocomplete("size", |_: Interaction, _: String| async {
            vec![Choice::<String>::new("Tiny", "t".to_owned())]
        })
        .unwrap();
    let typing = json!({ "id": "77", "type": 1, "name": "order",
        "options": [{ "name": "how-big", "type": 3, "value": "", "focused": true }] });
    world.gateway.event("INTERACTION_CREATE", data::interaction(1, 4, typing)).await;
    assert_eq!(world.response(1).await["data"]["choices"][0]["name"], "Tiny");
    let check = command.checks().remove(0);
    command.remove_check(&check);
    assert!(command.checks().is_empty());
    command.add_check(is_alice);
    assert_eq!(command.checks().len(), 1);
}

#[tokio::test]
async fn context_menus() {
    let mut world = world(vec![data::guild()]).await;
    let tree = world.bot.tree();
    tree.add_command(wave).await.unwrap();
    let found = tree.get_command("Wave at").type_(AppCommandType::User).await.unwrap().unwrap();
    let menu: &ContextMenu = found.as_context_menu().unwrap();
    assert_eq!((menu.name(), menu.qualified_name()), ("Wave at".to_owned(), "Wave at".to_owned()));
    assert_eq!(menu.type_(), AppCommandType::User);
    assert!(!menu.nsfw() && !menu.guild_only() && menu.extras().is_empty());
    assert_eq!(
        (menu.default_permissions(), menu.allowed_contexts(), menu.allowed_installs()),
        (None, None, None)
    );
    let used = json!({
        "id": "77", "type": 2, "name": "Wave at", "target_id": "2000",
        "resolved": { "users": { "2000": data::user(2000, "alice") } },
    });
    world.gateway.event("INTERACTION_CREATE", data::interaction(1, 2, used.clone())).await;
    assert_eq!(world.response(1).await["data"]["content"], "Hello alice");

    menu.add_check(|_: Interaction| false);
    menu.error(|interaction: Interaction, error: AppCommandError| async move {
        interaction.response.send_message(format!("menu: {error}")).await?;
        Ok(())
    });
    world.gateway.event("INTERACTION_CREATE", data::interaction(2, 2, used)).await;
    let failed = world.response(2).await;
    assert_eq!(failed["data"]["content"], "menu: The check functions for context menu 'Wave at' failed.");
    let checks = menu.checks();
    menu.remove_check(&checks[0]);
    assert!(menu.checks().is_empty());
}

#[tokio::test]
async fn groups_carry_settings() {
    let mut world = world(vec![data::guild()]).await;
    let group = Group::new("tools", "Tools")
        .guild_only(true)
        .default_permissions(Permissions { ban_members: true, ..Permissions::none() })
        .extras(HashMap::from([("level".to_owned(), json!(3))]));
    group.add_command(private).unwrap();
    group.set_interaction_check(|_: Interaction| false);
    group.error(|interaction: Interaction, error: AppCommandError| async move {
        interaction.response.send_message(format!("group: {error}")).await?;
        Ok(())
    });
    let tree = world.bot.tree();
    tree.add_command(group.clone()).await.unwrap();
    let payload = tree.get_command("tools").await.unwrap().unwrap().to_dict(&tree);
    assert_eq!(
        (&payload["default_member_permissions"], &payload["dm_permission"]),
        (&json!("4"), &json!(false))
    );
    let used =
        json!({ "id": "77", "type": 1, "name": "tools", "options": [{ "name": "private", "type": 1 }] });
    world.gateway.event("INTERACTION_CREATE", data::interaction(1, 2, used)).await;
    let content = world.response(1).await["data"]["content"].clone();
    assert_eq!(content, "group: The check functions for command 'private' failed.");
}

// The tree

#[tokio::test]
async fn the_tree_can_change() {
    let mut world = world(vec![data::guild()]).await;
    let tree: CommandTree = world.bot.tree();
    let before = tree.get_commands().await.unwrap().len();
    // Walking gives slash commands only, unless it is told otherwise.
    assert_eq!(tree.walk_commands().await.unwrap().len(), before - 1);
    assert_eq!(
        tree.walk_commands().type_(AppCommandType::Message).await.unwrap()[0].name(),
        "Translate this"
    );
    let removed = tree.remove_command("private").await.unwrap().unwrap();
    assert_eq!(
        (removed.name(), tree.get_commands().await.unwrap().len()),
        ("private".to_owned(), before - 1)
    );
    tree.add_command(private).await.unwrap();
    let error = tree.add_command(private).await.unwrap_err();
    let discord::Error::AppCommandError(error) = error else { panic!("{error:?}") };
    let AppCommandError::CommandAlreadyRegistered { name, guild_id } = &*error else { panic!("{error:?}") };
    assert_eq!((&**name, *guild_id), ("private", None));
    assert_eq!(error.to_string(), "Command 'private' already registered.");

    tree.copy_global_to(world.guild()).unwrap();
    assert_eq!(tree.get_commands().guild(world.guild()).await.unwrap().len(), before + 1);
    tree.clear_commands(world.guild()).await.unwrap();
    assert!(tree.get_commands().guild(world.guild()).await.unwrap().is_empty());

    // Discord allows five context menus of a kind.
    tree.clear_commands(None).await.unwrap();
    for number in 0..5 {
        let menu = ContextMenu::new(format!("Menu {number}"), |_: Interaction, _: User| async {
            Ok::<_, discord::Error>(())
        });
        tree.add_command(menu.unwrap()).await.unwrap();
    }
    let error = tree.add_command(wave).await.unwrap_err();
    let discord::Error::AppCommandError(error) = error else { panic!("{error:?}") };
    let AppCommandError::CommandLimitReached { guild_id, limit, type_ } = *error else { panic!("{error:?}") };
    assert_eq!((guild_id, limit, type_), (None, 5, AppCommandType::User));

    let (seen, mut errors) = tokio::sync::mpsc::unbounded_channel();
    tree.error(move |_: Interaction, error: AppCommandError| {
        let seen = seen.clone();
        async move { seen.send(error).unwrap() }
    });
    tree.add_command(Group::new("a", "A group")).await.unwrap();
    let used = json!({ "id": "77", "type": 1, "name": "a", "options": [{ "name": "b", "type": 1 }] });
    let interaction =
        world.event::<events::Interaction>("INTERACTION_CREATE", data::interaction(1, 2, used)).await;
    assert!(tree.interaction_check(&interaction).await.unwrap());
    let error = tokio::time::timeout(WAIT, errors.recv()).await.unwrap().unwrap();
    let AppCommandError::CommandNotFound { name, parents, type_ } = error else { panic!("{error:?}") };
    assert_eq!((&*name, type_), ("b", AppCommandType::ChatInput));
    assert_eq!(parents, ["a"]);
}

#[tokio::test]
async fn options_that_do_not_fit() {
    let mut world = world(vec![data::guild()]).await;
    let (seen, mut errors) = tokio::sync::mpsc::unbounded_channel();
    world.bot.tree().error(move |_: Interaction, error: AppCommandError| {
        let seen = seen.clone();
        async move { seen.send(error).unwrap() }
    });
    let order = |options: Value| json!({ "id": "77", "type": 1, "name": "order", "options": options });
    world.gateway.event("INTERACTION_CREATE", data::interaction(1, 2, order(json!([])))).await;
    let error = tokio::time::timeout(WAIT, errors.recv()).await.unwrap().unwrap();
    let AppCommandError::CommandSignatureMismatch { command } = error else { panic!("{error:?}") };
    assert_eq!(command.name(), "order");

    let used = json!([{ "name": "how-big", "type": 3, "value": "l" }, { "name": "count", "type": 4, "value": "many" }]);
    world.gateway.event("INTERACTION_CREATE", data::interaction(2, 2, order(used))).await;
    let error = tokio::time::timeout(WAIT, errors.recv()).await.unwrap().unwrap();
    let AppCommandError::TransformerError { value, type_, transformer, .. } = &error else {
        panic!("{error:?}")
    };
    assert_eq!((&**value, *type_), ("many", AppCommandOptionType::Integer));
    assert!(error.to_string().starts_with(&format!("Failed to convert many to {transformer}")), "{error}");
}

#[tokio::test]
async fn failed_syncs_name_the_command() {
    let world = world(vec![data::guild()]).await;
    let tree = world.bot.tree();
    tree.clear_commands(None).await.unwrap();
    tree.add_command(private).await.unwrap();
    world.mock.on("PUT", COMMANDS, |_| {
        Reply::json(json!({
            "code": 50035, "message": "Invalid Form Body",
            "errors": { "0": { "name": { "_errors": [{ "code": "BAD", "message": "No such name." }] } } },
        }))
        .status(400)
    });
    let error = tree.sync().await.unwrap_err();
    let discord::Error::AppCommandError(error) = error else { panic!("{error:?}") };
    assert!(
        matches!(&*error, AppCommandError::CommandSyncFailure { original, .. } if original.status == 400)
    );
    assert_eq!(
        error.to_string(),
        "Failed to upload commands to Discord (HTTP status 400, error code 50035)\n\
         In command 'private' defined in function 'private'\n  name: No such name."
    );
}

#[test]
fn check_failures() {
    let failure = CheckFailure::NoPrivateMessage;
    assert_eq!(failure.to_string(), "This command cannot be used in direct messages.");
    let failure = CheckFailure::MissingRole { missing_role: RoleRef::Id(5) };
    assert_eq!(failure.to_string(), "Role 5 is required to run this command.");
    let failure = CheckFailure::BotMissingPermissions { missing_permissions: vec!["manage_messages"] };
    assert_eq!(failure.to_string(), "Bot requires Manage Messages permission(s) to run this command.");
}

// Translations

static LOADED: AtomicUsize = AtomicUsize::new(0);

struct Dutch;
impl Translator for Dutch {
    async fn load(&self) -> discord::Result<()> {
        LOADED.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    async fn unload(&self) -> discord::Result<()> {
        LOADED.fetch_add(10, Ordering::Relaxed);
        Ok(())
    }
    async fn translate(
        &self,
        string: &locale_str,
        locale: Locale,
        context: &TranslationContext,
    ) -> discord::Result<Option<String>> {
        if locale != Locale::Dutch {
            return Ok(None);
        }
        let place = match (&context.location, &context.data) {
            (TranslationContextLocation::CommandName, TranslationContextData::Command(command)) => {
                command.name()
            }
            (TranslationContextLocation::CommandDescription, TranslationContextData::Command(_)) => {
                "about".into()
            }
            (TranslationContextLocation::ParameterName, TranslationContextData::Parameter(p)) => {
                p.name().into()
            }
            (TranslationContextLocation::ParameterDescription, _) => {
                return Err(discord::Error::msg("no words"));
            }
            _ => return Ok(None),
        };
        Ok(Some(format!("{place}-{}", string.message.len())))
    }
}

#[tokio::test]
async fn commands_are_translated() {
    let world = world(vec![data::guild()]).await;
    let tree = world.bot.tree();
    tree.set_translator(Dutch).await.unwrap();
    assert!(tree.translator().is_some());
    assert_eq!(LOADED.load(Ordering::Relaxed), 1);
    world.mock.on("PUT", COMMANDS, |_| Reply::json(json!([])));
    tree.clear_commands(None).await.unwrap();
    tree.add_command(private).await.unwrap();
    tree.sync().await.unwrap();
    let sent = world.mock.expect("PUT", COMMANDS).await.json();
    assert_eq!(sent[0]["name_localizations"], json!({ "nl": "private-7" }));

    tree.add_command(order).await.unwrap();
    let error = tree.sync().await.unwrap_err();
    let discord::Error::AppCommandError(error) = error else { panic!("{error:?}") };
    let AppCommandError::TranslationError { string, locale, context, original } = &*error else {
        panic!("{error:?}")
    };
    assert_eq!((&**string, *locale), (&locale_str::new("The size"), Locale::Dutch));
    assert_eq!(context.location, TranslationContextLocation::ParameterDescription);
    assert_eq!(original.to_string(), "no words");
    tree.set_translator(None).await.unwrap();
    assert!(tree.translator().is_none());
    assert_eq!(LOADED.load(Ordering::Relaxed), 11);
}

/// Notes where every text is from, and translates none.
#[derive(Clone, Default)]
struct Places(std::sync::Arc<Mutex<Vec<String>>>);
impl Translator for Places {
    async fn translate(
        &self,
        string: &locale_str,
        locale: Locale,
        context: &TranslationContext,
    ) -> discord::Result<Option<String>> {
        if locale == Locale::Dutch {
            let kind = match &context.data {
                TranslationContextData::Command(_) => "command",
                TranslationContextData::Group(_) => "group",
                TranslationContextData::ContextMenu(_) => "menu",
                TranslationContextData::Parameter(_) => "parameter",
                TranslationContextData::Choice(_) => "choice",
                other => panic!("{other:?}"),
            };
            self.0.lock().unwrap().push(format!("{:?} {kind} {string}", context.location));
        }
        Ok(None)
    }
}

#[tokio::test]
async fn translators_know_what_they_translate() {
    #[app_commands::command]
    async fn cook(
        _: Interaction,
        #[describe("Which")]
        #[choices([Choice::new("Soup", 1)])]
        meal: i64,
    ) {
        let _ = meal;
    }
    #[app_commands::context_menu(name = "Feed")]
    async fn feed(_: Interaction, _user: User) {}

    let world = world(vec![data::guild()]).await;
    let tree = world.bot.tree();
    let places = Places::default();
    tree.set_translator(places.clone()).await.unwrap();
    world.mock.on("PUT", COMMANDS, |_| Reply::json(json!([])));
    tree.clear_commands(None).await.unwrap();
    let group = Group::new("kitchen", "Food");
    group.add_command(cook).unwrap();
    tree.add_command(group).await.unwrap();
    tree.add_command(feed).await.unwrap();
    tree.sync().await.unwrap();
    let mut seen = std::mem::take(&mut *places.0.lock().unwrap());
    seen.sort();
    let location = |location: TranslationContextLocation, rest: &str| format!("{location:?} {rest}");
    let mut expected = [
        location(TranslationContextLocation::CommandDescription, "command …"),
        location(TranslationContextLocation::CommandName, "command cook"),
        location(TranslationContextLocation::CommandName, "menu Feed"),
        location(TranslationContextLocation::GroupDescription, "group Food"),
        location(TranslationContextLocation::GroupName, "group kitchen"),
        location(TranslationContextLocation::ParameterDescription, "parameter Which"),
        location(TranslationContextLocation::ParameterName, "parameter meal"),
        location(TranslationContextLocation::ChoiceName, "choice Soup"),
    ];
    expected.sort();
    assert_eq!(seen, expected);
    assert_eq!(TranslationContextLocation::Elsewhere.to_string(), "other");
    tree.set_translator(None).await.unwrap();
}
