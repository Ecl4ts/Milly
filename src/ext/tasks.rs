//! Background tasks that run again and again, like `discord.ext.tasks`.
//!
//! ```
//! use discord::prelude::*;
//!
//! #[tasks::loop_(seconds = 5.0)]
//! async fn heartbeat(bot: Bot) {
//!     println!("still alive, in {} guilds", bot.guilds().len());
//! }
//!
//! #[bot::event]
//! async fn on_ready(bot: Bot) {
//!     // `on_ready` can run more than once.
//!     if !heartbeat.is_running() {
//!         heartbeat.start(bot);
//!     }
//! }
//! ```
//!
//! In a cog, a loop is a method that returns the [`Loop`], so it needs parentheses:
//!
//! ```
//! use discord::prelude::*;
//!
//! struct Counter;
//!
//! #[commands::cog]
//! impl Counter {
//!     async fn cog_load(&self) {
//!         self.printer().start();
//!     }
//!
//!     async fn cog_unload(&self) {
//!         self.printer().cancel();
//!     }
//!
//!     #[tasks::loop_(minutes = 1.0)]
//!     async fn printer(&self) {
//!         println!("iteration {}", self.printer().current_loop());
//!     }
//!
//!     #[tasks::before_loop(printer)]
//!     async fn before_printer(&self) {
//!         println!("waiting...");
//!     }
//! }
//! ```

use std::any::{Any, TypeId, type_name};
use std::collections::HashMap;
use std::error::Error as StdError;
use std::fmt;
use std::sync::{Arc, LazyLock, Weak};
use std::time::Duration;

use chrono::{MappedLocalTime, NaiveDateTime, NaiveTime, Offset, TimeDelta, TimeZone, Utc};
use tokio::sync::{Notify, watch};

pub use discordpy_rs_macros::{
    tasks_after_loop as after_loop, tasks_before_loop as before_loop, tasks_error as error,
    tasks_loop as loop_,
};

use crate::backoff::ExponentialBackoff;
use crate::errors::{ConnectionClosed, Error, Result};
use crate::events::guarded;
use crate::internal::{BoxFuture, Mutex, RwLock};
use crate::registry::{self, FnItem, IntoHandlerResult};
use crate::utils::{self, DateTime};

/// A time zone, as far as loops need one.
trait Zone: Send + Sync {
    /// The date and time on a clock in this zone.
    fn local(&self, now: DateTime) -> NaiveDateTime;
    /// The moment at which a clock in this zone shows `local`.
    fn resolve(&self, local: NaiveDateTime) -> Option<DateTime>;
}

impl<Tz: TimeZone + Send + Sync> Zone for Tz {
    fn local(&self, now: DateTime) -> NaiveDateTime {
        now.with_timezone(self).naive_local()
    }

    fn resolve(&self, local: NaiveDateTime) -> Option<DateTime> {
        let resolved = match self.from_local_datetime(&local) {
            MappedLocalTime::Single(time) => time,
            // The clock was set back, and showed this time twice: take the second one.
            MappedLocalTime::Ambiguous(_, second) => second,
            // The clock was set forward and skipped this time: move it by as much as the clock was.
            MappedLocalTime::None => {
                let day = TimeDelta::days(1);
                let offset =
                    |time| self.offset_from_local_datetime(&time).latest().map(|offset| offset.fix());
                let before = offset(local.checked_sub_signed(day)?)?.local_minus_utc();
                let after = offset(local.checked_add_signed(day)?)?.local_minus_utc();
                let moved = local.checked_add_signed(TimeDelta::seconds(i64::from(after - before)))?;
                self.from_local_datetime(&moved).latest()?
            }
        };
        Some(resolved.with_timezone(&Utc))
    }
}

/// A time of the day at which a loop runs, like `datetime.time`. It is in UTC unless it is given a time zone.
///
/// ```
/// use discord::prelude::*;
/// use discord::tasks::Time;
///
/// #[tasks::loop_(time = [Time::new(8, 30, 0), Time::new(20, 30, 0)])]
/// async fn twice_a_day() {
///     println!("It is half past eight, UTC");
/// }
/// ```
#[derive(Clone)]
pub struct Time {
    time: NaiveTime,
    zone: Arc<dyn Zone>,
}

impl Time {
    /// A time in UTC.
    ///
    /// # Panics
    ///
    /// If there is no such time, such as 24:00:00. [`Time::from`] takes a checked `chrono::NaiveTime`.
    pub fn new(hour: u32, minute: u32, second: u32) -> Self {
        match NaiveTime::from_hms_opt(hour, minute, second) {
            Some(time) => time.into(),
            None => panic!("ValueError: {hour}:{minute}:{second} is not a time of the day"),
        }
    }

    /// The same time in another time zone, like the `tzinfo` of `datetime.time`. It can be anything that
    /// implements `chrono::TimeZone`: `chrono::FixedOffset`, `chrono::Local`, or a zone of the crate `chrono-tz`.
    ///
    /// A time that is skipped when daylight saving time starts is moved forward by the size of the gap, and
    /// of a time that occurs twice when it ends, the second one counts.
    pub fn tz(mut self, zone: impl TimeZone + Send + Sync + 'static) -> Self {
        self.zone = Arc::new(zone);
        self
    }

    /// The time on the clock.
    pub fn time(&self) -> NaiveTime {
        self.time
    }

    /// The first moment after `now`, or at `now`, at which it is this time.
    fn next(&self, now: DateTime) -> Option<DateTime> {
        let local = self.zone.local(now);
        let days = u64::from(self.time < local.time());
        let date = local.date().checked_add_days(chrono::Days::new(days))?;
        self.zone.resolve(date.and_time(self.time))
    }
}

impl fmt::Debug for Time {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Time({})", self.time)
    }
}

