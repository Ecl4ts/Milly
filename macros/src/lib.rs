//! Attribute and derive macros for `discordpy-rs`. Use them through that crate, not directly.
#![deny(missing_docs)]

mod app;
mod args;
mod cog;
mod command;
mod derives;
mod events;
mod func;
mod tasks;
mod ui;

use proc_macro::TokenStream;

type Expand = fn(proc_macro2::TokenStream, syn::ItemFn, &str) -> syn::Result<proc_macro2::TokenStream>;

fn expand(
    args: TokenStream,
    item: TokenStream,
    attribute: &str,
    target: &str,
    expand: Expand,
) -> TokenStream {
    let item = proc_macro2::TokenStream::from(item);
    func::parse_item(&item, attribute)
        .and_then(|function| expand(args.into(), function, target))
        .unwrap_or_else(|error| func::recover(item, &error))
        .into()
}

/// Turns a function into an event handler of every `commands::Bot`, like `@bot.event`.
///
/// The name of the function says which event it handles, such as `on_ready`. It can take the bot and
/// any of the arguments that discord.py documents for the event. Without a return type, the function
/// returns `discord::Result<()>`, and falling off the end means success.
#[proc_macro_attribute]
pub fn bot_event(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, "event", "Bot", events::event)
}

/// Turns a function into an event handler of every plain `Client`, like `@client.event`.
#[proc_macro_attribute]
pub fn client_event(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, "event", "Client", events::event)
}

/// Adds another listener for an event, like `@bot.listen()`. Unlike `event`, it does not replace the
/// default handler. The event can be given as `#[bot::listen("on_message")]`.
#[proc_macro_attribute]
pub fn bot_listen(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, "listen", "Bot", events::listen)
}

/// Turns a function into a command of every `commands::Bot`, like `@bot.command()`.
#[proc_macro_attribute]
pub fn bot_command(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, "command", "Bot", command::command)
}

/// Turns a function into a command that is added with `bot.add_command`, like `@commands.command()`.
#[proc_macro_attribute]
pub fn commands_command(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, "command", "None", command::command)
}

/// Turns a function into a command group of every `commands::Bot`, like `@bot.group()`. A command goes
/// into the group with `#[bot::command(parent = the_group)]`.
#[proc_macro_attribute]
pub fn bot_group(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, "group", "Bot", command::group)
}

/// Turns a function into a command group that is added with `bot.add_command`, like
/// `@commands.group()`.
#[proc_macro_attribute]
pub fn commands_group(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, "group", "None", command::group)
}

/// Turns a function into a command of every `commands::Bot` that can be called with a prefix and as a slash
/// command, like `@bot.hybrid_command()`.
///
/// The arguments are those of `#[bot::command]`, plus `with_app_command = false` to leave out the slash
/// command. The name and the description can be a `locale_str`. `#[describe]`, `#[rename]`, `#[choices]`
/// and `#[autocomplete]` on parameters, and the attributes of `app_commands` below this one, are about the
/// slash command.
#[proc_macro_attribute]
pub fn bot_hybrid_command(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, "hybrid_command", "Bot", command::hybrid_command)
}

/// Turns a function into a hybrid command that is added with `bot.add_command`, like
/// `@commands.hybrid_command()`.
#[proc_macro_attribute]
pub fn commands_hybrid_command(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, "hybrid_command", "None", command::hybrid_command)
}

/// Turns a function into a group of hybrid commands of every `commands::Bot`, like
/// `@bot.hybrid_group()`.
///
/// Discord cannot run a group of slash commands itself. With `fallback = "name"` the group also gets a
/// slash command of that name, which runs this function. `guild_ids = [..]` limits the slash commands to
/// some guilds.
#[proc_macro_attribute]
pub fn bot_hybrid_group(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, "hybrid_group", "Bot", command::hybrid_group)
}

/// Turns a function into a group of hybrid commands that is added with `bot.add_command`, like
/// `@commands.hybrid_group()`.
#[proc_macro_attribute]
pub fn commands_hybrid_group(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, "hybrid_group", "None", command::hybrid_group)
}

