//! takt's series writes against what Google did for the same edits: the web
//! UI's (`tests/fixtures/web`) and, where Google does the work by itself,
//! what it did with takt-style API calls (`tests/fixtures/api`). Both are
//! described in the README beside them.

use chrono::{TimeDelta, Weekday};
use chrono_tz::Tz;
use serde_json::Value;
use takt::draft::{DraftTime, EventDraft, merge_patch, occurrence_raw};
use takt::rule::{End, Freq, On, Repeat, Rule};
use takt::series::{Edit, Occurrence, Scope, SeriesOf, end_before, when_of, write};
use takt_recur::{Master, Range};
use takt_sync::{Recreate, WriteOp};

fn load(dir: &str, name: &str) -> Vec<Value> {
    let path = format!(
        "{}/tests/fixtures/{dir}/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let value: Value = serde_json::from_str(&text).unwrap();
    value["events"].as_array().unwrap().clone()
}

fn title(event: &Value) -> &str {
    event["summary"].as_str().unwrap_or_default()
}

fn zone(event: &Value) -> Tz {
    event["start"]["timeZone"]
        .as_str()
        .and_then(|z| z.parse().ok())
        .unwrap_or(chrono_tz::UTC)
}

/// The seeded series whose title starts with `prefix`, as it was before.
fn seeded(dir: &str, prefix: &str) -> Value {
    load(dir, "before")
        .into_iter()
        .find(|e| e["recurrence"].is_array() && title(e).starts_with(prefix))
        .unwrap_or_else(|| panic!("no series {prefix} in {dir}/before.json"))
}

fn by_id(events: &[Value], id: &str) -> Value {
    events
        .iter()
        .find(|e| e["id"] == id)
        .unwrap_or_else(|| panic!("no event {id} in after.json"))
        .clone()
}

/// The `n`th occurrence the rule places (from 1), as the editor sees it,
/// with the series' changed and deleted occurrences as the cache held them.
fn nth(dir: &str, series: &Value, n: usize) -> (SeriesOf, String, Value) {
    let (start, end) = (
        when_of(&series["start"]).unwrap(),
        when_of(&series["end"]).unwrap(),
    );
    let id = series["id"].as_str().unwrap();
    let master = Master {
        id: id.to_owned(),
        start,
        end,
        tz: zone(series),
        recurrence: series["recurrence"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l.as_str().unwrap().to_owned())
            .collect(),
    };
    let range = Range {
        start: start.as_utc(),
        end: start.as_utc() + TimeDelta::weeks(20),
    };
    let occurrence = takt_recur::expand(&master, &[], &range).unwrap()[n - 1].clone();
    let raw = occurrence_raw(
        series,
        &occurrence.instance_id,
        occurrence.start,
        occurrence.end,
    );
    let exceptions = load(dir, "before")
        .into_iter()
        .filter(|row| row["recurringEventId"] == id)
        .collect();
    let of = SeriesOf {
        id: id.to_owned(),
        raw: series.clone(),
        original_start: occurrence.original_start,
        exceptions,
    };
    (of, occurrence.instance_id, raw)
}

fn later(draft: &mut EventDraft, by: TimeDelta) {
    draft.time = match draft.time {
        DraftTime::Timed { start, end, zone } => DraftTime::Timed {
            start: start + by,
            end: end + by,
            zone,
        },
        DraftTime::AllDay { first, last } => DraftTime::AllDay {
            first: first + by,
            last: last + by,
        },
    };
}

/// The write takt builds for an edit of the `n`th occurrence of `prefix`.
fn takt_writes(
    dir: &str,
    prefix: &str,
    n: usize,
    scope: Scope,
    change: impl Fn(&mut EventDraft),
) -> (Value, WriteOp) {
    let series = seeded(dir, prefix);
    let (of, id, raw) = nth(dir, &series, n);
    let display = zone(&series);
    let mut draft = EventDraft::from_raw(&raw, display).unwrap();
    change(&mut draft);
    let edit = Edit {
        series: &of,
        occurrence: Occurrence {
            id: &id,
            etag: None,
            raw: &raw,
        },
        draft: &draft,
        display,
        request_id: "r",
        new_id: "new1",
        move_to: None,
    };
    let op = write(scope, &edit)
        .unwrap()
        .expect("the edit changes something");
    (series, op)
}

/// The series as Google would hold it after an `Update` to it.
fn updated(series: &Value, op: WriteOp) -> Value {
    let WriteOp::Update {
        event_id, patch, ..
    } = op
    else {
        panic!("expected an update, got {op:?}")
    };
    assert_eq!(
        series["id"],
        event_id.as_str(),
        "the write goes to the series"
    );
    let mut merged = series.clone();
    merge_patch(&mut merged, &patch);
    merged
}

fn same_time(ours: &Value, theirs: &Value, what: &str) {
    for side in ["start", "end"] {
        assert_eq!(
            when_of(&ours[side]),
            when_of(&theirs[side]),
            "{what}: {side}"
        );
    }
}

/// Checks an "all events" edit: the series in `after.json` has the title,
/// times and rule takt's patch gives it.
fn all_events_match(dir: &str, prefix: &str, n: usize, change: impl Fn(&mut EventDraft)) {
    let (series, op) = takt_writes(dir, prefix, n, Scope::All, change);
    let ours = updated(&series, op);
    let theirs = by_id(&load(dir, "after"), series["id"].as_str().unwrap());
    assert_eq!(ours["summary"], theirs["summary"], "{prefix}: title");
    same_time(&ours, &theirs, prefix);
    assert_eq!(ours["recurrence"], theirs["recurrence"], "{prefix}: rule");
}

/// The part of an instance ID after the series' ID: the original start.
fn original_of(id: &str) -> &str {
    id.rsplit_once('_').map_or(id, |(_, original)| original)
}

/// What the web did with the changed occurrences of a title-only split: the
/// rows that now belong to `new_id`. Each must be a re-creation of takt's,
/// and takt must make no others.
fn recreations_match(web: &[Value], new_id: &str, recreate: &[Recreate]) {
    let kept: Vec<&Value> = web
        .iter()
        .filter(|row| row["recurringEventId"] == new_id)
        .collect();
    assert_eq!(kept.len(), 3, "the web kept the 6th, 7th and 8th");
    assert_eq!(
        kept.len(),
        recreate.len(),
        "takt makes the changed occurrences the web moved: {recreate:?}"
    );
    for row in kept {
        let original = original_of(row["id"].as_str().unwrap());
        let ours = recreate
            .iter()
            .find(|r| match r {
                Recreate::Patch { id, .. } | Recreate::Delete { id } => original_of(id) == original,
            })
            .unwrap_or_else(|| panic!("no re-creation of {original}"));
        match (row["status"].as_str(), ours) {
            (Some("cancelled"), Recreate::Delete { .. }) => {}
            (Some("cancelled"), other) => panic!("{original}: deleted on the web, {other:?}"),
            (_, Recreate::Patch { patch, .. }) => {
                assert_eq!(patch["summary"], row["summary"], "{original}: title");
                // A moved occurrence keeps its time; one that was not moved
                // needs no time in the patch.
                let slot = when_of(&row["originalStartTime"]);
                match when_of(&patch["start"]) {
                    Some(start) => assert_eq!(Some(start), when_of(&row["start"]), "{original}"),
                    None => assert_eq!(slot, when_of(&row["start"]), "{original}"),
                }
            }
            (_, other) => panic!("{original}: changed on the web, {other:?}"),
        }
    }
}

/// Checks a "this and following" edit (or the split "all events" makes):
/// the old series ends as Google ended it, and Google's new series has the
/// title, times and rule of takt's. `rekept` says the web re-parented the
/// changed occurrences, which takt makes again.
fn split_matches(
    dir: &str,
    prefix: &str,
    n: usize,
    scope: Scope,
    new_title: Option<&str>,
    rekept: bool,
    change: impl Fn(&mut EventDraft),
) {
    let (series, op) = takt_writes(dir, prefix, n, scope, change);
    let WriteOp::Split {
        series_id,
        shorten,
        body,
        recreate,
        ..
    } = op
    else {
        panic!("expected a split, got {op:?}")
    };
    let after = load(dir, "after");
    let old = by_id(&after, &series_id);
    assert_eq!(
        shorten["recurrence"], old["recurrence"],
        "{prefix}: the old series' rule"
    );
    let new_title = new_title.unwrap_or_else(|| title(&series));
    let new = after
        .iter()
        .find(|e| e["id"] != series["id"] && e["recurrence"].is_array() && title(e) == new_title)
        .unwrap_or_else(|| panic!("{prefix}: no new series titled {new_title:?}"));
    assert_eq!(body["summary"], new["summary"], "{prefix}: title");
    same_time(&body, new, prefix);
    assert_eq!(
        body["recurrence"], new["recurrence"],
        "{prefix}: the new series' rule"
    );
    if dir == "web" {
        // A5: the web's new series is an event of its own.
        assert_ne!(new["iCalUID"], series["iCalUID"], "{prefix}: a new iCalUID");
        if rekept {
            recreations_match(&after, new["id"].as_str().unwrap(), &recreate);
        } else {
            assert_eq!(recreate, vec![], "{prefix}: A8, nothing is kept");
            assert!(
                !after.iter().any(|row| row["recurringEventId"] == new["id"]),
                "{prefix}: the web kept nothing"
            );
        }
    } else {
        // Google dropped them; takt only makes them again after a title
        // change.
        assert_eq!(rekept, !recreate.is_empty(), "{prefix}: re-creations");
    }
}

fn tue_and_thu() -> Repeat {
    Repeat::Simple(Rule {
        freq: Freq::Weekly,
        interval: 1,
        on: On::Weekdays(vec![Weekday::Tue, Weekday::Thu]),
        end: End::Never,
        week_start: Some(Weekday::Sun),
    })
}

fn s01(dir: &str) {
    // A6.
    all_events_match(dir, "S01", 2, |draft| draft.summary = "S01 renamed".into());
}

fn s02(dir: &str) {
    // A7.
    all_events_match(dir, "S02", 3, |draft| later(draft, TimeDelta::hours(1)));
}

fn s03(dir: &str) {
    // A9: moved from a later occurrence, the web splits.
    split_matches(dir, "S03", 3, Scope::All, None, false, |draft| {
        later(draft, TimeDelta::days(1))
    });
}

fn s04(dir: &str) {
    // A8: a title-only split keeps the changed occurrences.
    split_matches(
        dir,
        "S04",
        4,
        Scope::Following,
        Some("S04 renamed"),
        true,
        |draft| draft.summary = "S04 renamed".into(),
    );
}

fn s05(dir: &str) {
    split_matches(dir, "S05", 4, Scope::Following, None, false, |draft| {
        later(draft, TimeDelta::hours(1))
    });
}

fn s06(dir: &str) {
    // A7: the rule changes and the changed occurrences stay.
    all_events_match(dir, "S06", 2, |draft| draft.repeat = tue_and_thu());
}

fn s07(dir: &str) {
    split_matches(dir, "S07", 4, Scope::Following, None, false, |draft| {
        draft.repeat = tue_and_thu()
    });
}

fn s08(dir: &str) {
    let series = seeded(dir, "S08");
    let (of, ..) = nth(dir, &series, 4);
    let op = end_before(&of, zone(&series)).expect("the rule can be ended");
    let ours = updated(&series, op);
    let theirs = by_id(&load(dir, "after"), series["id"].as_str().unwrap());
    assert_eq!(ours["recurrence"], theirs["recurrence"]);
}

fn s09(dir: &str) {
    split_matches(
        dir,
        "S09",
        4,
        Scope::Following,
        Some("S09 renamed"),
        true,
        |draft| draft.summary = "S09 renamed".into(),
    );
}

fn s10(dir: &str) {
    split_matches(dir, "S10", 4, Scope::Following, None, false, |draft| {
        later(draft, TimeDelta::days(1))
    });
}

fn s11(dir: &str) {
    // A10.
    let (series, op) = takt_writes(dir, "S11", 4, Scope::All, |draft| {
        draft.repeat = Repeat::None
    });
    let ours = updated(&series, op);
    let theirs = by_id(&load(dir, "after"), series["id"].as_str().unwrap());
    assert!(ours.get("recurrence").is_none());
    assert!(theirs.get("recurrence").is_none(), "A10: one event is left");
    same_time(&ours, &theirs, "S11");
}

/// One test of each scenario against each fixture set.
macro_rules! scenarios {
    ($($name:ident),*) => {
        mod web {
            $(#[test] fn $name() { super::$name("web") })*
        }
        mod api {
            $(#[test] fn $name() { super::$name("api") })*
        }
    };
}

// The probe made S03 as a shift of the whole series, the design before the
// web was recorded, so its result says nothing about the split takt makes.
scenarios!(s01, s02, s04, s05, s06, s07, s08, s09, s10, s11);

#[test]
fn s03_moving_a_later_occurrence_to_another_day_splits_as_the_web_does() {
    s03("web");
}

#[test]
fn s12_every_rule_the_web_wrote_reads_and_writes_back() {
    let after = load("web", "after");
    let made: Vec<&Value> = after
        .iter()
        .filter(|e| title(e).starts_with("S12") && e["recurrence"].is_array())
        .collect();
    assert_eq!(made.len(), 8, "the S12 events are in after.json");
    for event in made {
        let draft = EventDraft::from_raw(event, zone(event)).unwrap();
        let Repeat::Simple(rule) = &draft.repeat else {
            panic!(
                "{}: {} is not a rule the form shows",
                title(event),
                event["recurrence"]
            )
        };
        assert_eq!(
            Value::from(rule.to_rrule(&draft.time)),
            event["recurrence"][0],
            "{}",
            title(event)
        );
    }
}
