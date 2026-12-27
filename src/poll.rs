//! Polls.

use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

use crate::enums::PollLayoutType;
use crate::internal::{self, JsonMap};
use crate::member::MemberOrUser;
use crate::message::{Message, MessageData};
use crate::partial_emoji::PartialEmoji;
use crate::user::UserData;
use crate::utils::{AsyncIterator, DateTime, snowflake_time};
use crate::{Error, Result, embeds::EmbedField};

/// The text and emoji of a poll's question or of one of its answers.
///
/// Questions do not support emojis yet. A string or a `(text, emoji)` pair can be used instead.
#[derive(Clone, PartialEq)]
#[non_exhaustive]
pub struct PollMedia {
    /// The text. Questions can have up to 300 characters, answers up to 55.
    pub text: String,
    /// The emoji, if any.
    pub emoji: Option<PartialEmoji>,
}

impl PollMedia {
    /// Creates media with only text.
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), emoji: None }
    }

    /// Sets the emoji: an [`Emoji`](crate::Emoji), a [`PartialEmoji`] or a string with either a Unicode
    /// emoji or a custom one such as `<:name:id>`.
    #[must_use]
    pub fn emoji(mut self, emoji: impl Into<PartialEmoji>) -> Self {
        self.emoji = Some(emoji.into());
        self
    }

    /// The form that Discord's API uses.
    pub fn to_dict(&self) -> Value {
        let mut dict = JsonMap::new();
        dict.put("text", &self.text);
        dict.opt("emoji", &self.emoji.as_ref().map(PartialEmoji::to_dict));
        dict.into()
    }
}

macro_rules! text_media {
    ($($t:ty),*) => { $( impl From<$t> for PollMedia { fn from(text: $t) -> Self { Self::new(text) } } )* };
}
text_media!(&str, &String, String);

impl<T: Into<String>, E: Into<PartialEmoji>> From<(T, E)> for PollMedia {
    fn from((text, emoji): (T, E)) -> Self {
        Self::new(text).emoji(emoji)
    }
}

impl fmt::Debug for PollMedia {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<PollMedia text={:?} emoji={:?}>", self.text, self.emoji)
    }
}

impl<'de> Deserialize<'de> for PollMedia {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Payload {
            #[serde(default, deserialize_with = "internal::nullable")]
            text: String,
            emoji: Option<PartialEmoji>,
        }
        Payload::deserialize(d).map(|Payload { text, emoji }| Self { text, emoji })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct PollAnswerData {
    id: u32,
    media: PollMedia,
    vote_count: u32,
    self_voted: bool,
    victor: bool,
}

/// What a message stores about its poll.
#[derive(Clone, Debug)]
pub(crate) struct PollData {
    question: PollMedia,
    answers: Vec<PollAnswerData>,
    multiple: bool,
    layout_type: PollLayoutType,
    expiry: Option<DateTime>,
    finalized: bool,
    total_votes: Option<u32>,
    victor_answer_id: Option<u32>,
}

impl PollData {
    fn answer(&mut self, id: u32) -> Option<&mut PollAnswerData> {
        self.answers.iter_mut().find(|answer| answer.id == id)
    }

    /// Counts a vote from the gateway.
    pub(crate) fn handle_vote(&mut self, answer_id: u32, added: bool, self_voted: bool) {
        if let Some(answer) = self.answer(answer_id) {
            answer.vote_count =
                if added { answer.vote_count + 1 } else { answer.vote_count.saturating_sub(1) };
            answer.self_voted = self_voted;
        }
    }

