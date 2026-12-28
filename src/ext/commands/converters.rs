//! Converters for Discord's models and a few special ones.
//!
//! discord.py has a class for each of them, such as `MemberConverter`. Here the model itself implements
//! [`Converter`]: `Member::convert(&ctx, "alice").await?`.

use std::fmt;
use std::ops::Deref;

use super::context::Context;
use super::converter::{Converter, Given, ParameterType, native, native_option, run_converters};
use super::errors::{BadArgument, CheckFailure};
use crate::abc::{self, Messageable as _, Snowflake as _};
use crate::app_commands::{OptionValue, Transformer};
use crate::errors::{Error, Result};
use crate::message::{MentionKind, PartialMessage, channel_name, find_mentions};
use crate::utils::DateTime;
use crate::{
    CategoryChannel, Channel, Colour, Emoji, ForumChannel, Game, Guild, GuildChannel, GuildSticker, Invite,
    Member, Message, MessageableChannel, Object, PartialEmoji, Role, ScheduledEvent, SoundboardSound,
    StageChannel, TextChannel, Thread, User, VoiceChannel,
};

/// A number of 15 to 20 digits and nothing else.
fn parse_id(text: &str) -> Option<u64> {
    let digits = (15..=20).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit());
    digits.then(|| text.parse().ok()).flatten()
}

/// An ID, or a mention that is the whole argument and of an accepted kind.
fn id_or_mention(argument: &str, accepted: &[MentionKind]) -> Option<u64> {
    parse_id(argument).or_else(|| {
        let (range, kind, id) = find_mentions(argument).next()?;
        (range == (0..argument.len()) && accepted.contains(&kind)).then_some(id)
    })
}

/// What follows `https://discord.com/`, or one of its variants, in a link.
fn discord_link(argument: &str) -> Option<&str> {
    let rest = argument.strip_prefix("https://").or_else(|| argument.strip_prefix("http://"))?;
    let rest = ["ptb.", "canary.", "www."].iter().find_map(|sub| rest.strip_prefix(sub)).unwrap_or(rest);
    let rest = rest.strip_prefix("discord")?;
    rest.strip_prefix("app").unwrap_or(rest).strip_prefix(".com/")
}

/// The guild, channel and message of a link to a channel or a message.
fn channel_link(argument: &str) -> Option<(Option<u64>, u64, Option<u64>)> {
    let mut parts = discord_link(argument)?.strip_prefix("channels/")?.split('/');
    let guild = match parts.next()? {
        "@me" => None,
        id => Some(parse_id(id)?),
    };
    let channel = parse_id(parts.next()?)?;
    let message = match parts.next() {
        Some(id) => Some(parse_id(id)?),
        None => return Some((guild, channel, None)),
    };
    // One slash may follow.
    match (parts.next(), parts.next()) {
        (None | Some(""), None) => Some((guild, channel, message)),
        _ => None,
    }
}

fn channel_id(argument: &str) -> Option<u64> {
    id_or_mention(argument, &[MentionKind::Channel]).or_else(|| channel_link(argument).map(|(_, id, _)| id))
}

/// Looks in the guild of the message, or in all guilds when there is none.
fn in_guilds<T>(ctx: &Context, find: impl Fn(&Guild) -> Option<T>) -> Option<T> {
    match &ctx.guild {
        Some(guild) => find(guild),
        None => ctx.bot.guilds().iter().find_map(find),
    }
}

/// Splits `name#1234`. Users without a discriminator can be written as `name#0`.
fn name_and_discriminator(argument: &str) -> Option<(&str, u16)> {
    let (name, digits) = argument.rsplit_once('#')?;
    let valid = digits == "0" || (digits.len() == 4 && digits.bytes().all(|byte| byte.is_ascii_digit()));
    valid.then(|| digits.parse().ok().map(|number| (name, number))).flatten()
}

/// Takes an ID or any mention.
impl Converter for Object {
    async fn convert(_ctx: &Context, argument: &str) -> Result<Self> {
        id_or_mention(argument, &[MentionKind::User, MentionKind::Role, MentionKind::Channel])
            .map(Self::new)
            .ok_or_else(|| BadArgument::ObjectNotFound { argument: argument.to_owned() }.into())
    }
}

