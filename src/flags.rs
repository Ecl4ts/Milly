//! Bit flags, exposed as structs of `bool` fields.

use crate::enums::UserFlags;

flags! {
    /// Which notifications the system channel of a [`Guild`](crate::Guild) shows.
    ///
    /// The raw bits are inverted by Discord (a set bit suppresses a notification); the fields are not.
    @inverted
    pub struct SystemChannelFlags {
        /// Returns `true` if the system channel is used for member join notifications.
        join_notifications = 0,
        /// Returns `true` if the system channel is used for "Nitro boosting" notifications.
        premium_subscriptions = 1,
        /// Returns `true` if the system channel is used for server setup helpful tips notifications.
        guild_reminder_notifications = 2,
        /// Returns `true` if sticker reply button ("Wave to say hi!") is
        /// shown for member join notifications.
        join_notification_replies = 3,
        /// Returns `true` if role subscription purchase and renewal
        /// notifications are enabled.
        role_subscription_purchase_notifications = 4,
        /// Returns `true` if the role subscription notifications
        /// have a sticker reply button.
        role_subscription_purchase_notification_replies = 5,
        /// Returns `true` if the system channel is used for
        /// emoji added notifications.
        emoji_added = 8,
    }
}

flags! {
    /// Flags on a [`Message`](crate::Message).

    pub struct MessageFlags {
        /// Returns `true` if the message is the original crossposted message.
        crossposted = 0,
        /// Returns `true` if the message was crossposted from another channel.
        is_crossposted = 1,
        /// Returns `true` if the message's embeds have been suppressed.
        suppress_embeds = 2,
        /// Returns `true` if the source message for this crosspost has been deleted.
        source_message_deleted = 3,
        /// Returns `true` if the source message is an urgent message.
        ///
        /// An urgent message is one sent by Discord Trust and Safety.
        urgent = 4,
        /// Returns `true` if the source message is associated with a thread.
        has_thread = 5,
        /// Returns `true` if the source message is ephemeral.
        ephemeral = 6,
        /// Returns `true` if the message is an interaction response and the bot
        /// is "thinking".
        loading = 7,
        /// Returns `true` if the message failed to mention some roles in a thread
        /// and add their members to the thread.
        failed_to_mention_some_roles_in_thread = 8,
        /// Returns `true` if the message will not trigger push and desktop notifications.
        suppress_notifications = 12,
        /// Returns `true` if the message is a voice message.
        voice = 13,
        /// Returns `true` if the message is a forwarded message.
        forwarded = 14,
        /// Returns `true` if the message has Discord's v2 components.
        ///
        /// Does not allow sending any `content`, `embed`, `embeds`, `stickers`, or `poll`.
        components_v2 = 15,
    }
    alias {
        /// Alias for `suppress_notifications`.
        silent / get_silent / set_silent = 0x1000,
    }
}

flags! {
    /// The public badges and flags of a [`User`](crate::User).

    pub struct PublicUserFlags {
        /// Returns `true` if the user is a Discord Employee.
        staff = 0,
        /// Returns `true` if the user is a Discord Partner.
        partner = 1,
        /// Returns `true` if the user is a HypeSquad Events member.
        hypesquad = 2,
        /// Returns `true` if the user is a Bug Hunter.
        bug_hunter = 3,
        /// Returns `true` if the user is a HypeSquad Bravery member.
        hypesquad_bravery = 6,
        /// Returns `true` if the user is a HypeSquad Brilliance member.
        hypesquad_brilliance = 7,
        /// Returns `true` if the user is a HypeSquad Balance member.
        hypesquad_balance = 8,
        /// Returns `true` if the user is an Early Supporter.
        early_supporter = 9,
        /// Returns `true` if the user is a Team User.
        team_user = 10,
        /// Returns `true` if the user is a system user (i.e. represents Discord officially).
        system = 12,
        /// Returns `true` if the user is a Bug Hunter Level 2.
        bug_hunter_level_2 = 14,
        /// Returns `true` if the user is a Verified Bot.
        verified_bot = 16,
        /// Returns `true` if the user is an Early Verified Bot Developer.
        verified_bot_developer = 17,
        /// Returns `true` if the user is a Discord Certified Moderator.
        discord_certified_moderator = 18,
        /// Returns `true` if the user is a bot that only uses HTTP interactions
        /// and is shown in the online member list.
        bot_http_interactions = 19,
        /// Returns `true` if the user is flagged as a spammer by Discord.
        spammer = 20,
        /// Returns `true` if the user is an active developer.
        active_developer = 22,
    }
    alias {
        /// An alias for `verified_bot_developer`.
        early_verified_bot_developer / get_early_verified_bot_developer / set_early_verified_bot_developer = 0x20000,
    }
}

