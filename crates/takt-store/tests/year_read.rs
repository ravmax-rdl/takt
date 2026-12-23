//! Timing of the read behind the insights panel, run by hand:
//! `cargo test -p takt-store --release --test year_read -- --ignored --nocapture`

use std::time::Instant;

use chrono::{NaiveDate, TimeDelta};
use chrono_tz::Tz;
use serde_json::json;
use takt_google::model::{CalendarListEntry, EventFields, Item};
use takt_store::*;

/// 20,000 events: 19,500 single ones over two years and 500 series (weekly,
/// daily and monthly), which is a good deal more than a calendar usually
/// holds. Reads a year, and a week with the four before it.
#[test]
#[ignore = "takes a while; run by hand for the timing"]
fn read_a_year_of_a_store_with_20000_events() {
    timing(19_500 / 4, 500 / 4);
}

/// The same count, all of them single events: the usual shape of a calendar.
#[test]
#[ignore = "takes a while; run by hand for the timing"]
fn read_a_year_of_a_store_with_20000_single_events() {
    timing(20_000 / 4, 0);
}

fn timing(singles: usize, series: usize) {
    let first = NaiveDate::from_ymd_opt(2025, 1, 1).unwrap();
    let mut store = Store::open_in_memory().unwrap();
    store.upsert_account("acc", "me@example.com").unwrap();
    let calendars = ["a", "b", "c", "d"];
    let list: Vec<Item<CalendarListEntry>> = calendars
        .iter()
        .map(|id| Item::from_value(json!({"id": id, "selected": true})).unwrap())
        .collect();
    store.apply_calendar_list_page("acc", &list, None).unwrap();
    let mut seed = 1_u64;
    let mut next = move |bound: u64| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % bound
    };
    let timed = |id: &str, day: NaiveDate, hour: u32, minutes: i64| {
        let from = day.and_hms_opt(hour, 0, 0).unwrap().and_utc();
        json!({
            "id": id, "summary": id,
            "start": {"dateTime": from.to_rfc3339(), "timeZone": "UTC"},
            "end": {"dateTime": (from + TimeDelta::minutes(minutes)).to_rfc3339(), "timeZone": "UTC"}
        })
    };
    for (n, id) in calendars.iter().enumerate() {
        let mut items: Vec<Item<EventFields>> = Vec::new();
        for i in 0..singles {
            let day = first + TimeDelta::days(next(730) as i64);
            let mut value = timed(
                &format!("{id}{i}"),
                day,
                7 + next(12) as u32,
                [15, 30, 45, 60, 90, 120][next(6) as usize],
            );
            if next(2) == 0 {
                value["attendees"] = json!([
                    {"email": "me@example.com", "self": true},
                    {"email": "sam@example.com"}
                ]);
            }
            items.push(Item::from_value(value).unwrap());
        }
        for i in 0..series {
            let day = first + TimeDelta::days(next(300) as i64);
            let mut value = timed(&format!("{id}s{i}"), day, 9, 30);
            let rule = [
                "RRULE:FREQ=WEEKLY;BYDAY=MO,WE",
                "RRULE:FREQ=DAILY",
                "RRULE:FREQ=MONTHLY;BYMONTHDAY=3",
                "RRULE:FREQ=WEEKLY",
            ][n % 4];
            value["recurrence"] = json!([rule]);
            items.push(Item::from_value(value).unwrap());
        }
        store.apply_events_page("acc", id, &items, None).unwrap();
    }

    let tz = Tz::UTC;
    let year = (
        NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(),
        NaiveDate::from_ymd_opt(2027, 1, 1).unwrap(),
    );
    let timer = Instant::now();
    let found = store
        .occurrences(&local_days(year.0, year.1, tz), tz)
        .unwrap();
    println!(
        "a year: {} occurrences in {:?}",
        found.len(),
        timer.elapsed()
    );
    let week = (
        year.0 + TimeDelta::days(100 - 28),
        year.0 + TimeDelta::days(107),
    );
    let timer = Instant::now();
    let found = store
        .occurrences(&local_days(week.0, week.1, tz), tz)
        .unwrap();
    println!(
        "five weeks: {} occurrences in {:?}",
        found.len(),
        timer.elapsed()
    );
}