/// Adds a check for every command of the bot, like `@bot.check`. The function takes the context and
/// returns whether the command may run.
#[proc_macro_attribute]
pub fn bot_check(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, "check", "Bot", command::check)
}

/// Adds a check that runs once per message, not again for each subcommand, like `@bot.check_once`.
#[proc_macro_attribute]
pub fn bot_check_once(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, "check_once", "Bot", command::check_once)
}

/// Runs a function before every command, like `@bot.before_invoke`, or with
/// `#[bot::before_invoke(ping)]` before one command, like `@ping.before_invoke`.
#[proc_macro_attribute]
pub fn bot_before_invoke(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, "before_invoke", "Bot", command::before_invoke)
}

/// Runs a function after every command, like `@bot.after_invoke`, or with
/// `#[bot::after_invoke(ping)]` after one command, like `@ping.after_invoke`.
#[proc_macro_attribute]
pub fn bot_after_invoke(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, "after_invoke", "Bot", command::after_invoke)
}

/// Marks the function that `bot.load_extension` calls: discord.py's `setup(bot)` of a module.
#[proc_macro_attribute]
pub fn commands_setup(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, "setup", "None", command::setup)
}

/// Marks the function that `bot.unload_extension` calls: discord.py's `teardown(bot)` of a module.
#[proc_macro_attribute]
pub fn commands_teardown(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, "teardown", "None", command::teardown)
}

/// Turns an `impl` block into a cog: a group of commands and listeners that share state.
///
/// Methods with `#[commands::command]`, `#[commands::group]` and `#[commands::listener]` become part
/// of the cog; methods with names such as `cog_load`, `cog_check` and `cog_command_error` are its
/// special methods. `name` and `description` replace the name of the type and the doc comment of the
/// block, and `command_attrs(hidden = true)` sets arguments for all commands.
#[proc_macro_attribute]
pub fn commands_cog(args: TokenStream, item: TokenStream) -> TokenStream {
    let block = match syn::parse::<syn::ItemImpl>(item) {
        Ok(block) => block,
        Err(error) => {
            return syn::Error::new(error.span(), "`#[commands::cog]` goes on an `impl` block")
                .to_compile_error()
                .into();
        }
    };
    cog::cog(args.into(), block, false).unwrap_or_else(|error| error.to_compile_error()).into()
}

/// Turns an `impl` block into a cog whose application commands form one group, like
/// `commands.GroupCog`.
///
/// Takes the arguments of `#[commands::cog]` and `group_name`, `group_description`, `group_nsfw`,
/// `group_auto_locale_strings` and `group_extras`. The group is named after the cog by default.
#[proc_macro_attribute]
pub fn commands_group_cog(args: TokenStream, item: TokenStream) -> TokenStream {
    let block = match syn::parse::<syn::ItemImpl>(item) {
        Ok(block) => block,
        Err(error) => {
            return syn::Error::new(error.span(), "`#[commands::group_cog]` goes on an `impl` block")
                .to_compile_error()
                .into();
        }
    };
    cog::cog(args.into(), block, true).unwrap_or_else(|error| error.to_compile_error()).into()
}

