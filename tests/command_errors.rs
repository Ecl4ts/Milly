//! The errors of commands and the ways to call a command, against the mock server.

mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{World, world};
use discord::app_commands::AppCommandError;
use discord::ext::commands::{
    self, CheckFailure, Command, ConcurrencySlot, Converter, Cooldown, CooldownMapping, ExtensionError,
    IntoCommand, MaxConcurrency, ParameterKind, RoleRef,
};
use discord::prelude::*;
use discord::{Error, MessageableChannel};
use discord_mock::data::{self, CHANNEL_ID, GUILD_ID, USER_ID};
use serde_json::{Value, json};

const SENT: &str = "/channels/{id}/messages";

fn text(content: &str) -> Value {
    let mut message = data::message(1, content);
    message["guild_id"] = json!(GUILD_ID.to_string());
    message
}

impl World {
    async fn say(&mut self, content: &str) -> String {
        self.gateway.event("MESSAGE_CREATE", text(content)).await;
        self.mock.expect("POST", SENT).await.json()["content"].as_str().unwrap().to_owned()
    }
    async fn fail(&mut self, content: &str) -> CommandError {
        self.event::<events::CommandError>("MESSAGE_CREATE", text(content)).await.1
    }
    async fn refuse(&mut self, content: &str) -> CheckFailure {
        match self.fail(content).await {
            CommandError::CheckFailure(failure) => failure,
            other => panic!("not a check failure: {other:?}"),
        }
    }
    /// The context that a message with this text makes, without running anything.
    async fn context(&mut self, content: &str) -> Context {
        let message = self.event::<events::Message>("MESSAGE_CREATE", text(content)).await;
        self.bot.get_context(&message).await.unwrap()
    }
}

#[tokio::test]
async fn checks_say_what_is_missing() {
    #[commands::command]
    #[commands::bot_has_role("dj")]
    async fn one_role(_ctx: Context) {}
    #[commands::command]
    #[commands::bot_has_any_role("dj", 77)]
    async fn any_role(_ctx: Context) {}
    #[commands::command]
    #[commands::has_guild_permissions(ban_members = true)]
    async fn author_ban(_ctx: Context) {}
    #[commands::command]
    #[commands::bot_has_guild_permissions(ban_members = true)]
    async fn bot_ban(_ctx: Context) {}
    #[commands::command]
    #[commands::is_nsfw]
    async fn adult(_ctx: Context) {}
    #[commands::command]
    #[commands::is_owner]
    async fn mine(_ctx: Context) {}
    #[commands::command]
    #[commands::check_any(commands::checks::dm_only(), commands::checks::is_nsfw())]
    async fn either(_ctx: Context) {}

    let mut guild = data::guild();
    guild["owner_id"] = json!("1");
    guild["roles"][1]["permissions"] = json!("0");
    let bot = Bot::new("!", Intents::all()).owner_id(1);
    let mut world = common::connect(discord_mock::Mock::start().await, bot, vec![guild]).await;
    world.bot.wait_until_ready().await;
    for command in [
        one_role.into_command(),
        any_role.into_command(),
        author_ban.into_command(),
        bot_ban.into_command(),
        adult.into_command(),
        mine.into_command(),
        either.into_command(),
    ] {
        world.bot.add_command(command.unwrap()).unwrap();
    }

    let failure = world.refuse("!one_role").await;
    let CheckFailure::BotMissingRole { missing_role: RoleRef::Name(name) } = failure else {
        panic!("{failure:?}")
    };
    assert_eq!(name, "dj");
    let failure = world.refuse("!any_role").await;
    let CheckFailure::BotMissingAnyRole { missing_roles } = failure else { panic!("{failure:?}") };
    assert!(matches!(&missing_roles[..], [RoleRef::Name(_), RoleRef::Id(77)]), "{missing_roles:?}");
    let failure = world.refuse("!author_ban").await;
    let CheckFailure::MissingPermissions { missing_permissions } = failure else { panic!("{failure:?}") };
    assert_eq!(missing_permissions, ["ban_members"]);
    let failure = world.refuse("!bot_ban").await;
    let CheckFailure::BotMissingPermissions { missing_permissions } = failure else { panic!("{failure:?}") };
    assert_eq!(missing_permissions, ["ban_members"]);
    let failure = world.refuse("!adult").await;
    let CheckFailure::NSFWChannelRequired { channel } = failure else { panic!("{failure:?}") };
    assert_eq!(channel.id(), CHANNEL_ID);
    let failure = world.refuse("!either").await;
    let CheckFailure::CheckAnyFailure { errors, .. } = failure else { panic!("{failure:?}") };
    assert_eq!(errors.len(), 2);

    let failure = world.refuse("!mine").await;
    let CheckFailure::NotOwner(text) = failure else { panic!("{failure:?}") };
    assert_eq!(text, "You do not own this bot.");
}

