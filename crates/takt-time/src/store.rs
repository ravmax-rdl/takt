//! `time.sqlite3`: tracked time, in a file of its own.
//!
//! The Google cache can be deleted and read again from Google. Tracked time
//! exists nowhere else, so it is never kept with the cache.

use std::path::Path;
use std::time::Duration;

use chrono::{DateTime, TimeZone as _, Utc};
use rusqlite::{Connection, OptionalExtension as _, Row, params};
use rusqlite_migration::{M, Migrations};

use crate::entry::{Added, Entry, NewEntry, Origin, Recent};

#[derive(Debug, thiserror::Error)]
pub enum TimeError {
    #[error("the time database failed: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("the time database cannot be set up: {0}")]
    Migration(#[from] rusqlite_migration::Error),
    #[error("{0}")]
    Io(String),
    #[error("no such entry")]
    Missing,
    #[error("an entry has to end after it starts")]
    Backwards,
}

fn migrations() -> Migrations<'static> {
    Migrations::new(vec![M::up(include_str!("../migrations/001_init.sql"))])
}

/// The file's name in takt's data folder.
pub const FILE_NAME: &str = "time.sqlite3";

const COLUMNS: &str = "id, title, start_at, end_at, account_id, calendar_id, color, origin, \
     origin_account_id, origin_container_id, origin_id, origin_instance_id, \
     added_account_id, added_calendar_id, added_event_id, note";

pub struct TimeStore {
    conn: Connection,
}

fn instant(seconds: i64) -> DateTime<Utc> {
    Utc.timestamp_opt(seconds, 0).single().unwrap_or_default()
}

fn entry_of(row: &Row) -> rusqlite::Result<Entry> {
    let text = |ix: usize| row.get::<_, Option<String>>(ix);
    let origin = match row.get::<_, String>(7)?.as_str() {
        "event" => match (text(8)?, text(9)?, text(10)?) {
            (Some(account_id), Some(calendar_id), Some(event_id)) => Origin::Event {
                instance_id: text(11)?.unwrap_or_else(|| event_id.clone()),
                account_id,
                calendar_id,
                event_id,
            },
            _ => Origin::Free,
        },
        "task" => match (text(8)?, text(9)?, text(10)?) {
            (Some(account_id), Some(list_id), Some(task_id)) => Origin::Task {
                account_id,
                list_id,
                task_id,
            },
            _ => Origin::Free,
        },
        _ => Origin::Free,
    };
    let added = match (text(12)?, text(13)?, text(14)?) {
        (Some(account_id), Some(calendar_id), Some(event_id)) => Some(Added {
            account_id,
            calendar_id,
            event_id,
        }),
        _ => None,
    };
    Ok(Entry {
        id: row.get(0)?,
        title: row.get(1)?,
        start: instant(row.get(2)?),
        end: row.get::<_, Option<i64>>(3)?.map(instant),
        account_id: text(4)?,
        calendar_id: text(5)?,
        color: row.get::<_, Option<i64>>(6)?.map(|c| c as u32 & 0xff_ffff),
        from: origin,
        added,
        note: row.get(15)?,
    })
}

/// The columns an origin is stored in.
fn origin_columns(origin: &Origin) -> (&'static str, [Option<&str>; 4]) {
    match origin {
        Origin::Free => ("free", [None; 4]),
        Origin::Event {
            account_id,
            calendar_id,
            event_id,
            instance_id,
        } => (
            "event",
            [
                Some(account_id),
                Some(calendar_id),
                Some(event_id),
                Some(instance_id),
            ],
        ),
        Origin::Task {
            account_id,
            list_id,
            task_id,
        } => (
            "task",
            [Some(account_id), Some(list_id), Some(task_id), None],
        ),
    }
}