    /// Reads the results that Discord announces in the embed of a separate message.
    pub(crate) fn update_from_result(&mut self, message: &MessageData) {
        let Some(embed) = message.embeds.first() else { return };
        let field = |name: &str| {
            let field: &EmbedField = embed.fields.iter().find(|field| field.name == name)?;
            field.value.parse::<u32>().ok()
        };
        self.total_votes = field("total_votes").or(self.total_votes);
        let Some(victor) = field("victor_answer_id") else { return };
        self.victor_answer_id = Some(victor);
        let votes = field("victor_answer_votes");
        if let Some(answer) = self.answer(victor) {
            answer.victor = true;
            answer.vote_count = votes.unwrap_or(answer.vote_count);
        }
    }
}

impl<'de> Deserialize<'de> for PollData {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Answer {
            answer_id: u32,
            poll_media: PollMedia,
        }
        #[derive(Deserialize)]
        struct Count {
            id: u32,
            count: u32,
            #[serde(default)]
            me_voted: bool,
        }
        #[derive(Deserialize)]
        struct Results {
            #[serde(default)]
            is_finalized: bool,
            #[serde(default = "Vec::new")]
            answer_counts: Vec<Count>,
        }
        #[derive(Deserialize)]
        struct Payload {
            question: PollMedia,
            #[serde(default = "Vec::new")]
            answers: Vec<Answer>,
            #[serde(default)]
            allow_multiselect: bool,
            layout_type: Option<PollLayoutType>,
            expiry: Option<DateTime>,
            results: Option<Results>,
        }
        let payload = Payload::deserialize(d)?;
        let answers = payload.answers.into_iter();
        let mut poll = Self {
            question: payload.question,
            answers: answers
                .map(|Answer { answer_id: id, poll_media: media }| PollAnswerData {
                    id,
                    media,
                    vote_count: 0,
                    self_voted: false,
                    victor: false,
                })
                .collect(),
            multiple: payload.allow_multiselect,
            layout_type: payload.layout_type.unwrap_or(PollLayoutType::Default),
            expiry: payload.expiry,
            finalized: false,
            total_votes: None,
            victor_answer_id: None,
        };
        if let Some(results) = payload.results {
            poll.finalized = results.is_finalized;
            for count in results.answer_counts {
                if let Some(answer) = poll.answer(count.id) {
                    (answer.vote_count, answer.self_voted) = (count.count, count.me_voted);
                }
            }
        }
        Ok(poll)
    }
}

/// A poll, either one to send or one from a message.
///
/// ```no_run
/// # use discord::prelude::*;
/// # use std::time::Duration;
/// # async fn f(channel: discord::TextChannel) -> discord::Result<()> {
/// let poll = discord::Poll::new("Tea or coffee?", Duration::from_secs(24 * 3600))
///     .add_answer("Tea").emoji("🍵")
///     .add_answer("Coffee").emoji("☕");
/// channel.send("").poll(poll).await?;
/// # Ok(()) }
/// ```
///
/// In messages it is a snapshot: get it again through [`Message::poll`] to see newer votes.
#[derive(Clone)]
#[non_exhaustive]
pub struct Poll {
    /// How long the poll runs. Discord only counts whole hours.
    pub duration: Duration,
    /// Whether people can choose several answers.
    pub multiple: bool,
    /// How the poll looks.
    pub layout_type: PollLayoutType,
    data: PollData,
    message: Option<Box<Message>>,
    changed_after_sending: bool,
}

impl Poll {
    /// Creates a poll. Add its answers with [`add_answer`](Self::add_answer).
    pub fn new(question: impl Into<PollMedia>, duration: Duration) -> Self {
        Self {
            duration,
            multiple: false,
            layout_type: PollLayoutType::Default,
            data: PollData {
                question: question.into(),
                answers: Vec::new(),
                multiple: false,
                layout_type: PollLayoutType::Default,
                expiry: None,
                finalized: false,
                total_votes: None,
                victor_answer_id: None,
            },
            message: None,
            changed_after_sending: false,
        }
    }