/// Takes an ID, a mention, `name#discriminator`, a username, a global name or a nickname.
///
/// Members that are not in the cache are requested from Discord.
/// Someone who came along with the message or the slash command, for when the cache does not know them.
fn mentioned(ctx: &Context, id: u64) -> Option<crate::MemberOrUser> {
    let namespace = ctx.interaction.as_ref().map(|interaction| interaction.namespace());
    let options =
        namespace.iter().flat_map(|namespace| namespace.iter()).filter_map(|(_, value)| match value {
            OptionValue::User(user) => Some(user),
            _ => None,
        });
    ctx.message.mentions().iter().chain(options).find(|user| user.id == id).cloned()
}

impl Converter for Member {
    native!();

    async fn convert(ctx: &Context, argument: &str) -> Result<Self> {
        let id = id_or_mention(argument, &[MentionKind::User]);
        let cached = match id {
            None => in_guilds(ctx, |guild| guild.get_member_named(argument)),
            Some(id) => in_guilds(ctx, |guild| guild.get_member(id))
                .or_else(|| mentioned(ctx, id)?.as_member().cloned()),
        };
        let member = match (cached, &ctx.guild, id) {
            (Some(member), ..) => Some(member),
            (None, None, _) => None,
            (None, Some(guild), Some(id)) => query_member_by_id(ctx, guild, id).await?,
            (None, Some(guild), None) => query_member_named(ctx, guild, argument).await?,
        };
        member.ok_or_else(|| BadArgument::MemberNotFound { argument: argument.to_owned() }.into())
    }
}

async fn query_member_named(ctx: &Context, guild: &Guild, argument: &str) -> Result<Option<Member>> {
    let split = name_and_discriminator(argument);
    let lookup = split.map_or(argument, |(name, _)| name);
    let cache = ctx.bot.state.options.read().member_cache_flags().joined;
    let members = guild.query_members().query(lookup).limit(100).cache(cache).await?;
    Ok(members.into_iter().find(|member| match split {
        Some((name, discriminator)) => member.name == name && member.discriminator.0 == discriminator,
        None => {
            member.name == argument
                || member.global_name.as_deref() == Some(argument)
                || member.nick.as_deref() == Some(argument)
        }
    }))
}

async fn query_member_by_id(ctx: &Context, guild: &Guild, id: u64) -> Result<Option<Member>> {
    let state = &ctx.bot.state;
    let cache = state.options.read().member_cache_flags().joined;
    if state.shards.for_guild(Some(guild.id)).is_some_and(|shard| shard.is_ws_ratelimited()) {
        let member = match guild.fetch_member(id).await {
            Ok(member) => member,
            Err(error) if error.http().is_some() => return Ok(None),
            Err(error) => return Err(error),
        };
        if cache {
            guild.store.write().members.insert(member.id, member.data.clone());
        }
        return Ok(Some(member));
    }
    let members = guild.query_members().limit(1).user_ids([id]).cache(cache).await?;
    Ok(members.into_iter().next())
}

/// Takes an ID, a mention, `name#discriminator`, a username or a global name.
///
/// Users that are not in the cache are only found by their ID.
impl Converter for User {
    native!();

    async fn convert(ctx: &Context, argument: &str) -> Result<Self> {
        let not_found = || BadArgument::UserNotFound { argument: argument.to_owned() }.into();
        if let Some(id) = id_or_mention(argument, &[MentionKind::User]) {
            if let Some(user) = ctx.bot.get_user(id).or_else(|| Some(mentioned(ctx, id)?.to_user())) {
                return Ok(user);
            }
            return ctx.bot.fetch_user(id).await.map_err(|error| match error.http() {
                Some(_) => not_found(),
                None => error,
            });
        }
        let users = ctx.bot.users();
        let named = name_and_discriminator(argument).and_then(|(name, discriminator)| {
            users.iter().find(|user| user.name == name && user.discriminator.0 == discriminator)
        });
        named
            .or_else(|| {
                users.iter().find(|u| u.name == argument || u.global_name.as_deref() == Some(argument))
            })
            .cloned()
            .ok_or_else(not_found)
    }
}

