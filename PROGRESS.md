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

## Next, in this order (work on `main`, no parallel branches)

1. Phase 2 remainder: `components.py`, remaining guild/member/role/user/channel/thread methods, webhooks, widget,
   SKUs and entitlements, client fetch methods; request tests for the untested models.
2. Phase 3: every gateway event, cache updates, member chunking, `AutoShardedClient`.
3. Phases 4 to 11 as in the brief: commands, app_commands, ui, tasks, voice, parity sweep, memory, release.

## Known problems

- `src/lib.rs` allows dead code until every module that uses the foundation exists. Remove that by the end of phase 3.
- There is no `.env`, so nothing has been tested against real Discord.
