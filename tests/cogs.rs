//! Every hook of a cog, the members of the context, and what can be changed on a running bot.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{World, connect, world};
use discord::MemberOrUser;
use discord::app_commands::AppCommandError;
use discord::prelude::*;
use discord_mock::{Mock, data};
use serde_json::{Value, json};

const SENT: &str = "/channels/{id}/messages";

type Log = Arc<Mutex<Vec<String>>>;

fn text(content: &str) -> Value {
    let mut message = data::message(1, content);
    message["guild_id"] = json!(data::GUILD_ID.to_string());
    message
}

fn slash(id: u64, name: &str, options: Value) -> Value {
    data::interaction(id, 2, json!({ "id": "77", "name": name, "type": 1, "options": options }))
}

fn taken(log: &Log) -> Vec<String> {
    std::mem::take(&mut *log.lock().unwrap())
}

impl World {
    async fn say(&mut self, content: &str) -> String {
        self.gateway.event("MESSAGE_CREATE", text(content)).await;
        self.answer().await
    }
    async fn answer(&self) -> String {
        self.mock.expect("POST", SENT).await.json()["content"].as_str().unwrap().to_owned()
    }
    async fn context(&mut self, content: &str) -> Context {
        let message = self.event::<events::Message>("MESSAGE_CREATE", text(content)).await;
        self.bot.get_context(&message).await.unwrap()
    }
}

#[tokio::test]
async fn a_cog_has_hooks_for_everything() {
    use discord::ext::commands::Cog;

    struct Watcher(Log);

    #[commands::cog]
    impl Watcher {
        fn note(&self, text: impl Into<String>) {
            self.0.lock().unwrap().push(text.into());
        }

        #[commands::command]
        async fn look(&self, ctx: Context, fail: Option<bool>) -> discord::Result<()> {
            if fail == Some(true) {
                return Err(discord::Error::msg("blind"));
            }
            ctx.send("I see").await?;
            Ok(())
        }

        #[app_commands::command]
        async fn peek(&self, interaction: Interaction, fail: bool) -> discord::Result<()> {
            if fail {
                return Err(discord::Error::msg("dark"));
            }
            interaction.response.send_message("a mouse").await?;
            Ok(())
        }

        #[commands::listener]
        async fn on_typing(&self) {
            self.note("typing");
        }

        async fn cog_load(&self, _bot: Bot) {
            self.note("load");
        }
        async fn cog_unload(&self, _bot: Bot) {
            self.note("unload");
        }
        async fn bot_check_once(&self, ctx: Context) -> bool {
            self.note(format!("once {}", ctx.command().unwrap()));
            true
        }
        async fn bot_check(&self, _ctx: Context) -> bool {
            self.note("bot");
            true
        }
        async fn cog_check(&self, _ctx: Context) -> bool {
            self.note("cog");
            true
        }
        async fn cog_before_invoke(&self, _ctx: Context) {
            self.note("before");
        }
        async fn cog_after_invoke(&self, _ctx: Context) {
            self.note("after");
        }
        async fn cog_command_error(&self, ctx: Context, error: CommandError) {
            ctx.send(error.to_string()).await?;
        }
        async fn interaction_check(&self, interaction: Interaction) -> bool {
            self.note(format!("interaction {}", interaction.user));
            interaction.id != 13
        }
        async fn cog_app_command_error(&self, interaction: Interaction, error: AppCommandError) {
            interaction.response.send_message(error.to_string()).await?;
        }
    }

    let log = Log::default();
    let mut world = world(vec![data::guild()]).await;
    let watcher = Watcher(log.clone());
    assert!(watcher.has_error_handler() && watcher.has_app_command_error_handler());
    world.bot.add_cog(watcher).await.unwrap();
    assert_eq!(taken(&log), ["load"]);

    assert_eq!(world.say("!look").await, "I see");
    // The last hook runs after the answer was sent.
    let done = world.bot.wait_for::<events::CommandCompletion>().timeout(Duration::from_millis(200));
    let _ = done.await;
    assert_eq!(taken(&log), ["once look", "bot", "cog", "before", "after"]);
    assert_eq!(world.say("!look true").await, "Command raised an exception: blind");

    let fail = |value: bool| json!([{ "name": "fail", "type": 5, "value": value }]);
    taken(&log);
    world.gateway.event("INTERACTION_CREATE", slash(11, "peek", fail(false))).await;
    assert_eq!(world.response(11).await["data"]["content"], "a mouse");
    assert_eq!(taken(&log), ["interaction alice"]);
    world.gateway.event("INTERACTION_CREATE", slash(12, "peek", fail(true))).await;
    assert_eq!(world.response(12).await["data"]["content"], "Command 'peek' raised an exception: dark");
    world.gateway.event("INTERACTION_CREATE", slash(13, "peek", fail(false))).await;
    let refused = world.response(13).await;
    assert_eq!(refused["data"]["content"], "The check functions for command 'peek' failed.");

    taken(&log);
    let typing = json!({
        "channel_id": data::CHANNEL_ID.to_string(), "guild_id": data::GUILD_ID.to_string(),
        "user_id": data::USER_ID.to_string(), "timestamp": 1_700_000_000,
        "member": data::member(data::USER_ID, "alice", &[]),
    });
    world.event::<events::Typing>("TYPING_START", typing).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    world.bot.remove_cog("Watcher").await.unwrap();
    assert_eq!(taken(&log), ["typing", "unload"]);
}

