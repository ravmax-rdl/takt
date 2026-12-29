use chrono::NaiveDate;
use chrono_tz::Tz;
use serde_json::json;
use takt_google::model::{CalendarListEntry, EventFields, Item};
use takt_store::*;

fn ev(value: serde_json::Value) -> Item<EventFields> {
    Item::from_value(value).unwrap()
}

fn d(y: i32, m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, day).unwrap()
}

fn store_with(account: &str, calendar: serde_json::Value) -> Store {
    let mut store = Store::open_in_memory().unwrap();
    add(&mut store, account, calendar);
    store
}

fn add(store: &mut Store, account: &str, calendar: serde_json::Value) {
    store
        .upsert_account(account, &format!("{account}@example.com"))
        .unwrap();
    let cal: Item<CalendarListEntry> = Item::from_value(calendar).unwrap();
    store
        .apply_calendar_list_page(account, &[cal], None)
        .unwrap();
}

fn visible() -> serde_json::Value {
    json!({"id": "cal", "selected": true, "timeZone": "Europe/London"})
}

fn week_of_19_oct() -> Range {
    local_days(d(2026, 10, 19), d(2026, 10, 26), Tz::Europe__London)
}

#[test]
fn timed_single_inside_and_outside_range() {
    let mut store = store_with("acc", visible());
    store
        .apply_events_page("acc", "cal", &[
            ev(json!({"id": "in", "summary": "In", "start": {"dateTime": "2026-10-20T09:00:00Z"}, "end": {"dateTime": "2026-10-20T10:00:00Z"}})),
            ev(json!({"id": "out", "summary": "Out", "start": {"dateTime": "2026-11-20T09:00:00Z"}, "end": {"dateTime": "2026-11-20T10:00:00Z"}})),
        ], None)
        .unwrap();
    let got = store
        .occurrences(&week_of_19_oct(), Tz::Europe__London)
        .unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].summary.as_deref(), Some("In"));
    assert_eq!(got[0].instance_id, "in");
}

#[test]
fn unselected_or_hidden_calendars_are_excluded() {
    let mut store = store_with("acc", json!({"id": "cal", "selected": false}));
    add(
        &mut store,
        "acc",
        json!({"id": "hid", "selected": true, "hidden": true}),
    );
    let e = json!({"id": "x", "start": {"dateTime": "2026-10-20T09:00:00Z"}, "end": {"dateTime": "2026-10-20T10:00:00Z"}});
    store
        .apply_events_page("acc", "cal", &[ev(e.clone())], None)
        .unwrap();
    store
        .apply_events_page("acc", "hid", &[ev(e)], None)
        .unwrap();
    add(&mut store, "acc", json!({"id": "vis", "selected": true}));
    let shown = json!({"id": "y", "start": {"dateTime": "2026-10-20T09:00:00Z"}, "end": {"dateTime": "2026-10-20T10:00:00Z"}});
    store
        .apply_events_page("acc", "vis", &[ev(shown)], None)
        .unwrap();
    let got = store.occurrences(&week_of_19_oct(), Tz::UTC).unwrap();
    let ids: Vec<_> = got
        .iter()
        .map(|o| (o.calendar_id.as_str(), o.instance_id.as_str()))
        .collect();
    assert_eq!(ids, [("vis", "y")]);
}

fn series() -> serde_json::Value {
    json!({
        "id": "m", "summary": "1:1", "location": "Room 4", "colorId": "11",
        "start": {"dateTime": "2026-10-05T10:00:00+01:00", "timeZone": "Europe/London"},
        "end": {"dateTime": "2026-10-05T10:30:00+01:00", "timeZone": "Europe/London"},
        "recurrence": ["RRULE:FREQ=WEEKLY"]
    })
}

#[test]
fn series_expands_with_master_fields() {
    let mut store = store_with("acc", visible());
    store
        .apply_events_page("acc", "cal", &[ev(series())], None)
        .unwrap();
    let got = store
        .occurrences(&week_of_19_oct(), Tz::Europe__London)
        .unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].instance_id, "m_20261019T090000Z");
    assert_eq!(got[0].event_id, "m");
    assert_eq!(got[0].location.as_deref(), Some("Room 4"));
    assert_eq!(got[0].color_id.as_deref(), Some("11"));
}

