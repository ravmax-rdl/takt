//! One edit of a repeating event, applied to this occurrence, to it and the
//! following ones, or to the whole series. Pure: no GPUI types.

use chrono::{DateTime, Datelike as _, TimeDelta, Utc};
use chrono_tz::Tz;
use serde_json::{Map, Value, json};
use takt_recur::{Master, Range};
use takt_store::When;
use takt_sync::{Recreate, WriteOp};

use crate::draft::{DraftTime, EventDraft, base_of, merge_patch, occurrence_raw};
use crate::rule::{self, End, Repeat, start_date};

/// Which events of a series a change applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    This,
    Following,
    All,
}

/// The series an occurrence belongs to.
#[derive(Debug, Clone, PartialEq)]
pub struct SeriesOf {
    pub id: String,
    /// The series' own JSON, with its etag and rule.
    pub raw: Value,
    /// Where the rule placed the occurrence, which is not where it is now
    /// if it was moved on its own.
    pub original_start: When,
    /// The series' rows of occurrences changed or deleted on their own, as
    /// the cache held them when the edit started. A split that keeps them
    /// makes them again from these (A8).
    pub exceptions: Vec<Value>,
}

/// The occurrence an edit started from: the ID writes to it go to, its etag
/// if it has a row of its own, and the JSON the draft was read from.
#[derive(Debug, Clone, Copy)]
pub struct Occurrence<'a> {
    pub id: &'a str,
    pub etag: Option<&'a str>,
    pub raw: &'a Value,
}

/// What kind of change is being made, for deciding which scopes fit and
/// what each writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Facts {
    /// The start or the end moved.
    pub time_changed: bool,
    /// The start moved to another day.
    pub day_changed: bool,
    pub rule_changed: bool,
    /// The rule was set to "Does not repeat".
    pub no_repeat: bool,
    pub calendar_changed: bool,
    pub reply: bool,
}

/// One edit of an occurrence, before a scope is chosen.
#[derive(Debug, Clone)]
pub struct Edit<'a> {
    pub series: &'a SeriesOf,
    pub occurrence: Occurrence<'a>,
    /// The occurrence as edited.
    pub draft: &'a EventDraft,
    pub display: Tz,
    /// Names a new Meet link request, if the edit makes one.
    pub request_id: &'a str,
    /// The ID of the series a split creates.
    pub new_id: &'a str,
    /// Move the series to this calendar; only with [`Scope::All`].
    pub move_to: Option<String>,
}

const NO_TIME: &str = "This event has no time takt can read.";
const CANNOT_END: &str = "takt cannot end this repeat rule. Change it in Google Calendar.";
const MOVE_AND_SPLIT: &str = "takt cannot move a repeating event to another day and to another calendar at once. Save one change, then the other.";

const BOTH_RESET: &str =
    "\"This and following\" and \"All events\" reset the occurrences you changed on their own.";
const FOLLOWING_RESETS: &str =
    "\"This and following\" resets the later occurrences you changed on their own.";
const ALL_RESETS: &str = "\"All events\" resets the occurrences you changed on their own.";

/// What a new series does not take over from the one it was split from.
const IDENTITY: [&str; 13] = [
    "id",
    "etag",
    "kind",
    "iCalUID",
    "htmlLink",
    "created",
    "updated",
    "creator",
    "organizer",
    "sequence",
    "hangoutLink",
    "recurringEventId",
    "originalStartTime",
];

/// Keys of an occurrence's own row that are not changes made to it.
const NOT_CHANGES: [&str; 4] = ["status", "recurrence", "start", "end"];

/// A `start`, `end` or `originalStartTime` object as a [`When`].
pub fn when_of(side: &Value) -> Option<When> {
    if let Some(day) = side["date"].as_str().and_then(|d| d.parse().ok()) {
        return Some(When::Date(day));
    }
    DateTime::parse_from_rfc3339(side["dateTime"].as_str()?)
        .ok()
        .map(|at| When::At(at.with_timezone(&Utc)))
}

/// The account is a guest of this event: changes other than its reply stay
/// in its own copy.
pub fn is_guest_copy(raw: &Value) -> bool {
    raw["attendees"].is_array() && raw["organizer"]["self"].as_bool() != Some(true)
}

fn lines_of(raw: &Value) -> Vec<String> {
    raw["recurrence"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|line| line.as_str().map(str::to_owned))
        .collect()
}

fn zone_of(raw: &Value, display: Tz) -> Tz {
    raw["start"]["timeZone"]
        .as_str()
        .and_then(|zone| zone.parse().ok())
        .unwrap_or(display)
}

fn etag_of(raw: &Value) -> Option<String> {
    raw["etag"].as_str().map(str::to_owned)
}

fn is_empty(patch: &Value) -> bool {
    patch.as_object().is_none_or(Map::is_empty)
}

/// The occurrence is the series' first, so "this and following" would be
/// "all events".
fn is_first(series: &SeriesOf) -> bool {
    when_of(&series.raw["start"]) == Some(series.original_start)
}

/// "All events" from a later occurrence moved to another day splits the
/// series at that occurrence, as the web does (A9). "Does not repeat" does
/// not: it leaves one event (A10).
fn all_splits(series: &SeriesOf, facts: Facts) -> bool {
    facts.day_changed && !facts.no_repeat && !is_first(series)
}

/// What changed between the occurrence as it was and as edited.
pub fn facts(occurrence: &Value, draft: &EventDraft, display: Tz) -> Facts {
    let Some(before) = EventDraft::from_raw(occurrence, display) else {
        return Facts::default();
    };
    Facts {
        time_changed: before.time != draft.time,
        day_changed: start_date(&before.time) != start_date(&draft.time),
        rule_changed: before.repeat != draft.repeat,
        no_repeat: before.repeat != Repeat::None && draft.repeat == Repeat::None,
        ..Facts::default()
    }
}

