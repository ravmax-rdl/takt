//! Reading the cache for [`crate::insights`]: which calendars take part, and
//! the events of a stretch of days. It opens its own read-only connection, so
//! it runs on a background thread.

use std::collections::HashMap;
use std::path::Path;

use chrono::NaiveDate;
use chrono_tz::Tz;
use takt_store::{Store, StoreError, local_days};

use crate::agenda::{DEFAULT_COLOR, parse_hex};
use crate::insights::Event;

/// A calendar that takes part: shown in takt, so its events are in the grid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarInfo {
    pub account_id: String,
    pub calendar_id: String,
    pub name: String,
    /// 0xRRGGBB as Google gives it.
    pub color: u32,
}

impl CalendarInfo {
    /// What a choice to hide this calendar in the charts is remembered by.
    pub fn key(&self) -> (String, String) {
        (self.account_id.clone(), self.calendar_id.clone())
    }
}

/// What one read found. Event calendars index into `calendars`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Read {
    pub calendars: Vec<CalendarInfo>,
    pub events: Vec<Event>,
}

/// The events of the days `from..to`. `titles` is false for a read that only
/// wants hours.
pub fn read(
    db: &Path,
    tz: Tz,
    from: NaiveDate,
    to: NaiveDate,
    titles: bool,
) -> Result<Read, StoreError> {
    let store = Store::open_read_only(db)?;
    let calendars: Vec<CalendarInfo> = store
        .calendars(None)?
        .into_iter()
        .filter(|calendar| calendar.visible)
        .map(|calendar| CalendarInfo {
            color: calendar
                .background_color
                .as_deref()
                .and_then(parse_hex)
                .unwrap_or(DEFAULT_COLOR),
            name: calendar.summary,
            account_id: calendar.account_id,
            calendar_id: calendar.calendar_id,
        })
        .collect();
    let index: HashMap<(&str, &str), usize> = calendars
        .iter()
        .enumerate()
        .map(|(ix, c)| ((c.account_id.as_str(), c.calendar_id.as_str()), ix))
        .collect();
    let occurrences = store.occurrences(&local_days(from, to, tz), tz)?;
    let events = occurrences
        .iter()
        .filter_map(|o| {
            let calendar = *index.get(&(o.account_id.as_str(), o.calendar_id.as_str()))?;
            Event::from_occurrence(o, calendar, titles)
        })
        .collect();
    Ok(Read { calendars, events })
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;
    use serde_json::{Value, json};
    use takt_google::model::{CalendarListEntry, EventFields, Item};

    use super::*;

    fn item(value: Value) -> Item<EventFields> {
        Item::from_value(value).unwrap()
    }

    fn calendar(id: &str, color: &str) -> Item<CalendarListEntry> {
        Item::from_value(json!({"id": id, "summary": id, "selected": true,
            "backgroundColor": color}))
        .unwrap()
    }

    fn timed(id: &str, title: &str, day: NaiveDate, hour: u32, minutes: i64) -> Value {
        let from = day.and_hms_opt(hour, 0, 0).unwrap().and_utc();
        json!({
            "id": id, "summary": title,
            "start": {"dateTime": from.to_rfc3339(), "timeZone": "UTC"},
            "end": {"dateTime": (from + TimeDelta::minutes(minutes)).to_rfc3339(), "timeZone": "UTC"}
        })
    }

    #[test]
    fn it_reads_guests_free_time_and_declines_from_the_cache() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("takt.sqlite3");
        let day = NaiveDate::from_ymd_opt(2026, 1, 7).unwrap();
        let mut store = Store::open(&db).unwrap();
        store.upsert_account("acc", "me@example.com").unwrap();
        store
            .apply_calendar_list_page(
                "acc",
                &[calendar("cal", "#33b679"), calendar("hidden", "#e67c73")],
                None,
            )
            .unwrap();
        store
            .set_calendar_visible("acc", "hidden", Some(false))
            .unwrap();
        let mut sync = timed("sync", "Sync", day, 10, 60);
        sync["attendees"] = json!([
            {"email": "me@example.com", "self": true, "responseStatus": "accepted"},
            {"email": "sam@example.com", "responseStatus": "accepted"}
        ]);
        let mut declined = timed("declined", "Declined", day, 11, 60);
        declined["attendees"] = json!([
            {"email": "me@example.com", "self": true, "responseStatus": "declined"}
        ]);
        let mut free = timed("free", "Free", day, 12, 60);
        free["transparency"] = json!("transparent");
        let mut own = timed("own", "Own", day, 13, 60);
        own["attendees"] = json!([{"email": "me@example.com", "self": true}]);
        store
            .apply_events_page("acc", "cal", &[sync, declined, free, own].map(item), None)
            .unwrap();
        store
            .apply_events_page(
                "acc",
                "hidden",
                &[item(timed("h", "Hidden", day, 9, 30))],
                None,
            )
            .unwrap();
        let read = read(&db, chrono_tz::UTC, day, day + TimeDelta::days(1), true).unwrap();
        assert_eq!(read.calendars.len(), 1);
        assert_eq!(read.calendars[0].color, 0x33b679);
        let titles: Vec<_> = read
            .events
            .iter()
            .map(|e| (e.title.as_deref().unwrap(), e.guests))
            .collect();
        assert_eq!(titles, [("Sync", 1), ("Own", 0)]);
        let without =
            super::read(&db, chrono_tz::UTC, day, day + TimeDelta::days(1), false).unwrap();
        assert!(without.events.iter().all(|e| e.title.is_none()));
    }
}