struct Even;
impl Converter for Even {
    async fn convert(_ctx: &Context, argument: &str) -> discord::Result<Self> {
        match argument {
            "odd" => Err(CommandError::UserInputError("not even".into()).into()),
            _ => Ok(argument.parse::<i64>().map(|_| Even)?),
        }
    }
}

#[tokio::test]
async fn bad_input_and_failures_are_reported() {
    #[commands::command]
    async fn needs(_ctx: Context, first: String) {
        let _ = first;
    }
    #[commands::command]
    async fn upload(_ctx: Context, picture: discord::Attachment) {
        let _ = picture;
    }
    #[commands::command(ignore_extra = false)]
    async fn strict(_ctx: Context, only: i64) {
        let _ = only;
    }
    #[commands::command(enabled = false)]
    async fn closed(_ctx: Context) {}
    #[commands::command]
    async fn even(_ctx: Context, number: Even) {
        let _ = number;
    }
    #[commands::command]
    #[commands::cooldown(1, 60.0, BucketType::Channel)]
    async fn slow(ctx: Context) {
        ctx.send("done").await?;
    }

    let mut world = world(vec![data::guild()]).await;
    let bot = world.bot.clone();
    bot.add_command(needs).unwrap();
    bot.add_command(upload).unwrap();
    bot.add_command(strict).unwrap();
    bot.add_command(closed).unwrap();
    bot.add_command(even).unwrap();
    bot.add_command(slow).unwrap();

    let error = world.fail("!needs").await;
    assert!(error.is_user_input_error());
    let CommandError::MissingRequiredArgument { param } = error else { panic!("{error:?}") };
    assert_eq!(
        (param.name(), param.displayed_name(), param.kind()),
        ("first", "first", ParameterKind::Positional)
    );
    let error = world.fail("!upload").await;
    let CommandError::MissingRequiredAttachment { param } = error else { panic!("{error:?}") };
    assert_eq!(param.name(), "picture");
    let error = world.fail("!strict 1 2").await;
    let CommandError::TooManyArguments(text) = error else { panic!("{error:?}") };
    assert_eq!(text, "Too many arguments passed to strict");
    let error = world.fail("!closed").await;
    let CommandError::DisabledCommand(text) = error else { panic!("{error:?}") };
    assert_eq!(text, "closed command is disabled");
    assert!(!bot.get_command("closed").unwrap().enabled());
    bot.get_command("closed").unwrap().set_enabled(true);
    world.event::<events::CommandCompletion>("MESSAGE_CREATE", self::text("!closed")).await;

    let error = world.fail("!even odd").await;
    let CommandError::UserInputError(text) = error else { panic!("{error:?}") };
    assert_eq!(text, "not even");
    let error = world.fail("!even two").await;
    let CommandError::ConversionError { converter, original } = error else { panic!("{error:?}") };
    assert_eq!(converter, "Even");
    assert!(original.downcast_ref::<std::num::ParseIntError>().is_some());

    assert_eq!(world.say("!slow").await, "done");
    let error = world.fail("!slow").await;
    let CommandError::CommandOnCooldown { cooldown, retry_after, type_ } = error else { panic!("{error:?}") };
    assert_eq!((cooldown.rate, type_), (1, BucketType::Channel));
    assert!(retry_after > 50.0 && retry_after <= 60.0);
}

