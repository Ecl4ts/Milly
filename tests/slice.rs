//! The smallest complete bot, against the mock server, using the real macros.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use discord::prelude::*;
use discord_mock::{Mock, Reply, data};
use serde_json::json;

/// Counts for every bot in this file, because all of them get the same handler.
static READY: AtomicUsize = AtomicUsize::new(0);

#[bot::event]
async fn on_ready(bot: Bot) {
    assert_eq!(bot.user().to_string(), "mockbot");
    READY.fetch_add(1, Ordering::SeqCst);
}

/// Replies with pong.
///
/// More details.
#[bot::command(aliases = ["p"])]
async fn ping(ctx: Context, #[default(1)] times: i64) {
    if times > 5 {
        ctx.send("Too many!").await?;
        return;
    }
    let embed = Embed::new().title("Pong!").color(Color::blurple());
    ctx.send(format!("Hi {} x{times}", ctx.author.mention())).embed(embed).await?;
}

#[bot::error(ping)]
async fn ping_error(ctx: Context, error: CommandError) {
    if let CommandError::BadArgument(_) = error {
        ctx.send(error).await?;
    }
}

#[bot::command]
async fn crash(_ctx: Context) {
    panic!("oh no");
}

#[bot::command]
async fn echo(ctx: Context, first: Option<i64>, #[rest] text: String) {
    ctx.send(format!("{first:?} {text}")).await?;
}

async fn start(mock: &Mock) -> Bot {
    let mut intents = Intents::default();
    intents.message_content = true;
    let bot = commands::Bot::new("!", intents);
    let _ = bot.clone().api_base(mock.api_base()).gateway_url(mock.gateway_url());
    let runner = bot.clone();
    tokio::spawn(async move { runner.start("token").await });
    mock.on("POST", "/channels/{id}/messages", |request| {
        let channel = request.path.split('/').nth(2).unwrap().to_owned();
        Reply::json(data::sent_message(9000, &channel, &request.json()))
    });
    bot
}

#[tokio::test]
async fn a_bot_answers_commands() {
    let mock = Mock::start().await;
    let bot = start(&mock).await;
    let mut gateway = mock.session(vec![data::guild()]).await;
    assert_eq!(gateway.identify["token"], "token");
    assert_eq!(gateway.identify["intents"], Intents::default().message_content(true).value());

    tokio::time::timeout(Duration::from_secs(10), bot.wait_until_ready()).await.unwrap();
    assert_eq!(bot.guilds()[0].name, "Mock Guild");

    let sent = "/channels/{id}/messages";
    let mut say = async |id, text: &str| gateway.event("MESSAGE_CREATE", data::message(id, text)).await;
    say(1, "!ping").await;
    let request = mock.expect("POST", sent).await;
    assert_eq!(request.path, "/channels/4000/messages");
    assert_eq!(request.header("authorization"), Some("Bot token"));
    let body = json!({
        "content": "Hi <@2000> x1", "tts": false,
        "embeds": [{ "title": "Pong!", "type": "rich", "color": 0x5865F2 }],
    });
    assert_eq!(request.json(), body);

    // An alias, too many, a conversion error, and the error of the command itself.
    for (text, answer) in [
        ("!p 3", "Hi <@2000> x3"),
        ("!ping 9", "Too many!"),
        ("!ping x", "Converting to \"int\" failed for parameter \"times\"."),
        ("!echo 5 a  b", "Some(5) a  b"),
        ("!echo five b", "None five b"),
    ] {
        say(2, text).await;
        assert_eq!(mock.expect("POST", sent).await.json()["content"], answer, "for {text}");
    }

    // A panicking command must not take the bot down, nor may malformed or unknown events.
    say(3, "!crash").await;
    say(4, "!nonsense").await;
    gateway.event("SOMETHING_NEW", json!({ "a": 1 })).await;
    gateway.event("MESSAGE_CREATE", json!({ "id": [] })).await;
    gateway.send_text("{not json").await;
    gateway.event("MESSAGE_CREATE", data::message(5, "!ping 2")).await;
    assert_eq!(mock.expect("POST", sent).await.json()["content"], "Hi <@2000> x2");

    assert_eq!(
        bot.get_command("ping").unwrap().help().as_deref(),
        Some("Replies with pong.\n\nMore details.")
    );
    assert!(READY.load(Ordering::SeqCst) >= 1);
    bot.close().await;
    assert_eq!(gateway.wait_closed().await, Some(1000));
}

#[tokio::test]
async fn wait_for_checks_and_times_out() {
    let mock = Mock::start().await;
    let bot = start(&mock).await;
    let mut gateway = mock.session(vec![data::guild()]).await;
    let waiting = bot
        .wait_for::<events::Message>()
        .check(|m| m.content == "yes")
        .timeout(Duration::from_secs(10))
        .into_future();
    gateway.event("MESSAGE_CREATE", data::message(1, "no")).await;
    gateway.event("MESSAGE_CREATE", data::message(2, "yes")).await;
    let message = waiting.await.unwrap();
    assert_eq!((message.id, message.author.id), (2, data::USER_ID));
    assert!(message.author.as_member().is_some());

    let nothing = bot.wait_for::<events::Message>().timeout(Duration::from_millis(20)).await;
    assert!(matches!(nothing, Err(discord::Error::TimeoutError)));
}

#[tokio::test]
async fn a_lost_connection_is_resumed() {
    let mock = Mock::start().await;
    let bot = start(&mock).await;
    let wait = Duration::from_secs(20);
    let connected = bot.wait_for::<events::Connect>().timeout(wait).into_future();
    let ready = bot.wait_for::<events::Ready>().timeout(wait).into_future();
    let gateway = mock.session(vec![data::guild()]).await;
    assert!(connected.await.is_ok() && ready.await.is_ok());
    let sequence = gateway.sequence;
    let resumed = bot.wait_for::<events::Resumed>().timeout(wait).into_future();
    gateway.abort();

    let mut gateway = mock.gateway().await;
    gateway.hello(45_000).await;
    let resume = gateway.expect_op(6).await;
    assert_eq!(resume["d"], json!({ "token": "token", "session_id": "mock-session", "seq": sequence }));
    gateway.event("RESUMED", json!({})).await;
    assert!(resumed.await.is_ok());
    gateway.close(4004).await;
}

#[tokio::test]
async fn start_ends_when_reconnecting_is_useless_or_off() {
    let mock = Mock::start().await;
    let client = Client::new(Intents::default()).api_base(mock.api_base()).gateway_url(mock.gateway_url());
    let runner = client.clone();
    let starting = tokio::spawn(async move { runner.start("token").await });
    mock.session(vec![data::guild()]).await.close(4004).await;
    let result = tokio::time::timeout(Duration::from_secs(10), starting).await.expect("still running");
    assert!(matches!(result.unwrap(), Err(discord::Error::ConnectionClosed(closed)) if closed.code == 4004));
    assert!(client.is_closed());

    // Nothing listens there.
    let client = Client::new(Intents::default()).api_base(mock.api_base()).gateway_url("ws://127.0.0.1:1");
    let starting = client.start("token").reconnect(false).into_future();
    assert!(tokio::time::timeout(Duration::from_secs(10), starting).await.expect("still running").is_err());
    assert!(client.is_closed());
}
