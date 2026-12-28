//! Permissions and channel permission overwrites.

flags! {
    /// A set of Discord permissions.
    ///
    /// Fields can be read and assigned directly, or set in a chain:
    ///
    /// ```
    /// use discord::Permissions;
    /// let perms = Permissions::none().manage_messages(true);
    /// assert!(perms.manage_messages && !perms.ban_members);
    /// ```

    pub struct Permissions {
        /// Returns `true` if the user can create instant invites.
        create_instant_invite = 0,
        /// Returns `true` if the user can kick users from the guild.
        kick_members = 1,
        /// Returns `true` if a user can ban users from the guild.
        ban_members = 2,
        /// Returns `true` if a user is an administrator. This role overrides all other permissions.
        ///
        /// This also bypasses all channel-specific overrides.
        administrator = 3,
        /// Returns `true` if a user can edit, delete, or create channels in the guild.
        ///
        /// This also corresponds to the "Manage Channel" channel-specific override.
        manage_channels = 4,
        /// Returns `true` if a user can edit guild properties.
        manage_guild = 5,
        /// Returns `true` if a user can add reactions to messages.
        add_reactions = 6,
        /// Returns `true` if a user can view the guild's audit log.
        view_audit_log = 7,
        /// Returns `true` if a user can be more easily heard while talking.
        priority_speaker = 8,
        /// Returns `true` if a user can stream in a voice channel.
        stream = 9,
        /// Returns `true` if a user can read messages from all or specific text channels.
        read_messages = 10,
        /// Returns `true` if a user can send messages from all or specific text channels.
        send_messages = 11,
        /// Returns `true` if a user can send TTS messages from all or specific text channels.
        send_tts_messages = 12,
        /// Returns `true` if a user can delete messages in a text channel.
        manage_messages = 13,
        /// Returns `true` if a user's messages will automatically be embedded by Discord.
        embed_links = 14,
        /// Returns `true` if a user can send files in their messages.
        attach_files = 15,
        /// Returns `true` if a user can read a text channel's previous messages.
        read_message_history = 16,
        /// Returns `true` if a user's @everyone or @here will mention everyone in the text channel.
        mention_everyone = 17,
        /// Returns `true` if a user can use emojis from other guilds.
        external_emojis = 18,
        /// Returns `true` if a user can view the guild's insights.
        view_guild_insights = 19,
        /// Returns `true` if a user can connect to a voice channel.
        connect = 20,
        /// Returns `true` if a user can speak in a voice channel.
        speak = 21,
        /// Returns `true` if a user can mute other users.
        mute_members = 22,
        /// Returns `true` if a user can deafen other users.
        deafen_members = 23,
        /// Returns `true` if a user can move users between other voice channels.
        move_members = 24,
        /// Returns `true` if a user can use voice activation in voice channels.
        use_voice_activation = 25,
        /// Returns `true` if a user can change their nickname in the guild.
        change_nickname = 26,
        /// Returns `true` if a user can change other user's nickname in the guild.
        manage_nicknames = 27,
        /// Returns `true` if a user can create or edit roles less than their role's position.
        ///
        /// This also corresponds to the "Manage Permissions" channel-specific override.
        manage_roles = 28,
        /// Returns `true` if a user can create, edit, or delete webhooks.
        manage_webhooks = 29,
        /// Returns `true` if a user can edit or delete emojis, stickers, and soundboard sounds.
        manage_expressions = 30,
        /// Returns `true` if a user can use slash commands.
        use_application_commands = 31,
        /// Returns `true` if a user can request to speak in a stage channel.
        request_to_speak = 32,
        /// Returns `true` if a user can manage guild events.
        manage_events = 33,
        /// Returns `true` if a user can manage threads.
        manage_threads = 34,
        /// Returns `true` if a user can create public threads.
        create_public_threads = 35,
        /// Returns `true` if a user can create private threads.
        create_private_threads = 36,
        /// Returns `true` if a user can use stickers from other guilds.
        external_stickers = 37,
        /// Returns `true` if a user can send messages in threads.
        send_messages_in_threads = 38,
        /// Returns `true` if a user can launch an embedded application in a Voice channel.
        use_embedded_activities = 39,
        /// Returns `true` if a user can time out other members.
        moderate_members = 40,
        /// Returns `true` if a user can view role subscription insights.
        view_creator_monetization_analytics = 41,
        /// Returns `true` if a user can use the soundboard.
        use_soundboard = 42,
        /// Returns `true` if a user can create emojis, stickers, and soundboard sounds.
        create_expressions = 43,
        /// Returns `true` if a user can create guild events.
        create_events = 44,
        /// Returns `true` if a user can use sounds from other guilds.
        use_external_sounds = 45,
        /// Returns `true` if a user can send voice messages.
        send_voice_messages = 46,
        /// Returns `true` if a user can set voice channel status.
        set_voice_channel_status = 48,
        /// Returns `true` if a user can send poll messages.
        send_polls = 49,
        /// Returns `true` if a user can use external apps.
        use_external_apps = 50,
        /// Returns `true` if a user can pin messages.
        pin_messages = 51,
        /// Returns `true` if a user can bypass slowmode.
        bypass_slowmode = 52,
    }
    alias {
        /// An alias for `read_messages`.
        view_channel / get_view_channel / set_view_channel = 0x400,
        /// An alias for `external_emojis`.
        use_external_emojis / get_use_external_emojis / set_use_external_emojis = 0x40000,
        /// An alias for `manage_roles`.
        manage_permissions / get_manage_permissions / set_manage_permissions = 0x10000000,
        /// An alias for `manage_expressions`.
        manage_emojis / get_manage_emojis / set_manage_emojis = 0x40000000,
        /// An alias for `manage_expressions`.
        manage_emojis_and_stickers / get_manage_emojis_and_stickers / set_manage_emojis_and_stickers = 0x40000000,
        /// An alias for `external_stickers`.
        use_external_stickers / get_use_external_stickers / set_use_external_stickers = 0x2000000000,
        /// An alias for `send_polls`.
        create_polls / get_create_polls / set_create_polls = 0x2000000000000,
    }
}

