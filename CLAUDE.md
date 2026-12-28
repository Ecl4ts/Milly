# Discord.rs: a Rust port of discord.py

A Rust library for Discord bots that feels as close to discord.py as valid Rust allows: someone who
knows discord.py should be able to guess the Rust version of almost anything and be right. It will be
published, so it needs full docs, examples and tests.

Read `PROGRESS.md` first (state of the work), then `DECISIONS.md` (why things are the way they are).

## Priorities, in order (the higher one wins)

1. **Correctness**: it works against real Discord.
2. **Closeness to discord.py** in names, structure and behaviour.
3. **Low memory use.**
4. Speed, compile time and everything else.

## Rules from the owner

- Work through all phases without stopping for approval. Stop only when truly blocked.
- When something is ambiguous, do what discord.py does. If Rust makes that impossible, pick the
  closest option and record it in `DECISIONS.md`.
- Keep `PROGRESS.md` current. Commit at every working checkpoint. Never push, create a remote or run
  `cargo publish` (only `--dry-run`).
- Never leave `todo!()`, `unimplemented!()`, stubs or silently skipped features. Unfinished work must
  be visible in the parity manifest and `PROGRESS.md`.
- Never weaken a test, benchmark or parity rule to make it pass.
- **Read the discord.py source before porting a feature**; do not work from memory. It is in the
  git-ignored `reference/` (see below). Discord's docs (https://docs.discord.com/developers) define
  the wire protocol; if they disagree with discord.py, test against real Discord and record the answer.
- MIT licensed with discord.py's notice. Do not copy code from other Discord libraries. No serenity,
  poise, twilight, songbird or any other Discord crate, and not the AGPL crate `dave`. `davey` is allowed.
  General-purpose crates are fine if maintained; turn off default features that are not needed.
- Target syntax is fixed by the examples in `examples/` and `tests/` (from the brief). It must be valid
  Rust that rust-analyzer understands; no Python-like language inside macros.
- Unknown enum values and new JSON fields must never crash the bot or drop an event.
- One panicking or failing handler must not stop others. Unhandled errors go through `on_error` or
  `on_command_error` with discord.py's default logging.
- No `unwrap`/`expect` on anything from the network or the user. No `unsafe` without a comment saying
  why it is sound. Never log a token; hide it in `Debug` output.
- Models are cheap shared handles. Snowflakes are `u64`, stored flags are integers. Cache only what the
  intents need. Do not keep raw JSON. Bound every queue. Target: a third of discord.py's memory.
- Every public item has rustdoc (`#![deny(missing_docs)]`).
- After each phase these must be clean: `cargo fmt --check`,
  `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test`, `python parity/parity.py check`.
- `not_applicable` in the parity manifest needs a specific reason. "Too hard" and "rarely used" are not
  reasons. The project is done only when nothing is `missing`.
- Live tests are opt-in, read `.env`, only touch `TEST_GUILD_ID`, prefix everything they create, delete
  only things with that prefix, and never kick, ban or message real people. Never print a token.
- Out of scope: receiving voice, and loading new code at run time (`load_extension` works on extensions
  that are compiled in).

## Reference material (git-ignored `reference/`)

- `reference/discord_py-2.7.1/`: the PyPI sdist, the source of truth. 2.7.1 is the newest stable version.
- `reference/repo/`: the GitHub tag v2.7.1; the same `discord/` plus `docs/` and `examples/`.
- To restore: `pip download --no-binary :all: --no-deps discord.py==2.7.1`, and the v2.7.1 GitHub tarball.

## Translation rules

| discord.py | Rust |
|---|---|
| `@bot.command()`, `@bot.event`, `@tree.command()` | `#[bot::command]`, `#[bot::event]`, `#[bot::tree::command]` |
| Positional argument | Function argument |
| Required keyword-only argument | Function argument, in the order of the Python signature |
| Optional keyword argument | Chained method with the same name, then `.await?` |
| Default argument of a command | `#[default(...)]` on the parameter |
| `Optional[T]`, `Greedy[T]`, `*, text`, `*args` | `Option<T>`, `Greedy<T>`, `#[rest]`, `Vec<T>` |
| `Union`, `Literal`, `FlagConverter` | Derive macros on enums and structs |
| Stored attribute | Public field |
| Computed property | Method with the same name |
| Property with a setter | Method `x()` plus `set_x(value)`, or a public field if it is plain data |
| `None` | `Option` |
| Exception class | Error type or variant with the same name |
| Subclass hook (`setup_hook`, `cog_check`, `on_timeout`, ...) | Trait method with the same name and default |
| `async for x in it` | awaiting the builder gives a `Vec`; `.stream()` gives an `AsyncIterator` |
| `isinstance(x, C)` | `match` on the enum, or `as_member()`-style helpers |
| `str(x)` | `Display` |
| `x in container`, `len`, `iter` | `contains`, `len`, `iter` |
| `==`/`hash` on models | by ID |

