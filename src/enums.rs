//! Enumerations used throughout the library.
//!
//! Discord adds values without notice, so every enum has an `Other` variant that keeps the raw
//! value instead of failing.

int_enum! {
    /// Specifies the type of channel.
    display name;
    pub enum ChannelType {
        /// A text channel.
        Text = 0 => "text",
        /// A private text channel. Also called a direct message.
        Private = 1 => "private",
        /// A voice channel.
        Voice = 2 => "voice",
        /// A private group text channel.
        Group = 3 => "group",
        /// A category channel.
        Category = 4 => "category",
        /// A guild news channel.
        News = 5 => "news",
        /// A news thread.
        NewsThread = 10 => "news_thread",
        /// A public thread.
        PublicThread = 11 => "public_thread",
        /// A private thread.
        PrivateThread = 12 => "private_thread",
        /// A guild stage voice channel.
        StageVoice = 13 => "stage_voice",
        /// A forum channel.
        Forum = 15 => "forum",
        /// A media channel.
        Media = 16 => "media",
    }
}

int_enum! {
    /// Represents the type of a message reference.
    display qualified;
    pub enum MessageReferenceType {
        /// A standard reference used by message replies (`MessageType.reply`),
        /// crossposted messaged created by a followed channel integration, and messages of type:
        ///
        /// - `MessageType.pins_add`
        /// - `MessageType.channel_follow_add`
        /// - `MessageType.thread_created`
        /// - `MessageType.thread_starter_message`
        /// - `MessageType.poll_result`
        /// - `MessageType.context_menu_command`
        Default = 0 => "default",
        /// A forwarded message.
        Forward = 1 => "forward",
    }
    alias {
        /// An alias for `default`.
        Reply = Default,
    }
}

int_enum! {
    /// Specifies the type of `Message`. This is used to denote if a message
    /// is to be interpreted as a system message or a regular message.
    display qualified;
    pub enum MessageType {
        /// The default message type. This is the same as regular messages.
        Default = 0 => "default",
        /// The system message when a user is added to a group private
        /// message or a thread.
        RecipientAdd = 1 => "recipient_add",
        /// The system message when a user is removed from a group private
        /// message or a thread.
        RecipientRemove = 2 => "recipient_remove",
        /// The system message denoting call state, e.g. missed call, started call,
        /// etc.
        Call = 3 => "call",
        /// The system message denoting that a channel's name has been changed.
        ChannelNameChange = 4 => "channel_name_change",
        /// The system message denoting that a channel's icon has been changed.
        ChannelIconChange = 5 => "channel_icon_change",
        /// The system message denoting that a pinned message has been added to a channel.
        PinsAdd = 6 => "pins_add",
        /// The system message denoting that a new member has joined a Guild.
        NewMember = 7 => "new_member",
        /// The system message denoting that a member has "nitro boosted" a guild.
        PremiumGuildSubscription = 8 => "premium_guild_subscription",
        /// The system message denoting that a member has "nitro boosted" a guild
        /// and it achieved level 1.
        PremiumGuildTier1 = 9 => "premium_guild_tier_1",
        /// The system message denoting that a member has "nitro boosted" a guild
        /// and it achieved level 2.
        PremiumGuildTier2 = 10 => "premium_guild_tier_2",
        /// The system message denoting that a member has "nitro boosted" a guild
        /// and it achieved level 3.
        PremiumGuildTier3 = 11 => "premium_guild_tier_3",
        /// The system message denoting that an announcement channel has been followed.
        ChannelFollowAdd = 12 => "channel_follow_add",
        /// The system message denoting that a member is streaming in the guild.
        GuildStream = 13 => "guild_stream",
        /// The system message denoting that the guild is no longer eligible for Server
        /// Discovery.
        GuildDiscoveryDisqualified = 14 => "guild_discovery_disqualified",
        /// The system message denoting that the guild has become eligible again for Server
        /// Discovery.
        GuildDiscoveryRequalified = 15 => "guild_discovery_requalified",
        /// The system message denoting that the guild has failed to meet the Server
        /// Discovery requirements for one week.
        GuildDiscoveryGracePeriodInitialWarning = 16 => "guild_discovery_grace_period_initial_warning",
        /// The system message denoting that the guild has failed to meet the Server
        /// Discovery requirements for 3 weeks in a row.
        GuildDiscoveryGracePeriodFinalWarning = 17 => "guild_discovery_grace_period_final_warning",
        /// The system message denoting that a thread has been created. This is only
        /// sent if the thread has been created from an older message. The period of time
        /// required for a message to be considered old cannot be relied upon and is up to
        /// Discord.
        ThreadCreated = 18 => "thread_created",
        /// The system message denoting that the author is replying to a message.
        Reply = 19 => "reply",
        /// The system message denoting that a slash command was executed.
        ChatInputCommand = 20 => "chat_input_command",
        /// The system message denoting the message in the thread that is the one that started the
        /// thread's conversation topic.
        ThreadStarterMessage = 21 => "thread_starter_message",
        /// The system message sent as a reminder to invite people to the guild.
        GuildInviteReminder = 22 => "guild_invite_reminder",
        /// The system message denoting that a context menu command was executed.
        ContextMenuCommand = 23 => "context_menu_command",
        /// The system message sent when an AutoMod rule is triggered. This is only
        /// sent if the rule is configured to sent an alert when triggered.
        AutoModerationAction = 24 => "auto_moderation_action",
        /// The system message sent when a user purchases or renews a role subscription.
        RoleSubscriptionPurchase = 25 => "role_subscription_purchase",
        /// The system message sent when a user is given an advertisement to purchase a premium tier for
        /// an application during an interaction.
        InteractionPremiumUpsell = 26 => "interaction_premium_upsell",
        /// The system message sent when the stage starts.
        StageStart = 27 => "stage_start",
        /// The system message sent when the stage ends.
        StageEnd = 28 => "stage_end",
        /// The system message sent when the stage speaker changes.
        StageSpeaker = 29 => "stage_speaker",
        /// The system message sent when a user is requesting to speak by raising their hands.
        StageRaiseHand = 30 => "stage_raise_hand",
        /// The system message sent when the stage topic changes.
        StageTopic = 31 => "stage_topic",
        /// The system message sent when an application's premium subscription is purchased for the guild.
        GuildApplicationPremiumSubscription = 32 => "guild_application_premium_subscription",
        /// The system message sent when security actions is enabled.
        GuildIncidentAlertModeEnabled = 36 => "guild_incident_alert_mode_enabled",
        /// The system message sent when security actions is disabled.
        GuildIncidentAlertModeDisabled = 37 => "guild_incident_alert_mode_disabled",
        /// The system message sent when a raid is reported.
        GuildIncidentReportRaid = 38 => "guild_incident_report_raid",
        /// The system message sent when a false alarm is reported.
        GuildIncidentReportFalseAlarm = 39 => "guild_incident_report_false_alarm",
        /// The system message sent when a purchase is made in the guild.
        PurchaseNotification = 44 => "purchase_notification",
        /// The system message sent when a poll has closed.
        PollResult = 46 => "poll_result",
        /// The system message sent when a custom emoji is added to the guild.
        EmojiAdded = 63 => "emoji_added",
    }
}

int_enum! {
    /// The SpeakingState enumeration.
    display name;
    pub enum SpeakingState {
        /// The `none` member.
        None = 0 => "none",
        /// The `voice` member.
        Voice = 1 => "voice",
        /// The `soundshare` member.
        Soundshare = 2 => "soundshare",
        /// The `priority` member.
        Priority = 4 => "priority",
    }
}

int_enum! {
    /// Specifies a `Guild`'s verification level, which is the criteria in
    /// which a member must meet before being able to send messages to the guild.
    display name;
    pub enum VerificationLevel {
        /// No criteria set.
        None = 0 => "none",
        /// Member must have a verified email on their Discord account.
        Low = 1 => "low",
        /// Member must have a verified email and be registered on Discord for more
        /// than five minutes.
        Medium = 2 => "medium",
        /// Member must have a verified email, be registered on Discord for more
        /// than five minutes, and be a member of the guild itself for more than
        /// ten minutes.
        High = 3 => "high",
        /// Member must have a verified phone on their Discord account.
        Highest = 4 => "highest",
    }
}

int_enum! {
    /// Specifies a `Guild`'s explicit content filter, which is the machine
    /// learning algorithms that Discord uses to detect if an image contains
    /// pornography or otherwise explicit content.
    display name;
    pub enum ContentFilter {
        /// The guild does not have the content filter enabled.
        Disabled = 0 => "disabled",
        /// The guild has the content filter enabled for members without a role.
        NoRole = 1 => "no_role",
        /// The guild has the content filter enabled for every member.
        AllMembers = 2 => "all_members",
    }
}

