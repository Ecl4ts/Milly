# Contributing

The goal is a library in which a discord.py user can guess everything. `CLAUDE.md` describes the architecture and the
translation rules, `DECISIONS.md` the reasons for what is unusual.

## Before you change something

Read how discord.py 2.7.1 does it and do the same. If Rust makes that impossible, take the closest option and write it
down in `DECISIONS.md`, and in `MIGRATING.md` if users notice it. Do not copy code from other Discord libraries.

## Checks

All of these must pass, on stable Rust. `voice` needs CMake and a C compiler.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo doc --no-deps --all-features   # parity.py reads its output
python -I parity/parity.py check
```

- `parity/api.json` lists every public name of discord.py. Something counts as done when it has a Rust path and a test
  that uses it. `parity.py report` shows the totals.
- Integration tests run a bot against the fake Discord in `mock/`. `tests/slice.rs` is a good first read.
- An error message of a macro gets a case in `tests/ui/`. After an intended change, run `TRYBUILD=overwrite cargo test
  --test compile_fail` and read the diff.

## Live tests

They are off by default. Copy `.env.example` to `.env`, fill in a bot token and the IDs of a **test** server, and run:

```sh
cargo test --all-features --test live -- --ignored --test-threads=1
```

They only touch that server, prefix what they create with `dpyrs-test-` and delete only things with that prefix.
`MANUAL_TEST.md` covers what needs a person to click. Never commit a token.

## Memory

`python bench/run.py` compares the memory use with discord.py's; `--soak 60` looks for leaks. See `bench/README.md`.
