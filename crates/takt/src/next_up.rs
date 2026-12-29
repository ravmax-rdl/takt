//! What matters now, what is next, and how the rest of the day looks. Pure
//! except for [`read`], which takes the events from the cache: no GPUI types,
//! and no clock, the caller passes `now`.

use std::collections::HashMap;
use std::path::Path;

use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use chrono_tz::Tz;
use takt_store::{Store, StoreError, TaskItem, When, day_start_utc, local_days};

use crate::agenda::{RowKey, Styling, format_time, title_of};
use crate::calls::{Call, find_call};
use crate::entry::format_minutes;

/// An event this far ahead or less can be the next one.
pub const SOON: TimeDelta = TimeDelta::hours(12);
/// The last stretch before an event with a call, and all of it, offers "Join".
pub const JOIN_LEAD: TimeDelta = TimeDelta::minutes(10);
/// Free time shorter than this is not worth a line.
const MIN_FREE: TimeDelta = TimeDelta::minutes(15);

/// One timed event that may matter today or tomorrow.
#[derive(Debug, Clone, PartialEq)]
pub struct Upcoming {
    pub account_id: String,
    pub calendar_id: String,
    pub event_id: String,
    pub instance_id: String,
    pub title: String,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub all_day: bool,
    /// The signed-in account said no.
    pub declined: bool,
    pub color: u32,
    pub call: Option<Call>,
}

impl Upcoming {
    pub fn key(&self) -> RowKey {
        RowKey::Event {
            account_id: self.account_id.clone(),
            calendar_id: self.calendar_id.clone(),
            event_id: self.event_id.clone(),
            instance_id: self.instance_id.clone(),
        }
    }

    /// The local day it starts on.
    pub fn date(&self, tz: Tz) -> NaiveDate {
        self.start.with_timezone(&tz).date_naive()
    }

    /// Whether it can be what is on or next: it has a time, and nobody
    /// declined it.
    fn counts(&self) -> bool {
        !self.all_day && !self.declined
    }

    fn is_under_way(&self, now: DateTime<Utc>) -> bool {
        self.start <= now && now < self.end
    }
}

/// What the pill and the card are drawn from: the events of today and
/// tomorrow, and today's tasks.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UpNextData {
    pub events: Vec<Upcoming>,
    pub tasks: Vec<TaskItem>,
    pub use_24h: bool,
}

/// Reads today's and tomorrow's timed events (with where their calls are) and
/// today's tasks from the cache.
pub fn read(db: &Path, now: DateTime<Utc>, tz: Tz) -> Result<UpNextData, StoreError> {
    let store = Store::open_read_only(db)?;
    let today = now.with_timezone(&tz).date_naive();
    let accounts = store.accounts()?;
    let calendars = store.calendars(None)?;
    let mut palettes = HashMap::new();
    for account in &accounts {
        palettes.insert(
            account.account_id.clone(),
            store.palette(&account.account_id)?,
        );
    }
    let use_24h = match accounts.first() {
        Some(account) => store
            .settings(&account.account_id)?
            .get("format24HourTime")
            .is_none_or(|value| value == "true"),
        None => true,
    };
    let styling = Styling::new(&accounts, &calendars, &palettes);
    let range = local_days(today, today + TimeDelta::days(2), tz);
    let mut calls: HashMap<(String, String, String), Option<Call>> = HashMap::new();
    let mut events = Vec::new();
    for o in store.occurrences(&range, tz)? {
        let (When::At(start), When::At(end)) = (o.start, o.end) else {
            continue;
        };
        let id = (
            o.account_id.clone(),
            o.calendar_id.clone(),
            o.event_id.clone(),
        );
        if !calls.contains_key(&id) {
            let raw = store.event_raw(&id.0, &id.1, &id.2)?;
            calls.insert(id.clone(), raw.as_ref().and_then(find_call));
        }
        events.push(Upcoming {
            title: title_of(&o),
            color: styling.color(&o),
            declined: o.self_response.as_deref() == Some("declined"),
            call: calls[&id].clone(),
            account_id: o.account_id,
            calendar_id: o.calendar_id,
            event_id: o.event_id,
            instance_id: o.instance_id,
            start,
            end,
            all_day: false,
        });
    }
    events.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.title.cmp(&b.title)));
    let tasks = store.tasks_due(today, today + TimeDelta::days(1))?;
    Ok(UpNextData {
        events,
        tasks,
        use_24h,
    })
}