str_enum! {
    /// Specifies a `Member` 's status.
    display value;
    pub enum Status {
        /// The member is online.
        Online = "online" => "online",
        /// The member is offline.
        Offline = "offline" => "offline",
        /// The member is idle.
        Idle = "idle" => "idle",
        /// The member is "Do Not Disturb".
        Dnd = "dnd" => "dnd",
        /// The member is "invisible". In reality, this is only used when sending
        /// a presence a la `Client.change_presence`. When you receive a
        /// user's presence this will be `offline` instead.
        Invisible = "invisible" => "invisible",
    }
    alias {
        /// An alias for `dnd`.
        DoNotDisturb = Dnd,
    }
}

int_enum! {
    /// Represents the default avatar of a Discord `User`
    display name;
    pub enum DefaultAvatar {
        /// Represents the default avatar with the colour blurple.
        /// See also `Colour.blurple`
        Blurple = 0 => "blurple",
        /// Represents the default avatar with the colour grey.
        /// See also `Colour.greyple`
        Grey = 1 => "grey",
        /// Represents the default avatar with the colour green.
        /// See also `Colour.green`
        Green = 2 => "green",
        /// Represents the default avatar with the colour orange.
        /// See also `Colour.orange`
        Orange = 3 => "orange",
        /// Represents the default avatar with the colour red.
        /// See also `Colour.red`
        Red = 4 => "red",
        /// Represents the default avatar with the colour pink.
        /// See also `Colour.pink`
        Pink = 5 => "pink",
    }
    alias {
        /// An alias for `grey`.
        Gray = Grey,
    }
}

int_enum! {
    /// Specifies whether a `Guild` has notifications on for all messages or mentions only by default.
    display qualified;
    pub enum NotificationLevel {
        /// Members receive notifications for every message regardless of them being mentioned.
        AllMessages = 0 => "all_messages",
        /// Members receive notifications for messages they are mentioned in.
        OnlyMentions = 1 => "only_mentions",
    }
}

int_enum! {
    /// Represents the category that the `AuditLogAction` belongs to.
    ///
    /// This can be retrieved via `AuditLogEntry.category`.
    display qualified;
    pub enum AuditLogActionCategory {
        /// The action is the creation of something.
        Create = 1 => "create",
        /// The action is the deletion of something.
        Delete = 2 => "delete",
        /// The action is the update of something.
        Update = 3 => "update",
    }
}

