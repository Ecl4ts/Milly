//! Helper functions, ported from `discord.utils`.

use std::pin::Pin;
use std::task::{Context, Poll};

use futures_util::stream::{self, BoxStream, StreamExt, TryStreamExt};

use crate::Result;

/// A point in time, always in UTC.
pub type DateTime = chrono::DateTime<chrono::Utc>;

/// The first millisecond of 2015, which Discord counts IDs from.
pub const DISCORD_EPOCH: u64 = 1_420_070_400_000;

/// The current time in UTC.
pub fn utcnow() -> DateTime {
    chrono::Utc::now()
}

/// The time at which an ID was created.
pub fn snowflake_time(id: u64) -> DateTime {
    DateTime::from_timestamp_millis(((id >> 22) + DISCORD_EPOCH) as i64).unwrap_or_default()
}

/// The lowest (or with `high`, the highest) ID that could have been created at a time.
///
/// Useful for `before` and `after` parameters.
pub fn time_snowflake(time: DateTime, high: bool) -> u64 {
    let millis = (time.timestamp_millis() as u64).saturating_sub(DISCORD_EPOCH);
    (millis << 22) + if high { (1 << 22) - 1 } else { 0 }
}

/// A sequence that is fetched piece by piece, where discord.py has an `async for` loop.
///
/// ```no_run
/// # async fn f(mut numbers: discord::utils::AsyncIterator<u64>) -> discord::Result<()> {
/// while let Some(number) = numbers.next().await {
///     println!("{}", number?);
/// }
/// # Ok(()) }
/// ```
///
/// It also implements `futures_core::Stream`.
pub struct AsyncIterator<T>(BoxStream<'static, Result<T>>);

impl<T: Send + 'static> AsyncIterator<T> {
    /// Fetches page after page. `next_page` gets a position and returns a page with the position of
    /// the one after it, or `None` for that if it was the last.
    pub(crate) fn pages<P, F, Fut>(first: P, next_page: F) -> Self
    where
        P: Send + 'static,
        F: Fn(P) -> Fut + Send + Clone + 'static,
        Fut: Future<Output = Result<(Vec<T>, Option<P>)>> + Send + 'static,
    {
        let pages = stream::try_unfold(Some(first), move |position| {
            let next_page = next_page.clone();
            async move {
                let Some(position) = position else { return Ok::<_, crate::Error>(None) };
                let (page, next) = next_page(position).await?;
                Ok(Some((stream::iter(page.into_iter().map(Ok)), next)))
            }
        });
        Self(pages.try_flatten().boxed())
    }

    /// The next item, or `None` at the end.
    pub async fn next(&mut self) -> Option<Result<T>> {
        self.0.next().await
    }

    /// Fetches everything that is left.
    pub async fn flatten(self) -> Result<Vec<T>> {
        self.0.try_collect().await
    }
}

impl<T> futures_core::Stream for AsyncIterator<T> {
    type Item = Result<T>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.0.as_mut().poll_next(cx)
    }
}

impl<T> std::fmt::Debug for AsyncIterator<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AsyncIterator").finish_non_exhaustive()
    }
}

/// A keyword argument that also accepts `None`, which clears the value on Discord's side.
pub trait IntoNullable<T> {
    /// Converts into the stored form.
    fn into_nullable(self) -> Option<T>;
}
impl<T> IntoNullable<T> for Option<T> {
    fn into_nullable(self) -> Option<T> {
        self
    }
}
impl<T> IntoNullable<T> for T {
    fn into_nullable(self) -> Option<T> {
        Some(self)
    }
}
impl IntoNullable<String> for &str {
    fn into_nullable(self) -> Option<String> {
        Some(self.to_owned())
    }
}
impl IntoNullable<String> for &String {
    fn into_nullable(self) -> Option<String> {
        Some(self.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snowflakes_and_times_convert_both_ways() {
        let id = 80351110224678912;
        let time = snowflake_time(id);
        assert_eq!(time_snowflake(time, false) >> 22, id >> 22);
        assert!(time_snowflake(time, false) <= id && id <= time_snowflake(time, true));
    }

    #[tokio::test]
    async fn pages_are_fetched_only_when_needed() {
        use std::sync::atomic::{AtomicU64, Ordering};
        static FETCHED: AtomicU64 = AtomicU64::new(0);
        let make = || {
            AsyncIterator::pages(0u64, |page| async move {
                FETCHED.fetch_add(1, Ordering::SeqCst);
                Ok((vec![page * 2, page * 2 + 1], (page < 2).then_some(page + 1)))
            })
        };
        let mut numbers = make();
        assert_eq!(numbers.next().await.unwrap().unwrap(), 0);
        assert_eq!(FETCHED.load(Ordering::SeqCst), 1);
        assert_eq!(numbers.flatten().await.unwrap(), [1, 2, 3, 4, 5]);
        assert_eq!(FETCHED.load(Ordering::SeqCst), 3);

        let mut failing = AsyncIterator::<u8>::pages((), |()| async { Err(crate::Error::TimeoutError) });
        assert!(failing.next().await.unwrap().is_err());
    }
}