#[tokio::test]
async fn a_failing_slash_command_is_a_hybrid_error() {
    #[commands::hybrid_command]
    async fn explode(_ctx: Context, count: i64) -> discord::Result<()> {
        Err(Error::msg(format!("{count} things broke")))
    }
    let mut world = world(vec![data::guild()]).await;
    world.bot.add_command(explode).unwrap();
    let use_ = data::interaction(
        1,
        2,
        json!({ "id": "77", "type": 1, "name": "explode", "options": [{ "name": "count", "type": 4, "value": 3 }] }),
    );
    let (ctx, error) = world.event::<events::CommandError>("INTERACTION_CREATE", use_).await;
    let CommandError::HybridCommandError { original } = &error else { panic!("{error:?}") };
    assert!(matches!(&**original, AppCommandError::CommandInvokeError { .. }), "{original:?}");
    assert!(original.to_string().ends_with("3 things broke"), "{original}");
    assert!(ctx.command_failed() && ctx.interaction.is_some());
    assert_eq!(ctx.prefix().as_deref(), Some("/"));

    // Outside of an event handler, a context can be made from the interaction itself.
    let interaction = ctx.interaction.clone().unwrap();
    let again = Context::from_interaction(&interaction).await.unwrap();
    assert_eq!(again.command().unwrap().name(), "explode");
    assert!(again.valid());
}

mod broken {
    use discord::prelude::*;
    #[commands::setup]
    async fn setup(_bot: Bot) -> discord::Result<()> {
        Err(discord::Error::msg("no database"))
    }
}
mod endless {
    use discord::prelude::*;
    #[commands::teardown]
    async fn teardown(_bot: Bot) {}
}

#[tokio::test]
async fn extension_errors_name_the_extension() {
    let bot = Bot::new("!", Intents::none());
    let error = bot.load_extension("broken").await.unwrap_err();
    let Some(ExtensionError::ExtensionFailed { name, original }) = error.downcast_ref() else {
        panic!("{error:?}")
    };
    assert_eq!((name.as_str(), original.to_string().as_str()), ("broken", "no database"));
    let error = bot.load_extension("endless").await.unwrap_err();
    let Some(ExtensionError::NoEntryPointError { name }) = error.downcast_ref() else { panic!("{error:?}") };
    assert_eq!(name, "endless");
    let error = bot.load_extension("nowhere").await.unwrap_err();
    let Some(ExtensionError::ExtensionNotFound { name }) = error.downcast_ref() else { panic!("{error:?}") };
    assert_eq!(name, "nowhere");
    let error = bot.reload_extension("broken").await.unwrap_err();
    let Some(ExtensionError::ExtensionNotLoaded { name }) = error.downcast_ref() else { panic!("{error:?}") };
    assert_eq!(name, "broken");
}

/// A place for hooks and commands to write down what happened.
type Log = Arc<Mutex<Vec<String>>>;

fn note(
    log: &Log,
    text: &'static str,
) -> impl Fn(Context) -> std::future::Ready<discord::Result<()>> + use<> {
    let log = log.clone();
    move |ctx| {
        log.lock().unwrap().push(format!("{text} {}", ctx.command().unwrap()));
        std::future::ready(Ok(()))
    }
}

