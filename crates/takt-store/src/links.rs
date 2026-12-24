//! Events that were made from a task, found again through the two private
//! properties takt writes on them.

use chrono::{DateTime, Utc};
use rusqlite::params;
use serde_json::Value;
use takt_google::model::EventFields;

use crate::convert::when_of;
use crate::{Store, StoreError, When};

/// The private extended property that names the task an event was made from.
pub const TASK_PROPERTY: &str = "takt_task";
/// The private extended property that names that task's list.
pub const LIST_PROPERTY: &str = "takt_list";

/// An event that blocks time for a task.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskLink {
    /// The account of the calendar, which is also the task's.
    pub account_id: String,
    pub calendar_id: String,
    pub event_id: String,
    pub list_id: String,
    pub task_id: String,
    pub start: When,
    pub end: When,
}

impl Store {
    /// The events made from tasks that have not ended before `since`, soonest
    /// first. Cancelled events and series are left out.
    pub fn task_links(&self, since: DateTime<Utc>) -> Result<Vec<TaskLink>, StoreError> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT account_id, calendar_id, raw_json FROM events
             WHERE kind = 'single' AND (status IS NULL OR status != 'cancelled')
               AND end_utc >= ?1 AND raw_json LIKE '%takt_task%'",
        )?;
        // Index columns treat all-day dates as UTC midnight: a day of leeway.
        let rows = stmt.query_map(params![since.timestamp() - 86_400], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        let mut links = Vec::new();
        for row in rows {
            let (account_id, calendar_id, raw) = row?;
            let raw: Value = serde_json::from_str(&raw)?;
            let private = &raw["extendedProperties"]["private"];
            let (Some(task_id), Some(list_id)) = (
                private[TASK_PROPERTY].as_str(),
                private[LIST_PROPERTY].as_str(),
            ) else {
                continue;
            };
            let fields: EventFields = serde_json::from_value(raw.clone())?;
            let (Some(start), Some(end)) = (
                fields.start.as_ref().and_then(when_of),
                fields.end.as_ref().and_then(when_of),
            ) else {
                continue;
            };
            if end.as_utc() < since {
                continue;
            }
            links.push(TaskLink {
                account_id,
                calendar_id,
                event_id: fields.id,
                list_id: list_id.to_owned(),
                task_id: task_id.to_owned(),
                start,
                end,
            });
        }
        links.sort_by(|a, b| (a.start.as_utc(), &a.event_id).cmp(&(b.start.as_utc(), &b.event_id)));
        Ok(links)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use takt_google::model::{CalendarListEntry, Item};

    use super::*;

    fn store() -> Store {
        let mut store = Store::open_in_memory().unwrap();
        store.upsert_account("acc", "me@example.com").unwrap();
        let cal: Item<CalendarListEntry> =
            Item::from_value(json!({"id": "cal", "selected": true})).unwrap();
        store.apply_calendar_list_page("acc", &[cal], None).unwrap();
        store
    }

    fn event(id: &str, hour: u32, extra: Value) -> Item<EventFields> {
        let mut raw = json!({
            "id": id, "summary": "Block",
            "start": {"dateTime": format!("2026-12-24T{hour:02}:00:00Z")},
            "end": {"dateTime": format!("2026-12-24T{:02}:00:00Z", hour + 1)},
        });
        for (key, value) in extra.as_object().unwrap() {
            raw[key] = value.clone();
        }
        Item::from_value(raw).unwrap()
    }

    #[test]
    fn events_made_from_tasks_are_found_by_their_properties() {
        let mut store = store();
        let linked =
            json!({"extendedProperties": {"private": {"takt_task": "t1", "takt_list": "L"}}});
        store
            .apply_events_page(
                "acc",
                "cal",
                &[
                    event("late", 14, linked.clone()),
                    event("early", 9, linked),
                    event("plain", 11, json!({})),
                    event("half", 12, json!({"extendedProperties": {"private": {"takt_task": "t2"}}})),
                    event("gone", 13, json!({"status": "cancelled", "extendedProperties": {"private": {"takt_task": "t3", "takt_list": "L"}}})),
                ],
                None,
            )
            .unwrap();
        let since = "2026-12-24T00:00:00Z".parse().unwrap();
        let links = store.task_links(since).unwrap();
        let ids: Vec<_> = links.iter().map(|l| l.event_id.as_str()).collect();
        assert_eq!(
            ids,
            ["early", "late"],
            "soonest first; no plain, half or cancelled"
        );
        assert_eq!(links[0].task_id, "t1");
        assert_eq!(links[0].list_id, "L");
        assert_eq!(links[0].account_id, "acc");
        // One that ended before `since` is not planned any more.
        let later = "2026-12-24T12:00:00Z".parse().unwrap();
        let ids: Vec<_> = store
            .task_links(later)
            .unwrap()
            .into_iter()
            .map(|l| l.event_id)
            .collect();
        assert_eq!(ids, ["late"]);
    }
}
