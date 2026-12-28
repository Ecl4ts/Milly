//! The server side of the memory benchmark: a gateway that sends the same synthetic guilds, members and
//! messages to whoever connects, then goes quiet. See `bench/README.md`.
//!
//! `bench_server <guilds> <members per guild> <messages>` prints the addresses of the REST API and the gateway,
//! then `sent` when the last event of a connection is out.
//!
//! With a fourth argument it does the soak test instead: for that many minutes, members come and go, messages
//! are sent, edited and deleted, guilds are left and joined, and the connection breaks in every possible way.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use discord_mock::{Gateway, Mock, Reply, data};
use serde_json::{Value, json};

/// A small deterministic generator, so that every run sends identical bytes.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, limit: u64) -> u64 {
        self.next() % limit
    }
    fn hash(&mut self) -> String {
        format!("{:016x}{:016x}", self.next(), self.next())
    }
    fn name(&mut self) -> String {
        const PARTS: [&str; 16] = [
            "al", "be", "chi", "do", "ev", "fa", "gor", "hu", "im", "jo", "ka", "lin", "mo", "ne", "or", "pi",
        ];
        (0..3 + self.below(3)).map(|_| PARTS[self.below(16) as usize]).collect()
    }
}

/// A snowflake from around 2020, unique for each `n`.
fn id(kind: u64, n: u64) -> u64 {
    (((160_000_000_000 + n * 1000) << 22) | (kind << 12)) + n % 4096
}

fn guild(index: u64, members: u64, random: &mut Random) -> Value {
    let guild_id = id(1, index);
    let roles: Vec<u64> = (0..20).map(|n| if n == 0 { guild_id } else { id(2, index * 20 + n) }).collect();
    let role_objects: Vec<_> = roles
        .iter()
        .enumerate()
        .map(|(n, role)| {
            let mut role = data::role(*role, &random.name(), n as i32, random.next() & 0x7FFF_FFFF);
            role["color"] = random.below(0xFF_FFFF).into();
            role
        })
        .collect();
    let channels: Vec<_> = (0..30)
        .map(|n| {
            let mut channel = data::channel(id(3, index * 30 + n), &random.name(), if n % 5 == 4 { 2 } else { 0 });
            channel["guild_id"] = guild_id.to_string().into();
            channel["position"] = n.into();
            if n % 5 == 4 {
                channel["bitrate"] = 64_000.into();
                channel["user_limit"] = 0.into();
            } else {
                channel["topic"] = format!("{} {}", random.name(), random.name()).into();
            }
            let overwrites = roles.iter().take(3).map(|role| {
                json!({ "id": role.to_string(), "type": 0, "allow": random.below(1 << 31).to_string(), "deny": "0" })
            });
            channel["permission_overwrites"] = overwrites.collect();
            channel
        })
        .collect();
    let mut member_objects = Vec::with_capacity(members as usize + 1);
    let mut bot = data::member(data::BOT_ID, "mockbot", &roles[1..2]);
    bot["user"] = data::bot_user();
    member_objects.push(bot);
    for n in 1..members {
        let picks: Vec<u64> = (0..random.below(5)).map(|_| roles[1 + random.below(19) as usize]).collect();
        let name = random.name();
        let mut member = data::member(id(4, index * members + n), &name, &picks);
        member["user"]["global_name"] = if random.below(2) == 0 { random.name().into() } else { Value::Null };
        member["user"]["avatar"] = if random.below(4) != 0 { random.hash().into() } else { Value::Null };
        member["user"]["public_flags"] = (random.below(4) * 64).into();
        member["user"]["avatar_decoration_data"] = Value::Null;
        member["user"]["collectibles"] = Value::Null;
        member["user"]["primary_guild"] = Value::Null;
        member["nick"] = if random.below(5) == 0 { random.name().into() } else { Value::Null };
        member["avatar"] = Value::Null;
        member["banner"] = Value::Null;
        member_objects.push(member);
    }
    let emojis: Vec<_> = (0..20)
        .map(|n| {
            json!({
                "id": id(5, index * 20 + n).to_string(), "name": random.name(), "roles": [], "require_colons": true,
                "managed": false, "animated": n % 4 == 0, "available": true,
            })
        })
        .collect();
    let mut guild = data::guild();
    guild["id"] = guild_id.to_string().into();
    guild["name"] = format!("{} {}", random.name(), random.name()).into();
    guild["icon"] = random.hash().into();
    guild["owner_id"] = id(4, index * members + 1).to_string().into();
    guild["member_count"] = members.into();
    guild["roles"] = role_objects.into();
    guild["channels"] = channels.into();
    guild["members"] = member_objects.into();
    guild["emojis"] = emojis.into();
    guild
}

