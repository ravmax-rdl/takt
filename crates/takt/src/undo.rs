//! Taking back the last changes made in takt. Pure: no GPUI types, no clock.
//!
//! Every write for a single event that Google accepted is turned into the
//! write that would take it back, kept on a stack of [`DEPTH`] and offered for
//! a few seconds in a notification, and by Ctrl+Z.
//!
//! - An update is undone by sending the old values of the fields that were
//!   sent (the write already carries them as its `base`).
//! - A create is undone by deleting what was created.
//! - A delete of a single event is undone by creating it again from the JSON
//!   it had. Google gives the new event a new ID, and the guests' replies and
//!   the old call are not part of it.
//! - A task put on another day or time is put back on the one it had.
//! - Deleting one occurrence or a whole series, splitting a series, and
//!   deleting an invitation someone else organised, give nothing: they cannot be taken back exactly.

use std::collections::VecDeque;

use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use chrono_tz::Tz;
use serde_json::{Map, Value};
use takt_store::When;
use takt_sync::{WriteOp, WriteOutcome};

use crate::agenda::format_time;
use crate::series::when_of;

/// How many changes can be taken back.
pub const DEPTH: usize = 20;

/// What a write was, kept from sending it to its answer.
#[derive(Debug, Clone, PartialEq)]
pub struct Sent {
    pub account_id: String,
    pub calendar_id: String,
    pub op: WriteOp,
    pub notify_guests: bool,
    /// For a delete of a single event: its JSON as it was.
    pub deleted: Option<Value>,
}

/// The day and the time of day a task is on.
pub type TaskWhen = (Option<NaiveDate>, Option<NaiveTime>);

/// The write that takes a change back.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// Send the old values of the fields that were changed.
    Restore {
        event_id: String,
        patch: Value,
        /// The values being replaced, for the conflict check.
        base: Value,
        /// The calendar to move the event back to.
        move_back_to: Option<String>,
        notify_guests: bool,
    },
    /// Delete the event that was created. Its guests are emailed about the
    /// cancellation when they were emailed the invitation.
    Remove { notify_guests: bool },
    /// Create the event again.
    Recreate { body: Value, notify_guests: bool },
    /// Put a task back where it was. The entry names its list as the calendar
    /// and the task as the event.
    Reschedule {
        before: TaskWhen,
        /// Where the change put it: undoing goes ahead only while it is there.
        after: TaskWhen,
    },
}

/// One change that can be taken back.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub account_id: String,
    /// The calendar the event is in now.
    pub calendar_id: String,
    /// The event it is about now.
    pub event_id: String,
    /// "Moved to Thu 14:00", "Deleted".
    pub label: String,
    /// The event's etag just after the change. Undoing goes ahead only while
    /// the event still has it, or, for an update, Google's own conflict check
    /// finds nothing else changed.
    pub etag: Option<String>,
    pub step: Step,
    /// Other guests than the user are on the event.
    pub has_guests: bool,
    /// Changes made in one go, such as the events of a plan: they are taken
    /// back in one go too.
    pub group: Option<u64>,
}

/// Whether `sent` can be taken back at all.
pub fn undoable(sent: &Sent) -> bool {
    match &sent.op {
        WriteOp::Create { .. } | WriteOp::Update { .. } => true,
        WriteOp::Delete { instance, .. } => {
            instance.is_none() && sent.deleted.as_ref().is_some_and(organised_by_the_user)
        }
        WriteOp::Split { .. } => false,
    }
}