/// Defines attributes that `#[commands::cog]` reads; on their own they are a mistake.
macro_rules! in_cog {
    ($($(#[$doc:meta])* $ident:ident = $name:literal;)*) => {$(
        $(#[$doc])*
        #[proc_macro_attribute]
        pub fn $ident(_args: TokenStream, item: TokenStream) -> TokenStream {
            let item = proc_macro2::TokenStream::from(item);
            func::recover(item, &cog::stray($name)).into()
        }
    )*};
}
in_cog! {
    /// Calls a method of a cog for an event, like `@commands.Cog.listener()`. The event can be given as
    /// `#[commands::listener("on_message")]`, and a method can have several of these.
    commands_listener = "listener";
    /// Handles the errors of one command of the cog: `#[commands::error(play)]`.
    commands_error = "error";
}

/// Defines the attributes that go below `#[command]`, which reads them.
macro_rules! modifiers {
    ($($(#[$doc:meta])* $ident:ident = $name:literal;)*) => {$(
        $(#[$doc])*
        #[proc_macro_attribute]
        pub fn $ident(args: TokenStream, item: TokenStream) -> TokenStream {
            let item = proc_macro2::TokenStream::from(item);
            command::modifier($name, args.into(), &item)
                .unwrap_or_else(|error| func::recover(item, &error))
                .into()
        }
    )*};
}
modifiers! {
    /// Lets a command run only if a function allows it: `#[commands::check(is_me)]`.
    commands_check = "check";
    /// Lets a command run if one of several checks allows it.
    commands_check_any = "check_any";
    /// Only for members with a role, given by name or ID.
    commands_has_role = "has_role";
    /// Only for members with one of these roles.
    commands_has_any_role = "has_any_role";
    /// Only if the bot has a role.
    commands_bot_has_role = "bot_has_role";
    /// Only if the bot has one of these roles.
    commands_bot_has_any_role = "bot_has_any_role";
    /// Only for members with these permissions in the channel:
    /// `#[commands::has_permissions(manage_messages)]`.
    commands_has_permissions = "has_permissions";
    /// Only if the bot has these permissions in the channel.
    commands_bot_has_permissions = "bot_has_permissions";
    /// Only for members with these permissions in the server.
    commands_has_guild_permissions = "has_guild_permissions";
    /// Only if the bot has these permissions in the server.
    commands_bot_has_guild_permissions = "bot_has_guild_permissions";
    /// Only in direct messages.
    commands_dm_only = "dm_only";
    /// Only in servers.
    commands_guild_only = "guild_only";
    /// Only for the owner of the bot.
    commands_is_owner = "is_owner";
    /// Only in channels marked as age-restricted.
    commands_is_nsfw = "is_nsfw";
    /// Limits how often a command can be used: `#[commands::cooldown(1, 5.0, BucketType::User)]` is once
    /// in 5 seconds for each user.
    commands_cooldown = "cooldown";
    /// Like `cooldown`, with a function that picks the cooldown for each use.
    commands_dynamic_cooldown = "dynamic_cooldown";
    /// Limits how many uses of a command can run at the same time:
    /// `#[commands::max_concurrency(1, BucketType::Guild, wait = true)]`.
    commands_max_concurrency = "max_concurrency";
    /// Runs a function before the command: `#[commands::before_invoke(prepare)]`. On a method of a cog
    /// that is no command itself, the argument is the command to run it before.
    commands_before_invoke = "before_invoke";
    /// Runs a function after the command. See `before_invoke`.
    commands_after_invoke = "after_invoke";
}

/// Handles the errors of one command, like `@ping.error`: `#[bot::error(ping)]`.
#[proc_macro_attribute]
pub fn bot_error(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, "error", "None", command::error)
}

/// Turns a function into a slash command of every `commands::Bot`, like `@bot.tree.command()`.
///
/// The first parameter is the interaction, and the others are the options. `parent` puts the command
/// into a group: a `static` with an `app_commands::Group`, or the function of a `#[bot::hybrid_group]` like
/// `@group.app_command.command()`. `guild` or `guilds` makes it a command of certain servers.
#[proc_macro_attribute]
pub fn tree_command(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, "command", "Bot", app::command)
}

/// Turns a function into a slash command that is added with `tree.add_command` or
/// `group.add_command`, like `@app_commands.command()`. In a cog or a group, it goes on a method.
#[proc_macro_attribute]
pub fn app_command(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, "command", "None", app::command)
}

/// Turns a function into a context menu of every `commands::Bot`, like `@bot.tree.context_menu()`.
///
/// It takes the interaction and what was clicked: a `Message`, `Member`, `User` or `MemberOrUser`.
#[proc_macro_attribute]
pub fn tree_context_menu(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, "context_menu", "Bot", app::context_menu)
}

