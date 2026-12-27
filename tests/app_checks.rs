//! The checks, attributes and transformers of application commands. Every command is inside the test that
//! uses it.

mod common;

use std::time::Duration;

use common::{World, world};
use discord::app_commands::{Choice, Number, OptionValue, Timestamp, Transform, Transformer};
use discord::ext::commands::Cooldown;
use discord::prelude::*;
use discord::{AppCommandOptionType, ChannelType};
use discord_mock::{Reply, data};
use serde_json::{Value, json};

async fn use_command(world: &mut World, id: u64, name: &str, change: impl FnOnce(&mut Value)) -> String {
    let command = json!({ "id": "77", "type": 1, "name": name, "options": [] });
    let mut interaction = data::interaction(id, 2, command);
    change(&mut interaction);
    world.gateway.event("INTERACTION_CREATE", interaction).await;
    world.response(id).await["data"]["content"].as_str().unwrap().to_owned()
}

/// Every failure is answered with its text, so the tests can see it.
#[bot::tree::error]
async fn on_app_command_error(interaction: Interaction, error: app_commands::AppCommandError) {
    interaction.response.send_message(error).await?;
}

#[tokio::test]
async fn checks_look_at_roles_and_permissions() {
    #[app_commands::command]
    #[app_commands::checks::has_role(5001)]
    async fn one_role(interaction: Interaction) {
        interaction.response.send_message("ran").await?;
    }
    #[app_commands::command]
    #[app_commands::checks::has_any_role("Boss", 5001)]
    async fn any_role(interaction: Interaction) {
        interaction.response.send_message("ran").await?;
    }
    #[app_commands::command]
    #[app_commands::checks::has_permissions(manage_messages, ban_members)]
    async fn allowed(interaction: Interaction) {
        interaction.response.send_message("ran").await?;
    }
    #[app_commands::command]
    #[app_commands::checks::bot_has_permissions(manage_messages)]
    async fn bot_allowed(interaction: Interaction) {
        interaction.response.send_message("ran").await?;
    }

    let mut guild = data::guild();
    guild["roles"].as_array_mut().unwrap().push(data::role(5001, "Helper", 1, 0));
    let mut world = world(vec![guild]).await;
    let tree = world.bot.tree();
    tree.add_command(one_role).await.unwrap();
    tree.add_command(any_role).await.unwrap();
    tree.add_command(allowed).await.unwrap();
    tree.add_command(bot_allowed).await.unwrap();

    let cases = [
        ("one_role", "Role 5001 is required to run this command."),
        ("any_role", "You are missing at least one of the required roles: 'Boss' or '5001'"),
        ("allowed", "You are missing Ban Members permission(s) to run this command."),
        ("bot_allowed", "Bot requires Manage Messages permission(s) to run this command."),
    ];
    for (index, (name, refused)) in cases.into_iter().enumerate() {
        let id = index as u64 * 2;
        // 1 << 13 is `manage_messages`, 1 << 2 `ban_members`.
        let without = |interaction: &mut Value| {
            interaction["member"]["roles"] = json!([]);
            interaction["member"]["permissions"] = json!("8192");
            interaction["app_permissions"] = json!("0");
        };
        let with = |interaction: &mut Value| {
            interaction["member"]["roles"] = json!(["5001"]);
            interaction["member"]["permissions"] = json!("8196");
            interaction["app_permissions"] = json!("8192");
        };
        assert_eq!(use_command(&mut world, id + 1, name, without).await, refused);
        assert_eq!(use_command(&mut world, id + 2, name, with).await, "ran", "{name}");
    }
}

