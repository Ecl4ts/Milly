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

## Next, in this order (work on `main`, no parallel branches)

1. Phase 2 remainder: `components.py`, `context_managers.py`; port discord.py's tests for embeds, files, colours,
   permissions and utils; tests for models that have none.
2. Phases 4 to 11 as in the brief: commands, app_commands, ui, tasks, voice, parity sweep, memory, release.

## Known problems

- There is no `.env`, so nothing has been tested against real Discord.
- Voice events reach the cache, but not a voice client, until phase 8.
- MESSAGE_UPDATE does not refresh the components of a view yet; that needs `components.py`.
- `AppCommand` and `AppCommandPermissions` in `src/audit_logs.rs` are stand-ins until `app_commands` exists.
