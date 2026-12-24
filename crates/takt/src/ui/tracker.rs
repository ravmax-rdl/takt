//! The tracked time the window works with: the store, the entry that runs,
//! and the entries of the days on screen.
//!
//! It reads and writes `time.sqlite3` on the thread it is called from. The
//! rows are few and each call is one small statement, so this is quicker
//! than the round trip to another thread would be.

use std::path::Path;

use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use gpui_kit::{Context, EventEmitter, Global};
use takt_time::{Added, Entry, NewEntry, Recent, TimeError, TimeStore};

use crate::clock;
use crate::config::TimeSettings;

impl Global for TimeSettings {}

/// The `[time]` settings, read at start-up. Defaults when none were set.
pub fn settings(cx: &gpui_kit::App) -> TimeSettings {
    cx.try_global::<TimeSettings>().copied().unwrap_or_default()
}

/// Something about the tracked time changed.
pub struct Changed;

pub struct Tracker {
    store: Option<TimeStore>,
    pub settings: TimeSettings,
    tz: Tz,
    /// The entry that runs now.
    pub running: Option<Entry>,
    /// Entries overlapping the days the calendar shows.
    pub entries: Vec<Entry>,
    range: Option<(DateTime<Utc>, DateTime<Utc>)>,
    /// Why the store could not be used, if it could not.
    pub error: Option<String>,
}

impl EventEmitter<Changed> for Tracker {}

fn said(error: &TimeError) -> String {
    tracing::error!(%error, "tracked time");
    error.to_string()
}

impl Tracker {
    pub fn new(path: &Path, settings: TimeSettings, tz: Tz) -> Self {
        let (store, error) = match TimeStore::open(path) {
            Ok(store) => (Some(store), None),
            Err(error) => (None, Some(said(&error))),
        };
        let mut tracker = Self {
            store,
            settings,
            tz,
            running: None,
            entries: Vec::new(),
            range: None,
            error,
        };
        tracker.refresh(clock::now());
        tracker
    }

    pub fn tz(&self) -> Tz {
        self.tz
    }

    fn with_store<T>(
        &mut self,
        f: impl FnOnce(&mut TimeStore) -> Result<T, TimeError>,
    ) -> Result<T, String> {
        let Some(store) = self.store.as_mut() else {
            return Err(self
                .error
                .clone()
                .unwrap_or_else(|| "Tracked time is not available.".into()));
        };
        f(store).map_err(|error| said(&error))
    }

    /// Reads what the window shows again.
    fn refresh(&mut self, now: DateTime<Utc>) {
        let Some(store) = self.store.as_ref() else {
            return;
        };
        self.running = store.running().unwrap_or_else(|error| {
            said(&error);
            None
        });
        if let Some((from, to)) = self.range {
            self.entries = store.between(from, to, now).unwrap_or_else(|error| {
                said(&error);
                Vec::new()
            });
        }
    }

    fn changed<T>(
        &mut self,
        result: Result<T, String>,
        cx: &mut Context<Self>,
    ) -> Result<T, String> {
        if result.is_ok() {
            self.refresh(clock::now());
            cx.emit(Changed);
            cx.notify();
        }
        result
    }

    /// The entries the calendar draws are the ones overlapping `from..to`.
    /// Asking for the range already loaded costs nothing.
    pub fn show_range(&mut self, from: DateTime<Utc>, to: DateTime<Utc>) {
        if self.range != Some((from, to)) {
            self.range = Some((from, to));
            self.refresh(clock::now());
        }
    }

    pub fn start(&mut self, new: NewEntry, cx: &mut Context<Self>) -> Result<Entry, String> {
        let now = clock::now();
        let result = self.with_store(|store| store.start(new, now));
        if result.is_ok() {
            // Seen from the first moment: a timer that is closed within its
            // first minute is still asked about.
            self.touch_seen(now);
        }
        self.changed(result, cx)
    }

    /// Starts an entry that began at `start`, which is earlier than now: the
    /// timer was forgotten for a while.
    pub fn start_at(
        &mut self,
        new: NewEntry,
        start: DateTime<Utc>,
        cx: &mut Context<Self>,
    ) -> Result<Entry, String> {
        let now = clock::now();
        let result = self.with_store(|store| store.start_at(new, start, now));
        if result.is_ok() {
            self.touch_seen(now);
        }
        self.changed(result, cx)
    }

    /// Stops the timer. `None` when none ran, or it had not lasted a second.
    pub fn stop(&mut self, cx: &mut Context<Self>) -> Result<Option<Entry>, String> {
        let now = clock::now();
        let result = self.with_store(|store| store.stop(now));
        self.changed(result, cx)
    }

    /// Ends the timer at `at`, which is the moment someone was last seen.
    pub fn stop_at(
        &mut self,
        at: DateTime<Utc>,
        cx: &mut Context<Self>,
    ) -> Result<Option<Entry>, String> {
        let result = self.with_store(|store| store.stop(at));
        self.changed(result, cx)
    }

    pub fn insert_finished(
        &mut self,
        new: NewEntry,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        cx: &mut Context<Self>,
    ) -> Result<Entry, String> {
        let result = self.with_store(|store| store.insert_finished(new, start, end));
        self.changed(result, cx)
    }

    pub fn update(&mut self, entry: &Entry, cx: &mut Context<Self>) -> Result<Entry, String> {
        let result = self.with_store(|store| store.update(entry));
        self.changed(result, cx)
    }

    pub fn delete(&mut self, id: i64, cx: &mut Context<Self>) -> Result<(), String> {
        let result = self.with_store(|store| store.delete(id).map(|_| ()));
        self.changed(result, cx)
    }

    pub fn set_added(
        &mut self,
        id: i64,
        added: Option<&Added>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let result = self.with_store(|store| store.set_added(id, added));
        self.changed(result, cx)
    }

    /// Takes time away from an entry; see [`TimeStore::take_out`].
    pub fn take_out(
        &mut self,
        id: i64,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        cx: &mut Context<Self>,
    ) -> Result<Vec<Entry>, String> {
        let now = clock::now();
        let result = self.with_store(|store| store.take_out(id, from, to, now));
        self.changed(result, cx)
    }

    pub fn get(&self, id: i64) -> Option<Entry> {
        self.store.as_ref()?.get(id).ok().flatten()
    }

    /// Entries overlapping `from..to`, read now.
    pub fn query(&self, from: DateTime<Utc>, to: DateTime<Utc>) -> Vec<Entry> {
        self.store
            .as_ref()
            .and_then(|store| store.between(from, to, clock::now()).ok())
            .unwrap_or_default()
    }

    pub fn recent(&self, limit: usize) -> Vec<Recent> {
        self.store
            .as_ref()
            .and_then(|store| store.recent(limit).ok())
            .unwrap_or_default()
    }

    /// Notes that takt is alive while a timer runs.
    pub fn touch_seen(&mut self, now: DateTime<Utc>) {
        if let Some(store) = self.store.as_mut()
            && let Err(error) = store.touch_seen(now)
        {
            said(&error);
        }
    }

    pub fn last_seen(&self) -> Option<DateTime<Utc>> {
        self.store.as_ref()?.last_seen().ok().flatten()
    }
}
