//! Cooldowns and concurrency limits.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use super::{CommandError, Context};
use crate::abc::Snowflake;
use crate::errors::{Error, Result};
use crate::internal::Mutex;
use crate::utils::utcnow;

/// What a cooldown or a concurrency limit is counted per.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub enum BucketType {
    /// One bucket for everybody.
    Default,
    /// Per user.
    User,
    /// Per guild. In private messages, per user.
    Guild,
    /// Per channel.
    Channel,
    /// Per user and guild.
    Member,
    /// Per channel category.
    Category,
    /// Per top role of the author. In private messages, per channel.
    Role,
    /// Per value of a function of your own. discord.py takes any callable here.
    Custom(fn(&Context) -> u64),
}

type Key = (u64, u64);

impl BucketType {
    /// The value that decides which bucket an invocation counts towards.
    pub fn get_key(&self, ctx: &Context) -> (u64, u64) {
        let author = ctx.author.id;
        let guild = ctx.guild.as_ref().map(|guild| guild.id);
        let channel = ctx.channel.id();
        match self {
            Self::Default => (0, 0),
            Self::User => (author, 0),
            Self::Guild => (guild.unwrap_or(author), 0),
            Self::Channel => (channel, 0),
            Self::Member => (guild.unwrap_or(0), author),
            Self::Category => (ctx.category_id().unwrap_or(channel), 0),
            Self::Role => (ctx.author.as_member().map_or(channel, |member| member.top_role().id), 0),
            Self::Custom(key) => (key(ctx), 0),
        }
    }
}

impl PartialEq for BucketType {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Custom(a), Self::Custom(b)) => std::ptr::fn_addr_eq(*a, *b),
            _ => std::mem::discriminant(self) == std::mem::discriminant(other),
        }
    }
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
            Self::Custom(_) => "custom",
        })
    }
}

/// A number of uses allowed per time window.
#[derive(Clone, Copy, PartialEq)]
pub struct Cooldown {
    /// How many times something can be used per [`Self::per`] seconds.
    pub rate: u32,
    /// The length of the window in seconds.
    pub per: f64,
    window: f64,
    tokens: i64,
    pub(crate) last: f64,
}

/// The current time in seconds since the Unix epoch.
fn now() -> f64 {
    utcnow().timestamp_micros() as f64 / 1e6
}

impl Cooldown {
    /// A cooldown that allows `rate` uses every `per` seconds.
    pub const fn new(rate: u32, per: f64) -> Self {
        Self { rate, per, window: 0.0, tokens: rate as i64, last: 0.0 }
    }

    /// How many uses are left. `current` is a Unix timestamp; `None` means now.
    pub fn get_tokens(&self, current: impl Into<Option<f64>>) -> u32 {
        let current = current.into().unwrap_or_else(now);
        if current > self.window + self.per {
            return self.rate;
        }
        u32::try_from(self.tokens.max(0)).unwrap_or(u32::MAX)
    }

    /// How many seconds are left until the next use is allowed; `0.0` when it is allowed now.
    pub fn get_retry_after(&self, current: impl Into<Option<f64>>) -> f64 {
        let current = current.into().unwrap_or_else(now);
        if self.get_tokens(current) == 0 { self.per - (current - self.window) } else { 0.0 }
    }

    /// Counts `tokens` uses. Gives the number of seconds to wait if that was too many.
    pub fn update_rate_limit(&mut self, current: impl Into<Option<f64>>, tokens: u32) -> Option<f64> {
        let current = current.into().unwrap_or_else(now);
        self.last = current;
        self.tokens = self.get_tokens(current).into();
        if self.tokens == i64::from(self.rate) {
            self.window = current;
        }
        self.tokens -= i64::from(tokens);
        (self.tokens < 0).then_some(self.per - (current - self.window))
    }

    /// Makes all uses available again.
    pub fn reset(&mut self) {
        self.tokens = self.rate.into();
        self.last = 0.0;
    }