#[test]
fn modified_exception_uses_its_own_fields() {
    let mut store = store_with("acc", visible());
    let moved = json!({
        "id": "m_20261019T090000Z", "summary": "1:1 (moved)", "recurringEventId": "m",
        "originalStartTime": {"dateTime": "2026-10-19T10:00:00+01:00", "timeZone": "Europe/London"},
        "start": {"dateTime": "2026-10-20T15:00:00+01:00"}, "end": {"dateTime": "2026-10-20T15:30:00+01:00"}
    });
    store
        .apply_events_page("acc", "cal", &[ev(series()), ev(moved)], None)
        .unwrap();
    let got = store
        .occurrences(&week_of_19_oct(), Tz::Europe__London)
        .unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].summary.as_deref(), Some("1:1 (moved)"));
    assert_eq!(got[0].event_id, "m_20261019T090000Z");
}

#[test]
fn cancelled_exception_hides_its_occurrence() {
    let mut store = store_with("acc", visible());
    let cancelled = json!({
        "id": "m_20261019T090000Z", "status": "cancelled", "recurringEventId": "m",
        "originalStartTime": {"dateTime": "2026-10-19T10:00:00+01:00", "timeZone": "Europe/London"}
    });
    store
        .apply_events_page("acc", "cal", &[ev(series()), ev(cancelled)], None)
        .unwrap();
    assert!(
        store
            .occurrences(&week_of_19_oct(), Tz::Europe__London)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn exception_moved_past_series_end_still_appears() {
    let mut store = store_with("acc", visible());
    let mut short = series();
    short["recurrence"] = json!(["RRULE:FREQ=WEEKLY;COUNT=2"]);
    let moved = json!({
        "id": "m_20261012T090000Z", "summary": "Late 1:1", "recurringEventId": "m",
        "originalStartTime": {"dateTime": "2026-10-12T10:00:00+01:00", "timeZone": "Europe/London"},
        "start": {"dateTime": "2026-11-20T10:00:00Z"}, "end": {"dateTime": "2026-11-20T10:30:00Z"}
    });
    store
        .apply_events_page("acc", "cal", &[ev(short), ev(moved)], None)
        .unwrap();
    let november = local_days(d(2026, 11, 1), d(2026, 12, 1), Tz::UTC);
    let got = store.occurrences(&november, Tz::UTC).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].summary.as_deref(), Some("Late 1:1"));
}

#[test]
fn unparseable_series_shows_once_with_a_flag() {
    let mut store = store_with("acc", visible());
    let mut broken = series();
    broken["recurrence"] = json!(["RRULE:FREQ=SOMETIMES"]);
    broken["start"] = json!({"dateTime": "2026-10-20T10:00:00+01:00", "timeZone": "Europe/London"});
    broken["end"] = json!({"dateTime": "2026-10-20T10:30:00+01:00", "timeZone": "Europe/London"});
    store
        .apply_events_page("acc", "cal", &[ev(broken)], None)
        .unwrap();
    let got = store
        .occurrences(&week_of_19_oct(), Tz::Europe__London)
        .unwrap();
    assert_eq!(got.len(), 1);
    assert!(got[0].recurrence_error);
}

#[test]
fn exceptions_of_an_unparseable_series_still_show() {
    let mut store = store_with("acc", visible());
    let mut broken = series();
    broken["recurrence"] = json!(["RRULE:FREQ=SOMETIMES"]);
    broken["start"] = json!({"dateTime": "2026-10-20T10:00:00+01:00", "timeZone": "Europe/London"});
    broken["end"] = json!({"dateTime": "2026-10-20T10:30:00+01:00", "timeZone": "Europe/London"});
    let moved = json!({
        "id": "m_20261027T100000Z", "summary": "1:1 (moved)", "recurringEventId": "m",
        "originalStartTime": {"dateTime": "2026-10-27T10:00:00Z", "timeZone": "Europe/London"},
        "start": {"dateTime": "2026-10-22T12:00:00Z"}, "end": {"dateTime": "2026-10-22T12:30:00Z"}
    });
    let cancelled = json!({
        "id": "m_20261103T100000Z", "status": "cancelled", "recurringEventId": "m",
        "originalStartTime": {"dateTime": "2026-10-21T10:00:00Z", "timeZone": "Europe/London"}
    });
    store
        .apply_events_page("acc", "cal", &[ev(broken), ev(moved), ev(cancelled)], None)
        .unwrap();
    let got = store
        .occurrences(&week_of_19_oct(), Tz::Europe__London)
        .unwrap();
    let ids: Vec<_> = got
        .iter()
        .map(|o| (o.instance_id.as_str(), o.recurrence_error))
        .collect();
    assert_eq!(ids, [("m", true), ("m_20261027T100000Z", false)]);
}