impl From<NaiveTime> for Time {
    fn from(time: NaiveTime) -> Self {
        Self { time, zone: Arc::new(Utc) }
    }
}

/// One or more times of the day. Made from a [`Time`], or an array or `Vec` of them.
#[derive(Clone, Debug)]
pub struct Times(Vec<Time>);

impl<T: Into<Time>> From<T> for Times {
    fn from(time: T) -> Self {
        Self(vec![time.into()])
    }
}
impl<T: Into<Time>> From<Vec<T>> for Times {
    fn from(times: Vec<T>) -> Self {
        Self(times.into_iter().map(Into::into).collect())
    }
}
impl<T: Into<Time>, const N: usize> From<[T; N]> for Times {
    fn from(times: [T; N]) -> Self {
        Self(times.into_iter().map(Into::into).collect())
    }
}

#[derive(Clone)]
enum Interval {
    Relative { seconds: f64, minutes: f64, hours: f64 },
    Explicit(Vec<Time>),
}

impl Interval {
    fn new(
        seconds: Option<f64>,
        minutes: Option<f64>,
        hours: Option<f64>,
        time: Option<Times>,
    ) -> Result<Self> {
        let [seconds, minutes, hours] = [seconds, minutes, hours].map(Option::unwrap_or_default);
        let Some(Times(mut times)) = time else {
            let total = seconds + minutes * 60.0 + hours * 3600.0;
            if total.is_nan() || total < 0.0 {
                return Err(Error::value("Total number of seconds cannot be less than zero."));
            }
            return Ok(Self::Relative { seconds, minutes, hours });
        };
        if [seconds, minutes, hours].iter().any(|value| *value != 0.0) {
            return Err(Error::type_("Cannot mix explicit time with relative time"));
        }
        if times.is_empty() {
            return Err(Error::value("time parameter must not be an empty sequence."));
        }
        times.sort_by_key(|time| time.time);
        Ok(Self::Explicit(times))
    }

    fn is_explicit(&self) -> bool {
        matches!(self, Self::Explicit(_))
    }

    /// When to run next. `last` is when the current iteration was meant to start.
    fn next(&self, last: DateTime, now: DateTime) -> DateTime {
        let next = match self {
            Self::Relative { seconds, minutes, hours } => {
                let total = seconds + minutes * 60.0 + hours * 3600.0;
                Duration::try_from_secs_f64(total)
                    .ok()
                    .and_then(|total| TimeDelta::from_std(total).ok())
                    .and_then(|total| last.checked_add_signed(total))
            }
            Self::Explicit(times) => times.iter().filter_map(|time| time.next(now)).min(),
        };
        next.unwrap_or(DateTime::MAX_UTC)
    }
}

/// A run of a loop that was started, like the `asyncio.Task` that `Loop.start` returns.
#[derive(Clone)]
pub struct Task(Arc<TaskInner>);

struct TaskInner {
    name: String,
    cancel: watch::Sender<bool>,
    done: watch::Sender<bool>,
}

impl Task {
    /// The name of the task: `discord-ext-tasks: heartbeat`, unless the loop was given another one.
    pub fn get_name(&self) -> &str {
        &self.0.name
    }

    /// Cancels the task at the point where it is waiting for something. Does nothing if it is over.
    pub fn cancel(&self) {
        self.0.cancel.send_replace(true);
    }

    /// Whether the task is over, for whatever reason.
    pub fn done(&self) -> bool {
        *self.0.done.borrow()
    }

    /// Waits until the task is over.
    pub async fn wait(&self) {
        // The sender is in `self`, so it cannot be gone.
        let _ = self.0.done.subscribe().wait_for(|done| *done).await;
    }

    async fn cancelled(&self) {
        let _ = self.0.cancel.subscribe().wait_for(|cancel| *cancel).await;
    }

    fn is_cancelled(&self) -> bool {
        *self.0.cancel.borrow()
    }
}

impl fmt::Debug for Task {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Task").field("name", &self.0.name).field("done", &self.done()).finish()
    }
}

struct LoopState {
    interval: Interval,
    current_loop: u64,
    task: Option<Task>,
    last_iteration: Option<DateTime>,
    next_iteration: Option<DateTime>,
    is_being_cancelled: bool,
    has_failed: bool,
    stop_next_iteration: bool,
}

type IsInstance = fn(&Error) -> bool;
type CogKey = (TypeId, usize, &'static str);

/// The part of a loop that does not depend on its arguments.
struct Core {
    /// The name of the function, for the log.
    coro: String,
    name: String,
    count: Option<u32>,
    reconnect: bool,
    state: Mutex<LoopState>,
    /// The interval was changed while the loop may be sleeping.
    changed: Notify,
    exceptions: RwLock<Vec<(TypeId, IsInstance)>>,
    cog: Mutex<Option<CogKey>>,
}

impl Drop for Core {
    fn drop(&mut self) {
        if let Some(key) = self.cog.lock().take() {
            let mut loops = COG_LOOPS.write();
            // A new cog can have the same address by now.
            if loops.get(&key).is_some_and(|(core, _)| core.strong_count() == 0) {
                loops.remove(&key);
            }
        }
    }
}

fn is_instance<E: StdError + 'static>(error: &Error) -> bool {
    error.downcast_ref::<E>().is_some()
        || (matches!(error, Error::TimeoutError)
            && TypeId::of::<E>() == TypeId::of::<tokio::time::error::Elapsed>())
}

fn exception<E: StdError + 'static>() -> (TypeId, IsInstance) {
    (TypeId::of::<E>(), is_instance::<E>)
}

