//! What the reminder scheduler needs from the cache: occurrences with the
//! JSON their reminders come from.

use std::collections::HashMap;

use chrono_tz::Tz;
use rusqlite::{OptionalExtension as _, params};
use serde_json::Value;
use takt_recur::Range;

use crate::{Occurrence, Store, StoreError};

/// One visible occurrence with the raw JSON of its reminders.
#[derive(Debug, Clone, PartialEq)]
pub struct ReminderSource {
    pub occurrence: Occurrence,
    /// The event's `iCalUID`: the same on every account the event reaches.
    pub ical_uid: Option<String>,
    /// The event's `reminders` object, if it has one.
    pub reminders: Option<Value>,
    /// The calendar's `defaultReminders` array, from the calendar list.
    pub default_reminders: Option<Value>,
}

impl Store {
    /// Occurrences of visible calendars in `range`, each with its reminders.
    /// Hidden calendars and cancelled occurrences are left out, as in
    /// [`Store::occurrences`]; declined events are kept (the caller decides).
    pub fn reminder_sources(
        &self,
        range: &Range,
        tz: Tz,
    ) -> Result<Vec<ReminderSource>, StoreError> {
        let mut defaults: HashMap<(String, String), Option<Value>> = HashMap::new();
        let mut out = Vec::new();
        for occurrence in self.occurrences(range, tz)? {
            let calendar = (
                occurrence.account_id.clone(),
                occurrence.calendar_id.clone(),
            );
            if !defaults.contains_key(&calendar) {
                let value = self.calendar_default_reminders(&calendar.0, &calendar.1)?;
                defaults.insert(calendar.clone(), value);
            }
            let raw = self.event_raw(
                &occurrence.account_id,
                &occurrence.calendar_id,
                &occurrence.event_id,
            )?;
            let ical_uid = raw
                .as_ref()
                .and_then(|raw| raw.get("iCalUID"))
                .and_then(Value::as_str)
                .map(str::to_owned);
            let reminders = raw.as_ref().and_then(|raw| raw.get("reminders")).cloned();
            out.push(ReminderSource {
                occurrence,
                ical_uid,
                reminders,
                default_reminders: defaults[&calendar].clone(),
            });
        }
        Ok(out)
    }

    fn calendar_default_reminders(
        &self,
        account_id: &str,
        calendar_id: &str,
    ) -> Result<Option<Value>, StoreError> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT raw_json FROM calendars WHERE account_id = ?1 AND calendar_id = ?2",
                params![account_id, calendar_id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(raw) = raw else { return Ok(None) };
        let calendar: Value = serde_json::from_str(&raw)?;
        Ok(calendar.get("defaultReminders").cloned())
    }

    /// SQLite's `data_version`: it changes whenever another connection commits
    /// to the database, so a long-lived reader can tell cheaply that sync wrote.
    pub fn data_version(&self) -> Result<i64, StoreError> {
        Ok(self
            .conn
            .query_row("PRAGMA data_version", [], |row| row.get(0))?)
    }
}

#[cfg(test)]
mod tests {
    use chrono::{TimeDelta, TimeZone as _, Utc};
    use serde_json::json;
    use takt_google::model::{CalendarListEntry, EventFields, Item};

    use super::*;

    fn store() -> Store {
        let mut store = Store::open_in_memory().unwrap();
        store.upsert_account("a", "a@example.com").unwrap();
        let calendar: Item<CalendarListEntry> = Item::from_value(json!({
            "id": "cal", "summary": "Cal", "selected": true,
            "defaultReminders": [{"method": "popup", "minutes": 10}]
        }))
        .unwrap();
        store
            .apply_calendar_list_page("a", &[calendar], None)
            .unwrap();
        store
    }

    fn event(value: Value) -> Item<EventFields> {
        Item::from_value(value).unwrap()
    }

    fn day() -> Range {
        let start = Utc.with_ymd_and_hms(2026, 12, 23, 0, 0, 0).unwrap();
        Range {
            start,
            end: start + TimeDelta::days(1),
        }
    }

    #[test]
    fn sources_carry_the_events_and_calendars_reminders() {
        let mut store = store();
        store
            .apply_events_page(
                "a",
                "cal",
                &[
                    event(json!({
                        "id": "e1", "iCalUID": "e1@google.com", "summary": "Own",
                        "start": {"dateTime": "2026-12-23T10:00:00Z"},
                        "end": {"dateTime": "2026-12-23T11:00:00Z"},
                        "reminders": {"useDefault": false,
                            "overrides": [{"method": "popup", "minutes": 5}]}
                    })),
                    event(json!({
                        "id": "e2", "summary": "Default",
                        "start": {"dateTime": "2026-12-23T12:00:00Z"},
                        "end": {"dateTime": "2026-12-23T13:00:00Z"},
                        "reminders": {"useDefault": true}
                    })),
                ],
                None,
            )
            .unwrap();
        let sources = store.reminder_sources(&day(), Tz::UTC).unwrap();
        assert_eq!(sources.len(), 2);
        assert_eq!(sources[0].ical_uid.as_deref(), Some("e1@google.com"));
        assert_eq!(
            sources[0].reminders.as_ref().unwrap()["overrides"][0]["minutes"],
            5
        );
        assert_eq!(sources[1].ical_uid, None);
        assert_eq!(
            sources[1].default_reminders,
            Some(json!([{"method": "popup", "minutes": 10}]))
        );
    }

    #[test]
    fn data_version_moves_when_another_connection_commits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("takt.sqlite3");
        let mut writer = Store::open(&path).unwrap();
        let reader = Store::open_read_only(&path).unwrap();
        let before = reader.data_version().unwrap();
        writer.upsert_account("a", "a@example.com").unwrap();
        assert_ne!(reader.data_version().unwrap(), before);
    }
}