/// The scopes that fit a change, in the order they are listed.
pub fn scopes(series: &SeriesOf, facts: Facts) -> Vec<Scope> {
    let can_end = rule::shortened(
        &lines_of(&series.raw),
        series.original_start,
        chrono_tz::UTC,
    )
    .is_some();
    let guest = is_guest_copy(&series.raw);
    let this = !facts.rule_changed && !facts.calendar_changed;
    let following =
        !facts.calendar_changed && !facts.reply && !is_first(series) && can_end && !guest;
    // A split for "all events" needs what "this and following" needs.
    let all = !all_splits(series, facts) || (can_end && !guest);
    [
        (this, Scope::This),
        (following, Scope::Following),
        (all, Scope::All),
    ]
    .into_iter()
    .filter_map(|(offered, scope)| offered.then_some(scope))
    .collect()
}

/// What to tell the user the offered scopes do to occurrences they changed
/// on their own: a split resets them unless it changes neither time, day
/// nor rule (A8); "all events" resets them when it changes the time or the
/// day or ends the repeat (A7, A9, A10).
pub fn note(facts: Facts, offered: &[Scope]) -> Option<&'static str> {
    if facts.reply {
        return None;
    }
    let following =
        offered.contains(&Scope::Following) && (facts.time_changed || facts.rule_changed);
    let all = offered.contains(&Scope::All) && (facts.time_changed || facts.no_repeat);
    match (following, all) {
        (true, true) => Some(BOTH_RESET),
        (true, false) => Some(FOLLOWING_RESETS),
        (false, true) => Some(ALL_RESETS),
        (false, false) => None,
    }
}

/// The write for one edit with the chosen scope. `None` when nothing changed.
pub fn write(scope: Scope, edit: &Edit) -> Result<Option<WriteOp>, String> {
    let (series, occurrence) = (edit.series, edit.occurrence);
    let own = edit
        .draft
        .patch(occurrence.raw, edit.display, edit.request_id);
    let facts = facts(occurrence.raw, edit.draft, edit.display);
    match scope {
        Scope::This => Ok((!is_empty(&own)).then(|| WriteOp::Update {
            event_id: occurrence.id.to_owned(),
            etag: occurrence.etag.map(str::to_owned),
            base: base_of(occurrence.raw, &own),
            patch: own,
            move_to: None,
        })),
        Scope::All if all_splits(series, facts) => {
            if edit.move_to.is_some() {
                return Err(MOVE_AND_SPLIT.into());
            }
            split(edit, own, facts).map(Some)
        }
        Scope::All => {
            let patch = all_patch(edit, own)?;
            if is_empty(&patch) && edit.move_to.is_none() {
                return Ok(None);
            }
            Ok(Some(WriteOp::Update {
                event_id: series.id.clone(),
                etag: etag_of(&series.raw),
                base: base_of(&series.raw, &patch),
                patch,
                move_to: edit.move_to.clone(),
            }))
        }
        Scope::Following => {
            if is_empty(&own) && !facts.rule_changed {
                return Ok(None);
            }
            split(edit, own, facts).map(Some)
        }
    }
}

/// The series' time after its occurrence moved from `before` to `after`:
/// its first day moves by as many days, and it takes the new time of day,
/// zone and length.
fn shifted(series: DraftTime, before: DraftTime, after: DraftTime) -> DraftTime {
    let first = start_date(&series) + (start_date(&after) - start_date(&before));
    match after {
        DraftTime::AllDay { first: from, last } => DraftTime::AllDay {
            first,
            last: first + (last - from),
        },
        DraftTime::Timed { start, end, zone } => {
            let moved = first.and_time(start.time());
            DraftTime::Timed {
                start: moved,
                end: moved + (end - start),
                zone,
            }
        }
    }
}

/// The patch for the whole series: the fields changed on the occurrence,
/// and the series' own time and rule changed the same way.
fn all_patch(edit: &Edit, own: Value) -> Result<Value, String> {
    let (series, draft) = (edit.series, edit.draft);
    let before = EventDraft::from_raw(edit.occurrence.raw, edit.display).ok_or(NO_TIME)?;
    let mut whole = EventDraft::from_raw(&series.raw, edit.display).ok_or(NO_TIME)?;
    if draft.repeat == Repeat::None && before.repeat != Repeat::None {
        // One event is left, where the edited occurrence is.
        whole.time = draft.time;
        whole.repeat = Repeat::None;
    } else {
        if draft.time != before.time {
            whole.time = shifted(whole.time, before.time, draft.time);
        }
        if draft.repeat != before.repeat {
            whole.repeat = draft.repeat.clone();
        } else if let Repeat::Simple(rule) = &whole.repeat {
            whole.repeat = Repeat::Simple(rule::moved_weekday(
                rule,
                start_date(&before.time).weekday(),
                start_date(&draft.time).weekday(),
            ));
        }
    }
    let mut patch = match own {
        Value::Object(fields) => fields,
        _ => Map::new(),
    };
    // The occurrence's own times are not the series'.
    patch.remove("start");
    patch.remove("end");
    if let Value::Object(when) = whole.patch(&series.raw, edit.display, "") {
        patch.extend(when);
    }
    Ok(Value::Object(patch))
}

/// The series as `takt_recur` takes it.
fn master_of(series: &SeriesOf, display: Tz) -> Result<Master, String> {
    let raw = &series.raw;
    let (Some(start), Some(end)) = (when_of(&raw["start"]), when_of(&raw["end"])) else {
        return Err(NO_TIME.into());
    };
    Ok(Master {
        id: series.id.clone(),
        start,
        end,
        tz: zone_of(raw, display),
        recurrence: lines_of(raw),
    })
}

