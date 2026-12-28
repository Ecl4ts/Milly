//! Tests against real Discord. They are off by default; see "Live tests" in `CONTRIBUTING.md`.
//!
//! They only touch the guild `TEST_GUILD_ID`. Everything they create has a name with [`PREFIX`], messages are
//! only sent to channels made here, and [`clean_up`] deletes nothing without the prefix.

use std::collections::HashMap;
use std::future::Future;
use std::time::Duration;

use discord::prelude::*;
use discord::{
    AutoModRuleAction, AutoModRuleEventType, AutoModTrigger, ChannelType, GuildChannel, OverwriteTarget,
    Poll, Result, Webhook,
};

/// Without "discord", which Discord refuses in the names of webhooks.
const PREFIX: &str = "drs-test-";
/// Names of emojis cannot have a hyphen.
const EMOJI_PREFIX: &str = "drs_test_";
/// A transparent image of one pixel.
const PNG: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0x0D, b'I', b'H', b'D', b'R', 0, 0, 0, 1, 0, 0,
    0, 1, 8, 6, 0, 0, 0, 0x1F, 0x15, 0xC4, 0x89, 0, 0, 0, 0x0D, b'I', b'D', b'A', b'T', 0x78, 0x9C, 0x63, 0,
    1, 0, 0, 5, 0, 1, 0x0D, 0x0A, 0x2D, 0xB4, 0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82,
];

/// The values in `.env`. No `Debug`, so that a failure cannot print a token.
struct Env(HashMap<String, String>);

impl Env {
    fn load() -> Self {
        let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/.env"))
            .expect("live tests need a .env file; copy .env.example");
        let pairs =
            text.lines().filter(|line| !line.trim_start().starts_with('#')).filter_map(|l| l.split_once('='));
        let env =
            Self(pairs.map(|(k, v)| (k.trim().to_owned(), v.trim().trim_matches('"').to_owned())).collect());
        assert!(env.id("TEST_GUILD_ID").is_some(), "refusing to run without TEST_GUILD_ID in .env");
        env
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str).filter(|value| !value.is_empty())
    }

    fn id(&self, key: &str) -> Option<u64> {
        self.get(key).map(|value| value.parse().unwrap_or_else(|_| panic!("{key} in .env is not an ID")))
    }
}

/// Logs a bot in and returns it with the test guild from its cache.
async fn connect(token: &str, guild_id: u64) -> (Bot, Guild) {
    let bot = commands::Bot::new(PREFIX, Intents::default());
    let (runner, token) = (bot.clone(), token.to_owned());
    let mut running = tokio::spawn(async move { runner.start(token).await });
    tokio::select! {
        ended = &mut running => panic!("could not log in: {}", ended.unwrap().unwrap_err()),
        ready = tokio::time::timeout(Duration::from_secs(60), bot.wait_until_ready()) => ready.expect("not ready"),
    }
    let guild = bot.get_guild(guild_id).expect("the bot is not in the guild TEST_GUILD_ID");
    (bot, guild)
}

/// Deletes what these tests created, now or in an earlier run that was cut off.
async fn clean_up(guild: &Guild) -> Result<()> {
    for event in guild.fetch_scheduled_events().await? {
        if event.name.starts_with(PREFIX) {
            event.delete().await?;
        }
    }
    for rule in guild.fetch_automod_rules().await? {
        if rule.name.starts_with(PREFIX) {
            rule.delete().await?;
        }
    }
    for emoji in guild.fetch_emojis().await? {
        if emoji.name.starts_with(EMOJI_PREFIX) {
            emoji.delete().await?;
        }
    }
    // Deleting a channel also deletes its messages, threads, webhooks and invites.
    for channel in guild.fetch_channels().await? {
        if channel.name.starts_with(PREFIX) {
            abc::GuildChannel::delete(&channel).await?;
        }
    }
    for role in guild.fetch_roles().await? {
        if role.name.starts_with(PREFIX) {
            role.delete().await?;
        }
    }
    Ok(())
}

/// Runs one part after another. One that fails does not stop the others.
#[derive(Default)]
struct Report {
    failed: Vec<&'static str>,
}

impl Report {
    async fn step(&mut self, name: &'static str, step: impl Future<Output = Result<()>> + Send + 'static) {
        let outcome = tokio::spawn(tokio::time::timeout(Duration::from_secs(90), step)).await;
        let error = match outcome {
            Ok(Ok(Ok(()))) => return println!("ok      {name}"),
            Ok(Ok(Err(error))) => error.to_string(),
            Ok(Err(_)) => "timed out".to_owned(),
            Err(panic) => panic.to_string(),
        };
        println!("FAILED  {name}: {error}");
        self.failed.push(name);
    }

    fn finish(self) {
        assert!(self.failed.is_empty(), "failed: {:?}", self.failed);
    }
}

