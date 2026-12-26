# Progress

For whoever continues this work. `CLAUDE.md` has the rules and the architecture.

## Done

- **Phase 1, foundation:** workspace, macros (`event`, `listen`, `command`, `error`), HTTP core with rate limits,
  gateway with resume and compression, cache core, mock server, parity tool, CI config. `examples/ping.rs` is the
  first target example, unchanged. `tests/slice.rs` runs it against the mock server.

## Next

Phases overlap, because many parts are independent. Wave 1 runs in parallel, one git worktree and branch each
(`.claude/worktrees/`, `git worktree list`); merge each into `main` when it is finished:

| Part | Files |
|---|---|
| messages | message, abc (Messageable), embeds, colour, emoji, sticker, reaction, poll, components |
| guild | guild, member, role, user, activity, presences |
| channels | channel, threads, guild_channel, permissions_for |
| admin | audit_logs, automod, onboarding, welcome_screen, template, integrations |
| extras | invite, widget, scheduled_event, stage_instance, soundboard, appinfo, team, sku, subscription |
| webhooks | webhook/, utils, asset, file, client options and fetch methods |
| commands-core | ext/commands core, bot, cog, context, cooldowns, checks and their macros |
| converters | ext/commands converter, parameters, flags, derives |
| tasks | ext/tasks and its macros |
| voice | opus, player, voice client/state/gateway, DAVE, fake voice server |

Wave 2, after the merge: gateway events and cache (phase 3), interactions and app_commands with hybrid commands
(phase 5), ui (phase 6), help commands. Then the parity sweep, memory work and release preparation.

## Known problems

- `src/lib.rs` allows dead code until every module that uses the foundation exists. Remove that by the end of phase 3.
- There is no `.env`, so nothing has been tested against real Discord.