int_enum! {
    /// Represents the type of action being done for a `AuditLogEntry`,
    /// which is retrievable via `Guild.audit_logs`.
    display qualified;
    pub enum AuditLogAction {
        /// The guild has updated. Things that trigger this include:
        ///
        /// - Changing the guild vanity URL
        /// - Changing the guild invite splash
        /// - Changing the guild AFK channel or timeout
        /// - Changing the guild voice server region
        /// - Changing the guild icon, banner, or discovery splash
        /// - Changing the guild moderation settings
        /// - Changing things related to the guild widget
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `Guild`.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.afk_channel`
        /// - `AuditLogDiff.system_channel`
        /// - `AuditLogDiff.afk_timeout`
        /// - `AuditLogDiff.default_notifications`
        /// - `AuditLogDiff.explicit_content_filter`
        /// - `AuditLogDiff.mfa_level`
        /// - `AuditLogDiff.name`
        /// - `AuditLogDiff.owner`
        /// - `AuditLogDiff.splash`
        /// - `AuditLogDiff.discovery_splash`
        /// - `AuditLogDiff.icon`
        /// - `AuditLogDiff.banner`
        /// - `AuditLogDiff.vanity_url_code`
        /// - `AuditLogDiff.description`
        /// - `AuditLogDiff.preferred_locale`
        /// - `AuditLogDiff.prune_delete_days`
        /// - `AuditLogDiff.public_updates_channel`
        /// - `AuditLogDiff.rules_channel`
        /// - `AuditLogDiff.verification_level`
        /// - `AuditLogDiff.widget_channel`
        /// - `AuditLogDiff.widget_enabled`
        /// - `AuditLogDiff.premium_progress_bar_enabled`
        /// - `AuditLogDiff.system_channel_flags`
        GuildUpdate = 1 => "guild_update",
        /// A new channel was created.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// either a `abc.GuildChannel` or `Object` with an ID.
        ///
        /// A more filled out object in the `Object` case can be found
        /// by using `AuditLogEntry.after`.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.name`
        /// - `AuditLogDiff.type`
        /// - `AuditLogDiff.overwrites`
        ChannelCreate = 10 => "channel_create",
        /// A channel was updated. Things that trigger this include:
        ///
        /// - The channel name or topic was changed
        /// - The channel bitrate was changed
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `abc.GuildChannel` or `Object` with an ID.
        ///
        /// A more filled out object in the `Object` case can be found
        /// by using `AuditLogEntry.after` or `AuditLogEntry.before`.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.name`
        /// - `AuditLogDiff.type`
        /// - `AuditLogDiff.position`
        /// - `AuditLogDiff.overwrites`
        /// - `AuditLogDiff.topic`
        /// - `AuditLogDiff.bitrate`
        /// - `AuditLogDiff.rtc_region`
        /// - `AuditLogDiff.video_quality_mode`
        /// - `AuditLogDiff.default_auto_archive_duration`
        /// - `AuditLogDiff.nsfw`
        /// - `AuditLogDiff.slowmode_delay`
        /// - `AuditLogDiff.user_limit`
        ChannelUpdate = 11 => "channel_update",
        /// A channel was deleted.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// an `Object` with an ID.
        ///
        /// A more filled out object can be found by using the
        /// `AuditLogEntry.before` object.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.name`
        /// - `AuditLogDiff.type`
        /// - `AuditLogDiff.overwrites`
        /// - `AuditLogDiff.flags`
        /// - `AuditLogDiff.nsfw`
        /// - `AuditLogDiff.slowmode_delay`
        ChannelDelete = 12 => "channel_delete",
        /// A channel permission overwrite was created.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `abc.GuildChannel` or `Object` with an ID.
        ///
        /// When this is the action, the type of `AuditLogEntry.extra` is
        /// either a `Role` or `Member`. If the object is not found
        /// then it is a `Object` with an ID being filled, a name, and a
        /// `type` attribute set to either `'role'` or `'member'` to help
        /// dictate what type of ID it is.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.deny`
        /// - `AuditLogDiff.allow`
        /// - `AuditLogDiff.id`
        /// - `AuditLogDiff.type`
        OverwriteCreate = 13 => "overwrite_create",
        /// A channel permission overwrite was changed, this is typically
        /// when the permission values change.
        ///
        /// See `overwrite_create` for more information on how the
        /// `AuditLogEntry.target` and `AuditLogEntry.extra` fields
        /// are set.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.deny`
        /// - `AuditLogDiff.allow`
        /// - `AuditLogDiff.id`
        /// - `AuditLogDiff.type`
        OverwriteUpdate = 14 => "overwrite_update",
        /// A channel permission overwrite was deleted.
        ///
        /// See `overwrite_create` for more information on how the
        /// `AuditLogEntry.target` and `AuditLogEntry.extra` fields
        /// are set.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.deny`
        /// - `AuditLogDiff.allow`
        /// - `AuditLogDiff.id`
        /// - `AuditLogDiff.type`
        OverwriteDelete = 15 => "overwrite_delete",
        /// A member was kicked.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `User` or `Object` who got kicked.
        ///
        /// When this is the action, the type of `AuditLogEntry.extra` is
        /// set to an unspecified proxy object with one attribute:
        ///
        /// - `integration_type`: An optional string that denotes the type of integration that did the action.
        ///
        /// When this is the action, `AuditLogEntry.changes` is empty.
        Kick = 20 => "kick",
        /// A member prune was triggered.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// set to `None`.
        ///
        /// When this is the action, the type of `AuditLogEntry.extra` is
        /// set to an unspecified proxy object with two attributes:
        ///
        /// - `delete_member_days`: An integer specifying how far the prune was.
        /// - `members_removed`: An integer specifying how many members were removed.
        ///
        /// When this is the action, `AuditLogEntry.changes` is empty.
        MemberPrune = 21 => "member_prune",
        /// A member was banned.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `User` or `Object` who got banned.
        ///
        /// When this is the action, `AuditLogEntry.changes` is empty.
        Ban = 22 => "ban",
        /// A member was unbanned.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `User` or `Object` who got unbanned.
        ///
        /// When this is the action, `AuditLogEntry.changes` is empty.
        Unban = 23 => "unban",
        /// A member has updated. This triggers in the following situations:
        ///
        /// - A nickname was changed
        /// - They were server muted or deafened (or it was undo'd)
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `Member`, `User`, or `Object` who got updated.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.nick`
        /// - `AuditLogDiff.mute`
        /// - `AuditLogDiff.deaf`
        /// - `AuditLogDiff.timed_out_until`
        MemberUpdate = 24 => "member_update",
        /// A member's role has been updated. This triggers when a member
        /// either gains a role or loses a role.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `Member`, `User`, or `Object` who got the role.
        ///
        /// When this is the action, the type of `AuditLogEntry.extra` is
        /// set to an unspecified proxy object with one attribute:
        ///
        /// - `integration_type`: An optional string that denotes the type of integration that did the action.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.roles`
        MemberRoleUpdate = 25 => "member_role_update",
        /// A member's voice channel has been updated. This triggers when a
        /// member is moved to a different voice channel.
        ///
        /// When this is the action, the type of `AuditLogEntry.extra` is
        /// set to an unspecified proxy object with two attributes:
        ///
        /// - `channel`: An `abc.Connectable` or `Object` with the channel ID where the members were moved.
        /// - `count`: An integer specifying how many members were moved.
        MemberMove = 26 => "member_move",
        /// A member's voice state has changed. This triggers when a
        /// member is force disconnected from voice.
        ///
        /// When this is the action, the type of `AuditLogEntry.extra` is
        /// set to an unspecified proxy object with one attribute:
        ///
        /// - `count`: An integer specifying how many members were disconnected.
        MemberDisconnect = 27 => "member_disconnect",
        /// A bot was added to the guild.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `Member`, `User`, or `Object` which was added to the guild.
        BotAdd = 28 => "bot_add",
        /// A new role was created.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `Role` or a `Object` with the ID.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.colour`
        /// - `AuditLogDiff.secondary_colour`
        /// - `AuditLogDiff.tertiary_colour`
        /// - `AuditLogDiff.mentionable`
        /// - `AuditLogDiff.hoist`
        /// - `AuditLogDiff.icon`
        /// - `AuditLogDiff.unicode_emoji`
        /// - `AuditLogDiff.name`
        /// - `AuditLogDiff.permissions`
        RoleCreate = 30 => "role_create",
        /// A role was updated. This triggers in the following situations:
        ///
        /// - The name has changed
        /// - The permissions have changed
        /// - The colour has changed
        /// - The role icon (or unicode emoji) has changed
        /// - Its hoist/mentionable state has changed
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `Role` or a `Object` with the ID.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.colour`
        /// - `AuditLogDiff.secondary_colour`
        /// - `AuditLogDiff.tertiary_colour`
        /// - `AuditLogDiff.mentionable`
        /// - `AuditLogDiff.hoist`
        /// - `AuditLogDiff.icon`
        /// - `AuditLogDiff.unicode_emoji`
        /// - `AuditLogDiff.name`
        /// - `AuditLogDiff.permissions`
        RoleUpdate = 31 => "role_update",
        /// A role was deleted.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `Role` or a `Object` with the ID.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.colour`
        /// - `AuditLogDiff.secondary_colour`
        /// - `AuditLogDiff.tertiary_colour`
        /// - `AuditLogDiff.mentionable`
        /// - `AuditLogDiff.hoist`
        /// - `AuditLogDiff.name`
        /// - `AuditLogDiff.permissions`
        RoleDelete = 32 => "role_delete",
        /// An invite was created.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `Invite` that was created.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.max_age`
        /// - `AuditLogDiff.code`
        /// - `AuditLogDiff.temporary`
        /// - `AuditLogDiff.inviter`
        /// - `AuditLogDiff.channel`
        /// - `AuditLogDiff.uses`
        /// - `AuditLogDiff.max_uses`
        /// - `AuditLogDiff.flags`
        InviteCreate = 40 => "invite_create",
        /// An invite was updated.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `Invite` that was updated.
        InviteUpdate = 41 => "invite_update",
        /// An invite was deleted.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `Invite` that was deleted.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.max_age`
        /// - `AuditLogDiff.code`
        /// - `AuditLogDiff.temporary`
        /// - `AuditLogDiff.inviter`
        /// - `AuditLogDiff.channel`
        /// - `AuditLogDiff.uses`
        /// - `AuditLogDiff.max_uses`
        /// - `AuditLogDiff.flags`
        InviteDelete = 42 => "invite_delete",
        /// A webhook was created.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `Object` with the webhook ID.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.channel`
        /// - `AuditLogDiff.name`
        /// - `AuditLogDiff.type` (always set to `1` if so)
        WebhookCreate = 50 => "webhook_create",
        /// A webhook was updated. This trigger in the following situations:
        ///
        /// - The webhook name changed
        /// - The webhook channel changed
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `Object` with the webhook ID.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.channel`
        /// - `AuditLogDiff.name`
        /// - `AuditLogDiff.avatar`
        WebhookUpdate = 51 => "webhook_update",
        /// A webhook was deleted.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `Object` with the webhook ID.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.channel`
        /// - `AuditLogDiff.name`
        /// - `AuditLogDiff.type` (always set to `1` if so)
        WebhookDelete = 52 => "webhook_delete",
        /// An emoji was created.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `Emoji` or `Object` with the emoji ID.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.name`
        EmojiCreate = 60 => "emoji_create",
        /// An emoji was updated. This triggers when the name has changed.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `Emoji` or `Object` with the emoji ID.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.name`
        EmojiUpdate = 61 => "emoji_update",
        /// An emoji was deleted.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `Object` with the emoji ID.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.name`
        EmojiDelete = 62 => "emoji_delete",
        /// A message was deleted by a moderator. Note that this
        /// only triggers if the message was deleted by someone other than the author.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `Member`, `User`, or `Object` who had their message deleted.
        ///
        /// When this is the action, the type of `AuditLogEntry.extra` is
        /// set to an unspecified proxy object with two attributes:
        ///
        /// - `count`: An integer specifying how many messages were deleted.
        /// - `channel`: A `TextChannel` or `Object` with the channel ID where the message got deleted.
        MessageDelete = 72 => "message_delete",
        /// Messages were bulk deleted by a moderator.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `TextChannel` or `Object` with the ID of the channel that was purged.
        ///
        /// When this is the action, the type of `AuditLogEntry.extra` is
        /// set to an unspecified proxy object with one attribute:
        ///
        /// - `count`: An integer specifying how many messages were deleted.
        MessageBulkDelete = 73 => "message_bulk_delete",
        /// A message was pinned in a channel.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `Member`, `User`, or `Object` who had their message pinned.
        ///
        /// When this is the action, the type of `AuditLogEntry.extra` is
        /// set to an unspecified proxy object with two attributes:
        ///
        /// - `channel`: A `TextChannel` or `Object` with the channel ID where the message was pinned.
        /// - `message_id`: the ID of the message which was pinned.
        MessagePin = 74 => "message_pin",
        /// A message was unpinned in a channel.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `Member`, `User`, or `Object` who had their message unpinned.
        ///
        /// When this is the action, the type of `AuditLogEntry.extra` is
        /// set to an unspecified proxy object with two attributes:
        ///
        /// - `channel`: A `TextChannel` or `Object` with the channel ID where the message was unpinned.
        /// - `message_id`: the ID of the message which was unpinned.
        MessageUnpin = 75 => "message_unpin",
        /// A guild integration was created.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// a `PartialIntegration` or `Object` with the
        /// integration ID of the integration which was created.
        IntegrationCreate = 80 => "integration_create",
        /// A guild integration was updated.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// a `PartialIntegration` or `Object` with the
        /// integration ID of the integration which was updated.
        IntegrationUpdate = 81 => "integration_update",
        /// A guild integration was deleted.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// a `PartialIntegration` or `Object` with the
        /// integration ID of the integration which was deleted.
        IntegrationDelete = 82 => "integration_delete",
        /// A stage instance was started.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `StageInstance` or `Object` with the ID of the stage
        /// instance which was created.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.topic`
        /// - `AuditLogDiff.privacy_level`
        StageInstanceCreate = 83 => "stage_instance_create",
        /// A stage instance was updated.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `StageInstance` or `Object` with the ID of the stage
        /// instance which was updated.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.topic`
        /// - `AuditLogDiff.privacy_level`
        StageInstanceUpdate = 84 => "stage_instance_update",
        /// A stage instance was ended.
        StageInstanceDelete = 85 => "stage_instance_delete",
        /// A sticker was created.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `GuildSticker` or `Object` with the ID of the sticker
        /// which was created.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.name`
        /// - `AuditLogDiff.emoji`
        /// - `AuditLogDiff.type`
        /// - `AuditLogDiff.format_type`
        /// - `AuditLogDiff.description`
        /// - `AuditLogDiff.available`
        StickerCreate = 90 => "sticker_create",
        /// A sticker was updated.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `GuildSticker` or `Object` with the ID of the sticker
        /// which was updated.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.name`
        /// - `AuditLogDiff.emoji`
        /// - `AuditLogDiff.type`
        /// - `AuditLogDiff.format_type`
        /// - `AuditLogDiff.description`
        /// - `AuditLogDiff.available`
        StickerUpdate = 91 => "sticker_update",
        /// A sticker was deleted.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `GuildSticker` or `Object` with the ID of the sticker
        /// which was updated.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.name`
        /// - `AuditLogDiff.emoji`
        /// - `AuditLogDiff.type`
        /// - `AuditLogDiff.format_type`
        /// - `AuditLogDiff.description`
        /// - `AuditLogDiff.available`
        StickerDelete = 92 => "sticker_delete",
        /// A scheduled event was created.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `ScheduledEvent` or `Object` with the ID of the event
        /// which was created.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.name`
        /// - `AuditLogDiff.channel`
        /// - `AuditLogDiff.description`
        /// - `AuditLogDiff.privacy_level`
        /// - `AuditLogDiff.status`
        /// - `AuditLogDiff.entity_type`
        /// - `AuditLogDiff.cover_image`
        ScheduledEventCreate = 100 => "scheduled_event_create",
        /// A scheduled event was created.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `ScheduledEvent` or `Object` with the ID of the event
        /// which was updated.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.name`
        /// - `AuditLogDiff.channel`
        /// - `AuditLogDiff.description`
        /// - `AuditLogDiff.privacy_level`
        /// - `AuditLogDiff.status`
        /// - `AuditLogDiff.entity_type`
        /// - `AuditLogDiff.cover_image`
        ScheduledEventUpdate = 101 => "scheduled_event_update",
        /// A scheduled event was created.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `ScheduledEvent` or `Object` with the ID of the event
        /// which was deleted.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.name`
        /// - `AuditLogDiff.channel`
        /// - `AuditLogDiff.description`
        /// - `AuditLogDiff.privacy_level`
        /// - `AuditLogDiff.status`
        /// - `AuditLogDiff.entity_type`
        /// - `AuditLogDiff.cover_image`
        ScheduledEventDelete = 102 => "scheduled_event_delete",
        /// A thread was created.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `Thread` or `Object` with the ID of the thread which
        /// was created.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.name`
        /// - `AuditLogDiff.archived`
        /// - `AuditLogDiff.locked`
        /// - `AuditLogDiff.auto_archive_duration`
        /// - `AuditLogDiff.invitable`
        ThreadCreate = 110 => "thread_create",
        /// A thread was updated.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `Thread` or `Object` with the ID of the thread which
        /// was updated.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.name`
        /// - `AuditLogDiff.archived`
        /// - `AuditLogDiff.locked`
        /// - `AuditLogDiff.auto_archive_duration`
        /// - `AuditLogDiff.invitable`
        ThreadUpdate = 111 => "thread_update",
        /// A thread was deleted.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// the `Thread` or `Object` with the ID of the thread which
        /// was deleted.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.name`
        /// - `AuditLogDiff.archived`
        /// - `AuditLogDiff.locked`
        /// - `AuditLogDiff.auto_archive_duration`
        /// - `AuditLogDiff.invitable`
        ThreadDelete = 112 => "thread_delete",
        /// An application command or integrations application command permissions
        /// were updated.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// a `PartialIntegration` for an integrations general permissions,
        /// `app_commands.AppCommand` for a specific commands permissions,
        /// or `Object` with the ID of the command or integration which
        /// was updated.
        ///
        /// When this is the action, the type of `AuditLogEntry.extra` is
        /// set to an `PartialIntegration` or `Object` with the ID of
        /// application that command or integration belongs to.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.app_command_permissions`
        AppCommandPermissionUpdate = 121 => "app_command_permission_update",
        /// A soundboard sound was created.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.name`
        /// - `AuditLogDiff.emoji`
        /// - `AuditLogDiff.volume`
        SoundboardSoundCreate = 130 => "soundboard_sound_create",
        /// A soundboard sound was updated.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.name`
        /// - `AuditLogDiff.emoji`
        /// - `AuditLogDiff.volume`
        SoundboardSoundUpdate = 131 => "soundboard_sound_update",
        /// A soundboard sound was deleted.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.name`
        /// - `AuditLogDiff.emoji`
        /// - `AuditLogDiff.volume`
        SoundboardSoundDelete = 132 => "soundboard_sound_delete",
        /// An automod rule was created.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// a `AutoModRule` or `Object` with the ID of the automod
        /// rule that was created.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.name`
        /// - `AuditLogDiff.enabled`
        /// - `AuditLogDiff.event_type`
        /// - `AuditLogDiff.trigger_type`
        /// - `AuditLogDiff.trigger`
        /// - `AuditLogDiff.actions`
        /// - `AuditLogDiff.exempt_roles`
        /// - `AuditLogDiff.exempt_channels`
        AutomodRuleCreate = 140 => "automod_rule_create",
        /// An automod rule was updated.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// a `AutoModRule` or `Object` with the ID of the automod
        /// rule that was created.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.name`
        /// - `AuditLogDiff.enabled`
        /// - `AuditLogDiff.event_type`
        /// - `AuditLogDiff.trigger_type`
        /// - `AuditLogDiff.trigger`
        /// - `AuditLogDiff.actions`
        /// - `AuditLogDiff.exempt_roles`
        /// - `AuditLogDiff.exempt_channels`
        AutomodRuleUpdate = 141 => "automod_rule_update",
        /// An automod rule was deleted.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// a `AutoModRule` or `Object` with the ID of the automod
        /// rule that was created.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.name`
        /// - `AuditLogDiff.enabled`
        /// - `AuditLogDiff.event_type`
        /// - `AuditLogDiff.trigger_type`
        /// - `AuditLogDiff.trigger`
        /// - `AuditLogDiff.actions`
        /// - `AuditLogDiff.exempt_roles`
        /// - `AuditLogDiff.exempt_channels`
        AutomodRuleDelete = 142 => "automod_rule_delete",
        /// An automod rule blocked a message from being sent.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// a `Member` with the ID of the person who triggered the automod rule.
        ///
        /// When this is the action, the type of `AuditLogEntry.extra` is
        /// set to an unspecified proxy object with 3 attributes:
        ///
        /// - `automod_rule_name`: The name of the automod rule that was triggered.
        /// - `automod_rule_trigger_type`: A `AutoModRuleTriggerType` representation of the rule type that was triggered.
        /// - `channel`: The channel in which the automod rule was triggered.
        ///
        /// When this is the action, `AuditLogEntry.changes` is empty.
        AutomodBlockMessage = 143 => "automod_block_message",
        /// An automod rule flagged a message.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// a `Member` with the ID of the person who triggered the automod rule.
        ///
        /// When this is the action, the type of `AuditLogEntry.extra` is
        /// set to an unspecified proxy object with 3 attributes:
        ///
        /// - `automod_rule_name`: The name of the automod rule that was triggered.
        /// - `automod_rule_trigger_type`: A `AutoModRuleTriggerType` representation of the rule type that was triggered.
        /// - `channel`: The channel in which the automod rule was triggered.
        ///
        /// When this is the action, `AuditLogEntry.changes` is empty.
        AutomodFlagMessage = 144 => "automod_flag_message",
        /// An automod rule timed-out a member.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// a `Member` with the ID of the person who triggered the automod rule.
        ///
        /// When this is the action, the type of `AuditLogEntry.extra` is
        /// set to an unspecified proxy object with 3 attributes:
        ///
        /// - `automod_rule_name`: The name of the automod rule that was triggered.
        /// - `automod_rule_trigger_type`: A `AutoModRuleTriggerType` representation of the rule type that was triggered.
        /// - `channel`: The channel in which the automod rule was triggered.
        ///
        /// When this is the action, `AuditLogEntry.changes` is empty.
        AutomodTimeoutMember = 145 => "automod_timeout_member",
        /// An automod rule quarantined a member.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// a `Member` with the ID of the person who triggered the automod rule.
        ///
        /// When this is the action, the type of `AuditLogEntry.extra` is
        /// set to an unspecified proxy object with 3 attributes:
        ///
        /// - `automod_rule_name`: The name of the automod rule that was triggered.
        /// - `automod_rule_trigger_type`: A `AutoModRuleTriggerType` representation of the rule type that was triggered.
        /// - `channel`: The channel of the message sent by the member when they were flagged. `None` if the member was quarantined when they just joined the guild.
        ///
        /// When this is the action, `AuditLogEntry.changes` is empty.
        AutomodQuarantineUser = 146 => "automod_quarantine_user",
        /// A request to monetize the server was created.
        CreatorMonetizationRequestCreated = 150 => "creator_monetization_request_created",
        /// The terms and conditions for creator monetization were accepted.
        CreatorMonetizationTermsAccepted = 151 => "creator_monetization_terms_accepted",
        /// A guild onboarding prompt was created.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// a `Object` with the ID of the prompt that the options belong to.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.type`
        /// - `AuditLogDiff.title`
        /// - `AuditLogDiff.options`
        /// - `AuditLogDiff.single_select`
        /// - `AuditLogDiff.required`
        /// - `AuditLogDiff.in_onboarding`
        OnboardingPromptCreate = 163 => "onboarding_prompt_create",
        /// A guild onboarding prompt was updated.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// a `Object` with the ID of the prompt that the options belong to.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.type`
        /// - `AuditLogDiff.title`
        /// - `AuditLogDiff.options`
        /// - `AuditLogDiff.single_select`
        /// - `AuditLogDiff.required`
        /// - `AuditLogDiff.in_onboarding`
        OnboardingPromptUpdate = 164 => "onboarding_prompt_update",
        /// A guild onboarding prompt was deleted.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// a `Object` with the ID of the prompt that the options belong to.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.type`
        /// - `AuditLogDiff.title`
        /// - `AuditLogDiff.options`
        /// - `AuditLogDiff.single_select`
        /// - `AuditLogDiff.required`
        /// - `AuditLogDiff.in_onboarding`
        OnboardingPromptDelete = 165 => "onboarding_prompt_delete",
        /// The guild's onboarding configuration was created.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// always `None`. Use `AuditLogEntry.guild` to access the guild.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.enabled`
        /// - `AuditLogDiff.default_channels`
        /// - `AuditLogDiff.prompts`
        /// - `AuditLogDiff.mode`
        OnboardingCreate = 166 => "onboarding_create",
        /// The guild's onboarding configuration was updated.
        ///
        /// When this is the action, the type of `AuditLogEntry.target` is
        /// always `None`. Use `AuditLogEntry.guild` to access the guild.
        ///
        /// Possible attributes for `AuditLogDiff`:
        ///
        /// - `AuditLogDiff.enabled`
        /// - `AuditLogDiff.default_channels`
        /// - `AuditLogDiff.prompts`
        /// - `AuditLogDiff.mode`
        OnboardingUpdate = 167 => "onboarding_update",
        /// The guild's server guide was created.
        HomeSettingsCreate = 190 => "home_settings_create",
        /// The guild's server guide was updated.
        HomeSettingsUpdate = 191 => "home_settings_update",
    }
}