    pub(crate) fn from_data(data: PollData, message: &Message) -> Self {
        let created_at = snowflake_time(message.id);
        let hours = data.expiry.map_or(0.0, |expiry| (expiry - created_at).as_seconds_f64() / 3600.0);
        Self {
            // Discord sets the end from its own clock, so the difference is not exactly the duration.
            duration: Duration::from_secs(hours.round_ties_even().max(0.0) as u64 * 3600),
            multiple: data.multiple,
            layout_type: data.layout_type,
            data,
            message: Some(Box::new(message.clone())),
            changed_after_sending: false,
        }
    }

    /// Lets people choose several answers.
    #[must_use]
    pub fn multiple(mut self, multiple: bool) -> Self {
        self.multiple = multiple;
        self
    }

    /// Sets how the poll looks. There is only one layout so far.
    #[must_use]
    pub fn layout_type(mut self, layout_type: PollLayoutType) -> Self {
        self.layout_type = layout_type;
        self
    }

    /// Adds an answer, up to ten of them.
    ///
    /// Answers cannot be added to a poll that was already sent. Sending such a poll fails with a
    /// `ClientException`; use [`copy`](Self::copy) to start from an existing one.
    #[must_use]
    pub fn add_answer(mut self, text: impl Into<String>) -> Self {
        self.changed_after_sending |= self.message.is_some();
        self.data.answers.push(PollAnswerData {
            id: self.data.answers.len() as u32 + 1,
            media: PollMedia::new(text),
            vote_count: 0,
            self_voted: false,
            victor: false,
        });
        self
    }

    /// Sets the emoji of the answer that was added last.
    #[must_use]
    pub fn emoji(mut self, emoji: impl Into<PartialEmoji>) -> Self {
        if let Some(answer) = self.data.answers.last_mut() {
            answer.media.emoji = Some(emoji.into());
        }
        self
    }

    /// The question.
    pub fn question(&self) -> &str {
        &self.data.question.text
    }

    /// The answers, in order.
    pub fn answers(&self) -> Vec<PollAnswer> {
        self.data.answers.iter().map(|answer| self.make_answer(answer)).collect()
    }

    fn make_answer(&self, data: &PollAnswerData) -> PollAnswer {
        PollAnswer {
            media: data.media.clone(),
            id: data.id,
            self_voted: data.self_voted,
            vote_count: data.vote_count,
            victor: data.victor,
            poll: self.clone(),
        }
    }

    /// Finds an answer by its ID. The first one has ID 1.
    pub fn get_answer(&self, id: u32) -> Option<PollAnswer> {
        self.data.answers.iter().find(|answer| answer.id == id).map(|answer| self.make_answer(answer))
    }

    /// The ID of the answer that won, once the poll has ended. `None` if it was a draw.
    pub fn victor_answer_id(&self) -> Option<u32> {
        self.data.victor_answer_id
    }

    /// The answer that won, once the poll has ended. `None` if it was a draw.
    pub fn victor_answer(&self) -> Option<PollAnswer> {
        self.get_answer(self.victor_answer_id()?)
    }

    /// When the poll ends. `None` if it was not sent.
    pub fn expires_at(&self) -> Option<DateTime> {
        self.data.expiry
    }

    /// When the poll was sent, if it was.
    pub fn created_at(&self) -> Option<DateTime> {
        self.message().map(|message| snowflake_time(message.id))
    }

    /// The message with the poll, if it was sent.
    pub fn message(&self) -> Option<&Message> {
        self.message.as_deref()
    }

    /// The number of votes. Until the poll is finalised it can be slightly off, and while it runs it
    /// only counts the votes that the bot saw.
    pub fn total_votes(&self) -> u32 {
        self.data.total_votes.unwrap_or_else(|| self.data.answers.iter().map(|a| a.vote_count).sum())
    }

    /// Whether the votes have been counted for good.
    pub fn is_finalised(&self) -> bool {
        self.data.finalized
    }

    /// Whether the votes have been counted for good.
    pub fn is_finalized(&self) -> bool {
        self.is_finalised()
    }

