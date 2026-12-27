//! The converters of `discord::ext::commands` against the mock server.

mod common;

use common::{World, world};
use discord::ext::commands::{Range, Timestamp, clean_content};
use discord::prelude::*;
use discord::{
    CategoryChannel, Emoji, ForumChannel, Game, GuildChannel, GuildSticker, Invite, Object, PartialEmoji,
    PartialMessage, ScheduledEvent, SoundboardSound, StageChannel,
};
use discord_mock::{Reply, data};
use serde_json::{Value, json};

const SENT: &str = "/channels/{id}/messages";

// Converters only take 15 to 20 digits as an ID.
const GUILD: u64 = 300_000_000_000_000_000;
const TEXT: u64 = 400_000_000_000_000_000;
const BOB: u64 = 200_000_000_000_000_000;
const MODS: u64 = 500_000_000_000_000_000;
const PARTY: u64 = 600_000_000_000_000_000;

fn guild() -> Value {
    let mut guild = data::guild();
    guild["id"] = json!(GUILD.to_string());
    guild["roles"] = json!([data::role(GUILD, "@everyone", 0, 0x311C00), data::role(MODS, "mods", 1, 8)]);
    guild["channels"] = json!([
        data::channel(TEXT, "general", 0),
        data::channel(TEXT + 1, "voice", 2),
        data::channel(TEXT + 2, "stage", 13),
        data::channel(TEXT + 3, "stuff", 4),
        data::channel(TEXT + 4, "help", 15),
    ]);
    let mut bob = data::member(BOB, "bob", &[MODS]);
    bob["nick"] = json!("Bobby");
    guild["members"] = json!([data::member(data::BOT_ID, "mockbot", &[]), bob]);
    let mut thread = data::channel(TEXT + 5, "chatter", 11);
    thread["parent_id"] = json!(TEXT.to_string());
    thread["guild_id"] = json!(GUILD.to_string());
    thread["owner_id"] = json!(BOB.to_string());
    thread["thread_metadata"] = json!({
        "archived": false, "auto_archive_duration": 60, "locked": false,
        "archive_timestamp": "2024-01-01T00:00:00+00:00",
    });
    guild["threads"] = json!([thread]);
    guild["emojis"] =
        json!([{"id": PARTY.to_string(), "name": "party", "animated": true, "available": true}]);
    guild["stickers"] = json!([{
        "id": (PARTY + 1).to_string(), "name": "wave", "description": null, "tags": "wave", "type": 2,
        "format_type": 1, "available": true, "guild_id": GUILD.to_string(),
    }]);
    guild["guild_scheduled_events"] = json!([{
        "id": (PARTY + 2).to_string(), "guild_id": GUILD.to_string(), "name": "Movie night", "entity_type": 3,
        "status": 1, "privacy_level": 2, "scheduled_start_time": "2030-01-01T00:00:00+00:00",
        "entity_metadata": {"location": "here"}, "channel_id": null, "entity_id": null,
    }]);
    guild["soundboard_sounds"] = json!([{
        "sound_id": (PARTY + 3).to_string(), "name": "quack", "volume": 1.0, "emoji_id": null,
        "emoji_name": null, "guild_id": GUILD.to_string(), "available": true,
    }]);
    guild
}

fn text(content: &str) -> Value {
    let mut message = data::message(1, content);
    message["guild_id"] = json!(GUILD.to_string());
    message["channel_id"] = json!(TEXT.to_string());
    message
}

impl World {
    async fn say(&mut self, content: impl AsRef<str>) -> String {
        self.gateway.event("MESSAGE_CREATE", text(content.as_ref())).await;
        self.mock.expect("POST", SENT).await.json()["content"].as_str().unwrap().to_owned()
    }
    async fn refused(&mut self, content: impl AsRef<str>) -> String {
        let (_, error) = self.event::<events::CommandError>("MESSAGE_CREATE", text(content.as_ref())).await;
        assert!(matches!(error, CommandError::BadArgument(_)), "{error:?}");
        error.to_string()
    }
}

/// A command that converts its argument and answers with what it got.
macro_rules! shows {
    ($($name:ident($value:ident: $type:ty) => $shown:expr;)*) => {$(
        #[bot::command]
        async fn $name(ctx: Context, #[rest] $value: $type) {
            ctx.send($shown).await?;
        }
    )*};
}

