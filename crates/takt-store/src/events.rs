use chrono_tz::Tz;
use rusqlite::{OptionalExtension, Transaction, params};
use takt_google::model::{EventFields, Item};

use crate::convert::{EventIndex, Kind, encode_when, exception_of, span_of, when_of, zone};
use crate::{ChangeSet, Store, StoreError, TimeSpan, When};

const UPSERT_EVENT: &str = "
INSERT INTO events (account_id, calendar_id, event_id, raw_json, kind, status, ical_uid, recurring_event_id,
                    original_start, start_utc, end_utc, all_day, series_end_utc, etag, updated)
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
ON CONFLICT (account_id, calendar_id, event_id) DO UPDATE SET
    raw_json = excluded.raw_json, kind = excluded.kind, status = excluded.status, ical_uid = excluded.ical_uid,
    recurring_event_id = excluded.recurring_event_id, original_start = excluded.original_start,
    start_utc = excluded.start_utc, end_utc = excluded.end_utc, all_day = excluded.all_day,
    series_end_utc = excluded.series_end_utc, etag = excluded.etag, updated = excluded.updated";

impl Store {
    pub fn events_sync_token(
        &self,
        account_id: &str,
        calendar_id: &str,
    ) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT events_sync_token FROM calendars WHERE account_id = ?1 AND calendar_id = ?2",
                params![account_id, calendar_id],
                |row| row.get(0),
            )
            .optional()?
            .flatten())
    }

    /// Applies one page of `events.list` in a single transaction. The sync
    /// token is written only when the page carries one (the last page).
    pub fn apply_events_page(
        &mut self,
        account_id: &str,
        calendar_id: &str,
        items: &[Item<EventFields>],
        next_sync_token: Option<&str>,
    ) -> Result<ChangeSet, StoreError> {
        let tx = self.conn.transaction()?;
        let fallback = calendar_zone(&tx, account_id, calendar_id)?;
        let mut changes = ChangeSet::default();
        for item in items {
            let f = &item.fields;
            if let Some(old) = stored_span(&tx, account_id, calendar_id, &f.id)? {
                changes.touch_calendar(calendar_id, Some(old));
            }
            if f.is_cancelled() && f.recurring_event_id.is_none() {
                // A cancelled series may arrive as only {id, status}; remove its exceptions too,
                // reporting where they were (a moved one can sit outside the series' span).
                for span in exception_spans(&tx, account_id, calendar_id, &f.id)? {
                    changes.touch_calendar(calendar_id, Some(span));
                }
                tx.execute(
                    "DELETE FROM events WHERE account_id = ?1 AND calendar_id = ?2
                       AND (event_id = ?3 OR recurring_event_id = ?3)",
                    params![account_id, calendar_id, f.id],
                )?;
                continue;
            }
            let index = EventIndex::of(f, fallback);
            if let (Some(series_id), Some(exception)) = (&f.recurring_event_id, exception_of(f)) {
                let series = series_duration(&tx, account_id, calendar_id, series_id, items)?;
                let own = index.start_utc.zip(index.end_utc).map(|(s, e)| e - s);
                let length = series.or(own).unwrap_or(0);
                // The slot the instance moved out of (or was cancelled from) changes too.
                let original = exception.original_start.as_utc().timestamp();
                if let Some(span) = span_of(
                    Kind::Exception,
                    Some(original),
                    Some(original + length),
                    exception.original_start.is_all_day(),
                    None,
                ) {
                    changes.touch_calendar(calendar_id, Some(span));
                }
            }
            if let Some(span) = index.span() {
                changes.touch_calendar(calendar_id, Some(span));
            }
            tx.execute(
                UPSERT_EVENT,
                params![
                    account_id,
                    calendar_id,
                    f.id,
                    item.raw.to_string(),
                    index.kind.as_str(),
                    f.status,
                    f.ical_uid,
                    f.recurring_event_id,
                    index.original_start,
                    index.start_utc,
                    index.end_utc,
                    index.all_day,
                    index.series_end_utc,
                    f.etag,
                    f.updated.map(|u| u.to_rfc3339()),
                ],
            )?;
        }
        if let Some(token) = next_sync_token {
            tx.execute(
                "UPDATE calendars SET events_sync_token = ?3 WHERE account_id = ?1 AND calendar_id = ?2",
                params![account_id, calendar_id, token],
            )?;
        }
        tx.commit()?;
        Ok(changes)
    }

    /// Stores one event as Google returned it from a write. The calendar's
    /// sync token is left alone, so the next sync returns the event again and
    /// stores the same row.
    pub fn apply_event(
        &mut self,
        account_id: &str,
        calendar_id: &str,
        item: &Item<EventFields>,
    ) -> Result<ChangeSet, StoreError> {
        self.apply_events_page(account_id, calendar_id, std::slice::from_ref(item), None)
    }

    /// Records a delete Google accepted, the way the next sync would: a
    /// single event or a series goes (a series with its exceptions), and an
    /// occurrence of a series stays as a cancelled exception that hides it.
    ///
    /// `instance` names the series and original start of an occurrence that
    /// has no row of its own yet. Empty when there is nothing to record.
    pub fn mark_event_deleted(
        &mut self,
        account_id: &str,
        calendar_id: &str,
        event_id: &str,
        instance: Option<(&str, When)>,
    ) -> Result<ChangeSet, StoreError> {
        let cancelled = match (self.event_raw(account_id, calendar_id, event_id)?, instance) {
            (Some(mut raw), _) => {
                raw["status"] = "cancelled".into();
                raw
            }
            (None, Some((series_id, original_start))) => {
                let key = if original_start.is_all_day() {
                    "date"
                } else {
                    "dateTime"
                };
                serde_json::json!({
                    "id": event_id,
                    "status": "cancelled",
                    "recurringEventId": series_id,
                    "originalStartTime": {key: encode_when(&original_start)},
                })
            }
            (None, None) => return Ok(ChangeSet::default()),
        };
        let item = Item::from_value(cancelled).map_err(|e| StoreError::Corrupt(e.to_string()))?;
        self.apply_event(account_id, calendar_id, &item)
    }

    /// After a 410: forget the calendar's events and token so it fully re-syncs.
    pub fn reset_calendar_events(
        &mut self,
        account_id: &str,
        calendar_id: &str,
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM events WHERE account_id = ?1 AND calendar_id = ?2",
            params![account_id, calendar_id],
        )?;
        tx.execute(
            "UPDATE calendars SET events_sync_token = NULL WHERE account_id = ?1 AND calendar_id = ?2",
            params![account_id, calendar_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn event_raw(
        &self,
        account_id: &str,
        calendar_id: &str,
        event_id: &str,
    ) -> Result<Option<serde_json::Value>, StoreError> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT raw_json FROM events WHERE account_id = ?1 AND calendar_id = ?2 AND event_id = ?3",
                params![account_id, calendar_id, event_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(raw.map(|text| serde_json::from_str(&text)).transpose()?)
    }

    /// The rows of a series' occurrences that were changed or deleted on
    /// their own, as Google sent them, in the order of their original starts.
    pub fn exception_raws(
        &self,
        account_id: &str,
        calendar_id: &str,
        series_id: &str,
    ) -> Result<Vec<serde_json::Value>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT raw_json FROM events
             WHERE account_id = ?1 AND calendar_id = ?2 AND recurring_event_id = ?3
             ORDER BY original_start, event_id",
        )?;
        let rows = stmt.query_map(params![account_id, calendar_id, series_id], |row| {
            row.get::<_, String>(0)
        })?;
        let mut out = Vec::new();
        for text in rows {
            out.push(serde_json::from_str(&text?)?);
        }
        Ok(out)
    }

    pub fn event_ids(
        &self,
        account_id: &str,
        calendar_id: &str,
    ) -> Result<Vec<String>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT event_id FROM events WHERE account_id = ?1 AND calendar_id = ?2 ORDER BY event_id",
        )?;
        let rows = stmt.query_map(params![account_id, calendar_id], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

pub(crate) fn calendar_zone(
    tx: &Transaction<'_>,
    account_id: &str,
    calendar_id: &str,
) -> Result<Tz, StoreError> {
    let name: Option<String> = tx
        .query_row(
            "SELECT time_zone FROM calendars WHERE account_id = ?1 AND calendar_id = ?2",
            params![account_id, calendar_id],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    Ok(zone(name.as_deref()).unwrap_or(Tz::UTC))
}

fn stored_span(
    tx: &Transaction<'_>,
    account_id: &str,
    calendar_id: &str,
    event_id: &str,
) -> Result<Option<TimeSpan>, StoreError> {
    let row = tx
        .query_row(
            "SELECT kind, start_utc, end_utc, all_day, series_end_utc FROM events
             WHERE account_id = ?1 AND calendar_id = ?2 AND event_id = ?3",
            params![account_id, calendar_id, event_id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<i64>>(1)?,
                    row.get::<_, Option<i64>>(2)?,
                    row.get::<_, bool>(3)?,
                    row.get::<_, Option<i64>>(4)?,
                ))
            },
        )
        .optional()?;
    Ok(row.and_then(|(kind, start, end, all_day, series_end)| {
        span_of(Kind::parse(&kind), start, end, all_day, series_end)
    }))
}