int_enum! {
    /// Represents Discord User flags.
    display qualified;
    pub enum UserFlags {
        /// The user is a Discord Employee.
        Staff = 1 => "staff",
        /// The user is a Discord Partner.
        Partner = 2 => "partner",
        /// The user is a HypeSquad Events member.
        Hypesquad = 4 => "hypesquad",
        /// The user is a Bug Hunter.
        BugHunter = 8 => "bug_hunter",
        /// The user has SMS recovery for Multi Factor Authentication enabled.
        MfaSms = 16 => "mfa_sms",
        /// The user has dismissed the Discord Nitro promotion.
        PremiumPromoDismissed = 32 => "premium_promo_dismissed",
        /// The user is a HypeSquad Bravery member.
        HypesquadBravery = 64 => "hypesquad_bravery",
        /// The user is a HypeSquad Brilliance member.
        HypesquadBrilliance = 128 => "hypesquad_brilliance",
        /// The user is a HypeSquad Balance member.
        HypesquadBalance = 256 => "hypesquad_balance",
        /// The user is an Early Supporter.
        EarlySupporter = 512 => "early_supporter",
        /// The user is a Team User.
        TeamUser = 1024 => "team_user",
        /// The user is a system user (i.e. represents Discord officially).
        System = 4096 => "system",
        /// The user has an unread system message.
        HasUnreadUrgentMessages = 8192 => "has_unread_urgent_messages",
        /// The user is a Bug Hunter Level 2.
        BugHunterLevel2 = 16384 => "bug_hunter_level_2",
        /// The user is a Verified Bot.
        VerifiedBot = 65536 => "verified_bot",
        /// The user is an Early Verified Bot Developer.
        VerifiedBotDeveloper = 131072 => "verified_bot_developer",
        /// The user is a Moderator Programs Alumni.
        DiscordCertifiedModerator = 262144 => "discord_certified_moderator",
        /// The user is a bot that only uses HTTP interactions and is shown in the online member list.
        BotHttpInteractions = 524288 => "bot_http_interactions",
        /// The user is flagged as a spammer by Discord.
        Spammer = 1048576 => "spammer",
        /// The user is an active developer.
        ActiveDeveloper = 4194304 => "active_developer",
    }
}

