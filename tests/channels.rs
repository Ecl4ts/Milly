//! Channels and threads: their properties, and what their requests send.

mod common;

use discord::prelude::*;
use discord::{
    ArchivedThreads, CategoryChannel, Channel, ChannelType, DMChannel, ForumChannel, ForumTag, GroupChannel,
    GuildPreview, MessageableChannel, PartialMessageable, Permissions, StageChannel, Status, Thread,
    ThreadMember, ThreadWithMessage, VoiceChannel, WidgetMember,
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
    let (guild, channel): (Guild, TextChannel) = (world.guild(), world.channel());

    let category: CategoryChannel = guild.categories().remove(0);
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

    let forum: ForumChannel = guild.forums().remove(0);
    assert_eq!(names!(forum.threads()), ["question"]);
    assert!(forum.get_thread(4031).is_some());
    assert!(forum.get_thread(THREAD).is_none(), "that thread is in another channel");

    let voice: VoiceChannel = guild.voice_channels().remove(0);
    assert!(voice.members().is_empty(), "the one member is not cached");
    assert_eq!(voice.voice_states()[&99].channel.as_ref().unwrap().id(), voice.id);

    let stage: StageChannel = guild.stage_channels().remove(0);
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
    let tag: ForumTag = forum.get_tag(1).unwrap();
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
    let dm: DMChannel = dm;
    assert_eq!(dm.to_string(), "Direct Message with alice");
    assert_eq!((dm.type_(), dm.guild()), (ChannelType::Private, None));
    assert_eq!(dm.jump_url(), "https://discord.com/channels/@me/600");
    assert!(dm.permissions_for(1u64).send_messages && !dm.permissions_for(1u64).manage_messages);
    assert_eq!(dm.get_partial_message(1).id, 1);
    assert_eq!(dm.created_at(), discord::utils::snowflake_time(600));

    let Channel::Group(group) = world.bot.fetch_channel(601).await.unwrap() else { panic!("not a group") };
    let group: GroupChannel = group;
    assert_eq!((group.to_string(), group.type_()), ("alice, bob".to_owned(), ChannelType::Group));
    assert_eq!(group.owner().unwrap().name, "alice");
    assert!(group.icon().unwrap().url().contains("/channel-icons/601/abc"));
    assert_eq!(group.recipients().len(), 2);
    assert!(group.permissions_for(2000u64).kick_members && !group.permissions_for(5u64).kick_members);
    group.leave().await.unwrap();
    assert_eq!(world.mock.requests_to("DELETE", CHANNEL).len(), 1);

    let partial: PartialMessageable = world.bot.get_partial_messageable(700);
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

    let widget: discord::Widget = world.guild().widget().await.unwrap();
    assert_eq!(widget.to_string(), "https://discord.com/api/guilds/3000/widget.json");
    assert_eq!((widget.name.as_str(), widget.presence_count, widget.channels.len()), ("Home", 2, 1));
    assert_eq!(widget.invite_url(), Some("https://discord.com/invite/abc"));
    assert_eq!(widget.created_at(), discord::utils::snowflake_time(3000));
    let [alice, bob]: &[WidgetMember] = &widget.members[..] else { panic!("two members") };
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

    let preview: GuildPreview = world.bot.fetch_guild_preview(3000).await.unwrap();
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

#[tokio::test]
async fn channel_attributes() {
    let mut json = guild();
    let channels = json["channels"].as_array_mut().unwrap();
    for (channel, extra) in channels.iter_mut().zip([
        json!({ "nsfw": true, "position": 1 }),
        json!({ "bitrate": 96_000, "user_limit": 5, "rtc_region": "rotterdam", "video_quality_mode": 2,
                "nsfw": true, "rate_limit_per_user": 4, "last_message_id": "51", "position": 6 }),
        json!({ "topic": "Chat", "rate_limit_per_user": 3, "default_auto_archive_duration": 60,
                "default_thread_rate_limit_per_user": 9, "position": 2 }),
        json!({ "topic": "Ask", "rate_limit_per_user": 7, "default_thread_rate_limit_per_user": 8, "nsfw": true,
                "default_forum_layout": 2, "default_sort_order": 1, "last_message_id": "52", "position": 5,
                "default_reaction_emoji": { "emoji_id": null, "emoji_name": "👍" } }),
        json!({ "bitrate": 64_000, "user_limit": 50, "rtc_region": "brazil", "video_quality_mode": 1,
                "nsfw": true, "rate_limit_per_user": 2, "last_message_id": "53", "position": 4 }),
    ]) {
        channel.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    }
    let world = common::world(vec![json]).await;
    let (guild, alice) = (world.guild(), world.member());

    let category: CategoryChannel = guild.categories().remove(0);
    assert_eq!((category.type_(), category.position, category.position()), (ChannelType::Category, 1, 1));
    assert!(category.nsfw && category.is_nsfw());

    let text: TextChannel = world.channel();
    assert_eq!((text.type_(), text.position(), text.category_id), (ChannelType::Text, 2, Some(4010)));
    assert_eq!((text.topic.as_deref(), text.slowmode_delay), (Some("Chat"), 3));
    assert_eq!((text.default_auto_archive_duration, text.default_thread_slowmode_delay), (60, 9));
    assert!(text.nsfw && text.is_nsfw() && !text.is_news());
    assert!(text.permissions_for(&alice).administrator);

    let voice: VoiceChannel = guild.voice_channels().remove(0);
    assert_eq!((voice.bitrate, voice.user_limit, voice.slowmode_delay), (96_000, 5, 4));
    assert_eq!((voice.rtc_region.as_deref(), voice.position()), (Some("rotterdam"), 6));
    assert_eq!(voice.video_quality_mode, discord::VideoQualityMode::Full);
    assert_eq!((voice.last_message_id(), voice.category_id), (Some(51), Some(4010)));
    assert!(voice.nsfw && voice.is_nsfw() && voice.last_message().is_none());
    assert_eq!(voice.get_partial_message(51).id, 51);
    assert!(voice.permissions_for(&alice).connect);

    let stage: StageChannel = guild.stage_channels().remove(0);
    assert_eq!((stage.bitrate, stage.user_limit, stage.slowmode_delay), (64_000, 50, 2));
    assert_eq!((stage.rtc_region.as_deref(), stage.position()), (Some("brazil"), 4));
    assert_eq!(stage.video_quality_mode, discord::VideoQualityMode::Auto);
    assert_eq!((stage.last_message_id(), stage.category_id), (Some(53), Some(4010)));
    assert!(stage.nsfw && stage.is_nsfw() && stage.last_message().is_none() && stage.instance().is_none());
    assert_eq!(stage.get_partial_message(53).id, 53);
    assert_eq!(stage.voice_states().len(), 2);
    assert!(stage.permissions_for(&alice).mute_members);

    let forum: ForumChannel = guild.forums().remove(0);
    assert_eq!((forum.type_(), forum.position(), forum.category_id), (ChannelType::Forum, 5, Some(4010)));
    assert_eq!((forum.topic.as_deref(), forum.slowmode_delay), (Some("Ask"), 7));
    assert_eq!((forum.default_auto_archive_duration, forum.default_thread_slowmode_delay), (4320, 8));
    assert_eq!(forum.default_layout, discord::ForumLayoutType::GalleryView);
    assert_eq!(forum.default_sort_order, Some(discord::ForumOrderType::CreationDate));
    assert_eq!(forum.default_reaction_emoji().unwrap().name, "👍");
    assert!(forum.nsfw && forum.is_nsfw() && !forum.is_media());
    assert_eq!((forum.last_message_id(), forum.members().len()), (Some(52), 2));
    assert!(forum.permissions_for(&alice).manage_threads);
    let tags: Vec<ForumTag> = forum.available_tags();
    assert_eq!((tags[1].id(), tags[1].name.as_str(), tags[1].moderated), (2, "Solved", true));
    assert_eq!(tags[1].emoji.as_ref().unwrap().name, "✅");
}

/// Answers a request that creates or changes a channel with what was asked for.
fn channel_reply(request: &discord_mock::Request) -> Reply {
    let mut channel = data::channel(4100, "x", 0);
    channel.as_object_mut().unwrap().extend(request.json().as_object().unwrap().clone());
    Reply::json(channel)
}

#[tokio::test]
async fn categories_create_channels_inside_them() {
    let world = common::world(vec![guild()]).await;
    let category: CategoryChannel = world.guild().categories().remove(0);
    world.mock.on("POST", "/guilds/{id}/channels", channel_reply);
    let text: TextChannel = category.create_text_channel("a").topic("Hi").await.unwrap();
    assert_eq!((text.name.as_str(), text.topic.as_deref()), ("a", Some("Hi")));
    let voice: VoiceChannel = category.create_voice_channel("b").user_limit(3).await.unwrap();
    assert_eq!(voice.user_limit, 3);
    let _: StageChannel = category.create_stage_channel("c").await.unwrap();
    let _: ForumChannel = category.create_forum("d").await.unwrap();
    let sent: Vec<_> =
        world.mock.requests_to("POST", "/guilds/{id}/channels").iter().map(|r| r.json()).collect();
    for (body, (name, kind)) in sent.iter().zip([("a", 0), ("b", 2), ("c", 13), ("d", 15)]) {
        assert_eq!(
            (&body["name"], &body["type"], &body["parent_id"]),
            (&json!(name), &json!(kind), &json!("4010"))
        );
    }
}

#[tokio::test]
async fn editing_moving_and_cloning_channels() {
    let world = common::world(vec![guild()]).await;
    let guild = world.guild();
    let category: CategoryChannel = guild.categories().remove(0);
    let forum: ForumChannel = guild.forums().remove(0);
    let text: TextChannel = world.channel();
    world.mock.on("PATCH", CHANNEL, |request| {
        let mut channel = data::channel(4100, "x", 4 * u8::from(request.path.ends_with("4010")));
        if request.path.ends_with("4020") {
            channel["type"] = json!(15);
        }
        channel.as_object_mut().unwrap().extend(request.json().as_object().unwrap().clone());
        Reply::json(channel)
    });
    assert_eq!(category.edit().name("things").nsfw(true).await.unwrap().unwrap().name, "things");
    let edited: TextChannel =
        text.edit().topic("New").slowmode_delay(5).reason("why").await.unwrap().unwrap();
    assert_eq!((edited.topic.as_deref(), edited.slowmode_delay), (Some("New"), 5));
    let tag = ForumTag::new("Bug").emoji("🐛").moderated(true);
    assert_eq!(
        tag.to_dict(),
        json!({ "name": "Bug", "moderated": true, "emoji_id": null, "emoji_name": "🐛" })
    );
    forum.edit().available_tags([tag]).await.unwrap();
    let sent: Vec<_> = world.mock.requests_to("PATCH", CHANNEL).iter().map(|r| r.json()).collect();
    assert_eq!(sent[0], json!({ "name": "things", "nsfw": true }));
    assert_eq!(sent[1], json!({ "topic": "New", "rate_limit_per_user": 5 }));
    assert_eq!(sent[2]["available_tags"][0]["name"], "Bug");

    world.mock.on("PATCH", CHANNEL, |request| {
        let mut forum = data::channel(FORUM, "help", 15);
        forum["available_tags"] = request.json()["available_tags"].clone();
        forum["available_tags"][2]["id"] = json!("3");
        Reply::json(forum)
    });
    let tag: ForumTag = forum.create_tag("New").emoji("🎉").moderated(true).reason("why").await.unwrap();
    assert_eq!((tag.id, tag.name.as_str(), tag.moderated), (3, "New", true));
    let request = world.mock.requests_to("PATCH", CHANNEL).pop().unwrap();
    assert_eq!(request.header("x-audit-log-reason"), Some("why"));
    let tags = &request.json()["available_tags"];
    assert_eq!(
        (&tags[0]["id"], &tags[2]["name"], &tags[2]["emoji_name"]),
        (&json!("1"), &json!("New"), &json!("🎉"))
    );
    world.mock.on("PATCH", "/guilds/{id}/channels", |_| Reply::empty());
    category.move_().end(true).await.unwrap();
    assert!(!world.mock.requests_to("PATCH", "/guilds/{id}/channels").is_empty());

    world.mock.on("POST", "/guilds/{id}/channels", channel_reply);
    use discord::abc::GuildChannel as _;
    let voice: VoiceChannel = guild.voice_channels().remove(0);
    let stage: StageChannel = guild.stage_channels().remove(0);
    let copy: TextChannel = text.clone_channel().name("copy").reason("why").await.unwrap();
    assert_eq!(copy.name, "copy");
    let _: VoiceChannel = voice.clone_channel().await.unwrap();
    let _: StageChannel = stage.clone_channel().await.unwrap();
    let _: ForumChannel = forum.clone_channel().await.unwrap();
    let _: CategoryChannel = category.clone_channel().await.unwrap();
    let sent = world.mock.requests_to("POST", "/guilds/{id}/channels");
    let sent: Vec<_> = sent.iter().map(|r| r.json()).collect();
    assert_eq!((&sent[0]["parent_id"], &sent[0]["nsfw"]), (&json!("4010"), &json!(true)));
    let kinds: Vec<_> = sent.iter().map(|body| (body["name"].clone(), body["type"].clone())).collect();
    let expected = [("copy", 0), ("voice", 2), ("stage", 13), ("help", 15), ("stuff", 4)];
    assert_eq!(kinds, expected.map(|(name, kind)| (json!(name), json!(kind))));
}

#[tokio::test]
async fn channel_webhooks() {
    let world = common::world(vec![guild()]).await;
    let guild = world.guild();
    let hook = |name: &str| json!({ "id": "9", "type": 1, "token": "t", "name": name, "channel_id": "4000" });
    world.mock.on("POST", "/channels/{id}/webhooks", move |r| {
        Reply::json(hook(r.json()["name"].as_str().unwrap()))
    });
    world.mock.on("GET", "/channels/{id}/webhooks", move |_| Reply::json(json!([hook("one")])));
    world.mock.on("POST", "/channels/{id}/followers", |_| {
        Reply::json(json!({ "channel_id": "4000", "webhook_id": "10" }))
    });
    let text: TextChannel = world.channel();
    let voice: VoiceChannel = guild.voice_channels().remove(0);
    let stage: StageChannel = guild.stage_channels().remove(0);
    let forum: ForumChannel = guild.forums().remove(0);
    assert_eq!(
        text.create_webhook("a").avatar(*b"\x89PNG\r\n\x1a\nx").await.unwrap().name.as_deref(),
        Some("a")
    );
    voice.create_webhook("b").await.unwrap();
    stage.create_webhook("c").await.unwrap();
    forum.create_webhook("d").reason("why").await.unwrap();
    let sent = world.mock.requests_to("POST", "/channels/{id}/webhooks");
    let paths: Vec<_> = sent.iter().map(|r| r.path.as_str()).collect();
    assert_eq!(paths, [4000, 4001, 4021, 4020].map(|id| format!("/channels/{id}/webhooks")));
    assert!(sent[0].json()["avatar"].as_str().unwrap().starts_with("data:image/png;base64,"));
    for hooks in
        [text.webhooks().await, voice.webhooks().await, stage.webhooks().await, forum.webhooks().await]
    {
        assert_eq!(hooks.unwrap()[0].name.as_deref(), Some("one"));
    }
    let error = text.follow(&text).await.unwrap_err();
    assert_eq!(error.to_string(), "The channel must be a news channel.");
    assert!(world.mock.requests_to("POST", "/channels/{id}/followers").is_empty());
}

#[tokio::test]
async fn deleting_many_messages() {
    let world = common::world(vec![guild()]).await;
    let guild = world.guild();
    let bulk = "/channels/{id}/messages/bulk-delete";
    world.mock.on("POST", bulk, |_| Reply::empty());
    world.mock.on("DELETE", "/channels/{id}/messages/{message}", |_| Reply::empty());
    let recent = discord::utils::time_snowflake(discord::utils::utcnow(), false);
    world.mock.on("GET", "/channels/{id}/messages", move |request| {
        if request.query.contains("before") {
            return Reply::json(json!([]));
        }
        let list: Vec<_> =
            (0..3).map(|n| data::message(recent - n, if n == 1 { "keep" } else { "spam" })).collect();
        Reply::json(json!(list))
    });
    let text: TextChannel = world.channel();
    let voice: VoiceChannel = guild.voice_channels().remove(0);
    let stage: StageChannel = guild.stage_channels().remove(0);
    let thread: Thread = guild.get_thread(THREAD).unwrap();
    text.delete_messages([1u64, 2]).reason("why").await.unwrap();
    voice.delete_messages([1u64, 2, 3]).await.unwrap();
    stage.delete_messages([1u64, 2]).await.unwrap();
    thread.delete_messages([7u64]).await.unwrap();
    let sent = world.mock.requests_to("POST", bulk);
    assert_eq!(sent.len(), 3, "a single message is deleted the normal way");
    assert_eq!(sent[0].json(), json!({ "messages": ["1", "2"] }));
    let single = world.mock.requests_to("DELETE", "/channels/{id}/messages/{message}");
    assert_eq!(single[0].path, "/channels/4030/messages/7");
    let error = text.delete_messages(1..=101u64).await.unwrap_err();
    assert_eq!(error.to_string(), "Can only bulk delete messages up to 100 messages");

    let deleted = text.purge().limit(10).check(|message| message.content == "spam").await.unwrap();
    assert_eq!(deleted.iter().map(|m| m.id).collect::<Vec<_>>(), [recent, recent - 2]);
    assert_eq!(voice.purge().await.unwrap().len(), 3);
    assert_eq!(stage.purge().await.unwrap().len(), 3);
    assert_eq!(thread.purge().await.unwrap().len(), 3);
    let sent = world.mock.requests_to("POST", bulk);
    assert_eq!(sent[3].json(), json!({ "messages": [recent.to_string(), (recent - 2).to_string()] }));
}

#[tokio::test]
async fn stage_instances() {
    let world = common::world(vec![guild()]).await;
    let stage: StageChannel = world.guild().stage_channels().remove(0);
    let instance = json!({ "id": "70", "guild_id": "3000", "channel_id": "4021", "topic": "Talk", "privacy_level": 2,
                           "discoverable_disabled": false });
    let reply = instance.clone();
    world.mock.on("POST", "/stage-instances", move |_| Reply::json(reply.clone()));
    world.mock.on("GET", "/stage-instances/{id}", move |_| Reply::json(instance.clone()));
    let created = stage.create_instance("Talk").send_start_notification(true).reason("why").await.unwrap();
    assert_eq!((created.id, created.topic.as_str()), (70, "Talk"));
    let sent = world.mock.requests_to("POST", "/stage-instances");
    assert_eq!(
        sent[0].json(),
        json!({ "channel_id": "4021", "topic": "Talk", "send_start_notification": true })
    );
    assert_eq!(stage.fetch_instance().await.unwrap().id, 70);
}

#[tokio::test]
async fn thread_and_private_channel_attributes() {
    let mut json = guild();
    json["threads"][0]["owner_id"] = json!("2000");
    json["threads"][0]["total_message_sent"] = json!(12);
    json["threads"][2]["thread_metadata"]["invitable"] = json!(false);
    json["threads"][2]["thread_metadata"]["archiver_id"] = json!("5");
    let world = common::world(vec![json]).await;
    let guild = world.guild();
    let thread: Thread = guild.get_thread(THREAD).unwrap();
    assert_eq!((thread.owner_id, thread.parent_id, thread.member_count), (Some(2000), 4000, 2));
    assert_eq!((thread.message_count, thread.total_message_sent), (3, 12));
    assert_eq!(thread.archive_timestamp.to_rfc3339(), "2024-01-01T00:00:00.004030+00:00");
    assert!(thread.invitable && thread.archiver_id.is_none());
    let secret: Thread = guild.get_thread(4032).unwrap();
    assert!(!secret.invitable && secret.archiver_id == Some(5));
    let me: ThreadMember = thread.me().unwrap();
    assert_eq!(me.joined_at.to_rfc3339(), "2024-01-01T00:00:00+00:00");

    world.mock.on("GET", CHANNEL, |request| {
        let kind = if request.path.ends_with("600") { 1 } else { 3 };
        Reply::json(
            json!({ "id": request.path.rsplit('/').next(), "type": kind, "name": "Pals", "icon": null,
                            "owner_id": "2000", "recipients": [data::user(data::USER_ID, "alice")] }),
        )
    });
    let Channel::DM(dm) = world.bot.fetch_channel(600).await.unwrap() else { panic!("not a DM") };
    let dm: DMChannel = dm;
    assert_eq!((dm.id(), dm.me().id), (600, data::BOT_ID));
    assert_eq!((dm.recipient().unwrap().id, dm.recipients().len()), (data::USER_ID, 1));
    let Channel::Group(group) = world.bot.fetch_channel(601).await.unwrap() else { panic!("not a group") };
    let group: GroupChannel = group;
    assert_eq!((group.id(), group.me().id, group.owner_id), (601, data::BOT_ID, Some(data::USER_ID)));
    assert_eq!((group.name.as_deref(), group.guild()), (Some("Pals"), None));
    assert_eq!(group.jump_url(), "https://discord.com/channels/@me/601");
    assert_eq!(group.created_at(), discord::utils::snowflake_time(601));
    let partial: PartialMessageable = world.bot.get_partial_messageable(700);
    assert_eq!((partial.id(), partial.get_partial_message(3).id), (700, 3));
    assert_eq!(partial.created_at(), discord::utils::snowflake_time(700));
    assert!(matches!(partial.get_partial_message(3).channel, MessageableChannel::Partial(_)));
}

#[tokio::test]
async fn voice_channel_effects() {
    use discord::{VoiceChannelEffect, VoiceChannelEffectAnimation, VoiceChannelSoundEffect};
    let mut world = common::world(vec![guild()]).await;
    let base = json!({ "channel_id": "4001", "guild_id": "3000", "user_id": "2000" });
    let with = |extra: Value| {
        let mut json = base.clone();
        json.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        json
    };
    let emoji =
        with(json!({ "emoji": { "id": null, "name": "🎉" }, "animation_type": 1, "animation_id": 7 }));
    let effect: VoiceChannelEffect =
        world.event::<events::VoiceChannelEffect>("VOICE_CHANNEL_EFFECT_SEND", emoji).await;
    assert!(!effect.is_sound());
    let animation: VoiceChannelEffectAnimation = effect.animation.unwrap();
    assert_eq!((animation.id, animation.type_), (7, discord::VoiceChannelEffectAnimationType::Basic));

    let default = with(json!({ "sound_id": 1, "sound_volume": 0.5 }));
    let effect = world.event::<events::VoiceChannelEffect>("VOICE_CHANNEL_EFFECT_SEND", default).await;
    assert!(effect.is_sound());
    let sound: VoiceChannelSoundEffect = effect.sound.unwrap();
    assert_eq!((sound.id(), sound.volume, sound.created_at()), (1, 0.5, None));
    assert!(sound.is_default());

    let custom = with(json!({ "sound_id": "1106714396018884649", "sound_volume": 1.0 }));
    let effect = world.event::<events::VoiceChannelEffect>("VOICE_CHANNEL_EFFECT_SEND", custom).await;
    let sound = effect.sound.unwrap();
    assert!(!sound.is_default());
    assert_eq!(sound.created_at(), Some(discord::utils::snowflake_time(1106714396018884649)));

    let voice: VoiceChannel = world.guild().voice_channels().remove(0);
    world.mock.on("POST", "/channels/{id}/send-soundboard-sound", |_| Reply::empty());
    world.mock.on("GET", "/soundboard-default-sounds", |_| {
        Reply::json(json!([{ "sound_id": "1", "name": "quack", "volume": 1.0, "emoji_id": null, "emoji_name": "🦆" }]))
    });
    let sounds = world.bot.fetch_soundboard_default_sounds().await.unwrap();
    voice.send_sound(&sounds[0]).await.unwrap();
    let sent = world.mock.requests_to("POST", "/channels/{id}/send-soundboard-sound");
    assert_eq!(
        (sent[0].path.as_str(), sent[0].json()["sound_id"].clone()),
        ("/channels/4001/send-soundboard-sound", json!("1"))
    );
}

#[tokio::test]
async fn overwrites_of_a_channel() {
    use discord::abc::GuildChannel as _;
    use discord::{GuildChannel, OverwriteTarget, PermissionOverwrite};
    let mut payload = guild();
    let everyone = json!({ "id": data::GUILD_ID.to_string(), "type": 0, "allow": "0", "deny": "1024" });
    payload["channels"][0]["permission_overwrites"] = json!([everyone]);
    payload["channels"][1]["permission_overwrites"] = json!([everyone]);
    payload["channels"][2]["permission_overwrites"] = json!([
        { "id": data::ROLE_ID.to_string(), "type": 0, "allow": "2048", "deny": "0" },
        { "id": data::USER_ID.to_string(), "type": 1, "allow": "64", "deny": "1024" },
    ]);
    let world = common::world(vec![payload]).await;
    let channel: GuildChannel = world.guild().get_channel(data::CHANNEL_ID).unwrap();
    let voice: VoiceChannel = world.guild().voice_channels().remove(0);
    assert!(voice.permissions_synced() && !channel.permissions_synced());
    let roles: Vec<Role> = channel.changed_roles();
    assert_eq!(roles.iter().map(|role| role.id).collect::<Vec<_>>(), [data::ROLE_ID]);

    let alice = world.member();
    let overwrite: PermissionOverwrite = channel.overwrites_for(&alice);
    assert_eq!(
        (overwrite.add_reactions, overwrite.read_messages, overwrite.speak),
        (Some(true), Some(false), None)
    );
    let targets: Vec<(OverwriteTarget, PermissionOverwrite)> = channel.overwrites();
    assert_eq!(
        targets.iter().map(|(target, _)| target.id()).collect::<Vec<_>>(),
        [data::ROLE_ID, data::USER_ID]
    );

    const PERMISSIONS: &str = "/channels/{id}/permissions/{target}";
    world.mock.on("PUT", PERMISSIONS, |_| Reply::empty());
    world.mock.on("DELETE", PERMISSIONS, |_| Reply::empty());
    channel.set_permissions(&alice).read_messages(true).send_messages(false).reason("why").await.unwrap();
    let request = world.mock.requests_to("PUT", PERMISSIONS).pop().unwrap();
    assert!(request.path.ends_with("/2000"), "{}", request.path);
    assert_eq!(request.json(), json!({ "id": "2000", "type": 1, "allow": "1024", "deny": "2048" }));
    channel.set_permissions(&alice).overwrite(None).await.unwrap();
    assert_eq!(world.mock.requests_to("DELETE", PERMISSIONS).len(), 1);

    let invite = |code: &str| json!({ "code": code, "type": 0, "guild": null, "channel": null, "uses": 1 });
    world.mock.on("POST", "/channels/{id}/invites", move |_| Reply::json(invite("abc")));
    world.mock.on("GET", "/channels/{id}/invites", move |_| Reply::json(json!([invite("a"), invite("b")])));
    assert_eq!(channel.create_invite().max_uses(5).await.unwrap().code, "abc");
    assert_eq!(world.mock.requests_to("POST", "/channels/{id}/invites")[0].json()["max_uses"], 5);
    assert_eq!(channel.invites().await.unwrap().len(), 2);
}

/// The traits of `discord::abc` work as bounds of a function that takes many types.
#[tokio::test]
async fn traits_as_bounds() {
    use discord::abc::{Messageable, PrivateChannel, Snowflake};
    async fn greet<T: Messageable>(to: &T) {
        to.send("hi").await.unwrap();
    }
    fn age(of: impl Snowflake) -> discord::utils::DateTime {
        of.created_at()
    }
    fn me(channel: &impl PrivateChannel) -> u64 {
        channel.me().id
    }
    let world = common::world(vec![guild()]).await;
    world.mock.on("GET", CHANNEL, |_| {
        Reply::json(json!({ "id": "600", "type": 1, "recipients": [data::user(data::USER_ID, "alice")] }))
    });
    let Channel::DM(dm) = world.bot.fetch_channel(600).await.unwrap() else { panic!("not a DM") };
    greet(&world.channel()).await;
    greet(&dm).await;
    let sent = world.mock.requests_to("POST", "/channels/{id}/messages");
    assert_eq!(
        sent.iter().map(|r| r.path.clone()).collect::<Vec<_>>(),
        ["/channels/4000/messages", "/channels/600/messages"]
    );
    assert_eq!(age(&dm), age(600));
    assert_eq!(me(&dm), data::BOT_ID);
}