fn message(n: u64, guilds: u64, members: u64, random: &mut Random) -> Value {
    let index = random.below(guilds);
    let mut message = data::message(id(6, n), &(0..12).map(|_| random.name() + " ").collect::<String>());
    message["guild_id"] = id(1, index).to_string().into();
    message["channel_id"] = id(3, index * 30).to_string().into();
    message["author"] = data::user(id(4, index * members + 1 + random.below(members - 1)), &random.name());
    message
}

/// What the soak test has sent so far, so that later events fit the earlier ones.
struct Soak {
    guilds: u64,
    members: u64,
    random: Random,
    /// The members of each guild, oldest first.
    rosters: Vec<VecDeque<u64>>,
    messages: VecDeque<(u64, u64)>,
    next_id: u64,
}

impl Soak {
    /// READY and all guilds, as after a new IDENTIFY.
    async fn start(&mut self, gateway: &mut Gateway) {
        let ids: Vec<_> = (0..self.guilds).map(|index| json!({ "id": id(1, index).to_string() })).collect();
        gateway.send_ready(&ids).await;
        self.rosters.clear();
        for index in 0..self.guilds {
            self.rosters.push((1..self.members).map(|n| id(4, index * self.members + n)).collect());
            gateway.event("GUILD_CREATE", guild(index, self.members, &mut self.random)).await;
        }
    }

    /// One round of everything that makes a cache grow and shrink.
    async fn churn(&mut self, gateway: &mut Gateway) {
        self.next_id += 1;
        let (n, random) = (self.next_id, &mut self.random);
        let index = random.below(self.guilds);
        let (guild_id, channel_id) = (id(1, index).to_string(), id(3, index * 30).to_string());
        let roster = &mut self.rosters[index as usize];

        let joined = id(7, n);
        let mut member = data::member(joined, &random.name(), &[]);
        member["guild_id"] = guild_id.clone().into();
        gateway.event("GUILD_MEMBER_ADD", member.clone()).await;
        member["nick"] = random.name().into();
        gateway.event("GUILD_MEMBER_UPDATE", member.clone()).await;
        let voice = |channel: Value| {
            json!({
                "guild_id": guild_id, "channel_id": channel, "user_id": joined.to_string(), "session_id": "s",
                "deaf": false, "mute": false, "self_deaf": false, "self_mute": false, "self_video": false,
                "suppress": false, "request_to_speak_timestamp": null, "member": member,
            })
        };
        gateway.event("VOICE_STATE_UPDATE", voice(id(3, index * 30 + 4).to_string().into())).await;
        gateway.event("VOICE_STATE_UPDATE", voice(Value::Null)).await;
        roster.push_back(joined);
        let left = roster.pop_front().expect("a guild has members");
        let user = data::user(left, "gone");
        gateway.event("GUILD_MEMBER_REMOVE", json!({ "guild_id": guild_id, "user": user })).await;

        let author = roster[random.below(roster.len() as u64) as usize];
        let mut message = data::message(id(6, n), &(0..12).map(|_| random.name() + " ").collect::<String>());
        message["guild_id"] = guild_id.clone().into();
        message["channel_id"] = channel_id.clone().into();
        message["author"] = data::user(author, &random.name());
        gateway.event("MESSAGE_CREATE", message.clone()).await;
        message["content"] = random.name().into();
        gateway.event("MESSAGE_UPDATE", message).await;
        let reaction = json!({
            "guild_id": guild_id, "channel_id": channel_id, "message_id": id(6, n).to_string(),
            "user_id": author.to_string(), "emoji": { "id": null, "name": "👍" }, "burst": false, "type": 0,
        });
        gateway.event("MESSAGE_REACTION_ADD", reaction).await;
        self.messages.push_back((n, index));
        if self.messages.len() > 500 {
            let (old, index) = self.messages.pop_front().expect("there are 500");
            let (guild, channel) = (id(1, index).to_string(), id(3, index * 30).to_string());
            let deleted = json!({ "id": id(6, old).to_string(), "guild_id": guild, "channel_id": channel });
            gateway.event("MESSAGE_DELETE", deleted).await;
        }

        if n % 20 == 0 {
            let mut channel = data::channel(id(8, n), &self.random.name(), 0);
            channel["guild_id"] = guild_id.clone().into();
            gateway.event("CHANNEL_CREATE", channel.clone()).await;
            gateway.event("CHANNEL_DELETE", channel).await;
        }
        if n % 100 == 0 {
            gateway.event("GUILD_DELETE", json!({ "id": guild_id })).await;
            self.rosters[index as usize] =
                (1..self.members).map(|n| id(4, index * self.members + n)).collect();
            gateway.event("GUILD_CREATE", guild(index, self.members, &mut self.random)).await;
        }
    }
}