int_enum! {
    /// Specifies the type of `Activity`. This is used to check how to
    /// interpret the activity itself.
    display qualified;
    pub enum ActivityType {
        /// An unknown activity type. This should generally not happen.
        Unknown = -1 => "unknown",
        /// A "Playing" activity type.
        Playing = 0 => "playing",
        /// A "Streaming" activity type.
        Streaming = 1 => "streaming",
        /// A "Listening" activity type.
        Listening = 2 => "listening",
        /// A "Watching" activity type.
        Watching = 3 => "watching",
        /// A custom activity type.
        Custom = 4 => "custom",
        /// A competing activity type.
        Competing = 5 => "competing",
    }
}

int_enum! {
    /// Represents the membership state of a team member retrieved through `Client.application_info`.
    display qualified;
    pub enum TeamMembershipState {
        /// Represents an invited member.
        Invited = 1 => "invited",
        /// Represents a member currently in the team.
        Accepted = 2 => "accepted",
    }
}

str_enum! {
    /// Represents the type of role of a team member retrieved through `Client.application_info`.
    display qualified;
    pub enum TeamMemberRole {
        /// The team member is an admin. This allows them to invite members to the team, access credentials, edit the application,
        /// and do most things the owner can do. However they cannot do destructive actions.
        Admin = "admin" => "admin",
        /// The team member is a developer. This allows them to access information, like the client secret or public key.
        /// They can also configure interaction endpoints or reset the bot token. Developers cannot invite anyone to the team
        /// nor can they do destructive actions.
        Developer = "developer" => "developer",
        /// The team member is a read-only member. This allows them to access information, but not edit anything.
        ReadOnly = "read_only" => "read_only",
    }
}

int_enum! {
    /// Represents the type of purchase that a message announces.
    display qualified;
    pub enum PurchaseNotificationType {
        /// A product of the guild was bought.
        GuildProductPurchase = 0 => "guild_product_purchase",
    }
}

int_enum! {
    /// Represents the type of webhook that can be received.
    display qualified;
    pub enum WebhookType {
        /// Represents a webhook that can post messages to channels with a token.
        Incoming = 1 => "incoming",
        /// Represents a webhook that is internally managed by Discord, used for following channels.
        ChannelFollower = 2 => "channel_follower",
        /// Represents a webhook that is used for interactions or applications.
        Application = 3 => "application",
    }
}

int_enum! {
    /// Represents the behaviour the `Integration` should perform
    /// when a user's subscription has finished.
    ///
    /// There is an alias for this called `ExpireBehavior`.
    display qualified;
    pub enum ExpireBehaviour {
        /// This will remove the `StreamIntegration.role` from the user
        /// when their subscription is finished.
        RemoveRole = 0 => "remove_role",
        /// This will kick the user when their subscription is finished.
        Kick = 1 => "kick",
    }
}

int_enum! {
    /// Represents the type of sticker.
    display qualified;
    pub enum StickerType {
        /// Represents a standard sticker that all Nitro users can use.
        Standard = 1 => "standard",
        /// Represents a custom sticker created in a guild.
        Guild = 2 => "guild",
    }
}

