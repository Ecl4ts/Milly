//! Channels and threads: their properties, and what their requests send.

mod common;

use discord::prelude::*;
use discord::{
    ArchivedThreads, Channel, ChannelType, Permissions, Status, Thread, ThreadMember, ThreadWithMessage,
};
use discord_mock::{Reply, data};
use serde_json::{Value, json};

const CHANNEL: &str = "/channels/{id}";
const FORUM: u64 = 4020;
const STAGE: u64 = 4021;
const THREAD: u64 = 4030;

fn thread(id: u64, name: &str, parent: u64, kind: u8) -> Value {
    json!({
        "id": id.to_string(), "guild_id": data::GUILD_ID.to_string(), "parent_id": parent.to_string(),
        "owner_id": data::USER_ID.to_string(), "name": name, "type": kind, "last_message_id": "77",
        "message_count": 3, "member_count": 2, "rate_limit_per_user": 0, "applied_tags": ["1", "9"],
        "thread_metadata": {
            "archived": false, "auto_archive_duration": 1440, "locked": false,
            "archive_timestamp": format!("2024-01-01T00:00:00.{:06}+00:00", id),
            "create_timestamp": "2024-01-01T00:00:00+00:00",
        },
        "member": { "id": id.to_string(), "join_timestamp": "2024-01-01T00:00:00+00:00", "flags": 1 },
    })
}

fn voice_state(user: u64, channel: u64, suppress: bool, request: Option<&str>) -> Value {
    json!({
        "user_id": user.to_string(), "channel_id": channel.to_string(), "session_id": "s", "deaf": false,
        "mute": false, "self_deaf": false, "self_mute": false, "self_video": false, "suppress": suppress,
        "request_to_speak_timestamp": request,
    })
}

fn guild() -> Value {
    let mut guild = data::guild();
    let mut forum = data::channel(FORUM, "help", 15);
    forum["available_tags"] = json!([
        { "id": "1", "name": "Open", "moderated": false, "emoji_id": null, "emoji_name": null },
        { "id": "2", "name": "Solved", "moderated": true, "emoji_id": null, "emoji_name": "✅" },
    ]);
    forum["default_auto_archive_duration"] = json!(4320);
    guild["channels"] = json!([
        data::channel(4010, "stuff", 4),
        data::channel(data::VOICE_ID, "voice", 2),
        data::channel(data::CHANNEL_ID, "general", 0),
        forum,
        data::channel(STAGE, "stage", 13),
    ]);
    for index in 1..5 {
        guild["channels"][index]["parent_id"] = json!("4010");
    }
    guild["channels"][2]["last_message_id"] = json!("50");
    guild["channels"][2]["nsfw"] = json!(true);
    guild["threads"] = json!([
        thread(THREAD, "chat", data::CHANNEL_ID, 11),
        thread(4031, "question", FORUM, 11),
        thread(4032, "secret", data::CHANNEL_ID, 12),
    ]);
    guild["voice_states"] = json!([
        voice_state(data::USER_ID, STAGE, true, Some("2024-01-01T00:00:00+00:00")),
        voice_state(data::BOT_ID, STAGE, false, None),
        voice_state(99, data::VOICE_ID, false, None),
    ]);
    guild
}

macro_rules! names {
    ($items:expr) => {
        $items.iter().map(|item| item.name.to_string()).collect::<Vec<_>>()
    };
}

fn sorted(mut names: Vec<String>) -> Vec<String> {
    names.sort();
    names
}

