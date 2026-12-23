//! Times the reads behind the views over a big made-up store: 20,000 single
//! events over six years and 300 repeating ones that began up to ten years
//! ago.
//!
//! ```text
//! cargo run -p takt-store --release --example speed
//! ```

use std::time::{Duration, Instant};

use chrono::{DateTime, TimeDelta, TimeZone, Utc};
use chrono_tz::Tz;
use serde_json::{Value, json};
use takt_google::model::{CalendarListEntry, EventFields, Item};
use takt_store::{Range, Store};

const TITLES: [&str; 6] = [
    "Standup",
    "Design review",
    "Lunch",
    "Gym",
    "1:1 with Sam",
    "Planning",
];

fn event(id: String, title: &str, start: DateTime<Utc>, minutes: i64) -> Value {
    json!({
        "id": id, "summary": title, "status": "confirmed",
        "description": "Agenda and notes, a few hundred bytes of them. ".repeat(6),
        "start": {"dateTime": start.to_rfc3339(), "timeZone": "Europe/Berlin"},
        "end": {"dateTime": (start + TimeDelta::minutes(minutes)).to_rfc3339(), "timeZone": "Europe/Berlin"},
        "attendees": [{"email": "sam@example.com", "responseStatus": "accepted"}]
    })
}

fn fill(store: &mut Store, now: DateTime<Utc>) {
    store.upsert_account("acc", "me@example.com").unwrap();
    let calendar: Item<CalendarListEntry> = Item::from_value(json!({
        "id": "cal", "summary": "Me", "selected": true, "primary": true, "accessRole": "owner"
    }))
    .unwrap();
    store
        .apply_calendar_list_page("acc", &[calendar], None)
        .unwrap();
    let mut events: Vec<Value> = (0..20_000)
        .map(|n| {
            // Spread over six years, all but the last one past.
            let minutes = n * 157 % (6 * 365 * 24 * 60);
            let start = now - TimeDelta::days(5 * 365) + TimeDelta::minutes(minutes);
            event(format!("single{n}"), TITLES[n as usize % 6], start, 45)
        })
        .collect();
    let rules = [
        "FREQ=DAILY",
        "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR",
        "FREQ=WEEKLY;INTERVAL=2",
        "FREQ=MONTHLY",
        "FREQ=YEARLY",
    ];
    events.extend((0..300).map(|n| {
        let start = now - TimeDelta::days(n * 12 + 30);
        let mut series = event(format!("series{n}"), TITLES[n as usize % 6], start, 30);
        series["recurrence"] = json!([format!("RRULE:{}", rules[n as usize % rules.len()])]);
        series
    }));
    let items: Vec<Item<EventFields>> = events
        .into_iter()
        .map(|e| Item::from_value(e).unwrap())
        .collect();
    store.apply_events_page("acc", "cal", &items, None).unwrap();
}

/// The median time of `rounds` runs, and what the last one returned.
fn timed(rounds: usize, mut read: impl FnMut() -> usize) -> (Duration, usize) {
    let mut found = 0;
    let mut times: Vec<Duration> = (0..rounds)
        .map(|_| {
            let begun = Instant::now();
            found = read();
            begun.elapsed()
        })
        .collect();
    times.sort();
    (times[rounds / 2], found)
}

fn main() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("takt.sqlite3");
    let now = Utc.with_ymd_and_hms(2026, 12, 23, 12, 0, 0).unwrap();
    fill(&mut Store::open(&path).unwrap(), now);

    let store = Store::open_read_only(&path).unwrap();
    let tz = Tz::Europe__Berlin;
    for (name, days) in [("day", 1), ("week", 7), ("month", 42), ("year", 365)] {
        let range = Range {
            start: now,
            end: now + TimeDelta::days(days),
        };
        let (time, found) = timed(15, || store.occurrences(&range, tz).unwrap().len());
        println!("{name:8} {time:>10.1?}  {found} occurrences");
    }
    let (time, found) = timed(15, || {
        store.search_events("review", now, tz, 8).unwrap().len()
    });
    println!("{:8} {time:>10.1?}  {found} found", "search");
}