impl TimeStore {
    /// Opens the database, creating and migrating it when needed.
    pub fn open(path: &Path) -> Result<Self, TimeError> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| TimeError::Io(e.to_string()))?;
        }
        let conn = Connection::open(path)?;
        let _: String =
            conn.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self, TimeError> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(mut conn: Connection) -> Result<Self, TimeError> {
        conn.busy_timeout(Duration::from_secs(5))?;
        migrations().to_latest(&mut conn)?;
        Ok(Self { conn })
    }

    pub fn get(&self, id: i64) -> Result<Option<Entry>, TimeError> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM entries WHERE id = ?1"),
                [id],
                entry_of,
            )
            .optional()?)
    }

    /// The entry that is running, if one is.
    pub fn running(&self) -> Result<Option<Entry>, TimeError> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM entries WHERE end_at IS NULL"),
                [],
                entry_of,
            )
            .optional()?)
    }

    /// Starts an entry at `now`. One that was running stops at `now`: only
    /// one runs at a time.
    pub fn start(&mut self, new: NewEntry, now: DateTime<Utc>) -> Result<Entry, TimeError> {
        self.start_at(new, now, now)
    }

    /// Starts an entry that began at `start`, which may be earlier than
    /// `now`. The running one stops at `start`, or, when that is before it
    /// began, is dropped.
    pub fn start_at(
        &mut self,
        new: NewEntry,
        start: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Result<Entry, TimeError> {
        let tx = self.conn.transaction()?;
        stop_running(&tx, start.min(now))?;
        let id = insert(&tx, &new, start, None)?;
        tx.commit()?;
        self.get(id)?.ok_or(TimeError::Missing)
    }

    /// Ends the running entry at `now`. An entry that has not lasted a
    /// second is dropped instead of left as a line of nothing.
    pub fn stop(&mut self, now: DateTime<Utc>) -> Result<Option<Entry>, TimeError> {
        let Some(running) = self.running()? else {
            return Ok(None);
        };
        let tx = self.conn.transaction()?;
        stop_running(&tx, now)?;
        tx.commit()?;
        self.get(running.id)
    }

    /// An entry that is over already.
    pub fn insert_finished(
        &mut self,
        new: NewEntry,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<Entry, TimeError> {
        if end <= start {
            return Err(TimeError::Backwards);
        }
        let id = insert(&self.conn, &new, start, Some(end))?;
        self.get(id)?.ok_or(TimeError::Missing)
    }

    /// Writes what can be edited: title, times, calendar, colour and note. An
    /// entry that runs keeps running; one that is over has to end after it
    /// starts. Whether it runs is what the row says now, not what the caller
    /// saw when it read the entry: a form that was opened while the timer ran
    /// does not start a stopped entry again, and one that kept no end does not
    /// take the end of a stopped entry away.
    pub fn update(&mut self, entry: &Entry) -> Result<Entry, TimeError> {
        let stored = self.get(entry.id)?.ok_or(TimeError::Missing)?;
        let end = match stored.end {
            None => None,
            Some(kept) => Some(entry.end.unwrap_or(kept)),
        };
        if end.is_some_and(|end| end <= entry.start) {
            return Err(TimeError::Backwards);
        }
        let changed = self.conn.execute(
            "UPDATE entries SET title = ?2, start_at = ?3, end_at = ?4, account_id = ?5, \
             calendar_id = ?6, color = ?7, note = ?8 WHERE id = ?1",
            params![
                entry.id,
                entry.title,
                entry.start.timestamp(),
                end.map(|end| end.timestamp()),
                entry.account_id,
                entry.calendar_id,
                entry.color.map(i64::from),
                entry.note,
            ],
        )?;
        if changed == 0 {
            return Err(TimeError::Missing);
        }
        self.get(entry.id)?.ok_or(TimeError::Missing)
    }

    pub fn delete(&mut self, id: i64) -> Result<bool, TimeError> {
        Ok(self
            .conn
            .execute("DELETE FROM entries WHERE id = ?1", [id])?
            > 0)
    }

    /// Records where the entry went in a calendar.
    pub fn set_added(&mut self, id: i64, added: Option<&Added>) -> Result<(), TimeError> {
        let changed = self.conn.execute(
            "UPDATE entries SET added_account_id = ?2, added_calendar_id = ?3, \
             added_event_id = ?4 WHERE id = ?1",
            params![
                id,
                added.map(|a| &a.account_id),
                added.map(|a| &a.calendar_id),
                added.map(|a| &a.event_id)
            ],
        )?;
        if changed == 0 {
            return Err(TimeError::Missing);
        }
        Ok(())
    }

    /// Entries that overlap `from..to`, earliest first. One that runs ends at
    /// `now` for this.
    pub fn between(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Result<Vec<Entry>, TimeError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM entries \
             WHERE start_at < ?2 AND COALESCE(end_at, MAX(?3, start_at)) > ?1 \
             ORDER BY start_at, id"
        ))?;
        let rows = statement.query_map(
            params![from.timestamp(), to.timestamp(), now.timestamp()],
            entry_of,
        )?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Titles used before, the latest first, once each however it is
    /// spelled in capitals. Empty titles are left out.
    pub fn recent(&self, limit: usize) -> Result<Vec<Recent>, TimeError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM entries WHERE title <> '' ORDER BY start_at DESC, id DESC \
             LIMIT 400"
        ))?;
        let rows = statement.query_map([], entry_of)?;
        let mut recent: Vec<Recent> = Vec::new();
        for entry in rows {
            let entry = entry?;
            if recent.len() >= limit {
                break;
            }
            if recent
                .iter()
                .any(|r| r.title.to_lowercase() == entry.title.to_lowercase())
            {
                continue;
            }
            recent.push(Recent {
                title: entry.title,
                account_id: entry.account_id,
                calendar_id: entry.calendar_id,
                color: entry.color,
                last: entry.start,
            });
        }
        Ok(recent)
    }

    /// Takes `gap_start..gap_end` out of an entry: it ends at `gap_start`,
    /// and a second one with the same title and calendar covers what was
    /// after the gap, running if the first did. A gap at the very start or
    /// end only shortens it. Returns the entries that remain, in time order.
    pub fn take_out(
        &mut self,
        id: i64,
        gap_start: DateTime<Utc>,
        gap_end: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Result<Vec<Entry>, TimeError> {
        let entry = self.get(id)?.ok_or(TimeError::Missing)?;
        let end = entry.end_or(now);
        let (gap_start, gap_end) = (gap_start.max(entry.start), gap_end.min(end));
        if gap_end <= gap_start {
            return Ok(vec![entry]);
        }
        let tx = self.conn.transaction()?;
        let kept_first = gap_start > entry.start;
        let kept_second = gap_end < end || (entry.is_running() && gap_end <= now);
        let mut ids = Vec::new();
        match (kept_first, kept_second) {
            (false, false) => {
                tx.execute("DELETE FROM entries WHERE id = ?1", [id])?;
            }
            (true, false) => {
                tx.execute(
                    "UPDATE entries SET end_at = ?2 WHERE id = ?1",
                    params![id, gap_start.timestamp()],
                )?;
                ids.push(id);
            }
            (false, true) => {
                tx.execute(
                    "UPDATE entries SET start_at = ?2 WHERE id = ?1",
                    params![id, gap_end.timestamp()],
                )?;
                ids.push(id);
            }
            (true, true) => {
                // The one that runs, if any, must be the later one.
                let later_end = entry.end;
                tx.execute(
                    "UPDATE entries SET end_at = ?2 WHERE id = ?1",
                    params![id, gap_start.timestamp()],
                )?;
                let copy = NewEntry {
                    title: entry.title.clone(),
                    account_id: entry.account_id.clone(),
                    calendar_id: entry.calendar_id.clone(),
                    color: entry.color,
                    from: entry.from.clone(),
                    note: entry.note.clone(),
                };
                let second = insert(&tx, &copy, gap_end, later_end)?;
                ids.push(id);
                ids.push(second);
            }
        }
        tx.commit()?;
        let mut left = Vec::new();
        for id in ids {
            left.extend(self.get(id)?);
        }
        Ok(left)
    }

    /// Notes that takt was running at `now`, so that a crash or a shutdown
    /// leaves a trace of when the timer last had an owner.
    pub fn touch_seen(&mut self, now: DateTime<Utc>) -> Result<(), TimeError> {
        self.conn.execute(
            "INSERT INTO meta (key, value) VALUES ('last_seen', ?1) \
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [now.timestamp().to_string()],
        )?;
        Ok(())
    }

    pub fn last_seen(&self) -> Result<Option<DateTime<Utc>>, TimeError> {
        let value: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'last_seen'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        Ok(value.and_then(|v| v.parse::<i64>().ok()).map(instant))
    }
}