    /// A new poll with the same question, duration and answers, ready to be sent.
    pub fn copy(&self) -> Self {
        self.data.answers.iter().fold(Self::new(self.question(), self.duration), |poll, answer| {
            let poll = poll.add_answer(&answer.media.text);
            match &answer.media.emoji {
                Some(emoji) => poll.emoji(emoji),
                None => poll,
            }
        })
    }

    /// Ends the poll now and updates it. The bot must have sent it.
    pub async fn end(&mut self) -> Result<()> {
        let message = self.message().ok_or_else(|| Error::client("This poll has no attached message."))?;
        let message = message.end_poll().await?;
        if let Some(poll) = message.poll() {
            self.data = PollData {
                total_votes: self.data.total_votes,
                victor_answer_id: self.data.victor_answer_id,
                ..poll.data
            };
        }
        self.message = Some(Box::new(message));
        Ok(())
    }

    /// The body to create the poll with.
    pub(crate) fn to_payload(&self) -> Result<Value> {
        if self.changed_after_sending {
            return Err(Error::client("Cannot append answers to a poll that is active"));
        }
        let answers = self.data.answers.iter().map(|answer| json!({ "poll_media": answer.media.to_dict() }));
        Ok(json!({
            "allow_multiselect": self.multiple,
            "question": self.data.question.to_dict(),
            "duration": self.duration.as_secs_f64() / 3600.0,
            "layout_type": self.layout_type.value(),
            "answers": answers.collect::<Vec<_>>(),
        }))
    }
}

impl fmt::Debug for Poll {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let answers = self.answers();
        write!(f, "<Poll duration={:?} question={:?} answers={answers:?}>", self.duration, self.question())
    }
}

/// An answer of a [`Poll`].
#[derive(Clone)]
#[non_exhaustive]
pub struct PollAnswer {
    /// The text and emoji of the answer.
    pub media: PollMedia,
    /// The ID of the answer. The first one has ID 1.
    pub id: u32,
    /// Whether the bot voted for this answer, which bots currently cannot do.
    pub self_voted: bool,
    vote_count: u32,
    victor: bool,
    poll: Poll,
}

impl PollAnswer {
    /// The text of the answer.
    pub fn text(&self) -> &str {
        &self.media.text
    }

    /// The emoji of the answer, if any.
    pub fn emoji(&self) -> Option<&PartialEmoji> {
        self.media.emoji.as_ref()
    }

    /// The approximate number of votes.
    pub fn vote_count(&self) -> u32 {
        self.vote_count
    }

    /// The poll the answer belongs to.
    pub fn poll(&self) -> &Poll {
        &self.poll
    }

    /// Whether the answer won. Always false until the poll has ended.
    pub fn victor(&self) -> bool {
        self.victor
    }

    /// Fetches the people who voted for the answer.
    ///
    /// Awaiting it gives all of them, [`stream`](PollAnswerVoters::stream) one after another. They are
    /// members if the guild and the member are in the cache, else users.
    ///
    /// ```no_run
    /// # async fn f(poll: discord::Poll) -> discord::Result<()> {
    /// for answer in poll.answers() {
    ///     for voter in answer.voters().limit(50).await? {
    ///         println!("{voter} voted for {answer}");
    ///     }
    /// }
    /// # Ok(()) }
    /// ```
    pub fn voters(&self) -> PollAnswerVoters {
        PollAnswerVoters::new(self.clone())
    }
}

impl fmt::Display for PollAnswer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.text())
    }
}

impl fmt::Debug for PollAnswer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<PollAnswer id={} media={:?}>", self.id, self.media)
    }
}

builder! {
    /// The request made by [`PollAnswer::voters`].
    pub struct PollAnswerVoters => stream MemberOrUser {
        [answer: PollAnswer]
        /// How many voters to fetch at most. All of them if not given.
        limit: [nullable] u32,
        /// Only voters whose ID comes after this one.
        after: [id] u64,
    }
}