/// The change as an entry, once Google has answered it. `None` for what
/// cannot be taken back.
pub fn entry_for(
    sent: &Sent,
    outcome: &WriteOutcome,
    etag: Option<String>,
    tz: Tz,
    use_24h: bool,
) -> Option<Entry> {
    if !undoable(sent) {
        return None;
    }
    let entry = |label: String, step: Step, has_guests: bool| Entry {
        account_id: sent.account_id.clone(),
        calendar_id: outcome.calendar_id.clone(),
        event_id: outcome.event_id.clone(),
        label,
        etag: etag.clone(),
        step,
        has_guests,
        group: None,
    };
    match &sent.op {
        WriteOp::Create { body } => Some(entry(
            "Created".into(),
            Step::Remove {
                notify_guests: sent.notify_guests,
            },
            guests_in(body),
        )),
        WriteOp::Update {
            event_id,
            patch,
            base,
            move_to,
            ..
        } => {
            let step = Step::Restore {
                event_id: event_id.clone(),
                patch: base.clone(),
                base: patch.clone(),
                move_back_to: move_to.as_ref().map(|_| sent.calendar_id.clone()),
                notify_guests: sent.notify_guests,
            };
            let label = update_label(patch, move_to.is_some(), tz, use_24h);
            let mut made = entry(label, step, false);
            made.event_id = event_id.clone();
            Some(made)
        }
        WriteOp::Delete { .. } => {
            let raw = sent.deleted.as_ref()?;
            let body = recreated(raw);
            let has_guests = guests_in(&body);
            Some(Entry {
                // Nothing is there to check against, and it will be a new event.
                etag: None,
                ..entry(
                    "Deleted".into(),
                    Step::Recreate {
                        body,
                        notify_guests: sent.notify_guests,
                    },
                    has_guests,
                )
            })
        }
        WriteOp::Split { .. } => None,
    }
}

/// Whether the user organises the event. Making an invitation again would
/// give a new event the user owns, with its real organiser as a plain guest.
fn organised_by_the_user(raw: &Value) -> bool {
    raw["organizer"].is_null() || raw["organizer"]["self"].as_bool() == Some(true)
}

fn guests_in(body: &Value) -> bool {
    body["attendees"]
        .as_array()
        .is_some_and(|guests| guests.iter().any(|g| g["self"].as_bool() != Some(true)))
}

/// What a change says, as the notification's text.
fn update_label(patch: &Value, moved_calendar: bool, tz: Tz, use_24h: bool) -> String {
    let fields = patch.as_object();
    let has = |name: &str| fields.is_some_and(|f| f.contains_key(name));
    if has("start") {
        return match when_of(&patch["start"]) {
            Some(When::At(start)) => format!("Moved to {}", weekday_and_time(start, tz, use_24h)),
            Some(When::Date(date)) => format!("Moved to {}", date.format("%a %-d %b")),
            None => "Moved".into(),
        };
    }
    if has("end") {
        return match when_of(&patch["end"]) {
            Some(When::At(end)) => format!(
                "Now ends at {}",
                format_time(end.with_timezone(&tz), use_24h)
            ),
            _ => "Changed the end".into(),
        };
    }
    if moved_calendar && fields.is_none_or(Map::is_empty) {
        return "Moved to another calendar".into();
    }
    if fields.is_some_and(|f| f.len() == 1)
        && let Some(reply) = patch["attendees"]
            .as_array()
            .and_then(|guests| guests.iter().find(|g| g["self"].as_bool() == Some(true)))
    {
        return match reply["responseStatus"].as_str() {
            Some("accepted") => "Replied: Going".into(),
            Some("tentative") => "Replied: Maybe going".into(),
            Some("declined") => "Replied: Not going".into(),
            _ => "Replied".into(),
        };
    }
    "Saved".into()
}

/// "Thu 14:00", or just the time when that is today's.
fn weekday_and_time(at: DateTime<Utc>, tz: Tz, use_24h: bool) -> String {
    let local = at.with_timezone(&tz);
    format!("{} {}", local.format("%a"), format_time(local, use_24h))
}

