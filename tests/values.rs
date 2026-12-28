//! Every enum member, flag and permission has the value that it has in discord.py 2.7.1.

/// Checks the value and name of each member, and that the value converts back.
macro_rules! members {
    ($name:ident; $($member:ident = $value:literal $text:literal,)*) => {$(
        assert_eq!((discord::$name::$member.value(), discord::$name::$member.name()), ($value, $text));
        assert_eq!(discord::$name::from_value($value), discord::$name::$member);
    )*};
}

/// Checks which bits each flag stands for. Some flags are "off" when the bit is set.
macro_rules! bits {
    ($name:ident; $($flag:ident = $value:literal,)*) => {$(
        let changed = discord::$name::default().$flag(false).value() ^ discord::$name::default().$flag(true).value();
        assert_eq!(changed, $value, stringify!($flag));
    )*};
}

#[test]
fn channel_type() {
    members! { ChannelType;
        Text = 0 "text",
        Private = 1 "private",
        Voice = 2 "voice",
        Group = 3 "group",
        Category = 4 "category",
        News = 5 "news",
        NewsThread = 10 "news_thread",
        PublicThread = 11 "public_thread",
        PrivateThread = 12 "private_thread",
        StageVoice = 13 "stage_voice",
        Forum = 15 "forum",
        Media = 16 "media",
    }
}

#[test]
fn message_reference_type() {
    members! { MessageReferenceType;
        Default = 0 "default",
        Reply = 0 "default",
        Forward = 1 "forward",
    }
}

#[test]
fn message_type() {
    members! { MessageType;
        Default = 0 "default",
        RecipientAdd = 1 "recipient_add",
        RecipientRemove = 2 "recipient_remove",
        Call = 3 "call",
        ChannelNameChange = 4 "channel_name_change",
        ChannelIconChange = 5 "channel_icon_change",
        PinsAdd = 6 "pins_add",
        NewMember = 7 "new_member",
        PremiumGuildSubscription = 8 "premium_guild_subscription",
        PremiumGuildTier1 = 9 "premium_guild_tier_1",
        PremiumGuildTier2 = 10 "premium_guild_tier_2",
        PremiumGuildTier3 = 11 "premium_guild_tier_3",
        ChannelFollowAdd = 12 "channel_follow_add",
        GuildStream = 13 "guild_stream",
        GuildDiscoveryDisqualified = 14 "guild_discovery_disqualified",
        GuildDiscoveryRequalified = 15 "guild_discovery_requalified",
        GuildDiscoveryGracePeriodInitialWarning = 16 "guild_discovery_grace_period_initial_warning",
        GuildDiscoveryGracePeriodFinalWarning = 17 "guild_discovery_grace_period_final_warning",
        ThreadCreated = 18 "thread_created",
        Reply = 19 "reply",
        ChatInputCommand = 20 "chat_input_command",
        ThreadStarterMessage = 21 "thread_starter_message",
        GuildInviteReminder = 22 "guild_invite_reminder",
        ContextMenuCommand = 23 "context_menu_command",
        AutoModerationAction = 24 "auto_moderation_action",
        RoleSubscriptionPurchase = 25 "role_subscription_purchase",
        InteractionPremiumUpsell = 26 "interaction_premium_upsell",
        StageStart = 27 "stage_start",
        StageEnd = 28 "stage_end",
        StageSpeaker = 29 "stage_speaker",
        StageRaiseHand = 30 "stage_raise_hand",
        StageTopic = 31 "stage_topic",
        GuildApplicationPremiumSubscription = 32 "guild_application_premium_subscription",
        GuildIncidentAlertModeEnabled = 36 "guild_incident_alert_mode_enabled",
        GuildIncidentAlertModeDisabled = 37 "guild_incident_alert_mode_disabled",
        GuildIncidentReportRaid = 38 "guild_incident_report_raid",
        GuildIncidentReportFalseAlarm = 39 "guild_incident_report_false_alarm",
        PurchaseNotification = 44 "purchase_notification",
        PollResult = 46 "poll_result",
        EmojiAdded = 63 "emoji_added",
    }
}