impl PollAnswerVoters {
    /// The voters one after another, fetched 100 at a time.
    pub fn stream(self) -> AsyncIterator<MemberOrUser> {
        let limit = self.limit.flatten().unwrap_or(match self.answer.vote_count {
            0 => 100,
            count => count,
        });
        let answer = std::sync::Arc::new(self.answer);
        AsyncIterator::pages((limit, self.after), move |(limit, after)| {
            let answer = answer.clone();
            async move {
                let message = answer.poll.message().ok_or_else(|| {
                    Error::client("You cannot fetch users to a poll not sent with a message")
                })?;
                if limit == 0 {
                    return Ok((Vec::new(), None));
                }
                #[derive(Deserialize)]
                struct Voters {
                    users: Vec<UserData>,
                }
                let route = route!(GET "/channels/{channel_id}/polls/{message_id}/answers/{answer_id}",
                    channel_id = message.channel.id, message_id = message.id, answer_id = answer.id);
                let route = route.query("limit", limit.min(100)).opt_query("after", after);
                let Voters { users } = message.state.http.request(route).await?;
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
    fn payloads_match_discord_py() {
        let poll = Poll::new("Tea?", Duration::from_secs(5400))
            .multiple(true)
            .add_answer("Yes")
            .emoji("👍")
            .add_answer("No")
            .emoji("<:nope:1234567890123>");
        assert_eq!(
            poll.to_payload().unwrap(),
            json!({
                "allow_multiselect": true, "question": { "text": "Tea?" }, "duration": 1.5, "layout_type": 1,
                "answers": [
                    { "poll_media": { "text": "Yes", "emoji": { "id": null, "name": "👍" } } },
                    { "poll_media": { "text": "No", "emoji": { "id": "1234567890123", "name": "nope" } } },
                ],
            })
        );
        assert_eq!(poll.answers()[1].id, 2);
        let copy = poll.copy();
        assert_eq!((copy.multiple, copy.answers().len()), (false, 2));
        assert_eq!(copy.answers()[0].emoji(), poll.answers()[0].emoji());
        assert!(poll.expires_at().is_none() && poll.created_at().is_none() && poll.message().is_none());
    }

    #[test]
    fn votes_and_results_are_counted() {
        let mut data: PollData = serde_json::from_value(json!({
            "question": { "text": "Q" }, "layout_type": 1, "allow_multiselect": false, "expiry": null,
            "answers": [
                { "answer_id": 1, "poll_media": { "text": "a" } },
                { "answer_id": 2, "poll_media": { "text": "b", "emoji": { "id": null, "name": "🍵" } } },
            ],
            "results": { "is_finalized": false, "answer_counts": [{ "id": 2, "count": 3, "me_voted": true }] },
        }))
        .unwrap();
        data.handle_vote(1, true, false);
        data.handle_vote(2, false, false);
        data.handle_vote(9, true, false);
        let votes = |data: &PollData| data.answers.iter().map(|a| a.vote_count).collect::<Vec<_>>();
        assert_eq!(votes(&data), [1, 2]);
        data.handle_vote(1, false, false);
        data.handle_vote(1, false, false);
        assert_eq!(votes(&data), [0, 2]);

        let result: MessageData = serde_json::from_str(
            r#"{"id":"9","channel_id":"1","author":{"id":"2","username":"a"},"type":46,"embeds":[{"type":"poll_result","fields":[
                {"name":"poll_question_text","value":"Q"},{"name":"victor_answer_votes","value":"7"},
                {"name":"total_votes","value":"8"},{"name":"victor_answer_id","value":"2"}]}]}"#,
        )
        .unwrap();
        data.update_from_result(&result);
        assert_eq!((data.total_votes, data.victor_answer_id, votes(&data)), (Some(8), Some(2), vec![0, 7]));
        assert!(data.answers[1].victor);
    }
}