async fn channels(bot: Bot, guild: Guild) -> Result<()> {
    let name = format!("{PREFIX}made");
    let wanted = name.clone();
    let created = bot
        .wait_for::<events::GuildChannelCreate>()
        .check(move |channel| channel.name == wanted)
        .timeout(Duration::from_secs(20))
        .into_future();
    let channel = guild.create_text_channel(&name).topic("Hi").await?;
    assert_eq!(created.await?.id, channel.id);
    let channel = channel.edit().topic("Changed").slowmode_delay(5).await?.expect("no channel");
    assert_eq!((channel.topic.as_deref(), channel.slowmode_delay), (Some("Changed"), 5));

    let me = guild.me().expect("not in the cache");
    channel.set_permissions(&me).add_reactions(true).reason("test").await?;
    let Channel::Text(fetched) = bot.fetch_channel(channel.id).await? else { panic!("not a text channel") };
    assert_eq!(fetched.overwrites_for(OverwriteTarget::UserId(me.id)).add_reactions, Some(true));

    let invite = channel.create_invite().max_uses(1).max_age(Duration::from_secs(60)).await?;
    assert_eq!(channel.invites().await?.len(), 1);
    invite.delete().await?;
    channel.delete().await?;
    let error = bot.fetch_channel(channel.id).await.unwrap_err();
    assert!(matches!(error, discord::Error::NotFound(_)), "{error}");
    Ok(())
}

async fn messages(bot: Bot, channel: TextChannel) -> Result<()> {
    let id = channel.id;
    let received = bot
        .wait_for::<events::Message>()
        .check(move |message| message.channel.id() == id)
        .timeout(Duration::from_secs(20))
        .into_future();
    let sent = channel
        .send("Hello")
        .embed(Embed::new().title("Title").description("Text").colour(0x5865F2))
        .file(File::from_bytes(PNG, "pixel.png"))
        .view(View::new(Buttons))
        .await?;
    let received = received.await?;
    assert_eq!((received.id, received.content.as_str()), (sent.id, "Hello"));

    let message = channel.fetch_message(sent.id).await?;
    assert_eq!((message.embeds.len(), message.attachments.len()), (1, 1));
    assert_eq!(message.attachments[0].read().await?, PNG);
    assert_eq!(message.author.id, bot.user().id);

    let reacted = bot
        .wait_for::<events::RawReactionAdd>()
        .check(move |event| event.channel_id == id)
        .timeout(Duration::from_secs(20))
        .into_future();
    message.add_reaction("👍").await?;
    assert_eq!(reacted.await?.emoji.to_string(), "👍");

    let edited = message.edit().content("Changed").await?;
    assert_eq!(edited.content, "Changed");
    let reply = message.reply("A reply").await?;
    assert_eq!(reply.reference().as_ref().and_then(|reference| reference.message_id), Some(message.id));
    message.pin().await?;
    assert_eq!(channel.pins().await?.len(), 1);

    let thread = message.create_thread(format!("{PREFIX}thread")).await?;
    thread.send("In a thread").await?;
    let poll = Poll::new("Tea?", Duration::from_secs(3600)).add_answer("Yes").add_answer("No");
    let poll = channel.send("").poll(poll).await?;
    assert!(poll.poll().is_some());
    poll.delete().await?;
    Ok(())
}

/// Sends enough messages to run into the rate limit of a channel, then deletes them at once.
async fn rate_limits(channel: TextChannel) -> Result<()> {
    let mut sent = Vec::new();
    for n in 0..12 {
        sent.push(channel.send(n).await?);
    }
    let last = channel.history().limit(12).await?;
    assert!(last.iter().rev().map(|message| message.id).eq(sent.iter().map(|message| message.id)));
    channel.delete_messages(&sent).await?;
    Ok(())
}

async fn roles_and_emojis(guild: Guild) -> Result<()> {
    let role = guild.create_role().name(format!("{PREFIX}role")).colour(Colour::red()).hoist(true).await?;
    let role = role.edit().mentionable(true).await?;
    assert!(role.hoist && role.mentionable && role.colour() == Colour::red());
    role.delete().await?;
    let emoji = guild.create_custom_emoji(format!("{EMOJI_PREFIX}pixel"), PNG).await?;
    assert_eq!(guild.fetch_emoji(emoji.id).await?.name, emoji.name);
    emoji.delete().await?;
    Ok(())
}

async fn webhooks(channel: TextChannel) -> Result<()> {
    let created = channel.create_webhook(format!("{PREFIX}hook")).await?;
    let webhook = Webhook::partial(created.id, created.token.clone().expect("no token"));
    let message = webhook.send("From a webhook").username("Somebody").wait(true).await?.expect("no message");
    assert_eq!(message.author.name, "Somebody");
    webhook.edit_message(message.id).content("Changed").await?;
    webhook.delete_message(message.id).await?;
    created.delete().await?;
    Ok(())
}

