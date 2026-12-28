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

- The feature `gateway` (on through the default `zlib`; `zstd` and `voice` need it too) holds the WebSocket and
  `Client::{connect, start, run}`. `default-features = false` is the webhooks-only build. The models stay, because
  messages that webhooks return use them.

## Models

- **Handles are snapshots.** discord.py mutates models in place, so a `Guild` you hold changes under you. Public
  fields cannot do that safely in Rust. Here an update puts a new snapshot in the cache; fields on a handle stay as
  they were when you got it, and methods that return collections read the live cache.
- **`user.name`, `user.global_name` and `member.nick` are `CompactString`s**, not `String`s. It is used the same way
  (`==`, `format!`, `&str`), but names of up to 24 bytes need no allocation. That is a tenth of the memory of a
  large bot. `user.name.to_string()` gives a `String`.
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

## Models in use

- Message, reaction and poll handles are snapshots too: `pin()` does not change `message.pinned`, and `edit()` returns
  the new message.
- Time spans are `std::time::Duration`. Snowflake pagination takes an ID, an object or a date (`abc::SnowflakeTime`).
- `clone` and `move` mean something else in Rust, so channels have `clone_channel()` and `move_()`.
- `poll.add_answer("Yes").emoji("👍")`: the keyword argument is a method that changes the answer added last.
- `TeamMember.team_id` replaces `.team`, which would be a reference cycle.
- `start` leaves Ctrl+C and logging alone and `run` handles both, as in discord.py. `run` is awaited because the
  program already has a tokio runtime.
- Keyword arguments of constructors are chained methods on the new object. Where a property has the same name, the
  pair is `get_x()`/`set_x()`. `client.get_partial_messageable(id)` takes `.guild_id(..)` and `.type_(..)`.
- Custom emojis in reactions are matched by ID, because the name can change.
- Comparing roles of different guilds gives `None` (`PartialOrd`) where discord.py raises `RuntimeError`.
- Attributes with several types are enums: `RoleIcon`, `DisplayIcon`, `ResolvedMessage`, `VocalGuildChannel`,
  `OrObject<T>`. `Message.activity` is a struct instead of a dict.
- `default_role()` and `top_role()` always return a role; if @everyone is not cached they build one. `guild.me()` is
  an `Option`.
- Methods with `*args` take an iterator: `add_roles([..])`, `add_tags`, `remove_tags`, `edit_role_positions`.
- `Member::timeout` takes a `Duration`, a date or `None`. `VoiceState.afk` mirrors `suppress`, exactly as in
  discord.py, which reads it from that key.
- `Thread::category()`, `category_id()` and `permissions_for()` return a `Result`, because they fail with
  `ClientException` when the parent channel is not cached.
- `EditMessage.suppress` also exists on `PartialMessage`.
- Response extras are typed: `set_extra(value)` and `extra::<T>()`.

## Webhooks and the shop

- There is no `session` argument. A webhook on its own makes a connection that its clones share. A `Client` that is
  not logged in works as a shared session, through `.client(&client)`, and carries the proxy settings.
- `send` gives `Option<WebhookMessage>`: `None` unless `.wait(true)`.
- Webhooks use the rate limiter of the library instead of a lock per webhook.
- `SyncWebhook` (feature `blocking`) is the same type; requests run with `.call()` instead of `.await`.
- A missing token is always a `ValueError`. `interaction.followup()` is a method. The delay of
  `WebhookMessage::delete` is `.delay(..)`.

## Events and the cache

- `parse_*` functions are in `src/state_events.rs`, under the names they have in discord.py's `state.py`.
- Raw events have `data` as `Arc<Value>`. It is only built when a handler asks for the raw event.
- `user_update` fires once per change, and the new user replaces the old one in every cached guild.
- A message edit keeps the cached value of every field that the payload leaves out.
- For a user who just connected, `before` in `voice_state_update` is a state without a channel.
- `chunk()` and `query_members()` return an error if the shard starts a new session before the answer arrives.
  discord.py waits forever.
- `ready` does not fire once the client was closed.

## Sharding

- `change_presence()` has `.shard_id(..)` on `Client` too, where it does nothing useful with one shard.
- `before_identify_hook(shard_id, initial)` is a `#[bot::event]` function, like `setup_hook`.
- `shard_connect_timeout` also applies to reconnects. `shards()` lists the shards from launch on.
- Ctrl+C sends a proper goodbye to Discord and waits up to 6 seconds for it.

## Components, views and typing

