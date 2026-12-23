//! The time of day, read in one place so that tests do not depend on it.

use chrono::{DateTime, Utc};

/// The current time.
#[cfg(not(test))]
pub fn now() -> DateTime<Utc> {
    Utc::now()
}

/// In tests it is always about 10:00 UTC today. An event "in three hours" is
/// then still today, whatever the hour the tests run at.
#[cfg(test)]
pub fn now() -> DateTime<Utc> {
    use std::sync::OnceLock;
    use std::time::Instant;

    static START: OnceLock<(DateTime<Utc>, Instant)> = OnceLock::new();
    let (start, since) = START.get_or_init(|| {
        let ten = Utc::now().date_naive().and_hms_opt(10, 0, 0);
        (ten.expect("a valid time").and_utc(), Instant::now())
    });
    *start + since.elapsed()
}
