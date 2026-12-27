//! Reactions to messages.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use serde::Deserialize;

use crate::Result;
use crate::abc::Snowflake;
use crate::emoji::EmojiInputType;
use crate::enums::ReactionType;
use crate::internal;
use crate::member::MemberOrUser;
use crate::message::{Message, MessageData};
use crate::partial_emoji::PartialEmoji;
use crate::user::UserData;
use crate::utils::AsyncIterator;

fn one() -> u32 {
    1
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
struct CountDetails {
    #[serde(default)]
    normal: u32,
    #[serde(default)]
    burst: u32,
}

/// What a message stores about each reaction to it.
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct ReactionData {
    pub(crate) emoji: PartialEmoji,
    #[serde(default = "one")]
    pub(crate) count: u32,
    #[serde(default)]
    pub(crate) me: bool,
    #[serde(default)]
    me_burst: bool,
    #[serde(default, deserialize_with = "internal::nullable")]
    count_details: CountDetails,
}

/// Custom emojis are compared by ID, because their name can change.
fn same(a: &PartialEmoji, b: &PartialEmoji) -> bool {
    match (a.id, b.id) {
        (None, None) => a.name == b.name,
        (a, b) => a == b,
    }
}

impl MessageData {
    /// Counts a reaction from the gateway and returns the new state of it.
    pub(crate) fn add_reaction(&mut self, emoji: &PartialEmoji, me: bool) -> ReactionData {
        if let Some(reaction) = self.reactions.iter_mut().find(|r| same(&r.emoji, emoji)) {
            reaction.count += 1;
            reaction.me |= me;
            return reaction.clone();
        }
        let emoji = emoji.clone();
        let reaction =
            ReactionData { emoji, count: 1, me, me_burst: false, count_details: CountDetails::default() };
        self.reactions.push(reaction.clone());
        reaction
    }

    /// The opposite of [`add_reaction`](Self::add_reaction). `None` if the reaction is not known.
    pub(crate) fn remove_reaction(&mut self, emoji: &PartialEmoji, me: bool) -> Option<ReactionData> {
        let index = self.reactions.iter().position(|r| same(&r.emoji, emoji))?;
        let reaction = &mut self.reactions[index];
        reaction.count = reaction.count.saturating_sub(1);
        reaction.me &= !me;
        Some(if reaction.count == 0 { self.reactions.remove(index) } else { reaction.clone() })
    }

    /// Removes every reaction with an emoji.
    pub(crate) fn clear_emoji(&mut self, emoji: &PartialEmoji) -> Option<ReactionData> {
        let index = self.reactions.iter().position(|r| same(&r.emoji, emoji))?;
        Some(self.reactions.remove(index))
    }
}

/// All reactions with the same emoji to a message.
///
/// Two of them are equal if they have the same emoji.
///
/// It is a snapshot: get it again through [`Message::reactions`] to see a newer count.
#[derive(Clone)]
#[non_exhaustive]
pub struct Reaction {
    /// The message that was reacted to.
    pub message: Message,
    /// The emoji. Compare it with a string to find a Unicode emoji: `reaction.emoji == "👍"`.
    pub emoji: EmojiInputType,
    /// How often it was used, normal and super reactions combined.
    pub count: u32,
    /// Whether the bot reacted with it.
    pub me: bool,
    /// Whether the bot sent a super reaction with it.
    pub me_burst: bool,
    /// The number of normal reactions. Only known for messages that were fetched.
    pub normal_count: u32,
    /// The number of super reactions. Only known for messages that were fetched.
    pub burst_count: u32,
}

impl Reaction {
    pub(crate) fn new(message: &Message, data: &ReactionData) -> Self {
        Self {
            message: message.clone(),
            emoji: EmojiInputType::resolve(&message.state, &data.emoji),
            count: data.count,
            me: data.me,
            me_burst: data.me_burst,
            normal_count: data.count_details.normal,
            burst_count: data.count_details.burst,
        }
    }

    /// Whether the emoji is a custom one, not a Unicode character.
    pub fn is_custom_emoji(&self) -> bool {
        !matches!(self.emoji, EmojiInputType::Str(_))
    }

    /// Removes the reaction of one user. Needs the `manage_messages` permission unless it is the bot's own.
    pub async fn remove(&self, user: impl Snowflake) -> Result<()> {
        self.message.remove_reaction(&self.emoji, user).await
    }

    /// Removes this reaction for everyone. Needs the `manage_messages` permission.
    pub async fn clear(&self) -> Result<()> {
        self.message.clear_reaction(&self.emoji).await
    }

    /// Fetches who used the reaction.
    ///
    /// Awaiting it gives all of them, [`stream`](ReactionUsers::stream) one after another. They are
    /// members if the guild and the member are in the cache, else users.
    ///
    /// ```no_run
    /// # async fn f(reaction: discord::Reaction) -> discord::Result<()> {
    /// let users = reaction.users().await?;
    /// println!("{} people reacted with {reaction}", users.len());
    /// # Ok(()) }
    /// ```
    pub fn users(&self) -> ReactionUsers {
        ReactionUsers::new(self.clone())
    }
}

impl From<Reaction> for EmojiInputType {
    fn from(reaction: Reaction) -> Self {
        reaction.emoji
    }
}
impl From<&Reaction> for EmojiInputType {
    fn from(reaction: &Reaction) -> Self {
        reaction.emoji.clone()
    }
}

impl PartialEq for Reaction {
    fn eq(&self, other: &Self) -> bool {
        self.emoji == other.emoji
    }
}
impl Eq for Reaction {}
impl Hash for Reaction {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.emoji.hash(state);
    }
}

