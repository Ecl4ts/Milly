//! Cooldowns.

use std::fmt;

/// Who shares a cooldown or concurrency limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BucketType {
    /// Everyone.
    Default,
    /// Each user.
    User,
    /// Each guild.
    Guild,
    /// Each channel.
    Channel,
    /// Each member of each guild.
    Member,
    /// Each category.
    Category,
    /// Everyone with the same top role.
    Role,
}

impl fmt::Display for BucketType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Default => "default",
            Self::User => "user",
            Self::Guild => "guild",
            Self::Channel => "channel",
            Self::Member => "member",
            Self::Category => "category",
            Self::Role => "role",
        })
    }
}

/// How often something can be used: `rate` times every `per` seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cooldown {
    /// How many uses are allowed per window.
    pub rate: u32,
    /// The length of the window in seconds.
    pub per: f64,
}
