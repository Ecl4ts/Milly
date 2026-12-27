//! `ext.tasks`: loops of functions, loops of cogs, their hooks and error handling.

mod common;

use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use discord::prelude::*;
use discord::tasks::{self, Loop, Time};
use discord_mock::data;

fn counter() -> (Arc<AtomicU32>, Arc<AtomicU32>) {
    let runs = Arc::new(AtomicU32::new(0));
    (Arc::clone(&runs), runs)
}

fn time_ago(minutes: i64) -> Time {
    let time = utils::utcnow() - chrono::TimeDelta::minutes(minutes);
    let time = time.time();
    use chrono::Timelike as _;
    Time::new(time.hour(), time.minute(), 0)
}

// Ported from discord.py's tests/test_ext_tasks.py.
#[tokio::test]
async fn explicit_initial_runs_tomorrow() {
    for times in [vec![time_ago(1)], vec![time_ago(1), time_ago(2), time_ago(3)]] {
        let (runs, seen) = counter();
        let task = tasks::loop_()
            .time(times)
            .coro(move || {
                runs.fetch_add(1, SeqCst);
                async {}
            })
            .unwrap();
        task.start();
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(seen.load(SeqCst), 0);
        assert!(task.next_iteration().unwrap() > utils::utcnow());
        assert!(task.time().is_some() && task.seconds().is_none());
        task.cancel();
        task.get_task().unwrap().wait().await;
        assert!(!task.is_running() && !task.failed());
    }
}

static HEARTBEATS: AtomicU32 = AtomicU32::new(0);

#[tasks::loop_(seconds = 0.05)]
async fn heartbeat(bot: Bot) {
    assert_eq!(bot.user().id, data::BOT_ID);
    HEARTBEATS.fetch_add(1, SeqCst);
}

#[tokio::test]
async fn the_loop_of_a_function() {
    let world = common::world(vec![data::guild()]).await;
    assert!(!heartbeat.is_running() && heartbeat.get_task().is_none());
    let task = heartbeat.start(world.bot.clone());
    assert_eq!(task.get_name(), "discord-ext-tasks: heartbeat");
    assert!(heartbeat.is_running() && !task.done());
    assert_eq!(
        (heartbeat.seconds(), heartbeat.minutes(), heartbeat.hours()),
        (Some(0.05), Some(0.0), Some(0.0))
    );
    assert_eq!((heartbeat.count(), heartbeat.reconnect(), heartbeat.time().is_none()), (None, true, true));
    while HEARTBEATS.load(SeqCst) < 3 {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(heartbeat.current_loop() >= 2);

    // It is one loop in the whole program, so it cannot run twice.
    let bot = world.bot.clone();
    let again = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| heartbeat.start(bot)));
    let message = *again.unwrap_err().downcast::<String>().unwrap();
    assert!(message.contains("Task is already launched and is not completed."), "{message}");

    heartbeat.stop();
    task.wait().await;
    assert!(!heartbeat.is_running() && !heartbeat.is_being_cancelled());
}

static ORDER: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn note(text: impl Into<String>) {
    ORDER.lock().unwrap().push(text.into());
}

#[tasks::loop_(count = 3, name = "counting")]
async fn counted(word: String, _number: u32) {
    note(format!("{word} {}", counted.current_loop()));
}

#[tasks::before_loop(counted)]
async fn before_counted(word: String) {
    note(format!("before {word}"));
}

#[tasks::after_loop(counted)]
async fn after_counted() {
    note("after");
}

#[tokio::test]
async fn hooks_run_around_the_iterations() {
    let task = counted.start("hi".into(), 1);
    assert_eq!(task.get_name(), "counting");
    task.wait().await;
    assert_eq!(*ORDER.lock().unwrap(), ["before hi", "hi 0", "hi 1", "hi 2", "after"]);
    assert_eq!(counted.count(), Some(3));
}

static FAILURE: Mutex<Option<String>> = Mutex::new(None);

#[tasks::loop_(seconds = 1)]
async fn failing(name: &'static str) -> discord::Result<()> {
    Err(discord::Error::msg(format!("{name} failed")))
}

#[tasks::error(failing)]
async fn on_failure(name: &'static str, error: discord::Error) {
    *FAILURE.lock().unwrap() = Some(format!("{name}: {error}"));
}

#[tokio::test]
async fn an_error_ends_the_loop() {
    failing.start("it").wait().await;
    assert!(failing.failed() && !failing.is_running());
    assert_eq!(FAILURE.lock().unwrap().as_deref(), Some("it: it failed"));

    // A panic is an error too, and does not reach the rest of the program.
    let empty: Vec<u8> = Vec::new();
    let broken = tasks::loop_()
        .seconds(1)
        .coro(move || {
            let empty = empty.clone();
            async move { note(empty[0].to_string()) }
        })
        .unwrap();
    broken.start().wait().await;
    assert!(broken.failed());
}

fn refused() -> discord::Error {
    std::io::Error::from(std::io::ErrorKind::ConnectionRefused).into()
}

#[tokio::test]
async fn expected_errors_are_tried_again() {
    let make = |reconnect| {
        let (runs, seen) = counter();
        let body = move || {
            let first = runs.fetch_add(1, SeqCst) == 0;
            async move { if first { Err(refused()) } else { Ok(()) } }
        };
        (tasks::loop_().count(1).reconnect(reconnect).coro(body).unwrap(), seen)
    };

    let (task, seen) = make(true);
    task.start().wait().await;
    assert_eq!((seen.load(SeqCst), task.failed()), (2, false));

    let (task, seen) = make(false);
    task.start().wait().await;
    assert_eq!((seen.load(SeqCst), task.failed()), (1, true));

    let (task, seen) = make(true);
    assert!(task.remove_exception_type::<std::io::Error>());
    assert!(!task.remove_exception_type::<std::io::Error>());
    task.start().wait().await;
    assert_eq!((seen.load(SeqCst), task.failed()), (1, true));

    let (task, seen) = make(true);
    task.clear_exception_types();
    task.add_exception_type::<std::io::Error>();
    task.start().wait().await;
    assert_eq!((seen.load(SeqCst), task.failed()), (2, false));
}

