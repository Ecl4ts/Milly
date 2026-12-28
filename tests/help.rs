//! The help commands, compared with what discord.py 2.7.1 sends for the same bot.

mod common;

use std::sync::{Arc, Mutex};

use common::{World, connect};
use discord::ext::commands::{
    BaseHelpCommand, BotMapping, Command, DefaultHelpCommand, HelpCommand, IntoHelpCommand,
    MinimalHelpCommand, Paginator,
};
use discord::prelude::*;
use discord_mock::{Mock, data};
use serde_json::Value;

const SENT: &str = "/channels/{id}/messages";

struct Zoo;

/// Animals and their food.
#[commands::cog]
impl Zoo {
    /// Feeds an animal.
    ///
    /// Do not feed the staff.
    #[commands::command(aliases = ["nourish"])]
    async fn feed(
        &self,
        _ctx: Context,
        #[describe("Who is hungry")] animal: String,
        #[default(1)]
        #[describe("How much")]
        amount: i64,
    ) {
        let _ = (animal, amount);
    }

    /// Nobody sees this.
    #[commands::command(hidden)]
    async fn secret(&self, _ctx: Context) {}
}

/// Works with trees.
#[bot::group(aliases = ["t"])]
async fn tree(_ctx: Context) {}

/// Plants a tree with a rather long description that does not fit on a single line of the page at all.
#[bot::command(parent = tree)]
async fn plant(_ctx: Context, #[rest] kind: String) {
    let _ = kind;
}

/// Cuts a tree.
#[bot::command(parent = tree)]
async fn cut(_ctx: Context) {}

#[bot::command]
async fn bare(ctx: Context, topic: Option<String>) {
    match topic {
        Some(topic) => ctx.send_help(topic).await?,
        None => ctx.send_help(()).await?,
    }
}

/// Not for you.
#[bot::command]
#[commands::check(never)]
async fn forbidden(_ctx: Context) {}

fn never(_ctx: Context) -> bool {
    false
}

async fn world(help_command: impl IntoHelpCommand) -> World {
    let bot = Bot::new("!", Intents::all()).description("A bot for tests.").help_command(help_command);
    bot.add_cog(Zoo).await.unwrap();
    connect(Mock::start().await, bot, vec![data::guild()]).await
}

impl World {
    async fn ask(&mut self, content: &str) -> String {
        self.gateway.event("MESSAGE_CREATE", data::message(1, content)).await;
        self.answer().await
    }
    async fn answer(&mut self) -> String {
        self.mock.expect("POST", SENT).await.json()["content"].as_str().unwrap().to_owned()
    }
}

async fn compare(name: &str, help_command: impl IntoHelpCommand) {
    let mut world = world(help_command).await;
    let expected: Value = serde_json::from_str(include_str!("data/help.json")).unwrap();
    for case in expected[name].as_array().unwrap() {
        assert_eq!(case.as_array().unwrap().len(), 2, "one answer to {}", case[0]);
        assert_eq!(world.ask(case[0].as_str().unwrap()).await, case[1].as_str().unwrap(), "{}", case[0]);
    }
}

#[tokio::test]
async fn the_default_help_command_writes_what_discord_py_writes() {
    compare("DefaultHelpCommand", DefaultHelpCommand::new()).await;
}

#[tokio::test]
async fn the_minimal_help_command_writes_what_discord_py_writes() {
    compare("MinimalHelpCommand", MinimalHelpCommand::new()).await;
}

#[tokio::test]
async fn send_help_shows_help_from_another_command() {
    let mut world = world(MinimalHelpCommand::new()).await;
    assert!(world.ask("!bare").await.contains("__**Zoo**__"));
    assert!(world.ask("!bare Zoo").await.contains("**Zoo Commands**"));
    assert!(world.ask("!bare tree").await.contains("Works with trees."));
    world.bot.set_help_command(None).unwrap();
    assert!(world.bot.get_help_command().is_none());
    assert!(world.bot.get_command("help").is_none());
}

/// Lists only the names, answers in private, and keeps the errors it sees.
#[derive(Clone, Default)]
struct Names {
    base: BaseHelpCommand,
    errors: Arc<Mutex<Vec<String>>>,
}

impl HelpCommand for Names {
    type Parent = BaseHelpCommand;
    fn parent(&mut self) -> &mut BaseHelpCommand {
        &mut self.base
    }
    async fn send_bot_help(&mut self, mapping: BotMapping) -> discord::Result<()> {
        let mut names = Vec::new();
        for (_, commands) in mapping {
            names.extend(self.filter_commands(commands, true).await?.iter().map(|command| command.name()));
        }
        self.get_destination().send(names.join(",")).await?;
        Ok(())
    }
    async fn send_command_help(&mut self, command: Command) -> discord::Result<()> {
        Err(discord::Error::msg(format!("no help for {}", self.get_command_signature(&command))))
    }
    async fn command_not_found(&mut self, string: String) -> discord::Result<String> {
        let text = BaseHelpCommand::command_not_found(self, string).await?;
        Ok(format!("{text} Sorry."))
    }
    async fn on_help_command_error(&mut self, _ctx: Context, error: CommandError) -> discord::Result<()> {
        self.errors.lock().unwrap().push(error.to_string());
        Ok(())
    }
}