/// Finds the channel and the ID that `channel-message`, a message ID or a message link names.
fn find_message(ctx: &Context, argument: &str) -> Result<(Channel, u64)> {
    let here = ctx.guild.as_ref().map(|guild| guild.id);
    let short = || match argument.split_once('-') {
        Some((channel, message)) => Some((here, parse_id(channel)?, parse_id(message)?)),
        None => Some((here, ctx.channel.id(), parse_id(argument)?)),
    };
    let link =
        || channel_link(argument).and_then(|(guild, channel, message)| Some((guild, channel, message?)));
    let (guild_id, channel_id, message_id) = short()
        .or_else(link)
        .ok_or_else(|| BadArgument::MessageNotFound { argument: argument.to_owned() })?;
    let channel = match guild_id {
        Some(id) => ctx.bot.get_guild(id).and_then(|guild| guild.get_channel_or_thread(channel_id)),
        None => ctx.bot.get_channel(channel_id),
    };
    channel
        .filter(|channel| MessageableChannel::try_from(channel.clone()).is_ok())
        .map(|channel| (channel, message_id))
        .ok_or_else(|| BadArgument::ChannelNotFound { argument: channel_id.to_string() }.into())
}

/// Takes `channel ID-message ID`, a message ID from the current channel, or a link. Makes no request.
impl Converter for PartialMessage {
    async fn convert(ctx: &Context, argument: &str) -> Result<Self> {
        let (channel, id) = find_message(ctx, argument)?;
        Self::new(channel, id)
    }
}

/// Takes `channel ID-message ID`, a message ID from the current channel, or a link.
impl Converter for Message {
    async fn convert(ctx: &Context, argument: &str) -> Result<Self> {
        let (channel, id) = find_message(ctx, argument)?;
        if let Some(message) = ctx.bot.state.get_message(id) {
            return Ok(message);
        }
        let not_found = || BadArgument::ChannelNotFound { argument: argument.to_owned() };
        let messageable = MessageableChannel::try_from(channel.clone()).map_err(|_| not_found())?;
        messageable.fetch_message(id).await.map_err(|error| match error {
            Error::NotFound(_) => BadArgument::MessageNotFound { argument: argument.to_owned() }.into(),
            Error::Forbidden(_) => BadArgument::ChannelNotReadable { argument: channel }.into(),
            error => error,
        })
    }
}

fn find_channel<C: abc::GuildChannel>(ctx: &Context, argument: &str) -> Result<C> {
    let found = match channel_id(argument) {
        Some(id) => in_guilds(ctx, |guild| guild.get_channel(id)).and_then(C::from_guild_channel),
        None => in_guilds(ctx, |guild| {
            let named = guild.channels().into_iter().filter(|channel| channel.name == argument);
            named.filter_map(C::from_guild_channel).next()
        }),
    };
    found.ok_or_else(|| BadArgument::ChannelNotFound { argument: argument.to_owned() }.into())
}

macro_rules! channels {
    ($($name:ty),*) => { $(
        /// Takes an ID, a mention, a link or a name.
        impl Converter for $name {
            native!();

            async fn convert(ctx: &Context, argument: &str) -> Result<Self> {
                find_channel(ctx, argument)
            }
        }
    )* };
}
channels!(GuildChannel, TextChannel, VoiceChannel, StageChannel, CategoryChannel, ForumChannel);

/// Takes an ID, a mention, a link or a name. Only finds threads of the current guild.
impl Converter for Thread {
    native!();

    async fn convert(ctx: &Context, argument: &str) -> Result<Self> {
        let found = ctx.guild.as_ref().and_then(|guild| match channel_id(argument) {
            Some(id) => guild.get_thread(id),
            None => guild.threads().into_iter().find(|thread| thread.name == argument),
        });
        found.ok_or_else(|| BadArgument::ThreadNotFound { argument: argument.to_owned() }.into())
    }
}

/// Takes `0x<hex>`, `#<hex>`, `0x#<hex>`, `rgb(<number>, <number>, <number>)` or the name of a
/// constructor of [`Colour`], such as `dark blue`.
impl Converter for Colour {
    async fn convert(_ctx: &Context, argument: &str) -> Result<Self> {
        Self::from_str(argument)
            .ok()
            .or_else(|| Self::from_name(&argument.to_lowercase().replace(' ', "_")))
            .ok_or_else(|| BadArgument::BadColourArgument { argument: argument.to_owned() }.into())
    }
}