static ONCE: Mutex<Vec<String>> = Mutex::new(Vec::new());

#[tokio::test]
async fn attributes_of_a_bot_work_inside_a_function() {
    #[bot::check_once]
    async fn remember(ctx: Context) -> bool {
        if let Some(command) = ctx.command().filter(|command| command.qualified_name().starts_with("tag")) {
            ONCE.lock().unwrap().push(command.qualified_name());
        }
        true
    }

    #[bot::listen("on_message")]
    async fn overheard(message: Message) {
        if message.content == "psst" {
            message.channel.send("I heard that").await?;
        }
    }

    #[bot::hybrid_group(fallback = "all")]
    async fn tag(ctx: Context) {
        ctx.send("all tags").await?;
    }

    #[bot::hybrid_command(parent = tag)]
    async fn get(ctx: Context, name: String) {
        ctx.send(format!("tag {name}")).await?;
    }

    #[commands::group_cog(name = "zoo", group_description = "Animals")]
    impl Zoo {
        #[app_commands::command]
        async fn feed(&self, interaction: Interaction) {
            interaction.response.send_message("munch").await?;
        }
    }
    struct Zoo;

    let mut world = world(vec![data::guild()]).await;
    assert_eq!(world.say("psst").await, "I heard that");
    assert_eq!(world.say("!tag").await, "all tags");
    assert_eq!(world.say("!tag get cats").await, "tag cats");
    // The check runs once for the whole line, for the command that was typed first.
    assert_eq!(*ONCE.lock().unwrap(), ["tag", "tag"]);

    world.bot.add_cog(Zoo).await.unwrap();
    let feed = json!([{ "name": "feed", "type": 1, "options": [] }]);
    world.gateway.event("INTERACTION_CREATE", slash(21, "zoo", feed)).await;
    assert_eq!(world.response(21).await["data"]["content"], "munch");

    let command = world.bot.get_command("tag").unwrap();
    let group = command.as_group().unwrap();
    assert_eq!(group.remove_command("get").unwrap().name(), "get");
    assert_eq!(world.say("!tag get cats").await, "all tags");
}