#[tokio::test]
async fn a_custom_help_command_changes_what_it_defines() {
    let help_command = Names::default();
    let errors = help_command.errors.clone();
    let mut world = world(help_command).await;
    assert_eq!(world.ask("!help").await, "feed,bare,help,tree");
    assert_eq!(world.ask("!help nope").await, "No command called \"nope\" found. Sorry.");
    world.event::<events::CommandError>("MESSAGE_CREATE", data::message(1, "!help feed")).await;
    assert!(errors.lock().unwrap()[0].contains("no help for ![feed|nourish] <animal> [amount=1]"));

    let help = world.bot.get_help_command().unwrap();
    help.set_cog(world.bot.get_cog("Zoo").as_ref());
    assert_eq!(help.cog().unwrap().qualified_name(), "Zoo");
    assert!(world.bot.get_cog("Zoo").unwrap().get_commands().contains(help.command()));
    world.bot.remove_cog("Zoo").await;
    assert!(help.cog().is_none());
    assert_eq!(world.ask("!help").await, "bare,help,tree", "the help command stays");
}

#[test]
fn a_paginator_splits_lines_over_pages() {
    let mut pages = Paginator::new().max_size(30);
    pages.add_line("twelve chars").unwrap();
    pages.add_line("twelve chars").unwrap().empty(true);
    assert_eq!(pages.pages(), ["```\ntwelve chars\n```", "```\ntwelve chars\n\n```"]);
    let error = pages.add_line(&"x".repeat(30)).err().unwrap();
    assert_eq!(error.to_string(), "Line exceeds maximum page size 22");
    pages.clear();
    assert!(pages.is_empty());

    let mut plain = Paginator::new().prefix(None).suffix(None).linesep("|");
    plain.add_line("a").unwrap();
    plain.add_line("b").unwrap();
    assert_eq!((plain.len(), plain.pages()), (4, vec!["a|b".to_owned()]));
}

#[tokio::test]
async fn the_look_of_the_default_help_command_can_be_changed() {
    let paginator = Paginator::new().prefix("~").suffix(None);
    let help_command = DefaultHelpCommand::new()
        .width(40_usize)
        .indent(4_usize)
        .sort_commands(false)
        .commands_heading("Things:")
        .arguments_heading("Inputs:")
        .default_argument_description("who knows")
        .no_category("Loose")
        .paginator(paginator)
        .show_hidden(true)
        .verify_checks(false);
    let mut world = world(help_command).await;
    let all = world.ask("!help").await;
    assert!(all.starts_with("~\nA bot for tests.\n\nZoo:\n    feed "), "{all}");
    assert!(all.contains("\n    secret ") && all.contains("\n    forbidden "), "{all}");
    assert!(all.contains("Loose:\n") && !all.ends_with("```"), "{all}");
    let tree = world.ask("!help tree").await;
    let line = tree.lines().find(|line| line.contains("plant")).unwrap();
    assert!(tree.contains("Things:\n") && line.ends_with("...") && line.len() == 40, "{tree}");
    let plant = world.ask("!help tree plant").await;
    assert!(plant.contains("Inputs:\n    kind who knows"), "{plant}");

    let quiet = DefaultHelpCommand::new().show_parameter_descriptions(false);
    let mut world = self::world(quiet).await;
    assert!(!world.ask("!help feed").await.contains("Arguments:"));
}

#[tokio::test]
async fn the_look_of_the_minimal_help_command_can_be_changed() {
    let help_command = MinimalHelpCommand::new()
        .sort_commands(false)
        .commands_heading("Things")
        .aliases_heading("Also:")
        .no_category("Loose")
        .paginator(Paginator::new().prefix(">>>").suffix(None));
    let mut world = world(help_command).await;
    let all = world.ask("!help").await;
    assert!(all.starts_with(">>>\n") && all.contains("Loose**__"), "{all}");
    let tree = world.ask("!help tree").await;
    assert!(tree.contains("**Also:** t") && tree.contains("**Things**"), "{tree}");
}

