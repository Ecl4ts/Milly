//! The prefix command framework, ported from `discord.ext.commands`.

pub mod bot;
pub mod checks;
pub mod cog;
pub mod context;
pub mod converter;
pub mod converters;
pub mod cooldowns;
pub mod core;
pub mod errors;
pub mod flags;
pub mod help;
pub mod hybrid;
pub mod parameters;
pub mod view;

pub use bot::{AddCog, AutoShardedBot, Bot, IntoPrefix, Origin, Prefix, when_mentioned, when_mentioned_or};
pub use checks::{
    Check, IntoCheck, bot_has_any_role, bot_has_guild_permissions, bot_has_permissions, bot_has_role, check,
    check_any, dm_only, guild_only, has_any_role, has_guild_permissions, has_permissions, has_role, is_nsfw,
    is_owner,
};
pub use cog::{AnyCog, Cog};
pub use context::{Context, Reinvoke};
pub use converter::{Converter, Greedy, ParameterType, run_converters};
pub use converters::{Range, RangeValue, Timestamp, clean_content};
pub use cooldowns::{BucketType, ConcurrencySlot, Cooldown, CooldownMapping, MaxConcurrency};
pub use core::{Command, Group, GroupMixin, IntoArguments, IntoCommand};
pub use discordpy_rs_macros::{
    FlagConverter, Literal, Union, commands_after_invoke as after_invoke,
    commands_before_invoke as before_invoke, commands_bot_has_any_role as bot_has_any_role,
    commands_bot_has_guild_permissions as bot_has_guild_permissions,
    commands_bot_has_permissions as bot_has_permissions, commands_bot_has_role as bot_has_role,
    commands_check as check, commands_check_any as check_any, commands_cog as cog,
    commands_command as command, commands_cooldown as cooldown, commands_dm_only as dm_only,
    commands_dynamic_cooldown as dynamic_cooldown, commands_error as error, commands_group as group,
    commands_group_cog as group_cog, commands_guild_only as guild_only,
    commands_has_any_role as has_any_role, commands_has_guild_permissions as has_guild_permissions,
    commands_has_permissions as has_permissions, commands_has_role as has_role,
    commands_hybrid_command as hybrid_command, commands_hybrid_group as hybrid_group,
    commands_is_nsfw as is_nsfw, commands_is_owner as is_owner, commands_listener as listener,
    commands_max_concurrency as max_concurrency, commands_setup as setup, commands_teardown as teardown,
};
pub use errors::*;
pub use flags::{Flag, FlagConverter, FlagValue};
pub use help::{
    AnyHelpCommand, BaseHelpCommand, BotMapping, DefaultHelpCommand, HelpCommand, HelpDestination,
    HelpEntity, HelpParent, IntoHelpCommand, MinimalHelpCommand, Paginator,
};
pub use parameters::{Author, ContextDefault, CurrentChannel, CurrentGuild, Parameter, ParameterKind};
pub use view::StringView;