- The component models (`components.py`) are at the crate root, so `discord::Button` is a received button and
  `ui::Button` one that you send. The prelude has `ui::Button`. A component of an unknown type is left out.
- `channel.typing().await?` sends the indicator and gives a guard that repeats it until dropped. This replaces both
  `await channel.typing()` and `async with channel.typing()`.
- The rare parts of a message (poll, thread, call, activity, ...) are in one box that is only there when needed. They
  read as normal fields.
- `Role.members`-style lists read the live cache. `active_threads()` sets `Thread::me`.
- Entitlement requests always send `exclude_deleted`. A voice channel effect that cannot be read is dropped with a
  debug log. A scheduled event update keeps the creator that is already known.
- A view callback locks the state of its view, so two callbacks of one view do not run at once. `self.stop()` works
  inside one; waiting for the same view inside one would never end.
- **Views, layout views and modals** hold a state struct: `View::new(state)`, `LayoutView::new(state)`,
  `Modal::new(state)`. `#[ui::view]` serves the first two, `#[ui::modal]` the last. Items that Python declares as class
  attributes are fields with `#[item(...)]` and `#[derive(ui::Items)]`. A struct without fields to show needs no derive.
- **Items cannot be subclassed.** `Button::new().callback(|interaction| async move { .. })` replaces a button subclass,
  `.callback_with_self(|button, interaction| ..)` also has the button (a captured button would be a reference cycle),
  and `parent = field` on a decorated method replaces methods inside an `ActionRow` or `Container` subclass.
- `Modal` has no default title, so sending one without a title is discord.py's `ValueError`.
- **Setters:** `button.label("x")` is the constructor argument, `get_label()` and `set_label("x")` are the property.
  `TextInput::from_item(&item)` turns an `Item` back into its type, `View::<State>::downcast(&view)` a view.
- **Dynamic items:** a struct that implements `DynamicItem`; the pattern is `TEMPLATE` in `regex` syntax, which has no
  look-around. Removing one view leaves patterns that are still in use alone; discord.py drops them.
- An unset `min_values`/`max_values` of a `FileUpload` or `CheckboxGroup` is left out, where discord.py sends `null`,
  and IDs in `default_values` are strings, as Discord documents them.

## Prefix commands

- **Converters:** the model is the converter. `member: Member` is what `MemberConverter` does, so there are no
  `*Converter` classes. A type of your own implements `Converter`. `clean_content` and `Range` take their options as
  const parameters, so the bounds of a `Range` are whole numbers.
- `Greedy<T>` in a flag struct is `Tuple[T, ...]`. A `FlagConverter` is a struct, so its fields replace iteration.
- **A command and its hooks always take `ctx`.** Methods of a cog that hook into it (`cog_check`, ...) may leave it out.
- **Extensions** are modules with `#[commands::setup]`. A `#[bot::command]` in such a module is registered with the
  bot from the start, because registration happens at link time. Commands that should come and go with the extension
  belong in a cog that `setup` adds.
- **Help:** Rust has no inheritance, so a custom help command names what it extends with `type Parent` and
  `fn parent(&mut self)`, and every method it does not define comes from there. `super().x()` is
  `MinimalHelpCommand::x(self, ..)`. `BaseHelpCommand` is Python's `HelpCommand` class; `HelpCommand` is the trait.
  `filter_commands` takes `sort` but no key. `paginator.add_line(line)?.empty(true)` is `add_line(line, empty=True)`.
- A command named `help` clashes with the built-in one only when the bot starts, so
  `Bot::new(..).help_command(None)` still makes room for it.
- `remove_cog` takes only the name: application commands of the cog are removed from every guild they were added to.
  `remove_listener` takes the ID that `add_listener` returned.
- `Object` has no `type`; use the model itself where the type matters.

## Application commands

- **Attributes** are told apart by their path (`app_commands::...`, `bot::tree::...`). `#[describe]`, `#[rename]`,
  `#[choices]`, `#[autocomplete]` and `#[default]` can also sit on the parameter itself. Doc comments are read for
  descriptions, in Google, Sphinx and NumPy style as in discord.py.
- **Groups:** a class cannot be subclassed, so a group is a `Group` value. In a cog it is a method without parameters
  that returns the `Group`, and `parent = that_method` refers to it.
- `CommandTree` methods with keyword arguments are awaited. `copy_global_to` has none and is a plain call. There is one
  tree per client, so `tree_cls` is replaced by `tree.set_interaction_check` and `#[bot::tree::error]`.