async fn community(guild: Guild) -> Result<()> {
    let start = utils::utcnow() + Duration::from_secs(3600);
    let event = guild
        .create_scheduled_event(format!("{PREFIX}event"), start)
        .location("Nowhere")
        .end_time(start + Duration::from_secs(3600))
        .privacy_level(discord::PrivacyLevel::GuildOnly)
        .await?;
    event.delete().await?;
    let rule = guild
        .create_automod_rule(
            format!("{PREFIX}rule"),
            AutoModRuleEventType::MessageSend,
            AutoModTrigger::new().keyword_filter([format!("{PREFIX}word")]),
            [AutoModRuleAction::new()],
        )
        .await?;
    assert!(!rule.enabled);
    rule.delete().await?;
    assert_eq!(guild.audit_logs().limit(1).await?.len(), 1);
    Ok(())
}

#[bot::tree::command(name = "drs-test-hello")]
/// Says hello.
async fn hello(interaction: Interaction) {
    interaction.response.send_message("Hello").await?;
}

async fn application_commands(bot: Bot, guild: Guild) -> Result<()> {
    // A sync replaces every command of the bot in the guild, so it must not run over somebody's own.
    let known = bot.tree().fetch_commands().guild(&guild).await?;
    if known.iter().any(|command| !command.name.starts_with(PREFIX)) {
        println!("skipped application commands: the bot has other commands in this guild");
        return Ok(());
    }
    bot.tree().copy_global_to(&guild)?;
    let synced = bot.tree().sync().guild(&guild).await?;
    assert_eq!(synced.iter().map(|command| command.name.as_str()).collect::<Vec<_>>(), ["drs-test-hello"]);
    synced[0].delete().await?;
    Ok(())
}

struct Buttons;

#[ui::view]
impl Buttons {
    #[ui::button(label = "Nothing")]
    async fn nothing(&self, interaction: Interaction, button: Button) {
        interaction.response.defer().await?;
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a bot token in .env"]
async fn live() {
    let env = Env::load();
    let guild_id = env.id("TEST_GUILD_ID").unwrap();
    let (bot, guild) = connect(env.get("DISCORD_TOKEN").expect("no DISCORD_TOKEN in .env"), guild_id).await;
    clean_up(&guild).await.expect("could not clean up");
    let channel =
        guild.create_text_channel(format!("{PREFIX}messages")).await.expect("could not create a channel");
    channel
        .create_thread("drs-test-open")
        .type_(ChannelType::PublicThread)
        .await
        .expect("could not create a thread");

    let mut report = Report::default();
    report.step("channels", channels(bot.clone(), guild.clone())).await;
    report.step("messages", messages(bot.clone(), channel.clone())).await;
    report.step("rate limits", rate_limits(channel.clone())).await;
    report.step("roles and emojis", roles_and_emojis(guild.clone())).await;
    report.step("webhooks", webhooks(channel)).await;
    report.step("events, automod, audit log", community(guild.clone())).await;
    report.step("application commands", application_commands(bot.clone(), guild.clone())).await;
    assert!(bot.latency() > 0.0);

    clean_up(&guild).await.expect("could not clean up");
    bot.close().await;
    report.finish();
}

/// Plays a tone in `TEST_VOICE_CHANNEL_ID`, which is end-to-end encrypted. With `DISCORD_TOKEN_2` a second bot
/// joins, so that the encryption group has two members.
#[cfg(feature = "voice")]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a bot token in .env"]
async fn live_voice() {
    let env = Env::load();
    let guild_id = env.id("TEST_GUILD_ID").unwrap();
    let voice_id = env.id("TEST_VOICE_CHANNEL_ID").expect("no TEST_VOICE_CHANNEL_ID in .env");
    let mut bots = Vec::new();
    for key in ["DISCORD_TOKEN", "DISCORD_TOKEN_2"] {
        let Some(token) = env.get(key) else { continue };
        let (bot, guild) = connect(token, guild_id).await;
        let Some(GuildChannel::Voice(channel)) = guild.get_channel(voice_id) else {
            panic!("TEST_VOICE_CHANNEL_ID is not a voice channel of the guild")
        };
        let voice = channel.connect().timeout(Duration::from_secs(30)).await.expect("could not connect");
        bots.push((bot, voice));
    }
    for (_, voice) in &bots {
        // Three seconds of a 440 Hz tone: 48 kHz, stereo, 16 bits.
        let tone = (0..48_000 * 3).flat_map(|n| {
            let sample = (f64::from(n) * 440.0 * std::f64::consts::TAU / 48_000.0).sin() * 6000.0;
            let bytes = (sample as i16).to_le_bytes();
            [bytes, bytes].concat()
        });
        let (ended, end) = tokio::sync::oneshot::channel();
        voice
            .play(discord::PCMAudio::new(std::io::Cursor::new(tone.collect::<Vec<u8>>())))
            .after(move |error| drop(ended.send(error)))
            .await
            .expect("could not play");
        let error = tokio::time::timeout(Duration::from_secs(15), end).await.expect("still playing").unwrap();
        assert!(error.is_none(), "{error:?}");
        assert!(voice.is_connected());
    }
    for (bot, voice) in bots {
        voice.disconnect().await.unwrap();
        bot.close().await;
    }
}