    /// An unused cooldown with the same rate and window.
    pub const fn copy(&self) -> Self {
        Self::new(self.rate, self.per)
    }
}

impl fmt::Debug for Cooldown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "<Cooldown rate: {} per: {} window: {} tokens: {}>",
            self.rate, self.per, self.window, self.tokens
        )
    }
}

type Factory = Arc<dyn Fn(&Context) -> Option<Cooldown> + Send + Sync>;

/// The cooldowns of one command, one for each bucket in use.
#[derive(Clone)]
pub struct CooldownMapping(Arc<Mapping>);

struct Mapping {
    factory: Factory,
    /// The cooldown every bucket starts as, unless it depends on the context.
    cooldown: Option<Cooldown>,
    type_: BucketType,
    buckets: Mutex<HashMap<Key, Cooldown>>,
}

impl CooldownMapping {
    /// `rate` uses per `per` seconds for each bucket.
    pub fn from_cooldown(rate: u32, per: f64, type_: BucketType) -> Self {
        let cooldown = Cooldown::new(rate, per);
        Self::build(Arc::new(move |_| Some(cooldown)), Some(cooldown), type_)
    }

    /// A cooldown that `factory` picks when a bucket is first used; `None` means no cooldown.
    /// This is `DynamicCooldownMapping` in discord.py.
    pub fn dynamic(
        factory: impl Fn(&Context) -> Option<Cooldown> + Send + Sync + 'static,
        type_: BucketType,
    ) -> Result<Self> {
        if type_ == BucketType::Default {
            return Err(Error::value("BucketType.default cannot be used in dynamic cooldowns"));
        }
        Ok(Self::build(Arc::new(factory), None, type_))
    }

    fn build(factory: Factory, cooldown: Option<Cooldown>, type_: BucketType) -> Self {
        Self(Arc::new(Mapping { factory, cooldown, type_, buckets: Mutex::default() }))
    }

    /// What the cooldown is counted per.
    pub fn type_(&self) -> BucketType {
        self.0.type_
    }

    /// The cooldown each bucket starts as. `None` if it depends on the context.
    pub fn cooldown(&self) -> Option<Cooldown> {
        self.0.cooldown
    }

    /// The same mapping without any use counted.
    pub fn copy(&self) -> Self {
        Self::build(self.0.factory.clone(), self.0.cooldown, self.0.type_)
    }

    /// The state of the bucket this invocation belongs to. `current` is a Unix timestamp; `None`
    /// means now.
    pub fn get_bucket(&self, ctx: &Context, current: impl Into<Option<f64>>) -> Option<Cooldown> {
        self.with_bucket(ctx, current.into(), |cooldown| *cooldown)
    }

    /// Counts `tokens` uses. Gives the number of seconds to wait if that was too many.
    pub fn update_rate_limit(
        &self,
        ctx: &Context,
        current: impl Into<Option<f64>>,
        tokens: u32,
    ) -> Option<f64> {
        let current = current.into();
        self.with_bucket(ctx, current, |cooldown| cooldown.update_rate_limit(current, tokens))?
    }

    pub(crate) fn reset(&self, ctx: &Context) {
        self.with_bucket(ctx, Some(ctx.timestamp()), Cooldown::reset);
    }

    /// Makes a fresh cooldown for an invocation. `None` means that it has no cooldown.
    pub fn create_bucket(&self, ctx: &Context) -> Option<Cooldown> {
        (self.0.factory)(ctx)
    }

    fn with_bucket<R>(
        &self,
        ctx: &Context,
        current: Option<f64>,
        f: impl FnOnce(&mut Cooldown) -> R,
    ) -> Option<R> {
        let key = self.0.type_.get_key(ctx);
        let current = current.unwrap_or_else(now);
        self.0.buckets.lock().retain(|_, bucket| current <= bucket.last + bucket.per);
        if let Some(bucket) = self.0.buckets.lock().get_mut(&key) {
            return Some(f(bucket));
        }
        // The factory is user code, so it runs without the lock.
        let fresh = self.create_bucket(ctx)?;
        Some(f(self.0.buckets.lock().entry(key).or_insert(fresh)))
    }
}