/// Takes an ID, a mention or a name.
impl Converter for Role {
    native!();

    async fn convert(ctx: &Context, argument: &str) -> Result<Self> {
        let guild = ctx.guild.as_ref().ok_or(CheckFailure::NoPrivateMessage)?;
        let found = match id_or_mention(argument, &[MentionKind::Role]) {
            Some(id) => guild.get_role(id),
            None => guild.roles().into_iter().find(|role| role.name == argument),
        };
        found.ok_or_else(|| BadArgument::RoleNotFound { argument: argument.to_owned() }.into())
    }
}

/// Makes a game with the argument as its name.
impl Converter for Game {
    async fn convert(_ctx: &Context, argument: &str) -> Result<Self> {
        Ok(Self::new(argument))
    }
}

/// Takes an invite code or link and requests the invite.
impl Converter for Invite {
    async fn convert(ctx: &Context, argument: &str) -> Result<Self> {
        let invite = ctx.bot.fetch_invite(argument).await;
        invite.map_err(|_| BadArgument::BadInviteArgument { argument: argument.to_owned() }.into())
    }
}

/// Takes an ID or a name of a guild the bot is in.
impl Converter for Guild {
    async fn convert(ctx: &Context, argument: &str) -> Result<Self> {
        let by_id = parse_id(argument).and_then(|id| ctx.bot.get_guild(id));
        by_id
            .or_else(|| ctx.bot.guilds().into_iter().find(|guild| guild.name == argument))
            .ok_or_else(|| BadArgument::GuildNotFound { argument: argument.to_owned() }.into())
    }
}

/// The parts of `<a:name:id>`.
fn custom_emoji(argument: &str) -> Option<(bool, &str, u64)> {
    let inner = argument.strip_prefix('<')?.strip_suffix('>')?;
    let (animated, rest) = match inner.strip_prefix('a') {
        Some(rest) => (true, rest),
        None => (false, inner),
    };
    let (name, id) = rest.strip_prefix(':')?.split_once(':')?;
    let valid =
        (1..=32).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    valid.then(|| parse_id(id).map(|id| (animated, name, id))).flatten()
}

/// Takes an ID, the emoji itself or a name. Only finds emojis of guilds the bot is in.
impl Converter for Emoji {
    async fn convert(ctx: &Context, argument: &str) -> Result<Self> {
        let id = parse_id(argument).or_else(|| custom_emoji(argument).map(|(_, _, id)| id));
        let named = |emojis: Vec<Self>| emojis.into_iter().find(|emoji| emoji.name == argument);
        let found = match id {
            Some(id) => ctx.bot.get_emoji(id),
            None => {
                ctx.guild.as_ref().and_then(|guild| named(guild.emojis())).or_else(|| named(ctx.bot.emojis()))
            }
        };
        found.ok_or_else(|| BadArgument::EmojiNotFound { argument: argument.to_owned() }.into())
    }
}

/// Takes a custom emoji, also one from a guild the bot is not in.
impl Converter for PartialEmoji {
    async fn convert(ctx: &Context, argument: &str) -> Result<Self> {
        match custom_emoji(argument) {
            Some(_) => Ok(Self::from_str(argument).with_state(&ctx.bot)),
            None => Err(BadArgument::PartialEmojiConversionFailure { argument: argument.to_owned() }.into()),
        }
    }
}

/// Takes an ID or a name.
impl Converter for GuildSticker {
    async fn convert(ctx: &Context, argument: &str) -> Result<Self> {
        let named = |stickers: Vec<Self>| stickers.into_iter().find(|sticker| sticker.name == argument);
        let found = match parse_id(argument) {
            Some(id) => ctx.bot.get_sticker(id),
            None => ctx
                .guild
                .as_ref()
                .and_then(|guild| named(guild.stickers()))
                .or_else(|| named(ctx.bot.stickers())),
        };
        found.ok_or_else(|| BadArgument::GuildStickerNotFound { argument: argument.to_owned() }.into())
    }
}

