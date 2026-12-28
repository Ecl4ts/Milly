# Progress

For whoever continues this work. `CLAUDE.md` has the rules and the architecture.

## Done

- **Phase 1, foundation:** workspace, macros (`event`, `listen`, `command`, `error`), HTTP core with rate limits,
  gateway with resume and compression, cache core, mock server, parity tool, CI config. `examples/ping.rs` is the
  first target example, unchanged. `tests/slice.rs` runs it against the mock server.

- **Models and their requests:** messages, polls, reactions, emojis, stickers, invites, audit logs, automod,
  onboarding, templates, integrations, scheduled events, stages, soundboard, teams, channel editing and creation,
  presences. Many of these have parsing tests only; the parity report lists what is untested.
- **ui core:** interactions, `View`, `Button`, the view store.
- **Requests:** guild, member, role, channel, thread, user, client, webhooks (async and blocking), SKUs, entitlements.
- **Phase 3, gateway:** every event with its cache update, member chunking and queries, sharding with
  `AutoShardedClient` and `AutoShardedBot`. Tests: `tests/events.rs`, `tests/shards.rs`.
- **Component models**, typing, history and pins. `tests/values.rs` is generated from discord.py's source and checks
  every enum value, flag and permission.

- **Phase 4, prefix commands:** commands, groups, cogs, checks, cooldowns, converters, flags, extensions, help. Tests:
  `tests/{commands,converters,flags,help}.rs`; `tests/data/help.json` is the output of discord.py itself.
- **Phase 5, application commands:** the tree, slash commands, context menus, groups, checks, transformers,
  autocomplete, translation, and hybrid commands. Tests: `tests/{app_commands,hybrid}.rs`, `tests/ui/`.
- **Phase 6, ui:** every select, layout views and their items, modals and their inputs, dynamic items, persistent
  views, refresh on MESSAGE_UPDATE. Tests: `tests/{views,ui}.rs`; expected payloads come from discord.py itself.
- **Phase 7, tasks and extensions:** loops of functions and cogs with their hooks. Tests: `tests/tasks.rs`.
- **Phase 8, voice:** voice gateway v8, UDP, both encryption modes, DAVE, resuming and moving, players, FFmpeg and Opus.
  Tests: `tests/voice.rs` (a fake voice server and a second DAVE member), `tests/ffmpeg.rs` (a fake FFmpeg). A real
  voice channel accepted the connection and three seconds of audio (see below); no real FFmpeg yet.

- **Phase 9, parity sweep:** nothing is `missing` in the manifest. `DIFFERENCES.md` lists every renamed or left out item.
- **Phase 10, memory:** 55.2 MB against 168.8 MB of discord.py (33%) with 1,000 guilds and 100,000 members. See
  `bench/README.md`. In a one-hour soak test with 87 reconnects it levels off at 9.1 MB.
- **Phase 11, release:** `README.md`, `MIGRATING.md`, `CHANGELOG.md`, `CONTRIBUTING.md`, CI, live tests (`tests/live.rs`),
  a bot for testing by hand (`examples/manual_test.rs` with `MANUAL_TEST.md`), the webhooks-only build.

## Next

1. Go through `MANUAL_TEST.md`: clicking, typing commands, hearing the audio, losing the network.
2. Run `live_voice` with a second bot (`DISCORD_TOKEN_2`), so that a real encryption group has two members.

## Known problems

- `tests/live.rs` passed against real Discord on 2026-12-28, both `live` and `live_voice`. The bot was alone in the
  voice channel, so nobody has heard the audio and encryption between two members is only tested on the fake server.
- Interactions (slash commands, buttons, forms) have not been used by a person on real Discord yet.