/// The original starts the series' rule gives, from its first up to and
/// including `last`.
fn starts_until(master: &Master, last: When) -> Result<Vec<When>, String> {
    let range = Range {
        start: master.start.as_utc(),
        end: last.as_utc() + TimeDelta::seconds(1),
    };
    let given = takt_recur::expand(master, &[], &range).map_err(|error| error.to_string())?;
    Ok(given
        .into_iter()
        .map(|o| o.original_start)
        .filter(|start| start.as_utc() <= last.as_utc())
        .collect())
}

/// How many occurrences the rule places before this one. A skipped date
/// (`EXDATE`) still counts towards `COUNT`, so those are not left out.
fn occurrences_before(series: &SeriesOf, display: Tz) -> Result<u32, String> {
    let mut master = master_of(series, display)?;
    master
        .recurrence
        .retain(|line| rule::line_name(line) != "EXDATE");
    let before = starts_until(&master, series.original_start)?
        .into_iter()
        .filter(|start| start.as_utc() < series.original_start.as_utc())
        .count();
    Ok(u32::try_from(before).unwrap_or(u32::MAX))
}

/// The `recurrence` of the series a split creates; `null` for none (A4): a
/// changed rule as entered; otherwise the old rule, with the old `COUNT`
/// whole when the day changed, and what is left of it when not.
fn rule_after_split(edit: &Edit, before: &EventDraft, facts: Facts) -> Result<Value, String> {
    let (series, draft) = (edit.series, edit.draft);
    let old = &series.raw["recurrence"];
    match &draft.repeat {
        Repeat::None => Ok(Value::Null),
        Repeat::Simple(rule) if facts.rule_changed => {
            Ok(Repeat::Simple(rule.clone()).lines(&draft.time, old))
        }
        Repeat::Simple(rule) => {
            let mut rule = rule::moved_weekday(
                rule,
                start_date(&before.time).weekday(),
                start_date(&draft.time).weekday(),
            );
            if !facts.day_changed
                && let End::Count(total) = rule.end
            {
                let left = total.saturating_sub(occurrences_before(series, edit.display)?);
                rule.end = End::Count(left.max(1));
            }
            Ok(Repeat::Simple(rule).lines(&draft.time, old))
        }
        Repeat::Other => {
            let lines = lines_of(&series.raw);
            Ok(match rule::count_of(&lines) {
                Some(total) if !facts.day_changed => {
                    let left = total.saturating_sub(occurrences_before(series, edit.display)?);
                    json!(rule::with_count(&lines, left.max(1)))
                }
                _ => old.clone(),
            })
        }
    }
}

/// What an occurrence's own `row` has other than what its series gives it
/// at that `slot`, as a patch: its own values, `null` where it dropped one,
/// and both times when either moved.
fn differences(slot: &Value, row: &Value) -> Map<String, Value> {
    let mut patch = Map::new();
    let (Some(given), Some(own)) = (slot.as_object(), row.as_object()) else {
        return patch;
    };
    for key in given.keys().chain(own.keys()) {
        if IDENTITY.contains(&key.as_str()) || NOT_CHANGES.contains(&key.as_str()) {
            continue;
        }
        let value = own.get(key).unwrap_or(&Value::Null);
        if given.get(key).unwrap_or(&Value::Null) != value {
            patch.insert(key.clone(), value.clone());
        }
    }
    if when_of(&slot["start"]) != when_of(&row["start"])
        || when_of(&slot["end"]) != when_of(&row["end"])
    {
        patch.insert("start".into(), row["start"].clone());
        patch.insert("end".into(), row["end"].clone());
    }
    patch
}

/// The occurrences changed on their own after the split point, made again
/// on the new series (A8), in the order of their original starts: a deleted
/// one is deleted there; a changed one gets what it differs from its series
/// in, with the split's own `changes` over that, so a new title replaces an
/// occurrence's own. A row whose original start the old rule no longer
/// gives has no instance to make again and is left out.
fn recreated(edit: &Edit, changes: &Value) -> Result<Vec<Recreate>, String> {
    let series = edit.series;
    let split_at = series.original_start.as_utc();
    let mut rows: Vec<(When, &Value)> = series
        .exceptions
        .iter()
        .filter_map(|row| Some((when_of(&row["originalStartTime"])?, row)))
        .filter(|(original, _)| original.as_utc() > split_at)
        .collect();
    rows.sort_by_key(|(original, _)| original.as_utc());
    let Some(&(last, _)) = rows.last() else {
        return Ok(Vec::new());
    };
    let master = master_of(series, edit.display)?;
    let given = starts_until(&master, last)?;
    let length = master.end.as_utc() - master.start.as_utc();
    let mut out = Vec::new();
    for (original, row) in rows {
        if !given.contains(&original) {
            continue;
        }
        let id = takt_recur::instance_id(edit.new_id, &original);
        if row["status"] == "cancelled" {
            out.push(Recreate::Delete { id });
            continue;
        }
        let end = match original {
            When::At(at) => When::At(at + length),
            When::Date(day) => When::Date(day + length),
        };
        let slot = occurrence_raw(&series.raw, &id, original, end);
        let mut patch = differences(&slot, row);
        if let Some(changes) = changes.as_object() {
            patch.extend(
                changes
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone())),
            );
        }
        if !patch.is_empty() {
            out.push(Recreate::Patch {
                id,
                patch: Value::Object(patch),
            });
        }
    }
    Ok(out)
}