shows! {
    object(value: Object) => value.id;
    member(value: Member) => value.name.clone();
    user(value: User) => value.name.clone();
    partial(value: PartialMessage) => format!("{} in {}", value.id, value.channel.id());
    message(value: Message) => value.content.clone();
    text_channel(value: TextChannel) => value.name.clone();
    voice_channel(value: VoiceChannel) => value.name.clone();
    stage_channel(value: StageChannel) => value.name.clone();
    category(value: CategoryChannel) => value.name.clone();
    forum(value: ForumChannel) => value.name.clone();
    any_channel(value: GuildChannel) => value.name.clone();
    thread(value: Thread) => value.name.clone();
    colour(value: Colour) => value;
    role(value: Role) => value.name.clone();
    game(value: Game) => value.name.clone();
    invite(value: Invite) => value.code.clone();
    guild_(value: Guild) => value.name.clone();
    emoji(value: Emoji) => value.name.clone();
    partial_emoji(value: PartialEmoji) => format!("{value} {:?} {}", value.id, value.animated);
    sticker(value: GuildSticker) => value.name.clone();
    event(value: ScheduledEvent) => value.name.clone();
    sound(value: SoundboardSound) => value.name.clone();
    when(value: Timestamp) => value.timestamp();
    clean(value: clean_content) => value;
    clean_all(value: clean_content<true, false, true>) => value;
    dice(value: Range<i32, 1, 6>) => *value;
    short(value: Range<String, 2, 4>) => value.to_string();
}

#[tokio::test]
async fn users_members_and_roles_are_found_by_id_mention_and_name() {
    let mut world = world(vec![guild()]).await;
    for argument in [BOB.to_string(), format!("<@!{BOB}>"), "bob".into(), "Bobby".into()] {
        assert_eq!(world.say(format!("!member {argument}")).await, "bob");
    }
    assert_eq!(world.say("!user bob").await, "bob");
    assert_eq!(world.say(format!("!user <@{BOB}>")).await, "bob");
    assert_eq!(world.say(format!("!object <@&{MODS}>")).await, MODS.to_string());
    assert_eq!(world.say("!role mods").await, "mods");
    assert_eq!(world.say(format!("!role <@&{MODS}>")).await, "mods");
    assert_eq!(world.refused("!role gods").await, "Role \"gods\" not found.");
    assert_eq!(world.refused("!object x").await, "'x' does not follow a valid ID or mention format.");

    // Users who are not cached are fetched.
    let stranger = BOB + 7;
    world.mock.on("GET", "/users/{id}", move |_| Reply::json(data::user(stranger, "carol")));
    assert_eq!(world.say(format!("!user {stranger}")).await, "carol");
}

#[tokio::test]
async fn channels_threads_and_guilds_are_found_by_id_mention_link_and_name() {
    let mut world = world(vec![guild()]).await;
    for argument in [
        TEXT.to_string(),
        format!("<#{TEXT}>"),
        "general".into(),
        format!("https://discord.com/channels/{GUILD}/{TEXT}"),
    ] {
        assert_eq!(world.say(format!("!text_channel {argument}")).await, "general");
    }
    assert_eq!(world.say("!voice_channel voice").await, "voice");
    assert_eq!(world.say("!stage_channel stage").await, "stage");
    assert_eq!(world.say("!category stuff").await, "stuff");
    assert_eq!(world.say("!forum help").await, "help");
    assert_eq!(world.say(format!("!any_channel <#{}>", TEXT + 1)).await, "voice");
    assert_eq!(world.say("!thread chatter").await, "chatter");
    assert_eq!(world.refused("!voice_channel general").await, "Channel \"general\" not found.");
    assert_eq!(world.refused("!thread none").await, "Thread \"none\" not found.");
    assert_eq!(world.say("!guild_ Mock Guild").await, "Mock Guild");
    assert_eq!(world.say(format!("!guild_ {GUILD}")).await, "Mock Guild");
    assert_eq!(world.refused("!guild_ x").await, "Guild \"x\" not found.");
}