/// Asks for help and returns the channel the answer went to.
async fn answered_in(help_command: impl IntoHelpCommand) -> String {
    let mut world = world(help_command).await;
    world.mock.on("POST", "/users/@me/channels", |_| {
        discord_mock::Reply::json(serde_json::json!({
            "id": "4500", "type": 1, "recipients": [data::user(data::USER_ID, "alice")],
        }))
    });
    world.gateway.event("MESSAGE_CREATE", data::message(1, "!help")).await;
    let sent = world.mock.expect("POST", SENT).await;
    sent.path.split('/').rev().nth(1).unwrap().to_owned()
}

#[tokio::test]
async fn help_can_go_to_direct_messages() {
    let here = data::CHANNEL_ID.to_string();
    assert_eq!(answered_in(DefaultHelpCommand::new().dm_help(true)).await, "4500");
    assert_eq!(answered_in(DefaultHelpCommand::new().dm_help(None)).await, here);
    let short = DefaultHelpCommand::new().dm_help(None).dm_help_threshold(10_usize);
    assert_eq!(answered_in(short).await, "4500");
    assert_eq!(answered_in(MinimalHelpCommand::new().dm_help(true)).await, "4500");
    let short = MinimalHelpCommand::new().dm_help(None).dm_help_threshold(10_usize);
    assert_eq!(answered_in(short).await, "4500");
}

#[tokio::test]
async fn every_hook_of_a_help_command_can_be_replaced() {
    use discord::ext::commands::{AnyCog, Group, HelpDestination};

    #[derive(Clone)]
    struct Loud {
        base: BaseHelpCommand,
        log: Arc<Mutex<Vec<String>>>,
    }
    impl Loud {
        fn note(&self, text: impl Into<String>) {
            self.log.lock().unwrap().push(text.into());
        }
    }
    impl HelpCommand for Loud {
        type Parent = BaseHelpCommand;
        fn parent(&mut self) -> &mut BaseHelpCommand {
            &mut self.base
        }
        async fn prepare_help_command(
            &mut self,
            ctx: Context,
            command: Option<String>,
        ) -> discord::Result<()> {
            assert_eq!(self.context().message, ctx.message);
            let name = self.invoked_with();
            self.note(format!("prepare {name} {command:?}"));
            Ok(())
        }
        async fn command_callback(&mut self, ctx: Context, command: Option<String>) -> discord::Result<()> {
            if command.as_deref() == Some("mapping") {
                let mapping = self.get_bot_mapping();
                let cogs = mapping.iter().filter(|(cog, _)| cog.is_some()).count();
                return self.send_error_message(format!("{} {cogs}", mapping.len())).await;
            }
            BaseHelpCommand::command_callback(self, ctx, command).await
        }
        async fn send_bot_help(&mut self, _mapping: BotMapping) -> discord::Result<()> {
            self.send_error_message("everything".into()).await
        }
        async fn send_cog_help(&mut self, cog: AnyCog) -> discord::Result<()> {
            let commands = self.filter_commands(cog.get_commands(), false).await?;
            let longest = self.get_max_size(&commands);
            self.send_error_message(format!("cog {} {longest}", cog.qualified_name())).await
        }
        async fn send_group_help(&mut self, group: Group) -> discord::Result<()> {
            let signature = self.get_command_signature(&group);
            self.send_error_message(format!("group {signature}")).await
        }
        async fn send_command_help(&mut self, command: Command) -> discord::Result<()> {
            Err(discord::Error::msg(format!("cannot explain {command}")))
        }
        async fn send_error_message(&mut self, error: String) -> discord::Result<()> {
            self.get_destination().send(error.to_uppercase()).await?;
            Ok(())
        }
        async fn subcommand_not_found(
            &mut self,
            command: Command,
            string: String,
        ) -> discord::Result<String> {
            Ok(format!("{command} has no {}", self.remove_mentions(&string)))
        }
        async fn command_not_found(&mut self, string: String) -> discord::Result<String> {
            Ok(format!("what is {string}?"))
        }
        async fn on_help_command_error(&mut self, ctx: Context, error: CommandError) -> discord::Result<()> {
            self.note(format!("error {error}"));
            ctx.send("sorry").await?;
            Ok(())
        }
        fn get_destination(&mut self) -> HelpDestination {
            self.note("destination");
            HelpDestination::Channel(self.context().channel.clone())
        }
    }

    let log = Arc::new(Mutex::new(Vec::new()));
    let base = BaseHelpCommand::new().command_attrs(|command| command.set_hidden(true));
    let mut world = world(Loud { base, log: log.clone() }).await;
    assert!(world.bot.get_command("help").unwrap().hidden());
    assert_eq!(world.ask("!help").await, "EVERYTHING");
    assert_eq!(*log.lock().unwrap(), ["prepare help None", "destination"]);
    assert_eq!(world.ask("!help mapping").await, "2 1");
    assert_eq!(world.ask("!help Zoo").await, "COG ZOO 4");
    assert_eq!(world.ask("!help tree").await, "GROUP ![TREE|T] ");
    assert_eq!(world.ask("!help tree <@200000000000000000>").await, "TREE HAS NO @DELETED-USER");
    assert_eq!(world.ask("!help nope").await, "WHAT IS NOPE?");
    log.lock().unwrap().clear();
    // Waits for the error too, so that the next waiter cannot catch it.
    world.event::<events::CommandError>("MESSAGE_CREATE", data::message(1, "!help feed")).await;
    assert_eq!(world.answer().await, "sorry");
    assert!(log.lock().unwrap().last().unwrap().ends_with("cannot explain feed"));

    let help = world.bot.get_help_command().unwrap();
    let no = commands::checks::check(|_ctx: Context| async { false });
    help.add_check(no.clone());
    let refused = world.event::<events::CommandError>("MESSAGE_CREATE", data::message(1, "!help")).await.1;
    assert!(matches!(refused, CommandError::CheckFailure(_)));
    assert_eq!(world.answer().await, "sorry");
    help.remove_check(&no);
    assert_eq!(world.ask("!help").await, "EVERYTHING");
}

