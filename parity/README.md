# API parity

`parity.py` lists every public name in discord.py and says whether this crate has it. It needs Python 3.11+ and nothing else.

```console
cargo doc --no-deps                              # parity.py reads target/doc/discord
python -I parity/parity.py link                  # write parity/api.json
python -I parity/parity.py report                # counts by module, kind and status
python -I parity/parity.py report --missing discord.Member
python -I parity/parity.py check [--strict]      # for CI; --strict also fails on `missing`
python -I parity/parity.py extract               # only refresh the list of names
python -I parity/test_parity.py                  # tests of this tool
```

`link` and `extract` read `reference/discord_py-*/discord`. Without it (in CI) `link` and `check` use the list in `api.json`.
Never edit `api.json` by hand: `check` recomputes it and fails if it differs.
Exit codes: 0 fine, 1 the check failed, 2 an input is wrong (for example a mistake in `overrides.toml`).

## Statuses

| status | meaning |
| --- | --- |
| `done` | the item is in the rustdoc output under the expected path, and a test uses it |
| `renamed` | the same, under the path and for the reason given in `overrides.toml` |
| `not_applicable` | it cannot mean anything in Rust, for the reason given in `overrides.toml` |
| `missing` | anything else; `note` says `no rust item` or `untested` |

## Expected paths

| Python | Rust |
| --- | --- |
| `discord.abc.Messageable.send` | `discord::abc::Messageable::send` (method or public field) |
| `discord.ChannelType.news_thread` | `discord::ChannelType::NewsThread` (variant or associated constant) |
| `discord.Intents.message_content` | `discord::Intents::message_content` |
| `discord.on_raw_reaction_add` | `discord::events::RawReactionAdd` |
| `discord.ext.commands.on_command_error` | `discord::ext::commands::events::CommandError` or `discord::events::CommandError` |
| `discord.Forbidden` | a type `discord::Forbidden`, or a variant `Forbidden` of any error enum |
| `discord.Message.type`, `tasks.loop` | `type_`, `loop_`, or the raw identifier |

- Members inherited from a public class are listed once, under that class. Members of private bases are listed under every public subclass.
- Fields and methods behind `Deref` count, and so do trait methods. Methods of std traits do not, except `Default::default`: `Clone::clone` is not `GuildChannel.clone`.
- An error enum is one whose name ends in `Error` or is the name of a discord.py exception. The attributes of an exception may be fields of the variant or of the type inside it.

## Tests

A test covers `X.y` if its body uses the identifier `y`, and its body or file mentions `X` or a class that inherits from `X`. A class needs a test whose body names it. A function needs its name in the body and its module (`utils`, `commands`) in the body or file. An event needs `on_message`, or the marker type together with `events`. Comments and string literals do not count. Name the test in `[tests]` if this does not find it, for example when a macro is applied outside the test function.

## Overrides

```toml
[renamed."discord.Example.name"]
rust = "discord::Example::other_name"
reason = "Why the Python name cannot be used in Rust."
test = "tests/example.rs::test_name"    # optional

[not_applicable]
"discord.Example" = "What makes this meaningless in Rust."
"discord.Example.*" = "The same for its members; the class itself needs its own line."

[tests]
"discord.Example.name" = "tests/example.rs::test_name"
```

If a class is renamed, its members are looked up under the new path and need no override.
Unknown ids, reasons of fewer than four words and reasons such as "too hard" or "rarely used" are errors.

Overrides can also be split over files in `parity/overrides.d/*.toml`, in the same format.