/// Turns a function into a context menu that is added with `tree.add_command`, like
/// `@app_commands.context_menu()`.
#[proc_macro_attribute]
pub fn app_context_menu(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, "context_menu", "None", app::context_menu)
}

/// Handles the errors of all application commands, like `@bot.tree.error`. With an argument, handles
/// those of one command, like `@ping.error`: `#[bot::tree::error(ping)]`.
#[proc_macro_attribute]
pub fn tree_error(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, "error", "Bot", app::error)
}

/// Handles the errors of one application command, like `@ping.error`: `#[app_commands::error(ping)]`.
#[proc_macro_attribute]
pub fn app_error(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, "error", "None", app::error)
}

/// Turns an `impl` block into a group of slash commands, like a subclass of `app_commands.Group`.
///
/// The methods with `#[app_commands::command]` become its commands. The methods `interaction_check`
/// and `on_error` are its hooks. Without `name`, the group has the name of the type in `kebab-case`.
///
/// In a cog or a group, it goes on a function without parameters that makes a group for the
/// `parent` argument of the other commands there.
#[proc_macro_attribute]
pub fn app_group(args: TokenStream, item: TokenStream) -> TokenStream {
    match syn::parse::<syn::ItemImpl>(item.clone()) {
        Ok(block) => app::group(args.into(), block).unwrap_or_else(|error| error.to_compile_error()).into(),
        Err(_) => func::recover(item.into(), &app::stray_group()).into(),
    }
}