/// The guild and event of a link to a scheduled event.
fn event_link(argument: &str) -> Option<(u64, u64)> {
    let argument = argument.to_lowercase();
    let (guild, event) = discord_link(&argument)?.strip_prefix("events/")?.split_once('/')?;
    Some((parse_id(guild)?, parse_id(event)?))
}

/// Takes an ID, a link or a name.
impl Converter for ScheduledEvent {
    async fn convert(ctx: &Context, argument: &str) -> Result<Self> {
        let found = if let Some(id) = parse_id(argument) {
            in_guilds(ctx, |guild| guild.get_scheduled_event(id))
        } else if let Some((guild, id)) = event_link(argument) {
            ctx.bot.get_guild(guild).and_then(|guild| guild.get_scheduled_event(id))
        } else {
            in_guilds(ctx, |guild| guild.scheduled_events().into_iter().find(|event| event.name == argument))
        };
        found.ok_or_else(|| BadArgument::ScheduledEventNotFound { argument: argument.to_owned() }.into())
    }
}

/// Takes an ID or a name.
impl Converter for SoundboardSound {
    async fn convert(ctx: &Context, argument: &str) -> Result<Self> {
        let id = parse_id(argument);
        let found = in_guilds(ctx, |guild| match id {
            Some(id) => guild.get_soundboard_sound(id),
            None => guild.soundboard_sounds().into_iter().find(|sound| sound.name == argument),
        });
        found.ok_or_else(|| BadArgument::SoundboardSoundNotFound { argument: argument.to_owned() }.into())
    }
}

/// The time in a Discord timestamp such as `<t:1700000000:R>`. Users get one from `@time`.
///
/// ```
/// use discord::prelude::*;
///
/// #[bot::command]
/// async fn remind(ctx: Context, when: commands::Timestamp) {
///     ctx.send(format!("I will remind you at {}.", *when)).await?;
/// }
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(pub DateTime);

impl Deref for Timestamp {
    type Target = DateTime;
    fn deref(&self) -> &DateTime {
        &self.0
    }
}

pub(crate) fn parse_timestamp(argument: &str) -> Option<DateTime> {
    let inner = &argument.strip_prefix("<t:")?;
    let (seconds, style) = match inner[..inner.find('>')?].split_once(':') {
        Some((seconds, style)) => (seconds, style),
        None => (&inner[..inner.find('>')?], "f"),
    };
    let digits = seconds.strip_prefix('-').unwrap_or(seconds);
    let valid = digits.bytes().all(|byte| byte.is_ascii_digit())
        && matches!(style, "t" | "T" | "d" | "D" | "f" | "F" | "s" | "S" | "R");
    valid.then(|| DateTime::from_timestamp(seconds.parse().ok()?, 0)).flatten()
}

impl Converter for Timestamp {
    native!();

    async fn convert(_ctx: &Context, argument: &str) -> Result<Self> {
        parse_timestamp(argument)
            .map(Self)
            .ok_or_else(|| BadArgument::BadTimestampArgument { argument: argument.to_owned() }.into())
    }
}

/// Text in which mentions are replaced by names, so that repeating it pings nobody.
///
/// The settings of discord.py's `clean_content` are const parameters, in the order
/// `fix_channel_mentions`, `use_nicknames`, `escape_markdown`, `remove_markdown`. The defaults are the
/// same: only `use_nicknames` is on.
///
/// ```
/// use discord::prelude::*;
///
/// #[bot::command]
/// async fn echo(ctx: Context, #[rest] text: commands::clean_content) {
///     ctx.send(text).await?;
/// }
///
/// /// Also shows channels by name.
/// #[bot::command]
/// async fn say(ctx: Context, #[rest] text: commands::clean_content<true>) {
///     ctx.send(text).await?;
/// }
/// ```
#[allow(non_camel_case_types)] // discord.py's name
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct clean_content<
    const FIX_CHANNEL_MENTIONS: bool = false,
    const USE_NICKNAMES: bool = true,
    const ESCAPE_MARKDOWN: bool = false,
    const REMOVE_MARKDOWN: bool = false,
>(pub String);

impl<const F: bool, const U: bool, const E: bool, const R: bool> Deref for clean_content<F, U, E, R> {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}

