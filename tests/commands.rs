//! The prefix command framework against the mock server.

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{World, world};
use discord::ext::commands::{
    self, AnyCog, Command, CommandRegistrationError, Cooldown, CooldownMapping, ExtensionError, Group,
    MaxConcurrency,
};
use discord::prelude::*;
use discord_mock::{Mock, data};
use serde_json::{Value, json};

const SENT: &str = "/channels/{id}/messages";

fn text(content: &str) -> Value {
    data::message(1, content)
}

impl World {
    /// Says something in the test channel and returns what the bot answers.
    async fn say(&mut self, content: &str) -> String {
        self.gateway.event("MESSAGE_CREATE", text(content)).await;
        self.mock.expect("POST", SENT).await.json()["content"].as_str().unwrap().to_owned()
    }
    /// Says something that makes a command fail.
    async fn fail(&mut self, content: &str) -> CommandError {
        self.event::<events::CommandError>("MESSAGE_CREATE", text(content)).await.1
    }
    async fn bot_world() -> Self {
        world(vec![data::guild()]).await
    }
}

// Groups

/// Changes settings.
#[bot::group(aliases = ["config"], invoke_without_command, case_insensitive)]
async fn settings(ctx: Context) {
    ctx.send("which setting?").await?;
}

#[bot::command(parent = settings, aliases = ["pfx"])]
async fn prefix(ctx: Context, value: String) {
    let parents = ctx.invoked_parents().join(" ");
    ctx.send(format!("{} | {parents} | {value}", ctx.command().unwrap().qualified_name())).await?;
}

#[bot::group(parent = settings)]
async fn roles(ctx: Context) {
    let sub = ctx.invoked_subcommand().map(|command| command.name());
    ctx.send(format!("roles, then {sub:?}, passed {:?}", ctx.subcommand_passed())).await?;
}

#[bot::command(parent = roles)]
async fn clear(ctx: Context) {
    ctx.send("cleared").await?;
}

#[tokio::test]
async fn groups_call_their_subcommands() {
    let mut world = World::bot_world().await;
    assert_eq!(world.say("!settings").await, "which setting?");
    assert_eq!(world.say("!settings nonsense").await, "which setting?");
    assert_eq!(world.say("!config PFX ?").await, "settings prefix | config | ?");
    assert_eq!(
        world.say("!settings roles clear").await,
        "roles, then Some(\"clear\"), passed Some(\"clear\")"
    );
    assert_eq!(world.mock.expect("POST", SENT).await.json()["content"], "cleared");
    assert_eq!(world.say("!settings roles x").await, "roles, then None, passed Some(\"x\")");

    let command = world.bot.get_command("settings roles clear").expect("no command");
    assert_eq!(command.full_parent_name(), "settings roles");
    assert_eq!(command.root_parent().unwrap().name(), "settings");
    assert_eq!(command.parents().iter().map(|group| group.name()).collect::<Vec<_>>(), ["roles", "settings"]);
    let group: Group = world.bot.get_command("settings").unwrap().as_group().unwrap();
    assert!(group.invoke_without_command());
    let mut all: Vec<_> = group.walk_commands().iter().map(Command::qualified_name).collect();
    all.sort();
    assert_eq!(all, ["settings prefix", "settings roles", "settings roles clear"]);
    let removed = group.remove_command("prefix").expect("not removed");
    assert_eq!(removed.name(), "prefix");
    assert!(group.get_command("pfx").is_none());
}

// Errors, hooks and checks

async fn is_alice(ctx: Context) -> bool {
    ctx.author.name == "alice"
}

static HOOKS: Mutex<Vec<String>> = Mutex::new(Vec::new());

async fn note_before(ctx: Context) {
    HOOKS.lock().unwrap().push(format!("before {}", ctx.command().unwrap()));
}

#[bot::command]
#[commands::check(is_alice)]
#[commands::before_invoke(note_before)]
async fn hooked(ctx: Context, #[default("nothing")] what: String) {
    HOOKS.lock().unwrap().push(what.clone());
    if what == "fail" {
        return Err(discord::Error::msg("broken"));
    }
    ctx.send(what).await?;
}

#[bot::after_invoke(hooked)]
async fn note_after(ctx: Context) {
    HOOKS.lock().unwrap().push(format!("after, failed {}", ctx.command_failed()));
}

