# Decisions

Where the port had to choose, and why. Newest sections last.

## Versions and names

- **discord.py 2.7.1** is the newest stable version on PyPI (checked 2026-12-26) and is what is ported.
- **Package name (working):** `discordpy-rs`, with `discordpy-rs-macros` for the macros. The import name is
  `discord`. The owner picks the final name; it appears in `Cargo.toml`, `macros/Cargo.toml`, `src/lib.rs`-level
  imports of the macro crate and the README. Free on crates.io on the same day: `rapcord`, `discord-py-rs`,
  `discordpy`, `discord-py`, `discord-dpy`, `dpy-rs`, `discord-port`.
- **Rust:** edition 2024, stable. The minimum supported version is recorded in `Cargo.toml`.

## Dependencies

- `reqwest` for HTTP, `tokio-tungstenite` for WebSockets, `rustls` with `aws-lc-rs` for TLS (rustls marks its
  `ring` provider as deprecated) and the operating system's certificates, as Python uses.
- `log` and not `tracing`: it is what Python's `logging` maps to, and `tracing` users can bridge it.
- `chrono` for times, `inventory` for decorators that register themselves.

## Models

- **Handles are snapshots.** discord.py mutates models in place, so a `Guild` you hold changes under you. Public
  fields cannot do that safely in Rust. Here an update puts a new snapshot in the cache; fields on a handle stay as
  they were when you got it, and methods that return collections read the live cache.
- **`message.author` is `MemberOrUser`** (discord.py: `Union[Member, User]`), `message.channel` is
  `MessageableChannel`, `get_channel` returns `Channel`. These enums dereference to what all variants share, so
  `message.author.name` and `message.channel.id` work without matching.
- **Flags are structs of `bool` fields**, so `intents.message_content = true` works. Names that stand for several
  bits, such as `Intents.messages`, cannot be fields; they are `get_messages()`, `set_messages(..)` and the chained
  `messages(..)`.
- **Unknown enum values** become `Other(raw)`. The variant is not called `Unknown` because several discord.py enums
  have a member with that name.
- **`Client.user()` returns the user, not an `Option`**, because the brief's example prints it. It panics before login;
  `try_user()` returns an `Option`.
- **Embeds:** `add_field(name, value)` is inline by default; `.inline(false)` after it changes that field.
  `set_footer` and `set_author` take text or an `EmbedFooter`/`EmbedAuthor` with the other arguments.

## Errors

- `discord::Error` can wrap any error, like a Python exception, so `?` works on everything in a command. The price is
  that it does not implement `std::error::Error` itself (the same trade-off as `anyhow::Error`); it converts into
  `Box<dyn std::error::Error + Send + Sync>`.
- Subclasses of `BadArgument`, `CheckFailure` and `ArgumentParsingError` are variants of enums with those names, so
  `CommandError::BadArgument(_)` matches all of them, as `except BadArgument` does. `UserInputError` would add a second
  level that the brief's example does not have, so it is `error.is_user_input_error()`.

## Handlers

- Event handlers get the bot as a parameter instead of using a global. Parameters are matched to the event's
  arguments by the names in discord.py's documentation, then by position; unused ones can be left out.
- Events are types (`events::Message`) so that `wait_for` knows what it returns.
- Tasks in a cog are started with `self.printer().start()`: a method cannot be both a value and callable.

## HTTP

- When a bucket is exhausted, discord.py makes the request that used the last token wait for the reset before it
  returns its response. Here that wait runs in the background; later requests wait just as long.
- Logs name the route template, not the URL, because webhook and interaction URLs contain tokens.
- The presence in IDENTIFY uses the documented `activities` list. discord.py sends the older `game` key.
  Not yet checked against real Discord.

## Models

- Message, reaction and poll handles are snapshots too: `pin()` does not change `message.pinned`, and `edit()` returns
  the new message.
- Time spans are `std::time::Duration`. Snowflake pagination takes an ID, an object or a date (`abc::SnowflakeTime`).
- `clone` and `move` mean something else in Rust, so channels have `clone_channel()` and `move_()`.
- `poll.add_answer("Yes").emoji("👍")`: the keyword argument is a method that changes the answer added last.
- `TeamMember.team_id` replaces `.team`, which would be a reference cycle.
- `start` leaves Ctrl+C and logging alone and `run` handles both, as in discord.py. `run` is awaited because the
  program already has a tokio runtime.
