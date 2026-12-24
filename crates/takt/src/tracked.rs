//! Tracked time next to Google's events: what the start box offers, what an
//! entry becomes in a calendar, and which events lack tracked time. Pure: no
//! GPUI types.

use chrono::{DateTime, SecondsFormat, Utc};
use chrono_tz::Tz;
use serde_json::{Value, json};
use takt_store::{Occurrence, When};
use takt_time::{Entry, NewEntry, Origin, Recent, Span, round_span};

use crate::agenda::{DEFAULT_COLOR, TASK_COLOR, parse_hex, title_of};
use crate::draft::{DraftTime, EventDraft};
use crate::search::matches_words;

/// The private property that marks an event takt made from tracked time.
pub const TRACKED_PROPERTY: &str = "takt";
pub const TRACKED_VALUE: &str = "tracked";

/// A calendar events can be added to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub account_id: String,
    pub calendar_id: String,
    pub primary: bool,
}

/// Where an entry's event goes: its own calendar if that can be written to,
/// else the first primary one, else the first there is.
pub fn target_for<'a>(entry: &Entry, choices: &'a [Target]) -> Option<&'a Target> {
    let own = entry.calendar().and_then(|(account, calendar)| {
        choices
            .iter()
            .find(|t| t.account_id == account && t.calendar_id == calendar)
    });
    own.or_else(|| choices.iter().find(|t| t.primary))
        .or_else(|| choices.first())
}

/// What `events.insert` gets for an entry, and the times it was given after
/// rounding. The title is the event's summary; the note, its description.
pub fn create_body(
    entry: &Entry,
    now: DateTime<Utc>,
    round_minutes: u32,
    tz: Tz,
) -> (Value, DateTime<Utc>, DateTime<Utc>) {
    let (start, end) = round_span(entry.start, entry.end_or(now), round_minutes, tz);
    let local = |t: DateTime<Utc>| t.with_timezone(&tz).naive_local();
    let mut draft = EventDraft::new(DraftTime::Timed {
        start: local(start),
        end: local(end),
        zone: tz,
    });
    draft.summary = entry.title.clone();
    draft.description = entry.note.clone();
    let mut body = draft.insert_body("");
    // The instants themselves, with their offsets: a wall-clock time in the
    // hour a clock repeats would name the first pass, whichever was meant.
    for (key, instant) in [("start", start), ("end", end)] {
        body[key] = json!({
            "dateTime": instant.with_timezone(&tz).to_rfc3339_opts(SecondsFormat::Secs, true),
            "timeZone": tz.name(),
        });
    }
    body["extendedProperties"] = json!({"private": {TRACKED_PROPERTY: TRACKED_VALUE}});
    (body, start, end)
}

/// Whether an event's JSON says takt made it from tracked time.
pub fn is_tracked_event(raw: &Value) -> bool {
    raw["extendedProperties"]["private"][TRACKED_PROPERTY] == TRACKED_VALUE
}

/// The event happening at `now`: a timed one that has begun and not ended,
/// the one that began last when several do. Events the user declined do not
/// count.
pub fn happening_now(occurrences: &[Occurrence], now: DateTime<Utc>) -> Option<&Occurrence> {
    occurrences
        .iter()
        .filter(|o| o.self_response.as_deref() != Some("declined"))
        .filter(|o| matches!((o.start, o.end), (When::At(s), When::At(e)) if s <= now && now < e))
        .max_by_key(|o| match o.start {
            When::At(start) => start,
            When::Date(_) => DateTime::<Utc>::MIN_UTC,
        })
}

/// The entry that tracks `occurrence`: its title, its calendar and the
/// calendar's colour.
pub fn entry_for_event(occurrence: &Occurrence, color: Option<u32>) -> NewEntry {
    NewEntry {
        title: title_of(occurrence),
        account_id: Some(occurrence.account_id.clone()),
        calendar_id: Some(occurrence.calendar_id.clone()),
        color,
        from: Origin::Event {
            account_id: occurrence.account_id.clone(),
            calendar_id: occurrence.calendar_id.clone(),
            event_id: occurrence.event_id.clone(),
            instance_id: occurrence.instance_id.clone(),
        },
        note: String::new(),
    }
}

/// The entry that tracks a task. It has no calendar: tasks have lists.
pub fn entry_for_task(account_id: &str, list_id: &str, task_id: &str, title: &str) -> NewEntry {
    NewEntry {
        title: title.to_owned(),
        account_id: None,
        calendar_id: None,
        color: Some(TASK_COLOR),
        from: Origin::Task {
            account_id: account_id.to_owned(),
            list_id: list_id.to_owned(),
            task_id: task_id.to_owned(),
        },
        note: String::new(),
    }
}

/// The recent titles that match what is typed, in their order.
pub fn matching_recent<'a>(recent: &'a [Recent], typed: &str) -> Vec<&'a Recent> {
    recent
        .iter()
        .filter(|r| matches_words(typed, &r.title))
        .collect()
}