#[tokio::test]
async fn hooks_run_around_a_command() {
    let mut world = World::bot_world().await;
    assert_eq!(world.say("!hooked").await, "nothing");
    let error = world.fail("!hooked fail").await;
    let CommandError::CommandInvokeError { original } = &error else { panic!("{error:?}") };
    assert_eq!(original.to_string(), "broken");
    assert_eq!(error.to_string(), "Command raised an exception: broken");
    let expected =
        ["before hooked", "nothing", "after, failed false", "before hooked", "fail", "after, failed true"];
    assert_eq!(*HOOKS.lock().unwrap(), expected);
}

#[bot::command]
#[commands::is_owner]
async fn secret(ctx: Context) {
    ctx.send("the secret").await?;
}

#[bot::command]
#[commands::has_permissions(manage_messages)]
#[commands::guild_only]
async fn purge(ctx: Context) {
    ctx.send("purged").await?;
}

#[bot::command]
#[commands::has_any_role("Nobody", 1)]
async fn special(ctx: Context) {
    ctx.send("special").await?;
}

#[bot::command]
#[commands::dm_only]
async fn private(ctx: Context) {
    ctx.send("psst").await?;
}

#[bot::command]
#[commands::check_any(commands::is_owner(), commands::guild_only())]
async fn either(ctx: Context) {
    ctx.send("either").await?;
}

#[bot::command(enabled = false)]
async fn disabled(ctx: Context) {
    ctx.send("never").await?;
}

#[tokio::test]
async fn checks_decide_who_may_run_a_command() {
    let bot = commands::Bot::new("!", Intents::all()).owner_ids([1]);
    let mut world = common::connect(Mock::start().await, bot, vec![data::guild()]).await;
    world.bot.wait_until_ready().await;
    let error = world.fail("!secret").await;
    assert_eq!(error.to_string(), "You do not own this bot.");
    assert!(matches!(error, CommandError::CheckFailure(_)));
    // Alice owns the guild, so she has every permission.
    assert_eq!(world.say("!purge").await, "purged");
    let error = world.fail("!special").await;
    assert_eq!(error.to_string(), "You are missing at least one of the required roles: 'Nobody' or '1'");
    assert_eq!(
        world.fail("!private").await.to_string(),
        "This command can only be used in private messages."
    );
    assert_eq!(world.say("!either").await, "either");
    assert_eq!(world.fail("!disabled").await.to_string(), "disabled command is disabled");
    assert_eq!(world.fail("!absent").await.to_string(), "Command \"absent\" is not found");
}

// Cooldowns

#[bot::command]
#[commands::cooldown(1, 60.0, BucketType::User)]
async fn slow(ctx: Context) {
    ctx.send("done").await?;
}

#[tokio::test]
async fn cooldowns_limit_how_often_a_command_runs() {
    let mut world = World::bot_world().await;
    let command = world.bot.get_command("slow").unwrap();
    assert_eq!(world.say("!slow").await, "done");
    let (ctx, error) = world.event::<events::CommandError>("MESSAGE_CREATE", text("!slow")).await;
    let CommandError::CommandOnCooldown { cooldown, retry_after, .. } = &error else { panic!("{error:?}") };
    assert_eq!((cooldown.rate, cooldown.per), (1, 60.0));
    assert_eq!(error.to_string(), format!("You are on cooldown. Try again in {retry_after:.2}s"));
    assert!(command.is_on_cooldown(&ctx));
    assert!(command.get_cooldown_retry_after(&ctx) > 0.0);
    command.reset_cooldown(&ctx);
    assert!(!command.is_on_cooldown(&ctx));
    assert_eq!(world.say("!slow").await, "done");
}

#[test]
fn a_cooldown_counts_uses_in_a_window() {
    let mut cooldown = Cooldown::new(2, 10.0);
    assert_eq!(cooldown.update_rate_limit(100.0, 1), None);
    assert_eq!(cooldown.get_tokens(100.0), 1);
    assert_eq!(cooldown.update_rate_limit(101.0, 1), None);
    assert_eq!(cooldown.update_rate_limit(104.0, 1), Some(6.0));
    assert_eq!(cooldown.get_retry_after(104.0), 6.0);
    assert_eq!(cooldown.update_rate_limit(111.0, 1), None);
    cooldown.reset();
    assert_eq!(cooldown.get_tokens(111.0), 2);
    assert!(CooldownMapping::from_cooldown(1, 5.0, BucketType::Guild).cooldown().is_some());
    assert!(MaxConcurrency::new(0, BucketType::Guild, false).is_err());
}