#[tokio::test]
async fn cooldowns_have_a_key_and_can_change() {
    /// One use for each channel.
    #[app_commands::command]
    #[app_commands::checks::cooldown(1, 60.0, key = |i: &Interaction| i.channel_id())]
    async fn per_channel(interaction: Interaction) {
        interaction.response.send_message("ran").await?;
    }
    /// The owner of the server may do what they like.
    fn unless_owner(interaction: &Interaction) -> Option<Cooldown> {
        (interaction.user.id != data::USER_ID).then(|| Cooldown::new(2, 60.0))
    }
    #[app_commands::command]
    #[app_commands::checks::dynamic_cooldown(unless_owner)]
    async fn not_for_all(interaction: Interaction) {
        interaction.response.send_message("ran").await?;
    }

    let mut world = world(vec![data::guild()]).await;
    let tree = world.bot.tree();
    tree.add_command(per_channel).await.unwrap();
    tree.add_command(not_for_all).await.unwrap();

    let by = |user: u64| {
        move |interaction: &mut Value| interaction["member"]["user"]["id"] = json!(user.to_string())
    };
    assert_eq!(use_command(&mut world, 1, "per_channel", by(1)).await, "ran");
    let refused = use_command(&mut world, 2, "per_channel", by(2)).await;
    assert_eq!(refused, "You are on cooldown. Try again in 60.00s");
    let elsewhere = |interaction: &mut Value| interaction["channel"]["id"] = json!("4001");
    assert_eq!(use_command(&mut world, 3, "per_channel", elsewhere).await, "ran");

    let mut answers = Vec::new();
    for id in 4..7 {
        answers.push(use_command(&mut world, id, "not_for_all", by(9)).await);
        assert_eq!(use_command(&mut world, id + 10, "not_for_all", by(data::USER_ID)).await, "ran");
    }
    assert_eq!(answers, ["ran", "ran", "You are on cooldown. Try again in 60.00s"]);
}

#[tokio::test]
async fn attributes_describe_where_and_how() {
    #[app_commands::command]
    #[app_commands::describe(member = "Who to greet", times = "How often")]
    #[app_commands::rename(member = "who")]
    #[app_commands::guild_install]
    #[app_commands::user_install]
    async fn greet(interaction: Interaction, member: User, times: Option<i64>) {
        interaction.response.send_message(format!("{} {times:?}", member.name)).await?;
    }
    #[app_commands::command]
    #[app_commands::dm_only]
    async fn direct(_: Interaction) {}
    #[app_commands::command]
    #[app_commands::private_channel_only]
    #[app_commands::guilds(3000, 3001)]
    async fn between_users(_: Interaction) {}
    #[app_commands::context_menu(name = "Look at")]
    async fn look_at(interaction: Interaction, user: User) {
        interaction.response.send_message(user.name.to_string()).await?;
    }

    let world = world(vec![data::guild()]).await;
    let tree = world.bot.tree();
    tree.add_command(greet).await.unwrap();
    tree.add_command(direct).await.unwrap();
    tree.add_command(look_at).await.unwrap();
    tree.add_command(between_users).await.unwrap();
    world.mock.on("PUT", "/applications/{id}/commands", |_| Reply::json(json!([])));
    world.mock.on("PUT", "/applications/{id}/guilds/{guild}/commands", |_| Reply::json(json!([])));

    tree.sync().await.unwrap();
    let sent = world.mock.expect("PUT", "/applications/{id}/commands").await.json();
    let find = |name: &str| sent.as_array().unwrap().iter().find(|c| c["name"] == name).unwrap();
    let greet = find("greet");
    assert_eq!(greet["integration_types"], json!([0, 1]));
    assert_eq!(
        (&greet["options"][0]["name"], &greet["options"][0]["description"]),
        (&json!("who"), &json!("Who to greet"))
    );
    assert_eq!(
        (&greet["options"][1]["name"], &greet["options"][1]["description"]),
        (&json!("times"), &json!("How often"))
    );
    assert_eq!(find("direct")["contexts"], json!([1]));
    assert_eq!(find("Look at")["type"], 2);
    assert_eq!(sent.as_array().unwrap().len(), 3);

    for guild in [3000, 3001] {
        tree.sync().guild(guild).await.unwrap();
        let sent = world.mock.expect("PUT", "/applications/{id}/guilds/{guild}/commands").await.json();
        assert_eq!((&sent[0]["name"], &sent[0]["contexts"]), (&json!("between_users"), &json!([2])));
    }
}