impl<const F: bool, const U: bool, const E: bool, const R: bool> fmt::Display for clean_content<F, U, E, R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl<const F: bool, const U: bool, const E: bool, const R: bool> Converter for clean_content<F, U, E, R> {
    async fn convert(ctx: &Context, argument: &str) -> Result<Self> {
        let guild = ctx.guild.as_ref();
        let mentions = ctx.message.mentions();
        let shown =
            |member: &Member| if U { member.display_name().to_owned() } else { member.name.to_string() };
        let user = |id: u64| {
            let mentioned = mentions.iter().find(|user| user.id == id);
            match guild {
                Some(guild) => match mentioned {
                    Some(user) => Some(user.as_member().map_or_else(|| user.name.to_string(), shown)),
                    None => guild.get_member(id).as_ref().map(shown),
                },
                None => mentioned
                    .map(|user| user.to_user())
                    .or_else(|| ctx.bot.get_user(id))
                    .map(|user| if U { user.display_name().to_owned() } else { user.name.to_string() }),
            }
        };
        let mut out = String::with_capacity(argument.len());
        let mut end = 0;
        for (range, kind, id) in find_mentions(argument) {
            let (sigil, name, deleted) = match kind {
                MentionKind::User => ('@', user(id), "deleted-user"),
                MentionKind::Role => {
                    ('@', guild.and_then(|g| g.get_role(id)).map(|role| role.name.clone()), "deleted-role")
                }
                MentionKind::Channel if F && guild.is_some() => {
                    let channel = guild.and_then(|guild| guild.get_channel_or_thread(id));
                    ('#', channel.as_ref().and_then(channel_name), "deleted-channel")
                }
                MentionKind::Channel => continue,
            };
            out.push_str(&argument[end..range.start]);
            end = range.end;
            out.push(sigil);
            out.push_str(name.as_deref().unwrap_or(deleted));
        }
        out.push_str(&argument[end..]);
        if E {
            out = crate::utils::escape_markdown(&out).to_string();
        } else if R {
            out = crate::utils::remove_markdown(&out).to_string();
        }
        Ok(Self(crate::utils::escape_mentions(&out)))
    }

    fn type_info() -> ParameterType {
        ParameterType::new("clean_content")
    }
}

/// Types that can be limited with [`Range`].
pub trait RangeValue: Converter + Transformer<Output = Self> + fmt::Display {
    #[doc(hidden)]
    fn is_within(&self, min: i64, max: i64) -> bool;
    #[doc(hidden)]
    const IS_TEXT: bool = false;
}

macro_rules! range_integers {
    ($($t:ty),*) => { $(
        impl RangeValue for $t {
            fn is_within(&self, min: i64, max: i64) -> bool {
                (i128::from(min)..=i128::from(max)).contains(&i128::from(*self))
            }
        }
    )* };
}
range_integers!(i8, i16, i32, i64, u8, u16, u32, u64);

macro_rules! range_floats {
    ($($t:ty),*) => { $(
        impl RangeValue for $t {
            fn is_within(&self, min: i64, max: i64) -> bool {
                (min == i64::MIN || *self >= min as $t) && (max == i64::MAX || *self <= max as $t) && !self.is_nan()
            }
        }
    )* };
}
range_floats!(f32, f64);

/// The limits apply to the number of characters.
impl RangeValue for String {
    const IS_TEXT: bool = true;
    fn is_within(&self, min: i64, max: i64) -> bool {
        self.chars().count().is_within(min, max)
    }
}

impl RangeValue for usize {
    fn is_within(&self, min: i64, max: i64) -> bool {
        (*self as u64).is_within(min, max)
    }
}

/// A number between two limits, or a text whose length is. Both limits are allowed values.
///
/// Leave a side open with `i64::MIN` or `i64::MAX`, which is also the default for the upper limit.
/// The limits must be whole numbers, also for `f64`, since Rust has no fractional const parameters.
///
/// ```
/// use discord::prelude::*;
///
/// #[bot::command]
/// async fn roll(ctx: Context, sides: commands::Range<u32, 2, 100>) {
///     ctx.send(format!("Rolling a die with {} sides", *sides)).await?;
/// }
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Range<T, const MIN: i64, const MAX: i64 = { i64::MAX }>(pub T);