impl Permissions {
    /// No permissions.
    pub const fn none() -> Self {
        Self::from_bits(0)
    }

    /// Every permission.
    pub const fn all() -> Self {
        Self::from_bits(0b0000_0000_0001_1111_0111_1111_1111_1111_1111_1111_1111_1111_1111_1111_1111_1111)
    }

    /// Every permission that can be set on a channel.
    pub const fn all_channel() -> Self {
        Self::from_bits(0b0000_0000_0001_1110_0110_0100_1111_1101_1011_0011_1111_0111_1111_1111_0101_0001)
    }

    /// The "General" permissions of the Discord UI.
    pub const fn general() -> Self {
        Self::from_bits(0b0000_0000_0000_0000_0000_1010_0000_0000_0111_0000_0000_1000_0000_0100_1011_0000)
    }

    /// The "Membership" permissions of the Discord UI.
    pub const fn membership() -> Self {
        Self::from_bits(0b0000_0000_0000_0000_0000_0001_0000_0000_0000_1100_0000_0000_0000_0000_0000_0111)
    }

    /// The "Text" permissions of the Discord UI.
    pub const fn text() -> Self {
        Self::from_bits(0b0000_0000_0001_1110_0100_0000_0111_1100_1000_0000_0000_0111_1111_1000_0100_0000)
    }

    /// The "Voice" permissions of the Discord UI.
    pub const fn voice() -> Self {
        Self::from_bits(0b0000_0000_0000_0001_0010_0100_1000_0000_0000_0011_1111_0000_0000_0011_0000_0000)
    }

    /// The "Stage Channel" permissions of the Discord UI.
    pub const fn stage() -> Self {
        Self::from_bits(1 << 32)
    }

    /// What a stage moderator needs.
    pub const fn stage_moderator() -> Self {
        Self::from_bits(0b0000_0000_0000_0000_0000_0000_0000_0000_0000_0001_0100_0000_0000_0000_0001_0000)
    }

    /// Every permission that requires two-factor authentication when the server enforces it.
    pub const fn elevated() -> Self {
        Self::from_bits(0b0000_0000_0000_0000_0000_0001_0000_0100_0111_0000_0000_0000_0010_0000_0011_1110)
    }

    /// The "Apps" permissions of the Discord UI.
    pub const fn apps() -> Self {
        Self::from_bits(0b0000_0000_0000_0100_0000_0000_1000_0000_1000_0000_0000_0000_0000_0000_0000_0000)
    }

    /// The "Events" permissions of the Discord UI.
    pub const fn events() -> Self {
        Self::from_bits(0b0000_0000_0000_0000_0001_0000_0000_0010_0000_0000_0000_0000_0000_0000_0000_0000)
    }

    /// The "Advanced" permissions of the Discord UI.
    pub const fn advanced() -> Self {
        Self::from_bits(1 << 3)
    }

    /// The bits removed from a member who is timed out.
    pub(crate) const fn timeout_mask() -> u64 {
        Self::from_bits(1 << 10 | 1 << 16).value()
    }

    pub(crate) const fn dm_permissions() -> Self {
        Self::text()
            .read_messages(true)
            .send_tts_messages(false)
            .manage_messages(false)
            .pin_messages(true)
            .create_private_threads(false)
            .create_public_threads(false)
            .manage_threads(false)
            .send_messages_in_threads(false)
            .bypass_slowmode(false)
    }