Names stay as in discord.py. Python/Rust keywords get a trailing underscore (`type_`, `loop_`).
Every `colour` also exists as `color`. Enum members are CamelCase.

## Architecture

- **Cached data is plain data; handles add the connection.** `RoleData` (in the cache as `Arc<RoleData>`)
  has public fields and no link to the connection, so the cache has no reference cycles. `Role { pub guild:
  Guild, data: Arc<RoleData> }` is what users see; it `Deref`s to the data (`role.name`). Handles are built
  on demand (`guild.role(&data)`, `User::new(state, data)`, `Message::new(state, channel, data)`).
- Handles are **snapshots**: an update replaces the `Arc` in the cache. `before`/`after` in events are the old
  and new snapshot. Collections (`guild.members()`) read the live `GuildStore`, which all handles of a
  guild share. Things that change constantly, such as `last_message_id`, are atomics behind a method.
- An attribute that yields another live model is a **field** if it is on the handle (`message.author`,
  `.channel`, `.guild`, `member.guild`, `interaction.user`), otherwise a **method** with the same name.
- `handle!(Role => RoleData)` implements `Deref`, `PartialEq`/`Hash` by ID and `abc::Snowflake`.
- `State` (`Arc<ConnectionState>`, `src/state.rs`) owns the HTTP client, cache, dispatcher and shards.
  `Client` is a thin handle on it; `commands::Bot` is a `Client` plus `Arc<BotInner>` and `Deref`s to it.
- **Requests**: `builder!` in `src/macros.rs` declares a builder whose methods are the keyword arguments
  and which runs when awaited; write `async fn run(self) -> Result<Output>` for it. Use `[nullable]` for
  arguments where `None` clears the value. There is no separate layer of route functions: the builder's
  `run` calls `state.http.request(route!(PATCH "/guilds/{guild_id}", guild_id = id).body(json).reason(r))`
  (`.execute(...)` when the response does not matter). `JsonMap::opt` leaves out what was not given.
- **Parsing**: payload structs derive `Deserialize` with the helpers in `src/internal.rs`: `id`, `opt_id`,
  `ids`, `bits`, `nullable`, `lenient` (drops broken list entries), `lenient_opt`. `lenient*` need JSON text,
  not a `Value`. To read an object in several ways, parse its text several times (`&RawValue`) instead of
  using `#[serde(flatten)]`, which buffers. Be generous with `#[serde(default)]`.
- **Enums** use `int_enum!`/`str_enum!` (unknown values become `Other(raw)`), **flags** use `flags!` (public
  `bool` fields; models store the integer and have a method that builds the flags struct).
- **Errors**: `discord::Error` accepts any `std::error::Error` through `?`. Use `Error::client/value/type_`
  for `ClientException/ValueError/TypeError`, with discord.py's message text.
- **Events** are marker types in `src/events.rs` with `Args`; `state.dispatch::<events::X>(args)`.
- **Macros** (`macros/`): functions stay ordinary functions. Each attribute leaves an `inventory` registration
  (`src/registry.rs`) that finds the function by `TypeId`. Generated paths start with `::discord::`.
  A mistake must give one clear error on the user's own line: add a case to `tests/ui/`.
- Locks are `internal::{RwLock, Mutex}` (std, poison-free). Never hold one across `.await` or while calling
  user code, and never lock the same store twice in one expression.

## Tests

- Unit tests sit in the module. Integration tests use the `discord-mock` crate (`mock/`): `Mock::start()`,
  `mock.on(method, "/channels/{id}/messages", |req| Reply::json(..))`, `mock.session(vec![data::guild()])`,
  `gateway.event("NAME", json)`, `mock.expect(..)`. See `tests/slice.rs`.
- The parity tool counts something as `done` when it has a Rust path **and** a test that uses it, so name the
  type and the method in the test. Test real behaviour (the request sent, the value parsed), not existence.
- Port discord.py's own tests (`reference/repo/tests`) where they apply.
- Shared helpers for bots under test are in `tests/common/mod.rs`.

## Style

Comments say why, not what. Rustdoc explains behaviour in plain English, for someone who writes bots;
mention differences from discord.py where they matter. Short examples in docs must compile. British
spelling in names only where discord.py has it. No filler, no "this method does X" restating the name.

## This machine

- `cargo fmt`/`clippy` need `RUSTUP_TOOLCHAIN="C:/Program Files/Rust stable MSVC 1.100"`.
- It has under 8 GB of RAM: `CARGO_BUILD_JOBS=4`, one cargo command at a time.
- CMake for the `voice` feature: see `DECISIONS.md`.