flags! {
    /// Gateway intents: which events Discord sends to the bot.
    ///
    /// `Intents::default()` enables everything except the privileged `presences`, `members` and `message_content`.
    ///
    /// ```
    /// let mut intents = discord::Intents::default();
    /// intents.message_content = true;
    /// ```
    ///
    /// Names that stand for several intents at once, such as `messages`, are methods: `intents.set_messages(false)`.

    pub struct Intents {
        /// Whether guild related events are enabled.
        ///
        /// This corresponds to the following events:
        ///
        /// - `on_guild_join`
        /// - `on_guild_remove`
        /// - `on_guild_available`
        /// - `on_guild_unavailable`
        /// - `on_guild_channel_update`
        /// - `on_guild_channel_create`
        /// - `on_guild_channel_delete`
        /// - `on_guild_channel_pins_update`
        /// - `on_thread_create`
        /// - `on_thread_join`
        /// - `on_thread_update`
        /// - `on_thread_delete`
        ///
        /// This also corresponds to the following attributes and classes in terms of cache:
        ///
        /// - `Client.guilds`
        /// - `Guild` and all its attributes.
        /// - `Client.get_channel`
        /// - `Client.get_all_channels`
        ///
        /// It is highly advisable to leave this intent enabled for your bot to function.
        guilds = 0,
        /// Whether guild member related events are enabled.
        ///
        /// This corresponds to the following events:
        ///
        /// - `on_member_join`
        /// - `on_member_remove`
        /// - `on_member_update`
        /// - `on_user_update`
        /// - `on_thread_member_join`
        /// - `on_thread_member_remove`
        ///
        /// This also corresponds to the following attributes and classes in terms of cache:
        ///
        /// - `Client.get_all_members`
        /// - `Client.get_user`
        /// - `Guild.chunk`
        /// - `Guild.fetch_members`
        /// - `Guild.get_member`
        /// - `Guild.members`
        /// - `Member.roles`
        /// - `Member.nick`
        /// - `Member.premium_since`
        /// - `User.name`
        /// - `User.avatar`
        /// - `User.discriminator`
        /// - `User.global_name`
        ///
        /// For more information go to the `member intent documentation`.
        members = 1,
        /// Whether guild moderation related events are enabled.
        ///
        /// This corresponds to the following events:
        ///
        /// - `on_member_ban`
        /// - `on_member_unban`
        /// - `on_audit_log_entry_create`
        ///
        /// This does not correspond to any attributes or classes in the library in terms of cache.
        moderation = 2,
        /// Whether guild emoji, sticker, and soundboard sound related events are enabled.
        ///
        /// This corresponds to the following events:
        ///
        /// - `on_guild_emojis_update`
        /// - `on_guild_stickers_update`
        /// - `on_soundboard_sound_create`
        /// - `on_soundboard_sound_update`
        /// - `on_soundboard_sound_delete`
        ///
        /// This also corresponds to the following attributes and classes in terms of cache:
        ///
        /// - `Emoji`
        /// - `GuildSticker`
        /// - `SoundboardSound`
        /// - `Client.get_emoji`
        /// - `Client.get_sticker`
        /// - `Client.get_soundboard_sound`
        /// - `Client.emojis`
        /// - `Client.stickers`
        /// - `Client.soundboard_sounds`
        /// - `Guild.emojis`
        /// - `Guild.stickers`
        /// - `Guild.soundboard_sounds`
        expressions = 3,
        /// Whether guild integration related events are enabled.
        ///
        /// This corresponds to the following events:
        ///
        /// - `on_guild_integrations_update`
        /// - `on_integration_create`
        /// - `on_integration_update`
        /// - `on_raw_integration_delete`
        ///
        /// This does not correspond to any attributes or classes in the library in terms of cache.
        integrations = 4,
        /// Whether guild webhook related events are enabled.
        ///
        /// This corresponds to the following events:
        ///
        /// - `on_webhooks_update`
        ///
        /// This does not correspond to any attributes or classes in the library in terms of cache.
        webhooks = 5,
        /// Whether guild invite related events are enabled.
        ///
        /// This corresponds to the following events:
        ///
        /// - `on_invite_create`
        /// - `on_invite_delete`
        ///
        /// This does not correspond to any attributes or classes in the library in terms of cache.
        invites = 6,
        /// Whether guild voice state related events are enabled.
        ///
        /// This corresponds to the following events:
        ///
        /// - `on_voice_state_update`
        ///
        /// This also corresponds to the following attributes and classes in terms of cache:
        ///
        /// - `VoiceChannel.members`
        /// - `VoiceChannel.voice_states`
        /// - `Member.voice`
        voice_states = 7,
        /// Whether guild presence related events are enabled.
        ///
        /// This corresponds to the following events:
        ///
        /// - `on_presence_update`
        ///
        /// This also corresponds to the following attributes and classes in terms of cache:
        ///
        /// - `Member.activities`
        /// - `Member.status`
        /// - `Member.raw_status`
        ///
        /// For more information go to the `presence intent documentation`.
        presences = 8,
        /// Whether guild message related events are enabled.
        ///
        /// See also `dm_messages` for DMs or `messages` for both.
        ///
        /// This corresponds to the following events:
        ///
        /// - `on_message` (only for guilds)
        /// - `on_message_edit` (only for guilds)
        /// - `on_message_delete` (only for guilds)
        /// - `on_raw_message_delete` (only for guilds)
        /// - `on_raw_message_edit` (only for guilds)
        ///
        /// This also corresponds to the following attributes and classes in terms of cache:
        ///
        /// - `Message`
        /// - `Client.cached_messages` (only for guilds)
        ///
        /// Note that due to an implicit relationship this also corresponds to the following events:
        ///
        /// - `on_reaction_add` (only for guilds)
        /// - `on_reaction_remove` (only for guilds)
        /// - `on_reaction_clear` (only for guilds)
        guild_messages = 9,
        /// Whether direct message related events are enabled.
        ///
        /// See also `guild_messages` for guilds or `messages` for both.
        ///
        /// This corresponds to the following events:
        ///
        /// - `on_message` (only for DMs)
        /// - `on_message_edit` (only for DMs)
        /// - `on_message_delete` (only for DMs)
        /// - `on_raw_message_delete` (only for DMs)
        /// - `on_raw_message_edit` (only for DMs)
        ///
        /// This also corresponds to the following attributes and classes in terms of cache:
        ///
        /// - `Message`
        /// - `Client.cached_messages` (only for DMs)
        ///
        /// Note that due to an implicit relationship this also corresponds to the following events:
        ///
        /// - `on_reaction_add` (only for DMs)
        /// - `on_reaction_remove` (only for DMs)
        /// - `on_reaction_clear` (only for DMs)
        dm_messages = 12,
        /// Whether guild message reaction related events are enabled.
        ///
        /// See also `dm_reactions` for DMs or `reactions` for both.
        ///
        /// This corresponds to the following events:
        ///
        /// - `on_reaction_add` (only for guilds)
        /// - `on_reaction_remove` (only for guilds)
        /// - `on_reaction_clear` (only for guilds)
        /// - `on_raw_reaction_add` (only for guilds)
        /// - `on_raw_reaction_remove` (only for guilds)
        /// - `on_raw_reaction_clear` (only for guilds)
        ///
        /// This also corresponds to the following attributes and classes in terms of cache:
        ///
        /// - `Message.reactions` (only for guild messages)
        guild_reactions = 10,
        /// Whether direct message reaction related events are enabled.
        ///
        /// See also `guild_reactions` for guilds or `reactions` for both.
        ///
        /// This corresponds to the following events:
        ///
        /// - `on_reaction_add` (only for DMs)
        /// - `on_reaction_remove` (only for DMs)
        /// - `on_reaction_clear` (only for DMs)
        /// - `on_raw_reaction_add` (only for DMs)
        /// - `on_raw_reaction_remove` (only for DMs)
        /// - `on_raw_reaction_clear` (only for DMs)
        ///
        /// This also corresponds to the following attributes and classes in terms of cache:
        ///
        /// - `Message.reactions` (only for DM messages)
        dm_reactions = 13,
        /// Whether guild and direct message typing related events are enabled.
        ///
        /// See also `dm_typing` for DMs or `typing` for both.
        ///
        /// This corresponds to the following events:
        ///
        /// - `on_typing` (only for guilds)
        ///
        /// This does not correspond to any attributes or classes in the library in terms of cache.
        guild_typing = 11,
        /// Whether guild and direct message typing related events are enabled.
        ///
        /// See also `guild_typing` for guilds or `typing` for both.
        ///
        /// This corresponds to the following events:
        ///
        /// - `on_typing` (only for DMs)
        ///
        /// This does not correspond to any attributes or classes in the library in terms of cache.
        dm_typing = 14,
        /// Whether message content, attachments, embeds and components will be available in messages
        /// which do not meet the following criteria:
        ///
        /// - The message was sent by the client
        /// - The message was sent in direct messages
        /// - The message mentions the client
        ///
        /// This applies to the following events:
        ///
        /// - `on_message`
        /// - `on_message_edit`
        /// - `on_message_delete`
        /// - `on_raw_message_edit`
        ///
        /// For more information go to the `message content intent documentation`.
        message_content = 15,
        /// Whether guild scheduled event related events are enabled.
        ///
        /// This corresponds to the following events:
        ///
        /// - `on_scheduled_event_create`
        /// - `on_scheduled_event_update`
        /// - `on_scheduled_event_delete`
        /// - `on_scheduled_event_user_add`
        /// - `on_scheduled_event_user_remove`
        guild_scheduled_events = 16,
        /// Whether auto moderation configuration related events are enabled.
        ///
        /// This corresponds to the following events:
        ///
        /// - `on_automod_rule_create`
        /// - `on_automod_rule_update`
        /// - `on_automod_rule_delete`
        auto_moderation_configuration = 20,
        /// Whether auto moderation execution related events are enabled.
        ///
        /// This corresponds to the following events:
        /// - `on_automod_action`
        auto_moderation_execution = 21,
        /// Whether guild poll related events are enabled.
        ///
        /// See also `dm_polls` and `polls`.
        ///
        /// This corresponds to the following events:
        ///
        /// - `on_poll_vote_add` (only for guilds)
        /// - `on_poll_vote_remove` (only for guilds)
        /// - `on_raw_poll_vote_add` (only for guilds)
        /// - `on_raw_poll_vote_remove` (only for guilds)
        guild_polls = 24,
        /// Whether direct messages poll related events are enabled.
        ///
        /// See also `guild_polls` and `polls`.
        ///
        /// This corresponds to the following events:
        ///
        /// - `on_poll_vote_add` (only for DMs)
        /// - `on_poll_vote_remove` (only for DMs)
        /// - `on_raw_poll_vote_add` (only for DMs)
        /// - `on_raw_poll_vote_remove` (only for DMs)
        dm_polls = 25,
    }
    alias {
        /// An alias of `moderation`.
        bans / get_bans / set_bans = 0x4,
        /// Alias of `expressions`.
        emojis / get_emojis / set_emojis = 0x8,
        /// Alias of `expressions`.
        emojis_and_stickers / get_emojis_and_stickers / set_emojis_and_stickers = 0x8,
        /// Whether guild and direct message related events are enabled.
        ///
        /// This is a shortcut to set or get both `guild_messages` and `dm_messages`.
        ///
        /// This corresponds to the following events:
        ///
        /// - `on_message` (both guilds and DMs)
        /// - `on_message_edit` (both guilds and DMs)
        /// - `on_message_delete` (both guilds and DMs)
        /// - `on_raw_message_delete` (both guilds and DMs)
        /// - `on_raw_message_edit` (both guilds and DMs)
        ///
        /// This also corresponds to the following attributes and classes in terms of cache:
        ///
        /// - `Message`
        /// - `Client.cached_messages`
        ///
        /// Note that due to an implicit relationship this also corresponds to the following events:
        ///
        /// - `on_reaction_add` (both guilds and DMs)
        /// - `on_reaction_remove` (both guilds and DMs)
        /// - `on_reaction_clear` (both guilds and DMs)
        messages / get_messages / set_messages = 0x1200,
        /// Whether guild and direct message reaction related events are enabled.
        ///
        /// This is a shortcut to set or get both `guild_reactions` and `dm_reactions`.
        ///
        /// This corresponds to the following events:
        ///
        /// - `on_reaction_add` (both guilds and DMs)
        /// - `on_reaction_remove` (both guilds and DMs)
        /// - `on_reaction_clear` (both guilds and DMs)
        /// - `on_raw_reaction_add` (both guilds and DMs)
        /// - `on_raw_reaction_remove` (both guilds and DMs)
        /// - `on_raw_reaction_clear` (both guilds and DMs)
        ///
        /// This also corresponds to the following attributes and classes in terms of cache:
        ///
        /// - `Message.reactions` (both guild and DM messages)
        reactions / get_reactions / set_reactions = 0x2400,
        /// Whether guild and direct message typing related events are enabled.
        ///
        /// This is a shortcut to set or get both `guild_typing` and `dm_typing`.
        ///
        /// This corresponds to the following events:
        ///
        /// - `on_typing` (both guilds and DMs)
        ///
        /// This does not correspond to any attributes or classes in the library in terms of cache.
        typing / get_typing / set_typing = 0x4800,
        /// Whether auto moderation related events are enabled.
        ///
        /// This is a shortcut to set or get both `auto_moderation_configuration`
        /// and `auto_moderation_execution`.
        ///
        /// This corresponds to the following events:
        ///
        /// - `on_automod_rule_create`
        /// - `on_automod_rule_update`
        /// - `on_automod_rule_delete`
        /// - `on_automod_action`
        auto_moderation / get_auto_moderation / set_auto_moderation = 0x300000,
        /// Whether guild and direct messages poll related events are enabled.
        ///
        /// This is a shortcut to set or get both `guild_polls` and `dm_polls`.
        ///
        /// This corresponds to the following events:
        ///
        /// - `on_poll_vote_add` (both guilds and DMs)
        /// - `on_poll_vote_remove` (both guilds and DMs)
        /// - `on_raw_poll_vote_add` (both guilds and DMs)
        /// - `on_raw_poll_vote_remove` (both guilds and DMs)
        polls / get_polls / set_polls = 0x3000000,
    }
}

