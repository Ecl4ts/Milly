//! Which mentions in a message notify people.

use serde_json::{Value, json};

use crate::abc::Snowflake;

/// Whether a kind of mention is allowed: all of them, none, or only some.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mentions {
    /// All or none.
    All(bool),
    /// Only these IDs, at most 100.
    Only(Vec<u64>),
}

impl From<bool> for Mentions {
    fn from(all: bool) -> Self {
        Self::All(all)
    }
}
impl<T: Snowflake> From<&[T]> for Mentions {
    fn from(objects: &[T]) -> Self {
        Self::Only(objects.iter().map(Snowflake::id).collect())
    }
}
impl<T: Snowflake, const N: usize> From<[T; N]> for Mentions {
    fn from(objects: [T; N]) -> Self {
        Self::Only(objects.iter().map(Snowflake::id).collect())
    }
}
impl<T: Snowflake> From<Vec<T>> for Mentions {
    fn from(objects: Vec<T>) -> Self {
        Self::Only(objects.iter().map(Snowflake::id).collect())
    }
}

/// Controls which mentions in a message notify people.
///
/// Whatever is left out is taken from the client's default, and is allowed if that does not set it
/// either.
///
/// ```
/// use discord::AllowedMentions;
/// let nobody_but = AllowedMentions::none().users([80351110224678912]);
/// let everyone_off = AllowedMentions::new().everyone(false);
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AllowedMentions {
    /// Whether `@everyone` and `@here` work.
    pub everyone: Option<bool>,
    /// Which users can be mentioned.
    pub users: Option<Mentions>,
    /// Which roles can be mentioned.
    pub roles: Option<Mentions>,
    /// Whether a reply mentions the author of the original message.
    pub replied_user: Option<bool>,
}

impl AllowedMentions {
    /// Sets nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// Allows every mention.
    pub fn all() -> Self {
        Self::new().everyone(true).users(true).roles(true).replied_user(true)
    }

    /// Allows no mention.
    pub fn none() -> Self {
        Self::new().everyone(false).users(false).roles(false).replied_user(false)
    }

    /// Sets whether `@everyone` and `@here` work.
    #[must_use]
    pub fn everyone(mut self, everyone: bool) -> Self {
        self.everyone = Some(everyone);
        self
    }

    /// Sets which users can be mentioned: `true`, `false` or a list.
    #[must_use]
    pub fn users(mut self, users: impl Into<Mentions>) -> Self {
        self.users = Some(users.into());
        self
    }

    /// Sets which roles can be mentioned: `true`, `false` or a list.
    #[must_use]
    pub fn roles(mut self, roles: impl Into<Mentions>) -> Self {
        self.roles = Some(roles.into());
        self
    }

    /// Sets whether a reply mentions the author of the original message.
    #[must_use]
    pub fn replied_user(mut self, replied_user: bool) -> Self {
        self.replied_user = Some(replied_user);
        self
    }

    /// Converts to Discord's JSON.
    pub fn to_dict(&self) -> Value {
        let mut parse = Vec::new();
        let mut data = json!({});
        if self.everyone != Some(false) {
            parse.push("everyone");
        }
        for (key, mentions) in [("users", &self.users), ("roles", &self.roles)] {
            match mentions {
                None | Some(Mentions::All(true)) => parse.push(key),
                Some(Mentions::All(false)) => {}
                Some(Mentions::Only(ids)) => {
                    data[key] = ids.iter().map(u64::to_string).collect::<Vec<_>>().into();
                }
            }
        }
        if self.replied_user != Some(false) {
            data["replied_user"] = true.into();
        }
        data["parse"] = parse.into();
        data
    }

    /// Combines two settings. What `other` sets wins.
    #[must_use]
    pub fn merge(&self, other: &Self) -> Self {
        let other = other.clone();
        Self {
            everyone: other.everyone.or(self.everyone),
            users: other.users.or_else(|| self.users.clone()),
            roles: other.roles.or_else(|| self.roles.clone()),
            replied_user: other.replied_user.or(self.replied_user),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unset_means_allowed() {
        let all = json!({ "parse": ["everyone", "users", "roles"], "replied_user": true });
        assert_eq!(AllowedMentions::new().to_dict(), all);
        assert_eq!(AllowedMentions::all().to_dict(), all);
        assert_eq!(AllowedMentions::none().to_dict(), json!({ "parse": [] }));
        assert_eq!(AllowedMentions::none().replied_user(true).replied_user, Some(true));
        let some = AllowedMentions::none().users([1, 2]).roles(true);
        assert_eq!(some.to_dict(), json!({ "parse": ["roles"], "users": ["1", "2"] }));
    }

    #[test]
    fn merging_prefers_the_other_side() {
        let base = AllowedMentions::none();
        let merged = base.merge(&AllowedMentions::new().everyone(true).users(vec![5]));
        assert_eq!((merged.everyone, merged.roles), (Some(true), Some(Mentions::All(false))));
        assert_eq!(merged.users, Some(Mentions::Only(vec![5])));
    }
}