    pub(crate) const fn user_installed_permissions(in_guild: bool) -> Self {
        Self::none()
            .send_messages(true)
            .attach_files(true)
            .embed_links(true)
            .external_emojis(true)
            .send_voice_messages(true)
            .read_messages(in_guild)
            .send_tts_messages(in_guild)
            .send_messages_in_threads(in_guild)
    }

    /// Whether every permission here is also in `other`.
    pub const fn is_subset(&self, other: &Self) -> bool {
        self.value() & other.value() == self.value()
    }

    /// Whether every permission in `other` is also here.
    pub const fn is_superset(&self, other: &Self) -> bool {
        other.is_subset(self)
    }

    /// Whether this is a subset of `other` and the two differ.
    pub const fn is_strict_subset(&self, other: &Self) -> bool {
        self.is_subset(other) && self.value() != other.value()
    }

    /// Whether this is a superset of `other` and the two differ.
    pub const fn is_strict_superset(&self, other: &Self) -> bool {
        other.is_strict_subset(self)
    }

    /// Applies several `(name, value)` changes at once. Unknown names are ignored.
    ///
    /// ```
    /// let mut perms = discord::Permissions::none();
    /// perms.update([("send_messages", true), ("view_channel", true)]);
    /// assert!(perms.send_messages && perms.read_messages);
    /// ```
    pub fn update<'a>(&mut self, changes: impl IntoIterator<Item = (&'a str, bool)>) {
        for (name, value) in changes {
            if let Some(mask) = Self::mask_of(name) {
                let bits = self.value();
                *self = Self::from_value(if value { bits | mask } else { bits & !mask });
            }
        }
    }

    pub(crate) fn mask_of(name: &str) -> Option<u64> {
        let name = PermissionOverwrite::ALIASES
            .iter()
            .find(|(alias, _)| *alias == name)
            .map_or(name, |(_, real)| real);
        Self::VALID_FLAGS.iter().find(|(flag, _)| *flag == name).map(|(_, bit)| *bit)
    }

    /// Removes everything in `deny`, then adds everything in `allow`.
    pub const fn handle_overwrite(&mut self, allow: u64, deny: u64) {
        *self = Self::from_bits((self.value() & !deny) | allow);
    }
}

/// `a <= b` means "is a subset of", as in discord.py.
impl PartialOrd for Permissions {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        use std::cmp::Ordering;
        match (self.is_subset(other), other.is_subset(self)) {
            (true, true) => Some(Ordering::Equal),
            (true, false) => Some(Ordering::Less),
            (false, true) => Some(Ordering::Greater),
            (false, false) => None,
        }
    }
}

impl serde::Serialize for Permissions {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(&self.value())
    }
}

impl<'de> serde::Deserialize<'de> for Permissions {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        crate::internal::bits(d).map(Self::from_value)
    }
}

macro_rules! overwrite {
    ($($f:ident),*; alias $($a:ident = $t:ident),*) => {
        /// Permissions of one role or member in one channel: `Some(true)` allows, `Some(false)`
        /// denies and `None` inherits.
        ///
        /// ```
        /// use discord::PermissionOverwrite;
        /// let mut overwrite = PermissionOverwrite::new().read_messages(false);
        /// overwrite.send_messages = Some(true);
        /// assert_eq!(overwrite.read_messages, Some(false));
        /// ```
        #[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
        pub struct PermissionOverwrite {
            $(
                #[doc = concat!("Overwrite for [`Permissions::", stringify!($f), "`](Permissions#structfield.", stringify!($f), ").")]
                pub $f: Option<bool>,
            )*
        }

        impl PermissionOverwrite {
            /// Every permission name that can be used, without aliases.
            pub const PURE_FLAGS: &'static [&'static str] = &[$(stringify!($f)),*];
            pub(crate) const ALIASES: &'static [(&'static str, &'static str)] = &[$((stringify!($a), stringify!($t))),*];

            /// An overwrite that inherits everything.
            pub fn new() -> Self { Self::default() }

            $(
                #[doc = concat!("Sets [`Permissions::", stringify!($f), "`](Permissions#structfield.", stringify!($f), ").")]
                #[must_use]
                pub fn $f(mut self, value: impl Into<Option<bool>>) -> Self { self.$f = value.into(); self }
            )*
            $(
                #[doc = concat!("An alias for `", stringify!($t), "`.")]
                #[must_use]
                pub fn $a(self, value: impl Into<Option<bool>>) -> Self { self.$t(value) }
            )*

            /// The overwrite as an `(allow, deny)` pair.
            pub fn pair(&self) -> (Permissions, Permissions) {
                (
                    Permissions::none()$(.$f(self.$f == Some(true)))*,
                    Permissions::none()$(.$f(self.$f == Some(false)))*,
                )
            }

            /// Builds an overwrite from an `(allow, deny)` pair. Deny wins, as in discord.py.
            pub fn from_pair(allow: Permissions, deny: Permissions) -> Self {
                Self { $($f: if deny.$f { Some(false) } else if allow.$f { Some(true) } else { None }),* }
            }

            /// Whether the overwrite inherits everything.
            pub fn is_empty(&self) -> bool { *self == Self::default() }

            /// Applies several `(name, value)` changes at once. Unknown names are ignored.
            pub fn update<'a>(&mut self, changes: impl IntoIterator<Item = (&'a str, Option<bool>)>) {
                for (name, value) in changes {
                    match name {
                        $(stringify!($f) => self.$f = value,)*
                        $(stringify!($a) => self.$t = value,)*
                        _ => {}
                    }
                }
            }

            /// Iterates over `(name, value)` pairs.
            pub fn iter(&self) -> impl Iterator<Item = (&'static str, Option<bool>)> + use<> {
                [$((stringify!($f), self.$f)),*].into_iter()
            }
        }
    };
}