flags! {
    /// Controls which members are cached.
    ///
    /// The default is everything the enabled intents allow.

    pub struct MemberCacheFlags {
        /// Whether to cache members that are in voice.
        ///
        /// This requires `Intents.voice_states`.
        ///
        /// Members that leave voice are no longer cached.
        voice = 0,
        /// Whether to cache members that joined the guild
        /// or are chunked as part of the initial log in flow.
        ///
        /// This requires `Intents.members`.
        ///
        /// Members that leave the guild are no longer cached.
        joined = 1,
    }
}

flags! {
    /// Flags on an application.

    pub struct ApplicationFlags {
        /// Returns `true` if the application uses at least 100 automod rules across all guilds.
        /// This shows up as a badge in the official client.
        auto_mod_badge = 6,
        /// Returns `true` if the application is verified and is allowed to
        /// receive presence information over the gateway.
        gateway_presence = 12,
        /// Returns `true` if the application is allowed to receive limited
        /// presence information over the gateway.
        gateway_presence_limited = 13,
        /// Returns `true` if the application is verified and is allowed to
        /// receive guild members information over the gateway.
        gateway_guild_members = 14,
        /// Returns `true` if the application is allowed to receive limited
        /// guild members information over the gateway.
        gateway_guild_members_limited = 15,
        /// Returns `true` if the application is currently pending verification
        /// and has hit the guild limit.
        verification_pending_guild_limit = 16,
        /// Returns `true` if the application is embedded within the Discord client.
        embedded = 17,
        /// Returns `true` if the application is verified and is allowed to
        /// read message content in guilds.
        gateway_message_content = 18,
        /// Returns `true` if the application is unverified and is allowed to
        /// read message content in guilds.
        gateway_message_content_limited = 19,
        /// Returns `true` if the application has registered a global application
        /// command. This shows up as a badge in the official client.
        app_commands_badge = 23,
        /// Returns `true` if the application has had at least one global application
        /// command used in the last 30 days.
        active = 24,
    }
}