// ---- The pill ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Starts later.
    Next,
    /// Under way.
    Now,
}

#[derive(Debug, Clone, Copy)]
pub struct Focus<'a> {
    pub event: &'a Upcoming,
    pub phase: Phase,
}

/// The event that matters: the one under way (of several, the one that
/// started last), else the next one within [`SOON`]. Declined and all-day
/// events never matter.
pub fn focus(events: &[Upcoming], now: DateTime<Utc>) -> Option<Focus<'_>> {
    let counting = || events.iter().filter(|e| e.counts());
    if let Some(event) = counting()
        .filter(|e| e.is_under_way(now))
        .max_by_key(|e| e.start)
    {
        return Some(Focus {
            event,
            phase: Phase::Now,
        });
    }
    counting()
        .filter(|e| e.start > now && e.start - now <= SOON)
        .min_by_key(|e| e.start)
        .map(|event| Focus {
            event,
            phase: Phase::Next,
        })
}

/// Whole minutes, counting a started one: 30 seconds are "1m".
fn minutes_up(span: TimeDelta) -> i64 {
    (span.num_seconds().max(0) + 59) / 60
}

impl Focus<'_> {
    /// "Standup in 12m", "Design review, 25m left", "Now: Standup" in the
    /// first minute. Changes at most once a minute.
    pub fn text(&self, now: DateTime<Utc>) -> String {
        let event = self.event;
        match self.phase {
            Phase::Next => format!(
                "{} in {}",
                event.title,
                format_minutes(minutes_up(event.start - now).max(1))
            ),
            Phase::Now if now - event.start < TimeDelta::minutes(1) => {
                format!("Now: {}", event.title)
            }
            Phase::Now => format!(
                "{}, {} left",
                event.title,
                format_minutes(minutes_up(event.end - now).max(1))
            ),
        }
    }

    /// The call to offer: the event has one, and it is under way or about to
    /// begin.
    pub fn joinable(&self, now: DateTime<Utc>) -> Option<&Call> {
        let soon = self.phase == Phase::Now || self.event.start - now <= JOIN_LEAD;
        self.event.call.as_ref().filter(|_| soon)
    }
}

/// The call "join" means now: the call of the event under way (of several, the
/// one that started last), else of the soonest one still to come.
pub fn call_to_join(events: &[Upcoming], now: DateTime<Utc>) -> Option<&Upcoming> {
    let with_call = || events.iter().filter(|e| e.counts() && e.call.is_some());
    with_call()
        .filter(|e| e.is_under_way(now))
        .max_by_key(|e| e.start)
        .or_else(|| {
            with_call()
                .filter(|e| e.start > now)
                .min_by_key(|e| e.start)
        })
}

// ---- Today at a glance ----