#[test]
fn occurrences_are_sorted_by_start_then_summary() {
    let mut store = store_with("acc", visible());
    let timed = |id: &str, summary: &str| {
        ev(json!({"id": id, "summary": summary,
            "start": {"dateTime": "2026-10-20T09:00:00Z"}, "end": {"dateTime": "2026-10-20T10:00:00Z"}}))
    };
    let moved = json!({
        "id": "m_20261019T090000Z", "summary": "1:1 (moved)", "recurringEventId": "m",
        "originalStartTime": {"dateTime": "2026-10-19T10:00:00+01:00", "timeZone": "Europe/London"},
        "start": {"dateTime": "2026-10-20T07:00:00Z"}, "end": {"dateTime": "2026-10-20T07:30:00Z"}
    });
    store
        .apply_events_page(
            "acc",
            "cal",
            &[
                timed("b", "Beta"),
                ev(series()),
                timed("a", "Alpha"),
                ev(moved),
                all_day_on("2026-10-20"),
            ],
            None,
        )
        .unwrap();
    let got = store
        .occurrences(&week_of_19_oct(), Tz::Europe__London)
        .unwrap();
    let ids: Vec<_> = got.iter().map(|o| o.instance_id.as_str()).collect();
    assert_eq!(ids, ["ad", "m_20261019T090000Z", "a", "b"]);
}

fn all_day_on(date: &str) -> Item<EventFields> {
    let next = (NaiveDate::parse_from_str(date, "%Y-%m-%d").unwrap() + chrono::TimeDelta::days(1))
        .format("%Y-%m-%d")
        .to_string();
    ev(json!({"id": "ad", "summary": "All day", "start": {"date": date}, "end": {"date": next}}))
}

#[test]
fn all_day_event_respects_display_zone() {
    let mut store = store_with("acc", visible());
    store
        .apply_events_page("acc", "cal", &[all_day_on("2026-10-20")], None)
        .unwrap();
    for tz in [Tz::Pacific__Honolulu, Tz::Pacific__Tongatapu] {
        let on_day = store
            .occurrences(&local_days(d(2026, 10, 20), d(2026, 10, 21), tz), tz)
            .unwrap();
        let before = store
            .occurrences(&local_days(d(2026, 10, 19), d(2026, 10, 20), tz), tz)
            .unwrap();
        let after = store
            .occurrences(&local_days(d(2026, 10, 21), d(2026, 10, 22), tz), tz)
            .unwrap();
        assert_eq!(
            (on_day.len(), before.len(), after.len()),
            (1, 0, 0),
            "zone {tz}"
        );
    }
}

#[test]
fn all_day_event_on_skipped_midnight_lands_on_its_day() {
    let tz = Tz::America__Santiago;
    let mut store = store_with("acc", visible());
    store
        .apply_events_page("acc", "cal", &[all_day_on("2026-09-06")], None)
        .unwrap();
    assert_eq!(
        store
            .occurrences(&local_days(d(2026, 9, 6), d(2026, 9, 7), tz), tz)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        store
            .occurrences(&local_days(d(2026, 9, 5), d(2026, 9, 6), tz), tz)
            .unwrap()
            .len(),
        0
    );
}

#[test]
fn same_event_in_two_accounts_appears_twice() {
    let mut store = store_with("work", visible());
    add(&mut store, "home", visible());
    let shared = json!({"id": "x", "iCalUID": "x@google.com", "summary": "Shared",
        "start": {"dateTime": "2026-10-20T09:00:00Z"}, "end": {"dateTime": "2026-10-20T10:00:00Z"}});
    store
        .apply_events_page("work", "cal", &[ev(shared.clone())], None)
        .unwrap();
    store
        .apply_events_page("home", "cal", &[ev(shared)], None)
        .unwrap();
    let got = store.occurrences(&week_of_19_oct(), Tz::UTC).unwrap();
    let accounts: Vec<_> = got.iter().map(|o| o.account_id.as_str()).collect();
    assert_eq!(got.len(), 2);
    assert!(accounts.contains(&"work") && accounts.contains(&"home"));
}

