//! Discord.rs: a Rust library for writing Discord bots that feels like discord.py.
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
#![cfg_attr(docsrs, feature(doc_cfg))]
// Without the gateway much of the cache is only there for its types.
#![cfg_attr(not(feature = "gateway"), allow(dead_code, unused_imports))]

// Lets the generated `::discord::` paths work in this crate's own tests.
extern crate self as discord;

#[macro_use]
mod macros;

mod activity;
mod appinfo;
mod asset;
mod attachment;
mod audit_logs;
mod automod;
mod backoff;
mod channel;
mod channel_requests;
mod client;
mod collectible;
mod colour;
mod components;
mod embeds;
mod emoji;
mod enums;
mod file;
mod flags;
mod gateway;
mod guild;
mod guild_channel;
mod guild_requests;
mod integrations;
mod interactions;
mod internal;
mod invite;
mod member;
mod mentions;
mod message;
mod object;
#[cfg(feature = "voice")]
mod oggparse;
mod onboarding;
mod partial_emoji;
mod permissions;
#[cfg(feature = "voice")]
mod player;
mod poll;
mod presences;
mod primary_guild;
mod raw_models;
mod reaction;
mod ready;
mod role;
mod scheduled_event;
mod shard;
mod sku;
mod soundboard;
mod stage_instance;
mod state;
mod state_events;
mod sticker;
mod team;
mod template;
mod threads;
mod user;
#[cfg(feature = "voice")]
mod voice_client;
#[cfg(feature = "voice")]
mod voice_state;
mod webhook;
mod welcome_screen;
mod widget;

pub mod abc;
pub mod app_commands;
pub mod errors;
pub mod events;
pub mod ext;
pub mod http;
#[cfg(feature = "voice")]
pub mod opus;
pub mod prelude;
#[doc(hidden)]
pub mod registry;
pub mod ui;
pub mod utils;

pub use activity::*;
pub use appinfo::*;
pub use asset::Asset;
pub use attachment::*;
pub use audit_logs::*;
pub use automod::*;
pub use channel::*;
pub use channel_requests::*;
pub use client::*;
pub use collectible::Collectible;
pub use colour::{Color, Colour};
pub use compact_str::CompactString;
pub use components::*;
pub use embeds::*;
pub use emoji::*;
pub use enums::*;
pub use errors::*;
pub use ext::commands;
pub use ext::tasks;
pub use file::File;
pub use flags::*;
pub use guild::*;
pub use guild_channel::OverwriteTarget;
pub use guild_requests::*;
pub use integrations::*;
pub use interactions::*;
pub use invite::*;
pub use member::*;
pub use mentions::*;
pub use message::*;
pub use object::Object;
pub use onboarding::*;
pub use partial_emoji::PartialEmoji;
pub use permissions::{PermissionOverwrite, Permissions};
#[cfg(feature = "voice")]
pub use player::*;
pub use poll::*;
pub use presences::{ClientStatus, RawPresenceUpdateEvent};
pub use primary_guild::PrimaryGuild;
pub use raw_models::*;
pub use reaction::*;
pub use role::*;
pub use scheduled_event::*;
pub use shard::{AutoShardedClient, SessionStartLimits, ShardInfo};
pub use sku::*;
pub use soundboard::*;
pub use stage_instance::*;
pub use sticker::*;
pub use team::{Team, TeamMember};
pub use template::*;
pub use threads::*;
pub use user::*;
#[cfg(feature = "voice")]
pub use voice_client::{
    ConnectVoice, DisconnectVoice, MoveVoice, Play, VoiceClient, VoiceProtocol, VoiceServerUpdate,
};
pub use webhook::*;
pub use welcome_screen::*;
pub use widget::*;

#[doc(hidden)]
pub mod __private {
    pub use crate::app_commands::commands::{ParameterData, shorten};
    pub use crate::app_commands::transformers::{
        NotSlash, Probe, UnionOptions, check_choices, choice_index, choices_type, mismatch, union_option,
    };
    pub use crate::ext::commands::cog::CogDefinition;
    pub use crate::ext::commands::converter::CommandParameter;
    pub use crate::ext::commands::converter::{Given, bad_literal, bad_union, native_option};
    pub use crate::ext::commands::core::Arguments;
    pub use crate::ext::commands::flags::{
        Flag, FlagOptions, convert_flags, default_flags, flag_value, flags_option,
    };
    pub use crate::registry::*;
    pub use crate::ui::{Fields, FromItem, ItemDef, NamedItem, NoFields, ViewCore, ViewState};
    pub use inventory;
}

/// Another spelling of [`ExpireBehaviour`].
pub type ExpireBehavior = ExpireBehaviour;

/// The version of this library.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct Readme;

#[cfg(doctest)]
#[doc = include_str!("../MIGRATING.md")]
struct Migrating;
