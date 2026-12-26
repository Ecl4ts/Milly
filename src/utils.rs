//! Helper functions, ported from `discord.utils`.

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
}
