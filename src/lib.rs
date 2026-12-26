//! A Rust library for writing Discord bots that feels like discord.py.
//!
//! ```no_run
//! use discord::prelude::*;
//!
//! #[bot::event]
//! async fn on_ready(bot: Bot) {
//!     println!("Logged in as {}", bot.user());
//! }
//!
//! /// Replies with pong.
//! #[bot::command]
//! async fn ping(ctx: Context) {
//!     ctx.send("Pong!").await?;
//! }
//!
//! #[tokio::main]
//! async fn main() -> discord::Result<()> {
//!     let mut intents = Intents::default();
//!     intents.message_content = true;
//!     let bot = commands::Bot::new("!", intents);
//!     bot.run(std::env::var("DISCORD_TOKEN")?).await
//! }
//! ```
#![deny(missing_docs)]
#![deny(unsafe_op_in_unsafe_fn)]
// Parts of the foundation are written ahead of their users. Remove once every module is ported.
#![allow(dead_code, unused_macros)]
#![cfg_attr(docsrs, feature(doc_cfg))]

// Lets the generated `::discord::` paths work in this crate's own tests.
extern crate self as discord;

#[macro_use]
mod macros;

pub mod abc;
pub mod app_commands;
mod asset;
mod backoff;
mod channel;
mod client;
mod colour;
mod embeds;
mod enums;
pub mod errors;
pub mod events;
pub mod ext;
mod file;
mod flags;
mod gateway;
mod guild;
pub mod http;
mod interactions;
mod internal;
mod member;
mod mentions;
mod message;
mod object;
mod permissions;
pub mod prelude;
#[doc(hidden)]
pub mod registry;
mod role;
mod shard;
mod state;
mod threads;
pub mod ui;
mod user;
pub mod utils;

pub use asset::Asset;
pub use channel::*;
pub use client::*;
pub use colour::{Color, Colour};
pub use embeds::*;
pub use enums::*;
pub use errors::*;
pub use ext::commands;
pub use file::File;
pub use flags::*;
pub use guild::*;
pub use interactions::*;
pub use member::*;
pub use mentions::*;
pub use message::*;
pub use object::Object;
pub use permissions::{PermissionOverwrite, Permissions};
pub use role::*;
pub use threads::*;
pub use user::*;

#[doc(hidden)]
pub mod __private {
    pub use crate::ext::commands::converter::CommandParameter;
    pub use crate::ext::commands::core::Arguments;
    pub use crate::registry::*;
    pub use crate::ui::{FromItem, ItemDef, ViewCore, ViewState};
    pub use inventory;
}

/// The version of this library.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