#[derive(Debug, Clone, PartialEq)]
pub enum GlanceRow {
    /// A faint caption: "Tomorrow", "Tasks".
    Heading(&'static str),
    Event {
        event: Upcoming,
        /// "09:00", or "Now" while it is under way.
        time: String,
        under_way: bool,
    },
    /// Time between two events, as "1h 30m free".
    Free {
        minutes: i64,
    },
    Task(TaskItem),
}

impl GlanceRow {
    /// Arrow keys stop on events and tasks.
    pub fn is_selectable(&self) -> bool {
        matches!(self, GlanceRow::Event { .. } | GlanceRow::Task(_))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Glance {
    /// "3 events left, 2h 15m. Free from 16:45."
    pub head: String,
    pub rows: Vec<GlanceRow>,
}

/// The rest of today: what is left, what it adds up to, when it ends and where
/// the gaps are. When nothing is left, tomorrow's first event.
pub fn glance(data: &UpNextData, now: DateTime<Utc>, tz: Tz) -> Glance {
    let today = now.with_timezone(&tz).date_naive();
    let tomorrow = day_start_utc(today + TimeDelta::days(1), tz);
    let clock = |at: DateTime<Utc>| format_time(at.with_timezone(&tz), data.use_24h);
    let left: Vec<&Upcoming> = data
        .events
        .iter()
        .filter(|e| e.counts() && e.end > now && e.start < tomorrow)
        .collect();
    let tasks: Vec<&TaskItem> = data
        .tasks
        .iter()
        .filter(|t| !t.completed && t.due_date == today)
        .collect();

    let mut rows = Vec::new();
    let head;
    if left.is_empty() {
        let first = data
            .events
            .iter()
            .find(|e| e.counts() && e.start >= tomorrow && e.end > now);
        match first {
            Some(event) => {
                head = format!(
                    "Nothing left today. Tomorrow starts at {}.",
                    clock(event.start)
                );
                rows.push(GlanceRow::Heading("Tomorrow"));
                rows.push(row_of(event, now, &clock));
            }
            None => head = "Nothing left today.".into(),
        }
    } else {
        let mut busy_until: Option<DateTime<Utc>> = None;
        let mut busy = TimeDelta::zero();
        for event in &left {
            if let Some(until) = busy_until {
                let gap = event.start - until;
                if gap >= MIN_FREE {
                    rows.push(GlanceRow::Free {
                        minutes: gap.num_minutes(),
                    });
                }
            }
            // Only what is still ahead of `now` and not yet counted.
            let from = event.start.max(now).max(busy_until.unwrap_or(now));
            if event.end > from {
                busy += event.end - from;
            }
            busy_until = Some(busy_until.map_or(event.end, |until| until.max(event.end)));
            rows.push(row_of(event, now, &clock));
        }
        let count = left.len();
        let mut text = format!(
            "{count} {} left, {}.",
            if count == 1 { "event" } else { "events" },
            format_minutes(minutes_up(busy).max(1))
        );
        if let Some(until) = busy_until.filter(|until| *until < tomorrow) {
            text.push_str(&format!(" Free from {}.", clock(until)));
        }
        head = text;
    }
    if !tasks.is_empty() {
        rows.push(GlanceRow::Heading("Tasks"));
        rows.extend(tasks.into_iter().cloned().map(GlanceRow::Task));
    }
    Glance { head, rows }
}

fn row_of(
    event: &Upcoming,
    now: DateTime<Utc>,
    clock: &impl Fn(DateTime<Utc>) -> String,
) -> GlanceRow {
    let under_way = event.is_under_way(now);
    GlanceRow::Event {
        time: if under_way {
            "Now".into()
        } else {
            clock(event.start)
        },
        under_way,
        event: event.clone(),
    }
}

// ---- The tray ----

/// What the tray shows of the next event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayNext {
    /// The icon's tooltip: "Standup at 09:00".
    pub tooltip: String,
    /// The menu's first row: "Standup, 09:00, in 12m".
    pub label: String,
    /// The menu's "Join …" row.
    pub join: Option<String>,
}

/// The tray's words for the event that matters, `None` when none does.
pub fn tray_next(data: &UpNextData, now: DateTime<Utc>, tz: Tz) -> Option<TrayNext> {
    let focus = focus(&data.events, now)?;
    let event = focus.event;
    let clock = |at: DateTime<Utc>| format_time(at.with_timezone(&tz), data.use_24h);
    let (tooltip, label) = match focus.phase {
        Phase::Next => (
            format!("{} at {}", event.title, clock(event.start)),
            format!(
                "{}, {}, in {}",
                event.title,
                clock(event.start),
                format_minutes(minutes_up(event.start - now).max(1))
            ),
        ),
        Phase::Now => (
            format!("{} until {}", event.title, clock(event.end)),
            format!(
                "{}, until {}, {} left",
                event.title,
                clock(event.end),
                format_minutes(minutes_up(event.end - now).max(1))
            ),
        ),
    };
    Some(TrayNext {
        tooltip,
        label,
        join: focus.joinable(now).map(Call::join_label),
    })
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone as _;
    use serde_json::json;
    use takt_google::model::{CalendarListEntry, EventFields, Item};

    use super::*;
    use crate::calls::Service;

    fn at(hour: u32, minute: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 24, hour, minute, 0).unwrap()
    }

