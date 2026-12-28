# Discord.rs

A Rust library for writing Discord bots that feels like [discord.py](https://github.com/Rapptz/discord.py). If you know
discord.py, you can guess the Rust version of almost anything: the names, the structure and the behaviour are the same.

It is a port of discord.py 2.7.1, written from scratch in Rust, and covers all of it: the gateway and REST API, prefix
commands, slash commands, views and modals, background tasks, webhooks, sharding and voice (sending audio).

**Status:** new. It passes its tests on a real Discord server, but no real bot has relied on it yet, so try yours on a test
server first.

## Quickstart

```sh
cargo new my-bot && cd my-bot
cargo add milly
cargo add tokio --features macros,rt-multi-thread
```

Put this in `src/main.rs`:

```rust,no_run
use discord::prelude::*;

#[bot::event]
async fn on_ready(bot: Bot) {
    println!("Logged in as {}", bot.user());
}

/// Replies with pong.
#[bot::command]
async fn ping(ctx: Context, #[default(1)] times: i64) {
    ctx.send("Pong! ".repeat(times.clamp(1, 5) as usize)).await?;
}

/// Says hello.
#[bot::tree::command]
async fn hello(interaction: Interaction, #[describe("Who to greet")] member: Option<Member>) {
    let user = member.map_or(interaction.user.mention(), |member| member.mention());
    interaction.response.send_message(format!("Hello, {user}!")).ephemeral(true).await?;
}

#[bot::event]
async fn setup_hook(bot: Bot) {
    bot.tree().sync().await?;
}

#[tokio::main]
async fn main() -> discord::Result<()> {
    let mut intents = Intents::default();
    intents.message_content = true;

    let bot = commands::Bot::new("!", intents);
    bot.run(std::env::var("DISCORD_TOKEN")?).await
}
```

1. Create an application at <https://discord.com/developers/applications>, copy the token from the *Bot* page and turn
   on the *Message Content* intent there.
2. Invite it with the scopes `bot` and `applications.commands` (*OAuth2* page).
3. Set `DISCORD_TOKEN` and `cargo run`. Say `!ping 3`, or use `/hello`.

Commands need no registration: the attribute does it, like a decorator.

## Where to go next

- Coming from Python? [MIGRATING.md](MIGRATING.md) shows both languages side by side and lists every difference.
- The [examples](examples) are ports of discord.py's own.
- The API documentation is on [docs.rs](https://docs.rs/milly). The crate is called `milly` and imported as `discord`.

## Features

| Feature | Default | What it adds |
|---|---|---|
| `gateway` | yes, through `zlib` | Running a bot. Without it only webhooks and REST requests are left, with fewer dependencies. |
| `zlib` | yes | Gateway compression with zlib |
| `zstd` | no | Gateway compression with zstd. Needs a C compiler. |
| `voice` | no | Voice connections, players and end-to-end encryption. Needs CMake and a C compiler; FFmpeg at run time for most sources. |
| `blocking` | no | `SyncWebhook`, for programs without async code |

For a program that only sends webhooks, use `default-features = false`.

Rust 1.88 or newer. Linux, macOS and Windows.

## What it does not do

- Receive audio. discord.py cannot either.
- Load code that was not compiled in. `load_extension` works on modules of your program.

## Licence

MIT. This is a port of discord.py, whose notice is in [LICENSE](LICENSE). It is not affiliated with Discord or with the
authors of discord.py.