flags! {
    /// Flags on a guild channel or thread.

    pub struct ChannelFlags {
        /// Returns `true` if the thread is pinned to the forum channel.
        pinned = 1,
        /// Returns `true` if a tag is required to be specified when creating a thread
        /// in a `ForumChannel`.
        require_tag = 4,
        /// Returns `true` if the client hides embedded media download options in a `ForumChannel`.
        /// Only available in media channels.
        hide_media_download_options = 15,
    }
}

flags! {
    /// Word lists that Discord maintains for AutoMod keyword filters.

    pub struct AutoModPresets {
        /// Whether to use the preset profanity filter.
        profanity = 0,
        /// Whether to use the preset sexual content filter.
        sexual_content = 1,
        /// Whether to use the preset slurs filter.
        slurs = 2,
    }
}

flags! {
    /// Where an application command can be used.

    pub struct AppCommandContext {
        /// Whether the context allows usage in a guild.
        guild = 0,
        /// Whether the context allows usage in a DM channel.
        dm_channel = 1,
        /// Whether the context allows usage in a DM or a GDM channel.
        private_channel = 2,
    }
}

flags! {
    /// Where an application can be installed.

    pub struct AppInstallationType {
        /// Whether the integration is a guild install.
        guild = 0,
        /// Whether the integration is a user install.
        user = 1,
    }
}