/// Writes the methods that do not depend on the arguments twice: for [`Loop`], and for functions.
macro_rules! loop_methods {
    ($($(#[$doc:meta])* fn $name:ident $([$($generics:tt)*])? (&self) $(-> $ret:ty)?;)*) => {
        impl<A: LoopArgs> Loop<A> {
            $( $(#[$doc])* pub fn $name $(<$($generics)*>)? (&self) $(-> $ret)? {
                loop_methods!(@call self.0.core, $name $([$($generics)*])?)
            } )*
        }

        /// The methods of a function with `#[tasks::loop_]`, which are those of its [`Loop`]. In the prelude.
        ///
        /// There is one loop per function in the whole program.
        ///
        /// # Panics
        ///
        /// All methods panic if the function is not a loop, or if an argument of the attribute has an invalid
        /// value, such as a negative number of seconds.
        pub trait LoopExt<M>: FnItem<M> + Sized {
            $( $(#[$doc])* fn $name $(<$($generics)*>)? (&self) $(-> $ret)? {
                loop_methods!(@call loop_of::<Self>().core(), $name $([$($generics)*])?)
            } )*
        }
    };
    (@call $core:expr, $name:ident [$generic:ident : $($bounds:tt)*]) => { $core.$name::<$generic>() };
    (@call $core:expr, $name:ident) => { $core.$name() };
}

loop_methods! {
    /// The number of seconds between iterations, or `None` if the loop runs at fixed times.
    fn seconds(&self) -> Option<f64>;
    /// The number of minutes between iterations, or `None` if the loop runs at fixed times.
    fn minutes(&self) -> Option<f64>;
    /// The number of hours between iterations, or `None` if the loop runs at fixed times.
    fn hours(&self) -> Option<f64>;
    /// The times of the day at which the loop runs, or `None` if it has an interval instead.
    fn time(&self) -> Option<Vec<Time>>;
    /// How many times the loop runs, if there is a limit.
    fn count(&self) -> Option<u32>;
    /// Whether the loop tries again after an error that is expected when the connection is bad.
    fn reconnect(&self) -> bool;
    /// The number of iterations that have finished, which is 0 during the first one.
    fn current_loop(&self) -> u64;
    /// When the next iteration will start.
    fn next_iteration(&self) -> Option<DateTime>;
    /// Lets the loop finish its current iteration, and then stops it. [`cancel`](Self::cancel) does not wait.
    ///
    /// If the iteration fails with an error that is handled by trying again, it still does so until it
    /// succeeds. Use [`clear_exception_types`](Self::clear_exception_types) first to avoid that.
    ///
    /// When called in the function for `before_loop`, the loop stops before its first iteration.
    fn stop(&self);
    /// Cancels the loop, wherever its function is waiting for something.
    fn cancel(&self);
    /// Makes the loop try again after errors of type `E`, instead of stopping.
    ///
    /// By default that is done for the errors of a bad connection: `std::io::Error`, `reqwest::Error`,
    /// `ConnectionClosed`, `GatewayNotFound`, timeouts, and errors of the WebSocket library.
    fn add_exception_type[E: StdError + Send + Sync + 'static](&self);
    /// Makes the loop stop after errors of type `E`, instead of trying again. Returns whether it did not
    /// do so already.
    ///
    /// For timeouts, `E` is `tokio::time::error::Elapsed`.
    fn remove_exception_type[E: StdError + Send + Sync + 'static](&self) -> bool;
    /// Makes the loop stop after any error.
    fn clear_exception_types(&self);
    /// The task of the loop, if it was ever started.
    fn get_task(&self) -> Option<Task>;
    /// Whether the loop is being cancelled. In the function for `after_loop`, this tells whether the loop was
    /// cancelled or ended by itself.
    fn is_being_cancelled(&self) -> bool;
    /// Whether the loop was stopped by an error.
    fn failed(&self) -> bool;
    /// Whether the loop is running.
    fn is_running(&self) -> bool;
    /// Changes how often the loop runs: `change_interval().minutes(5.0).await?`.
    ///
    /// If the loop is between two iterations, the time until the next one changes as well.
    fn change_interval(&self) -> ChangeInterval;
}

impl<M, F: FnItem<M>> LoopExt<M> for F {}

/// Changes how often a loop runs. Made by [`Loop::change_interval`].
#[must_use = "the interval does not change until this is awaited"]
pub struct ChangeInterval {
    core: CoreRef,
    seconds: Option<f64>,
    minutes: Option<f64>,
    hours: Option<f64>,
    time: Option<Times>,
}

type CoreRef = Arc<Core>;

macro_rules! interval_setters {
    () => {
        /// The number of seconds between two iterations, on top of `minutes` and `hours`.
        pub fn seconds(mut self, seconds: impl Into<f64>) -> Self {
            self.seconds = Some(seconds.into());
            self
        }
        /// The number of minutes between two iterations, on top of `seconds` and `hours`.
        pub fn minutes(mut self, minutes: impl Into<f64>) -> Self {
            self.minutes = Some(minutes.into());
            self
        }
        /// The number of hours between two iterations, on top of `seconds` and `minutes`.
        pub fn hours(mut self, hours: impl Into<f64>) -> Self {
            self.hours = Some(hours.into());
            self
        }
        /// The times of the day at which to run: a [`Time`] or a list of them. Cannot be used together with
        /// the others.
        pub fn time(mut self, time: impl Into<Times>) -> Self {
            self.time = Some(time.into());
            self
        }
    };
}

impl ChangeInterval {
    interval_setters!();
}

impl IntoFuture for ChangeInterval {
    type Output = Result<()>;
    type IntoFuture = std::future::Ready<Result<()>>;

    fn into_future(self) -> Self::IntoFuture {
        let interval = Interval::new(self.seconds, self.minutes, self.hours, self.time);
        std::future::ready(interval.map(|interval| self.core.set_interval(interval)))
    }
}

impl Core {
    fn relative(&self, pick: fn([f64; 3]) -> f64) -> Option<f64> {
        match self.state.lock().interval {
            Interval::Relative { seconds, minutes, hours } => Some(pick([seconds, minutes, hours])),
            Interval::Explicit(_) => None,
        }
    }

    fn seconds(&self) -> Option<f64> {
        self.relative(|[seconds, _, _]| seconds)
    }

    fn minutes(&self) -> Option<f64> {
        self.relative(|[_, minutes, _]| minutes)
    }

    fn hours(&self) -> Option<f64> {
        self.relative(|[_, _, hours]| hours)
    }

    fn time(&self) -> Option<Vec<Time>> {
        match &self.state.lock().interval {
            Interval::Explicit(times) => Some(times.clone()),
            Interval::Relative { .. } => None,
        }
    }

    fn count(&self) -> Option<u32> {
        self.count
    }

    fn reconnect(&self) -> bool {
        self.reconnect
    }

    fn current_loop(&self) -> u64 {
        self.state.lock().current_loop
    }

    fn next_iteration(&self) -> Option<DateTime> {
        let state = self.state.lock();
        if state.stop_next_iteration || state.task.as_ref().is_none_or(Task::done) {
            return None;
        }
        state.next_iteration
    }

    fn stop(&self) {
        let mut state = self.state.lock();
        if state.is_running() {
            state.stop_next_iteration = true;
        }
    }

    fn cancel(&self) {
        let state = self.state.lock();
        if let Some(task) = state.task.as_ref().filter(|_| state.can_be_cancelled()) {
            task.cancel();
        }
    }

    fn add_exception_type<E: StdError + Send + Sync + 'static>(&self) {
        self.exceptions.write().push(exception::<E>());
    }

    fn remove_exception_type<E: StdError + Send + Sync + 'static>(&self) -> bool {
        let mut exceptions = self.exceptions.write();
        let before = exceptions.len();
        exceptions.retain(|(id, _)| *id != TypeId::of::<E>());
        exceptions.len() < before
    }

    fn clear_exception_types(&self) {
        self.exceptions.write().clear();
    }

    fn get_task(&self) -> Option<Task> {
        self.state.lock().task.clone()
    }

    fn is_being_cancelled(&self) -> bool {
        self.state.lock().is_being_cancelled
    }

    fn failed(&self) -> bool {
        self.state.lock().has_failed
    }

    fn is_running(&self) -> bool {
        self.state.lock().is_running()
    }

    fn change_interval(self: &Arc<Self>) -> ChangeInterval {
        ChangeInterval { core: Arc::clone(self), seconds: None, minutes: None, hours: None, time: None }
    }

    fn set_interval(&self, interval: Interval) {
        let mut state = self.state.lock();
        state.interval = interval;
        if state.is_running()
            && let Some(last) = state.last_iteration
        {
            state.next_iteration = Some(state.interval.next(last, utils::utcnow()));
            self.changed.notify_waiters();
        }
    }

    /// Sleeps until the next iteration, also if its time changes meanwhile.
    async fn sleep(&self) {
        loop {
            let mut changed = std::pin::pin!(self.changed.notified());
            changed.as_mut().enable();
            let Some(next) = self.state.lock().next_iteration else { return };
            tokio::select! {
                () = utils::sleep_until(next) => return,
                () = changed => {}
            }
        }
    }

    /// Moves on to the next iteration.
    async fn advance(&self) {
        loop {
            let (woke, next) = {
                let mut state = self.state.lock();
                let now = utils::utcnow();
                let last = state.next_iteration.unwrap_or(now);
                let next = state.interval.next(last, now);
                // The wall clock can be a little behind when the timer fires, and running now would mean
                // running twice.
                if !(state.interval.is_explicit() && next <= last) {
                    state.last_iteration = Some(last);
                    state.next_iteration = Some(next);
                    return;
                }
                (now, next)
            };
            log::warn!(
                "Clock drift detected for task {}. Woke up at {woke} but needed to sleep until {next}. \
                 Sleeping until {next} again to correct clock",
                self.coro,
            );
            self.sleep().await;
        }
    }
}

impl LoopState {
    fn is_running(&self) -> bool {
        self.task.as_ref().is_some_and(|task| !task.done())
    }

    fn can_be_cancelled(&self) -> bool {
        !self.is_being_cancelled && self.is_running()
    }
}

/// The arguments of a loop, which are kept between iterations.
#[doc(hidden)]
pub trait LoopArgs: Clone + Send + Sync + 'static {}
impl<A: Clone + Send + Sync + 'static> LoopArgs for A {}

/// The first few of the arguments of a loop.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "this function does not take the first arguments of the loop",
    note = "`before_loop`, `after_loop` and `error` can take the same arguments as the loop, in the same \
            order, or only the first ones, or none"
)]
pub trait StartsWith<P> {
    fn first(&self) -> P;
}

