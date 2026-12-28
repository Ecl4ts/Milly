# Memory benchmark

`python bench/run.py` feeds the same synthetic events to this library and to discord.py 2.7.1 and compares their memory.

- `bench_server` (in `mock/`) is a fake Discord server in a process of its own. It sends READY, 1,000 `GUILD_CREATE`
  events with 100 members, 20 roles, 30 channels and 20 emojis each, and 5,000 messages. The data comes from a fixed
  seed, so both sides receive identical bytes, over a real WebSocket with compression.
- `client.rs` and `client.py` are the smallest programs that connect with the members intent and wait. Neither has
  handlers, so what is measured is the library and its cache.
- Both processes are measured from outside in the same way. On Windows that is the commit charge ("private bytes"),
  because the working set of an idle process shrinks at random. On Linux it is the resident set.
- **Peak** is the maximum since the process started; **settled** is the value ten seconds after the last event.

## Results

Windows 11, Python 3.14.10, discord.py 2.7.1, 2026-12-28. Peak and settled were equal in every run.

| Guilds | Members | Messages | This library | discord.py | Share |
|---|---|---|---|---|---|
| 1,000 | 100,000 | 5,000 | 55.2 MB | 168.8 MB | 33% |
| 1,000 | 2,000 | 1 | 22.1 MB | 77.4 MB | 29% |
| 50 | 5,000 | 1,000 | 5.2 MB | 46.7 MB | 11% |


## Soak test

`python bench/run.py --soak 60` runs only this library for an hour while members come and go, messages arrive and the
server drops the connection about every 40 seconds. It fails if memory in the last quarter is more than 5% above the third.

Result with 100 guilds, 2026-12-28, 87 reconnects, some resumed and some with a new session:

| Quarter of an hour | Median | Lowest | Highest |
|---|---|---|---|
| 1 | 8.6 MB | 6.7 MB | 9.4 MB |
| 2 | 9.1 MB | 7.6 MB | 9.3 MB |
| 3 | 9.1 MB | 7.1 MB | 9.6 MB |
| 4 | 9.1 MB | 6.9 MB | 9.7 MB |