#[tokio::test]
async fn a_context_knows_where_it_is() {
    #[commands::command]
    async fn count(ctx: Context, first: i64, second: i64) {
        ctx.send((first + second).to_string()).await?;
    }
    #[bot::error(count)]
    async fn wrong(ctx: Context, _error: CommandError) {
        let parameter = ctx.current_parameter().unwrap();
        let argument = ctx.current_argument();
        ctx.send(format!("{}: {argument:?}", parameter.name())).await?;
    }

    let mut world = world(vec![data::guild()]).await;
    world.bot.add_command(count).unwrap();
    assert_eq!(world.say("!count 1 2").await, "3");
    assert_eq!(world.say("!count 1 x").await, r#"second: Some("x")"#);

    let ctx = world.context("!count").await;
    assert_eq!(world.answer().await, "first: None");
    assert!(matches!(ctx.me(), Some(MemberOrUser::Member(me)) if me.id() == data::BOT_ID));
    assert!(ctx.bot_permissions().administrator && ctx.permissions().value() != 0);
    assert_eq!(ctx.clean_prefix(), "!");
    assert_eq!(ctx.filesize_limit(), world.guild().filesize_limit());
    ctx.send_help("count").await.unwrap();
    assert!(world.answer().await.starts_with("```\n!count\n\nArguments:\n  first "));

    world.mock.on("POST", "/channels/{id}/typing", |_| discord_mock::Reply::empty());
    ctx.typing().await.unwrap();
    assert_eq!(world.mock.requests_to("POST", "/channels/{id}/typing").len(), 1);
    ctx.defer().await.unwrap();

    // Without an interaction there is nothing to defer; with one, Discord is told.
    let id = discord::utils::time_snowflake(discord::utils::utcnow(), true);
    world.bot.tree().add_command(peek).await.unwrap();
    let interaction =
        world.event::<events::Interaction>("INTERACTION_CREATE", slash(id, "peek", json!([]))).await;
    let ctx = Context::from_interaction(&interaction).await.unwrap();
    ctx.defer().ephemeral(true).await.unwrap();
    let deferred = world.response(id).await;
    assert_eq!((&deferred["type"], &deferred["data"]["flags"]), (&json!(5), &json!(64)));
}

#[app_commands::command]
async fn peek(_interaction: Interaction) {}

#[tokio::test]
async fn a_bot_strips_spaces_and_answers_to_its_name() {
    #[commands::command]
    async fn ping(ctx: Context) {
        ctx.send(format!("pong {}", ctx.clean_prefix())).await?;
    }

    let bot = Bot::new(commands::when_mentioned, Intents::all()).strip_after_prefix(true);
    bot.add_command(ping).unwrap();
    let mut world = connect(Mock::start().await, bot, vec![data::guild()]).await;
    world.bot.wait_until_ready().await;
    assert_eq!(world.say("<@1000>    ping").await, "pong @mockbot ");
    let message = world.event::<events::Message>("MESSAGE_CREATE", text("hi")).await;
    assert_eq!(commands::when_mentioned(world.bot.clone(), message), ["<@1000> ", "<@!1000> "]);

    let log = Log::default();
    let heard = log.clone();
    let id = world.bot.add_listener(
        move |_bot, message: Message| {
            heard.lock().unwrap().push(message.content.clone());
            async { Ok::<_, discord::Error>(()) }
        },
        events::Message,
    );
    let ctx = world.context("one").await;
    world.bot.dispatch::<events::Message>(ctx.message.clone());
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(taken(&log), ["one", "one"]);
    world.bot.remove_listener(id);
    world.context("two").await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(taken(&log).is_empty());
}

#[tokio::test]
async fn an_auto_sharded_bot_is_a_bot() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use discord::ext::commands::AutoShardedBot;
    use discord_mock::Reply;

    const WAIT: Duration = Duration::from_secs(20);

    #[commands::command]
    async fn ping(ctx: Context) {
        ctx.send("pong").await?;
    }

    struct Tools;
    #[commands::cog]
    impl Tools {
        #[commands::command]
        async fn saw(&self, ctx: Context) {
            ctx.send("zzz").await?;
        }
    }

    mod extra {
        use discord::prelude::*;
        #[commands::setup]
        async fn setup(_bot: Bot) {}
    }

    let mock = Mock::start().await;
    mock.on("POST", "/channels/{id}/messages", |request| {
        Reply::json(data::sent_message(9000, "4000", &request.json()))
    });
    let url = mock.gateway_url();
    mock.on("GET", "/gateway/bot", move |_| {
        let limit = json!({ "total": 1000, "remaining": 998, "reset_after": 5, "max_concurrency": 1 });
        Reply::json(json!({ "url": url, "shards": 1, "session_start_limit": limit }))
    });
    let bot = AutoShardedBot::new("!", Intents::all())
        .api_base(mock.api_base())
        .help_command(commands::MinimalHelpCommand::new());
    let runner = bot.clone();
    tokio::spawn(async move { runner.start("token").await });
    let mut gateway = mock.session(vec![data::guild()]).await;
    assert_eq!(gateway.identify["shard"], json!([0, 1]));
    bot.add_command(ping).unwrap();
    bot.add_cog(Tools).await.unwrap();
    let hooks = Arc::new(AtomicUsize::new(0));
    let count = |step: usize| {
        let hooks = hooks.clone();
        move |_ctx: Context| {
            hooks.fetch_add(step, Ordering::SeqCst);
            async { Ok::<_, discord::Error>(()) }
        }
    };
    bot.before_invoke(count(1));
    bot.after_invoke(count(10));

    let waiting = bot.wait_for::<events::Message>().timeout(WAIT).into_future();
    gateway.event("MESSAGE_CREATE", data::message(1, "!ping")).await;
    let message = waiting.await.unwrap();
    assert_eq!(mock.expect("POST", "/channels/{id}/messages").await.json()["content"], "pong");
    assert_eq!(bot.get_prefix(&message).await.unwrap(), ["!"]);
    bot.process_commands(&message).await.unwrap();
    let ctx = bot.get_context(&message).await.unwrap();
    bot.invoke(&ctx).await.unwrap();
    assert_eq!(mock.requests_to("POST", "/channels/{id}/messages").len(), 3);
    assert_eq!(hooks.load(Ordering::SeqCst), 33);

    let no = commands::checks::check(|_ctx: Context| async { false });
    bot.add_check(no.clone(), false);
    assert!(!bot.can_run(&ctx, false).await.unwrap());
    bot.remove_check(&no, false);
    assert!(bot.can_run(&ctx, false).await.unwrap());

    let heard = Arc::new(AtomicUsize::new(0));
    let counter = heard.clone();
    let listener = bot.add_listener(
        move |_bot, _message| {
            counter.fetch_add(1, Ordering::SeqCst);
            async { Ok::<_, discord::Error>(()) }
        },
        events::Message,
    );
    bot.dispatch::<events::Message>(message.clone());
    tokio::time::sleep(Duration::from_millis(100)).await;
    bot.remove_listener(listener);
    bot.dispatch::<events::Message>(message);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(heard.load(Ordering::SeqCst), 1);

    bot.load_extension("extra").await.unwrap();
    assert_eq!(bot.extensions(), ["extra"]);
    bot.reload_extension("extra").await.unwrap();
    bot.unload_extension("extra").await.unwrap();
    assert!(bot.extensions().is_empty());

    assert!(bot.get_cog("Tools").is_some() && bot.cogs().len() == 1);
    assert_eq!(bot.remove_cog("Tools").await.unwrap().qualified_name(), "Tools");
    assert_eq!(bot.remove_command("ping").unwrap().name(), "ping");
    assert!(bot.tree().get_command("tag").await.unwrap().is_some(), "the hybrid group of this file");
    assert!(bot.get_help_command().is_some());
    mock.on("GET", "/oauth2/applications/@me", |_| Reply::json(data::application()));
    assert!(!bot.is_owner(data::BOT_ID).await.unwrap());
}