/// An async function that a loop can call. `Fut` only keeps the implementations apart.
#[doc(hidden)]
pub trait LoopFn<P, Fut>: Send + Sync + 'static {
    fn call(&self, args: P) -> BoxFuture<'static, Result<()>>;
}

/// Like [`LoopFn`], for a function whose last argument is the error.
#[doc(hidden)]
pub trait LoopErrorFn<P, Fut>: Send + Sync + 'static {
    fn call(&self, args: P, error: Error) -> BoxFuture<'static, Result<()>>;
}

type Hook<A> = Arc<dyn Fn(&A) -> BoxFuture<'static, Result<()>> + Send + Sync>;
type ErrorHook<A> = Arc<dyn Fn(&A, Error) -> BoxFuture<'static, Result<()>> + Send + Sync>;

struct Inner<A> {
    core: Arc<Core>,
    body: Hook<A>,
    before_loop: RwLock<Option<Hook<A>>>,
    after_loop: RwLock<Option<Hook<A>>>,
    error: RwLock<Option<ErrorHook<A>>>,
    /// The arguments to start with again once the loop is over.
    restart: Mutex<Option<A>>,
}

/// A function that runs again and again in the background.
///
/// It is made by `#[tasks::loop_]`, or by [`loop_`](fn@loop_) from any function. `A` is a tuple of the
/// arguments. Cheap to clone; all clones are the same loop.
pub struct Loop<A = ()>(Arc<Inner<A>>);