/// Ends the running entry at `at`, or drops it when it lasted under a second.
fn stop_running(conn: &Connection, at: DateTime<Utc>) -> Result<(), TimeError> {
    conn.execute(
        "UPDATE entries SET end_at = ?1 WHERE end_at IS NULL AND start_at < ?1",
        [at.timestamp()],
    )?;
    conn.execute(
        "DELETE FROM entries WHERE end_at IS NULL AND start_at >= ?1",
        [at.timestamp()],
    )?;
    Ok(())
}

fn insert(
    conn: &Connection,
    new: &NewEntry,
    start: DateTime<Utc>,
    end: Option<DateTime<Utc>>,
) -> Result<i64, TimeError> {
    let (kind, [first, second, third, fourth]) = origin_columns(&new.from);
    conn.execute(
        "INSERT INTO entries (title, start_at, end_at, account_id, calendar_id, color, origin, \
         origin_account_id, origin_container_id, origin_id, origin_instance_id, note) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            new.title,
            start.timestamp(),
            end.map(|end| end.timestamp()),
            new.account_id,
            new.calendar_id,
            new.color.map(i64::from),
            kind,
            first,
            second,
            third,
            fourth,
            new.note,
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;

    use super::*;

    fn at(minutes: i64) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 21, 9, 0, 0).unwrap() + TimeDelta::minutes(minutes)
    }

    fn store() -> TimeStore {
        TimeStore::open_in_memory().unwrap()
    }

    #[test]
    fn starting_a_second_entry_stops_the_first() {
        let mut store = store();
        let first = store.start(NewEntry::titled("Write"), at(0)).unwrap();
        assert!(first.is_running());
        let second = store.start(NewEntry::titled("Review"), at(30)).unwrap();
        assert_eq!(store.running().unwrap().unwrap().id, second.id);
        let stopped = store.get(first.id).unwrap().unwrap();
        assert_eq!(stopped.end, Some(at(30)));
        let all = store.between(at(-60), at(600), at(90)).unwrap();
        assert_eq!(all.iter().filter(|e| e.is_running()).count(), 1);
    }

    #[test]
    fn an_entry_that_lasted_no_time_is_dropped() {
        let mut store = store();
        store.start(NewEntry::titled("Oops"), at(0)).unwrap();
        assert_eq!(store.stop(at(0)).unwrap(), None);
        assert!(store.between(at(-60), at(60), at(0)).unwrap().is_empty());
        store.start(NewEntry::titled("A"), at(10)).unwrap();
        store.start(NewEntry::titled("B"), at(10)).unwrap();
        let all = store.between(at(-60), at(600), at(20)).unwrap();
        assert_eq!(all.len(), 1, "A never lasted");
        assert_eq!(all[0].title, "B");
    }

    #[test]
    fn a_running_entry_survives_reopening_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let id = {
            let mut store = TimeStore::open(&path).unwrap();
            store
                .start(NewEntry::titled("Long task"), at(0))
                .unwrap()
                .id
        };
        let store = TimeStore::open(&path).unwrap();
        let running = store.running().unwrap().expect("still running");
        assert_eq!(running.id, id);
        assert_eq!(running.start, at(0));
    }

    #[test]
    fn two_running_entries_cannot_be_stored() {
        let mut store = store();
        store.start(NewEntry::titled("A"), at(0)).unwrap();
        let again = insert(&store.conn, &NewEntry::titled("B"), at(5), None);
        assert!(again.is_err(), "the index allows one that runs");
    }

    #[test]
    fn origins_and_the_added_event_round_trip() {
        let mut store = store();
        let new = NewEntry {
            title: "Standup".into(),
            account_id: Some("work".into()),
            calendar_id: Some("work".into()),
            color: Some(0xe67c73),
            from: Origin::Event {
                account_id: "work".into(),
                calendar_id: "work".into(),
                event_id: "standup".into(),
                instance_id: "standup_20261221T090000Z".into(),
            },
            note: "daily".into(),
        };
        let entry = store.insert_finished(new, at(0), at(15)).unwrap();
        assert_eq!(entry.color, Some(0xe67c73));
        assert!(matches!(entry.from, Origin::Event { ref instance_id, .. }
            if instance_id == "standup_20261221T090000Z"));
        let added = Added {
            account_id: "work".into(),
            calendar_id: "work".into(),
            event_id: "abc".into(),
        };
        store.set_added(entry.id, Some(&added)).unwrap();
        assert_eq!(store.get(entry.id).unwrap().unwrap().added, Some(added));
        store.set_added(entry.id, None).unwrap();
        assert_eq!(store.get(entry.id).unwrap().unwrap().added, None);
        let task = NewEntry {
            from: Origin::Task {
                account_id: "home".into(),
                list_id: "l".into(),
                task_id: "t".into(),
            },
            ..NewEntry::titled("Pay rent")
        };
        let entry = store.insert_finished(task.clone(), at(20), at(30)).unwrap();
        assert_eq!(entry.from, task.from);
    }

    #[test]
    fn between_finds_what_overlaps_and_lets_a_running_entry_reach_now() {
        let mut store = store();
        store
            .insert_finished(NewEntry::titled("Before"), at(-120), at(-60))
            .unwrap();
        store
            .insert_finished(NewEntry::titled("Across"), at(-10), at(10))
            .unwrap();
        store.start(NewEntry::titled("Now"), at(30)).unwrap();
        let titles = |from, to, now| -> Vec<String> {
            store
                .between(from, to, now)
                .unwrap()
                .into_iter()
                .map(|e| e.title)
                .collect()
        };
        assert_eq!(titles(at(0), at(20), at(60)), ["Across"]);
        // The running entry has reached 60 by now, so 40..50 holds it.
        assert_eq!(titles(at(40), at(50), at(60)), ["Now"]);
        // Before it began, it has covered nothing.
        assert!(titles(at(40), at(50), at(35)).is_empty());
        assert!(titles(at(-30), at(-20), at(35)).is_empty());
        // The range is half open at both ends.
        assert!(titles(at(10), at(30), at(31)).is_empty());
    }

    #[test]
    fn recent_titles_come_once_the_latest_first() {
        let mut store = store();
        let mut new = NewEntry::titled("Write report");
        new.calendar_id = Some("work".into());
        new.account_id = Some("work".into());
        store.insert_finished(new, at(0), at(30)).unwrap();
        store
            .insert_finished(NewEntry::titled("Email"), at(40), at(50))
            .unwrap();
        store
            .insert_finished(NewEntry::titled("write REPORT"), at(60), at(90))
            .unwrap();
        store
            .insert_finished(NewEntry::titled(""), at(100), at(110))
            .unwrap();
        let recent = store.recent(10).unwrap();
        let titles: Vec<_> = recent.iter().map(|r| r.title.as_str()).collect();
        assert_eq!(titles, ["write REPORT", "Email"]);
        assert_eq!(recent.len(), 2);
    }

    #[test]
    fn a_gap_splits_a_finished_entry_in_two() {
        let mut store = store();
        let entry = store
            .insert_finished(NewEntry::titled("Draft"), at(0), at(120))
            .unwrap();
        let left = store.take_out(entry.id, at(30), at(60), at(200)).unwrap();
        assert_eq!(left.len(), 2);
        assert_eq!((left[0].start, left[0].end), (at(0), Some(at(30))));
        assert_eq!((left[1].start, left[1].end), (at(60), Some(at(120))));
        assert_eq!(left[1].title, "Draft");
    }

    #[test]
    fn a_gap_in_a_running_entry_leaves_the_later_part_running() {
        let mut store = store();
        let entry = store.start(NewEntry::titled("Draft"), at(0)).unwrap();
        let left = store.take_out(entry.id, at(30), at(60), at(90)).unwrap();
        assert_eq!(left.len(), 2);
        assert_eq!(left[0].end, Some(at(30)));
        assert!(left[1].is_running());
        assert_eq!(left[1].start, at(60));
    }

    #[test]
    fn a_gap_at_an_end_only_shortens() {
        let mut store = store();
        let entry = store
            .insert_finished(NewEntry::titled("Draft"), at(0), at(60))
            .unwrap();
        let left = store.take_out(entry.id, at(40), at(80), at(90)).unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].end, Some(at(40)));
        let left = store.take_out(entry.id, at(-5), at(10), at(90)).unwrap();
        assert_eq!(left[0].start, at(10));
        // A gap that takes all of it removes it.
        let left = store.take_out(entry.id, at(0), at(40), at(90)).unwrap();
        assert!(left.is_empty());
        assert!(store.get(entry.id).unwrap().is_none());
    }

    #[test]
    fn a_gap_that_ends_at_now_in_a_running_entry_leaves_it_running_from_there() {
        let mut store = store();
        let entry = store.start(NewEntry::titled("Draft"), at(0)).unwrap();
        // The user went away at 30 and is back now, at 60.
        let left = store.take_out(entry.id, at(30), at(60), at(60)).unwrap();
        assert_eq!(left.len(), 2);
        assert!(left[1].is_running());
        assert_eq!(left[1].start, at(60));
    }

    #[test]
    fn last_seen_is_kept() {
        let mut store = store();
        assert_eq!(store.last_seen().unwrap(), None);
        store.touch_seen(at(5)).unwrap();
        store.touch_seen(at(6)).unwrap();
        assert_eq!(store.last_seen().unwrap(), Some(at(6)));
    }

    #[test]
    fn an_edit_from_a_stale_copy_does_not_start_a_stopped_entry_again() {
        let mut store = store();
        let started = store.start(NewEntry::titled("A"), at(0)).unwrap();
        // The form was opened while it ran ...
        let mut copy = started.clone();
        // ... and it was stopped meanwhile.
        store.stop(at(30)).unwrap();
        copy.title = "B".into();
        let saved = store.update(&copy).unwrap();
        assert_eq!(saved.title, "B");
        assert_eq!(saved.end, Some(at(30)));
        assert!(store.running().unwrap().is_none());
        // A timer started since is not collided with.
        let other = store.start(NewEntry::titled("C"), at(40)).unwrap();
        store.update(&copy).unwrap();
        assert_eq!(store.running().unwrap().map(|e| e.id), Some(other.id));
    }

    #[test]
    fn an_edit_of_a_running_entry_leaves_it_running() {
        let mut store = store();
        let mut entry = store.start(NewEntry::titled("A"), at(0)).unwrap();
        entry.end = Some(at(10));
        entry.title = "B".into();
        let saved = store.update(&entry).unwrap();
        assert!(saved.is_running());
        assert_eq!(saved.title, "B");
    }

    #[test]
    fn updating_checks_the_times() {
        let mut store = store();
        let mut entry = store
            .insert_finished(NewEntry::titled("A"), at(0), at(30))
            .unwrap();
        entry.title = "B".into();
        entry.end = Some(at(45));
        let saved = store.update(&entry).unwrap();
        assert_eq!((saved.title.as_str(), saved.end), ("B", Some(at(45))));
        entry.end = Some(at(0));
        assert!(matches!(store.update(&entry), Err(TimeError::Backwards)));
        assert!(store.delete(entry.id).unwrap());
        assert!(!store.delete(entry.id).unwrap());
        entry.end = Some(at(45));
        assert!(matches!(store.update(&entry), Err(TimeError::Missing)));
    }
}