static RUNNING: AtomicUsize = AtomicUsize::new(0);

#[bot::command]
#[commands::max_concurrency(1, BucketType::Channel)]
async fn busy(ctx: Context) {
    RUNNING.fetch_add(1, Ordering::SeqCst);
    ctx.send("started").await?;
    let _ = ctx.bot.wait_for::<events::Message>().check(|message| message.content == "stop").await?;
    ctx.send("finished").await?;
}

#[tokio::test]
async fn max_concurrency_refuses_a_second_use() {
    let mut world = World::bot_world().await;
    assert_eq!(world.say("!busy").await, "started");
    let error = world.fail("!busy").await;
    assert_eq!(
        error.to_string(),
        "Too many people are using this command. It can only be used 1 time per channel concurrently."
    );
    assert_eq!(world.say("stop").await, "finished");
    assert_eq!(world.say("!busy").await, "started");
    assert_eq!(RUNNING.load(Ordering::SeqCst), 2);
}

// Cogs

/// Plays songs.
struct Music {
    queue: Mutex<Vec<String>>,
    log: Arc<Mutex<Vec<String>>>,
}

/// Plays songs.
#[commands::cog]
impl Music {
    fn new(log: Arc<Mutex<Vec<String>>>) -> Self {
        Self { queue: Mutex::default(), log }
    }
    fn note(&self, text: impl Into<String>) {
        self.log.lock().unwrap().push(text.into());
    }

    /// Queues a song.
    #[commands::command(aliases = ["p"])]
    #[commands::guild_only]
    #[commands::cooldown(5, 5.0, BucketType::User)]
    async fn play(&self, ctx: Context, #[rest] query: String) {
        self.queue.lock().unwrap().push(query);
        let count = self.queue.lock().unwrap().len();
        ctx.send(format!("{count} queued by {}", ctx.cog().unwrap().qualified_name())).await?;
    }

    #[commands::group]
    async fn queue(&self, _ctx: Context) {}

    #[commands::command(parent = queue)]
    async fn drop(&self, _ctx: Context, position: usize) -> discord::Result<()> {
        let mut queue = self.queue.lock().unwrap();
        if position >= queue.len() {
            return Err(discord::Error::msg("no such song"));
        }
        queue.remove(position);
        Ok(())
    }

    #[commands::error(drop)]
    async fn drop_error(&self, ctx: Context, error: CommandError) {
        ctx.send(format!("drop: {error}")).await?;
    }

    #[commands::before_invoke(play)]
    async fn before_play(&self, _ctx: Context) {
        self.note("before play");
    }

    #[commands::listener]
    async fn on_member_join(&self, member: Member) {
        self.note(format!("{} joined", member.name));
    }

    #[commands::listener("on_message")]
    async fn read(&self, message: Message) {
        if message.content == "hello" {
            self.note("hello");
        }
    }

    async fn cog_load(&self, bot: Bot) {
        assert!(bot.get_cog("Music").is_none());
        self.note("load");
    }
    async fn cog_unload(&self) {
        self.note("unload");
    }
    async fn cog_check(&self, ctx: Context) -> bool {
        ctx.author.name == "alice"
    }
    async fn cog_command_error(&self, ctx: Context, error: CommandError) {
        self.note(format!("{}: {error}", ctx.command().unwrap()));
    }
    async fn cog_after_invoke(&self) {
        self.note("after");
    }
}