#[tokio::test]
async fn messages_are_found_by_id_and_link() {
    let mut world = world(vec![guild()]).await;
    let id = PARTY + 50;
    assert_eq!(world.say(format!("!partial {id}")).await, format!("{id} in {TEXT}"));
    assert_eq!(world.say(format!("!partial {}-{id}", TEXT + 1)).await, format!("{id} in {}", TEXT + 1));
    let link = format!("https://discord.com/channels/{GUILD}/{TEXT}/{id}");
    assert_eq!(world.say(format!("!partial {link}")).await, format!("{id} in {TEXT}"));
    assert_eq!(world.refused("!partial x").await, "Message \"x\" not found.");

    world.mock.on("GET", "/channels/{channel}/messages/{id}", move |_| {
        let mut message = text("found me");
        message["id"] = json!(id.to_string());
        Reply::json(message)
    });
    assert_eq!(world.say(format!("!message {link}")).await, "found me");
    world.mock.on("GET", "/channels/{channel}/messages/{id}", |_| Reply::error(403, 50001, "Missing Access"));
    assert_eq!(
        world.refused(format!("!message {}", id + 1)).await,
        format!("Can't read messages in <#{TEXT}>.")
    );
    world
        .mock
        .on("GET", "/channels/{channel}/messages/{id}", |_| Reply::error(404, 10008, "Unknown Message"));
    let missing = id + 1;
    assert_eq!(
        world.refused(format!("!message {missing}")).await,
        format!("Message \"{missing}\" not found.")
    );
}

#[tokio::test]
async fn guild_content_is_found_by_id_and_name() {
    let mut world = world(vec![guild()]).await;
    assert_eq!(world.say(format!("!emoji <a:party:{PARTY}>")).await, "party");
    assert_eq!(world.say("!emoji party").await, "party");
    assert_eq!(world.refused("!emoji none").await, "Emoji \"none\" not found.");
    assert_eq!(
        world.say("!partial_emoji <:other:123456789012345678>").await,
        "<:other:123456789012345678> Some(123456789012345678) false"
    );
    assert_eq!(world.refused("!partial_emoji x").await, "Couldn't convert \"x\" to PartialEmoji.");
    assert_eq!(world.say("!sticker wave").await, "wave");
    assert_eq!(world.say(format!("!sticker {}", PARTY + 1)).await, "wave");
    assert_eq!(world.refused("!sticker x").await, "Sticker \"x\" not found.");
    let event = PARTY + 2;
    assert_eq!(world.say("!event Movie night").await, "Movie night");
    assert_eq!(world.say(format!("!event https://discord.com/events/{GUILD}/{event}")).await, "Movie night");
    assert_eq!(world.refused("!event x").await, "ScheduledEvent \"x\" not found.");
    assert_eq!(world.say("!sound quack").await, "quack");
    assert_eq!(world.refused("!sound x").await, "SoundboardSound \"x\" not found.");
    world.mock.on("GET", "/invites/{code}", |_| {
        Reply::json(json!({"code": "abc", "type": 0, "guild": null, "channel": null}))
    });
    assert_eq!(world.say("!invite https://discord.gg/abc").await, "abc");
}

#[tokio::test]
async fn plain_values_are_converted_and_checked() {
    let mut world = world(vec![guild()]).await;
    assert_eq!(world.say("!colour #ff0000").await, "#ff0000");
    assert_eq!(world.say("!colour dark blue").await, Colour::dark_blue().to_string());
    assert_eq!(world.refused("!colour x").await, "Colour \"x\" is invalid.");
    assert_eq!(world.say("!game Chess").await, "Chess");
    assert_eq!(world.say("!when <t:1700000000:R>").await, "1700000000");
    assert_eq!(world.refused("!when now").await, "now is not a recognised datetime or timestamp option");
    let say = format!("!clean *hi* <@{BOB}> <@&{MODS}> <#{TEXT}>");
    assert_eq!(world.say(&say).await, format!("*hi* @Bobby @mods <#{TEXT}>"));
    let say = format!("!clean_all *hi* <@{BOB}> <#{TEXT}>");
    assert_eq!(world.say(&say).await, "\\*hi\\* @bob #general");
    assert_eq!(world.say("!dice 6").await, "6");
    assert_eq!(world.refused("!dice 7").await, "value must be between 1 and 6 but received 7");
    assert_eq!(world.say("!short abc").await, "abc");
    assert_eq!(
        world.refused("!short abcde").await,
        "value must be between 2 and 4 characters but received 5 characters"
    );
}