#[test]
fn speaking_state() {
    members! { SpeakingState;
        None = 0 "none",
        Voice = 1 "voice",
        Soundshare = 2 "soundshare",
        Priority = 4 "priority",
    }
}

#[test]
fn verification_level() {
    members! { VerificationLevel;
        None = 0 "none",
        Low = 1 "low",
        Medium = 2 "medium",
        High = 3 "high",
        Highest = 4 "highest",
    }
}

#[test]
fn content_filter() {
    members! { ContentFilter;
        Disabled = 0 "disabled",
        NoRole = 1 "no_role",
        AllMembers = 2 "all_members",
    }
}

#[test]
fn status() {
    members! { Status;
        Online = "online" "online",
        Offline = "offline" "offline",
        Idle = "idle" "idle",
        Dnd = "dnd" "dnd",
        DoNotDisturb = "dnd" "dnd",
        Invisible = "invisible" "invisible",
    }
}

#[test]
fn default_avatar() {
    members! { DefaultAvatar;
        Blurple = 0 "blurple",
        Grey = 1 "grey",
        Gray = 1 "grey",
        Green = 2 "green",
        Orange = 3 "orange",
        Red = 4 "red",
        Pink = 5 "pink",
    }
}

#[test]
fn notification_level() {
    members! { NotificationLevel;
        AllMessages = 0 "all_messages",
        OnlyMentions = 1 "only_mentions",
    }
}

#[test]
fn audit_log_action_category() {
    members! { AuditLogActionCategory;
        Create = 1 "create",
        Delete = 2 "delete",
        Update = 3 "update",
    }
}

#[test]
fn audit_log_action() {
    members! { AuditLogAction;
        GuildUpdate = 1 "guild_update",
        ChannelCreate = 10 "channel_create",
        ChannelUpdate = 11 "channel_update",
        ChannelDelete = 12 "channel_delete",
        OverwriteCreate = 13 "overwrite_create",
        OverwriteUpdate = 14 "overwrite_update",
        OverwriteDelete = 15 "overwrite_delete",
        Kick = 20 "kick",
        MemberPrune = 21 "member_prune",
        Ban = 22 "ban",
        Unban = 23 "unban",
        MemberUpdate = 24 "member_update",
        MemberRoleUpdate = 25 "member_role_update",
        MemberMove = 26 "member_move",
        MemberDisconnect = 27 "member_disconnect",
        BotAdd = 28 "bot_add",
        RoleCreate = 30 "role_create",
        RoleUpdate = 31 "role_update",
        RoleDelete = 32 "role_delete",
        InviteCreate = 40 "invite_create",
        InviteUpdate = 41 "invite_update",
        InviteDelete = 42 "invite_delete",
        WebhookCreate = 50 "webhook_create",
        WebhookUpdate = 51 "webhook_update",
        WebhookDelete = 52 "webhook_delete",
        EmojiCreate = 60 "emoji_create",
        EmojiUpdate = 61 "emoji_update",
        EmojiDelete = 62 "emoji_delete",
        MessageDelete = 72 "message_delete",
        MessageBulkDelete = 73 "message_bulk_delete",
        MessagePin = 74 "message_pin",
        MessageUnpin = 75 "message_unpin",
        IntegrationCreate = 80 "integration_create",
        IntegrationUpdate = 81 "integration_update",
        IntegrationDelete = 82 "integration_delete",
        StageInstanceCreate = 83 "stage_instance_create",
        StageInstanceUpdate = 84 "stage_instance_update",
        StageInstanceDelete = 85 "stage_instance_delete",
        StickerCreate = 90 "sticker_create",
        StickerUpdate = 91 "sticker_update",
        StickerDelete = 92 "sticker_delete",
        ScheduledEventCreate = 100 "scheduled_event_create",
        ScheduledEventUpdate = 101 "scheduled_event_update",
        ScheduledEventDelete = 102 "scheduled_event_delete",
        ThreadCreate = 110 "thread_create",
        ThreadUpdate = 111 "thread_update",
        ThreadDelete = 112 "thread_delete",
        AppCommandPermissionUpdate = 121 "app_command_permission_update",
        SoundboardSoundCreate = 130 "soundboard_sound_create",
        SoundboardSoundUpdate = 131 "soundboard_sound_update",
        SoundboardSoundDelete = 132 "soundboard_sound_delete",
        AutomodRuleCreate = 140 "automod_rule_create",
        AutomodRuleUpdate = 141 "automod_rule_update",
        AutomodRuleDelete = 142 "automod_rule_delete",
        AutomodBlockMessage = 143 "automod_block_message",
        AutomodFlagMessage = 144 "automod_flag_message",
        AutomodTimeoutMember = 145 "automod_timeout_member",
        AutomodQuarantineUser = 146 "automod_quarantine_user",
        CreatorMonetizationRequestCreated = 150 "creator_monetization_request_created",
        CreatorMonetizationTermsAccepted = 151 "creator_monetization_terms_accepted",
        OnboardingPromptCreate = 163 "onboarding_prompt_create",
        OnboardingPromptUpdate = 164 "onboarding_prompt_update",
        OnboardingPromptDelete = 165 "onboarding_prompt_delete",
        OnboardingCreate = 166 "onboarding_create",
        OnboardingUpdate = 167 "onboarding_update",
        HomeSettingsCreate = 190 "home_settings_create",
        HomeSettingsUpdate = 191 "home_settings_update",
    }
}

