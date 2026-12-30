# Changelog

This project follows [Semantic Versioning](https://semver.org). Before 1.0, a minor version may break code.

## 0.1.1 (2026-12-30)

The project is called Milly everywhere, also in the README. The code works the same as in 0.1.0.

## 0.1.0 (2026-12-30)

First version: a port of discord.py 2.7.1. [MIGRATING.md](MIGRATING.md) lists what differs.

- Memory: 55 MB with 1,000 guilds and 100,000 members, where discord.py needs 169 MB ([how it was measured](bench/README.md)).
- `default-features = false` gives a build for webhooks and REST requests only.
