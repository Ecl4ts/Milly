# Progress

For whoever continues this work. `CLAUDE.md` has the rules and the architecture.

## Done

- **Phase 1, foundation:** workspace, macros (`event`, `listen`, `command`, `error`), HTTP core with rate limits,
  gateway with resume and compression, cache core, mock server, parity tool, CI config. `examples/ping.rs` is the
  first target example, unchanged. `tests/slice.rs` runs it against the mock server.

## Next

- Phase 2 (HTTP and models), then the rest in the order of the brief.

## Known problems

- `src/lib.rs` allows dead code until every module that uses the foundation exists. Remove that by the end of phase 3.
- There is no `.env`, so nothing has been tested against real Discord.