#[tokio::test]
async fn cogs_group_commands_and_listeners() {
    let mut world = World::bot_world().await;
    let log = Arc::new(Mutex::new(Vec::new()));
    world.bot.add_cog(Music::new(log.clone())).await.unwrap();
    let again = world.bot.add_cog(Music::new(log.clone())).await.unwrap_err();
    assert_eq!(again.to_string(), "Cog named 'Music' already loaded");

    let cog: AnyCog = world.bot.get_cog("Music").expect("no cog");
    assert_eq!(cog.description(), "Plays songs.");
    let names = |commands: Vec<Command>| {
        let mut names: Vec<_> = commands.iter().map(Command::qualified_name).collect();
        names.sort();
        names
    };
    assert_eq!(names(cog.get_commands()), ["play", "queue"]);
    assert_eq!(names(cog.walk_commands()), ["play", "queue", "queue drop"]);
    assert_eq!(cog.get_listeners().len(), 2);
    assert!(cog.has_error_handler());
    assert_eq!(world.bot.get_command("p").unwrap().cog_name().as_deref(), Some("Music"));
    assert_eq!(world.bot.get_command("play").unwrap().short_doc(), "Queues a song.");

    assert_eq!(world.say("!p never gonna give").await, "1 queued by Music");
    assert_eq!(cog.downcast::<Music>().unwrap().queue.lock().unwrap()[0], "never gonna give");
    let answer = world.say("!queue drop 4").await;
    assert_eq!(answer, "drop: Command raised an exception: no such song");
    let mut joined = data::member(2001, "bob", &[]);
    joined["guild_id"] = json!(data::GUILD_ID.to_string());
    world.event::<events::MemberJoin>("GUILD_MEMBER_ADD", joined).await;
    world.event::<events::Message>("MESSAGE_CREATE", text("hello")).await;
    tokio::time::sleep(Duration::from_millis(100)).await;

    let removed = world.bot.remove_cog("Music").await.expect("nothing removed");
    assert_eq!(removed.qualified_name(), "Music");
    assert!(world.bot.get_command("play").is_none());
    assert!(world.bot.cogs().is_empty());
    let log = log.lock().unwrap().clone();
    let expected = ["load", "before play", "after", "after"];
    assert_eq!(log[..4], expected, "{log:?}");
    for entry in ["queue drop: Command raised an exception: no such song", "bob joined", "hello"] {
        assert!(log.iter().any(|line| line == entry), "{entry} is not in {log:?}");
    }
    assert_eq!(log.last().unwrap(), "unload");
}

struct Picky;

#[commands::cog(name = "Very Picky", description = "Says no.", command_attrs(hidden))]
impl Picky {
    #[commands::command]
    async fn nothing(&self, _ctx: Context) {}
    async fn cog_check(&self) -> discord::Result<bool> {
        Ok(false)
    }
}

#[tokio::test]
async fn a_cog_can_refuse_its_commands() {
    let mut world = World::bot_world().await;
    world.bot.add_cog(Picky).await.unwrap();
    let cog = world.bot.get_cog("Very Picky").unwrap();
    assert_eq!(cog.description(), "Says no.");
    assert!(world.bot.get_command("nothing").unwrap().hidden());
    let error = world.fail("!nothing").await;
    assert_eq!(error.to_string(), "The check functions for command nothing failed.");
}

// Extensions

mod greetings {
    use super::*;

    #[commands::command]
    async fn greet(ctx: Context) {
        ctx.send("hi").await?;
    }

    struct Greeter;
    #[commands::cog]
    impl Greeter {
        #[commands::command]
        async fn wave(&self, ctx: Context) {
            ctx.send("o/").await?;
        }
    }

    #[commands::setup]
    async fn setup(bot: Bot) {
        bot.add_command(greet)?;
        bot.add_cog(Greeter).await?;
    }
}

mod broken {
    use super::*;

    #[commands::setup]
    async fn setup(_bot: Bot) {
        return Err(discord::Error::msg("no database"));
    }
}

#[tokio::test]
async fn extensions_are_loaded_and_unloaded() {
    let mut world = World::bot_world().await;
    let bot = world.bot.clone();
    bot.load_extension("greetings").await.unwrap();
    assert_eq!(world.say("!greet").await, "hi");
    assert_eq!(world.say("!wave").await, "o/");
    assert_eq!(bot.extensions(), ["greetings"]);
    let error = bot.load_extension("greetings").await.unwrap_err();
    assert!(matches!(error.downcast_ref(), Some(ExtensionError::ExtensionAlreadyLoaded { .. })), "{error}");
    bot.reload_extension("greetings").await.unwrap();
    assert_eq!(world.say("!wave").await, "o/");
    bot.unload_extension("greetings").await.unwrap();
    assert!(bot.get_cog("Greeter").is_none());
    assert!(bot.get_command("wave").is_none());

    let error = bot.unload_extension("greetings").await.unwrap_err();
    assert_eq!(error.to_string(), "Extension 'greetings' has not been loaded.");
    let error = bot.load_extension("nowhere").await.unwrap_err();
    assert_eq!(error.to_string(), "Extension 'nowhere' could not be loaded or found.");
    let error = bot.load_extension("broken").await.unwrap_err();
    assert_eq!(error.to_string(), "Extension 'broken' raised an error: no database");
}