flags! {
    /// Flags on a guild [`Member`](crate::Member).

    pub struct MemberFlags {
        /// Returns `true` if the member left and rejoined the `Member.guild`.
        did_rejoin = 0,
        /// Returns `true` if the member has completed onboarding.
        completed_onboarding = 1,
        /// Returns `true` if the member can bypass the guild verification requirements.
        bypasses_verification = 2,
        /// Returns `true` if the member has started onboarding.
        started_onboarding = 3,
        /// Returns `true` if the member is a guest and can only access
        /// the voice channel they were invited to.
        guest = 4,
        /// Returns `true` if the member has started Server Guide new member actions.
        started_home_actions = 5,
        /// Returns `true` if the member has completed Server Guide new member actions.
        completed_home_actions = 6,
        /// Returns `true` if the member's username, nickname, or global name has been
        /// blocked by AutoMod.
        automod_quarantined_username = 7,
        /// Returns `true` if the member's guild tag has been
        /// blocked by AutoMod.
        automod_quarantined_guild_tag = 10,
        /// Returns `true` if the member has dismissed the DM settings upsell.
        dm_settings_upsell_acknowledged = 9,
    }
}

flags! {
    /// Flags on an `Attachment`.

    pub struct AttachmentFlags {
        /// Returns `true` if the attachment is a clip.
        clip = 0,
        /// Returns `true` if the attachment is a thumbnail.
        thumbnail = 1,
        /// Returns `true` if the attachment has been edited using the remix feature.
        remix = 2,
        /// Returns `true` if the attachment was marked as a spoiler.
        spoiler = 3,
        /// Returns `true` if the attachment was flagged as sensitive content.
        contains_explicit_media = 4,
        /// Returns `true` if the attachment is an animated image.
        animated = 5,
    }
}