#[test]
fn user_flags() {
    members! { UserFlags;
        Staff = 1 "staff",
        Partner = 2 "partner",
        Hypesquad = 4 "hypesquad",
        BugHunter = 8 "bug_hunter",
        MfaSms = 16 "mfa_sms",
        PremiumPromoDismissed = 32 "premium_promo_dismissed",
        HypesquadBravery = 64 "hypesquad_bravery",
        HypesquadBrilliance = 128 "hypesquad_brilliance",
        HypesquadBalance = 256 "hypesquad_balance",
        EarlySupporter = 512 "early_supporter",
        TeamUser = 1024 "team_user",
        System = 4096 "system",
        HasUnreadUrgentMessages = 8192 "has_unread_urgent_messages",
        BugHunterLevel2 = 16384 "bug_hunter_level_2",
        VerifiedBot = 65536 "verified_bot",
        VerifiedBotDeveloper = 131072 "verified_bot_developer",
        DiscordCertifiedModerator = 262144 "discord_certified_moderator",
        BotHttpInteractions = 524288 "bot_http_interactions",
        Spammer = 1048576 "spammer",
        ActiveDeveloper = 4194304 "active_developer",
    }
}

#[test]
fn activity_type() {
    members! { ActivityType;
        Unknown = -1 "unknown",
        Playing = 0 "playing",
        Streaming = 1 "streaming",
        Listening = 2 "listening",
        Watching = 3 "watching",
        Custom = 4 "custom",
        Competing = 5 "competing",
    }
}

#[test]
fn team_membership_state() {
    members! { TeamMembershipState;
        Invited = 1 "invited",
        Accepted = 2 "accepted",
    }
}

#[test]
fn team_member_role() {
    members! { TeamMemberRole;
        Admin = "admin" "admin",
        Developer = "developer" "developer",
        ReadOnly = "read_only" "read_only",
    }
}

#[test]
fn webhook_type() {
    members! { WebhookType;
        Incoming = 1 "incoming",
        ChannelFollower = 2 "channel_follower",
        Application = 3 "application",
    }
}

#[test]
fn expire_behaviour() {
    let _: discord::ExpireBehavior = discord::ExpireBehaviour::Kick;
    members! { ExpireBehaviour;
        RemoveRole = 0 "remove_role",
        Kick = 1 "kick",
    }
}

#[test]
fn sticker_type() {
    members! { StickerType;
        Standard = 1 "standard",
        Guild = 2 "guild",
    }
}

