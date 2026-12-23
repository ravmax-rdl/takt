//! Finding events by title.

use std::collections::HashSet;

use chrono::{DateTime, TimeDelta, Utc};
use chrono_tz::Tz;
use rusqlite::params;
use takt_recur::Range;

use crate::convert::when_of;
use crate::query::{Row, VISIBLE, occurrence};
use crate::{Occurrence, Store, StoreError, display_instant};

/// How far ahead or back of now a series is followed to its nearest
/// occurrence: past the next one of a yearly event.
const REACH: TimeDelta = TimeDelta::days(400);
/// Most series repeat within this, and expanding less is quicker.
const SOON: TimeDelta = TimeDelta::days(35);
/// How many matching series are expanded at most.
const MAX_SERIES: usize = 300;

/// A row whose title matches.
struct Match {
    rowid: i64,
    kind: String,
    start: i64,
    end: i64,
    /// The account, calendar and event it is an exception of, or is.
    series: (String, String, String),
}

impl Store {
    /// Visible events whose title holds every word of `text`, ignoring case.
    /// An event that repeats is listed once, at the occurrence nearest to
    /// `now`. What is still to come is first, soonest at the top; then the
    /// past, latest at the top.
    pub fn search_events(
        &self,
        text: &str,
        now: DateTime<Utc>,
        tz: Tz,
        limit: usize,
    ) -> Result<Vec<Occurrence>, StoreError> {
        let text = text.to_lowercase();
        let words: Vec<&str> = text.split_whitespace().collect();
        if words.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let mut matches = self.title_matches(&words)?;
        let series: HashSet<_> = matches
            .iter()
            .filter(|m| m.kind == "master")
            .map(|m| m.series.clone())
            .collect();
        let masters: Vec<Match> = matches
            .extract_if(.., |m| m.kind == "master")
            .take(MAX_SERIES)
            .collect();
        // An instance changed on its own comes with its series.
        matches.retain(|m| m.kind == "single" || !series.contains(&m.series));

        let now_s = now.timestamp();
        // All-day dates are stored as UTC midnight, so near `now` this may be
        // a day off; the order is settled on exact times below.
        let (mut ahead, mut past): (Vec<_>, Vec<_>) = matches
            .into_iter()
            .filter(|m| m.kind != "master")
            .partition(|m| m.end + 86_400 > now_s);
        ahead.sort_by_key(|m| m.start);
        past.sort_by_key(|m| std::cmp::Reverse(m.start));
        ahead.truncate(limit + 20);
        past.truncate(limit);

        let mut found = Vec::new();
        for m in ahead.iter().chain(&past) {
            let row = self.event_row(m.rowid)?;
            let f = &row.fields;
            if let (Some(start), Some(end)) = (
                f.start.as_ref().and_then(when_of),
                f.end.as_ref().and_then(when_of),
            ) {
                let instance = f.id.clone();
                found.push(occurrence(&row, &f.id, instance, start, end, f, false));
            }
        }
        for m in &masters {
            let row = self.event_row(m.rowid)?;
            found.extend(self.nearest(&row, m.start, now, tz)?);
        }

        let upcoming = |o: &Occurrence| display_instant(&o.end, tz) > now;
        found.sort_by_key(|o| {
            let start = display_instant(&o.start, tz).timestamp();
            let ahead = upcoming(o);
            (
                !ahead,
                if ahead { start } else { -start },
                o.instance_id.clone(),
            )
        });
        found.truncate(limit);
        Ok(found)
    }

    fn title_matches(&self, words: &[&str]) -> Result<Vec<Match>, StoreError> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT e.rowid, e.kind, COALESCE(e.start_utc, 0), COALESCE(e.end_utc, 0),
                    e.account_id, e.calendar_id, COALESCE(e.recurring_event_id, e.event_id),
                    json_extract(e.raw_json, '$.summary')
             {VISIBLE} AND (e.status IS NULL OR e.status != 'cancelled')"
        ))?;
        let mut rows = stmt.query([])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            // Compared here, not with LIKE: that ignores case only for ASCII,
            // and gives % and _ a meaning.
            let Some(title) = row.get::<_, Option<String>>(7)? else {
                continue;
            };
            let title = title.to_lowercase();
            if words.iter().all(|word| title.contains(word)) {
                out.push(Match {
                    rowid: row.get(0)?,
                    kind: row.get(1)?,
                    start: row.get(2)?,
                    end: row.get(3)?,
                    series: (row.get(4)?, row.get(5)?, row.get(6)?),
                });
            }
        }
        Ok(out)
    }

    fn event_row(&self, rowid: i64) -> Result<Row, StoreError> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT e.account_id, e.calendar_id, c.time_zone, e.raw_json
             FROM events e JOIN calendars c
             ON c.account_id = e.account_id AND c.calendar_id = e.calendar_id
             WHERE e.rowid = ?1",
        )?;
        let (account_id, calendar_id, calendar_tz, raw) =
            stmt.query_row(params![rowid], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get::<_, String>(3)?,
                ))
            })?;
        Ok(Row {
            account_id,
            calendar_id,
            calendar_tz,
            fields: serde_json::from_str(&raw)?,
        })
    }

    /// The occurrence of a series under way or next at `now`, else its last
    /// one before.
    fn nearest(
        &self,
        master: &Row,
        start: i64,
        now: DateTime<Utc>,
        tz: Tz,
    ) -> Result<Option<Occurrence>, StoreError> {
        // A series that has not begun is looked at from its beginning.
        let begins = DateTime::from_timestamp(start, 0).unwrap_or(now) - TimeDelta::days(1);
        let from = now.max(begins);
        for reach in [SOON, REACH] {
            let mut out = Vec::new();
            let range = Range {
                start: from,
                end: from + reach,
            };
            self.expand_series(master, &range, &mut out)?;
            let next = out
                .into_iter()
                .filter(|o| display_instant(&o.end, tz) > now)
                .min_by_key(|o| display_instant(&o.start, tz));
            if next.is_some() {
                return Ok(next);
            }
        }
        let mut out = Vec::new();
        let range = Range {
            start: now - REACH,
            end: now + TimeDelta::days(1),
        };
        self.expand_series(master, &range, &mut out)?;
        Ok(out
            .into_iter()
            .max_by_key(|o| display_instant(&o.start, tz)))
    }
}