fn split(edit: &Edit, own: Value, facts: Facts) -> Result<WriteOp, String> {
    let (series, draft) = (edit.series, edit.draft);
    let before = EventDraft::from_raw(edit.occurrence.raw, edit.display).ok_or(NO_TIME)?;
    let shortened = rule::shortened(
        &lines_of(&series.raw),
        series.original_start,
        zone_of(&series.raw, edit.display),
    )
    .ok_or(CANNOT_END)?;

    let mut fields = match own {
        Value::Object(fields) => fields,
        _ => Map::new(),
    };
    // The new series starts at the occurrence's time, set below.
    fields.remove("start");
    fields.remove("end");
    let changes = Value::Object(fields);
    let mut body = series.raw.clone();
    merge_patch(&mut body, &changes);
    let (start, end) = draft.sides();
    let recurrence = rule_after_split(edit, &before, facts)?;
    // With the same time, day and rule, the new series' occurrences fall on
    // the old series' original starts, and the web keeps the changed ones
    // there (A8). Google drops them, so they are made again.
    let recreate = if facts.time_changed
        || facts.rule_changed
        || when_of(&start) != Some(series.original_start)
    {
        Vec::new()
    } else {
        recreated(edit, &changes)?
    };
    if let Some(fields) = body.as_object_mut() {
        for key in IDENTITY {
            fields.remove(key);
        }
        fields.insert("id".into(), edit.new_id.into());
        fields.insert("start".into(), start);
        fields.insert("end".into(), end);
        if recurrence.is_null() {
            fields.remove("recurrence");
        } else {
            fields.insert("recurrence".into(), recurrence);
        }
    }
    Ok(WriteOp::Split {
        series_id: series.id.clone(),
        etag: etag_of(&series.raw),
        shorten: json!({"recurrence": shortened}),
        body,
        recreate,
    })
}

/// "Delete this and following events": the series ends before this
/// occurrence. `None` when the rule cannot be ended by editing its line.
pub fn end_before(series: &SeriesOf, display: Tz) -> Option<WriteOp> {
    let shortened = rule::shortened(
        &lines_of(&series.raw),
        series.original_start,
        zone_of(&series.raw, display),
    )?;
    let patch = json!({"recurrence": shortened});
    Some(WriteOp::Update {
        event_id: series.id.clone(),
        etag: etag_of(&series.raw),
        base: base_of(&series.raw, &patch),
        patch,
        move_to: None,
    })
}

/// "Delete all events".
pub fn delete_all(series: &SeriesOf) -> WriteOp {
    WriteOp::Delete {
        event_id: series.id.clone(),
        instance: None,
    }
}

#[cfg(test)]
mod tests {
    use chrono::{TimeDelta, TimeZone as _, Utc, Weekday};
    use serde_json::{Value, json};
    use takt_store::When;
    use takt_sync::{Recreate, WriteOp};

    use super::*;
    use crate::draft::{DraftTime, EventDraft, exception_raw, occurrence_raw};
    use crate::rule::{End, Freq, On, Repeat, Rule};

    const UTC: chrono_tz::Tz = chrono_tz::UTC;
    const RULE: &str = "RRULE:FREQ=WEEKLY;COUNT=10;BYDAY=TU";

    /// Lunch, Tuesdays 12:00 to 13:00 UTC, ten times from 6 Oct 2026.
    fn lunch() -> Value {
        json!({
            "id": "s", "etag": "\"1\"", "iCalUID": "s@google.com", "summary": "Lunch",
            "organizer": {"email": "me@example.com", "self": true},
            "start": {"dateTime": "2026-10-06T12:00:00Z", "timeZone": "UTC"},
            "end": {"dateTime": "2026-10-06T13:00:00Z", "timeZone": "UTC"},
            "recurrence": [RULE]
        })
    }

