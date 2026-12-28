//! Everything a bot usually needs: `use discord::prelude::*;`.

#[cfg(feature = "voice")]
pub use crate::VoiceClient;
#[cfg(feature = "voice")]
pub use crate::abc::Connectable;
pub use crate::abc::{self, GuildChannel as _, Messageable, PrivateChannel as _, Snowflake};
pub use crate::app_commands;
pub use crate::events;
pub use crate::ext::commands::{self, Bot, BucketType, CommandError, Context, GroupMixin};
pub use crate::ext::tasks::{
    self, LoopExt as _, Start0 as _, Start1 as _, Start2 as _, Start3 as _, Start4 as _, Start5 as _,
    Start6 as _, Start7 as _, Start8 as _,
};
pub use crate::ui::{
    ActionRow, Button, ChannelSelect, Checkbox, CheckboxGroup, Container, FileUpload, FromItem as _, Label,
    LayoutView, MediaGallery, MentionableSelect, Modal, RadioGroup, RoleSelect, Section, Select, Separator,
    TextDisplay, TextInput, Thumbnail, UserSelect, View, ViewState,
};
pub use crate::{
    ButtonStyle, Channel, Client, Color, Colour, Embed, File, Guild, Intents, Interaction, Member,
    MemberOrUser, Message, Object, PermissionOverwrite, Permissions, Role, SelectOption, TextChannel,
    TextStyle, Thread, User, VoiceChannel,
};
pub use crate::{ui, utils};

/// The attributes of discord.py's `@bot.…` decorators.
pub mod bot {
    pub use discordpy_rs_macros::{
        bot_after_invoke as after_invoke, bot_before_invoke as before_invoke, bot_check as check,
        bot_check_once as check_once, bot_command as command, bot_error as error, bot_event as event,
        bot_group as group, bot_hybrid_command as hybrid_command, bot_hybrid_group as hybrid_group,
        bot_listen as listen,
    };

    /// The attributes of discord.py's `@bot.tree.…` decorators.
    pub mod tree {
        pub use discordpy_rs_macros::{
            tree_command as command, tree_context_menu as context_menu, tree_error as error,
        };
    }
}

/// The attributes of discord.py's `@client.…` decorators.
pub mod client {
    pub use discordpy_rs_macros::client_event as event;
}