async fn soak(mock: &Mock, guilds: u64, members: u64, minutes: u64) {
    let mut sent = 0;
    mock.on("POST", "/channels/{id}/messages", move |request| {
        sent += 1;
        let channel = request.path.split('/').nth(2).unwrap_or_default();
        Reply::json(data::sent_message(id(9, sent), channel, &request.json()))
    });
    let end = Instant::now() + Duration::from_secs(minutes * 60);
    let mut soak = Soak {
        guilds,
        members,
        random: Random(0x9E37_79B9_7F4A_7C15),
        rosters: Vec::new(),
        messages: VecDeque::new(),
        next_id: 0,
    };
    for connection in 0.. {
        let mut gateway = mock.gateway().await;
        gateway.hello(5_000).await;
        let resumed = match gateway.next().await {
            Some(hello) if hello["op"] == 6 => true,
            Some(_) => false,
            None => continue,
        };
        match resumed {
            true => gateway.event("RESUMED", json!({})).await,
            false => soak.start(&mut gateway).await,
        }
        println!("connection {connection} {}", if resumed { "resumed" } else { "identified" });
        let until = Instant::now() + Duration::from_secs(40);
        while Instant::now() < until {
            soak.churn(&mut gateway).await;
            // Also answers the heartbeats.
            let _ = tokio::time::timeout(Duration::from_millis(50), gateway.next()).await;
        }
        if Instant::now() > end {
            println!("done");
            while gateway.next().await.is_some() {}
            return;
        }
        match connection % 4 {
            0 => gateway.abort(),
            1 => {
                gateway.send(json!({ "op": 7 })).await;
                gateway.wait_closed().await;
            }
            2 => {
                gateway.send(json!({ "op": 9, "d": false })).await;
                gateway.wait_closed().await;
            }
            _ => gateway.close(4000).await,
        }
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let mut args = std::env::args().skip(1).map(|arg| arg.parse::<u64>().expect("a number"));
    let mut next = |default| args.next().unwrap_or(default);
    let (guilds, members, messages, minutes) = (next(1000), next(100), next(5000), next(0));
    let mock = Mock::start().await;
    println!("api {}", mock.api_base());
    println!("gateway {}", mock.gateway_url());
    if minutes > 0 {
        return soak(&mock, guilds, members, minutes).await;
    }
    loop {
        let mut gateway = mock.gateway().await;
        gateway.hello(45_000).await;
        gateway.expect_op(2).await;
        let ids: Vec<_> = (0..guilds).map(|index| json!({ "id": id(1, index).to_string() })).collect();
        gateway.send_ready(&ids).await;
        let mut random = Random(0x9E37_79B9_7F4A_7C15);
        for index in 0..guilds {
            gateway.event("GUILD_CREATE", guild(index, members, &mut random)).await;
        }
        for n in 0..messages {
            gateway.event("MESSAGE_CREATE", message(n, guilds, members, &mut random)).await;
        }
        println!("sent");
        // Keeps acknowledging heartbeats until the client goes away.
        while gateway.next().await.is_some() {}
        println!("closed");
    }
}