#[test]
fn sticker_format_type() {
    members! { StickerFormatType;
        Png = 1 "png",
        Apng = 2 "apng",
        Lottie = 3 "lottie",
        Gif = 4 "gif",
    }
}

#[test]
fn invite_target() {
    members! { InviteTarget;
        Unknown = 0 "unknown",
        Stream = 1 "stream",
        EmbeddedApplication = 2 "embedded_application",
    }
}

#[test]
fn interaction_type() {
    members! { InteractionType;
        Ping = 1 "ping",
        ApplicationCommand = 2 "application_command",
        Component = 3 "component",
        Autocomplete = 4 "autocomplete",
        ModalSubmit = 5 "modal_submit",
    }
}

#[test]
fn interaction_response_type() {
    members! { InteractionResponseType;
        Pong = 1 "pong",
        ChannelMessage = 4 "channel_message",
        DeferredChannelMessage = 5 "deferred_channel_message",
        DeferredMessageUpdate = 6 "deferred_message_update",
        MessageUpdate = 7 "message_update",
        AutocompleteResult = 8 "autocomplete_result",
        Modal = 9 "modal",
        LaunchActivity = 12 "launch_activity",
    }
}

#[test]
fn video_quality_mode() {
    members! { VideoQualityMode;
        Auto = 1 "auto",
        Full = 2 "full",
    }
}

#[test]
fn component_type() {
    members! { ComponentType;
        ActionRow = 1 "action_row",
        Button = 2 "button",
        Select = 3 "select",
        StringSelect = 3 "select",
        TextInput = 4 "text_input",
        UserSelect = 5 "user_select",
        RoleSelect = 6 "role_select",
        MentionableSelect = 7 "mentionable_select",
        ChannelSelect = 8 "channel_select",
        Section = 9 "section",
        TextDisplay = 10 "text_display",
        Thumbnail = 11 "thumbnail",
        MediaGallery = 12 "media_gallery",
        File = 13 "file",
        Separator = 14 "separator",
        Container = 17 "container",
        Label = 18 "label",
        FileUpload = 19 "file_upload",
        RadioGroup = 21 "radio_group",
        CheckboxGroup = 22 "checkbox_group",
        Checkbox = 23 "checkbox",
    }
}

#[test]
fn button_style() {
    members! { ButtonStyle;
        Primary = 1 "primary",
        Secondary = 2 "secondary",
        Success = 3 "success",
        Danger = 4 "danger",
        Link = 5 "link",
        Premium = 6 "premium",
        Blurple = 1 "primary",
        Grey = 2 "secondary",
        Gray = 2 "secondary",
        Green = 3 "success",
        Red = 4 "danger",
        Url = 5 "link",
    }
}

#[test]
fn text_style() {
    members! { TextStyle;
        Short = 1 "short",
        Paragraph = 2 "paragraph",
        Long = 2 "paragraph",
    }
}

#[test]
fn privacy_level() {
    members! { PrivacyLevel;
        GuildOnly = 2 "guild_only",
    }
}

#[test]
fn nsfw_level() {
    members! { NSFWLevel;
        Default = 0 "default",
        Explicit = 1 "explicit",
        Safe = 2 "safe",
        AgeRestricted = 3 "age_restricted",
    }
}

#[test]
fn mfa_level() {
    members! { MFALevel;
        Disabled = 0 "disabled",
        Require2fa = 1 "require_2fa",
    }
}