flags! {
    /// Flags on a [`Role`](crate::Role).

    pub struct RoleFlags {
        /// Returns `true` if the role can be selected by members in an onboarding prompt.
        in_prompt = 0,
    }
}

flags! {
    /// Flags on an `SKU`.

    pub struct SKUFlags {
        /// Returns `true` if the SKU is available for purchase.
        available = 2,
        /// Returns `true` if the SKU is a guild subscription.
        guild_subscription = 7,
        /// Returns `true` if the SKU is a user subscription.
        user_subscription = 8,
    }
}

flags! {
    /// Flags on an [`Embed`](crate::Embed).

    pub struct EmbedFlags {
        /// Returns `true` if the embed was flagged as sensitive content.
        contains_explicit_media = 4,
        /// Returns `true` if the embed is a reply to an activity card, and is no
        /// longer displayed.
        content_inventory_entry = 5,
    }
}

flags! {
    /// Flags on an `Invite`.

    pub struct InviteFlags {
        /// Returns `true` if this is a guest invite for a voice channel.
        guest = 0,
    }
}

impl Intents {
    /// Everything enabled, including privileged intents.
    pub const fn all() -> Self {
        Self::from_bits(Self::KNOWN)
    }

    /// Everything disabled.
    pub const fn none() -> Self {
        Self::from_bits(0)
    }