/// The colour an entry is drawn in: its own, else its calendar's, else the
/// default one. `calendar_color` looks a calendar's colour up.
pub fn color_of(entry: &Entry, calendar_color: impl Fn(&str, &str) -> Option<String>) -> u32 {
    entry
        .color
        .or_else(|| {
            let (account, calendar) = entry.calendar()?;
            parse_hex(&calendar_color(account, calendar)?)
        })
        .unwrap_or(DEFAULT_COLOR)
}

/// The timed events among `occurrences` that are over at `now` and have no
/// tracked time, with their spans. All-day events are not asked about.
pub fn without_tracking<'a>(
    occurrences: &'a [Occurrence],
    entries: &[Entry],
    now: DateTime<Utc>,
) -> Vec<(&'a Occurrence, Span)> {
    let timed: Vec<(&Occurrence, Span)> = occurrences
        .iter()
        .filter(|o| o.self_response.as_deref() != Some("declined"))
        .filter_map(|o| match (o.start, o.end) {
            (When::At(start), When::At(end)) => Some((o, Span::new(start, end))),
            _ => None,
        })
        .collect();
    let spans: Vec<Span> = timed.iter().map(|(_, span)| *span).collect();
    let tracked: Vec<Span> = entries.iter().map(|e| Span::of(e, now)).collect();
    takt_time::untracked(&spans, &tracked, now)
        .into_iter()
        .map(|ix| timed[ix])
        .collect()
}

#[cfg(test)]
mod tests {
    use chrono::{TimeDelta, TimeZone as _};

    use super::*;

