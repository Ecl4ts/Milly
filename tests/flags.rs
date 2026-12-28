//! The `Union`, `Literal` and `FlagConverter` derives against the mock server.

mod common;

use std::collections::HashMap;

use common::{World, world};
use discord::ext::commands::{BadArgument, FlagConverter as _, FlagError, Greedy};
use discord::prelude::*;
use discord_mock::data;

const SENT: &str = "/channels/{id}/messages";

impl World {
    async fn say(&mut self, content: &str) -> String {
        self.gateway.event("MESSAGE_CREATE", data::message(1, content)).await;
        self.mock.expect("POST", SENT).await.json()["content"].as_str().unwrap().to_owned()
    }
    async fn fail(&mut self, content: &str) -> CommandError {
        self.event::<events::CommandError>("MESSAGE_CREATE", data::message(1, content)).await.1
    }
    async fn flag_error(&mut self, content: &str) -> FlagError {
        match self.fail(content).await {
            CommandError::BadArgument(BadArgument::FlagError(error)) => error,
            other => panic!("not a flag error: {other:?}"),
        }
    }
}

#[derive(Debug, PartialEq, commands::Union)]
enum Amount {
    Number(i64),
    Yes(bool),
}

#[derive(Debug, commands::Literal)]
enum Choice {
    Buy,
    NoDeal,
    #[literal(-3)]
    Three,
    #[literal(true)]
    Always,
}

#[bot::command]
async fn amount(ctx: Context, amount: Amount) {
    ctx.send(format!("{amount:?}")).await?;
}

#[bot::command]
async fn choose(ctx: Context, choice: Choice) {
    ctx.send(format!("{choice:?}")).await?;
}

#[tokio::test]
async fn unions_and_literals() {
    let mut world = world(vec![data::guild()]).await;
    assert_eq!(world.say("!amount 5").await, "Number(5)");
    assert_eq!(world.say("!amount yes").await, "Yes(true)");
    let error = world.fail("!amount lots").await;
    assert_eq!(error.to_string(), "Could not convert \"amount\" into int or bool.");
    let CommandError::BadUnionArgument { param, errors, converters, .. } = error else { panic!("{error:?}") };
    assert_eq!((param.name(), errors.len()), ("amount", 2));
    assert_eq!(converters, ["int", "bool"]);

    assert_eq!(world.say("!choose buy").await, "Buy");
    assert_eq!(world.say("!choose no_deal").await, "NoDeal");
    assert_eq!(world.say("!choose -3").await, "Three");
    assert_eq!(world.say("!choose yes").await, "Always");
    let error = world.fail("!choose sell").await;
    assert_eq!(
        error.to_string(),
        "Could not convert \"choice\" into the literal 'buy', 'no_deal', -3, or True."
    );
    let CommandError::BadLiteralArgument { errors, argument, literals, .. } = error else {
        panic!("{error:?}")
    };
    assert_eq!((errors.len(), argument.as_str(), literals.len()), (2, "sell", 4));
    assert_eq!(world.bot.get_command("choose").unwrap().signature(), "<\"buy\"|\"no_deal\"|-3|True>");
}

#[derive(Debug, commands::FlagConverter)]
struct Search {
    #[flag(positional)]
    text: String,
    /// How many results to show.
    #[flag(name = "max-count", aliases = ["count", "c"], default = 5)]
    limit: i64,
    #[flag(max_args = 2)]
    tag: Vec<String>,
    after: Option<i64>,
    #[flag(override_, default = "newest")]
    order: String,
}

#[derive(Debug, commands::FlagConverter)]
#[flags(prefix = "--", delimiter = " ", case_insensitive)]
struct Shape {
    #[flag(default = |ctx| ctx.author.name.to_string())]
    owner: String,
    #[flag(default = (1, 2))]
    size: (i64, i64),
    #[flag(default = Greedy(vec![]))]
    points: Greedy<i64>,
    #[flag(default = HashMap::new())]
    labels: HashMap<String, i64>,
}

#[bot::command]
async fn search(ctx: Context, #[rest] flags: Search) {
    let Search { text, limit, tag, after, order } = flags;
    ctx.send(format!("{text}|{limit}|{tag:?}|{after:?}|{order}")).await?;
}

#[bot::command]
async fn shape(ctx: Context, #[rest] flags: Shape) {
    let Shape { owner, size, points, labels } = flags;
    let mut labels: Vec<_> = labels.into_iter().collect();
    labels.sort();
    ctx.send(format!("{owner}|{size:?}|{:?}|{labels:?}", points.0)).await?;
}