#[test]
fn locale() {
    members! { Locale;
        AmericanEnglish = "en-US" "american_english",
        BritishEnglish = "en-GB" "british_english",
        Bulgarian = "bg" "bulgarian",
        Chinese = "zh-CN" "chinese",
        TaiwanChinese = "zh-TW" "taiwan_chinese",
        Croatian = "hr" "croatian",
        Czech = "cs" "czech",
        Indonesian = "id" "indonesian",
        Danish = "da" "danish",
        Dutch = "nl" "dutch",
        Finnish = "fi" "finnish",
        French = "fr" "french",
        German = "de" "german",
        Greek = "el" "greek",
        Hindi = "hi" "hindi",
        Hungarian = "hu" "hungarian",
        Italian = "it" "italian",
        Japanese = "ja" "japanese",
        Korean = "ko" "korean",
        LatinAmericanSpanish = "es-419" "latin_american_spanish",
        Lithuanian = "lt" "lithuanian",
        Norwegian = "no" "norwegian",
        Polish = "pl" "polish",
        BrazilPortuguese = "pt-BR" "brazil_portuguese",
        Romanian = "ro" "romanian",
        Russian = "ru" "russian",
        SpainSpanish = "es-ES" "spain_spanish",
        Swedish = "sv-SE" "swedish",
        Thai = "th" "thai",
        Turkish = "tr" "turkish",
        Ukrainian = "uk" "ukrainian",
        Vietnamese = "vi" "vietnamese",
    }
}

#[test]
fn entity_type() {
    members! { EntityType;
        StageInstance = 1 "stage_instance",
        Voice = 2 "voice",
        External = 3 "external",
    }
}

#[test]
fn event_status() {
    members! { EventStatus;
        Scheduled = 1 "scheduled",
        Active = 2 "active",
        Completed = 3 "completed",
        Canceled = 4 "canceled",
        Ended = 3 "completed",
        Cancelled = 4 "canceled",
    }
}

#[test]
fn app_command_option_type() {
    members! { AppCommandOptionType;
        Subcommand = 1 "subcommand",
        SubcommandGroup = 2 "subcommand_group",
        String = 3 "string",
        Integer = 4 "integer",
        Boolean = 5 "boolean",
        User = 6 "user",
        Channel = 7 "channel",
        Role = 8 "role",
        Mentionable = 9 "mentionable",
        Number = 10 "number",
        Attachment = 11 "attachment",
    }
}

#[test]
fn app_command_type() {
    members! { AppCommandType;
        ChatInput = 1 "chat_input",
        User = 2 "user",
        Message = 3 "message",
    }
}

#[test]
fn app_command_permission_type() {
    members! { AppCommandPermissionType;
        Role = 1 "role",
        User = 2 "user",
        Channel = 3 "channel",
    }
}

#[test]
fn auto_mod_rule_trigger_type() {
    members! { AutoModRuleTriggerType;
        Keyword = 1 "keyword",
        HarmfulLink = 2 "harmful_link",
        Spam = 3 "spam",
        KeywordPreset = 4 "keyword_preset",
        MentionSpam = 5 "mention_spam",
        MemberProfile = 6 "member_profile",
    }
}

#[test]
fn auto_mod_rule_event_type() {
    members! { AutoModRuleEventType;
        MessageSend = 1 "message_send",
        MemberUpdate = 2 "member_update",
    }
}

#[test]
fn auto_mod_rule_action_type() {
    members! { AutoModRuleActionType;
        BlockMessage = 1 "block_message",
        SendAlertMessage = 2 "send_alert_message",
        Timeout = 3 "timeout",
        BlockMemberInteractions = 4 "block_member_interactions",
    }
}

#[test]
fn forum_layout_type() {
    members! { ForumLayoutType;
        NotSet = 0 "not_set",
        ListView = 1 "list_view",
        GalleryView = 2 "gallery_view",
    }
}

#[test]
fn forum_order_type() {
    members! { ForumOrderType;
        LatestActivity = 0 "latest_activity",
        CreationDate = 1 "creation_date",
    }
}

#[test]
fn select_default_value_type() {
    members! { SelectDefaultValueType;
        User = "user" "user",
        Role = "role" "role",
        Channel = "channel" "channel",
    }
}

#[test]
fn sku_type() {
    members! { SKUType;
        Durable = 2 "durable",
        Consumable = 3 "consumable",
        Subscription = 5 "subscription",
        SubscriptionGroup = 6 "subscription_group",
    }
}

#[test]
fn entitlement_type() {
    members! { EntitlementType;
        Purchase = 1 "purchase",
        PremiumSubscription = 2 "premium_subscription",
        DeveloperGift = 3 "developer_gift",
        TestModePurchase = 4 "test_mode_purchase",
        FreePurchase = 5 "free_purchase",
        UserGift = 6 "user_gift",
        PremiumPurchase = 7 "premium_purchase",
        ApplicationSubscription = 8 "application_subscription",
    }
}