impl<A> Clone for Loop<A> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<A> fmt::Debug for Loop<A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let core = &self.0.core;
        f.debug_struct("Loop").field("name", &core.name).field("running", &core.is_running()).finish()
    }
}

impl<A: LoopArgs> Loop<A> {
    fn new(options: LoopOptions, coro: &str, body: Hook<A>) -> Result<Self> {
        if options.count == Some(0) {
            return Err(Error::value("count must be greater than 0 or None."));
        }
        let core = Core {
            coro: coro.to_owned(),
            name: options.name.unwrap_or_else(|| format!("discord-ext-tasks: {coro}")),
            count: options.count,
            reconnect: options.reconnect,
            state: Mutex::new(LoopState {
                interval: Interval::new(options.seconds, options.minutes, options.hours, options.time)?,
                current_loop: 0,
                task: None,
                last_iteration: None,
                next_iteration: None,
                is_being_cancelled: false,
                has_failed: false,
                stop_next_iteration: false,
            }),
            changed: Notify::new(),
            exceptions: RwLock::new(vec![
                exception::<std::io::Error>(),
                exception::<reqwest::Error>(),
                #[cfg(feature = "gateway")]
                exception::<tokio_tungstenite::tungstenite::Error>(),
                exception::<ConnectionClosed>(),
                exception::<tokio::time::error::Elapsed>(),
                (TypeId::of::<Error>(), |error| matches!(error, Error::GatewayNotFound)),
            ]),
            cog: Mutex::default(),
        };
        Ok(Self(Arc::new(Inner {
            core: Arc::new(core),
            body,
            before_loop: RwLock::default(),
            after_loop: RwLock::default(),
            error: RwLock::default(),
            restart: Mutex::default(),
        })))
    }

    /// Runs `hook` before the loop starts, for example to wait until the bot is ready. It can take the first
    /// arguments of the loop.
    pub fn before_loop<P, Fut>(&self, hook: impl LoopFn<P, Fut>)
    where
        A: StartsWith<P>,
    {
        *self.0.before_loop.write() = Some(Arc::new(move |args| hook.call(args.first())));
    }

    /// Runs `hook` after the loop has finished, was cancelled or has failed. It can take the first arguments
    /// of the loop. [`is_being_cancelled`](Self::is_being_cancelled) tells why the loop ended.
    pub fn after_loop<P, Fut>(&self, hook: impl LoopFn<P, Fut>)
    where
        A: StartsWith<P>,
    {
        *self.0.after_loop.write() = Some(Arc::new(move |args| hook.call(args.first())));
    }

    /// Calls `handler` with an error that stops the loop, instead of logging it. It can take the first
    /// arguments of the loop before the error.
    pub fn error<P, Fut>(&self, handler: impl LoopErrorFn<P, Fut>)
    where
        A: StartsWith<P>,
    {
        *self.0.error.write() = Some(Arc::new(move |args, error| handler.call(args.first(), error)));
    }

    fn try_start(&self, args: A) -> Result<Task> {
        let core = &self.0.core;
        let mut state = core.state.lock();
        if state.is_running() {
            return Err(Error::msg("RuntimeError: Task is already launched and is not completed."));
        }
        let task = Task(Arc::new(TaskInner {
            name: core.name.clone(),
            cancel: watch::Sender::new(false),
            done: watch::Sender::new(false),
        }));
        tokio::spawn(self.clone().run(args, task.clone()));
        state.has_failed = false;
        state.task = Some(task.clone());
        Ok(task)
    }

    #[track_caller]
    fn start_with(&self, args: A) -> Task {
        self.try_start(args).unwrap_or_else(|error| panic!("{error}"))
    }

    fn restart_with(&self, args: A) {
        // Set before cancelling, since the task looks at it as soon as it is over.
        let state = self.0.core.state.lock();
        if let Some(task) = state.task.as_ref().filter(|_| state.can_be_cancelled()) {
            *self.0.restart.lock() = Some(args);
            task.cancel();
        }
    }

    async fn run(self, args: A, task: Task) {
        self.run_all(&args, &task).await;
        let restart = {
            let mut state = self.0.core.state.lock();
            state.is_being_cancelled = false;
            state.current_loop = 0;
            state.stop_next_iteration = false;
            task.0.done.send_replace(true);
            self.0.restart.lock().take()
        };
        if let Some(args) = restart
            && let Err(error) = self.try_start(args)
        {
            log::error!("Could not restart the background task '{}': {error}", self.0.core.coro);
        }
    }

    async fn run_all(&self, args: &A, task: &Task) {
        let core = &self.0.core;
        let before = self.0.before_loop.read().clone();
        if let Some(before) = before {
            tokio::select! {
                biased;
                () = task.cancelled() => return,
                result = guarded(async { before(args).await }) => if let Err(error) = result {
                    log::error!("The `before_loop` of the background task '{}' failed: {error:?}", core.coro);
                    return;
                }
            }
        }
        {
            let mut state = core.state.lock();
            let now = utils::utcnow();
            state.next_iteration = Some(match state.interval.is_explicit() {
                true => state.interval.next(now, now),
                false => now,
            });
            if !state.interval.is_explicit() && task.is_cancelled() {
                return;
            }
        }

        let work = async {
            if let Err(error) = self.iterate(args).await {
                core.state.lock().has_failed = true;
                self.handle(args, error).await;
            }
        };
        let cancelled = tokio::select! {
            biased;
            () = task.cancelled() => true,
            () = work => false,
        };
        core.state.lock().is_being_cancelled = cancelled;

        let after = self.0.after_loop.read().clone();
        let Some(after) = after else { return };
        let after = async {
            if let Err(error) = guarded(async { after(args).await }).await {
                log::error!("The `after_loop` of the background task '{}' failed: {error:?}", core.coro);
            }
        };
        if cancelled {
            after.await;
        } else {
            tokio::select! {
                () = task.cancelled() => {}
                () = after => {}
            }
        }
    }