    fn event(title: &str, start: DateTime<Utc>, minutes: i64) -> Upcoming {
        Upcoming {
            account_id: "a".into(),
            calendar_id: "c".into(),
            event_id: title.to_lowercase().replace(' ', "-"),
            instance_id: title.to_lowercase().replace(' ', "-"),
            title: title.into(),
            start,
            end: start + TimeDelta::minutes(minutes),
            all_day: false,
            declined: false,
            color: 0x039be5,
            call: None,
        }
    }

    fn with_call(mut event: Upcoming) -> Upcoming {
        event.call = Some(Call {
            service: Service::Zoom,
            url: "https://zoom.us/j/123456789".into(),
        });
        event
    }

    fn title(events: &[Upcoming], now: DateTime<Utc>) -> Option<(String, Phase)> {
        focus(events, now).map(|f| (f.event.title.clone(), f.phase))
    }

    #[test]
    fn the_next_event_counts_down_in_minutes() {
        let events = [event("Standup", at(9, 0), 15)];
        let now = at(8, 48);
        let f = focus(&events, now).unwrap();
        assert_eq!(f.phase, Phase::Next);
        assert_eq!(f.text(now), "Standup in 12m");
        // A started minute counts: 30 seconds to go is "1m".
        let now = at(8, 59) + TimeDelta::seconds(30);
        assert_eq!(focus(&events, now).unwrap().text(now), "Standup in 1m");
        let now = at(7, 15);
        assert_eq!(focus(&events, now).unwrap().text(now), "Standup in 1h 45m");
    }

    #[test]
    fn an_event_under_way_counts_what_is_left() {
        let events = [event("Design review", at(10, 0), 60)];
        let now = at(10, 35);
        let f = focus(&events, now).unwrap();
        assert_eq!(f.phase, Phase::Now);
        assert_eq!(f.text(now), "Design review, 25m left");
        let now = at(10, 59) + TimeDelta::seconds(10);
        assert_eq!(
            focus(&events, now).unwrap().text(now),
            "Design review, 1m left"
        );
        // The first minute says "Now".
        let now = at(10, 0) + TimeDelta::seconds(20);
        assert_eq!(focus(&events, now).unwrap().text(now), "Now: Design review");
        // It is over at its end.
        assert!(focus(&events, at(11, 0)).is_none());
    }

    #[test]
    fn the_text_changes_only_when_the_minute_does() {
        let events = [event("Standup", at(9, 0), 15)];
        let text = |seconds: i64| {
            let now = at(8, 40) + TimeDelta::seconds(seconds);
            focus(&events, now).unwrap().text(now)
        };
        // From 20m to just over 19m ahead is one text, as the 15 second tick reads it.
        assert_eq!(text(1), text(30));
        assert_eq!(text(1), text(59));
        assert_ne!(text(59), text(61));
    }

    #[test]
    fn under_way_beats_next_and_the_latest_start_beats_earlier_ones() {
        let events = [
            event("Planning", at(10, 0), 120),
            event("Design review", at(10, 30), 60),
            event("Standup", at(11, 15), 15),
        ];
        assert_eq!(
            title(&events, at(10, 45)),
            Some(("Design review".into(), Phase::Now))
        );
        // The longer one is still on when the shorter has gone.
        assert_eq!(
            title(&events, at(11, 40)),
            Some(("Planning".into(), Phase::Now))
        );
        // Under way wins over one starting in a minute.
        assert_eq!(
            title(&events, at(11, 14)),
            Some(("Design review".into(), Phase::Now))
        );
    }

    #[test]
    fn the_next_one_is_within_twelve_hours() {
        let tomorrow = Utc.with_ymd_and_hms(2026, 12, 25, 8, 0, 0).unwrap();
        let events = [event("Breakfast", tomorrow, 30)];
        // 21:00 to 08:00 is eleven hours: tomorrow morning counts.
        assert!(focus(&events, at(21, 0)).is_some());
        assert!(focus(&events, at(20, 0)).is_some());
        // Thirteen hours ahead does not.
        assert!(focus(&events, at(19, 0)).is_none());
        assert!(focus(&events, at(12, 0)).is_none());
    }

