//! A believable week of tracked time for the demo, to go with the made-up
//! events of `examples/demo.rs`: some entries match an event, some drift
//! from it, some have no event at all, and one is running.

use std::path::Path;

use chrono::{DateTime, Datelike as _, NaiveDate, TimeDelta, Utc};
use takt_time::{Added, NewEntry, Origin, TimeStore};

/// What was tracked on one day of the week.
struct Row {
    /// Weekday, Monday being 0.
    day: i64,
    /// "HH:MM", in UTC, which is what the demo shows.
    start: &'static str,
    minutes: i64,
    title: &'static str,
    /// The calendar: `work` or `home`.
    calendar: &'static str,
    /// The event it was tracked from, when it was.
    event: Option<&'static str>,
}

const fn row(
    day: i64,
    start: &'static str,
    minutes: i64,
    title: &'static str,
    calendar: &'static str,
    event: Option<&'static str>,
) -> Row {
    Row {
        day,
        start,
        minutes,
        title,
        calendar,
        event,
    }
}

const WEEK: &[Row] = &[
    row(0, "09:01", 14, "Standup", "work", Some("standup")),
    row(0, "09:30", 28, "Email and triage", "work", None),
    // The meeting was booked until 11:30, and ran over.
    row(0, "10:03", 88, "Sprint planning", "work", Some("planning")),
    row(0, "11:35", 105, "Pairing", "work", Some("pair")),
    row(0, "13:40", 70, "Write release notes", "work", None),
    // Planned for the morning; it happened in the evening.
    row(0, "17:30", 55, "Gym", "home", None),
    row(1, "09:00", 16, "Standup", "work", Some("standup")),
    row(1, "09:20", 40, "Email and triage", "work", None),
    row(1, "10:15", 105, "Design review follow-ups", "work", None),
    row(1, "12:40", 75, "Lunch with Sam", "home", Some("lunch")),
    row(1, "14:02", 33, "1:1", "work", Some("one")),
    row(1, "15:00", 90, "Write release notes", "work", None),
    // Over midnight.
    row(1, "22:05", 130, "Deploy window", "work", Some("deploy")),
    row(
        1,
        "17:00",
        35,
        "Reply to the long thread about the data centre migration and the January rollout calendar",
        "work",
        None,
    ),
    // Nothing was typed.
    row(0, "15:00", 20, "", "work", None),
    row(2, "08:35", 45, "Dentist", "home", Some("dentist")),
    row(2, "09:02", 13, "Standup", "work", Some("standup")),
    row(2, "09:30", 150, "Write release notes", "work", None),
    row(2, "13:00", 40, "Email and triage", "work", None),
    row(2, "14:10", 80, "Code review", "work", None),
    row(2, "16:00", 100, "Quarterly report", "work", None),
    row(3, "09:00", 15, "Standup", "work", Some("standup")),
    row(3, "09:20", 12, "Call the bank", "home", Some("quick")),
    row(3, "10:00", 150, "Quarterly report", "work", None),
    row(3, "14:30", 85, "Demo prep", "work", None),
    row(3, "16:00", 50, "Demo", "work", Some("demo")),
    row(4, "09:01", 14, "Standup", "work", Some("standup")),
    row(4, "10:10", 50, "Email and triage", "work", None),
    row(4, "11:00", 90, "Quarterly report", "work", None),
    row(4, "15:32", 58, "Retro", "work", Some("retro")),
];

fn calendar_of(key: &str) -> (&'static str, &'static str) {
    match key {
        "home" => ("home", "personal"),
        _ => ("work", "work"),
    }
}

/// The ID of the event an entry points at. Standup repeats, so it is one
/// occurrence of the series.
fn instance_of(event: &str, day: NaiveDate, start: &str) -> String {
    if event == "standup" {
        format!(
            "standup_{}T{}00Z",
            day.format("%Y%m%d"),
            start.replace(':', "")
        )
    } else {
        event.to_owned()
    }
}

/// Puts the week's entries in `db`'s folder as `time.sqlite3`: everything
/// that happened before `now`, and a timer that began 42 minutes ago.
pub fn seed(db: &Path, now: DateTime<Utc>, closed_for: Option<TimeDelta>) {
    let path = db.with_file_name(takt_time::FILE_NAME);
    let mut store = TimeStore::open(&path).expect("the demo's time database opens");
    let today = now.date_naive();
    let monday = today - TimeDelta::days(i64::from(today.weekday().num_days_from_monday()));
    for row in WEEK {
        let day = monday + TimeDelta::days(row.day);
        let Ok(start) = format!("{day}T{}:00Z", row.start).parse::<DateTime<Utc>>() else {
            continue;
        };
        let end = start + TimeDelta::minutes(row.minutes);
        // What has not begun, has not been tracked.
        if start >= now - TimeDelta::minutes(50) {
            continue;
        }
        let (account, calendar) = calendar_of(row.calendar);
        let mut new = NewEntry {
            title: row.title.to_owned(),
            account_id: Some(account.to_owned()),
            calendar_id: Some(calendar.to_owned()),
            ..NewEntry::titled("")
        };
        if let Some(event) = row.event {
            new.from = Origin::Event {
                account_id: account.to_owned(),
                calendar_id: calendar.to_owned(),
                event_id: event.to_owned(),
                instance_id: instance_of(event, day, row.start),
            };
        }
        let Ok(entry) = store.insert_finished(new, start, end.min(now - TimeDelta::minutes(50)))
        else {
            continue;
        };
        // An entry made from an event is in the calendar already.
        if let Some(event) = row.event {
            let _ = store.set_added(
                entry.id,
                Some(&Added {
                    account_id: account.to_owned(),
                    calendar_id: calendar.to_owned(),
                    event_id: event.to_owned(),
                }),
            );
        }
    }
    let running = NewEntry {
        account_id: Some("work".into()),
        calendar_id: Some("work".into()),
        ..NewEntry::titled("Quarterly report")
    };
    let _ = store.start(running, now - TimeDelta::minutes(42));
    // takt was last seen a moment ago, unless the demo is to pretend it was
    // closed with the timer running: then it asks what to do with that time.
    let _ = store.touch_seen(now - closed_for.unwrap_or_default());
    event_now(db, now);
}

/// An event that is on now, so that the start box has one to offer first.
fn event_now(db: &Path, now: DateTime<Utc>) {
    use takt_google::model::{EventFields, Item};

    let start = now - TimeDelta::minutes(25);
    let event: Item<EventFields> = Item::from_value(serde_json::json!({
        "id": "crit", "summary": "Design crit",
        "start": {"dateTime": start.to_rfc3339(), "timeZone": "UTC"},
        "end": {"dateTime": (start + TimeDelta::minutes(60)).to_rfc3339(), "timeZone": "UTC"}
    }))
    .expect("the made-up event reads");
    if let Ok(mut store) = takt_store::Store::open(db) {
        let _ = store.apply_events_page("work", "work", &[event], None);
    }
}