    async fn handle(&self, args: &A, error: Error) {
        let core = &self.0.core;
        let handler = self.0.error.read().clone();
        let Some(handler) = handler else {
            log::error!("Unhandled exception in internal background task '{}'.\n{error:?}", core.coro);
            return;
        };
        if let Err(error) = guarded(async { handler(args, error).await }).await {
            log::error!("The error handler of the background task '{}' failed: {error:?}", core.coro);
        }
    }

    async fn iterate(&self, args: &A) -> Result<()> {
        let core = &self.0.core;
        let is_explicit = || core.state.lock().interval.is_explicit();
        let mut backoff = ExponentialBackoff::new(1.0);
        let mut last_iteration_failed = false;
        if core.state.lock().stop_next_iteration {
            return Ok(());
        }
        loop {
            if is_explicit() {
                core.sleep().await;
            }
            if !last_iteration_failed {
                core.advance().await;
            }
            if let Err(error) = guarded(async { (self.0.body)(args).await }).await {
                let is_expected = core.exceptions.read().iter().any(|(_, matches)| matches(&error));
                if !is_expected || !core.reconnect {
                    return Err(error);
                }
                last_iteration_failed = true;
                let retry_after = backoff.delay();
                log::error!(
                    "Handling exception in internal background task {}. Retrying in {:.2}s\n{error:?}",
                    core.coro,
                    retry_after.as_secs_f64(),
                );
                tokio::time::sleep(retry_after).await;
                continue;
            }
            last_iteration_failed = false;
            if core.state.lock().stop_next_iteration {
                return Ok(());
            }
            if !is_explicit() {
                core.sleep().await;
            }
            let mut state = core.state.lock();
            state.current_loop += 1;
            if core.count.is_some_and(|count| state.current_loop == u64::from(count)) {
                return Ok(());
            }
        }
    }
}

/// Options for a loop. Made by [`loop_`](fn@loop_).
#[must_use = "nothing happens until this is given a function with `coro`"]
#[derive(Clone)]
pub struct LoopOptions {
    seconds: Option<f64>,
    minutes: Option<f64>,
    hours: Option<f64>,
    time: Option<Times>,
    count: Option<u32>,
    reconnect: bool,
    name: Option<String>,
}

/// Makes a loop from any function, which is what `#[tasks::loop_]` does. `tasks.loop(seconds=5.0)(function)`
/// is `tasks::loop_().seconds(5.0).coro(function)?`.
pub fn loop_() -> LoopOptions {
    LoopOptions {
        seconds: None,
        minutes: None,
        hours: None,
        time: None,
        count: None,
        reconnect: true,
        name: None,
    }
}

impl LoopOptions {
    interval_setters!();

    /// How many times to run. Without this, the loop never ends by itself.
    pub fn count(mut self, count: u32) -> Self {
        self.count = Some(count);
        self
    }

    /// Whether to try again after an error that is expected when the connection is bad. On by default.
    pub fn reconnect(mut self, reconnect: bool) -> Self {
        self.reconnect = reconnect;
        self
    }

    /// The name of the task, `discord-ext-tasks: function` by default.
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Makes the loop that runs `function`, which can be a closure.
    ///
    /// Fails if the interval is negative, `count` is 0, `time` is empty, or if `time` is mixed with the others.
    pub fn coro<P: LoopArgs, Fut, F: LoopFn<P, Fut>>(self, function: F) -> Result<Loop<P>> {
        self.__build(type_name::<F>().rsplit("::").next().unwrap_or_default(), function)
    }

    #[doc(hidden)]
    pub fn __build<P: LoopArgs, Fut>(self, name: &str, function: impl LoopFn<P, Fut>) -> Result<Loop<P>> {
        Loop::new(self, name, Arc::new(move |args: &P| function.call(args.clone())))
    }
}

/// A loop, whatever its arguments.
#[doc(hidden)]
#[derive(Clone)]
pub struct AnyLoop {
    core: Arc<Core>,
    /// The `Inner` of the loop.
    object: Arc<dyn Any + Send + Sync>,
}

impl AnyLoop {
    fn core(&self) -> &Arc<Core> {
        &self.core
    }

    /// Panics if the arguments are different, which the generated code rules out.
    fn typed<A: LoopArgs>(&self) -> Loop<A> {
        match Arc::clone(&self.object).downcast() {
            Ok(inner) => Loop(inner),
            Err(_) => panic!("the loop {} does not take {}", self.core.coro, type_name::<A>()),
        }
    }
}

#[doc(hidden)]
pub fn __erase<A: LoopArgs>(task: Loop<A>) -> AnyLoop {
    AnyLoop { core: Arc::clone(&task.0.core), object: task.0 }
}

/// The loops of functions. There is one per function in the whole program.
static LOOPS: LazyLock<RwLock<HashMap<TypeId, AnyLoop>>> = LazyLock::new(RwLock::default);

#[track_caller]
fn loop_of<F: 'static>() -> AnyLoop {
    let id = TypeId::of::<F>();
    if let Some(found) = LOOPS.read().get(&id) {
        return found.clone();
    }
    // Built without the lock, since the arguments of the attribute are code of the user.
    match registry::loop_for(id) {
        Some(Ok(built)) => LOOPS.write().entry(id).or_insert(built).clone(),
        Some(Err(error)) => panic!("the loop {} is not valid: {error}", type_name::<F>()),
        None => panic!("{} is not a loop; put `#[tasks::loop_]` on it", type_name::<F>()),
    }
}