    /// Everything except the privileged `presences`, `members` and `message_content`.
    ///
    /// This is an inherent method and not the `Default` implementation, which is the same.
    #[allow(clippy::should_implement_trait)]
    pub const fn default() -> Self {
        Self::all().presences(false).members(false).message_content(false)
    }
}

impl PublicUserFlags {
    /// Every public flag that is set, as enum members.
    pub fn all(&self) -> Vec<UserFlags> {
        let value = self.value();
        UserFlags::MEMBERS.iter().copied().filter(|flag| value & flag.value() as u64 != 0).collect()
    }
}

impl MemberCacheFlags {
    /// Caches everything.
    pub const fn all() -> Self {
        Self::from_bits(Self::KNOWN)
    }

    /// Caches nothing.
    pub const fn none() -> Self {
        Self::from_bits(0)
    }

    /// Caches as much as the intents allow.
    pub const fn from_intents(intents: &Intents) -> Self {
        Self::none().joined(intents.members).voice(intents.voice_states)
    }

    pub(crate) fn verify_intents(&self, intents: &Intents) -> crate::Result<()> {
        if self.voice && !intents.voice_states {
            return Err(crate::Error::value("MemberCacheFlags.voice requires Intents.voice_states"));
        }
        if self.joined && !intents.members {
            return Err(crate::Error::value("MemberCacheFlags.joined requires Intents.members"));
        }
        Ok(())
    }
}

/// Flags that Discord sends as a list of numbers instead of a bit field.
macro_rules! array_flags {
    ($($name:ident from $offset:literal),*) => { $(
        impl $name {
            /// Everything enabled.
            pub const fn all() -> Self { Self::from_bits(Self::KNOWN) }

            /// Everything disabled.
            pub const fn none() -> Self { Self::from_bits(0) }

            /// Builds the flags from the list of numbers that Discord uses.
            pub fn from_array(values: &[u8]) -> Self {
                let mut bits = 0;
                for value in values {
                    if let Some(shift) = value.checked_sub($offset).filter(|shift| *shift < 64) { bits |= 1u64 << shift; }
                }
                Self::from_bits(bits)
            }

            /// The list of numbers that Discord uses.
            pub fn to_array(&self) -> Vec<u8> {
                let bits = self.value();
                (0..64u8).filter(|i| bits & (1 << i) != 0).map(|i| i + $offset).collect()
            }
        }
    )* };
}
array_flags!(AutoModPresets from 1, AppCommandContext from 0, AppInstallationType from 0);