impl<T, const MIN: i64, const MAX: i64> Range<T, MIN, MAX> {
    /// The lower limit.
    pub const MIN: Option<i64> = if MIN == i64::MIN { None } else { Some(MIN) };
    /// The upper limit.
    pub const MAX: Option<i64> = if MAX == i64::MAX { None } else { Some(MAX) };
}

impl<T, const MIN: i64, const MAX: i64> Deref for Range<T, MIN, MAX> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: RangeValue, const MIN: i64, const MAX: i64> Converter for Range<T, MIN, MAX> {
    async fn convert(ctx: &Context, argument: &str) -> Result<Self> {
        const { assert!(MIN <= MAX, "the minimum of a `Range` cannot be larger than the maximum") }
        let value: T = run_converters(ctx, argument).await?;
        if value.is_within(MIN, MAX) {
            return Ok(Self(value));
        }
        Err(BadArgument::RangeError {
            value: value.to_string(),
            minimum: Self::MIN.map(|min| min.to_string()),
            maximum: Self::MAX.map(|max| max.to_string()),
            is_text: T::IS_TEXT,
        }
        .into())
    }

    fn type_info() -> ParameterType {
        T::type_info().native::<Self>()
    }

    async fn from_option(ctx: &Context, given: Given) -> Result<Self> {
        native_option(ctx, given).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_and_ids() {
        let link = "https://discord.com/channels/123456789012345678/223456789012345678";
        let (guild, channel) = (Some(123_456_789_012_345_678), 223_456_789_012_345_678);
        assert_eq!(channel_link(link), Some((guild, channel, None)));
        let message = format!("{link}/323456789012345678/");
        assert_eq!(channel_link(&message), Some((guild, channel, Some(323_456_789_012_345_678))));
        assert_eq!(channel_link(&format!("{message}/")), None);
        let dm = "http://canary.discordapp.com/channels/@me/223456789012345678";
        assert_eq!(channel_link(dm), Some((None, channel, None)));
        assert_eq!(channel_link("https://example.com/channels/@me/223456789012345678"), None);
        assert_eq!(parse_id("12345"), None);
        assert_eq!(parse_id("99999999999999999999"), None, "does not fit in 64 bits");
        assert_eq!(id_or_mention("<@!123456789012345678> hi", &[MentionKind::User]), None);
        assert_eq!(id_or_mention("<@&123456789012345678>", &[MentionKind::User]), None);
        let event = "HTTPS://ptb.discord.com/events/123456789012345678/223456789012345678";
        assert_eq!(event_link(event), Some((123_456_789_012_345_678, channel)));
    }

    #[test]
    fn emojis_timestamps_and_names() {
        assert_eq!(
            custom_emoji("<a:wave:123456789012345678>"),
            Some((true, "wave", 123_456_789_012_345_678))
        );
        assert_eq!(custom_emoji("<:wa ve:123456789012345678>"), None);
        assert_eq!(parse_timestamp("<t:1700000000:R>").map(|t| t.timestamp()), Some(1_700_000_000));
        assert_eq!(parse_timestamp("<t:-5>").map(|t| t.timestamp()), Some(-5));
        for bad in ["<t:5:x>", "<t:>", "<t:5:R", "t:5", "<t:99999999999999999999>"] {
            assert_eq!(parse_timestamp(bad), None, "{bad}");
        }
        assert_eq!(name_and_discriminator("a#b#0001"), Some(("a#b", 1)));
        assert_eq!(name_and_discriminator("a#12"), None);
        assert_eq!(name_and_discriminator("a#0"), Some(("a", 0)));
    }

    #[test]
    fn ranges() {
        assert!(5_u64.is_within(1, 5) && !6_i8.is_within(1, 5) && !u64::MAX.is_within(0, i64::MAX));
        assert!(0.5_f64.is_within(0, 1) && !f64::NAN.is_within(i64::MIN, i64::MAX));
        assert!("héé".to_owned().is_within(3, 3));
        assert_eq!((Range::<i64, 1>::MIN, Range::<i64, 1>::MAX), (Some(1), None));
    }
}