#[tokio::test]
async fn cancel_interrupts_and_after_loop_can_tell() {
    let task = tasks::loop_().hours(1).coro(std::future::pending::<()>).unwrap();
    let cancelled = Arc::new(Mutex::new(None));
    let (seen, this) = (Arc::clone(&cancelled), task.clone());
    task.after_loop(move || {
        *seen.lock().unwrap() = Some(this.is_being_cancelled());
        async {}
    });
    let run = task.start();
    tokio::task::yield_now().await;
    task.cancel();
    run.wait().await;
    assert_eq!(*cancelled.lock().unwrap(), Some(true));
    assert!(!task.is_being_cancelled() && !task.is_running());
}

#[tokio::test]
async fn stop_in_before_loop_prevents_the_first_iteration() {
    let (runs, seen) = counter();
    let task = tasks::loop_()
        .seconds(1)
        .coro(move || {
            runs.fetch_add(1, SeqCst);
            async {}
        })
        .unwrap();
    let this = task.clone();
    task.before_loop(move || {
        this.stop();
        async {}
    });
    task.start().wait().await;
    assert_eq!(seen.load(SeqCst), 0);
}

#[tokio::test]
async fn restart_uses_the_new_arguments() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let values = Arc::clone(&seen);
    let task: Loop<(u8,)> = tasks::loop_()
        .hours(1)
        .coro(move |value: u8| {
            values.lock().unwrap().push(value);
            async {}
        })
        .unwrap();
    task.restart(9); // Not running, so nothing happens.
    let first = task.start(1);
    tokio::time::sleep(Duration::from_millis(50)).await;
    task.restart(2);
    first.wait().await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(task.is_running());
    assert_eq!(*seen.lock().unwrap(), [1, 2]);

    task.call(3).await.unwrap();
    assert_eq!(*seen.lock().unwrap(), [1, 2, 3]);
    task.cancel();
}

#[tokio::test]
async fn change_interval_applies_to_the_current_sleep() {
    let (runs, seen) = counter();
    let task = tasks::loop_()
        .hours(1)
        .count(2)
        .coro(move || {
            runs.fetch_add(1, SeqCst);
            async {}
        })
        .unwrap();
    let run = task.start();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(seen.load(SeqCst), 1);
    task.change_interval().seconds(0.1).await.unwrap();
    assert_eq!((task.hours(), task.seconds()), (Some(0.0), Some(0.1)));
    tokio::time::timeout(Duration::from_secs(5), run.wait()).await.unwrap();
    assert_eq!(seen.load(SeqCst), 2);

    let error = task.change_interval().minutes(-1).await.unwrap_err();
    assert_eq!(error.to_string(), "Total number of seconds cannot be less than zero.");
    let error = task.change_interval().minutes(1).time(Time::new(1, 0, 0)).await.unwrap_err();
    assert_eq!(error.to_string(), "Cannot mix explicit time with relative time");
    let error = task.change_interval().time(Vec::<Time>::new()).await.unwrap_err();
    assert_eq!(error.to_string(), "time parameter must not be an empty sequence.");
}

#[derive(Default)]
struct Printer {
    log: Arc<Mutex<Vec<String>>>,
}

impl Printer {
    fn note(&self, text: &str) {
        self.log.lock().unwrap().push(text.to_owned());
    }
}

#[commands::cog]
impl Printer {
    async fn cog_load(&self) {
        self.printer().start("page".into());
    }

    async fn cog_unload(&self) {
        self.printer().cancel();
    }

    /// Prints a page.
    #[tasks::loop_(seconds = 0.01, count = 2)]
    async fn printer(&self, what: String) -> discord::Result<()> {
        self.note(&format!("{what} {}", self.printer().current_loop()));
        if self.printer().current_loop() == 1 {
            return Err(discord::Error::msg("out of paper"));
        }
        Ok(())
    }

    #[tasks::before_loop(printer)]
    async fn before_printer(&self) {
        self.note("before");
    }

    #[tasks::after_loop(printer)]
    async fn after_printer(&self, what: String) {
        self.note(&format!("after {what}"));
    }

    #[tasks::error(printer)]
    async fn printer_error(&self, _what: String, error: discord::Error) {
        self.note(&error.to_string());
    }
}

#[tokio::test]
async fn the_loop_of_a_cog() {
    let world = common::world(vec![data::guild()]).await;
    let logs: Vec<_> = (0..2).map(|_| Arc::default()).collect();
    for log in &logs {
        let log = Arc::clone(log);
        world.bot.add_cog(Printer { log }).await.unwrap();
        let cog = world.bot.get_cog("Printer").unwrap();
        let task = cog.downcast::<Printer>().unwrap().printer();
        task.get_task().unwrap().wait().await;
        assert!(task.failed());
        world.bot.remove_cog("Printer").await.unwrap();
    }
    // Every cog has its own loop.
    for log in logs {
        assert_eq!(*log.lock().unwrap(), ["before", "page 0", "page 1", "out of paper", "after page"]);
    }

    let loose = std::panic::catch_unwind(|| Printer::default().printer());
    let message = *loose.unwrap_err().downcast::<String>().unwrap();
    assert!(message.contains("start it in `cog_load`"), "{message}");
}