int_enum! {
    /// Represents the type of sticker images.
    display qualified;
    pub enum StickerFormatType {
        /// Represents a sticker with a png image.
        Png = 1 => "png",
        /// Represents a sticker with an apng image.
        Apng = 2 => "apng",
        /// Represents a sticker with a lottie image.
        Lottie = 3 => "lottie",
        /// Represents a sticker with a gif image.
        Gif = 4 => "gif",
    }
}

int_enum! {
    /// Represents the invite type for voice channel invites.
    display qualified;
    pub enum InviteTarget {
        /// The invite doesn't target anyone or anything.
        Unknown = 0 => "unknown",
        /// A stream invite that targets a user.
        Stream = 1 => "stream",
        /// A stream invite that targets an embedded application.
        EmbeddedApplication = 2 => "embedded_application",
    }
}

int_enum! {
    /// Specifies the type of `Interaction`.
    display qualified;
    pub enum InteractionType {
        /// Represents Discord pinging to see if the interaction response server is alive.
        Ping = 1 => "ping",
        /// Represents a slash command interaction.
        ApplicationCommand = 2 => "application_command",
        /// Represents a component based interaction, i.e. using the Discord Bot UI Kit.
        Component = 3 => "component",
        /// Represents an auto complete interaction.
        Autocomplete = 4 => "autocomplete",
        /// Represents submission of a modal interaction.
        ModalSubmit = 5 => "modal_submit",
    }
}

int_enum! {
    /// Specifies the response type for the interaction.
    display qualified;
    pub enum InteractionResponseType {
        /// Pongs the interaction when given a ping.
        ///
        /// See also `InteractionResponse.pong`
        Pong = 1 => "pong",
        /// Respond to the interaction with a message.
        ///
        /// See also `InteractionResponse.send_message`
        ChannelMessage = 4 => "channel_message",
        /// Responds to the interaction with a message at a later time.
        ///
        /// See also `InteractionResponse.defer`
        DeferredChannelMessage = 5 => "deferred_channel_message",
        /// Acknowledges the component interaction with a promise that
        /// the message will update later (though there is no need to actually update the message).
        ///
        /// See also `InteractionResponse.defer`
        DeferredMessageUpdate = 6 => "deferred_message_update",
        /// Responds to the interaction by editing the message.
        ///
        /// See also `InteractionResponse.edit_message`
        MessageUpdate = 7 => "message_update",
        /// Responds to the autocomplete interaction with suggested choices.
        ///
        /// See also `InteractionResponse.autocomplete`
        AutocompleteResult = 8 => "autocomplete_result",
        /// Responds to the interaction with a modal.
        ///
        /// See also `InteractionResponse.send_modal`
        Modal = 9 => "modal",
        /// The `launch_activity` member.
        LaunchActivity = 12 => "launch_activity",
    }
}

int_enum! {
    /// Represents the camera video quality mode for voice channel participants.
    display qualified;
    pub enum VideoQualityMode {
        /// Represents auto camera video quality.
        Auto = 1 => "auto",
        /// Represents full camera video quality.
        Full = 2 => "full",
    }
}

int_enum! {
    /// Represents the component type of a component.
    display qualified;
    pub enum ComponentType {
        /// Represents a component which holds different components in a row.
        ActionRow = 1 => "action_row",
        /// Represents a button component.
        Button = 2 => "button",
        /// Represents a select component.
        Select = 3 => "select",
        /// Represents a text box component.
        TextInput = 4 => "text_input",
        /// Represents a user select component.
        UserSelect = 5 => "user_select",
        /// Represents a role select component.
        RoleSelect = 6 => "role_select",
        /// Represents a select in which both users and roles can be selected.
        MentionableSelect = 7 => "mentionable_select",
        /// Represents a channel select component.
        ChannelSelect = 8 => "channel_select",
        /// Represents a component which holds different components in a section.
        Section = 9 => "section",
        /// Represents a text display component.
        TextDisplay = 10 => "text_display",
        /// Represents a thumbnail component.
        Thumbnail = 11 => "thumbnail",
        /// Represents a media gallery component.
        MediaGallery = 12 => "media_gallery",
        /// Represents a file component.
        File = 13 => "file",
        /// Represents a separator component.
        Separator = 14 => "separator",
        /// Represents a component which holds different components in a container.
        Container = 17 => "container",
        /// Represents a label container component, usually in a modal.
        Label = 18 => "label",
        /// Represents a file upload component, usually in a modal.
        FileUpload = 19 => "file_upload",
        /// Represents a radio group component.
        RadioGroup = 21 => "radio_group",
        /// Represents a checkbox group component.
        CheckboxGroup = 22 => "checkbox_group",
        /// Represents a checkbox component.
        Checkbox = 23 => "checkbox",
    }
    alias {
        /// An alias to `select`. Represents a default select component.
        StringSelect = Select,
    }
}

int_enum! {
    /// Represents the style of the button component.
    display qualified;
    pub enum ButtonStyle {
        /// Represents a blurple button for the primary action.
        Primary = 1 => "primary",
        /// Represents a grey button for the secondary action.
        Secondary = 2 => "secondary",
        /// Represents a green button for a successful action.
        Success = 3 => "success",
        /// Represents a red button for a dangerous action.
        Danger = 4 => "danger",
        /// Represents a link button.
        Link = 5 => "link",
        /// Represents a button denoting that buying a SKU is
        /// required to perform this action.
        Premium = 6 => "premium",
    }
    alias {
        /// An alias for `primary`.
        Blurple = Primary,
        /// An alias for `secondary`.
        Grey = Secondary,
        /// An alias for `secondary`.
        Gray = Secondary,
        /// An alias for `success`.
        Green = Success,
        /// An alias for `danger`.
        Red = Danger,
        /// An alias for `link`.
        Url = Link,
    }
}

int_enum! {
    /// Represents the style of the text box component.
    display qualified;
    pub enum TextStyle {
        /// Represents a short text box.
        Short = 1 => "short",
        /// Represents a long form text box.
        Paragraph = 2 => "paragraph",
    }
    alias {
        /// An alias for `paragraph`.
        Long = Paragraph,
    }
}

int_enum! {
    /// Represents the privacy level of a stage instance or scheduled event.
    display qualified;
    pub enum PrivacyLevel {
        /// The stage instance or scheduled event is only accessible within the guild.
        GuildOnly = 2 => "guild_only",
    }
}

int_enum! {
    /// Represents the NSFW level of a guild.
    display qualified;
    pub enum NSFWLevel {
        /// The guild has not been categorised yet.
        Default = 0 => "default",
        /// The guild contains NSFW content.
        Explicit = 1 => "explicit",
        /// The guild does not contain any NSFW content.
        Safe = 2 => "safe",
        /// The guild may contain NSFW content.
        AgeRestricted = 3 => "age_restricted",
    }
}

int_enum! {
    /// Represents the Multi-Factor Authentication requirement level of a guild.
    display qualified;
    pub enum MFALevel {
        /// The guild has no MFA requirement.
        Disabled = 0 => "disabled",
        /// The guild requires 2 factor authentication.
        Require2fa = 1 => "require_2fa",
    }
}

str_enum! {
    /// Supported locales by Discord. Mainly used for application command localisation.
    display value;
    pub enum Locale {
        /// The `en-US` locale.
        AmericanEnglish = "en-US" => "american_english",
        /// The `en-GB` locale.
        BritishEnglish = "en-GB" => "british_english",
        /// The `bg` locale.
        Bulgarian = "bg" => "bulgarian",
        /// The `zh-CN` locale.
        Chinese = "zh-CN" => "chinese",
        /// The `zh-TW` locale.
        TaiwanChinese = "zh-TW" => "taiwan_chinese",
        /// The `hr` locale.
        Croatian = "hr" => "croatian",
        /// The `cs` locale.
        Czech = "cs" => "czech",
        /// The `id` locale.
        Indonesian = "id" => "indonesian",
        /// The `da` locale.
        Danish = "da" => "danish",
        /// The `nl` locale.
        Dutch = "nl" => "dutch",
        /// The `fi` locale.
        Finnish = "fi" => "finnish",
        /// The `fr` locale.
        French = "fr" => "french",
        /// The `de` locale.
        German = "de" => "german",
        /// The `el` locale.
        Greek = "el" => "greek",
        /// The `hi` locale.
        Hindi = "hi" => "hindi",
        /// The `hu` locale.
        Hungarian = "hu" => "hungarian",
        /// The `it` locale.
        Italian = "it" => "italian",
        /// The `ja` locale.
        Japanese = "ja" => "japanese",
        /// The `ko` locale.
        Korean = "ko" => "korean",
        /// The `es-419` locale.
        LatinAmericanSpanish = "es-419" => "latin_american_spanish",
        /// The `lt` locale.
        Lithuanian = "lt" => "lithuanian",
        /// The `no` locale.
        Norwegian = "no" => "norwegian",
        /// The `pl` locale.
        Polish = "pl" => "polish",
        /// The `pt-BR` locale.
        BrazilPortuguese = "pt-BR" => "brazil_portuguese",
        /// The `ro` locale.
        Romanian = "ro" => "romanian",
        /// The `ru` locale.
        Russian = "ru" => "russian",
        /// The `es-ES` locale.
        SpainSpanish = "es-ES" => "spain_spanish",
        /// The `sv-SE` locale.
        Swedish = "sv-SE" => "swedish",
        /// The `th` locale.
        Thai = "th" => "thai",
        /// The `tr` locale.
        Turkish = "tr" => "turkish",
        /// The `uk` locale.
        Ukrainian = "uk" => "ukrainian",
        /// The `vi` locale.
        Vietnamese = "vi" => "vietnamese",
    }
}