/// The body that makes an event again from the JSON it had: what Google sets
/// itself (IDs, etag, creator, links, the old call, replies) is left out.
pub fn recreated(raw: &Value) -> Value {
    const KEPT: [&str; 13] = [
        "summary",
        "description",
        "location",
        "start",
        "end",
        "colorId",
        "transparency",
        "visibility",
        "reminders",
        "extendedProperties",
        "guestsCanModify",
        "guestsCanInviteOthers",
        "guestsCanSeeOtherGuests",
    ];
    let mut body = Map::new();
    for name in KEPT {
        if let Some(value) = raw.get(name).filter(|value| !value.is_null()) {
            body.insert(name.to_owned(), value.clone());
        }
    }
    let guests: Vec<Value> = raw["attendees"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|guest| guest["self"].as_bool() != Some(true))
        .filter_map(|guest| {
            let mut kept = Map::new();
            for name in ["email", "displayName", "optional", "resource"] {
                if let Some(value) = guest.get(name) {
                    kept.insert(name.to_owned(), value.clone());
                }
            }
            kept.contains_key("email").then_some(Value::Object(kept))
        })
        .collect();
    if !guests.is_empty() {
        body.insert("attendees".into(), Value::Array(guests));
    }
    Value::Object(body)
}

/// What to tell once a change is taken back.
pub fn undone_text(entry: &Entry) -> String {
    match &entry.step {
        Step::Remove { .. } if entry.group.is_some() => "Removed the new events.".into(),
        Step::Remove { notify_guests } => match (entry.has_guests, notify_guests) {
            (true, true) => "Removed the new event and emailed its guests.".into(),
            (true, false) => "Removed the new event. Guests are not emailed.".into(),
            (false, _) => "Removed the new event.".into(),
        },
        Step::Restore { .. } | Step::Reschedule { .. } => "Undone.".into(),
        Step::Recreate { notify_guests, .. } => match (entry.has_guests, notify_guests) {
            (true, true) => "Brought the event back and emailed its guests.".into(),
            (true, false) => "Brought the event back. Guests are not emailed.".into(),
            (false, _) => "Brought the event back.".into(),
        },
    }
}

/// The changes that can be taken back, newest last.
#[derive(Debug, Default)]
pub struct UndoStack {
    entries: VecDeque<Entry>,
}

impl UndoStack {
    pub fn push(&mut self, entry: Entry) {
        if self.entries.len() == DEPTH {
            self.entries.pop_front();
        }
        self.entries.push_back(entry);
    }

    /// The last change, with those made in the same go. Newest first.
    pub fn pop(&mut self) -> Vec<Entry> {
        let Some(last) = self.entries.pop_back() else {
            return Vec::new();
        };
        let group = last.group;
        let mut taken = vec![last];
        while group.is_some() && self.entries.back().is_some_and(|e| e.group == group) {
            taken.extend(self.entries.pop_back());
        }
        taken
    }

    /// Own undo of a change gives the event a new etag: the entries below
    /// that are about the same event must expect it, or they would take the
    /// person's own undo for a change from outside.
    pub fn refresh(&mut self, account_id: &str, event_id: &str, calendar_id: &str, etag: &str) {
        for entry in &mut self.entries {
            if entry.account_id == account_id && entry.event_id == event_id {
                entry.calendar_id = calendar_id.to_owned();
                entry.etag = Some(etag.to_owned());
            }
        }
    }

