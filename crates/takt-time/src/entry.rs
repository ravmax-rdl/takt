//! What the store holds: one stretch of tracked time.

use chrono::{DateTime, TimeDelta, Utc};

/// What an entry was started from.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Origin {
    /// Text typed in the start box, or picked from the recent ones.
    #[default]
    Free,
    Event {
        account_id: String,
        calendar_id: String,
        event_id: String,
        /// The occurrence, for an event that repeats; else the event's ID.
        instance_id: String,
    },
    Task {
        account_id: String,
        list_id: String,
        task_id: String,
    },
}

/// The event an entry became in a calendar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Added {
    pub account_id: String,
    pub calendar_id: String,
    pub event_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: i64,
    pub title: String,
    pub start: DateTime<Utc>,
    /// `None` while the entry runs.
    pub end: Option<DateTime<Utc>>,
    /// The calendar the time counts for.
    pub account_id: Option<String>,
    pub calendar_id: Option<String>,
    /// A colour of its own, 0xRRGGBB. Without one, the calendar's is used.
    pub color: Option<u32>,
    pub from: Origin,
    /// Set once the entry was added to a calendar, so it is not added twice.
    pub added: Option<Added>,
    pub note: String,
}

impl Entry {
    pub fn is_running(&self) -> bool {
        self.end.is_none()
    }

    /// Where the entry ends: its end, or `now` while it runs.
    pub fn end_or(&self, now: DateTime<Utc>) -> DateTime<Utc> {
        self.end.unwrap_or(now).max(self.start)
    }

    pub fn length(&self, now: DateTime<Utc>) -> TimeDelta {
        self.end_or(now) - self.start
    }

    /// The calendar it counts for, as (account, calendar).
    pub fn calendar(&self) -> Option<(&str, &str)> {
        Some((self.account_id.as_deref()?, self.calendar_id.as_deref()?))
    }
}

/// An entry that is yet to be stored.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NewEntry {
    pub title: String,
    pub account_id: Option<String>,
    pub calendar_id: Option<String>,
    pub color: Option<u32>,
    pub from: Origin,
    pub note: String,
}

impl NewEntry {
    pub fn titled(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            ..Self::default()
        }
    }
}

/// A title used before, with what it was last used for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recent {
    pub title: String,
    pub account_id: Option<String>,
    pub calendar_id: Option<String>,
    pub color: Option<u32>,
    /// When the latest entry with this title began.
    pub last: DateTime<Utc>,
}

impl Recent {
    /// A new entry for the same work. It is free text: it is not tied to the
    /// event or task the old one came from.
    pub fn to_new(&self) -> NewEntry {
        NewEntry {
            title: self.title.clone(),
            account_id: self.account_id.clone(),
            calendar_id: self.calendar_id.clone(),
            color: self.color,
            from: Origin::Free,
            note: String::new(),
        }
    }
}