    #[test]
    fn declined_and_all_day_events_never_matter() {
        let mut declined = event("Optional", at(9, 0), 60);
        declined.declined = true;
        let mut all_day = event("Offsite", at(0, 0), 24 * 60);
        all_day.all_day = true;
        let later = event("Standup", at(9, 30), 15);
        let events = [all_day, declined.clone(), later];
        assert_eq!(
            title(&events, at(8, 50)),
            Some(("Standup".into(), Phase::Next))
        );
        assert_eq!(
            title(&events, at(9, 10)),
            Some(("Standup".into(), Phase::Next))
        );
        assert!(focus(&[declined], at(9, 10)).is_none());
    }

    #[test]
    fn join_is_offered_in_the_last_ten_minutes_and_while_it_is_on() {
        let events = [with_call(event("Standup", at(9, 0), 15))];
        let joinable = |now| focus(&events, now).unwrap().joinable(now).is_some();
        assert!(!joinable(at(8, 40)));
        assert!(!joinable(at(8, 49)));
        assert!(joinable(at(8, 50)));
        assert!(joinable(at(8, 59)));
        assert!(joinable(at(9, 5)));
        // No call, no button.
        let plain = [event("Standup", at(9, 0), 15)];
        assert!(
            focus(&plain, at(8, 55))
                .unwrap()
                .joinable(at(8, 55))
                .is_none()
        );
    }

    #[test]
    fn join_goes_to_the_call_on_now_else_the_next_call() {
        let events = [
            event("Planning", at(9, 0), 60),
            with_call(event("Design review", at(9, 30), 60)),
            with_call(event("Retro", at(13, 0), 30)),
            with_call(event("Demo", at(15, 0), 30)),
        ];
        let name = |now| call_to_join(&events, now).map(|e| e.title.clone());
        assert_eq!(name(at(9, 45)), Some("Design review".into()));
        // Between calls: the next one, though the event on has none.
        assert_eq!(name(at(9, 10)), Some("Design review".into()));
        assert_eq!(name(at(11, 0)), Some("Retro".into()));
        assert_eq!(name(at(16, 0)), None);
    }

    #[test]
    fn the_glance_counts_what_is_left_and_where_it_ends() {
        let data = UpNextData {
            events: vec![
                event("Standup", at(9, 0), 15),
                event("Design review", at(10, 0), 60),
                with_call(event("Demo", at(14, 0), 45)),
            ],
            tasks: Vec::new(),
            use_24h: true,
        };
        let g = glance(&data, at(9, 30), chrono_tz::UTC);
        assert_eq!(g.head, "2 events left, 1h 45m. Free from 14:45.");
        let kinds: Vec<String> = g
            .rows
            .iter()
            .map(|row| match row {
                GlanceRow::Event { event, time, .. } => format!("{time} {}", event.title),
                GlanceRow::Free { minutes } => format!("free {minutes}"),
                GlanceRow::Heading(h) => (*h).into(),
                GlanceRow::Task(t) => t.title.clone(),
            })
            .collect();
        assert_eq!(kinds, ["10:00 Design review", "free 180", "14:00 Demo"]);

        // Before the day starts every event is ahead, with the gaps between.
        let g = glance(&data, at(8, 0), chrono_tz::UTC);
        assert_eq!(g.head, "3 events left, 2h. Free from 14:45.");
        assert_eq!(g.rows.len(), 5);
        assert_eq!(g.rows[1], GlanceRow::Free { minutes: 45 });
    }

    #[test]
    fn the_glance_does_not_double_count_overlaps() {
        let data = UpNextData {
            events: vec![
                event("Planning", at(10, 0), 90),
                event("Design review", at(10, 30), 60),
                event("Pairing", at(11, 0), 120),
            ],
            tasks: Vec::new(),
            use_24h: true,
        };
        let g = glance(&data, at(9, 0), chrono_tz::UTC);
        assert_eq!(g.head, "3 events left, 3h. Free from 13:00.");
        assert!(g.rows.iter().all(|r| !matches!(r, GlanceRow::Free { .. })));
        // One under way says "Now".
        let g = glance(&data, at(10, 15), chrono_tz::UTC);
        assert_eq!(g.head, "3 events left, 2h 45m. Free from 13:00.");
        assert!(
            matches!(&g.rows[0], GlanceRow::Event { time, under_way: true, .. } if time == "Now")
        );
    }