// Registration, context and the bot

#[commands::command(name = "twin")]
async fn first_twin(_ctx: Context) {}
#[commands::command(aliases = ["twin"])]
async fn second_twin(_ctx: Context) {}

#[bot::command]
async fn again(ctx: Context, #[default(false)] done: bool) {
    let _ = done;
    ctx.send(format!("{}{}", ctx.clean_prefix(), ctx.invoked_with().unwrap())).await?;
}

#[bot::command]
async fn echo_twice(ctx: Context) {
    let hooked = ctx.bot.get_command("again").unwrap();
    ctx.invoke(&hooked, (true,)).await?;
    ctx.invoke(&hooked, ()).await?;
}

#[tokio::test]
async fn names_are_unique_and_prefixes_can_be_mentions() {
    let mut world = World::bot_world().await;
    let bot = world.bot.clone();
    bot.add_command(first_twin).unwrap();
    let error = bot.add_command(second_twin).unwrap_err();
    assert_eq!(error.to_string(), "The alias twin is already an existing command or alias.");
    assert!(error.downcast_ref::<CommandRegistrationError>().unwrap().alias_conflict);
    assert!(bot.get_command("second_twin").is_none());

    assert_eq!(world.say("!echo_twice").await, "!echo_twice");
    assert_eq!(world.mock.expect("POST", SENT).await.json()["content"], "!echo_twice");
    bot.set_command_prefix(commands::when_mentioned_or(["?"]));
    assert_eq!(world.say(&format!("<@{}> again", data::BOT_ID)).await, "@mockbot again");
    assert_eq!(world.say("?again").await, "?again");
    assert!(!bot.is_owner(&bot.user()).await.unwrap() || bot.get_owner_id().is_some());
}

/// This is the short description that will appear.
///
/// This extended description will also appear in the command description.
///
/// Parameters
/// ----------
/// ctx: commands.Context
///     The interaction object.
/// arg: str
///     Docstring description of arg.
///     This is the second line of the arg docstring.
/// arg2: int
///     Docstring description of arg2.
///
/// Returns
/// -------
/// NoneType
///     This function does not return anything.
#[commands::command]
async fn numpy(_ctx: Context, arg: String, #[describe("From the attribute.")] arg2: i64) {
    let _ = (arg, arg2);
}

/// Not read.
///
/// Parameters
/// ----------
/// arg
///     Not read either.
#[commands::command(help = "This is the short description that will appear.")]
async fn explicit(_ctx: Context, arg: String) {
    let _ = arg;
}

struct Documented;

#[commands::cog]
impl Documented {
    /// Test command
    ///
    /// Parameters
    /// ----------
    /// arg: str
    ///     Description of arg.
    ///     This is the second line of the arg description.
    #[commands::command]
    async fn test(&self, _ctx: Context, arg: String) {
        let _ = arg;
    }
}

#[tokio::test]
async fn doc_comments_describe_the_parameters_of_commands() {
    let bot = Bot::new("!", Intents::default());
    bot.add_command(numpy).unwrap();
    bot.add_command(explicit).unwrap();
    bot.add_cog(Documented).await.unwrap();
    let described = |name: &str| {
        let command = bot.get_command(name).unwrap();
        let params = command.clean_params().iter().map(|p| p.get_description().map(str::to_owned));
        (command.help().unwrap(), params.collect::<Vec<_>>())
    };
    let (help, params) = described("numpy");
    assert_eq!(
        help,
        "This is the short description that will appear.\n\
         This extended description will also appear in the command description."
    );
    assert_eq!(
        params,
        [
            Some("Docstring description of arg. This is the second line of the arg docstring.".into()),
            Some("From the attribute.".into())
        ]
    );
    assert_eq!(described("explicit"), ("This is the short description that will appear.".into(), vec![None]));
    let from_doc = "Description of arg. This is the second line of the arg description.";
    assert_eq!(described("test"), ("Test command".into(), vec![Some(from_doc.into())]));
}