#[tokio::test]
async fn guild_channel_properties() {
    let world = common::world(vec![guild()]).await;
    let (guild, channel) = (world.guild(), world.channel());

    let category = guild.categories().remove(0);
    assert_eq!(names!(category.channels()), ["general", "voice", "help", "stage"], "text, then by position");
    assert_eq!(names!(category.text_channels()), ["general"]);
    assert_eq!(names!(category.voice_channels()), ["voice"]);
    assert_eq!(names!(category.stage_channels()), ["stage"]);
    assert_eq!(names!(category.forums()), ["help"]);

    assert_eq!(sorted(names!(channel.members())), ["alice", "mockbot"]);
    assert_eq!(sorted(names!(channel.threads())), ["chat", "secret"]);
    assert_eq!(channel.get_thread(THREAD).unwrap().name, "chat");
    assert_eq!(channel.last_message_id(), Some(50));
    assert!(channel.last_message().is_none());
    assert_eq!(channel.get_partial_message(50).id, 50);

    let forum = guild.forums().remove(0);
    assert_eq!(names!(forum.threads()), ["question"]);
    assert!(forum.get_thread(4031).is_some());
    assert!(forum.get_thread(THREAD).is_none(), "that thread is in another channel");

    let voice = guild.voice_channels().remove(0);
    assert!(voice.members().is_empty(), "the one member is not cached");
    assert_eq!(voice.voice_states()[&99].channel.as_ref().unwrap().id(), voice.id);

    let stage = guild.stage_channels().remove(0);
    assert_eq!(sorted(names!(stage.members())), ["alice", "mockbot"]);
    assert_eq!(names!(stage.requesting_to_speak()), ["alice"]);
    assert_eq!(names!(stage.listeners()), ["alice"]);
    assert_eq!(names!(stage.speakers()), ["mockbot"]);
    assert_eq!(sorted(names!(stage.moderators())), ["alice", "mockbot"], "the owner and an admin");
}

#[tokio::test]
async fn thread_properties() {
    let world = common::world(vec![guild()]).await;
    let guild = world.guild();
    let thread: Thread = guild.get_thread(THREAD).unwrap();
    assert_eq!((thread.to_string(), thread.mention()), ("chat".to_owned(), "<#4030>".to_owned()));
    assert_eq!(thread.jump_url(), "https://discord.com/channels/3000/4030");
    assert_eq!(thread.type_(), ChannelType::PublicThread);
    assert_eq!(thread.parent().unwrap().id(), data::CHANNEL_ID);
    assert_eq!(thread.owner().unwrap().id, data::USER_ID);
    assert_eq!(thread.last_message_id(), Some(77));
    assert_eq!(thread.category().unwrap().unwrap().name, "stuff");
    assert_eq!(thread.category_id().unwrap(), Some(4010));
    assert_eq!(thread.created_at().unwrap().to_rfc3339(), "2024-01-01T00:00:00+00:00");
    assert!(thread.is_nsfw() && !thread.is_private() && !thread.is_news());
    assert!(guild.get_thread(4032).unwrap().is_private());
    assert!(thread.applied_tags().is_empty(), "only forums have tags");
    assert!(thread.starter_message().is_none() && thread.last_message().is_none());
    assert!(!thread.flags().pinned);
    assert_eq!(thread.get_partial_message(5).id, 5);

    let me: ThreadMember = thread.me().unwrap();
    assert_eq!((me.id, me.thread_id, me.flags), (data::BOT_ID, THREAD, 1));
    assert_eq!(me.thread, thread);

    let alice = world.member();
    assert!(thread.permissions_for(&alice).unwrap().read_messages);
    assert_eq!(names!(guild.get_thread(4031).unwrap().applied_tags()), ["Open"]);
}