/// Defines the attributes that go below `#[bot::tree::command]`, which reads them.
macro_rules! app_modifiers {
    ($($(#[$doc:meta])* $ident:ident = $name:literal;)*) => {$(
        $(#[$doc])*
        #[proc_macro_attribute]
        pub fn $ident(args: TokenStream, item: TokenStream) -> TokenStream {
            let item = proc_macro2::TokenStream::from(item);
            app::modifier($name, args.into(), &item)
                .unwrap_or_else(|error| func::recover(item, &error))
                .into()
        }
    )*};
}
app_modifiers! {
    /// Describes options: `#[app_commands::describe(member = "Who to greet")]`. On a parameter, it is
    /// `#[describe("Who to greet")]`.
    app_describe = "describe";
    /// Gives options another name in Discord: `#[app_commands::rename(member = "who")]`. On a parameter,
    /// it is `#[rename("who")]`.
    app_rename = "rename";
    /// Lets the user pick from up to 25 values: `#[app_commands::choices(fruit = [...])]`, or
    /// `#[choices([...])]` on a parameter.
    app_choices = "choices";
    /// Suggests values while the user types: `#[app_commands::autocomplete(fruit = fruits)]`, or
    /// `#[autocomplete(fruits)]` on a parameter.
    app_autocomplete = "autocomplete";
    /// Lets a command run only if a function allows it: `#[app_commands::check(is_me)]`.
    app_check = "check";
    /// Only for members with a role, given by name or ID.
    app_has_role = "has_role";
    /// Only for members with one of these roles.
    app_has_any_role = "has_any_role";
    /// Only for members with these permissions in the channel:
    /// `#[app_commands::checks::has_permissions(manage_messages)]`.
    app_has_permissions = "has_permissions";
    /// Only if the bot has these permissions in the channel.
    app_bot_has_permissions = "bot_has_permissions";
    /// Limits how often a command can be used: `#[app_commands::checks::cooldown(1, 10.0)]` is once in
    /// 10 seconds for each user. `key` groups the uses in another way, and `key = None` is one cooldown
    /// for everybody.
    app_cooldown = "cooldown";
    /// Like `cooldown`, with a function that picks the cooldown for each use.
    app_dynamic_cooldown = "dynamic_cooldown";
    /// Makes the command one of these servers only: `#[app_commands::guilds(MY_GUILD)]`.
    app_guilds = "guilds";
    /// Only in servers. Discord enforces it.
    app_guild_only = "guild_only";
    /// Only in direct messages with the bot. Discord enforces it.
    app_dm_only = "dm_only";
    /// Only in group chats and in direct messages between users. Discord enforces it.
    app_private_channel_only = "private_channel_only";
    /// Where the command can be used: `#[app_commands::allowed_contexts(guilds, dms)]`.
    app_allowed_contexts = "allowed_contexts";
    /// The command is there where the app is installed to a server.
    app_guild_install = "guild_install";
    /// The command is there for users who installed the app to their account.
    app_user_install = "user_install";
    /// The kinds of installs the command is there for: `#[app_commands::allowed_installs(guilds, users)]`.
    app_allowed_installs = "allowed_installs";
    /// The permissions members need to see the command, unless a server changes it:
    /// `#[app_commands::default_permissions(manage_messages)]`. None at all means administrators only.
    /// Servers can change this, so use `checks::has_permissions` for what must not happen.
    app_default_permissions = "default_permissions";
}

/// Turns an `impl` block into a view: functions with `#[ui::button]` and the like become its items,
/// and functions called `interaction_check`, `on_timeout` and `on_error` its hooks.
///
/// `timeout` is the number of seconds until the view stops when nobody uses it: 180 by default, or
/// `None` for never.
#[proc_macro_attribute]
pub fn ui_view(args: TokenStream, item: TokenStream) -> TokenStream {
    ui_block(args, item, ui::Kind::View)
}

/// Turns an `impl` block into a modal. The functions `on_submit`, `interaction_check`, `on_timeout` and
/// `on_error` become its hooks, and `on_submit` may take `&self` or `&mut self`.
///
/// `title` is the text at the top, `timeout` the number of seconds until the modal stops waiting (never
/// by default), and `custom_id` a fixed ID instead of a random one.
#[proc_macro_attribute]
pub fn ui_modal(args: TokenStream, item: TokenStream) -> TokenStream {
    ui_block(args, item, ui::Kind::Modal)
}

fn ui_block(args: TokenStream, item: TokenStream, kind: ui::Kind) -> TokenStream {
    let block = match syn::parse::<syn::ItemImpl>(item) {
        Ok(block) => block,
        Err(error) => {
            let message = format!("`#[ui::{}]` goes on an `impl` block", kind.name());
            return syn::Error::new(error.span(), message).to_compile_error().into();
        }
    };
    ui::view(args.into(), block, kind).unwrap_or_else(|error| error.to_compile_error()).into()
}

/// Makes the fields marked with `#[item(..)]` the items of a view or modal, from top to bottom.
///
/// The expression in the attribute creates the item, and can use the fields above it. If every marked
/// field has one, the struct also gets `Default`, with the default value for fields that are not items.
#[proc_macro_derive(Items, attributes(item))]
pub fn derive_items(item: TokenStream) -> TokenStream {
    let input = syn::parse_macro_input!(item as syn::DeriveInput);
    ui::items(input).unwrap_or_else(|error| error.to_compile_error()).into()
}

/// Adds a button to a view. The function is called with the interaction and the button.
#[proc_macro_attribute]
pub fn ui_button(_args: TokenStream, item: TokenStream) -> TokenStream {
    let error = ui::stray("button", proc_macro2::Span::call_site()).to_compile_error();
    let item = proc_macro2::TokenStream::from(item);
    quote::quote!(#error #item).into()
}

/// Lets a command accept one of several types, like `Union` in discord.py. Each variant holds one type,
/// and they are tried in order.
///
/// ```ignore
/// #[derive(commands::Union)]
/// enum Target {
///     Member(Member),
///     Role(Role),
/// }
/// ```
#[proc_macro_derive(Union)]
pub fn commands_union(item: TokenStream) -> TokenStream {
    derives::derive(syn::parse_macro_input!(item), derives::union).into()
}

/// Lets a command accept only certain values, like `Literal` in discord.py.
///
/// Each variant stands for its name in `snake_case`, or for the string, whole number or `bool` in
/// `#[literal(...)]`.
///
/// ```ignore
/// #[derive(commands::Literal)]
/// enum Action {
///     Buy,
///     Sell,
///     #[literal("no-deal")]
///     Nothing,
/// }
/// ```
#[proc_macro_derive(Literal, attributes(literal))]
pub fn commands_literal(item: TokenStream) -> TokenStream {
    derives::derive(syn::parse_macro_input!(item), derives::literal).into()
}

/// Makes an enum of types a parameter type for slash commands, like `Union[Member, Role]` in discord.py. The
/// types are either all channels, or users, members and roles; the first that fits is used.
///
/// ```ignore
/// #[derive(app_commands::Union)]
/// enum Target {
///     Member(Member),
///     Role(Role),
/// }
/// ```
///
/// `commands::Union` does this too, for hybrid commands. Use one or the other.
#[proc_macro_derive(AppUnion)]
pub fn app_commands_union(item: TokenStream) -> TokenStream {
    derives::app_union(syn::parse_macro_input!(item)).unwrap_or_else(syn::Error::into_compile_error).into()
}

/// Makes an enum a parameter type for slash commands: its variants are the choices, like an `enum.Enum` in
/// discord.py. The option is a number if a variant has a number (`Apple = 1`), and text otherwise.
///
/// ```ignore
/// #[derive(app_commands::Enum)]
/// enum Fruits {
///     Apple = 1,
///     Banana = 2,
/// }
/// ```
///
/// `commands::Literal` does something similar and also works in prefix and hybrid commands.
#[proc_macro_derive(AppEnum)]
pub fn app_commands_enum(item: TokenStream) -> TokenStream {
    derives::app_enum(syn::parse_macro_input!(item)).unwrap_or_else(syn::Error::into_compile_error).into()
}

/// Makes a struct a flag converter: its fields are given by name, in any order. The trait of the same
/// name explains the options.
#[proc_macro_derive(FlagConverter, attributes(flags, flag))]
pub fn commands_flag_converter(item: TokenStream) -> TokenStream {
    derives::derive(syn::parse_macro_input!(item), derives::flag_converter).into()
}

/// Adds a select menu to a view. The function is called with the interaction and the menu.
///
/// `cls` picks the kind of menu, such as `cls = UserSelect`; without it, it is a `Select` with `options`.
#[proc_macro_attribute]
pub fn ui_select(_args: TokenStream, item: TokenStream) -> TokenStream {
    let error = ui::stray("select", proc_macro2::Span::call_site()).to_compile_error();
    let item = proc_macro2::TokenStream::from(item);
    quote::quote!(#error #item).into()
}

/// Runs a function again and again in the background, like `@tasks.loop(seconds=5.0)`.
///
/// Takes `seconds`, `minutes`, `hours`, `time`, `count`, `reconnect` and `name`. The function stays an
/// ordinary function, and gets methods such as `start`, `stop` and `is_running` from the prelude.
#[proc_macro_attribute]
pub fn tasks_loop(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, "loop_", "None", tasks::loop_)
}

/// Runs a function before a loop starts, like `@heartbeat.before_loop`: `#[tasks::before_loop(heartbeat)]`.
///
/// It can take the first arguments of the loop, or none.
#[proc_macro_attribute]
pub fn tasks_before_loop(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, "before_loop", "before_loop", tasks::hook)
}

/// Runs a function after a loop has finished or was cancelled, like `@heartbeat.after_loop`:
/// `#[tasks::after_loop(heartbeat)]`.
///
/// It can take the first arguments of the loop, or none.
#[proc_macro_attribute]
pub fn tasks_after_loop(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, "after_loop", "after_loop", tasks::hook)
}

/// Handles the error that stopped a loop, like `@heartbeat.error`: `#[tasks::error(heartbeat)]`.
///
/// It can take the first arguments of the loop, and then takes the error.
#[proc_macro_attribute]
pub fn tasks_error(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, "error", "error", tasks::hook)
}