#[tokio::test]
async fn commands_can_be_changed_and_called_from_code() {
    #[commands::command(aliases = ["plus"], brief = "Adds.", usage = "<a> <b>", rest_is_raw)]
    async fn add(ctx: Context, a: i64, #[default(1)] b: i64) {
        ctx.send(format!("{}", a + b)).await?;
    }

    let mut world = world(vec![data::guild()]).await;
    let bot = world.bot.clone();
    bot.add_command(add).unwrap();
    let command: Command = bot.get_command("plus").unwrap();
    assert_eq!((command.name(), command.aliases()), ("add".into(), vec!["plus".to_owned()]));
    assert_eq!((command.brief(), command.signature()), (Some("Adds.".into()), "<a> <b>".into()));
    assert_eq!(command.usage().as_deref(), Some("<a> <b>"));
    command.set_usage(None);
    assert_eq!(command.signature(), "<a> [b=1]");
    assert!(command.rest_is_raw() && command.ignore_extra());
    assert!(!command.cooldown_after_parsing() && !command.require_var_positional());
    let names: Vec<_> = command.clean_params().iter().map(|param| param.name()).collect();
    assert_eq!(names, ["a", "b"]);
    assert_eq!(command.clean_params()[1].displayed_default(), Some("1"));

    let log = Log::default();
    command.before_invoke(note(&log, "before"));
    command.after_invoke(note(&log, "after"));
    bot.before_invoke(note(&log, "bot before"));
    bot.after_invoke(note(&log, "bot after"));
    let ctx = world.context("!add 2 3").await;
    assert_eq!(world.mock.expect("POST", SENT).await.json()["content"], "5");
    tokio::time::sleep(Duration::from_millis(100)).await;
    let order = ["before add", "bot before add", "after add", "bot after add"];
    let mut seen = std::mem::take(&mut *log.lock().unwrap());
    seen.sort_by_key(|line| order.iter().position(|known| known == line));
    assert_eq!(seen, order);

    // The context has not been used yet: `get_context` only looks at the message.
    assert!(ctx.valid() && !ctx.command_failed());
    assert_eq!((ctx.prefix().as_deref(), ctx.invoked_with().as_deref()), (Some("!"), Some("add")));
    assert!(command.can_run(&ctx).await.unwrap());
    command.invoke(&ctx).await.unwrap();
    assert_eq!(world.mock.expect("POST", SENT).await.json()["content"], "5");
    assert_eq!(log.lock().unwrap().len(), 4);
    log.lock().unwrap().clear();

    ctx.reinvoke().await.unwrap();
    assert_eq!(world.mock.expect("POST", SENT).await.json()["content"], "5");
    assert!(log.lock().unwrap().is_empty(), "hooks are left out unless asked for");
    ctx.reinvoke().call_hooks(true).await.unwrap();
    assert_eq!(log.lock().unwrap().len(), 4);
    log.lock().unwrap().clear();
    command.call_before_hooks(&ctx).await.unwrap();
    command.call_after_hooks(&ctx).await.unwrap();
    assert_eq!(log.lock().unwrap().len(), 4);

    ctx.invoke(&command, (40_i64, 2_i64)).await.unwrap();
    let mut answers = Vec::new();
    while answers.last() != Some(&json!("42")) {
        answers.push(world.mock.expect("POST", SENT).await.json()["content"].clone());
    }

    let copy = command.copy();
    assert!(copy != command && copy.name() == "add");

    // A message without a command makes a context that cannot be invoked.
    let ctx = world.context("just talking").await;
    assert!(!ctx.valid() && ctx.command().is_none());
    assert!(ctx.reinvoke().await.is_err());
}

#[tokio::test]
async fn global_checks_can_be_removed() {
    #[commands::command]
    async fn open(ctx: Context) {
        ctx.send("welcome").await?;
    }
    let mut world = world(vec![data::guild()]).await;
    let bot = world.bot.clone();
    bot.add_command(open).unwrap();
    let ctx = world.context("!open").await;
    let no = commands::checks::check(|_ctx: Context| async { false });
    for once in [false, true] {
        assert!(bot.can_run(&ctx, once).await.unwrap());
        bot.add_check(no.clone(), once);
        assert!(!bot.can_run(&ctx, once).await.unwrap());
        assert!(matches!(world.refuse("!open").await, CheckFailure::Message(_)));
        bot.remove_check(&no, once);
        assert!(bot.can_run(&ctx, once).await.unwrap());
    }
    world.mock.requests();
    bot.invoke(&ctx).await.unwrap();
    bot.process_commands(&ctx.message).await.unwrap();
    assert_eq!(bot.get_prefix(&ctx.message).await.unwrap(), ["!"]);
}

#[tokio::test]
async fn groups_know_their_subcommands() {
    #[commands::group(case_insensitive)]
    async fn outer(ctx: Context) {
        let passed = ctx.subcommand_passed();
        let known = ctx.invoked_subcommand().map(|command| command.qualified_name());
        ctx.send(format!("{passed:?} {known:?}")).await?;
    }
    #[commands::command(parent = outer)]
    async fn inner(ctx: Context) {
        ctx.send(format!("{:?} {}", ctx.invoked_parents(), ctx.invoked_with().unwrap())).await?;
    }
    let mut world = world(vec![data::guild()]).await;
    let bot = world.bot.clone();
    bot.add_command(outer).unwrap();
    assert_eq!(world.say("!outer what").await, "Some(\"what\") None");
    assert_eq!(world.say("!outer INNER").await, "Some(\"INNER\") Some(\"outer inner\")");
    assert_eq!(world.mock.expect("POST", SENT).await.json()["content"], "[\"outer\"] INNER");

    let group: commands::Group = bot.get_command("outer").unwrap().as_group().unwrap();
    assert!(group.case_insensitive() && !GroupMixin::case_insensitive(&bot));
    let all: HashMap<String, Command> = group.all_commands();
    assert_eq!(all.keys().collect::<Vec<_>>(), ["inner"]);
    let ctx = world.context("!outer inner").await;
    assert_eq!(
        world.mock.expect("POST", SENT).await.json()["content"],
        "Some(\"inner\") Some(\"outer inner\")"
    );
    group.invoke(&ctx).await.unwrap();
    group.reinvoke(&ctx, false).await.unwrap();
    group.recursively_remove_all_commands();
    assert!(group.all_commands().is_empty());
}

