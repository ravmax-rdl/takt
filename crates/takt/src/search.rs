//! What the palette finds: events in the cache, and which of its commands
//! match what was typed. Pure: no GPUI types.

use std::collections::HashMap;
use std::path::Path;

use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::Tz;
use takt_store::{Store, StoreError};

use crate::agenda::{RowKey, Styling, day_span, event_key, header, label_for, title_of};

/// An event whose title matched.
#[derive(Debug, Clone, PartialEq)]
pub struct FoundEvent {
    pub key: RowKey,
    pub title: String,
    /// The day it starts, to go to.
    pub date: NaiveDate,
    /// "Tue 20 Oct · 09:00–10:00".
    pub when: String,
    pub color: u32,
    /// It is over.
    pub past: bool,
}

/// Finds events by title, the next ones first.
pub fn find_events(
    db: &Path,
    text: &str,
    now: DateTime<Utc>,
    tz: Tz,
    use_24h: bool,
    limit: usize,
) -> Result<Vec<FoundEvent>, StoreError> {
    let store = Store::open_read_only(db)?;
    let occurrences = store.search_events(text, now, tz, limit)?;
    let accounts = store.accounts()?;
    let calendars = store.calendars(None)?;
    let mut palettes = HashMap::new();
    for a in &accounts {
        palettes.insert(a.account_id.clone(), store.palette(&a.account_id)?);
    }
    let styling = Styling::new(&accounts, &calendars, &palettes);
    let today = now.with_timezone(&tz).date_naive();
    Ok(occurrences
        .iter()
        .map(|o| {
            let (first, last) = day_span(&o.start, &o.end, tz);
            let (_, time) = label_for(o, first, first, last, tz, use_24h);
            FoundEvent {
                key: event_key(o),
                title: title_of(o),
                date: first,
                when: format!("{} · {time}", header(first, today)),
                color: styling.color(o),
                past: takt_store::display_instant(&o.end, tz) <= now,
            }
        })
        .collect())
}

/// Whether every word of `query` begins a word of `text`, ignoring case.
pub fn matches_words(query: &str, text: &str) -> bool {
    let text = text.to_lowercase();
    // The query is cut into words the way the text is, so "to-do" finds "To-do".
    query
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|typed| !typed.is_empty())
        .all(|typed| {
            text.split(|c: char| !c.is_alphanumeric())
                .any(|word| word.starts_with(typed))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_match_from_their_start_in_any_order() {
        assert!(matches_words("", "New event"));
        assert!(matches_words("ev new", "New event"));
        assert!(matches_words("ROSÉ", "Theme: Rosé"));
        assert!(!matches_words("vent", "New event"));
        assert!(!matches_words("new task", "New event"));
        // Punctuation in what was typed does not hide a match.
        assert!(matches_words("to-do", "New to-do"));
        assert!(matches_words("new, ev", "New event"));
    }

    #[test]
    fn found_events_say_when_they_are() {
        use serde_json::json;
        use takt_google::model::{CalendarListEntry, Item};

        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("takt.sqlite3");
        let mut store = Store::open(&db).unwrap();
        store.upsert_account("acc", "me@example.com").unwrap();
        let calendar: Item<CalendarListEntry> = Item::from_value(json!({
            "id": "cal", "selected": true, "timeZone": "UTC", "backgroundColor": "#336699"
        }))
        .unwrap();
        store
            .apply_calendar_list_page("acc", &[calendar], None)
            .unwrap();
        let events = [
            json!({
                "id": "today", "summary": "Design review",
                "start": {"dateTime": "2026-10-20T15:00:00Z"},
                "end": {"dateTime": "2026-10-20T16:00:00Z"}
            }),
            json!({
                "id": "past", "summary": "Design offsite",
                "start": {"date": "2025-10-01"}, "end": {"date": "2025-10-03"}
            }),
        ]
        .map(|e| Item::from_value(e).unwrap());
        store
            .apply_events_page("acc", "cal", &events, None)
            .unwrap();

        let now = "2026-10-20T12:00:00Z".parse().unwrap();
        let found = find_events(&db, "design", now, Tz::UTC, true, 10).unwrap();
        let shown: Vec<_> = found
            .iter()
            .map(|e| (e.title.as_str(), e.when.as_str(), e.color, e.past))
            .collect();
        assert_eq!(
            shown,
            [
                (
                    "Design review",
                    "Today · Tue 20 Oct · 15:00–16:00",
                    0x336699,
                    false
                ),
                ("Design offsite", "Wed 1 Oct 2025 · All day", 0x336699, true),
            ]
        );
        assert_eq!(found[1].date, "2025-10-01".parse().unwrap());
    }
}