int_enum! {
    /// Represents the type of entity that a scheduled event is for.
    display qualified;
    pub enum EntityType {
        /// The scheduled event will occur in a stage instance.
        StageInstance = 1 => "stage_instance",
        /// The scheduled event will occur in a voice channel.
        Voice = 2 => "voice",
        /// The scheduled event will occur externally.
        External = 3 => "external",
    }
}

int_enum! {
    /// Represents the status of an event.
    display qualified;
    pub enum EventStatus {
        /// The event is scheduled.
        Scheduled = 1 => "scheduled",
        /// The event is active.
        Active = 2 => "active",
        /// The event has ended.
        Completed = 3 => "completed",
        /// An alias for `cancelled`.
        Canceled = 4 => "canceled",
    }
    alias {
        /// An alias for `completed`.
        Ended = Completed,
        /// The event has been cancelled.
        Cancelled = Canceled,
    }
}

int_enum! {
    /// The application command's option type. This is usually the type of parameter an application command takes.
    display qualified;
    pub enum AppCommandOptionType {
        /// A subcommand.
        Subcommand = 1 => "subcommand",
        /// A subcommand group.
        SubcommandGroup = 2 => "subcommand_group",
        /// A string parameter.
        String = 3 => "string",
        /// A integer parameter.
        Integer = 4 => "integer",
        /// A boolean parameter.
        Boolean = 5 => "boolean",
        /// A user parameter.
        User = 6 => "user",
        /// A channel parameter.
        Channel = 7 => "channel",
        /// A role parameter.
        Role = 8 => "role",
        /// A mentionable parameter.
        Mentionable = 9 => "mentionable",
        /// A number parameter.
        Number = 10 => "number",
        /// An attachment parameter.
        Attachment = 11 => "attachment",
    }
}

int_enum! {
    /// The type of application command.
    display qualified;
    pub enum AppCommandType {
        /// A slash command.
        ChatInput = 1 => "chat_input",
        /// A user context menu command.
        User = 2 => "user",
        /// A message context menu command.
        Message = 3 => "message",
    }
}

int_enum! {
    /// The application command's permission type.
    display qualified;
    pub enum AppCommandPermissionType {
        /// The permission is for a role.
        Role = 1 => "role",
        /// The permission is for a user.
        User = 2 => "user",
        /// The permission is for one or all channels.
        Channel = 3 => "channel",
    }
}

int_enum! {
    /// Represents the trigger type of an automod rule.
    display qualified;
    pub enum AutoModRuleTriggerType {
        /// The rule will trigger when a keyword is mentioned.
        Keyword = 1 => "keyword",
        /// The rule will trigger when a harmful link is posted.
        HarmfulLink = 2 => "harmful_link",
        /// The rule will trigger when a spam message is posted.
        Spam = 3 => "spam",
        /// The rule will trigger when something triggers based on the set keyword preset types.
        KeywordPreset = 4 => "keyword_preset",
        /// The rule will trigger when combined number of role and user mentions
        /// is greater than the set limit.
        MentionSpam = 5 => "mention_spam",
        /// The rule will trigger when a user's profile contains a keyword.
        MemberProfile = 6 => "member_profile",
    }
}

int_enum! {
    /// Represents the event type of an automod rule.
    display qualified;
    pub enum AutoModRuleEventType {
        /// The rule will trigger when a message is sent.
        MessageSend = 1 => "message_send",
        /// The rule will trigger when a member's profile is updated.
        MemberUpdate = 2 => "member_update",
    }
}

int_enum! {
    /// Represents the action type of an automod rule.
    display qualified;
    pub enum AutoModRuleActionType {
        /// The rule will block a message from being sent.
        BlockMessage = 1 => "block_message",
        /// The rule will send an alert message to a predefined channel.
        SendAlertMessage = 2 => "send_alert_message",
        /// The rule will timeout a user.
        Timeout = 3 => "timeout",
        /// Similar to `timeout`, except the user will be timed out indefinitely.
        /// This will request the user to edit it's profile.
        BlockMemberInteractions = 4 => "block_member_interactions",
    }
}

int_enum! {
    /// Represents how a forum's posts are layed out in the client.
    display qualified;
    pub enum ForumLayoutType {
        /// No default has been set, so it is up to the client to know how to lay it out.
        NotSet = 0 => "not_set",
        /// Displays posts as a list.
        ListView = 1 => "list_view",
        /// Displays posts as a collection of tiles.
        GalleryView = 2 => "gallery_view",
    }
}

int_enum! {
    /// Represents how a forum's posts are sorted in the client.
    display qualified;
    pub enum ForumOrderType {
        /// Sort forum posts by activity.
        LatestActivity = 0 => "latest_activity",
        /// Sort forum posts by creation time (from most recent to oldest).
        CreationDate = 1 => "creation_date",
    }
}

str_enum! {
    /// Represents the default value of a select menu.
    display qualified;
    pub enum SelectDefaultValueType {
        /// The underlying type of the ID is a user.
        User = "user" => "user",
        /// The underlying type of the ID is a role.
        Role = "role" => "role",
        /// The underlying type of the ID is a channel or thread.
        Channel = "channel" => "channel",
    }
}

int_enum! {
    /// Represents the type of a SKU.
    display qualified;
    pub enum SKUType {
        /// The SKU is a durable one-time purchase.
        Durable = 2 => "durable",
        /// The SKU is a consumable one-time purchase.
        Consumable = 3 => "consumable",
        /// The SKU is a recurring subscription.
        Subscription = 5 => "subscription",
        /// The SKU is a system-generated group which is created for each `SKUType.subscription`.
        SubscriptionGroup = 6 => "subscription_group",
    }
}

int_enum! {
    /// Represents the type of an entitlement.
    display qualified;
    pub enum EntitlementType {
        /// The entitlement was purchased by the user.
        Purchase = 1 => "purchase",
        /// The entitlement is for a nitro subscription.
        PremiumSubscription = 2 => "premium_subscription",
        /// The entitlement was gifted by the developer.
        DeveloperGift = 3 => "developer_gift",
        /// The entitlement was purchased by a developer in application test mode.
        TestModePurchase = 4 => "test_mode_purchase",
        /// The entitlement was granted, when the SKU was free.
        FreePurchase = 5 => "free_purchase",
        /// The entitlement was gifted by a another user.
        UserGift = 6 => "user_gift",
        /// The entitlement was claimed for free by a nitro subscriber.
        PremiumPurchase = 7 => "premium_purchase",
        /// The entitlement was purchased as an app subscription.
        ApplicationSubscription = 8 => "application_subscription",
    }
}

int_enum! {
    /// Represents the type of an entitlement owner.
    display qualified;
    pub enum EntitlementOwnerType {
        /// The entitlement owner is a guild.
        Guild = 1 => "guild",
        /// The entitlement owner is a user.
        User = 2 => "user",
    }
}

int_enum! {
    /// Represents how a poll answers are shown.
    display qualified;
    pub enum PollLayoutType {
        /// The default layout.
        Default = 1 => "default",
    }
}

int_enum! {
    /// Represents the type of an invite.
    display qualified;
    pub enum InviteType {
        /// The invite is a guild invite.
        Guild = 0 => "guild",
        /// The invite is a group DM invite.
        GroupDm = 1 => "group_dm",
        /// The invite is a friend invite.
        Friend = 2 => "friend",
    }
}

int_enum! {
    /// Represents the type of a reaction.
    display qualified;
    pub enum ReactionType {
        /// A normal reaction.
        Normal = 0 => "normal",
        /// A burst reaction, also known as a "super reaction".
        Burst = 1 => "burst",
    }
}

