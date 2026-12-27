//! Attribute and derive macros for `discordpy-rs`. Use them through that crate, not directly.
#![deny(missing_docs)]

mod args;
mod cog;
mod command;
mod derives;
mod events;
mod func;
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
    cog::cog(args.into(), block).unwrap_or_else(|error| error.to_compile_error()).into()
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

/// Turns an `impl` block into a view: functions with `#[ui::button]` and the like become its items,
/// and functions called `interaction_check`, `on_timeout` and `on_error` its hooks.
///
/// `timeout` is the number of seconds until the view stops when nobody uses it: 180 by default, or
/// `None` for never.
#[proc_macro_attribute]
pub fn ui_view(args: TokenStream, item: TokenStream) -> TokenStream {
    let block = match syn::parse::<syn::ItemImpl>(item) {
        Ok(block) => block,
        Err(error) => {
            return syn::Error::new(error.span(), "`#[ui::view]` goes on an `impl` block")
                .to_compile_error()
                .into();
        }
    };
    ui::view(args.into(), block).unwrap_or_else(|error| error.to_compile_error()).into()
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

/// Makes a struct a flag converter: its fields are given by name, in any order. The trait of the same
/// name explains the options.
#[proc_macro_derive(FlagConverter, attributes(flags, flag))]
pub fn commands_flag_converter(item: TokenStream) -> TokenStream {
    derives::derive(syn::parse_macro_input!(item), derives::flag_converter).into()
}