#[tokio::test]
async fn flags_are_read_by_name() {
    let mut world = world(vec![data::guild()]).await;
    assert_eq!(world.say("!search two words tag: a b").await, "two words|5|[\"a b\"]|None|newest");
    assert_eq!(
        world.say("!search x tag: a c: 3 tag: b after: 7 order: old order: new").await,
        "x|3|[\"a\", \"b\"]|Some(7)|new"
    );

    let error = world.flag_error("!search x tag: a tag: b tag: c").await;
    assert_eq!(error.to_string(), "Too many flag values, expected 2 but received 3.");
    let FlagError::TooManyFlags { flag, values } = error else { panic!("{error:?}") };
    assert_eq!((flag.name.as_str(), values.len()), ("tag", 3));
    let error = world.flag_error("!search x count: many tag: a").await;
    assert_eq!(error.to_string(), "Could not convert to 'int' for flag 'max-count'");
    let FlagError::BadFlagArgument { flag, argument, original } = error else { panic!("{error:?}") };
    assert_eq!((flag.attribute, argument.as_str()), ("limit", "many"));
    assert!(matches!(*original, CommandError::BadArgument(BadArgument::Message(_))), "{original:?}");
    let error = world.flag_error("!search x count: 1").await;
    assert_eq!(error.to_string(), "Flag 'tag' is required and missing");
    assert!(matches!(error, FlagError::MissingRequiredFlag { .. }));
    let error = world.flag_error("!search x tag: count: 1").await;
    assert_eq!(error.to_string(), "Flag 'tag' does not have an argument");
    assert!(matches!(error, FlagError::MissingFlagArgument { .. }));
    // Like in discord.py, the error of an optional flag is the one of its converter.
    let error = world.fail("!search x tag: a after: noon").await;
    assert!(matches!(error, CommandError::BadArgument(BadArgument::Message(_))), "{error:?}");
}

#[tokio::test]
async fn flags_can_look_different() {
    let mut world = world(vec![data::guild()]).await;
    // Every flag has a default, so the command works without arguments.
    assert_eq!(world.say("!shape").await, "alice|(1, 2)|[]|[]");
    assert_eq!(
        world.say("!shape --SIZE 3 4 --points 1 2 3 --labels \"a b\" 1 --labels c 2 --owner bob").await,
        "bob|(3, 4)|[1, 2, 3]|[(\"a b\", 1), (\"c\", 2)]"
    );
}

#[test]
fn flags_know_their_options() {
    let flags = Search::get_flags();
    let names: Vec<_> = flags.iter().map(|flag| flag.name.as_str()).collect();
    assert_eq!(names, ["text", "max-count", "tag", "after", "order"]);
    let limit = &flags[1];
    assert_eq!((limit.attribute, limit.annotation.name), ("limit", "int"));
    assert_eq!(limit.aliases, ["count", "c"]);
    assert_eq!(limit.description.as_deref(), Some("How many results to show."));
    assert_eq!((limit.required, limit.max_args, limit.override_), (false, 1, false));
    assert_eq!((flags[2].required, flags[2].max_args), (true, 2));
    assert!(flags[0].positional && flags[4].override_ && !flags[3].required);
    assert_eq!(Shape::get_flags()[3].max_args, -1);

    let parsed = Search::parse_flags("  words  c: 1 count:2", true).unwrap();
    assert_eq!(parsed["text"], ["words"]);
    assert_eq!(parsed["max-count"], ["1", "2"]);
    let error = Shape::parse_flags("what", false).unwrap_err();
    assert_eq!(error.to_string(), "Too many arguments passed to Shape");
    assert!(Shape::parse_flags("what", true).unwrap().is_empty());
}

#[tokio::test]
async fn flags_describe_themselves() {
    use discord::ext::commands::{Converter, Flag, FlagConverter, run_converters};

    let flags: &[Flag] = Search::get_flags();
    let flag = |name: &str| flags.iter().find(|flag| flag.name == name).unwrap();
    let limit = flag("max-count");
    assert_eq!((limit.attribute, &limit.aliases[..]), ("limit", &["count".to_owned(), "c".to_owned()][..]));
    assert_eq!(limit.description.as_deref(), Some("How many results to show."));
    assert_eq!((limit.annotation.name, limit.max_args, limit.required), ("int", 1, false));
    assert!(flag("text").positional && flag("text").required && !limit.positional);
    assert!(flag("order").override_ && !limit.override_);
    assert_eq!(flag("tag").max_args, 2);

    let mut world = world(vec![data::guild()]).await;
    let message = world.event::<events::Message>("MESSAGE_CREATE", data::message(1, "hi")).await;
    let ctx = world.bot.get_context(&message).await.unwrap();
    let found = Search::convert(&ctx, "cats tag: a").await.unwrap();
    assert_eq!((found.text.as_str(), found.limit), ("cats", 5));
    let shape: Shape = run_converters(&ctx, "--points 1 2 3 --labels a 1").await.unwrap();
    assert_eq!((shape.points.0, shape.labels["a"]), (vec![1, 2, 3], 1));
}