/// How long one instance of a series lasts, in seconds: from the series in
/// this page if it is there (it is newer), else from the stored series row.
fn series_duration(
    tx: &Transaction<'_>,
    account_id: &str,
    calendar_id: &str,
    series_id: &str,
    page: &[Item<EventFields>],
) -> Result<Option<i64>, StoreError> {
    let in_page = page
        .iter()
        .map(|item| &item.fields)
        .find(|f| f.id == series_id && f.recurring_event_id.is_none() && !f.is_cancelled())
        .and_then(|f| {
            let start = f.start.as_ref().and_then(when_of)?;
            let end = f.end.as_ref().and_then(when_of)?;
            Some(end.as_utc().timestamp() - start.as_utc().timestamp())
        });
    if in_page.is_some() {
        return Ok(in_page);
    }
    Ok(tx
        .query_row(
            "SELECT end_utc - start_utc FROM events
             WHERE account_id = ?1 AND calendar_id = ?2 AND event_id = ?3 AND kind = 'master'",
            params![account_id, calendar_id, series_id],
            |row| row.get::<_, Option<i64>>(0),
        )
        .optional()?
        .flatten())
}

/// The stored spans of a series' exceptions.
fn exception_spans(
    tx: &Transaction<'_>,
    account_id: &str,
    calendar_id: &str,
    series_id: &str,
) -> Result<Vec<TimeSpan>, StoreError> {
    let mut stmt = tx.prepare(
        "SELECT start_utc, end_utc, all_day FROM events
         WHERE account_id = ?1 AND calendar_id = ?2 AND recurring_event_id = ?3",
    )?;
    let rows = stmt.query_map(params![account_id, calendar_id, series_id], |row| {
        Ok((
            row.get::<_, Option<i64>>(0)?,
            row.get::<_, Option<i64>>(1)?,
            row.get::<_, bool>(2)?,
        ))
    })?;
    let mut spans = Vec::new();
    for row in rows {
        let (start, end, all_day) = row?;
        spans.extend(span_of(Kind::Exception, start, end, all_day, None));
    }
    Ok(spans)
}