    /// The start of the `n`th occurrence, counting from 1.
    fn start_of(n: i64) -> chrono::DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 10, 6, 12, 0, 0).unwrap() + TimeDelta::weeks(n - 1)
    }

    /// The `n`th occurrence of `raw` as the editor sees it. The series has
    /// no occurrences changed on their own.
    fn nth(raw: &Value, n: i64) -> (SeriesOf, String, Value) {
        let start = When::At(start_of(n));
        let end = When::At(start_of(n) + TimeDelta::hours(1));
        let id = takt_recur::instance_id("s", &start);
        let series = SeriesOf {
            id: "s".into(),
            raw: raw.clone(),
            original_start: start,
            exceptions: Vec::new(),
        };
        let occurrence = occurrence_raw(raw, &id, start, end);
        (series, id, occurrence)
    }

    /// Lunch's own row for its `n`th occurrence, as Google keeps one once the
    /// occurrence is changed on its own; `change` makes the change.
    fn exception(n: i64, change: impl FnOnce(&mut Value)) -> Value {
        let start = When::At(start_of(n));
        let end = When::At(start_of(n) + TimeDelta::hours(1));
        let mut row = occurrence_raw(&lunch(), &takt_recur::instance_id("s", &start), start, end);
        row["recurringEventId"] = "s".into();
        row["etag"] = "\"9\"".into();
        if let Some(fields) = row.as_object_mut() {
            fields.remove("recurrence");
        }
        change(&mut row);
        row
    }

    /// The recording's seed (`fixtures/web/README.md`): the 6th occurrence
    /// moved an hour later, the 7th deleted, the 8th retitled. And the 2nd
    /// retitled, which a split at the 4th leaves with the old series.
    fn changed_rows() -> Vec<Value> {
        vec![
            exception(2, |row| row["summary"] = "Lunch (2nd)".into()),
            exception(6, |row| {
                row["start"]["dateTime"] = "2026-11-10T13:00:00Z".into();
                row["end"]["dateTime"] = "2026-11-10T14:00:00Z".into();
            }),
            exception(7, |row| row["status"] = "cancelled".into()),
            exception(8, |row| row["summary"] = "Lunch (8th)".into()),
        ]
    }

    fn draft_of(occurrence: &Value) -> EventDraft {
        EventDraft::from_raw(occurrence, UTC).unwrap()
    }

    fn later(draft: &mut EventDraft, by: TimeDelta) {
        let DraftTime::Timed { start, end, zone } = draft.time else {
            panic!("a timed event")
        };
        draft.time = DraftTime::Timed {
            start: start + by,
            end: end + by,
            zone,
        };
    }

    fn edit<'a>(
        series: &'a SeriesOf,
        id: &'a str,
        occurrence: &'a Value,
        draft: &'a EventDraft,
    ) -> Edit<'a> {
        Edit {
            series,
            occurrence: Occurrence {
                id,
                etag: None,
                raw: occurrence,
            },
            draft,
            display: UTC,
            request_id: "r",
            new_id: "new1",
            move_to: None,
        }
    }

    fn run(
        scope: Scope,
        series: &SeriesOf,
        id: &str,
        occurrence: &Value,
        draft: &EventDraft,
    ) -> Option<WriteOp> {
        write(scope, &edit(series, id, occurrence, draft)).unwrap()
    }

    fn update(op: Option<WriteOp>) -> (String, Option<String>, Value, Value) {
        match op {
            Some(WriteOp::Update {
                event_id,
                etag,
                patch,
                base,
                move_to: None,
            }) => (event_id, etag, patch, base),
            other => panic!("expected an update, got {other:?}"),
        }
    }

    fn split(op: Option<WriteOp>) -> (Value, Value, Vec<Recreate>) {
        match op {
            Some(WriteOp::Split {
                series_id,
                etag,
                shorten,
                body,
                recreate,
            }) => {
                assert_eq!((series_id.as_str(), etag.as_deref()), ("s", Some("\"1\"")));
                (shorten, body, recreate)
            }
            other => panic!("expected a split, got {other:?}"),
        }
    }

    #[test]
    fn the_scopes_offered_depend_on_the_change() {
        use Scope::{All, Following, This};
        let (fourth, ..) = nth(&lunch(), 4);
        let offered = |facts: Facts| scopes(&fourth, facts);
        assert_eq!(offered(Facts::default()), [This, Following, All]);
        assert_eq!(
            offered(Facts {
                rule_changed: true,
                ..Facts::default()
            }),
            [Following, All]
        );
        assert_eq!(
            offered(Facts {
                calendar_changed: true,
                ..Facts::default()
            }),
            [All]
        );
        assert_eq!(
            offered(Facts {
                reply: true,
                ..Facts::default()
            }),
            [This, All]
        );
        let moved = Facts {
            time_changed: true,
            day_changed: true,
            ..Facts::default()
        };
        assert_eq!(offered(moved), [This, Following, All]);

        let (first, ..) = nth(&lunch(), 1);
        assert_eq!(scopes(&first, Facts::default()), [This, All]);
        assert_eq!(scopes(&first, moved), [This, All]);

        let mut extra = lunch();
        extra["recurrence"] = json!([RULE, "RDATE;VALUE=DATE:20261224"]);
        assert_eq!(scopes(&nth(&extra, 4).0, Facts::default()), [This, All]);
        // "All events" from a later occurrence moved to another day is a
        // split (A9), which needs a rule that can be ended...
        assert_eq!(scopes(&nth(&extra, 4).0, moved), [This]);

        let mut invited = lunch();
        invited["organizer"] = json!({"email": "sam@example.com"});
        invited["attendees"] = json!([{"email": "me@example.com", "self": true}]);
        assert_eq!(scopes(&nth(&invited, 4).0, Facts::default()), [This, All]);
        // ... and the account to organize the event.
        assert_eq!(scopes(&nth(&invited, 4).0, moved), [This]);
        assert_eq!(scopes(&nth(&invited, 1).0, moved), [This, All]);
    }

    #[test]
    fn the_facts_are_read_off_the_draft() {
        let (_, _, occurrence) = nth(&lunch(), 4);
        let mut draft = draft_of(&occurrence);
        assert_eq!(facts(&occurrence, &draft, UTC), Facts::default());
        later(&mut draft, TimeDelta::hours(1));
        assert_eq!(
            facts(&occurrence, &draft, UTC),
            Facts {
                time_changed: true,
                ..Facts::default()
            }
        );
        later(&mut draft, TimeDelta::days(1));
        // Another day is a change of time and day, not of the rule.
        assert_eq!(
            facts(&occurrence, &draft, UTC),
            Facts {
                time_changed: true,
                day_changed: true,
                ..Facts::default()
            }
        );
        draft.repeat = Repeat::None;
        let ended = facts(&occurrence, &draft, UTC);
        assert!(ended.rule_changed && ended.no_repeat, "{ended:?}");
    }

    #[test]
    fn nothing_changed_sends_nothing() {
        let (series, id, occurrence) = nth(&lunch(), 4);
        let draft = draft_of(&occurrence);
        for scope in [Scope::This, Scope::Following, Scope::All] {
            assert_eq!(run(scope, &series, &id, &occurrence, &draft), None);
        }
    }

    #[test]
    fn this_event_patches_the_occurrence() {
        let (series, id, occurrence) = nth(&lunch(), 4);
        let mut draft = draft_of(&occurrence);
        draft.summary = "Brunch".into();
        let (event_id, etag, patch, base) =
            update(run(Scope::This, &series, &id, &occurrence, &draft));
        assert_eq!(event_id, "s_20261027T120000Z");
        assert_eq!(etag, None);
        assert_eq!(patch, json!({"summary": "Brunch"}));
        assert_eq!(base, json!({"summary": "Lunch"}));
    }

    #[test]
    fn all_events_renames_the_series() {
        // Google gives the new title to the changed occurrences itself (A6).
        let (series, id, occurrence) = nth(&lunch(), 4);
        let mut draft = draft_of(&occurrence);
        draft.summary = "Brunch".into();
        let (event_id, etag, patch, base) =
            update(run(Scope::All, &series, &id, &occurrence, &draft));
        assert_eq!((event_id.as_str(), etag.as_deref()), ("s", Some("\"1\"")));
        assert_eq!(patch, json!({"summary": "Brunch"}));
        assert_eq!(base, json!({"summary": "Lunch"}));
    }

    #[test]
    fn all_events_shifts_the_series_by_what_the_occurrence_moved() {
        let (series, id, occurrence) = nth(&lunch(), 3);
        let mut draft = draft_of(&occurrence);
        later(&mut draft, TimeDelta::hours(1));
        let (_, _, patch, _) = update(run(Scope::All, &series, &id, &occurrence, &draft));
        // A7: the series still starts on its first day, an hour later.
        assert_eq!(patch["start"]["dateTime"], "2026-10-06T13:00:00Z");
        assert_eq!(patch["end"]["dateTime"], "2026-10-06T14:00:00Z");
        assert!(patch.get("recurrence").is_none(), "{patch}");
    }

    #[test]
    fn all_events_from_the_first_occurrence_on_another_weekday_moves_the_rule() {
        let (series, id, occurrence) = nth(&lunch(), 1);
        let mut draft = draft_of(&occurrence);
        later(&mut draft, TimeDelta::days(1));
        let (_, _, patch, base) = update(run(Scope::All, &series, &id, &occurrence, &draft));
        assert_eq!(patch["start"]["dateTime"], "2026-10-07T12:00:00Z");
        assert_eq!(
            patch["recurrence"],
            json!(["RRULE:FREQ=WEEKLY;COUNT=10;BYDAY=WE"])
        );
        assert_eq!(base["recurrence"], json!([RULE]));
    }

    #[test]
    fn all_events_with_a_listed_weekday_replaces_that_day() {
        let mut raw = lunch();
        raw["recurrence"] = json!(["RRULE:FREQ=WEEKLY;BYDAY=TU,TH"]);
        let (series, id, occurrence) = nth(&raw, 1);
        let mut draft = draft_of(&occurrence);
        later(&mut draft, TimeDelta::days(1));
        let (_, _, patch, _) = update(run(Scope::All, &series, &id, &occurrence, &draft));
        assert_eq!(patch["start"]["dateTime"], "2026-10-07T12:00:00Z");
        assert_eq!(
            patch["recurrence"],
            json!(["RRULE:FREQ=WEEKLY;BYDAY=WE,TH"])
        );
    }

    #[test]
    fn all_events_moving_a_later_occurrence_to_another_day_splits() {
        // A9, recorded (S03): the third occurrence moved from Tuesday to
        // Wednesday with "All events".
        let (series, id, occurrence) = nth(&lunch(), 3);
        let mut draft = draft_of(&occurrence);
        later(&mut draft, TimeDelta::days(1));
        let (shorten, body, recreate) = split(run(Scope::All, &series, &id, &occurrence, &draft));
        assert_eq!(
            shorten,
            json!({"recurrence": ["RRULE:FREQ=WEEKLY;UNTIL=20261019T235959Z;BYDAY=TU"]})
        );
        assert_eq!(body["id"], "new1");
        assert_eq!(body["summary"], "Lunch");
        assert_eq!(body["start"]["dateTime"], "2026-10-21T12:00:00Z");
        assert_eq!(
            body["recurrence"],
            json!(["RRULE:FREQ=WEEKLY;COUNT=10;BYDAY=WE"])
        );
        assert!(recreate.is_empty());

        // A split cannot also move the series to another calendar.
        let mut moving = edit(&series, &id, &occurrence, &draft);
        moving.move_to = Some("work".into());
        assert!(write(Scope::All, &moving).is_err());
    }

    #[test]
    fn all_events_takes_a_new_rule() {
        // A7, recorded (S06): the custom form's Tuesday and Thursday.
        let (series, id, occurrence) = nth(&lunch(), 2);
        let mut draft = draft_of(&occurrence);
        draft.repeat = Repeat::Simple(Rule {
            freq: Freq::Weekly,
            interval: 1,
            on: On::Weekdays(vec![Weekday::Tue, Weekday::Thu]),
            end: End::Never,
            week_start: Some(Weekday::Sun),
        });
        let (_, _, patch, _) = update(run(Scope::All, &series, &id, &occurrence, &draft));
        assert_eq!(
            patch,
            json!({"recurrence": ["RRULE:FREQ=WEEKLY;WKST=SU;BYDAY=TU,TH"]})
        );
    }

    #[test]
    fn does_not_repeat_for_all_events_leaves_the_edited_occurrence() {
        let (series, id, occurrence) = nth(&lunch(), 4);
        let mut draft = draft_of(&occurrence);
        draft.repeat = Repeat::None;
        let (event_id, _, patch, _) = update(run(Scope::All, &series, &id, &occurrence, &draft));
        assert_eq!(event_id, "s");
        // A10
        assert_eq!(patch["recurrence"], json!(null));
        assert_eq!(patch["start"]["dateTime"], "2026-10-27T12:00:00Z");
        assert_eq!(patch["end"]["dateTime"], "2026-10-27T13:00:00Z");
    }

    #[test]
    fn this_and_following_splits_the_series() {
        let (series, id, occurrence) = nth(&lunch(), 4);
        let mut draft = draft_of(&occurrence);
        draft.summary = "Brunch".into();
        let (shorten, body, recreate) =
            split(run(Scope::Following, &series, &id, &occurrence, &draft));
        // A3, A4: the old series ends the day before, without its count.
        assert_eq!(
            shorten,
            json!({"recurrence": ["RRULE:FREQ=WEEKLY;UNTIL=20261026T235959Z;BYDAY=TU"]})
        );
        assert_eq!(body["id"], "new1");
        assert_eq!(body["summary"], "Brunch");
        assert_eq!(
            body["start"],
            json!({"dateTime": "2026-10-27T12:00:00Z", "timeZone": "UTC"})
        );
        // A4: three occurrences stay with the old series.
        assert_eq!(
            body["recurrence"],
            json!(["RRULE:FREQ=WEEKLY;COUNT=7;BYDAY=TU"])
        );
        // A5: the new series has no identity of the old one.
        for key in ["etag", "iCalUID", "organizer", "originalStartTime"] {
            assert!(body.get(key).is_none(), "{key} is left out");
        }
        // The series has no changed occurrences to make again.
        assert!(recreate.is_empty());
    }

    #[test]
    fn this_and_following_takes_the_new_time_and_rule() {
        let (series, id, occurrence) = nth(&lunch(), 4);
        let mut draft = draft_of(&occurrence);
        later(&mut draft, TimeDelta::hours(1));
        draft.repeat = Repeat::Simple(Rule {
            freq: Freq::Daily,
            interval: 1,
            on: On::Start,
            end: End::Never,
            week_start: None,
        });
        let (_, body, _) = split(run(Scope::Following, &series, &id, &occurrence, &draft));
        assert_eq!(body["start"]["dateTime"], "2026-10-27T13:00:00Z");
        assert_eq!(body["end"]["dateTime"], "2026-10-27T14:00:00Z");
        // A4: the rule as entered, its end included.
        assert_eq!(body["recurrence"], json!(["RRULE:FREQ=DAILY"]));
    }

    #[test]
    fn this_and_following_on_another_day_keeps_the_whole_count() {
        // A4, recorded (S10): moved a day later, the new series has the old
        // count whole and the new weekday.
        let (series, id, occurrence) = nth(&lunch(), 4);
        let mut draft = draft_of(&occurrence);
        later(&mut draft, TimeDelta::days(1));
        let (shorten, body, recreate) =
            split(run(Scope::Following, &series, &id, &occurrence, &draft));
        assert_eq!(
            shorten,
            json!({"recurrence": ["RRULE:FREQ=WEEKLY;UNTIL=20261026T235959Z;BYDAY=TU"]})
        );
        assert_eq!(body["start"]["dateTime"], "2026-10-28T12:00:00Z");
        assert_eq!(
            body["recurrence"],
            json!(["RRULE:FREQ=WEEKLY;COUNT=10;BYDAY=WE"])
        );
        assert!(recreate.is_empty());
    }

    #[test]
    fn this_and_following_without_a_rule_leaves_one_event() {
        let (series, id, occurrence) = nth(&lunch(), 4);
        let mut draft = draft_of(&occurrence);
        draft.repeat = Repeat::None;
        let (_, body, _) = split(run(Scope::Following, &series, &id, &occurrence, &draft));
        assert!(body.get("recurrence").is_none(), "{body}");
    }

    #[test]
    fn a_title_only_split_re_creates_the_changed_occurrences() {
        let (mut series, id, occurrence) = nth(&lunch(), 4);
        series.exceptions = changed_rows();
        let mut draft = draft_of(&occurrence);
        draft.summary = "Brunch".into();
        let (_, _, recreate) = split(run(Scope::Following, &series, &id, &occurrence, &draft));
        // A8: the 6th, 7th and 8th, in that order, on the new series'
        // instances at the same original starts. The 2nd is before the split
        // and stays with the old series.
        assert_eq!(
            recreate,
            [
                Recreate::Patch {
                    id: "new1_20261110T120000Z".into(),
                    patch: json!({
                        "start": {"dateTime": "2026-11-10T13:00:00Z", "timeZone": "UTC"},
                        "end": {"dateTime": "2026-11-10T14:00:00Z", "timeZone": "UTC"},
                        "summary": "Brunch"
                    }),
                },
                Recreate::Delete {
                    id: "new1_20261117T120000Z".into(),
                },
                // The new title replaces the occurrence's own.
                Recreate::Patch {
                    id: "new1_20261124T120000Z".into(),
                    patch: json!({"summary": "Brunch"}),
                },
            ]
        );
    }

    #[test]
    fn a_split_that_changes_the_time_re_creates_nothing() {
        // A8: Google discards them, and so does the web.
        let (mut series, id, occurrence) = nth(&lunch(), 4);
        series.exceptions = changed_rows();
        let mut draft = draft_of(&occurrence);
        later(&mut draft, TimeDelta::hours(1));
        let (_, _, recreate) = split(run(Scope::Following, &series, &id, &occurrence, &draft));
        assert!(recreate.is_empty(), "{recreate:?}");

        let mut draft = draft_of(&occurrence);
        draft.repeat = Repeat::Simple(Rule {
            freq: Freq::Weekly,
            interval: 1,
            on: On::Weekdays(vec![Weekday::Tue, Weekday::Thu]),
            end: End::Never,
            week_start: Some(Weekday::Sun),
        });
        let (_, _, recreate) = split(run(Scope::Following, &series, &id, &occurrence, &draft));
        assert!(recreate.is_empty(), "{recreate:?}");
    }

    #[test]
    fn a_moved_occurrence_splits_at_its_original_start() {
        // The fourth occurrence, already moved to Wednesday at 15:00.
        let row = json!({
            "id": "s_20261027T120000Z", "etag": "\"5\"", "recurringEventId": "s",
            "summary": "Lunch",
            "originalStartTime": {"dateTime": "2026-10-27T12:00:00Z", "timeZone": "UTC"},
            "start": {"dateTime": "2026-10-28T15:00:00Z", "timeZone": "UTC"},
            "end": {"dateTime": "2026-10-28T16:00:00Z", "timeZone": "UTC"}
        });
        let mut exceptions = changed_rows();
        exceptions.push(row.clone());
        let series = SeriesOf {
            id: "s".into(),
            raw: lunch(),
            original_start: When::At(start_of(4)),
            exceptions,
        };
        let occurrence = exception_raw(&row, &series.raw);
        let mut draft = draft_of(&occurrence);
        draft.summary = "Brunch".into();
        let (shorten, body, recreate) = split(run(
            Scope::Following,
            &series,
            "s_20261027T120000Z",
            &occurrence,
            &draft,
        ));
        // Before the day the rule placed it on, not the day it was moved to.
        assert_eq!(
            shorten,
            json!({"recurrence": ["RRULE:FREQ=WEEKLY;UNTIL=20261026T235959Z;BYDAY=TU"]})
        );
        assert_eq!(body["start"]["dateTime"], "2026-10-28T15:00:00Z");
        assert!(body.get("recurringEventId").is_none());
        // The new series starts where the occurrence was moved to, so its
        // occurrences are not at the old ones' starts: nothing is made again.
        assert!(recreate.is_empty(), "{recreate:?}");
    }

    #[test]
    fn an_all_day_series_splits_on_dates() {
        let raw = json!({
            "id": "s", "etag": "\"1\"", "summary": "Bins",
            "start": {"date": "2026-10-06"}, "end": {"date": "2026-10-07"},
            "recurrence": ["RRULE:FREQ=WEEKLY;BYDAY=TU"]
        });
        let day = |d: u32| When::Date(chrono::NaiveDate::from_ymd_opt(2026, 10, d).unwrap());
        let series = SeriesOf {
            id: "s".into(),
            raw: raw.clone(),
            original_start: day(27),
            exceptions: Vec::new(),
        };
        let occurrence = occurrence_raw(&raw, "s_20261027", day(27), day(28));
        let mut draft = draft_of(&occurrence);
        draft.summary = "Recycling".into();
        let (shorten, body, _) = split(run(
            Scope::Following,
            &series,
            "s_20261027",
            &occurrence,
            &draft,
        ));
        assert_eq!(
            shorten,
            json!({"recurrence": ["RRULE:FREQ=WEEKLY;UNTIL=20261026;BYDAY=TU"]}) // A3
        );
        assert_eq!(body["start"], json!({"date": "2026-10-27"}));
        assert_eq!(body["end"], json!({"date": "2026-10-28"}));
        assert_eq!(body["recurrence"], json!(["RRULE:FREQ=WEEKLY;BYDAY=TU"]));
    }

    #[test]
    fn deleting_this_and_following_ends_the_series() {
        let (series, ..) = nth(&lunch(), 4);
        let (event_id, etag, patch, base) = update(end_before(&series, UTC));
        assert_eq!((event_id.as_str(), etag.as_deref()), ("s", Some("\"1\"")));
        assert_eq!(
            patch,
            json!({"recurrence": ["RRULE:FREQ=WEEKLY;UNTIL=20261026T235959Z;BYDAY=TU"]})
        );
        assert_eq!(base, json!({"recurrence": [RULE]}));
        assert_eq!(
            delete_all(&series),
            WriteOp::Delete {
                event_id: "s".into(),
                instance: None
            }
        );
    }

    #[test]
    fn a_reply_for_all_events_changes_only_the_reply() {
        let mut raw = lunch();
        raw["organizer"] = json!({"email": "sam@example.com"});
        raw["attendees"] = json!([
            {"email": "me@example.com", "self": true, "responseStatus": "needsAction"},
            {"email": "sam@example.com", "responseStatus": "accepted", "comment": "see you"}
        ]);
        let (series, id, occurrence) = nth(&raw, 4);
        let mut draft = draft_of(&occurrence);
        draft
            .guests
            .iter_mut()
            .find(|g| g.is_self)
            .unwrap()
            .response = "accepted".into();
        let (event_id, _, patch, _) = update(run(Scope::All, &series, &id, &occurrence, &draft));
        assert_eq!(event_id, "s");
        assert_eq!(
            patch,
            json!({"attendees": [
                {"email": "me@example.com", "self": true, "responseStatus": "accepted"},
                {"email": "sam@example.com", "responseStatus": "accepted", "comment": "see you"}
            ]})
        );
    }

    #[test]
    fn the_note_says_which_choices_reset_changed_occurrences() {
        use Scope::{All, Following, This};
        let every = [This, Following, All];
        // A title: "all events" and a split both keep them (A6, A8).
        assert_eq!(note(Facts::default(), &every), None);
        // A time or a day: both reset them (A7, A8, A9).
        let moved = Facts {
            time_changed: true,
            ..Facts::default()
        };
        assert_eq!(note(moved, &every), Some(BOTH_RESET));
        assert_eq!(note(moved, &[This, All]), Some(ALL_RESETS));
        // A rule: a split resets them, "all events" keeps them (A7, A8).
        let rule = Facts {
            rule_changed: true,
            ..Facts::default()
        };
        assert_eq!(note(rule, &[Following, All]), Some(FOLLOWING_RESETS));
        // "Does not repeat": both reset them (A8, A10).
        let single = Facts {
            rule_changed: true,
            no_repeat: true,
            ..Facts::default()
        };
        assert_eq!(note(single, &[Following, All]), Some(BOTH_RESET));
        assert_eq!(
            note(
                Facts {
                    reply: true,
                    ..Facts::default()
                },
                &[This, All]
            ),
            None
        );
    }

    #[test]
    fn a_skipped_date_still_counts_towards_the_split_count() {
        // Tuesdays, ten times from 6 Oct, but 13 Oct is skipped: the rule still
        // counts it, so three are behind the 4th (6, 13 and 20 Oct) and seven
        // are left from 27 Oct.
        let mut raw = lunch();
        raw["recurrence"] = json!([RULE, "EXDATE:20261013T120000Z"]);
        let (series, id, occurrence) = nth(&raw, 4);
        let mut draft = draft_of(&occurrence);
        draft.summary = "Brunch".into();
        let (_, body, _) = split(run(Scope::Following, &series, &id, &occurrence, &draft));
        assert_eq!(
            body["recurrence"],
            json!([
                "RRULE:FREQ=WEEKLY;COUNT=7;BYDAY=TU",
                "EXDATE:20261013T120000Z"
            ])
        );
    }
}
