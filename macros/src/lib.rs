//! Attribute and derive macros for `discordpy-rs`. Use them through that crate, not directly.
#![deny(missing_docs)]

mod args;
mod command;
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