    pub fn last(&self) -> Option<&Entry> {
        self.entries.back()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use chrono::{Datelike as _, Weekday};
    use serde_json::json;
    use takt_sync::InstanceOf;

    use super::*;

    /// The fields of an update that reads as a reply to an invitation.
    fn reply_patch(status: &str) -> Value {
        json!({"attendees": [
            {"email": "me@example.com", "self": true, "responseStatus": status},
            {"email": "sam@example.com", "responseStatus": "accepted"}
        ]})
    }

    fn outcome(event_id: &str) -> WriteOutcome {
        WriteOutcome {
            calendar_id: "cal".into(),
            event_id: event_id.into(),
        }
    }

    fn sent(op: WriteOp) -> Sent {
        Sent {
            account_id: "acc".into(),
            calendar_id: "cal".into(),
            op,
            notify_guests: false,
            deleted: None,
        }
    }

    fn update(patch: Value, base: Value) -> Sent {
        sent(WriteOp::Update {
            event_id: "e1".into(),
            etag: Some("\"1\"".into()),
            patch,
            base,
            move_to: None,
        })
    }

    fn entry(sent: &Sent) -> Entry {
        entry_for(
            sent,
            &outcome("e1"),
            Some("\"2\"".into()),
            chrono_tz::UTC,
            true,
        )
        .unwrap()
    }

    #[test]
    fn an_update_is_undone_with_the_old_values_of_the_fields_it_sent() {
        let patch = json!({"start": {"dateTime": "2026-12-24T14:00:00Z", "timeZone": "UTC"},
                           "end": {"dateTime": "2026-12-24T15:00:00Z", "timeZone": "UTC"}});
        let base = json!({"start": {"dateTime": "2026-12-24T12:00:00Z"},
                          "end": {"dateTime": "2026-12-24T13:00:00Z"}});
        let made = entry(&update(patch.clone(), base.clone()));
        assert_eq!(made.label, "Moved to Thu 14:00");
        assert_eq!(made.etag.as_deref(), Some("\"2\""));
        assert_eq!(
            made.step,
            Step::Restore {
                event_id: "e1".into(),
                patch: base,
                base: patch,
                move_back_to: None,
                notify_guests: false,
            }
        );
        // 2026-12-24 is a Thursday.
        assert_eq!(
            chrono::NaiveDate::from_ymd_opt(2026, 12, 24)
                .unwrap()
                .weekday(),
            Weekday::Thu
        );
    }

    #[test]
    fn a_field_that_was_absent_is_taken_away_again() {
        let made = entry(&update(
            json!({"location": "Room 3"}),
            json!({"location": null}),
        ));
        let Step::Restore { patch, .. } = made.step else {
            panic!("an update is restored");
        };
        assert_eq!(patch, json!({"location": null}));
        assert_eq!(made.label, "Saved");
    }

    #[test]
    fn the_notification_says_what_was_done() {
        let label = |patch: Value| entry(&update(patch, json!({}))).label;
        assert_eq!(
            label(json!({"end": {"dateTime": "2026-12-24T15:30:00Z"}})),
            "Now ends at 15:30"
        );
        assert_eq!(
            label(json!({"start": {"date": "2026-12-26"}, "end": {"date": "2026-12-27"}})),
            "Moved to Sat 26 Dec"
        );
        assert_eq!(label(reply_patch("accepted")), "Replied: Going");
        assert_eq!(label(reply_patch("tentative")), "Replied: Maybe going");
        assert_eq!(label(reply_patch("declined")), "Replied: Not going");
        assert_eq!(label(json!({"summary": "Renamed"})), "Saved");
        // A change of several fields is not a reply.
        assert_eq!(
            label(json!({"summary": "Renamed", "attendees": reply_patch("accepted")["attendees"]})),
            "Saved"
        );
        // The 12-hour clock.
        let made = entry_for(
            &update(
                json!({"start": {"dateTime": "2026-12-24T14:00:00Z"}}),
                json!({}),
            ),
            &outcome("e1"),
            None,
            chrono_tz::America::New_York,
            false,
        )
        .unwrap();
        assert_eq!(made.label, "Moved to Thu 9:00 AM");
    }

    #[test]
    fn moving_to_another_calendar_is_moved_back() {
        let mut moved = update(json!({}), json!({}));
        if let WriteOp::Update { move_to, .. } = &mut moved.op {
            *move_to = Some("work".into());
        }
        let made = entry_for(
            &moved,
            &WriteOutcome {
                calendar_id: "work".into(),
                event_id: "e1".into(),
            },
            None,
            chrono_tz::UTC,
            true,
        )
        .unwrap();
        assert_eq!(made.label, "Moved to another calendar");
        assert_eq!(made.calendar_id, "work", "it is in the new calendar now");
        let Step::Restore { move_back_to, .. } = made.step else {
            panic!("restore");
        };
        assert_eq!(move_back_to.as_deref(), Some("cal"));
    }

    #[test]
    fn an_occurrence_is_undone_by_its_own_id() {
        let made = entry_for(
            &sent(WriteOp::Update {
                event_id: "m_20261224T120000Z".into(),
                etag: None,
                patch: json!({"summary": "Standup (moved)"}),
                base: json!({"summary": "Standup"}),
                move_to: None,
            }),
            &outcome("m_20261224T120000Z"),
            Some("\"7\"".into()),
            chrono_tz::UTC,
            true,
        )
        .unwrap();
        assert_eq!(made.event_id, "m_20261224T120000Z");
        assert!(matches!(made.step, Step::Restore { .. }));
    }

    #[test]
    fn a_create_is_undone_by_deleting_what_it_made() {
        let made = entry_for(
            &sent(WriteOp::Create {
                body: json!({"summary": "Lunch", "attendees": [{"email": "sam@example.com"}]}),
            }),
            &outcome("new01"),
            Some("\"1\"".into()),
            chrono_tz::UTC,
            true,
        )
        .unwrap();
        assert_eq!(
            (made.label.as_str(), made.event_id.as_str()),
            ("Created", "new01")
        );
        assert_eq!(
            made.step,
            Step::Remove {
                notify_guests: false
            }
        );
        assert!(made.has_guests);
        assert_eq!(
            undone_text(&made),
            "Removed the new event. Guests are not emailed."
        );
        let told = Entry {
            step: Step::Remove {
                notify_guests: true,
            },
            ..made
        };
        assert_eq!(
            undone_text(&told),
            "Removed the new event and emailed its guests."
        );
    }

    #[test]
    fn a_delete_is_undone_by_creating_the_event_from_its_json() {
        let raw = json!({
            "kind": "calendar#event", "id": "e1", "etag": "\"3\"", "iCalUID": "e1@google.com",
            "htmlLink": "https://www.google.com/calendar/event?eid=x",
            "status": "confirmed", "created": "2026-12-01T10:00:00Z",
            "creator": {"email": "me@example.com"}, "organizer": {"email": "me@example.com", "self": true},
            "summary": "Lunch", "location": "Café Nero", "description": "Bring snacks",
            "start": {"dateTime": "2026-12-24T12:00:00Z", "timeZone": "UTC"},
            "end": {"dateTime": "2026-12-24T13:00:00Z", "timeZone": "UTC"},
            "hangoutLink": "https://meet.google.com/abc-defg-hij",
            "conferenceData": {"entryPoints": []},
            "attendees": [
                {"email": "me@example.com", "self": true, "organizer": true, "responseStatus": "accepted"},
                {"email": "sam@example.com", "displayName": "Sam", "responseStatus": "accepted", "comment": "see you"}
            ],
            "reminders": {"useDefault": true}, "sequence": 2
        });
        let mut deleted = sent(WriteOp::Delete {
            event_id: "e1".into(),
            instance: None,
        });
        deleted.deleted = Some(raw);
        deleted.notify_guests = true;
        let made = entry(&deleted);
        assert_eq!(made.label, "Deleted");
        assert_eq!(made.etag, None);
        let Step::Recreate {
            body,
            notify_guests,
        } = &made.step
        else {
            panic!("a delete is recreated");
        };
        assert!(notify_guests);
        assert_eq!(
            *body,
            json!({
                "summary": "Lunch", "location": "Café Nero", "description": "Bring snacks",
                "start": {"dateTime": "2026-12-24T12:00:00Z", "timeZone": "UTC"},
                "end": {"dateTime": "2026-12-24T13:00:00Z", "timeZone": "UTC"},
                "attendees": [{"email": "sam@example.com", "displayName": "Sam"}],
                "reminders": {"useDefault": true}
            })
        );
        assert_eq!(
            undone_text(&made),
            "Brought the event back and emailed its guests."
        );
        // Not emailing is said.
        let mut quiet = made.clone();
        quiet.step = Step::Recreate {
            body: body.clone(),
            notify_guests: false,
        };
        assert_eq!(
            undone_text(&quiet),
            "Brought the event back. Guests are not emailed."
        );
        // No guests, nothing to say about them.
        quiet.has_guests = false;
        assert_eq!(undone_text(&quiet), "Brought the event back.");
    }

    #[test]
    fn deleting_an_invitation_from_someone_else_cannot_be_taken_back() {
        let mut raw = json!({
            "id": "e1", "summary": "Review",
            "organizer": {"email": "boss@example.com"},
            "attendees": [
                {"email": "me@example.com", "self": true, "responseStatus": "accepted"},
                {"email": "boss@example.com", "organizer": true}
            ]
        });
        let mut delete = sent(WriteOp::Delete {
            event_id: "e1".into(),
            instance: None,
        });
        delete.deleted = Some(raw.clone());
        assert!(!undoable(&delete));
        assert!(entry_for(&delete, &outcome("e1"), None, chrono_tz::UTC, true).is_none());
        raw["organizer"]["self"] = json!(true);
        delete.deleted = Some(raw);
        assert!(undoable(&delete));
    }

    #[test]
    fn what_cannot_be_taken_back_exactly_gives_nothing() {
        // One occurrence or a whole series of repeats deleted.
        let mut occurrence = sent(WriteOp::Delete {
            event_id: "m_20261224T120000Z".into(),
            instance: Some(InstanceOf {
                series_id: "m".into(),
                original_start: When::At("2026-12-24T12:00:00Z".parse().unwrap()),
            }),
        });
        occurrence.deleted = Some(json!({"id": "m"}));
        assert!(!undoable(&occurrence));
        assert!(entry_for(&occurrence, &outcome("m"), None, chrono_tz::UTC, true).is_none());
        // A delete with no JSON to make it from.
        let blind = sent(WriteOp::Delete {
            event_id: "e1".into(),
            instance: None,
        });
        assert!(!undoable(&blind));
        // A split.
        let split = sent(WriteOp::Split {
            series_id: "m".into(),
            etag: None,
            shorten: json!({}),
            body: json!({"id": "n"}),
            recreate: Vec::new(),
        });
        assert!(!undoable(&split));
        assert!(entry_for(&split, &outcome("n"), None, chrono_tz::UTC, true).is_none());
    }

    #[test]
    fn the_stack_keeps_twenty_and_gives_the_newest_first() {
        let mut stack = UndoStack::default();
        assert!(stack.is_empty() && stack.pop().is_empty() && stack.last().is_none());
        for n in 0..25 {
            let mut made = entry(&update(json!({"summary": "x"}), json!({"summary": "y"})));
            made.event_id = format!("e{n}");
            stack.push(made);
        }
        assert_eq!(stack.len(), DEPTH);
        assert_eq!(stack.last().unwrap().event_id, "e24");
        assert_eq!(stack.pop()[0].event_id, "e24");
        assert_eq!(stack.pop()[0].event_id, "e23");
        let mut last = None;
        while let Some(made) = stack.pop().pop() {
            last = Some(made.event_id);
        }
        assert_eq!(last.as_deref(), Some("e5"), "the five oldest were dropped");
    }

    #[test]
    fn changes_made_in_one_go_come_off_the_stack_together() {
        let mut stack = UndoStack::default();
        for (id, group) in [("a", None), ("b", Some(1)), ("c", Some(2)), ("d", Some(2))] {
            let mut made = entry(&update(json!({"summary": "x"}), json!({"summary": "y"})));
            made.event_id = id.into();
            made.group = group;
            stack.push(made);
        }
        let mut ids = || -> Vec<String> { stack.pop().into_iter().map(|e| e.event_id).collect() };
        assert_eq!(ids(), ["d", "c"]);
        assert_eq!(ids(), ["b"]);
        assert_eq!(ids(), ["a"]);
        assert!(ids().is_empty());
    }
}