#[test]
fn entitlement_owner_type() {
    members! { EntitlementOwnerType;
        Guild = 1 "guild",
        User = 2 "user",
    }
}

#[test]
fn poll_layout_type() {
    members! { PollLayoutType;
        Default = 1 "default",
    }
}

#[test]
fn invite_type() {
    members! { InviteType;
        Guild = 0 "guild",
        GroupDm = 1 "group_dm",
        Friend = 2 "friend",
    }
}

#[test]
fn reaction_type() {
    members! { ReactionType;
        Normal = 0 "normal",
        Burst = 1 "burst",
    }
}

#[test]
fn voice_channel_effect_animation_type() {
    members! { VoiceChannelEffectAnimationType;
        Premium = 0 "premium",
        Basic = 1 "basic",
    }
}

#[test]
fn subscription_status() {
    members! { SubscriptionStatus;
        Active = 0 "active",
        Ending = 1 "ending",
        Inactive = 2 "inactive",
    }
}

#[test]
fn status_display_type() {
    members! { StatusDisplayType;
        Name = 0 "name",
        State = 1 "state",
        Details = 2 "details",
    }
}

#[test]
fn onboarding_prompt_type() {
    members! { OnboardingPromptType;
        MultipleChoice = 0 "multiple_choice",
        Dropdown = 1 "dropdown",
    }
}

#[test]
fn onboarding_mode() {
    members! { OnboardingMode;
        Default = 0 "default",
        Advanced = 1 "advanced",
    }
}

#[test]
fn separator_spacing() {
    members! { SeparatorSpacing;
        Small = 1 "small",
        Large = 2 "large",
    }
}

#[test]
fn media_item_loading_state() {
    members! { MediaItemLoadingState;
        Unknown = 0 "unknown",
        Loading = 1 "loading",
        Loaded = 2 "loaded",
        NotFound = 3 "not_found",
    }
}

#[test]
fn collectible_type() {
    members! { CollectibleType;
        Nameplate = "nameplate" "nameplate",
    }
}

#[test]
fn nameplate_palette() {
    members! { NameplatePalette;
        Crimson = "crimson" "crimson",
        Berry = "berry" "berry",
        Sky = "sky" "sky",
        Teal = "teal" "teal",
        Forest = "forest" "forest",
        BubbleGum = "bubble_gum" "bubble_gum",
        Violet = "violet" "violet",
        Cobalt = "cobalt" "cobalt",
        Clover = "clover" "clover",
        Lemon = "lemon" "lemon",
        White = "white" "white",
    }
}

#[test]
fn system_channel_flags() {
    bits! { SystemChannelFlags;
        join_notifications = 0x1,
        premium_subscriptions = 0x2,
        guild_reminder_notifications = 0x4,
        join_notification_replies = 0x8,
        role_subscription_purchase_notifications = 0x10,
        role_subscription_purchase_notification_replies = 0x20,
        emoji_added = 0x100,
    }
}

#[test]
fn message_flags() {
    bits! { MessageFlags;
        crossposted = 0x1,
        is_crossposted = 0x2,
        suppress_embeds = 0x4,
        source_message_deleted = 0x8,
        urgent = 0x10,
        has_thread = 0x20,
        ephemeral = 0x40,
        loading = 0x80,
        failed_to_mention_some_roles_in_thread = 0x100,
        suppress_notifications = 0x1000,
        silent = 0x1000,
        voice = 0x2000,
        forwarded = 0x4000,
        components_v2 = 0x8000,
    }
}