type WeakLoop = (Weak<Core>, Weak<dyn Any + Send + Sync>);

/// The loops of cogs. The cog cannot hold them, since it is the user's own struct.
static COG_LOOPS: LazyLock<RwLock<HashMap<CogKey, WeakLoop>>> = LazyLock::new(RwLock::default);

fn cog_key<C: 'static>(cog: &C, name: &'static str) -> CogKey {
    (TypeId::of::<C>(), std::ptr::from_ref(cog).addr(), name)
}

/// Makes the loop available to [`__cog_loop`] for as long as what this returns is kept, or the loop runs.
#[doc(hidden)]
pub fn __add_to_cog<C: 'static, A: LoopArgs>(task: &Loop<A>, cog: &Arc<C>, name: &'static str) -> AnyLoop {
    let task = __erase(task.clone());
    let key = cog_key(&**cog, name);
    *task.core.cog.lock() = Some(key);
    COG_LOOPS.write().insert(key, (Arc::downgrade(&task.core), Arc::downgrade(&task.object)));
    task
}

#[doc(hidden)]
#[track_caller]
pub fn __cog_loop<C: 'static, A: LoopArgs>(cog: &C, name: &'static str) -> Loop<A> {
    let found = COG_LOOPS
        .read()
        .get(&cog_key(cog, name))
        .and_then(|(core, object)| Some(AnyLoop { core: core.upgrade()?, object: object.upgrade()? }));
    match found {
        Some(found) => found.typed(),
        None => panic!(
            "the loop {name} only exists once the cog {} was added to a bot; start it in `cog_load`",
            type_name::<C>()
        ),
    }
}

#[doc(hidden)]
pub fn __before_loop<F, A, Fut, H, P, HookFut>(_: F, hook: H, task: &AnyLoop)
where
    F: LoopFn<A, Fut>,
    A: LoopArgs + StartsWith<P>,
    H: LoopFn<P, HookFut>,
{
    task.typed::<A>().before_loop(hook);
}

#[doc(hidden)]
pub fn __after_loop<F, A, Fut, H, P, HookFut>(_: F, hook: H, task: &AnyLoop)
where
    F: LoopFn<A, Fut>,
    A: LoopArgs + StartsWith<P>,
    H: LoopFn<P, HookFut>,
{
    task.typed::<A>().after_loop(hook);
}

#[doc(hidden)]
pub fn __error<F, A, Fut, H, P, HookFut>(_: F, handler: H, task: &AnyLoop)
where
    F: LoopFn<A, Fut>,
    A: LoopArgs + StartsWith<P>,
    H: LoopErrorFn<P, HookFut>,
{
    task.typed::<A>().error(handler);
}

macro_rules! prefixes {
    ([$($all:ident)*] [$($first:ident)*] $next:ident $($rest:ident)*) => {
        prefixes!([$($all)*] [$($first)*]);
        prefixes!([$($all)*] [$($first)* $next] $($rest)*);
    };
    ([$($all:ident)*] [$($first:ident)*]) => {
        #[allow(non_snake_case, unused_variables, clippy::unused_unit)]
        impl<$($all: Clone),*> StartsWith<($($first,)*)> for ($($all,)*) {
            fn first(&self) -> ($($first,)*) {
                let ($($all,)*) = self;
                ($($first.clone(),)*)
            }
        }
    };
}

macro_rules! arity {
    ($start:ident: $($arg:ident $ty:ident),*) => {
        prefixes!([$($ty)*] [] $($ty)*);

        impl<Func, Fut, $($ty),*> LoopFn<($($ty,)*), Fut> for Func
        where
            Func: Fn($($ty),*) -> Fut + Send + Sync + 'static,
            Fut: Future + Send + 'static,
            Fut::Output: IntoHandlerResult,
        {
            fn call(&self, ($($arg,)*): ($($ty,)*)) -> BoxFuture<'static, Result<()>> {
                let future = self($($arg),*);
                Box::pin(async move { future.await.into_handler_result() })
            }
        }

        impl<Func, Fut, $($ty),*> LoopErrorFn<($($ty,)*), Fut> for Func
        where
            Func: Fn($($ty,)* Error) -> Fut + Send + Sync + 'static,
            Fut: Future + Send + 'static,
            Fut::Output: IntoHandlerResult,
        {
            fn call(&self, ($($arg,)*): ($($ty,)*), error: Error) -> BoxFuture<'static, Result<()>> {
                let future = self($($arg,)* error);
                Box::pin(async move { future.await.into_handler_result() })
            }
        }

        #[allow(clippy::too_many_arguments)]
        impl<$($ty: Clone + Send + Sync + 'static),*> Loop<($($ty,)*)> {
            /// Starts the loop with these arguments. It keeps running when the returned [`Task`] is dropped.
            ///
            /// # Panics
            ///
            /// Panics if the loop is already running, like the `RuntimeError` of discord.py.
            #[track_caller]
            pub fn start(&self, $($arg: $ty),*) -> Task {
                self.start_with(($($arg,)*))
            }

            /// Cancels the loop and starts it again with these arguments once it is over. Does nothing if the
            /// loop is not running.
            pub fn restart(&self, $($arg: $ty),*) {
                self.restart_with(($($arg,)*));
            }

            /// Runs the function once, outside of the loop.
            pub async fn call(&self, $($arg: $ty),*) -> Result<()> {
                (self.0.body)(&($($arg,)*)).await
            }
        }

        /// `start` and `restart` for a function with `#[tasks::loop_]`. In the prelude.
        #[allow(clippy::too_many_arguments)]
        pub trait $start<Fut, $($ty: Clone + Send + Sync + 'static),*>: Fn($($ty),*) -> Fut + Sized + 'static {
            /// Starts the loop with the arguments of its function. It keeps running when the returned
            /// [`Task`] is dropped.
            ///
            /// # Panics
            ///
            /// Panics if the loop is already running, like the `RuntimeError` of discord.py, or if the function
            /// is not a loop.
            #[track_caller]
            fn start(&self, $($arg: $ty),*) -> Task {
                loop_of::<Self>().typed::<($($ty,)*)>().start($($arg),*)
            }

            /// Cancels the loop and starts it again with these arguments once it is over. Does nothing if the
            /// loop is not running.
            fn restart(&self, $($arg: $ty),*) {
                loop_of::<Self>().typed::<($($ty,)*)>().restart($($arg),*);
            }
        }

        impl<Func, Fut, $($ty: Clone + Send + Sync + 'static),*> $start<Fut, $($ty),*> for Func where
            Func: Fn($($ty),*) -> Fut + 'static
        {
        }
    };
}

