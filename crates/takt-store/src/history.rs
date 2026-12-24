//! What was put in the calendar before, for suggesting it again.

use chrono::{DateTime, Utc};
use rusqlite::params;
use serde_json::Value;
use takt_google::model::EventFields;

use crate::convert::when_of;
use crate::{Store, StoreError, When};

/// Someone invited to a past event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PastGuest {
    pub email: String,
    /// What Google calls them; empty when it does not say.
    pub name: String,
}

/// An event as it was put in the calendar. A series is one entry, with its
/// first start.
#[derive(Debug, Clone, PartialEq)]
pub struct PastEvent {
    pub account_id: String,
    pub calendar_id: String,
    pub title: String,
    pub location: String,
    pub start: When,
    pub end: When,
    /// Without the signed-in account itself.
    pub guests: Vec<PastGuest>,
}

impl Store {
    /// Events that start or repeat on or after `since`, the latest first, in
    /// calendars that are not hidden. Cancelled and untitled ones are left out.
    pub fn past_events(
        &self,
        since: DateTime<Utc>,
        limit: usize,
    ) -> Result<Vec<PastEvent>, StoreError> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT e.account_id, e.calendar_id, e.raw_json
             FROM events e JOIN calendars c
               ON c.account_id = e.account_id AND c.calendar_id = e.calendar_id
             WHERE c.hidden = 0
               AND (e.status IS NULL OR e.status != 'cancelled')
               AND ((e.kind = 'single' AND e.start_utc >= ?1)
                 OR (e.kind = 'master' AND (e.series_end_utc IS NULL OR e.series_end_utc >= ?1)))
             ORDER BY e.start_utc DESC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(
            params![since.timestamp(), i64::try_from(limit).unwrap_or(i64::MAX)],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )?;
        let mut found = Vec::new();
        for row in rows {
            let (account_id, calendar_id, raw) = row?;
            let fields: EventFields = serde_json::from_str(&raw)?;
            let value: Value = serde_json::from_str(&raw)?;
            let title = fields.summary.clone().unwrap_or_default();
            let (Some(start), Some(end)) = (
                fields.start.as_ref().and_then(when_of),
                fields.end.as_ref().and_then(when_of),
            ) else {
                continue;
            };
            if title.trim().is_empty() {
                continue;
            }
            let guests = value["attendees"]
                .as_array()
                .map(|list| {
                    list.iter()
                        .filter(|a| {
                            a["self"].as_bool() != Some(true)
                                && a["resource"].as_bool() != Some(true)
                        })
                        .filter_map(|a| {
                            Some(PastGuest {
                                email: a["email"].as_str()?.to_owned(),
                                name: a["displayName"].as_str().unwrap_or_default().to_owned(),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            found.push(PastEvent {
                account_id,
                calendar_id,
                title,
                location: fields.location.unwrap_or_default(),
                start,
                end,
                guests,
            });
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use chrono::{Duration, Utc};
    use serde_json::json;
    use takt_google::model::{CalendarListEntry, EventFields, Item};

    use crate::{ChangeSet, Store};

    fn calendar() -> Item<CalendarListEntry> {
        Item::from_value(json!({"id": "cal", "summary": "Personal", "selected": true})).unwrap()
    }

    fn event(
        id: &str,
        title: &str,
        start: chrono::DateTime<Utc>,
        extra: serde_json::Value,
    ) -> Item<EventFields> {
        let mut value = json!({
            "id": id, "summary": title,
            "start": {"dateTime": start.to_rfc3339(), "timeZone": "UTC"},
            "end": {"dateTime": (start + Duration::hours(1)).to_rfc3339(), "timeZone": "UTC"},
        });
        if let (Some(target), Some(more)) = (value.as_object_mut(), extra.as_object()) {
            target.extend(more.clone());
        }
        Item::from_value(value).unwrap()
    }

    #[test]
    fn past_events_keep_what_a_suggestion_needs() {
        let mut store = Store::open_in_memory().unwrap();
        store.upsert_account("a", "me@example.com").unwrap();
        store
            .apply_calendar_list_page("a", &[calendar()], None)
            .unwrap();
        let now = Utc::now();
        let _: ChangeSet = store
            .apply_events_page(
                "a",
                "cal",
                &[
                    event(
                        "1",
                        "Gym",
                        now - Duration::days(3),
                        json!({"location": "Pure Gym", "attendees": [
                            {"email": "me@example.com", "self": true},
                            {"email": "sam@example.com", "displayName": "Sam Lee"},
                            {"email": "room@example.com", "resource": true},
                        ]}),
                    ),
                    event("2", "  ", now - Duration::days(2), json!({})),
                    event("3", "Old", now - Duration::days(900), json!({})),
                    event(
                        "4",
                        "Gone",
                        now - Duration::days(1),
                        json!({"status": "cancelled"}),
                    ),
                ],
                None,
            )
            .unwrap();
        let found = store.past_events(now - Duration::days(400), 100).unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].title, "Gym");
        assert_eq!(found[0].location, "Pure Gym");
        assert_eq!(found[0].guests.len(), 1);
        assert_eq!(found[0].guests[0].email, "sam@example.com");
        assert_eq!(found[0].guests[0].name, "Sam Lee");
    }
}