    #[test]
    fn small_gaps_are_not_shown() {
        let data = UpNextData {
            events: vec![event("A", at(9, 0), 30), event("B", at(9, 40), 30)],
            tasks: Vec::new(),
            use_24h: true,
        };
        let g = glance(&data, at(8, 0), chrono_tz::UTC);
        assert!(g.rows.iter().all(|r| !matches!(r, GlanceRow::Free { .. })));
        let data = UpNextData {
            events: vec![event("A", at(9, 0), 30), event("B", at(9, 45), 30)],
            tasks: Vec::new(),
            use_24h: true,
        };
        let g = glance(&data, at(8, 0), chrono_tz::UTC);
        assert!(g.rows.contains(&GlanceRow::Free { minutes: 15 }));
    }

    #[test]
    fn when_the_day_is_over_the_glance_shows_tomorrows_first_event() {
        let tomorrow = Utc.with_ymd_and_hms(2026, 12, 25, 9, 30, 0).unwrap();
        let mut all_day = event(
            "Holiday",
            Utc.with_ymd_and_hms(2026, 12, 25, 0, 0, 0).unwrap(),
            1440,
        );
        all_day.all_day = true;
        let data = UpNextData {
            events: vec![
                event("Standup", at(9, 0), 15),
                all_day,
                event("Coffee", tomorrow, 30),
            ],
            tasks: Vec::new(),
            use_24h: true,
        };
        let g = glance(&data, at(18, 0), chrono_tz::UTC);
        assert_eq!(g.head, "Nothing left today. Tomorrow starts at 09:30.");
        assert_eq!(g.rows.len(), 2);
        assert_eq!(g.rows[0], GlanceRow::Heading("Tomorrow"));
        // With nothing tomorrow either, there is only the one line.
        let empty = UpNextData::default();
        let g = glance(&empty, at(18, 0), chrono_tz::UTC);
        assert_eq!(g.head, "Nothing left today.");
        assert!(g.rows.is_empty());
    }

    #[test]
    fn the_day_ends_at_local_midnight_when_the_clocks_change() {
        let tz = chrono_tz::America::New_York;
        // 1 November 2026: the clocks go back at 02:00, so the day has 25 hours
        // and its midnight is 05:00 UTC.
        let utc = |day, hour, minute| {
            Utc.with_ymd_and_hms(2026, 11, day, hour, minute, 0)
                .unwrap()
        };
        let data = UpNextData {
            events: vec![
                event("Late", utc(2, 4, 30), 20),
                event("Early", utc(2, 5, 30), 30),
            ],
            tasks: Vec::new(),
            use_24h: true,
        };
        // 20:00 on the 1st: one event left, 23:30 to 23:50.
        let g = glance(&data, utc(2, 1, 0), tz);
        assert_eq!(g.head, "1 event left, 20m. Free from 23:50.");
        // Just past midnight, the early one is today's.
        let g = glance(&data, utc(2, 5, 10), tz);
        assert_eq!(g.head, "1 event left, 30m. Free from 01:00.");
        // Spring forward, 8 March 2026: 23 hours, midnight is 05:00 UTC.
        let data = UpNextData {
            events: vec![event(
                "Late",
                Utc.with_ymd_and_hms(2026, 3, 9, 3, 30, 0).unwrap(),
                20,
            )],
            tasks: Vec::new(),
            use_24h: true,
        };
        let now = Utc.with_ymd_and_hms(2026, 3, 9, 1, 0, 0).unwrap();
        assert_eq!(
            glance(&data, now, tz).head,
            "1 event left, 20m. Free from 23:50."
        );
    }