impl AppCommandContext {
    /// The number Discord uses for guilds.
    pub const GUILD: u8 = 0;
    /// The number Discord uses for the DM channel with the bot.
    pub const DM_CHANNEL: u8 = 1;
    /// The number Discord uses for other DMs and group DMs.
    pub const PRIVATE_CHANNEL: u8 = 2;

    /// These contexts plus those that `other` allows.
    ///
    /// In discord.py a context can also be unset, so there `other` can take contexts away.
    #[must_use]
    pub fn merge(self, other: Self) -> Self {
        Self::from_bits(self.value() | other.value())
    }
}

impl AppInstallationType {
    /// The number Discord uses for installs to a guild.
    pub const GUILD: u8 = 0;
    /// The number Discord uses for installs to a user.
    pub const USER: u8 = 1;

    /// These installs plus those that `other` allows.
    ///
    /// In discord.py an install type can also be unset, so there `other` can take types away.
    #[must_use]
    pub fn merge(self, other: Self) -> Self {
        Self::from_bits(self.value() | other.value())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_intents_leave_out_privileged_ones() {
        let intents = Intents::default();
        assert!(!intents.presences && !intents.members && !intents.message_content);
        assert!(intents.guilds && intents.get_messages());
        assert_eq!(Intents::all().value(), Intents::KNOWN);
    }

    #[test]
    fn combined_intents_set_every_bit() {
        let mut intents = Intents::none();
        intents.set_messages(true);
        assert!(intents.guild_messages && intents.dm_messages);
        intents.dm_messages = false;
        assert!(!intents.get_messages());
        assert_eq!(intents.value(), 1 << 9);
    }

    #[test]
    fn system_channel_flags_are_inverted() {
        let flags = SystemChannelFlags::from_value(0);
        assert!(flags.join_notifications && flags.premium_subscriptions);
        let flags = SystemChannelFlags::from_value(1);
        assert!(!flags.join_notifications && flags.premium_subscriptions);
        assert_eq!(flags.value(), 1);
        assert_eq!(flags.join_notifications(true).value(), 0);
    }

    #[test]
    fn unknown_bits_are_kept() {
        let flags = MessageFlags::from_value(1 << 40 | 1);
        assert!(flags.crossposted);
        assert_eq!(flags.value(), 1 << 40 | 1);
    }

    #[test]
    fn operators_and_iteration() {
        let a = MemberCacheFlags::none().voice(true);
        let b = MemberCacheFlags::none().joined(true);
        assert_eq!(a | b, MemberCacheFlags::all());
        assert_eq!((a | b) & a, a);
        assert_eq!((a | b) ^ a, b);
        assert_eq!(!a, b);
        assert_eq!(a.iter().collect::<Vec<_>>(), [("voice", true), ("joined", false)]);
        assert!(a.any() && !MemberCacheFlags::none().any());
    }

    #[test]
    fn member_cache_flags_need_matching_intents() {
        let flags = MemberCacheFlags::from_intents(&Intents::default());
        assert!(flags.voice && !flags.joined);
        assert!(MemberCacheFlags::all().verify_intents(&Intents::default()).is_err());
        assert!(flags.verify_intents(&Intents::default()).is_ok());
    }

    #[test]
    fn array_flags_convert_both_ways() {
        assert_eq!(AutoModPresets::from_array(&[1, 3]).to_array(), [1, 3]);
        assert!(AutoModPresets::from_array(&[1]).profanity);
        assert_eq!(AppCommandContext::from_array(&[0, 2]).to_array(), [0, 2]);
        assert_eq!(AppInstallationType::all().to_array(), [0, 1]);
    }

    #[test]
    fn user_flags_list() {
        assert_eq!(
            PublicUserFlags::from_value(1 | 64).all(),
            [UserFlags::Staff, UserFlags::HypesquadBravery]
        );
    }
}
