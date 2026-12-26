//! Attribute and derive macros for `discordpy-rs`. Use them through that crate, not directly.
#![deny(missing_docs)]

mod args;
mod command;
mod events;
mod func;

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

/// Handles the errors of one command, like `@ping.error`: `#[bot::error(ping)]`.
#[proc_macro_attribute]
pub fn bot_error(args: TokenStream, item: TokenStream) -> TokenStream {
    expand(args, item, "error", "None", command::error)
}