#[tokio::test]
async fn thread_requests() {
    let world = common::world(vec![guild()]).await;
    let thread = world.guild().get_thread(THREAD).unwrap();
    world.mock.on("PATCH", CHANNEL, |request| {
        let mut thread = thread_reply(THREAD);
        if let Some(name) = request.json()["name"].as_str() {
            thread["name"] = json!(name);
        }
        Reply::json(thread)
    });
    world.mock.on("DELETE", CHANNEL, |_| Reply::json(thread_reply(THREAD)));
    for (method, path) in
        [("PUT", "/channels/{id}/thread-members/{user}"), ("DELETE", "/channels/{id}/thread-members/{user}")]
    {
        world.mock.on(method, path, |_| Reply::empty());
    }
    let member =
        json!({ "id": "4030", "user_id": "2000", "join_timestamp": "2024-01-01T00:00:00Z", "flags": 0 });
    let members = json!([member]);
    world.mock.on("GET", "/channels/{id}/thread-members/{user}", move |_| Reply::json(member.clone()));
    world.mock.on("GET", "/channels/{id}/thread-members", move |_| Reply::json(members.clone()));

    let edited = thread
        .edit()
        .name("new")
        .archived(true)
        .locked(true)
        .pinned(true)
        .slowmode_delay(5)
        .auto_archive_duration(60)
        .applied_tags([2u64])
        .reason("why")
        .await
        .unwrap();
    assert_eq!(edited.name, "new");
    thread.add_tags([1u64, 2]).await.unwrap();
    thread.remove_tags([1u64]).await.unwrap();
    let bodies: Vec<_> = world.mock.requests_to("PATCH", CHANNEL).iter().map(|r| r.json()).collect();
    assert_eq!(
        bodies,
        [
            json!({ "name": "new", "archived": true, "locked": true, "flags": 2, "rate_limit_per_user": 5,
                    "auto_archive_duration": 60, "applied_tags": ["2"] }),
            json!({ "applied_tags": ["1", "9", "2"] }),
            json!({ "applied_tags": ["9"] }),
        ]
    );

    thread.join().await.unwrap();
    thread.add_user(&world.member()).await.unwrap();
    thread.leave().await.unwrap();
    thread.remove_user(2000u64).await.unwrap();
    let paths = |method| {
        let requests = world.mock.requests_to(method, "/channels/{id}/thread-members/{user}");
        requests.iter().map(|r| r.path.rsplit('/').next().unwrap().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(
        (paths("PUT"), paths("DELETE")),
        (vec!["@me".into(), "2000".into()], vec!["@me".into(), "2000".into()])
    );

    assert_eq!(thread.fetch_member(2000).await.unwrap().id, 2000);
    assert_eq!(thread.fetch_members().await.unwrap().len(), 1);
    thread.delete().reason("old").await.unwrap();
    assert_eq!(world.mock.requests_to("DELETE", CHANNEL)[0].header("x-audit-log-reason"), Some("old"));
}

fn thread_reply(id: u64) -> Value {
    thread(id, "chat", data::CHANNEL_ID, 11)
}

#[tokio::test]
async fn creating_threads() {
    let world = common::world(vec![guild()]).await;
    world.mock.on("POST", "/channels/{id}/threads", |request| {
        let body = request.json();
        let mut reply = thread_reply(4040);
        reply["name"] = body["name"].clone();
        if let Some(message) = body.get("message") {
            reply["parent_id"] = json!(FORUM.to_string());
            reply["message"] = data::sent_message(4040, "4040", message);
        }
        Reply::json(reply)
    });
    world.mock.on("POST", "/channels/{id}/messages/{message}/threads", |_| Reply::json(thread_reply(50)));

    let channel = world.channel();
    assert_eq!(channel.create_thread("plans").await.unwrap().name, "plans");
    channel.create_thread("open").type_(ChannelType::PublicThread).slowmode_delay(3).await.unwrap();
    let from_message = channel.create_thread("reply").message(50u64).auto_archive_duration(60).await.unwrap();
    assert_eq!(from_message.id, 50);

    let forum = world.guild().forums().remove(0);
    let tag = forum.get_tag(1).unwrap();
    let created: ThreadWithMessage = forum
        .create_thread("Help")
        .content("It broke")
        .applied_tags([&tag])
        .silent(true)
        .reason("r")
        .await
        .unwrap();
    assert_eq!((created.thread.name.as_str(), created.message.content.as_str()), ("Help", "It broke"));
    assert!(
        matches!(&created.message.channel, discord::MessageableChannel::Thread(t) if *t == created.thread)
    );

    let requests = world.mock.requests_to("POST", "/channels/{id}/threads");
    assert_eq!(
        requests[0].json(),
        json!({ "name": "plans", "auto_archive_duration": 1440, "type": 12, "invitable": true,
                "rate_limit_per_user": null })
    );
    assert_eq!(
        (&requests[1].json()["type"], &requests[1].json()["rate_limit_per_user"]),
        (&json!(11), &json!(3))
    );
    assert!(requests[2].query.contains("use_nested_fields=1"));
    let body = requests[2].json();
    assert_eq!((&body["applied_tags"], &body["auto_archive_duration"]), (&json!(["1"]), &json!(4320)));
    assert_eq!((&body["message"]["content"], &body["message"]["flags"]), (&json!("It broke"), &json!(4096)));
    let started = world.mock.requests_to("POST", "/channels/{id}/messages/{message}/threads");
    assert_eq!(
        started[0].json(),
        json!({ "name": "reply", "auto_archive_duration": 60, "rate_limit_per_user": null })
    );
}

#[tokio::test]
async fn archived_threads_are_paged() {
    let world = common::world(vec![guild()]).await;
    let page = |request: &discord_mock::Request| {
        let first = !request.query.contains("before");
        let ids = if first { [30, 29] } else { [28, 27] };
        Reply::json(json!({ "threads": ids.map(thread_reply), "members": [], "has_more": first }))
    };
    world.mock.on("GET", "/channels/{id}/threads/archived/public", page);
    world.mock.on("GET", "/channels/{id}/threads/archived/private", page);
    world.mock.on("GET", "/channels/{id}/users/@me/threads/archived/private", page);

    let ids = |threads: Vec<Thread>| threads.iter().map(|t| t.id).collect::<Vec<_>>();
    let request: ArchivedThreads = world.channel().archived_threads();
    assert_eq!(ids(request.await.unwrap()), [30, 29, 28, 27]);
    let requests = world.mock.requests_to("GET", "/channels/{id}/threads/archived/public");
    assert_eq!(requests[0].query, "limit=100");
    assert!(requests[1].query.starts_with("limit=98&before=2024-01-01T00"), "{}", requests[1].query);

    let private = world.channel().archived_threads().private(true).limit(1).await.unwrap();
    assert_eq!(ids(private), [30]);
    assert_eq!(world.mock.requests_to("GET", "/channels/{id}/threads/archived/private")[0].query, "limit=2");

    let mut joined = world.channel().archived_threads().private(true).joined(true).limit(None).stream();
    assert_eq!(joined.next().await.unwrap().unwrap().id, 30);
    assert_eq!(ids(world.channel().archived_threads().private(true).joined(true).await.unwrap()).len(), 4);
    let requests = world.mock.requests_to("GET", "/channels/{id}/users/@me/threads/archived/private");
    assert_eq!(requests.last().unwrap().query, "limit=98&before=29");

    let error = world.channel().archived_threads().joined(true).await.unwrap_err();
    assert_eq!(error.to_string(), "Cannot retrieve joined public archived threads");
    assert_eq!(world.guild().forums()[0].archived_threads().await.unwrap().len(), 4);
}

#[tokio::test]
async fn private_channels() {
    let world = common::world(vec![guild()]).await;
    world.mock.on("GET", CHANNEL, |request| {
        let id = request.path.rsplit('/').next().unwrap();
        Reply::json(match id {
            "600" => json!({ "id": "600", "type": 1, "recipients": [data::user(data::USER_ID, "alice")] }),
            _ => json!({ "id": "601", "type": 3, "name": null, "icon": "abc", "owner_id": "2000",
                         "recipients": [data::user(data::USER_ID, "alice"), data::user(5, "bob")] }),
        })
    });
    world.mock.on("DELETE", CHANNEL, |_| Reply::json(json!({ "id": "601", "type": 3 })));

    let Channel::DM(dm) = world.bot.fetch_channel(600).await.unwrap() else { panic!("not a DM") };
    assert_eq!(dm.to_string(), "Direct Message with alice");
    assert_eq!((dm.type_(), dm.guild()), (ChannelType::Private, None));
    assert_eq!(dm.jump_url(), "https://discord.com/channels/@me/600");
    assert!(dm.permissions_for(1u64).send_messages && !dm.permissions_for(1u64).manage_messages);
    assert_eq!(dm.get_partial_message(1).id, 1);
    assert_eq!(dm.created_at(), discord::utils::snowflake_time(600));

    let Channel::Group(group) = world.bot.fetch_channel(601).await.unwrap() else { panic!("not a group") };
    assert_eq!((group.to_string(), group.type_()), ("alice, bob".to_owned(), ChannelType::Group));
    assert_eq!(group.owner().unwrap().name, "alice");
    assert!(group.icon().unwrap().url().contains("/channel-icons/601/abc"));
    assert_eq!(group.recipients().len(), 2);
    assert!(group.permissions_for(2000u64).kick_members && !group.permissions_for(5u64).kick_members);
    group.leave().await.unwrap();
    assert_eq!(world.mock.requests_to("DELETE", CHANNEL).len(), 1);

    let partial = world.bot.get_partial_messageable(700);
    assert_eq!(partial.jump_url(), "https://discord.com/channels/@me/700");
    assert_eq!((partial.mention(), partial.guild()), ("<#700>".to_owned(), None));
    assert_eq!(partial.permissions_for(1u64), Permissions::none());
    let partial = world.bot.get_partial_messageable(700).guild_id(data::GUILD_ID).type_(ChannelType::Text);
    assert_eq!(partial.jump_url(), "https://discord.com/channels/3000/700");
    assert_eq!(partial.guild().unwrap(), world.guild());
}

#[tokio::test]
async fn widgets_and_previews() {
    let world = common::world(vec![guild()]).await;
    world.mock.on("GET", "/guilds/{id}/widget.json", |_| {
        Reply::json(json!({
            "id": "3000", "name": "Home", "instant_invite": "https://discord.com/invite/abc", "presence_count": 2,
            "channels": [{ "id": "4001", "name": "voice", "position": 1 }],
            "members": [
                { "id": "0", "username": "alice", "discriminator": "0000", "avatar": null, "status": "idle",
                  "nick": "Al", "self_mute": true, "channel_id": "4001", "game": { "name": "Chess" } },
                { "id": "1", "username": "bob", "discriminator": "0000", "avatar": null, "status": "online",
                  "deaf": true, "channel_id": "9" },
            ],
        }))
    });
    world.mock.on("GET", "/guilds/{id}/preview", |_| {
        Reply::json(json!({
            "id": "3000", "name": "Home", "icon": "i", "splash": "s", "discovery_splash": null,
            "emojis": [{ "id": "8", "name": "wave", "roles": [], "require_colons": true, "managed": false,
                         "animated": false, "available": true }],
            "features": ["DISCOVERABLE"], "approximate_member_count": 60, "approximate_presence_count": 20,
            "description": "Hi", "stickers": [],
        }))
    });

    let widget = world.guild().widget().await.unwrap();
    assert_eq!(widget.to_string(), "https://discord.com/api/guilds/3000/widget.json");
    assert_eq!((widget.name.as_str(), widget.presence_count, widget.channels.len()), ("Home", 2, 1));
    assert_eq!(widget.invite_url(), Some("https://discord.com/invite/abc"));
    assert_eq!(widget.created_at(), discord::utils::snowflake_time(3000));
    let [alice, bob] = &widget.members[..] else { panic!("two members") };
    assert_eq!((alice.display_name(), alice.name.as_str(), alice.status), ("Al", "alice", Status::Idle));
    assert!(alice.muted && !alice.deafened && !alice.suppress && bob.deafened && !bob.muted);
    assert_eq!(alice.activity.as_ref().unwrap().name(), Some("Chess"));
    assert_eq!(alice.connected_channel.as_ref().unwrap().mention(), "<#4001>");
    assert_eq!(bob.connected_channel.as_ref().unwrap().name, "");
    world
        .mock
        .on("GET", "/invites/{code}", |_| Reply::json(json!({ "code": "abc", "type": 0, "channel": null })));
    assert_eq!(widget.fetch_invite().with_counts(false).await.unwrap().unwrap().code, "abc");
    assert_eq!(world.mock.requests_to("GET", "/invites/{code}")[0].query, "with_counts=0");

    let preview = world.bot.fetch_guild_preview(3000).await.unwrap();
    assert_eq!((preview.to_string(), preview.description.as_deref()), ("Home".to_owned(), Some("Hi")));
    assert_eq!((preview.approximate_member_count, preview.approximate_presence_count), (60, 20));
    assert_eq!(
        (preview.features.as_slice(), preview.emojis[0].name.as_str()),
        (&["DISCOVERABLE".to_owned()][..], "wave")
    );
    assert!(preview.icon().unwrap().url().contains("/icons/3000/i"));
    assert!(preview.splash().unwrap().url().contains("/splashes/3000/s"));
    assert!(preview.discovery_splash().is_none() && preview.stickers.is_empty());
}

#[tokio::test]
async fn client_cache_lookups() {
    let world = common::world(vec![guild()]).await;
    let bot = &world.bot;
    assert!(bot.intents().guilds);
    assert_eq!(bot.get_all_channels().count(), 5);
    assert_eq!(bot.get_all_members().count(), 2);
    assert!(bot.users().iter().any(|user| user.name == "alice"));
    assert!(bot.private_channels().is_empty() && bot.cached_messages().is_empty());
    world.mock.on("POST", "/users/@me/channels", |_| {
        Reply::json(json!({ "id": "600", "type": 1, "recipients": [data::user(data::USER_ID, "alice")] }))
    });
    let dm = bot.create_dm(data::USER_ID).await.unwrap();
    assert_eq!(bot.create_dm(data::USER_ID).await.unwrap(), dm, "the second time it is cached");
    assert_eq!(bot.private_channels(), [Channel::DM(dm)]);
    assert_eq!(world.mock.requests_to("POST", "/users/@me/channels").len(), 1);
}