arity!(Start0:);
arity!(Start1: a A);
arity!(Start2: a A, b B);
arity!(Start3: a A, b B, c C);
arity!(Start4: a A, b B, c C, d D);
arity!(Start5: a A, b B, c C, d D, e E);
arity!(Start6: a A, b B, c C, d D, e E, f F);
arity!(Start7: a A, b B, c C, d D, e E, f F, g G);
arity!(Start8: a A, b B, c C, d D, e E, f F, g G, h H);

#[cfg(test)]
mod tests {
    use chrono::{FixedOffset, NaiveDate};

    use super::*;

    /// New York in 2022, so that no crate with all time zones is needed.
    #[derive(Clone, Debug)]
    struct NewYork;

    fn date(month: u32, day: u32, hour: u32, minute: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2022, month, day).unwrap().and_hms_opt(hour, minute, 0).unwrap()
    }

    fn hours(hours: i32) -> FixedOffset {
        FixedOffset::east_opt(hours * 3600).unwrap()
    }

    impl TimeZone for NewYork {
        type Offset = FixedOffset;

        fn from_offset(_: &FixedOffset) -> Self {
            Self
        }
        fn offset_from_local_date(&self, local: &NaiveDate) -> MappedLocalTime<FixedOffset> {
            self.offset_from_local_datetime(&local.and_time(NaiveTime::MIN))
        }
        fn offset_from_local_datetime(&self, local: &NaiveDateTime) -> MappedLocalTime<FixedOffset> {
            let (spring, autumn) = (date(3, 13, 2, 0), date(11, 6, 1, 0));
            let hour = TimeDelta::hours(1);
            if (spring..spring + hour).contains(local) {
                MappedLocalTime::None
            } else if (autumn..autumn + hour).contains(local) {
                MappedLocalTime::Ambiguous(hours(-4), hours(-5))
            } else {
                MappedLocalTime::Single(hours(if (spring..autumn).contains(local) { -4 } else { -5 }))
            }
        }
        fn offset_from_utc_date(&self, utc: &NaiveDate) -> FixedOffset {
            self.offset_from_utc_datetime(&utc.and_time(NaiveTime::MIN))
        }
        fn offset_from_utc_datetime(&self, utc: &NaiveDateTime) -> FixedOffset {
            hours(if (date(3, 13, 7, 0)..date(11, 6, 6, 0)).contains(utc) { -4 } else { -5 })
        }
    }

    // The tests below are ported from discord.py's tests/test_ext_tasks.py.

    #[test]
    fn resolves_times_around_daylight_saving() {
        let local = |time| Zone::local(&NewYork, Zone::resolve(&NewYork, time).unwrap());
        // 1:30 happened twice: the second one, which is six and a half hours after midnight UTC.
        assert_eq!(Zone::resolve(&NewYork, date(11, 6, 1, 30)).unwrap(), date(11, 6, 6, 30).and_utc());
        // 2:30 was skipped.
        assert_eq!(local(date(3, 13, 2, 30)), date(3, 13, 3, 30));
        assert_eq!(local(date(4, 8, 2, 30)), date(4, 8, 2, 30));
        assert_eq!(Zone::resolve(&Utc, date(1, 7, 12, 30)).unwrap(), date(1, 7, 12, 30).and_utc());
    }

    #[test]
    fn times_in_another_time_zone() {
        // discord.py's issues 7659 and 7676.
        let japan = hours(9);
        let times: Vec<_> = (0..24).step_by(3).map(|hour| Time::new(hour, 0, 0).tz(japan)).collect();
        let interval = Interval::new(None, None, None, Some(times.into())).unwrap();
        let next = |now: NaiveDateTime| {
            let now = now.and_local_timezone(japan).unwrap().with_timezone(&Utc);
            interval.next(now, now).with_timezone(&japan).naive_local()
        };
        assert_eq!(next(date(3, 12, 23, 50)), date(3, 13, 0, 0));
        assert_eq!(next(date(3, 13, 0, 0) + TimeDelta::seconds(1)), date(3, 13, 3, 0));
        for hour in (0..24).step_by(3) {
            let expected = date(3, 13, hour, 0);
            assert_eq!(next(expected - TimeDelta::minutes(1)), expected);
        }
    }

    #[test]
    fn relative_intervals_add_up() {
        let interval = Interval::new(Some(1.5), Some(1.0), Some(1.0), None).unwrap();
        let start = date(1, 1, 0, 0).and_utc();
        assert_eq!(interval.next(start, start) - start, TimeDelta::milliseconds(3_661_500));
        // Too far away to be a date.
        let never = Interval::new(None, None, Some(f64::MAX), None).unwrap();
        assert_eq!(never.next(start, start), DateTime::MAX_UTC);
    }
}