#[test]
fn public_user_flags() {
    bits! { PublicUserFlags;
        staff = 0x1,
        partner = 0x2,
        hypesquad = 0x4,
        bug_hunter = 0x8,
        hypesquad_bravery = 0x40,
        hypesquad_brilliance = 0x80,
        hypesquad_balance = 0x100,
        early_supporter = 0x200,
        team_user = 0x400,
        system = 0x1000,
        bug_hunter_level_2 = 0x4000,
        verified_bot = 0x10000,
        verified_bot_developer = 0x20000,
        early_verified_bot_developer = 0x20000,
        discord_certified_moderator = 0x40000,
        bot_http_interactions = 0x80000,
        spammer = 0x100000,
        active_developer = 0x400000,
    }
}

#[test]
fn intents() {
    bits! { Intents;
        guilds = 0x1,
        members = 0x2,
        moderation = 0x4,
        bans = 0x4,
        emojis = 0x8,
        emojis_and_stickers = 0x8,
        expressions = 0x8,
        integrations = 0x10,
        webhooks = 0x20,
        invites = 0x40,
        voice_states = 0x80,
        presences = 0x100,
        messages = 0x1200,
        guild_messages = 0x200,
        dm_messages = 0x1000,
        reactions = 0x2400,
        guild_reactions = 0x400,
        dm_reactions = 0x2000,
        typing = 0x4800,
        guild_typing = 0x800,
        dm_typing = 0x4000,
        message_content = 0x8000,
        guild_scheduled_events = 0x10000,
        auto_moderation = 0x300000,
        auto_moderation_configuration = 0x100000,
        auto_moderation_execution = 0x200000,
        polls = 0x3000000,
        guild_polls = 0x1000000,
        dm_polls = 0x2000000,
    }
}

#[test]
fn member_cache_flags() {
    bits! { MemberCacheFlags;
        voice = 0x1,
        joined = 0x2,
    }
}

#[test]
fn application_flags() {
    bits! { ApplicationFlags;
        auto_mod_badge = 0x40,
        gateway_presence = 0x1000,
        gateway_presence_limited = 0x2000,
        gateway_guild_members = 0x4000,
        gateway_guild_members_limited = 0x8000,
        verification_pending_guild_limit = 0x10000,
        embedded = 0x20000,
        gateway_message_content = 0x40000,
        gateway_message_content_limited = 0x80000,
        app_commands_badge = 0x800000,
        active = 0x1000000,
    }
}

#[test]
fn channel_flags() {
    bits! { ChannelFlags;
        pinned = 0x2,
        require_tag = 0x10,
        hide_media_download_options = 0x8000,
    }
}

#[test]
fn auto_mod_presets() {
    bits! { AutoModPresets;
        profanity = 0x1,
        sexual_content = 0x2,
        slurs = 0x4,
    }
}

#[test]
fn app_command_context() {
    bits! { AppCommandContext;
        guild = 0x1,
        dm_channel = 0x2,
        private_channel = 0x4,
    }
}

#[test]
fn app_installation_type() {
    bits! { AppInstallationType;
        guild = 0x1,
        user = 0x2,
    }
}

#[test]
fn member_flags() {
    bits! { MemberFlags;
        did_rejoin = 0x1,
        completed_onboarding = 0x2,
        bypasses_verification = 0x4,
        started_onboarding = 0x8,
        guest = 0x10,
        started_home_actions = 0x20,
        completed_home_actions = 0x40,
        automod_quarantined_username = 0x80,
        automod_quarantined_guild_tag = 0x400,
        dm_settings_upsell_acknowledged = 0x200,
    }
}

#[test]
fn attachment_flags() {
    bits! { AttachmentFlags;
        clip = 0x1,
        thumbnail = 0x2,
        remix = 0x4,
        spoiler = 0x8,
        contains_explicit_media = 0x10,
        animated = 0x20,
    }
}

#[test]
fn role_flags() {
    bits! { RoleFlags;
        in_prompt = 0x1,
    }
}

#[test]
fn sku_flags() {
    bits! { SKUFlags;
        available = 0x4,
        guild_subscription = 0x80,
        user_subscription = 0x100,
    }
}

#[test]
fn embed_flags() {
    bits! { EmbedFlags;
        contains_explicit_media = 0x10,
        content_inventory_entry = 0x20,
    }
}