    fn at(h: u32, m: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 21, h, m, 0).unwrap()
    }

    fn occurrence(id: &str, start: DateTime<Utc>, minutes: i64) -> Occurrence {
        Occurrence {
            account_id: "acc".into(),
            calendar_id: "cal".into(),
            event_id: id.into(),
            instance_id: id.into(),
            start: When::At(start),
            end: When::At(start + TimeDelta::minutes(minutes)),
            summary: Some(id.to_owned()),
            location: None,
            color_id: None,
            self_response: None,
            recurrence_error: false,
            guests: 0,
            free: false,
            out_of_office: false,
        }
    }

    fn entry(start: DateTime<Utc>, minutes: i64) -> Entry {
        Entry {
            id: 1,
            title: "Write".into(),
            start,
            end: Some(start + TimeDelta::minutes(minutes)),
            account_id: Some("acc".into()),
            calendar_id: Some("cal".into()),
            color: None,
            from: Origin::Free,
            added: None,
            note: "A note".into(),
        }
    }

    #[test]
    fn the_event_that_began_last_is_the_one_happening_now() {
        let events = [
            occurrence("planning", at(10, 0), 120),
            occurrence("review", at(10, 30), 60),
            occurrence("later", at(13, 0), 30),
        ];
        assert_eq!(
            happening_now(&events, at(10, 45)).map(|o| o.event_id.as_str()),
            Some("review")
        );
        assert_eq!(
            happening_now(&events, at(10, 15)).map(|o| o.event_id.as_str()),
            Some("planning")
        );
        assert!(happening_now(&events, at(12, 30)).is_none());
        // The end is not part of the event.
        assert!(happening_now(&events, at(12, 0)).is_none());
    }

    #[test]
    fn a_declined_or_all_day_event_is_not_happening_now() {
        let mut declined = occurrence("optional", at(10, 0), 60);
        declined.self_response = Some("declined".into());
        let mut all_day = occurrence("offsite", at(0, 0), 60);
        all_day.start = When::Date(chrono::NaiveDate::from_ymd_opt(2026, 12, 21).unwrap());
        all_day.end = When::Date(chrono::NaiveDate::from_ymd_opt(2026, 12, 22).unwrap());
        assert!(happening_now(&[declined, all_day], at(10, 30)).is_none());
    }

    #[test]
    fn the_new_entry_keeps_the_event_it_came_from() {
        let event = occurrence("standup", at(9, 0), 15);
        let new = entry_for_event(&event, Some(0xe67c73));
        assert_eq!(new.title, "standup");
        assert_eq!(new.calendar_id.as_deref(), Some("cal"));
        assert!(matches!(new.from, Origin::Event { ref event_id, .. } if event_id == "standup"));
        let task = entry_for_task("home", "list", "t1", "Pay rent");
        assert_eq!(task.calendar_id, None);
        assert!(matches!(task.from, Origin::Task { ref task_id, .. } if task_id == "t1"));
    }

    #[test]
    fn the_created_event_is_rounded_marked_and_in_the_display_zone() {
        let entry = entry(at(9, 2), 56);
        let (body, start, end) = create_body(&entry, at(12, 0), 5, chrono_tz::UTC);
        assert_eq!((start, end), (at(9, 0), at(10, 0)));
        assert_eq!(body["summary"], "Write");
        assert_eq!(body["description"], "A note");
        assert_eq!(body["start"]["dateTime"], "2026-12-21T09:00:00Z");
        assert_eq!(body["start"]["timeZone"], "UTC");
        assert_eq!(body["end"]["dateTime"], "2026-12-21T10:00:00Z");
        assert_eq!(body["extendedProperties"]["private"]["takt"], "tracked");
        assert!(is_tracked_event(&body));
        assert!(!is_tracked_event(&json!({"summary": "x"})));
    }

    #[test]
    fn the_second_pass_of_a_repeated_hour_stays_the_second_pass() {
        // Berlin on 2026-10-25: 02:00-03:00 happens twice. This is 02:10 to
        // 02:40 in the second pass, 01:10Z to 01:40Z.
        let berlin = chrono_tz::Europe::Berlin;
        let start = Utc.with_ymd_and_hms(2026, 10, 25, 1, 10, 0).unwrap();
        let entry = entry(start, 30);
        let (body, rounded_start, rounded_end) = create_body(&entry, start, 5, berlin);
        assert_eq!(
            (rounded_start, rounded_end),
            (start, start + TimeDelta::minutes(30))
        );
        let sent = |key: &str| {
            DateTime::parse_from_rfc3339(body[key]["dateTime"].as_str().unwrap())
                .unwrap()
                .with_timezone(&Utc)
        };
        assert_eq!(sent("start"), start);
        assert_eq!(sent("end"), start + TimeDelta::minutes(30));
        assert_eq!(body["start"]["timeZone"], "Europe/Berlin");
        // From the first pass into the second: 90 minutes, not 30.
        let first = Utc.with_ymd_and_hms(2026, 10, 25, 0, 10, 0).unwrap();
        let (_, from, to) = create_body(&self::entry(first, 90), first, 5, berlin);
        assert_eq!(to - from, TimeDelta::minutes(90));
    }

    #[test]
    fn exact_times_stay_exact() {
        let entry = entry(at(9, 2), 56);
        let (body, start, end) = create_body(&entry, at(12, 0), 0, chrono_tz::UTC);
        assert_eq!((start, end), (at(9, 2), at(9, 58)));
        assert_eq!(body["start"]["dateTime"], "2026-12-21T09:02:00Z");
    }

    #[test]
    fn an_entry_that_rounds_to_nothing_still_has_length() {
        let entry = entry(at(9, 1), 1);
        let (body, start, end) = create_body(&entry, at(12, 0), 15, chrono_tz::UTC);
        assert_eq!(end - start, TimeDelta::minutes(15));
        assert_ne!(body["start"], body["end"]);
    }

    #[test]
    fn the_event_goes_to_the_entrys_calendar_when_it_can_be_written() {
        let choices = [
            Target {
                account_id: "acc".into(),
                calendar_id: "main".into(),
                primary: true,
            },
            Target {
                account_id: "acc".into(),
                calendar_id: "cal".into(),
                primary: false,
            },
        ];
        let own = entry(at(9, 0), 30);
        assert_eq!(target_for(&own, &choices).unwrap().calendar_id, "cal");
        let mut elsewhere = own.clone();
        elsewhere.calendar_id = Some("read-only".into());
        assert_eq!(
            target_for(&elsewhere, &choices).unwrap().calendar_id,
            "main"
        );
        let mut none = own;
        none.account_id = None;
        none.calendar_id = None;
        assert_eq!(target_for(&none, &choices).unwrap().calendar_id, "main");
        assert!(target_for(&none, &[]).is_none());
    }

    #[test]
    fn colours_come_from_the_entry_then_its_calendar() {
        let mut e = entry(at(9, 0), 30);
        let lookup = |_: &str, calendar: &str| (calendar == "cal").then(|| "#33b679".to_owned());
        assert_eq!(color_of(&e, lookup), 0x33b679);
        e.color = Some(0x123456);
        assert_eq!(color_of(&e, lookup), 0x123456);
        e.color = None;
        e.calendar_id = Some("gone".into());
        assert_eq!(color_of(&e, lookup), DEFAULT_COLOR);
    }

    #[test]
    fn events_without_tracked_time_are_the_ones_to_offer() {
        let events = [
            occurrence("standup", at(9, 0), 15),
            occurrence("planning", at(10, 0), 60),
            occurrence("lunch", at(12, 0), 60),
            occurrence("tomorrow", at(23, 0), 60),
        ];
        let tracked = [entry(at(9, 1), 14)];
        let found: Vec<_> = without_tracking(&events, &tracked, at(14, 0))
            .into_iter()
            .map(|(o, _)| o.event_id.as_str())
            .collect();
        assert_eq!(found, ["planning", "lunch"]);
    }

    #[test]
    fn recent_titles_are_found_by_the_start_of_their_words() {
        let recent = |title: &str| Recent {
            title: title.into(),
            account_id: None,
            calendar_id: None,
            color: None,
            last: at(9, 0),
        };
        let all = [
            recent("Write the report"),
            recent("Email Sam"),
            recent("Review"),
        ];
        let found = matching_recent(&all, "re");
        assert_eq!(
            found.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(),
            ["Write the report", "Review"]
        );
        assert_eq!(matching_recent(&all, "").len(), 3);
        assert!(matching_recent(&all, "zzz").is_empty());
    }
}