    #[test]
    fn todays_open_tasks_follow_the_events() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 24).unwrap();
        let task = |id: &str, due, completed| TaskItem {
            account_id: "a".into(),
            list_id: "l".into(),
            list_title: "My tasks".into(),
            task_id: id.into(),
            title: id.into(),
            due_date: due,
            time: None,
            completed,
        };
        let data = UpNextData {
            events: vec![event("Standup", at(9, 0), 15)],
            tasks: vec![
                task("Pay rent", today, false),
                task("Done", today, true),
                task("Later", today + TimeDelta::days(1), false),
            ],
            use_24h: false,
        };
        let g = glance(&data, at(8, 0), chrono_tz::UTC);
        assert_eq!(g.head, "1 event left, 15m. Free from 9:15 AM.");
        assert_eq!(g.rows.len(), 3);
        assert_eq!(g.rows[1], GlanceRow::Heading("Tasks"));
        assert!(matches!(&g.rows[2], GlanceRow::Task(t) if t.title == "Pay rent"));
        assert!(!g.rows[1].is_selectable() && g.rows[2].is_selectable());
    }

    #[test]
    fn the_tray_says_what_is_next_and_offers_the_call() {
        let data = UpNextData {
            events: vec![with_call(event("Standup", at(9, 0), 15))],
            tasks: Vec::new(),
            use_24h: true,
        };
        let next = tray_next(&data, at(8, 48), chrono_tz::UTC).unwrap();
        assert_eq!(next.tooltip, "Standup at 09:00");
        assert_eq!(next.label, "Standup, 09:00, in 12m");
        assert_eq!(next.join.as_deref(), None);
        let next = tray_next(&data, at(8, 55), chrono_tz::UTC).unwrap();
        assert_eq!(next.join.as_deref(), Some("Join Zoom"));
        let next = tray_next(&data, at(9, 5), chrono_tz::UTC).unwrap();
        assert_eq!(next.tooltip, "Standup until 09:15");
        assert_eq!(next.label, "Standup, until 09:15, 10m left");
        assert!(tray_next(&data, at(9, 30), chrono_tz::UTC).is_none());
    }

    #[test]
    fn reading_the_cache_finds_calls_and_leaves_out_all_day_events() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("takt.sqlite3");
        let mut store = Store::open(&db).unwrap();
        store.upsert_account("a", "a@example.com").unwrap();
        let calendar: Item<CalendarListEntry> = Item::from_value(
            json!({"id": "c", "summary": "Work", "selected": true, "backgroundColor": "#e67c73"}),
        )
        .unwrap();
        store
            .apply_calendar_list_page("a", &[calendar], None)
            .unwrap();
        let item = |value| Item::<EventFields>::from_value(value).unwrap();
        store
            .apply_events_page(
                "a",
                "c",
                &[
                    item(json!({
                        "id": "standup", "summary": "Standup",
                        "start": {"dateTime": "2026-12-24T09:00:00Z"},
                        "end": {"dateTime": "2026-12-24T09:15:00Z"},
                        "description": "<a href=\"https://us02web.zoom.us/j/81234567890?pwd=x&amp;y=1\">Join</a>"
                    })),
                    item(json!({
                        "id": "plain", "summary": "Lunch",
                        "start": {"dateTime": "2026-12-24T12:00:00Z"},
                        "end": {"dateTime": "2026-12-24T13:00:00Z"}
                    })),
                    item(json!({
                        "id": "holiday", "summary": "Holiday",
                        "start": {"date": "2026-12-24"}, "end": {"date": "2026-12-25"}
                    })),
                    item(json!({
                        "id": "tomorrow", "summary": "Coffee",
                        "start": {"dateTime": "2026-12-25T09:30:00Z"},
                        "end": {"dateTime": "2026-12-25T10:00:00Z"},
                        "hangoutLink": "https://meet.google.com/abc-defg-hij"
                    })),
                    item(json!({
                        "id": "later", "summary": "Too far",
                        "start": {"dateTime": "2026-12-26T09:30:00Z"},
                        "end": {"dateTime": "2026-12-26T10:00:00Z"}
                    })),
                ],
                None,
            )
            .unwrap();
        let data = read(&db, at(8, 0), chrono_tz::UTC).unwrap();
        let names: Vec<&str> = data.events.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(names, ["Standup", "Lunch", "Coffee"]);
        assert_eq!(data.events[0].call.as_ref().unwrap().service, Service::Zoom);
        assert_eq!(
            data.events[0].call.as_ref().unwrap().url,
            "https://us02web.zoom.us/j/81234567890?pwd=x&y=1"
        );
        assert!(data.events[1].call.is_none());
        assert_eq!(data.events[2].call.as_ref().unwrap().service, Service::Meet);
        assert_eq!(data.events[0].color, 0xe67c73);
        assert!(data.use_24h);
        // The days are those of the zone asked for.
        assert!(read(&dir.path().join("none"), at(8, 0), chrono_tz::UTC).is_err());
    }
}