#[tokio::test]
async fn cooldowns_and_limits_have_buckets() {
    let mut world = world(vec![data::guild()]).await;
    let ctx = world.context("!x").await;
    let keys = [
        (BucketType::Default, 0),
        (BucketType::User, USER_ID),
        (BucketType::Guild, GUILD_ID),
        (BucketType::Channel, CHANNEL_ID),
        (BucketType::Category, CHANNEL_ID),
        (BucketType::Role, GUILD_ID),
    ];
    for (bucket, expected) in keys {
        let (first, second) = bucket.get_key(&ctx);
        assert!([first, second].contains(&expected), "{bucket}: {first} {second}");
    }
    let (first, second) = BucketType::Member.get_key(&ctx);
    assert_eq!([first.min(second), first.max(second)], [USER_ID, GUILD_ID]);

    let mapping = CooldownMapping::dynamic(|_ctx| Some(Cooldown::new(2, 10.0)), BucketType::Guild).unwrap();
    assert_eq!(mapping.type_(), BucketType::Guild);
    assert_eq!(mapping.create_bucket(&ctx).unwrap().rate, 2);
    assert_eq!(mapping.get_bucket(&ctx, None).unwrap().get_tokens(None), 2);
    assert_eq!(mapping.update_rate_limit(&ctx, None, 1), None);
    assert_eq!(mapping.get_bucket(&ctx, None).unwrap().get_tokens(None), 1);
    assert_eq!(mapping.update_rate_limit(&ctx, None, 1), None);
    assert!(mapping.update_rate_limit(&ctx, None, 1).unwrap() > 9.0);
    let free = CooldownMapping::dynamic(|_ctx| None, BucketType::User).unwrap();
    assert!(free.get_bucket(&ctx, None).is_none());

    let limit = MaxConcurrency::new(1, BucketType::User, false).unwrap();
    assert_eq!(limit.get_key(&ctx), BucketType::User.get_key(&ctx));
    let slot: ConcurrencySlot = limit.acquire(&ctx).await.unwrap();
    let error = limit.acquire(&ctx).await.unwrap_err();
    assert!(matches!(error, CommandError::MaxConcurrencyReached { number: 1, per: BucketType::User }));
    drop(slot);
    assert!(limit.acquire(&ctx).await.is_ok(), "dropping the slot gives it back");
}

#[tokio::test]
async fn parameters_can_default_to_the_context() {
    use discord::ext::commands::{
        Author, ContextDefault, CurrentChannel, CurrentGuild, Parameter, ParameterKind,
    };

    #[commands::command]
    async fn whoami(
        ctx: Context,
        #[default(Author)] who: Member,
        #[default(CurrentChannel)] place: TextChannel,
        #[default(CurrentGuild)] server: Guild,
    ) {
        ctx.send(format!("{} {} {}", who.name, place.name, server.name)).await?;
    }
    let mut world = world(vec![data::guild()]).await;
    world.bot.add_command(whoami).unwrap();
    assert_eq!(world.say("!whoami").await, "alice general Mock Guild");
    let command = world.bot.get_command("whoami").unwrap();
    let first: &Parameter = &command.clean_params()[0];
    assert_eq!((first.kind(), first.displayed_name()), (ParameterKind::Positional, "who"));
    let shown: Vec<_> = command.clean_params().iter().map(|p| p.displayed_default().unwrap()).collect();
    assert_eq!(shown, ["<you>", "<this channel>", "<this server>"]);
    let ctx = world.context("hello").await;
    let guild: Guild = CurrentGuild::get(&ctx).unwrap();
    let member: Member = Author::get(&ctx).unwrap();
    let channel: MessageableChannel = CurrentChannel::get(&ctx).unwrap();
    assert_eq!((guild.id(), member.id(), channel.id()), (GUILD_ID, USER_ID, CHANNEL_ID));
}