/// Calls another macro with the names of all permissions, and their aliases.
macro_rules! permission_names {
    ($macro:ident) => {
        $macro! {
            create_instant_invite, kick_members, ban_members, administrator, manage_channels, manage_guild, add_reactions, view_audit_log, priority_speaker, stream, read_messages, send_messages, send_tts_messages, manage_messages, embed_links, attach_files, read_message_history, mention_everyone, external_emojis, view_guild_insights, connect, speak, mute_members, deafen_members, move_members, use_voice_activation, change_nickname, manage_nicknames, manage_roles, manage_webhooks, manage_expressions, use_application_commands, request_to_speak, manage_events, manage_threads, create_public_threads, create_private_threads, external_stickers, send_messages_in_threads, use_embedded_activities, moderate_members, view_creator_monetization_analytics, use_soundboard, create_expressions, create_events, use_external_sounds, send_voice_messages, set_voice_channel_status, send_polls, use_external_apps, pin_messages, bypass_slowmode;
            alias view_channel = read_messages, use_external_emojis = external_emojis, manage_permissions = manage_roles, manage_emojis = manage_expressions, manage_emojis_and_stickers = manage_expressions, use_external_stickers = external_stickers, create_polls = send_polls
        }
    };
}
pub(crate) use permission_names;
permission_names!(overwrite);

impl std::fmt::Debug for PermissionOverwrite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map().entries(self.iter().filter_map(|(name, value)| Some((name, value?)))).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_and_comparisons() {
        assert_eq!(Permissions::advanced(), Permissions::none().administrator(true));
        assert!(Permissions::text() < Permissions::all());
        assert!(Permissions::all().is_strict_superset(&Permissions::voice()));
        assert!(Permissions::text().partial_cmp(&Permissions::voice()).is_none());
        let elevated = Permissions::elevated();
        assert!(elevated.ban_members && elevated.moderate_members && !elevated.send_messages);
    }

    #[test]
    fn all_has_every_flag() {
        let flags = Permissions::VALID_FLAGS.iter().fold(0, |all, (_, bit)| all | bit);
        assert_eq!(Permissions::all().value(), flags);
    }

    #[test]
    fn handle_overwrite_denies_before_allowing() {
        let mut perms = Permissions::from_value(0b1010);
        perms.handle_overwrite(0b0101, 0b1111);
        assert_eq!(perms.value(), 0b0101);
    }

    #[test]
    fn aliases_share_a_bit() {
        let mut perms = Permissions::none().view_channel(true);
        assert!(perms.read_messages && perms.get_view_channel());
        perms.update([("manage_permissions", true), ("nonsense", true)]);
        assert!(perms.manage_roles);
    }

    #[test]
    fn overwrite_pairs_round_trip() {
        let overwrite = PermissionOverwrite::new().send_messages(true).view_channel(false).connect(None);
        let (allow, deny) = overwrite.pair();
        assert_eq!(
            (allow, deny),
            (Permissions::none().send_messages(true), Permissions::none().read_messages(true))
        );
        assert_eq!(PermissionOverwrite::from_pair(allow, deny), overwrite);
        assert!(!overwrite.is_empty() && PermissionOverwrite::new().is_empty());
        assert_eq!(overwrite.iter().filter(|(_, v)| v.is_some()).count(), 2);
    }

    #[test]
    fn permissions_are_strings_on_the_wire() {
        let perms: Permissions = serde_json::from_str("\"2048\"").unwrap();
        assert!(perms.send_messages);
        assert_eq!(serde_json::to_string(&perms).unwrap(), "\"2048\"");
    }
}
