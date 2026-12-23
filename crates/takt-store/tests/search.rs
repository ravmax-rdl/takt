use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use serde_json::{Value, json};
use takt_google::model::{CalendarListEntry, Item};
use takt_store::*;

const NOW: &str = "2026-10-20T12:00:00Z";

fn now() -> DateTime<Utc> {
    NOW.parse().unwrap()
}

fn store(events: &[Value]) -> Store {
    let mut store = Store::open_in_memory().unwrap();
    store.upsert_account("acc", "me@example.com").unwrap();
    let calendars: Vec<Item<CalendarListEntry>> = [
        json!({"id": "cal", "selected": true, "timeZone": "UTC"}),
        json!({"id": "off", "selected": false, "timeZone": "UTC"}),
    ]
    .into_iter()
    .map(|c| Item::from_value(c).unwrap())
    .collect();
    store
        .apply_calendar_list_page("acc", &calendars, None)
        .unwrap();
    add(&mut store, "cal", events);
    store
}

fn add(store: &mut Store, calendar: &str, events: &[Value]) {
    let events: Vec<_> = events
        .iter()
        .map(|e| Item::from_value(e.clone()).unwrap())
        .collect();
    store
        .apply_events_page("acc", calendar, &events, None)
        .unwrap();
}

fn at(id: &str, title: &str, day: &str) -> Value {
    json!({
        "id": id, "summary": title,
        "start": {"dateTime": format!("{day}T09:00:00Z"), "timeZone": "UTC"},
        "end": {"dateTime": format!("{day}T10:00:00Z"), "timeZone": "UTC"}
    })
}

fn repeating(id: &str, title: &str, day: &str, rule: &str) -> Value {
    let mut event = at(id, title, day);
    event["recurrence"] = json!([rule]);
    event
}

/// Each result's event and the day it starts.
fn found(store: &Store, text: &str) -> Vec<(String, String)> {
    store
        .search_events(text, now(), Tz::UTC, 10)
        .unwrap()
        .into_iter()
        .map(|o| {
            let day = display_instant(&o.start, Tz::UTC).date_naive();
            (o.event_id, day.to_string())
        })
        .collect()
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected
        .iter()
        .map(|(id, day)| (id.to_string(), day.to_string()))
        .collect()
}

#[test]
fn upcoming_first_then_the_past() {
    let store = store(&[
        at("old", "Design review", "2026-09-01"),
        at("recent", "Design review", "2026-10-19"),
        at("later", "Design review", "2026-12-01"),
        at("next", "Design review", "2026-10-21"),
        at("other", "Lunch", "2026-10-21"),
    ]);
    assert_eq!(
        found(&store, "design"),
        pairs(&[
            ("next", "2026-10-21"),
            ("later", "2026-12-01"),
            ("recent", "2026-10-19"),
            ("old", "2026-09-01"),
        ])
    );
    let two = store.search_events("design", now(), Tz::UTC, 2).unwrap();
    assert_eq!(two.len(), 2);
}

#[test]
fn case_words_and_wildcards() {
    let store = store(&[
        at("a", "Überblick mit Émile", "2026-10-21"),
        at("b", "100% done_ish", "2026-10-22"),
        at("c", "Weekly design review", "2026-10-23"),
    ]);
    assert_eq!(
        found(&store, "ÜBERBLICK émile"),
        pairs(&[("a", "2026-10-21")])
    );
    assert_eq!(
        found(&store, "review weekly"),
        pairs(&[("c", "2026-10-23")])
    );
    assert_eq!(found(&store, "%"), pairs(&[("b", "2026-10-22")]));
    assert_eq!(found(&store, "_"), pairs(&[("b", "2026-10-22")]));
    assert!(found(&store, "  ").is_empty());
    assert!(found(&store, "weekly lunch").is_empty());
}

#[test]
fn a_series_is_listed_once_at_its_nearest_occurrence() {
    let store = store(&[
        repeating("daily", "Standup", "2026-01-01", "RRULE:FREQ=DAILY"),
        repeating("yearly", "Standup day", "2025-08-01", "RRULE:FREQ=YEARLY"),
        repeating(
            "ended",
            "Standup old",
            "2026-03-01",
            "RRULE:FREQ=DAILY;COUNT=5",
        ),
        repeating("ahead", "Standup new", "2028-01-10", "RRULE:FREQ=WEEKLY"),
    ]);
    assert_eq!(
        found(&store, "standup"),
        pairs(&[
            // Today's was over at 10:00.
            ("daily", "2026-10-21"),
            ("yearly", "2027-08-01"),
            ("ahead", "2028-01-10"),
            ("ended", "2026-03-05"),
        ])
    );
}

#[test]
fn a_changed_instance_shows_with_its_series_or_for_its_own_title() {
    let mut moved = at(
        "daily_20261021T090000Z",
        "Standup with guests",
        "2026-10-21",
    );
    moved["recurringEventId"] = json!("daily");
    moved["originalStartTime"] = json!({"dateTime": "2026-10-21T09:00:00Z", "timeZone": "UTC"});
    let store = store(&[
        repeating("daily", "Standup", "2026-01-01", "RRULE:FREQ=DAILY"),
        moved,
    ]);
    let all = found(&store, "standup");
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(
        found(&store, "guests"),
        pairs(&[("daily_20261021T090000Z", "2026-10-21")])
    );
}

#[test]
fn hidden_calendars_and_cancelled_events_are_left_out() {
    let mut cancelled = at("gone", "Party", "2026-10-22");
    cancelled["status"] = json!("cancelled");
    let mut store = store(&[at("shown", "Party", "2026-10-23"), cancelled]);
    add(&mut store, "off", &[at("unseen", "Party", "2026-10-21")]);
    assert_eq!(found(&store, "party"), pairs(&[("shown", "2026-10-23")]));
}