- `override=True` is `.override_(true)` on the tree and `replace_command` on a group. Commands are listed by name.
- `Group` getters are `get_*`, because the plain names are its chainable setters.
- `default_member_permissions` is sent as a string, as Discord documents; discord.py sends an integer.
- An autocomplete callback gets the text typed so far as a `String`, also for numbers. Checks cannot be put on it.
- **Enums:** `#[derive(app_commands::Enum)]` is Python's `enum.Enum`, `#[derive(app_commands::Union)]` is `Union`.
  `commands::Union` and `commands::Literal` work in slash commands too.
- `AppCommandContext` and `AppInstallationType` have no unset state, so their `merge` can only add. The attributes on
  commands do tell unset from false.
- The HTTP session is type-erased, because its real type made rustc overflow while proving that commands are `Send`.

## Hybrid commands

- They are ordinary `Command`s with `is_hybrid()`, `app_command()` and `fallback()`, not separate types.
- The `parent` of a slash command can be the function of a hybrid group, in place of `@group.app_command.command()`.
  A `parent` that is not a command is an error when the bot starts, because the macro cannot see it.
- `hybrid_group` always has `invoke_without_command`, as in discord.py, and so does not accept the argument.
- A type with both `Converter` and `Transformer` is a text option unless both came from a derive.
- Flags become options, whose values go back through the flag parser as text. An attachment cannot be one. A member who
  came with the interaction is found even if not cached.
- A context default (`Author`, ...) is only used by the prefix side when the option was left out, as in discord.py.
- What `ctx.send` answers to an interaction is edited and deleted with the token of the interaction.

## Tasks

- `#[tasks::loop_(..)]` leaves the function as it is. Its loop is found by the function's type, so `heartbeat.start(bot)`
  works on the function itself, and there is one loop per function in the program. `heartbeat(bot).await` runs the body
  once. In a cog the loop is what the method returns: `self.printer().start()`; it exists once the cog was added to a bot.
- `start` panics when the loop is already running, where discord.py raises `RuntimeError`: it is a mistake in the code,
  and `start` returns the task.
- `before_loop`, `after_loop` and `error` get as many of the loop's first arguments as they ask for.
- `datetime.time` is `tasks::Time`, with `.tz(zone)`. With several time zones the earliest next time counts;
  discord.py compares the times without their zones and can pick a later one.
- Exception types are Rust error types: `add_exception_type::<std::io::Error>()`.
- A loop whose options are only known at run time is `tasks::loop_().seconds(5).coro(function)?`.

## Voice

- The `voice` feature compiles libopus in, so there is no `opus.load_opus`. It is not a default feature because it needs
  CMake and a C compiler.
- discord.py 2.7.1 is written for davey 0.1. In davey 0.2 processing a commit or welcome no longer switches the keys:
  the transition is prepared, and executed when op 22 arrives (at once for transition 0). A commit that davey ignores
  because there is no group yet is not answered.
- DAVE epoch messages are handled even if there is no session yet.
- After close code 4015 the websocket is resumed directly and is ready with RESUMED. discord.py waits for voice
  updates that Discord does not send in this case. If the resume fails, a full reconnect follows.
- Any error while reconnecting is retried, not only a timeout. After five attempts the last error is returned.
- `disconnect` cancels a connection attempt that is still running.
- Voice updates are handled one after the other by a single task.
- `play(source)` is awaited, and FFmpeg starts there instead of in the constructor of the source, so a missing FFmpeg is
  an error of `play`. Playing while another source is paused stops that source.
- `pipe=True` is `FFmpegInput::Pipe(reader)`.
- `Guild::voice_client()` and `Client::voice_clients()` give `VoiceClient`s. A connection made with `cls` is found with
  `guild.voice_protocol::<T>()`, because Rust needs to know the type.
- A probed bitrate is at least 512 kbit/s. That looks like a mistake in discord.py (`max` for `min`) but is kept.
- An argument that is an unknown name makes the member converter ask Discord and wait up to 30 seconds, as in
  discord.py. The mock does not answer such queries, so tests of converters use names that exist.

## Bugs of discord.py that are not copied

- `MessageApplication.icon` and `cover`: discord.py builds `app-icons/{id}/icon.png` and `app-icons/{id}/cover_image.png`,
  which are always 404. The real address has the hash (checked against the CDN on 2026-12-27), so ours does too.
- `HelpCommand.remove_mentions`: a wrong lookup makes discord.py replace every mention with `@invalid`. Ours gives
  `@deleted-user` and `@deleted-role`, as that code meant to.