int_enum! {
    /// Represents the animation type of a voice channel effect.
    display qualified;
    pub enum VoiceChannelEffectAnimationType {
        /// A fun animation, sent by a Nitro subscriber.
        Premium = 0 => "premium",
        /// The standard animation.
        Basic = 1 => "basic",
    }
}

int_enum! {
    /// Represents the status of an subscription.
    display qualified;
    pub enum SubscriptionStatus {
        /// The subscription is active.
        Active = 0 => "active",
        /// The subscription is active but will not renew.
        Ending = 1 => "ending",
        /// The subscription is inactive and not being charged.
        Inactive = 2 => "inactive",
    }
}

int_enum! {
    /// Represents which field is of the user's activity is
    /// displayed in the members list.
    display qualified;
    pub enum StatusDisplayType {
        /// The name of the activity is displayed.
        Name = 0 => "name",
        /// The state of the activity is displayed.
        State = 1 => "state",
        /// The details of the activity are displayed.
        Details = 2 => "details",
    }
}

int_enum! {
    /// Represents the type of onboarding prompt.
    display qualified;
    pub enum OnboardingPromptType {
        /// Prompt options are multiple choice.
        MultipleChoice = 0 => "multiple_choice",
        /// Prompt options are displayed as a drop-down.
        Dropdown = 1 => "dropdown",
    }
}

int_enum! {
    /// Represents the onboarding constraint mode.
    display qualified;
    pub enum OnboardingMode {
        /// Only default channels count towards onboarding constraints.
        Default = 0 => "default",
        /// Default channels and questions count towards onboarding constraints.
        Advanced = 1 => "advanced",
    }
}

int_enum! {
    /// The separator's size type.
    display qualified;
    pub enum SeparatorSpacing {
        /// A small separator.
        Small = 1 => "small",
        /// A large separator.
        Large = 2 => "large",
    }
}

int_enum! {
    /// Represents a `UnfurledMediaItem` load state.
    display qualified;
    pub enum MediaItemLoadingState {
        /// Unknown load state.
        Unknown = 0 => "unknown",
        /// The media item is still loading.
        Loading = 1 => "loading",
        /// The media item is loaded.
        Loaded = 2 => "loaded",
        /// The media item was not found.
        NotFound = 3 => "not_found",
    }
}

str_enum! {
    /// Represents the type of a `Collectible`.
    display qualified;
    pub enum CollectibleType {
        /// The collectible is a nameplate.
        Nameplate = "nameplate" => "nameplate",
    }
}

str_enum! {
    /// Represents the available palettes for a nameplate.
    display qualified;
    pub enum NameplatePalette {
        /// The collectible nameplate palette is crimson.
        Crimson = "crimson" => "crimson",
        /// The collectible nameplate palette is berry.
        Berry = "berry" => "berry",
        /// The collectible nameplate palette is sky.
        Sky = "sky" => "sky",
        /// The collectible nameplate palette is teal.
        Teal = "teal" => "teal",
        /// The collectible nameplate palette is forest.
        Forest = "forest" => "forest",
        /// The collectible nameplate palette is bubble gum.
        BubbleGum = "bubble_gum" => "bubble_gum",
        /// The collectible nameplate palette is violet.
        Violet = "violet" => "violet",
        /// The collectible nameplate palette is cobalt.
        Cobalt = "cobalt" => "cobalt",
        /// The collectible nameplate palette is clover.
        Clover = "clover" => "clover",
        /// The collectible nameplate palette is lemon.
        Lemon = "lemon" => "lemon",
        /// The collectible nameplate palette is white.
        White = "white" => "white",
    }
}

impl MessageType {
    /// Whether messages of this type can be deleted.
    pub const fn is_deletable(self) -> bool {
        !matches!(
            self,
            Self::RecipientAdd
                | Self::RecipientRemove
                | Self::Call
                | Self::ChannelNameChange
                | Self::ChannelIconChange
                | Self::ThreadStarterMessage
        )
    }
}

impl AuditLogAction {
    /// Whether the action created, updated or deleted something.
    pub fn category(self) -> Option<AuditLogActionCategory> {
        let name = self.name();
        if name.ends_with("_create") {
            Some(AuditLogActionCategory::Create)
        } else if name.ends_with("_update") {
            Some(AuditLogActionCategory::Update)
        } else if name.ends_with("_delete") {
            Some(AuditLogActionCategory::Delete)
        } else {
            None
        }
    }

    /// The kind of object the action was performed on.
    pub const fn target_type(self) -> Option<&'static str> {
        let value = self.value();
        // The numbering has gaps and one stray: 73 (disconnect) sits among the message actions.
        Some(match value {
            _ if value == -1 => "all",
            _ if value <= 9 => "guild",
            _ if value <= 19 => "channel",
            _ if value <= 29 => "user",
            _ if value <= 39 => "role",
            _ if value <= 49 => "invite",
            _ if value <= 59 => "webhook",
            _ if value <= 69 => "emoji",
            _ if value == 73 => "channel",
            _ if value <= 79 => "message",
            _ if value <= 82 => "integration",
            _ if value <= 89 => "stage_instance",
            _ if value <= 92 => "sticker",
            _ if value <= 102 => "guild_scheduled_event",
            _ if value <= 112 => "thread",
            _ if value <= 121 => "integration_or_app_command",
            _ if value >= 140 && value <= 142 => "auto_moderation",
            _ if value <= 146 => "user",
            _ if value <= 151 => "creator_monetization",
            _ if value <= 165 => "onboarding_prompt",
            _ if value <= 167 => "onboarding",
            _ if value <= 191 => "home_settings",
            _ => return None,
        })
    }
}

impl StickerFormatType {
    /// The file extension for stickers of this format.
    pub const fn file_extension(self) -> &'static str {
        match self {
            Self::Lottie => "json",
            Self::Gif => "gif",
            _ => "png",
        }
    }
}

impl Locale {
    /// The locale as a Unicode language and region code, such as `fr-FR` for `fr`.
    pub fn language_code(self) -> &'static str {
        match self.value() {
            "bg" => "bg-BG",
            "hr" => "hr-HR",
            "cs" => "cs-CZ",
            "da" => "da-DK",
            "nl" => "nl-NL",
            "fi" => "fi-FI",
            "fr" => "fr-FR",
            "de" => "de-DE",
            "el" => "el-GR",
            "hi" => "hi-IN",
            "hu" => "hu-HU",
            "id" => "id-ID",
            "it" => "it-IT",
            "ja" => "ja-JP",
            "ko" => "ko-KR",
            "lt" => "lt-LT",
            "no" => "no-NO",
            "pl" => "pl-PL",
            "ro" => "ro-RO",
            "ru" => "ru-RU",
            "th" => "th-TH",
            "tr" => "tr-TR",
            "uk" => "uk-UA",
            "vi" => "vi-VN",
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_values_survive_a_round_trip() {
        let kind: ChannelType = serde_json::from_str("99").unwrap();
        assert_eq!((kind, kind.to_string()), (ChannelType::Other(99), "unknown_99".to_owned()));
        assert_eq!(serde_json::to_string(&kind).unwrap(), "99");
        let status: Status = serde_json::from_str("\"sleeping\"").unwrap();
        assert_eq!(serde_json::to_string(&status).unwrap(), "\"sleeping\"");
    }

    #[test]
    fn display_and_aliases_match_discord_py() {
        assert_eq!(ChannelType::NewsThread.to_string(), "news_thread");
        assert_eq!(MessageType::Reply.to_string(), "MessageType.reply");
        assert_eq!(ButtonStyle::Green, ButtonStyle::Success);
        assert_eq!(Status::DoNotDisturb, Status::Dnd);
        assert!(VerificationLevel::High > VerificationLevel::Low);
    }

    #[test]
    fn audit_log_action_metadata() {
        assert_eq!(AuditLogAction::Kick.category(), None);
        assert_eq!(AuditLogAction::MessageBulkDelete.category(), Some(AuditLogActionCategory::Delete));
        assert_eq!(AuditLogAction::MemberRoleUpdate.category(), Some(AuditLogActionCategory::Update));
        assert_eq!(AuditLogAction::MemberRoleUpdate.target_type(), Some("user"));
        assert_eq!(AuditLogAction::MemberDisconnect.target_type(), Some("user"));
        assert_eq!(AuditLogAction::Other(5000).target_type(), None);
        assert!(!MessageType::Call.is_deletable() && MessageType::Reply.is_deletable());
        assert_eq!(StickerFormatType::Lottie.file_extension(), "json");
        assert_eq!(Locale::French.language_code(), "fr-FR");
    }
}