impl fmt::Debug for CooldownMapping {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CooldownMapping")
            .field("cooldown", &self.0.cooldown)
            .field("type_", &self.0.type_)
            .finish()
    }
}

type Slots = Arc<Mutex<HashMap<Key, Arc<Semaphore>>>>;

/// How many invocations of a command may run at the same time.
#[derive(Clone)]
pub struct MaxConcurrency {
    /// How many may run at once in each bucket.
    pub number: u32,
    /// What the limit is counted per.
    pub per: BucketType,
    /// Whether further invocations wait for their turn, instead of failing with
    /// [`CommandError::MaxConcurrencyReached`].
    pub wait: bool,
    slots: Slots,
}

impl MaxConcurrency {
    /// Allows `number` invocations at once for each bucket.
    pub fn new(number: u32, per: BucketType, wait: bool) -> Result<Self> {
        if number == 0 {
            return Err(Error::value("max_concurrency 'number' cannot be less than 1"));
        }
        Ok(Self { number, per, wait, slots: Slots::default() })
    }

    /// The same limit without anything running.
    pub fn copy(&self) -> Self {
        Self { slots: Slots::default(), ..self.clone() }
    }

    /// Identifies the bucket this invocation belongs to.
    pub fn get_key(&self, ctx: &Context) -> (u64, u64) {
        self.per.get_key(ctx)
    }

    /// Takes a slot. It is given back when the result is dropped, where discord.py needs a call to
    /// `release`.
    pub async fn acquire(&self, ctx: &Context) -> Result<ConcurrencySlot, CommandError> {
        let key = self.per.get_key(ctx);
        let semaphore = self
            .slots
            .lock()
            .entry(key)
            .or_insert_with(|| Arc::new(Semaphore::new(self.number as usize)))
            .clone();
        let permit =
            if self.wait { semaphore.acquire_owned().await.ok() } else { semaphore.try_acquire_owned().ok() };
        if permit.is_none() {
            return Err(CommandError::MaxConcurrencyReached { number: self.number, per: self.per });
        }
        Ok(ConcurrencySlot { permit, key, slots: self.slots.clone() })
    }
}

impl fmt::Debug for MaxConcurrency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<MaxConcurrency per={} number={} wait={}>", self.per, self.number, self.wait)
    }
}

/// A running invocation that counts towards a [`MaxConcurrency`] until it is dropped.
#[derive(Debug)]
pub struct ConcurrencySlot {
    permit: Option<OwnedSemaphorePermit>,
    key: Key,
    slots: Slots,
}

impl Drop for ConcurrencySlot {
    fn drop(&mut self) {
        let mut slots = self.slots.lock();
        self.permit = None;
        // Only the map itself still holds the semaphore: nothing runs or waits.
        if slots.get(&self.key).is_some_and(|semaphore| Arc::strong_count(semaphore) == 1) {
            slots.remove(&self.key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cooldown_counts_a_window() {
        let mut cooldown = Cooldown::new(2, 10.0);
        assert_eq!(cooldown.update_rate_limit(100.0, 1), None);
        assert_eq!(cooldown.get_tokens(101.0), 1);
        assert_eq!(cooldown.update_rate_limit(101.0, 1), None);
        assert_eq!(cooldown.get_retry_after(104.0), 6.0);
        assert_eq!(cooldown.update_rate_limit(104.0, 1), Some(6.0));
        assert_eq!(cooldown.get_tokens(110.5), 2);
        assert_eq!(cooldown.copy(), Cooldown::new(2, 10.0));
        cooldown.reset();
        assert_eq!(cooldown.get_retry_after(104.0), 0.0);
    }
}