#[test]
fn a_page_can_be_closed_early() {
    let mut pages = Paginator::new();
    pages.add_line("one").unwrap();
    pages.close_page();
    pages.add_line("two").unwrap();
    assert_eq!(pages.pages(), ["```\none\n```", "```\ntwo\n```"]);
}

#[tokio::test]
async fn the_parts_of_the_built_in_help_commands_can_be_reused() {
    #[derive(Clone)]
    struct Short(DefaultHelpCommand);
    impl HelpCommand for Short {
        type Parent = DefaultHelpCommand;
        fn parent(&mut self) -> &mut DefaultHelpCommand {
            &mut self.0
        }
        fn get_ending_note(&mut self) -> String {
            let note = DefaultHelpCommand::get_ending_note(self);
            DefaultHelpCommand::shorten_text(self, &note)
        }
        async fn send_bot_help(&mut self, _mapping: BotMapping) -> discord::Result<()> {
            let commands = vec![self.context().bot.get_command("tree").unwrap()];
            DefaultHelpCommand::add_indented_commands(self, &commands, "Only:", None)?;
            let note = self.get_ending_note();
            self.0.paginator.add_line(&note)?;
            DefaultHelpCommand::send_pages(self).await
        }
        async fn send_command_help(&mut self, command: Command) -> discord::Result<()> {
            DefaultHelpCommand::add_command_formatting(self, &command)?;
            DefaultHelpCommand::add_command_arguments(self, &command)?;
            DefaultHelpCommand::send_pages(self).await
        }
    }

    let mut world = world(Short(DefaultHelpCommand::new().width(30_usize))).await;
    assert_eq!(
        world.ask("!help").await,
        "```\nOnly:\n  tree Works with trees.\nType !help command for more...\n```"
    );
    let feed = world.ask("!help feed").await;
    assert!(feed.starts_with("```\n![feed|nourish]"), "{feed}");
    assert_eq!(feed.matches("Arguments:").count(), 2, "{feed}");

    #[derive(Clone)]
    struct Terse(MinimalHelpCommand);
    impl HelpCommand for Terse {
        type Parent = MinimalHelpCommand;
        fn parent(&mut self) -> &mut MinimalHelpCommand {
            &mut self.0
        }
        fn get_ending_note(&mut self) -> String {
            assert_eq!(self.0.get_ending_note(), "");
            "bye".into()
        }
        async fn send_bot_help(&mut self, _mapping: BotMapping) -> discord::Result<()> {
            let tree = self.context().bot.get_command("tree").unwrap();
            let note = MinimalHelpCommand::get_opening_note(self);
            self.0.paginator.add_line(note.lines().next().unwrap())?;
            MinimalHelpCommand::add_bot_commands_formatting(self, std::slice::from_ref(&tree), "Plants")?;
            MinimalHelpCommand::add_subcommand_formatting(self, &tree)?;
            MinimalHelpCommand::add_aliases_formatting(self, &["bush".into()])?;
            let note = self.get_ending_note();
            self.0.paginator.add_line(&note)?;
            MinimalHelpCommand::send_pages(self).await
        }
        async fn send_command_help(&mut self, command: Command) -> discord::Result<()> {
            MinimalHelpCommand::add_command_formatting(self, &command)?;
            MinimalHelpCommand::send_pages(self).await
        }
    }

    let mut world = self::world(Terse(MinimalHelpCommand::new())).await;
    assert_eq!(
        world.ask("!help").await,
        "Use `!help [command]` for more info on a command.\n__**Plants**__\ntree\n\
         !tree \u{2013} Works with trees.\n**Aliases:** bush\n\nbye"
    );
    assert!(world.ask("!help forbidden").await.starts_with("!forbidden \n\nNot for you."));
}
