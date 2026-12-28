# Migrating from discord.py

Each pair shows discord.py first and this library second. All Rust code on this page is compiled by the test suite.

- [The rules](#the-rules)
- [A bot](#a-bot) · [Clients without commands](#clients-without-commands) · [Events](#events) · [Sending and files](#sending)
- [Prefix commands](#prefix-commands) · [Errors](#errors) · [Checks and cooldowns](#checks-and-cooldowns) ·
  [Converters and flags](#converters-and-flags) · [Cogs](#cogs) · [Extensions](#extensions) · [Help](#help)
- [Slash commands](#slash-commands) · [Hybrid commands](#hybrid-commands) · [Context menus](#context-menus)
- [Views](#views) · [Modals](#modals) · [Layouts](#layouts) · [Dynamic items](#dynamic-items)
- [Tasks](#tasks) · [wait_for](#wait_for) · [Iterators](#iterators) · [Webhooks](#webhooks) · [Voice](#voice) ·
  [Sharding](#sharding)
- [Every difference](#every-difference)

## The rules

| discord.py | Here |
|---|---|
| Positional and required keyword arguments | Function arguments, in the same order |
| Optional keyword arguments | Chained methods with the same name, then `.await?` |
| Attributes that are stored | Fields: `message.content` |
| Properties that are computed | Methods: `member.display_name()` |
| `x.y = value` on a property | `x.set_y(value)` |
| `None` | `Option` |
| `raise`, `try`/`except` | `?`, `match` or `if let` |
| `isinstance(x, T)` | `match` on an enum, or `x.as_member()` |
| `str(x)`, `f"{x}"` | `x.to_string()`, `format!("{x}")` |
| `def`-time defaults of commands | `#[default(..)]` on the parameter |
| `async for x in it` | `it.await?` for a `Vec`, or `it.stream()` |
| Subclass with hooks | Trait or attribute with functions of the same name |
| `type`, `loop`, `override`, `move` | `type_`, `loop_`, `override_`, `move_` |

A handler whose signature has no return type returns `discord::Result<()>`: `?` works, a bare `return;` works, and an
error that you do not handle goes to `on_error` or `on_command_error`.

## A bot

```python
import discord
from discord.ext import commands

intents = discord.Intents.default()
intents.message_content = True
bot = commands.Bot(command_prefix='!', intents=intents)

@bot.event
async def on_ready():
    print(f'Logged in as {bot.user}')

@bot.command()
async def ping(ctx, times: int = 1):
    """Replies with pong."""
    await ctx.send(f'Pong! {times}')

bot.run(TOKEN)
```

```rust,no_run
use discord::prelude::*;

#[bot::event]
async fn on_ready(bot: Bot) {
    println!("Logged in as {}", bot.user());
}

/// Replies with pong.
#[bot::command]
async fn ping(ctx: Context, #[default(1)] times: i64) {
    ctx.send(format!("Pong! {times}")).await?;
}

#[tokio::main]
async fn main() -> discord::Result<()> {
    let mut intents = Intents::default();
    intents.message_content = true;
    let bot = commands::Bot::new("!", intents);
    bot.run(std::env::var("DISCORD_TOKEN")?).await
}
```

There is no global `bot`. A handler that needs it takes `bot: Bot`, and a command has `ctx.bot`. Things you would store
on the bot object go into `bot.set_data(value)` and come back with `bot.data::<T>()`.

## Clients without commands

```python
class MyClient(discord.Client):
    async def on_message(self, message):
        if message.author == self.user:
            return
        if message.content.startswith('!hello'):
            await message.reply('Hello!', mention_author=True)

client = MyClient(intents=intents)
client.run(TOKEN)
```

```rust,no_run
use discord::prelude::*;

#[client::event]
async fn on_message(client: Client, message: Message) {
    if message.author.id == client.user().id {
        return;
    }
    if message.content.starts_with("!hello") {
        message.reply("Hello!").mention_author(true).await?;
    }
}

#[tokio::main]
async fn main() -> discord::Result<()> {
    let mut intents = Intents::default();
    intents.message_content = true;
    Client::new(intents).run(std::env::var("DISCORD_TOKEN")?).await
}
```

## Events

```python
@bot.event
async def on_member_update(before, after):
    if before.nick != after.nick:
        print(before.nick, after.nick)

@bot.listen('on_message')
async def count(message): ...
```

```rust,no_run
use discord::prelude::*;

#[bot::event]
async fn on_member_update(before: Member, after: Member) {
    if before.nick != after.nick {
        println!("{:?} {:?}", before.nick, after.nick);
    }
}

#[bot::listen("on_message")]
async fn count(message: Message) {
    println!("{}", message.content);
}
```

All events of discord.py exist, with the same names and arguments. Leave out arguments you do not need. As in
discord.py, an `on_message` event replaces the default one, so it has to call `bot.process_commands(message).await?`.

## Sending

```python
embed = discord.Embed(title='Report', colour=discord.Colour.blurple())
embed.add_field(name='Status', value='Fine', inline=False)
await ctx.send('Here', embed=embed, file=discord.File('report.txt'), delete_after=30)

message = await channel.send('Hi')
await message.edit(content='Hello')
await message.add_reaction('👍')
```

```rust,no_run
use discord::prelude::*;
use std::time::Duration;

#[bot::command]
async fn report(ctx: Context) {
    let embed = Embed::new()
        .title("Report")
        .colour(Colour::blurple())
        .add_field("Status", "Fine")
        .inline(false);
    let file = File::new("report.txt")?;
    ctx.send("Here").embed(embed).file(file).delete_after(Duration::from_secs(30)).await?;

    let message = ctx.channel.send("Hi").await?;
    message.edit().content("Hello").await?;
    message.add_reaction("👍").await?;
}
```

Without content, write `send("")`.

## Prefix commands

```python
@bot.command(aliases=['add'])
async def total(ctx, numbers: commands.Greedy[int], *, note: str = ''): ...

@bot.group(invoke_without_command=True)
async def tag(ctx): ...

@tag.command()
async def create(ctx, name: str, *, content: str): ...
```

```rust,no_run
use discord::prelude::*;

#[bot::command(aliases = ["add"])]
async fn total(ctx: Context, numbers: commands::Greedy<i64>, #[rest] #[default("")] note: String) {
    ctx.send(format!("{} {note}", numbers.iter().sum::<i64>())).await?;
}

#[bot::group(invoke_without_command = true)]
async fn tag(ctx: Context) {
    ctx.send("Which one?").await?;
}

#[bot::command(parent = tag)]
async fn create(ctx: Context, name: String, #[rest] content: String) {
    ctx.send(format!("{name}: {content}")).await?;
}
```

`*args` is `Vec<T>`. The command stays an ordinary function, and has the methods of a command as well, such as
`tag.name()`.

## Errors

```python
@ping.error
async def ping_error(ctx, error):
    if isinstance(error, commands.BadArgument):
        await ctx.send("That isn't a number.")

try:
    await message.delete()
except discord.Forbidden:
    print('Not allowed')
```

```rust,no_run
use discord::prelude::*;

#[bot::command]
async fn double(ctx: Context, number: i64) {
    match ctx.message.delete().await {
        Err(discord::Error::Forbidden(_)) => println!("Not allowed"),
        other => other?,
    }
    ctx.send(number * 2).await?;
}

#[bot::error(double)]
async fn double_error(ctx: Context, error: CommandError) {
    if let CommandError::BadArgument(_) = error {
        ctx.send("That isn't a number.").await?;
    }
}
```

Subclasses are nested: `MemberNotFound` is `CommandError::BadArgument(BadArgument::MemberNotFound(..))`, so matching
`BadArgument(_)` catches it, as `except BadArgument` does. `?` accepts any error type; inside `CommandInvokeError` you
get it back with `original.downcast_ref::<E>()`.

## Checks and cooldowns

```python
def is_me():
    return commands.check(lambda ctx: ctx.author.id == 1234)

@bot.command()
@commands.has_permissions(manage_messages=True)
@commands.cooldown(1, 5.0, commands.BucketType.user)
@is_me()
async def clean(ctx): ...

@bot.check
async def not_dms(ctx):
    return ctx.guild is not None
```

```rust,no_run
use discord::prelude::*;

async fn is_me(ctx: Context) -> discord::Result<bool> {
    Ok(ctx.author.id == 1234)
}

#[bot::command]
#[commands::has_permissions(manage_messages = true)]
#[commands::cooldown(1, 5.0, BucketType::User)]
#[commands::check(is_me)]
async fn clean(ctx: Context) {
    ctx.send("Done").await?;
}

#[bot::check]
async fn not_dms(ctx: Context) -> discord::Result<bool> {
    Ok(ctx.guild.is_some())
}
```

## Converters and flags

```python
class Slap(commands.Converter):
    async def convert(self, ctx, argument): return Slap(argument)

class BanFlags(commands.FlagConverter):
    member: discord.Member
    reason: str = 'none'

@bot.command()
async def ban(ctx, target: Union[discord.Member, int], *, flags: BanFlags): ...
```

```rust,no_run
use discord::prelude::*;

struct Slap(String);

impl commands::Converter for Slap {
    async fn convert(ctx: &Context, argument: &str) -> discord::Result<Self> {
        Ok(Slap(format!("{} slapped {argument}", ctx.author.name)))
    }
}

#[bot::command]
async fn slap(ctx: Context, #[rest] text: Slap) {
    ctx.send(text.0).await?;
}

#[derive(commands::Union)]
enum Target {
    Member(Member),
    Id(u64),
}

#[derive(commands::FlagConverter)]
struct BanFlags {
    member: Member,
    #[flag(default = "none".to_owned())]
    reason: String,
}

#[bot::command]
async fn ban(ctx: Context, target: Target, #[rest] flags: BanFlags) {
    let target = match target {
        Target::Member(member) => member.id,
        Target::Id(id) => id,
    };
    ctx.send(format!("{target} {} {}", flags.member.name, flags.reason)).await?;
}
```

Models convert themselves: `member: Member` does what `MemberConverter` does.

## Cogs

```python
class Music(commands.Cog):
    def __init__(self, bot):
        self.queue = []

    @commands.command()
    async def play(self, ctx, *, query):
        self.queue.append(query)

    @commands.Cog.listener()
    async def on_member_join(self, member): ...

    async def cog_check(self, ctx):
        return ctx.guild is not None

await bot.add_cog(Music(bot))
```

```rust,no_run
use discord::prelude::*;
use std::sync::Mutex;

#[derive(Default)]
struct Music {
    queue: Mutex<Vec<String>>,
}

#[commands::cog]
impl Music {
    #[commands::command]
    async fn play(&self, ctx: Context, #[rest] query: String) {
        self.queue.lock().unwrap().push(query);
        ctx.send("Queued.").await?;
    }

    #[commands::listener]
    async fn on_member_join(&self, member: Member) {
        println!("{} joined", member.name);
    }

    async fn cog_check(&self, ctx: Context) -> discord::Result<bool> {
        Ok(ctx.guild.is_some())
    }
}

#[bot::event]
async fn setup_hook(bot: Bot) {
    bot.add_cog(Music::default()).await?;
}
```

Commands of a cog run at the same time, so they get `&self`, and state that changes needs a `Mutex` or an atomic.

## Extensions

```python
# cogs/music.py
async def setup(bot):
    await bot.add_cog(Music(bot))

await bot.load_extension('cogs.music')
```

```rust,no_run
use discord::prelude::*;

mod music {
    use discord::prelude::*;

    #[derive(Default)]
    pub struct Music;

    #[commands::cog]
    impl Music {
        #[commands::command]
        async fn stop(&self, ctx: Context) {
            ctx.send("Stopped.").await?;
        }
    }

    #[commands::setup]
    async fn setup(bot: Bot) {
        bot.add_cog(Music).await?;
    }
}

#[bot::event]
async fn setup_hook(bot: Bot) {
    bot.load_extension("music").await?;
}
```

An extension is a module that is compiled into the program. Loading, unloading and reloading work, but new code needs a
new build. Put the commands of an extension in a cog: a free `#[bot::command]` belongs to the bot from the start.

## Help

```python
bot.help_command = commands.MinimalHelpCommand()
bot = commands.Bot(command_prefix='!', intents=intents, help_command=None)
```

```rust,no_run
use discord::prelude::*;

let intents = Intents::default();
let bot = commands::Bot::new("!", intents).help_command(commands::MinimalHelpCommand::new());
let bot = commands::Bot::new("!", intents).help_command(None);
```

To write your own, implement `commands::HelpCommand` and name what it extends with `type Parent`.

## Slash commands

```python
@bot.tree.command()
@app_commands.describe(member='Who to greet')
@app_commands.checks.has_permissions(send_messages=True)
async def hello(interaction: discord.Interaction, member: Optional[discord.Member] = None):
    """Says hello."""
    await interaction.response.send_message('Hello!', ephemeral=True)

@app_commands.choices(fruit=[app_commands.Choice(name='apple', value=1)])
async def eat(interaction, fruit: app_commands.Choice[int]): ...

@fruits.autocomplete('name')
async def names(interaction, current: str): ...

await bot.tree.sync()
```

```rust,no_run
use discord::prelude::*;

/// Says hello.
#[bot::tree::command]
#[app_commands::checks::has_permissions(send_messages = true)]
async fn hello(interaction: Interaction, #[describe("Who to greet")] member: Option<Member>) {
    let name = member.map_or("you".to_owned(), |member| member.name.to_string());
    interaction.response.send_message(format!("Hello, {name}!")).ephemeral(true).await?;
}

#[derive(app_commands::Enum)]
enum Fruit {
    Apple,
    Banana,
}

/// Eats a fruit.
#[bot::tree::command]
async fn eat(interaction: Interaction, fruit: Fruit) {
    let text = match fruit {
        Fruit::Apple => "Crunch",
        Fruit::Banana => "Yum",
    };
    interaction.response.send_message(text).await?;
}

async fn names(_: Interaction, current: String) -> discord::Result<Vec<app_commands::Choice>> {
    let known = ["cherry", "melon"];
    Ok(known.into_iter().filter(|name| name.starts_with(&current)).map(|n| app_commands::Choice::new(n, n)).collect())
}

/// Buys a fruit.
#[bot::tree::command]
async fn buy(interaction: Interaction, #[autocomplete(names)] name: String) {
    interaction.response.send_message(name).await?;
}

#[bot::event]
async fn setup_hook(bot: Bot) {
    bot.tree().sync().await?;
}
```

`app_commands.Group` as a class becomes a value: `app_commands::Group::new(name, description)`, with
`#[bot::tree::command(parent = ..)]` or inside a cog.

## Hybrid commands

```python
@bot.hybrid_command()
async def about(ctx, topic: str): ...
```

```rust,no_run
use discord::prelude::*;

/// Explains something.
#[bot::hybrid_command]
async fn about(ctx: Context, topic: String) {
    ctx.send(topic).ephemeral(true).await?;
}
```

`@group.app_command.command()`, a slash command without a text version in a hybrid group, is
`#[bot::tree::command(parent = group)]`, or `#[app_commands::command(parent = group)]` in a cog.

## Context menus

```python
@bot.tree.context_menu(name='Join date')
async def joined(interaction, member: discord.Member): ...
```

```rust,no_run
use discord::prelude::*;

#[bot::tree::context_menu(name = "Join date")]
async fn joined(interaction: Interaction, member: Member) {
    interaction.response.send_message(format!("{:?}", member.joined_at)).ephemeral(true).await?;
}
```

## Views

```python
class Confirm(discord.ui.View):
    def __init__(self):
        super().__init__(timeout=60)
        self.value = None

    @discord.ui.button(label='Confirm', style=discord.ButtonStyle.green)
    async def confirm(self, interaction, button):
        await interaction.response.send_message('Confirming', ephemeral=True)
        self.value = True
        self.stop()

view = Confirm()
await ctx.send('Sure?', view=view)
await view.wait()
if view.value is None: ...
```

```rust,no_run
use discord::prelude::*;

#[derive(Default)]
struct Confirm {
    value: Option<bool>,
}

#[ui::view(timeout = 60)]
impl Confirm {
    #[ui::button(label = "Confirm", style = ButtonStyle::Green)]
    async fn confirm(&mut self, interaction: Interaction, button: Button) {
        interaction.response.send_message("Confirming").ephemeral(true).await?;
        self.value = Some(true);
        self.stop();
    }
}

#[bot::command]
async fn ask(ctx: Context) {
    let view = View::new(Confirm::default());
    ctx.send("Sure?").view(&view).await?;
    view.wait().await;
    match view.state().await.value {
        None => println!("Timed out"),
        Some(_) => println!("Confirmed"),
    }
}
```

The struct is your state; `View::new` makes the view around it. Callbacks of one view run one after the other when they
take `&mut self`, so never wait for a view inside its own callback. Items cannot be subclassed: use
`Button::new().callback(|interaction| async move { .. })`, or `.callback_with_self(|button, interaction| ..)`.

## Modals

```python
class Feedback(discord.ui.Modal, title='Feedback'):
    name = discord.ui.TextInput(label='Name')

    async def on_submit(self, interaction):
        await interaction.response.send_message(f'Thanks, {self.name.value}!')

await interaction.response.send_modal(Feedback())
```

```rust,no_run
use discord::prelude::*;

#[derive(ui::Items)]
struct Feedback {
    #[item(TextInput::new().label("Name"))]
    name: TextInput,
}

#[ui::modal(title = "Feedback")]
impl Feedback {
    async fn on_submit(&self, interaction: Interaction) {
        interaction.response.send_message(format!("Thanks, {}!", self.name.value())).await?;
    }
}

/// Asks for feedback.
#[bot::tree::command]
async fn feedback(interaction: Interaction) {
    interaction.response.send_modal(Modal::new(Feedback::default())).await?;
}
```

## Layouts

```python
class Layout(discord.ui.LayoutView):
    container = discord.ui.Container(discord.ui.TextDisplay('Hello'), accent_colour=discord.Colour.blurple())
    row = discord.ui.ActionRow()

    @row.button(label='Click')
    async def click(self, interaction, button): ...

await ctx.send(view=Layout())
```

```rust,no_run
use discord::prelude::*;

#[derive(ui::Items)]
struct Layout {
    #[item(Container::new(TextDisplay::new("Hello")).accent_colour(Colour::blurple()))]
    container: Container,
    #[item(ActionRow::new(()))]
    row: ActionRow,
}

#[ui::view]
impl Layout {
    #[ui::button(label = "Click", parent = row)]
    async fn click(&self, interaction: Interaction, button: Button) {
        interaction.response.send_message("Clicked").await?;
    }
}

#[bot::command]
async fn show(ctx: Context) {
    ctx.send("").view(LayoutView::new(Layout::default())).await?;
}
```

## Dynamic items

`class Counter(DynamicItem[Button], template=r'...')` becomes a struct that implements `ui::DynamicItem`, with the
pattern in `const TEMPLATE`. `examples/dynamic_counter.rs` is the port of discord.py's example.

## Tasks

```python
@tasks.loop(minutes=5)
async def heartbeat():
    print('alive')

@heartbeat.before_loop
async def before():
    await bot.wait_until_ready()

heartbeat.start()
```

```rust,no_run
use discord::prelude::*;

#[tasks::loop_(minutes = 5)]
async fn heartbeat(bot: Bot) {
    println!("{} is alive", bot.user());
}

#[tasks::before_loop(heartbeat)]
async fn before(bot: Bot) {
    bot.wait_until_ready().await;
}

#[bot::event]
async fn setup_hook(bot: Bot) {
    heartbeat.start(bot);
}
```

In a cog, the loop is what the method returns: `self.heartbeat().start()`.

## wait_for

```python
reply = await bot.wait_for('message', check=lambda m: m.author == ctx.author, timeout=30)
```

```rust,no_run
use discord::prelude::*;
use std::time::Duration;

#[bot::command]
async fn question(ctx: Context) {
    let author = ctx.author.id;
    let reply = ctx
        .bot
        .wait_for::<events::Message>()
        .check(move |message| message.author.id == author)
        .timeout(Duration::from_secs(30))
        .await;
    match reply {
        Ok(message) => ctx.send(message.content.clone()).await?,
        Err(discord::Error::TimeoutError) => ctx.send("Too slow.").await?,
        Err(error) => return Err(error),
    };
}
```

## Iterators

```python
async for message in channel.history(limit=200):
    print(message.content)

messages = [m async for m in channel.history(limit=200)]
```

```rust,no_run
use discord::prelude::*;

#[bot::command]
async fn history(ctx: Context) {
    let mut history = ctx.channel.history().limit(200).stream();
    while let Some(message) = history.next().await {
        println!("{}", message?.content);
    }

    let messages = ctx.channel.history().limit(200).await?;
    println!("{}", messages.len());
}
```

## Webhooks

```python
async with aiohttp.ClientSession() as session:
    webhook = discord.Webhook.from_url(url, session=session)
    await webhook.send('Hello', username='Foo')
```

```rust,no_run
async fn hook(url: &str) -> discord::Result<()> {
    let webhook = discord::Webhook::from_url(url)?;
    webhook.send("Hello").username("Foo").await?;
    Ok(())
}
```

`SyncWebhook` is in the feature `blocking`; its requests end in `.call()` instead of `.await`.

## Voice

```python
channel = ctx.author.voice.channel
voice = await channel.connect()
voice.play(discord.FFmpegPCMAudio('song.mp3'), after=lambda e: print(e))
await voice.disconnect()
```

```rust,no_run
# #[cfg(feature = "voice")] mod voice {
use discord::abc::Connectable as _;
use discord::prelude::*;

#[bot::command]
async fn play(ctx: Context) {
    let state = ctx.author.as_member().and_then(|member| member.voice());
    let Some(channel) = state.and_then(|state| state.channel.clone()) else {
        ctx.send("You are not in a voice channel.").await?;
        return;
    };
    let voice = channel.connect().await?;
    voice.play(discord::FFmpegPCMAudio::new("song.mp3")).after(|error| println!("{error:?}")).await?;
}

#[bot::command]
async fn leave(ctx: Context) {
    if let Some(voice) = ctx.voice_client() {
        voice.disconnect().await?;
    }
}
# }
```

Turn on the feature `voice`. libopus is built in, so there is nothing to load.

## Sharding

`AutoShardedClient` and `commands::AutoShardedBot` exist and do the same: `commands::AutoShardedBot::new("!", intents)`.

## Every difference

What follows is what you notice when you port a bot. [DIFFERENCES.md](DIFFERENCES.md) has every single name that is
spelled differently or left out, with the reason; it is generated from the parity manifest.

**Not possible**

- Loading code that was not compiled in. Extensions are modules of your program.
- Subclassing models, commands, items or the tree. Use a converter, a callback, `parent = ..`, or `set_data` instead.
- Changing `Client` or `Bot` by adding attributes. Use `bot.set_data(..)`.

**Models**

- Handles are snapshots. A `Guild` or `Message` you keep does not change under you: its fields stay as they were.
  Methods that return lists (`guild.members()`) read the live cache, and `guild.get_member(id)` gives a fresh snapshot.
  So `message.pin()` does not change `message.pinned`, and `message.edit()` returns the new message.
- `message.author` is an enum of `Member` and `User`; shared fields work without matching. The same goes for channels.
- Unknown enum values are `Other(raw)`. Enum members are CamelCase: `ButtonStyle::Green`.
- Flags are structs with `bool` fields. Names for several bits at once are methods: `intents.set_messages(true)`.
- `client.user()` panics before login; `try_user()` returns an `Option`.
- `default_role()` and `top_role()` always give a role, also when the guild is not cached.
- Comparing roles of different guilds is `None` instead of a `RuntimeError`.
- `clone` is Rust's, so `clone_channel()` makes a copy of a channel on Discord.
- `TeamMember.team_id` replaces `team`.
- Names of users and nicknames are `CompactString`, which takes less memory and works like a `&str`. Where a `String`
  is needed, write `member.name.to_string()`.

**Calls**

- A request runs when it is awaited. Forgetting `.await?` is a compiler warning.
- `channel.typing().await?` returns a guard; the indicator goes on until it is dropped.
- `add_answer`, `add_field` and similar: keyword arguments are methods called right after, and change the item added
  last.
- Time spans are `std::time::Duration`. Moments are `discord::utils::DateTime`, a `chrono` type.
- `send` on a webhook returns `None` unless you ask for `.wait(true)`.
- Methods with `*args` take a list: `member.add_roles([a, b])`.
- `run` is awaited, because your `main` already runs in tokio.

**Commands**

- `ctx` is always the first parameter of a command, `interaction` of a slash command.
- `Range[int, 1, 10]` is `Range<i64, 1, 10>`; bounds are whole numbers.
- `Bot::new(..).help_command(None)` is needed before a command named `help` can exist, as in discord.py, but the clash is
  reported when the bot starts.
- `remove_listener` takes the ID that `add_listener` returned.
- `CommandTree` cannot be replaced with `tree_cls`: use `#[bot::tree::error]` and `tree.set_interaction_check(..)`.
- The callback of an autocomplete always gets text, also for numbers.
- `override=True` is `.override_(true)`, and on a group `replace_command`.

**Views and tasks**

- `View` holds your struct. `button.label("x")` is the constructor argument, `get_label()`/`set_label("x")` the property.
- A callback locks the state of its view, so two callbacks of the same view wait for each other.
- Patterns of dynamic items have no look-around.
- There is one loop per `#[tasks::loop_]` function in the program. `start` panics if it is already running.

**Voice**

- `play` is awaited and starts FFmpeg, so a missing FFmpeg is an error of `play`.
- A custom `VoiceProtocol` is found with `guild.voice_protocol::<T>()`.

**Errors and logging**

- `discord::Error` holds any error but does not implement `std::error::Error` itself, like `anyhow::Error`.
- Logging goes through the `log` crate. `run` sets up the same output as discord.py; `start` leaves it to you.
- A panic in a handler is caught and goes to the error handler like an exception.

**Fixed on purpose**

- `MessageApplication.icon` and `cover` build addresses that work.
- A mention of a deleted user or role in a help text becomes `@deleted-user` or `@deleted-role`, not `@invalid`.
