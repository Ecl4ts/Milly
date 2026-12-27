//! Application commands: slash commands, context menus and the tree that holds them.

pub mod checks;
pub mod commands;
pub mod errors;
pub mod models;
pub mod namespace;
pub mod transformers;
pub mod translator;
pub mod tree;

pub use crate::ext::commands::{Range, Timestamp};
pub use checks::{Check, Cooldown, CooldownCheck, IntoCheck, check};
pub use commands::{AnyCommand, Command, ContextMenu, ContextMenuTarget, Group, Parameter};
pub use discordpy_rs_macros::{
    AppEnum as Enum, AppUnion as Union,
    app_allowed_contexts as allowed_contexts, app_allowed_installs as allowed_installs,
    app_autocomplete as autocomplete, app_check as check, app_choices as choices, app_command as command,
    app_context_menu as context_menu, app_default_permissions as default_permissions,
    app_describe as describe, app_dm_only as dm_only, app_error as error, app_group as group,
    app_guild_install as guild_install, app_guild_only as guild_only, app_guilds as guilds,
    app_private_channel_only as private_channel_only, app_rename as rename, app_user_install as user_install,
};
pub use errors::{AppCommandError, CheckFailure};
pub use models::*;
pub use namespace::{Namespace, OptionValue};
pub use transformers::{ChoiceType, SlashParameter, Transform, Transformer};
pub use translator::*;
pub use tree::{CommandTree, IntoAppCommand, IntoTranslator};

pub use crate::flags::{AppCommandContext, AppInstallationType};