#[tokio::test]
async fn every_refusal_has_its_own_error() {
    use discord::ext::commands::{BadArgument, run_converters};

    let mut world = world(vec![guild()]).await;
    world.mock.on("GET", "/invites/{code}", |_| Reply::error(404, 10006, "Unknown Invite"));
    world.mock.on("GET", "/channels/{id}/messages/{id}", |_| Reply::error(404, 10008, "Unknown Message"));
    world.mock.on("GET", "/users/{id}", |_| Reply::error(404, 10013, "Unknown User"));
    let message = world.event::<events::Message>("MESSAGE_CREATE", text("!text_channel x")).await;
    let ctx = world.bot.get_context(&message).await.unwrap();

    macro_rules! refused {
        ($($type:ty, $text:expr => $variant:ident;)*) => {$(
            match run_converters::<$type>(&ctx, $text).await {
                Err(CommandError::BadArgument(BadArgument::$variant { argument })) => {
                    assert_eq!(argument, $text)
                }
                other => panic!("{} gave {other:?}", stringify!($variant)),
            }
        )*};
    }
    refused! {
        Object, "x" => ObjectNotFound;
        User, "nobody" => UserNotFound;
        Message, "300000000000000009" => MessageNotFound;
        TextChannel, "nowhere" => ChannelNotFound;
        Thread, "nowhere" => ThreadNotFound;
        Colour, "nocolour" => BadColourArgument;
        Role, "norole" => RoleNotFound;
        Invite, "noinvite" => BadInviteArgument;
        Guild, "noguild" => GuildNotFound;
        Emoji, "noemoji" => EmojiNotFound;
        PartialEmoji, "noemoji" => PartialEmojiConversionFailure;
        GuildSticker, "nosticker" => GuildStickerNotFound;
        ScheduledEvent, "noevent" => ScheduledEventNotFound;
        SoundboardSound, "nosound" => SoundboardSoundNotFound;
        bool, "maybe" => BadBoolArgument;
        Timestamp, "noon" => BadTimestampArgument;
    }
    assert!(run_converters::<bool>(&ctx, "Yes").await.unwrap());
    assert_eq!(run_converters::<Range<i32, 1, 6>>(&ctx, "4").await.unwrap().0, 4);
    assert_eq!(&*run_converters::<clean_content>(&ctx, "plain").await.unwrap(), "plain");
}

#[tokio::test]
async fn converters_can_be_called_directly() {
    use discord::ext::commands::{BadArgument, Converter, Greedy};

    #[commands::command]
    async fn add(ctx: Context, numbers: Greedy<i64>, #[rest] note: String) {
        ctx.send(format!("{} {note}", numbers.0.iter().sum::<i64>())).await?;
    }

    let mut world = world(vec![guild()]).await;
    world.bot.add_command(add).unwrap();
    assert_eq!(world.say("!add 1 2 3 apples").await, "6 apples");

    world.mock.on("GET", "/channels/{id}/messages/{id}", |_| Reply::error(403, 50001, "Missing Access"));
    let message = world.event::<events::Message>("MESSAGE_CREATE", text("hi")).await;
    let ctx = world.bot.get_context(&message).await.unwrap();
    match Message::convert(&ctx, "300000000000000009").await.unwrap_err().downcast_ref() {
        Some(CommandError::BadArgument(BadArgument::ChannelNotReadable { argument })) => {
            assert_eq!(argument.id(), TEXT)
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(Range::<i64, 1, 5>::convert(&ctx, "4").await.unwrap().0, 4);
    assert!(Range::<i64, 1, 5>::convert(&ctx, "9").await.is_err());
    assert_eq!(Timestamp::convert(&ctx, "<t:60>").await.unwrap().0.timestamp(), 60);
    let clean = <clean_content>::convert(&ctx, &format!("<@{BOB}>")).await.unwrap();
    assert_eq!(clean.0, "@Bobby");
}