#[test]
fn invite_flags() {
    bits! { InviteFlags;
        guest = 0x1,
    }
}

#[test]
fn permissions() {
    bits! { Permissions;
        create_instant_invite = 0x1,
        kick_members = 0x2,
        ban_members = 0x4,
        administrator = 0x8,
        manage_channels = 0x10,
        manage_guild = 0x20,
        add_reactions = 0x40,
        view_audit_log = 0x80,
        priority_speaker = 0x100,
        stream = 0x200,
        read_messages = 0x400,
        view_channel = 0x400,
        send_messages = 0x800,
        send_tts_messages = 0x1000,
        manage_messages = 0x2000,
        embed_links = 0x4000,
        attach_files = 0x8000,
        read_message_history = 0x10000,
        mention_everyone = 0x20000,
        external_emojis = 0x40000,
        use_external_emojis = 0x40000,
        view_guild_insights = 0x80000,
        connect = 0x100000,
        speak = 0x200000,
        mute_members = 0x400000,
        deafen_members = 0x800000,
        move_members = 0x1000000,
        use_voice_activation = 0x2000000,
        change_nickname = 0x4000000,
        manage_nicknames = 0x8000000,
        manage_roles = 0x10000000,
        manage_permissions = 0x10000000,
        manage_webhooks = 0x20000000,
        manage_expressions = 0x40000000,
        manage_emojis = 0x40000000,
        manage_emojis_and_stickers = 0x40000000,
        use_application_commands = 0x80000000,
        request_to_speak = 0x100000000,
        manage_events = 0x200000000,
        manage_threads = 0x400000000,
        create_public_threads = 0x800000000,
        create_private_threads = 0x1000000000,
        external_stickers = 0x2000000000,
        use_external_stickers = 0x2000000000,
        send_messages_in_threads = 0x4000000000,
        use_embedded_activities = 0x8000000000,
        moderate_members = 0x10000000000,
        view_creator_monetization_analytics = 0x20000000000,
        use_soundboard = 0x40000000000,
        create_expressions = 0x80000000000,
        create_events = 0x100000000000,
        use_external_sounds = 0x200000000000,
        send_voice_messages = 0x400000000000,
        set_voice_channel_status = 0x1000000000000,
        send_polls = 0x2000000000000,
        create_polls = 0x2000000000000,
        use_external_apps = 0x4000000000000,
        pin_messages = 0x8000000000000,
        bypass_slowmode = 0x10000000000000,
    }
}

#[test]
fn permission_overwrite() {
    macro_rules! check {
        ($($name:ident,)*) => {$(
            let overwrite = discord::PermissionOverwrite::new().$name(true);
            assert_eq!(overwrite.pair(), (discord::Permissions::default().$name(true), Default::default()));
        )*};
    }
    check! {
        create_instant_invite,
        kick_members,
        ban_members,
        administrator,
        manage_channels,
        manage_guild,
        add_reactions,
        view_audit_log,
        priority_speaker,
        stream,
        read_messages,
        view_channel,
        send_messages,
        send_tts_messages,
        manage_messages,
        embed_links,
        attach_files,
        read_message_history,
        mention_everyone,
        external_emojis,
        use_external_emojis,
        view_guild_insights,
        connect,
        speak,
        mute_members,
        deafen_members,
        move_members,
        use_voice_activation,
        change_nickname,
        manage_nicknames,
        manage_roles,
        manage_permissions,
        manage_webhooks,
        manage_expressions,
        manage_emojis,
        manage_emojis_and_stickers,
        use_application_commands,
        request_to_speak,
        manage_events,
        manage_threads,
        create_public_threads,
        create_private_threads,
        external_stickers,
        use_external_stickers,
        send_messages_in_threads,
        use_embedded_activities,
        moderate_members,
        view_creator_monetization_analytics,
        use_soundboard,
        create_expressions,
        create_events,
        use_external_sounds,
        send_voice_messages,
        set_voice_channel_status,
        send_polls,
        create_polls,
        use_external_apps,
        pin_messages,
        bypass_slowmode,
    }
}