impl fmt::Display for Reaction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.emoji.fmt(f)
    }
}
impl fmt::Debug for Reaction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<Reaction emoji={:?} me={} count={}>", self.emoji, self.me, self.count)
    }
}

builder! {
    /// The request made by [`Reaction::users`].
    pub struct ReactionUsers => stream MemberOrUser {
        [reaction: Reaction]
        /// How many users to fetch at most. All of them if not given.
        limit: [nullable] u32,
        /// Only users whose ID comes after this one.
        after: [id] u64,
        /// Only users with this type of reaction. Normal ones if not given.
        type_: [nullable] ReactionType,
    }
}

impl ReactionUsers {
    /// The users one after another, fetched 100 at a time.
    pub fn stream(self) -> AsyncIterator<MemberOrUser> {
        let (reaction, type_) = (Arc::new(self.reaction), self.type_.flatten());
        let limit = self.limit.flatten().unwrap_or(reaction.count);
        AsyncIterator::pages((limit, self.after), move |(limit, after)| {
            let reaction = reaction.clone();
            async move {
                if limit == 0 {
                    return Ok((Vec::new(), None));
                }
                let message = &reaction.message;
                let route = route!(GET "/channels/{channel_id}/messages/{message_id}/reactions/{emoji}",
                    channel_id = message.channel.id, message_id = message.id, emoji = reaction.emoji.as_reaction());
                let route = route.query("limit", limit.min(100)).opt_query("after", after);
                let route = route.opt_query("type", type_.map(ReactionType::value));
                let users: Vec<UserData> = message.state.http.request(route).await?;
                let next = users.last().map(|user| (limit.saturating_sub(users.len() as u32), Some(user.id)));
                Ok((message.members_or_users(users.into_iter().rev()), next))
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reactions_are_counted() {
        let mut message: MessageData = serde_json::from_str(
            r#"{"id":"1","channel_id":"2","author":{"id":"3","username":"a"},"reactions":[
                {"emoji":{"id":null,"name":"👍"},"count":2,"me":true,"me_burst":false,
                 "count_details":{"normal":1,"burst":1},"burst_colors":[]}]}"#,
        )
        .unwrap();
        let (thumb, custom) = (PartialEmoji::from("👍"), PartialEmoji::new("a").id(5));
        assert_eq!(message.reactions[0].count_details.burst, 1);

        assert_eq!(message.add_reaction(&thumb, false).count, 3);
        assert!(message.add_reaction(&custom, true).me);
        // The emoji was renamed in the meantime.
        let renamed = PartialEmoji::new("b").id(5);
        assert_eq!(message.add_reaction(&renamed, false).count, 2);
        let after = message.remove_reaction(&renamed, true).unwrap();
        assert_eq!((after.count, after.me), (1, false));
        assert_eq!(message.remove_reaction(&custom, false).unwrap().count, 0);
        assert!(message.remove_reaction(&custom, false).is_none());
        assert_eq!(message.clear_emoji(&thumb).unwrap().count, 3);
        assert!(message.reactions.is_empty() && message.clear_emoji(&thumb).is_none());
    }
}