#[tokio::test]
async fn transformers_describe_their_option_and_make_the_value() {
    /// Minutes that become a `Duration`.
    #[derive(Debug)]
    struct Minutes;
    impl Transformer for Minutes {
        type Output = Duration;
        const AUTOCOMPLETE: bool = true;
        fn type_() -> AppCommandOptionType {
            AppCommandOptionType::Integer
        }
        fn min_value() -> Option<Number> {
            Some(Number::Integer(1))
        }
        fn max_value() -> Option<Number> {
            Some(Number::Integer(90))
        }
        async fn transform(_: &Interaction, value: OptionValue) -> discord::Result<Duration> {
            match value {
                OptionValue::Integer(13) => Err(discord::Error::msg("unlucky")),
                OptionValue::Integer(minutes) => Ok(Duration::from_secs(60 * minutes as u64)),
                other => panic!("{other:?}"),
            }
        }
        async fn autocomplete(_: &Interaction, current: String) -> discord::Result<Vec<Choice>> {
            Ok(vec![Choice::<i64>::new(format!("{current} minutes"), 5).into()])
        }
    }
    /// The name of a place to talk.
    struct Place(String);
    impl Transformer for Place {
        type Output = Self;
        fn type_() -> AppCommandOptionType {
            AppCommandOptionType::Channel
        }
        fn channel_types() -> Vec<ChannelType> {
            vec![ChannelType::Voice, ChannelType::StageVoice]
        }
        async fn transform(_: &Interaction, value: OptionValue) -> discord::Result<Self> {
            Ok(Self(value.to_string()))
        }
    }

    #[app_commands::command]
    async fn rest(
        interaction: Interaction,
        time: Transform<Duration, Minutes>,
        place: Option<Place>,
        until: Option<Timestamp>,
    ) {
        let names = interaction.namespace();
        let place = place.map_or("nowhere".to_owned(), |place| place.0);
        let until = until.map(|time| time.timestamp());
        let text = format!("{} s, {place}, {until:?}, {}", time.as_secs(), names.len());
        interaction.response.send_message(text).await?;
    }

    let mut world = world(vec![data::guild()]).await;
    world.bot.tree().add_command(rest).await.unwrap();
    world.mock.on("PUT", "/applications/{id}/commands", |_| Reply::json(json!([])));
    world.bot.tree().sync().await.unwrap();
    let sent = world.mock.expect("PUT", "/applications/{id}/commands").await.json();
    let options = &sent[0]["options"];
    assert_eq!((&options[0]["type"], &options[0]["autocomplete"]), (&json!(4), &json!(true)));
    assert_eq!((&options[0]["min_value"], &options[0]["max_value"]), (&json!(1), &json!(90)));
    assert_eq!((&options[1]["type"], &options[1]["channel_types"]), (&json!(7), &json!([2, 13])));
    assert_eq!(options[2]["type"], json!(Timestamp::type_().value()));
    let time = |minutes: i64| json!({ "name": "time", "type": 4, "value": minutes });
    let with = |options: Value| move |interaction: &mut Value| interaction["data"]["options"] = options;
    assert_eq!(use_command(&mut world, 1, "rest", with(json!([time(2)]))).await, "120 s, nowhere, None, 1");
    let all = json!([time(3), { "name": "until", "type": 3, "value": "<t:1700000000:R>" }]);
    assert_eq!(use_command(&mut world, 2, "rest", with(all)).await, "180 s, nowhere, Some(1700000000), 2");
    let refused = use_command(&mut world, 3, "rest", with(json!([time(13)]))).await;
    assert_eq!(refused, "Failed to convert 13 to Minutes");
    let wrong = json!([time(3), { "name": "until", "type": 3, "value": "soon" }]);
    let refused = use_command(&mut world, 4, "rest", with(wrong)).await;
    assert_eq!(refused, "Failed to convert soon to Timestamp");

    let focused = json!({ "name": "time", "type": 4, "value": "5", "focused": true });
    let typing = json!({ "id": "77", "type": 1, "name": "rest", "options": [focused] });
    world.gateway.event("INTERACTION_CREATE", data::interaction(5, 4, typing)).await;
    let choices = &world.response(5).await["data"]["choices"];
    assert_eq!(*choices, json!([{ "name": "5 minutes", "value": 5 }]));
}