#[test]
fn local_visibility_overrides_selected_but_not_hidden() {
    let mut store = store_with("acc", json!({"id": "off", "selected": false}));
    add(&mut store, "acc", json!({"id": "on", "selected": true}));
    add(
        &mut store,
        "acc",
        json!({"id": "hid", "selected": true, "hidden": true}),
    );
    for cal in ["off", "on", "hid"] {
        let e = json!({"id": cal, "start": {"dateTime": "2026-10-20T09:00:00Z"}, "end": {"dateTime": "2026-10-20T10:00:00Z"}});
        store.apply_events_page("acc", cal, &[ev(e)], None).unwrap();
    }
    let shown = |store: &Store| -> Vec<String> {
        let mut ids: Vec<_> = store
            .occurrences(&week_of_19_oct(), Tz::UTC)
            .unwrap()
            .into_iter()
            .map(|o| o.calendar_id)
            .collect();
        ids.sort();
        ids
    };
    assert_eq!(shown(&store), ["on"]);

    let changes = store
        .set_calendar_visible("acc", "off", Some(true))
        .unwrap();
    assert!(changes.everything);
    store
        .set_calendar_visible("acc", "on", Some(false))
        .unwrap();
    store
        .set_calendar_visible("acc", "hid", Some(true))
        .unwrap();
    assert_eq!(shown(&store), ["off"]);
    let visible: Vec<_> = store
        .calendars(None)
        .unwrap()
        .into_iter()
        .map(|c| (c.calendar_id, c.visible))
        .collect();
    assert!(visible.contains(&("off".into(), true)));
    assert!(visible.contains(&("on".into(), false)));
    assert!(visible.contains(&("hid".into(), false)));

    // A later sync page keeps the local choice.
    add(&mut store, "acc", json!({"id": "on", "selected": true}));
    assert_eq!(shown(&store), ["off"]);

    // `None` follows Google again.
    store.set_calendar_visible("acc", "on", None).unwrap();
    store.set_calendar_visible("acc", "off", None).unwrap();
    assert_eq!(shown(&store), ["on"]);

    assert!(
        store
            .set_calendar_visible("acc", "missing", Some(true))
            .unwrap()
            .is_empty()
    );
}

/// Reading a day looks only at the changed instances near it. Whatever was
/// done to them, a day holds what a read of the whole time has on it.
#[test]
fn each_day_agrees_with_a_read_of_the_whole_time() {
    let timed = |date: &str, hour: u32| json!({"dateTime": format!("{date}T{hour:02}:00:00Z")});
    let series = |id: &str, start: serde_json::Value, end: serde_json::Value, rule: &str| {
        ev(json!({"id": id, "summary": id, "start": start, "end": end, "recurrence": [rule]}))
    };
    let change = |of: &str, n: u32, was: serde_json::Value, to: Option<_>| {
        let mut e =
            json!({"id": format!("{of}_{n}"), "recurringEventId": of, "originalStartTime": was});
        match to {
            Some((start, end)) => {
                (e["start"], e["end"]) = (start, end);
                e["summary"] = json!("Moved");
            }
            None => e["status"] = json!("cancelled"),
        }
        ev(e)
    };
    let on = |date: &str| json!({"date": date});
    let events = [
        series(
            "night",
            timed("2026-10-01", 22),
            timed("2026-10-02", 2),
            "RRULE:FREQ=DAILY",
        ),
        // Far ahead, far back, by an hour, made days long, and cancelled.
        change(
            "night",
            1,
            timed("2026-10-05", 22),
            Some((timed("2026-11-10", 9), timed("2026-11-10", 10))),
        ),
        change(
            "night",
            2,
            timed("2026-11-05", 22),
            Some((timed("2026-10-08", 9), timed("2026-10-08", 10))),
        ),
        change(
            "night",
            3,
            timed("2026-10-12", 22),
            Some((timed("2026-10-12", 23), timed("2026-10-13", 3))),
        ),
        change(
            "night",
            4,
            timed("2026-10-15", 22),
            Some((timed("2026-10-15", 22), timed("2026-10-19", 2))),
        ),
        change("night", 5, timed("2026-10-20", 22), None),
        // Five whole days, every other week.
        series(
            "trip",
            on("2026-10-05"),
            on("2026-10-10"),
            "RRULE:FREQ=WEEKLY;INTERVAL=2",
        ),
        change("trip", 1, on("2026-10-19"), None),
        change(
            "trip",
            2,
            on("2026-11-02"),
            Some((on("2026-10-28"), on("2026-10-30"))),
        ),
    ];
    let mut store = store_with("acc", visible());
    store
        .apply_events_page("acc", "cal", &events, None)
        .unwrap();
    for tz in [Tz::UTC, Tz::Pacific__Kiritimati, Tz::Pacific__Pago_Pago] {
        let whole = store
            .occurrences(&local_days(d(2026, 9, 1), d(2027, 1, 1), tz), tz)
            .unwrap();
        assert_eq!(whole.iter().filter(|o| o.event_id.contains('_')).count(), 5);
        for date in d(2026, 9, 28).iter_days().take(60) {
            let day = local_days(date, date.succ_opt().unwrap(), tz);
            let expected: Vec<Occurrence> = whole
                .iter()
                .filter(|o| {
                    display_instant(&o.start, tz) < day.end
                        && display_instant(&o.end, tz) > day.start
                })
                .cloned()
                .collect();
            assert_eq!(
                store.occurrences(&day, tz).unwrap(),
                expected,
                "{date} {tz}"
            );
        }
    }
}
