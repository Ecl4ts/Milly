# Manual test

About ten minutes. It covers what only a person can do: click, type a slash command, listen.

## Before

1. Use a **test server**. Invite the bot with the scopes `bot` and `applications.commands`, and the permissions
   to send messages, connect and speak.
2. Copy `.env.example` to `.env` and fill in `DISCORD_TOKEN` and `TEST_GUILD_ID`. The bot replaces the commands
   it already has in that server.
3. Run `cargo run --example manual_test --features voice`. It should print `Synced` and `Ready`.

If a command does not show up, reload Discord with Ctrl+R.

## Commands

- [ ] `/options`: typing `an` for the fruit offers Banana and Mango. The amount refuses 11. The answer shows
      what you chose, also with a member and a channel, and only you see it.
- [ ] `/both` says "a slash command". Mentioning the bot, as in `@bot both`, says "a message".
- [ ] `/slow` shows "thinking" and says "Done." after four seconds.
- [ ] Right-click a member, Apps, **Who is this**: their name.
- [ ] Right-click a message of the bot, Apps, **How long**: its length.

## Components

- [ ] `/parts`: **Count** counts up in its own label.
- [ ] **Form** opens a form. A name is required, the story is not. The answer repeats both.
- [ ] Choosing up to three users, and choosing a channel, answers with the names.
- [ ] Leave it alone for 30 seconds: the terminal prints that the view timed out, and a click then fails.
- [ ] `/layout`: a box with a coloured edge, a title, a line and text under it.
- [ ] `/forever`: stop the bot with Ctrl+C, start it again, press the button. It says "Yes."

## Voice

- [ ] Join a voice channel and use `/tone`. You hear a clean tone for five seconds, without gaps. The bot leaves
      and says "Played." The terminal prints a line when you and the bot join and leave.
- [ ] While the tone plays, the voice details in Discord say the call is end-to-end encrypted.

## Connection

- [ ] Turn the network off for a minute and on again. The bot logs a reconnect and `/both` works.
- [ ] Ctrl+C ends the bot at once, and it goes offline.
