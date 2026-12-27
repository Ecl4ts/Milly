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
