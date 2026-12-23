//! Which reminders are due. Pure: no clock, no GPUI. The caller passes `now`.

use std::collections::BTreeMap;

use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use chrono_tz::Tz;
use takt_store::{ReminderSource, When, display_instant};

use crate::calls::Call;

use super::ledger::Ledger;
use super::popups::popup_minutes;

/// How long after its time a reminder may still be shown. This is what makes
/// a laptop that wakes up, or an app started after the reminder was due, show
/// the reminders that came due meanwhile; anything older was missed and is
/// dropped without being shown. Fifteen minutes is long enough to cover a
/// lid opened just before a meeting and short enough that no one is told
/// about something long over.
pub const GRACE: TimeDelta = TimeDelta::minutes(15);

/// The occurrence a reminder is for, in the terms the UI selects events by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventRef {
    pub account_id: String,
    pub calendar_id: String,
    pub event_id: String,
    pub instance_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reminder {
    /// Identifies this reminder for this occurrence at this time:
    /// `<iCalUID or account/calendar/event>|<start>|<minutes>`.
    pub key: String,
    pub fire_at: DateTime<Utc>,
    pub minutes: i64,
    /// The occurrence's start and end. All-day events begin and end at local
    /// midnight in the display zone.
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub all_day: bool,
    /// The local date the occurrence starts on.
    pub start_date: NaiveDate,
    pub title: Option<String>,
    pub location: Option<String>,
    pub event: EventRef,
    /// The event's video call, found by the service from the event's JSON.
    pub call: Option<Call>,
}

/// Every reminder the sources give rise to, soonest first.
///
/// - Only `popup` reminders count; `useDefault` takes the calendar's defaults.
/// - Occurrences the user declined give none.
/// - A reminder fires `minutes` before the start. An all-day event starts at
///   local midnight in `tz`, so "1 day before at 9:00" is 900 minutes.
/// - The same event on several accounts (same `iCalUID` and start) gives each
///   reminder once. Reminders the copies do not share are all kept.
///
/// Moved and cancelled occurrences need no handling here: the sources come
/// from the cache's own expansion, which has already applied them.
pub fn plan(sources: &[ReminderSource], tz: Tz) -> Vec<Reminder> {
    let mut planned: BTreeMap<String, Reminder> = BTreeMap::new();
    for source in sources {
        let occurrence = &source.occurrence;
        if occurrence.self_response.as_deref() == Some("declined") {
            continue;
        }
        let start = display_instant(&occurrence.start, tz);
        let end = display_instant(&occurrence.end, tz).max(start);
        let identity = source.ical_uid.clone().unwrap_or_else(|| {
            format!(
                "{}/{}/{}",
                occurrence.account_id, occurrence.calendar_id, occurrence.event_id
            )
        });
        for minutes in popup_minutes(source.reminders.as_ref(), source.default_reminders.as_ref()) {
            let key = format!("{identity}|{}|{minutes}", start.timestamp());
            planned.entry(key.clone()).or_insert_with(|| Reminder {
                key,
                fire_at: start - TimeDelta::minutes(minutes),
                minutes,
                start,
                end,
                all_day: matches!(occurrence.start, When::Date(_)),
                start_date: start.with_timezone(&tz).date_naive(),
                title: occurrence.summary.clone(),
                location: occurrence.location.clone(),
                call: None,
                event: EventRef {
                    account_id: occurrence.account_id.clone(),
                    calendar_id: occurrence.calendar_id.clone(),
                    event_id: occurrence.event_id.clone(),
                    instance_id: occurrence.instance_id.clone(),
                },
            });
        }
    }
    let mut list: Vec<Reminder> = planned.into_values().collect();
    list.sort_by(|a, b| a.fire_at.cmp(&b.fire_at).then_with(|| a.key.cmp(&b.key)));
    list
}

/// Holds the plan and what was already shown, and says what is due.
#[derive(Debug)]
pub struct Scheduler {
    plan: Vec<Reminder>,
    ledger: Ledger,
    grace: TimeDelta,
}

impl Scheduler {
    pub fn new(ledger: Ledger, grace: TimeDelta) -> Self {
        Self {
            plan: Vec::new(),
            ledger,
            grace,
        }
    }

    /// Replaces the plan after the cache changed. Reminders already shown stay
    /// shown; one whose time changed has a new key and is planned afresh.
    pub fn replan(&mut self, plan: Vec<Reminder>) {
        self.plan = plan;
    }

    /// The reminders to show at `now`, soonest event first, each returned once
    /// ever (the ledger remembers it). A reminder is due when its time has
    /// come, is at most the grace period past, and its event has not ended.
    pub fn take_due(&mut self, now: DateTime<Utc>) -> Vec<Reminder> {
        let mut due = Vec::new();
        for reminder in &self.plan {
            if reminder.fire_at > now {
                break; // sorted by fire_at
            }
            // An event with no length is never over; only the grace period ends it.
            let over = reminder.end > reminder.start && reminder.end <= now;
            if now - reminder.fire_at > self.grace || over || self.ledger.contains(&reminder.key) {
                continue;
            }
            due.push(reminder.clone());
        }
        for reminder in &due {
            self.ledger.insert(&reminder.key, reminder.fire_at);
        }
        self.ledger.prune(now, TimeDelta::days(1) + self.grace);
        due.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.key.cmp(&b.key)));
        due
    }

    pub fn ledger_mut(&mut self) -> &mut Ledger {
        &mut self.ledger
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone as _;
    use serde_json::{Value, json};
    use takt_google::model::{CalendarListEntry, EventFields, Item};
    use takt_store::{Range, Store};

    use super::*;

    fn utc(day: u32, hour: u32, minute: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, day, hour, minute, 0)
            .unwrap()
    }

    fn popup(minutes: i64) -> Value {
        json!({"method": "popup", "minutes": minutes})
    }

    fn overrides(minutes: &[i64]) -> Value {
        json!({"useDefault": false, "overrides": minutes.iter().map(|m| popup(*m)).collect::<Vec<_>>()})
    }

    fn timed(id: &str, start: (u32, u32, u32), minutes: i64, reminders: Value) -> Value {
        let from = utc(start.0, start.1, start.2);
        json!({
            "id": id, "iCalUID": format!("{id}@google.com"), "summary": id,
            "start": {"dateTime": from.to_rfc3339(), "timeZone": "UTC"},
            "end": {"dateTime": (from + TimeDelta::minutes(minutes)).to_rfc3339(), "timeZone": "UTC"},
            "reminders": reminders
        })
    }

    fn all_day(id: &str, date: &str, next: &str, reminders: Value) -> Value {
        json!({"id": id, "summary": id,
            "start": {"date": date}, "end": {"date": next}, "reminders": reminders})
    }

    /// An in-memory cache with the accounts `a` and `b`, each with calendar
    /// `cal` whose default reminder is 10 minutes.
    fn store() -> Store {
        let mut store = Store::open_in_memory().unwrap();
        for account in ["a", "b"] {
            store
                .upsert_account(account, &format!("{account}@x.test"))
                .unwrap();
            let calendar: Item<CalendarListEntry> = Item::from_value(json!({
                "id": "cal", "summary": "Cal", "selected": true,
                "defaultReminders": [popup(10)]
            }))
            .unwrap();
            store
                .apply_calendar_list_page(account, &[calendar], None)
                .unwrap();
        }
        store
    }

    fn put(store: &mut Store, account: &str, events: Vec<Value>) {
        let items: Vec<Item<EventFields>> = events
            .into_iter()
            .map(|e| Item::from_value(e).unwrap())
            .collect();
        store
            .apply_events_page(account, "cal", &items, None)
            .unwrap();
    }

    /// The reminders of everything in the cache around Christmas 2026.
    fn plan_of(store: &Store, tz: Tz) -> Vec<Reminder> {
        let range = Range {
            start: utc(1, 0, 0),
            end: utc(31, 0, 0),
        };
        plan(&store.reminder_sources(&range, tz).unwrap(), tz)
    }

    fn scheduler(plan: Vec<Reminder>) -> Scheduler {
        let mut scheduler = Scheduler::new(Ledger::default(), GRACE);
        scheduler.replan(plan);
        scheduler
    }

    fn keys(reminders: &[Reminder]) -> Vec<(String, DateTime<Utc>)> {
        reminders
            .iter()
            .map(|r| (r.title.clone().unwrap(), r.fire_at))
            .collect()
    }

    #[test]
    fn a_reminder_fires_its_minutes_before_the_start() {
        let mut store = store();
        put(
            &mut store,
            "a",
            vec![timed("m", (23, 10, 0), 60, overrides(&[30, 5]))],
        );
        let planned = plan_of(&store, Tz::UTC);
        assert_eq!(
            keys(&planned),
            vec![("m".into(), utc(23, 9, 30)), ("m".into(), utc(23, 9, 55))]
        );
        let mut scheduler = scheduler(planned);
        assert!(scheduler.take_due(utc(23, 9, 29)).is_empty());
        assert_eq!(scheduler.take_due(utc(23, 9, 30)).len(), 1);
        assert!(scheduler.take_due(utc(23, 9, 54)).is_empty());
        assert_eq!(scheduler.take_due(utc(23, 9, 55)).len(), 1);
        assert!(scheduler.take_due(utc(23, 10, 0)).is_empty());
    }

    #[test]
    fn the_calendars_defaults_apply_with_use_default() {
        let mut store = store();
        put(
            &mut store,
            "a",
            vec![timed("m", (23, 10, 0), 30, json!({"useDefault": true}))],
        );
        assert_eq!(
            keys(&plan_of(&store, Tz::UTC)),
            vec![("m".into(), utc(23, 9, 50))]
        );
    }

    #[test]
    fn a_reminder_never_fires_twice() {
        let mut store = store();
        put(
            &mut store,
            "a",
            vec![timed("m", (23, 10, 0), 60, overrides(&[10]))],
        );
        let mut scheduler = scheduler(plan_of(&store, Tz::UTC));
        assert_eq!(scheduler.take_due(utc(23, 9, 50)).len(), 1);
        for minute in [0, 1, 5, 14] {
            assert!(
                scheduler
                    .take_due(utc(23, 9, 50) + TimeDelta::minutes(minute))
                    .is_empty()
            );
        }
        // Planning again, as after a sync, changes nothing.
        scheduler.replan(plan_of(&store, Tz::UTC));
        assert!(scheduler.take_due(utc(23, 9, 51)).is_empty());
    }

    #[test]
    fn a_reminder_does_not_fire_again_after_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("reminders.json");
        let mut store = store();
        put(
            &mut store,
            "a",
            vec![timed("m", (23, 10, 0), 60, overrides(&[10]))],
        );

        let mut first = Scheduler::new(Ledger::load(&path), GRACE);
        first.replan(plan_of(&store, Tz::UTC));
        assert_eq!(first.take_due(utc(23, 9, 50)).len(), 1);
        assert!(first.ledger_mut().is_dirty());
        first.ledger_mut().save(&path).unwrap();

        // takt starts again two minutes later, still within the grace period.
        let mut second = Scheduler::new(Ledger::load(&path), GRACE);
        second.replan(plan_of(&store, Tz::UTC));
        assert!(second.take_due(utc(23, 9, 52)).is_empty());
    }

    #[test]
    fn waking_from_sleep_shows_what_came_due_recently_and_drops_the_old() {
        let mut store = store();
        put(
            &mut store,
            "a",
            vec![
                timed("old", (23, 9, 0), 120, overrides(&[10])), // due 8:50
                timed("recent", (23, 10, 5), 60, overrides(&[10])), // due 9:55
                timed("soon", (23, 10, 30), 60, overrides(&[10])), // due 10:20
                timed("later", (23, 12, 0), 60, overrides(&[10])), // due 11:50
            ],
        );
        let mut scheduler = scheduler(plan_of(&store, Tz::UTC));
        // The machine slept from 8:40 to 10:05.
        let due = scheduler.take_due(utc(23, 10, 5));
        assert_eq!(
            due.iter()
                .map(|r| r.title.as_deref().unwrap())
                .collect::<Vec<_>>(),
            vec!["recent"],
            "9:55 is 10 minutes ago and shown; 8:50 is long past and dropped"
        );
        assert!(
            scheduler.take_due(utc(23, 10, 6)).is_empty(),
            "old stays dropped"
        );
        assert_eq!(scheduler.take_due(utc(23, 10, 20)).len(), 1);
    }

    #[test]
    fn the_grace_period_is_inclusive_and_ends_after_it() {
        let mut store = store();
        put(
            &mut store,
            "a",
            vec![timed("m", (23, 12, 0), 120, overrides(&[10]))],
        );
        let planned = plan_of(&store, Tz::UTC); // due 11:50
        let mut at_limit = scheduler(planned.clone());
        assert_eq!(at_limit.take_due(utc(23, 11, 50) + GRACE).len(), 1);
        let mut past = scheduler(planned);
        assert!(
            past.take_due(utc(23, 11, 50) + GRACE + TimeDelta::seconds(1))
                .is_empty()
        );
    }

    #[test]
    fn nothing_is_shown_for_an_event_that_already_ended() {
        let mut store = store();
        // Due at the start of a 5 minute event; the machine wakes 10 minutes later.
        put(
            &mut store,
            "a",
            vec![timed("short", (23, 10, 0), 5, overrides(&[0]))],
        );
        let mut scheduler = scheduler(plan_of(&store, Tz::UTC));
        assert!(scheduler.take_due(utc(23, 10, 10)).is_empty());
    }

    #[test]
    fn an_event_with_no_length_still_gets_its_reminder_at_the_start() {
        let mut store = store();
        put(
            &mut store,
            "a",
            vec![timed("point", (23, 10, 0), 0, overrides(&[0]))],
        );
        let mut scheduler = scheduler(plan_of(&store, Tz::UTC));
        assert_eq!(scheduler.take_due(utc(23, 10, 0)).len(), 1);
    }

    #[test]
    fn a_zero_minute_reminder_shows_at_the_start() {
        let mut store = store();
        put(
            &mut store,
            "a",
            vec![timed("m", (23, 10, 0), 60, overrides(&[0]))],
        );
        let mut scheduler = scheduler(plan_of(&store, Tz::UTC));
        assert!(scheduler.take_due(utc(23, 9, 59)).is_empty());
        assert_eq!(scheduler.take_due(utc(23, 10, 0)).len(), 1);
    }

    #[test]
    fn each_occurrence_of_a_series_has_its_own_reminder() {
        let mut store = store();
        let mut series = timed("daily", (21, 9, 0), 30, overrides(&[10]));
        series["recurrence"] = json!(["RRULE:FREQ=DAILY;COUNT=5"]);
        put(&mut store, "a", vec![series]);
        let planned = plan_of(&store, Tz::UTC);
        let fire: Vec<_> = planned.iter().map(|r| r.fire_at).collect();
        assert_eq!(
            fire,
            vec![
                utc(21, 8, 50),
                utc(22, 8, 50),
                utc(23, 8, 50),
                utc(24, 8, 50),
                utc(25, 8, 50)
            ]
        );
        let mut scheduler = scheduler(planned);
        assert_eq!(scheduler.take_due(utc(23, 8, 50)).len(), 1);
        assert!(scheduler.take_due(utc(23, 8, 51)).is_empty());
        let next = scheduler.take_due(utc(24, 8, 50));
        assert_eq!(next.len(), 1);
        assert_eq!(next[0].start, utc(24, 9, 0));
    }

    #[test]
    fn a_moved_occurrence_fires_for_its_new_time_only() {
        let mut store = store();
        let mut series = timed("daily", (21, 9, 0), 30, overrides(&[10]));
        series["recurrence"] = json!(["RRULE:FREQ=DAILY;COUNT=5"]);
        let mut moved = timed("daily_20261223T090000Z", (23, 15, 0), 30, overrides(&[10]));
        moved["iCalUID"] = json!("daily@google.com");
        moved["recurringEventId"] = json!("daily");
        moved["originalStartTime"] = json!({"dateTime": utc(23, 9, 0).to_rfc3339()});
        put(&mut store, "a", vec![series, moved]);
        let fire: Vec<_> = plan_of(&store, Tz::UTC).iter().map(|r| r.fire_at).collect();
        assert!(fire.contains(&utc(23, 14, 50)), "the new time");
        assert!(!fire.contains(&utc(23, 8, 50)), "not the old one");
        assert_eq!(fire.len(), 5);
    }

    #[test]
    fn a_cancelled_occurrence_gives_no_reminder() {
        let mut store = store();
        let mut series = timed("daily", (21, 9, 0), 30, overrides(&[10]));
        series["recurrence"] = json!(["RRULE:FREQ=DAILY;COUNT=5"]);
        let cancelled = json!({
            "id": "daily_20261223T090000Z", "status": "cancelled",
            "recurringEventId": "daily",
            "originalStartTime": {"dateTime": utc(23, 9, 0).to_rfc3339()}
        });
        put(&mut store, "a", vec![series, cancelled]);
        let fire: Vec<_> = plan_of(&store, Tz::UTC).iter().map(|r| r.fire_at).collect();
        assert_eq!(fire.len(), 4);
        assert!(!fire.contains(&utc(23, 8, 50)));
    }

    #[test]
    fn a_deleted_event_stops_being_planned() {
        let mut store = store();
        put(
            &mut store,
            "a",
            vec![timed("m", (23, 10, 0), 60, overrides(&[10]))],
        );
        let mut scheduler = scheduler(plan_of(&store, Tz::UTC));
        put(
            &mut store,
            "a",
            vec![json!({"id": "m", "status": "cancelled"})],
        );
        scheduler.replan(plan_of(&store, Tz::UTC));
        assert!(scheduler.take_due(utc(23, 9, 50)).is_empty());
    }

    #[test]
    fn an_event_moved_by_sync_is_planned_for_its_new_time() {
        let mut store = store();
        put(
            &mut store,
            "a",
            vec![timed("m", (23, 10, 0), 60, overrides(&[10]))],
        );
        let mut scheduler = scheduler(plan_of(&store, Tz::UTC));
        assert_eq!(scheduler.take_due(utc(23, 9, 50)).len(), 1);
        // Moved to 11:00. The reminder for the old time stays shown; the new one is due at 10:50.
        put(
            &mut store,
            "a",
            vec![timed("m", (23, 11, 0), 60, overrides(&[10]))],
        );
        scheduler.replan(plan_of(&store, Tz::UTC));
        assert!(scheduler.take_due(utc(23, 9, 51)).is_empty());
        let due = scheduler.take_due(utc(23, 10, 50));
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].start, utc(23, 11, 0));
    }

    #[test]
    fn all_day_minutes_count_back_from_local_midnight_in_the_display_zone() {
        let mut store = store();
        // 900 minutes: 9:00 the evening before, as Google's "1 day before at 9am".
        put(
            &mut store,
            "a",
            vec![all_day(
                "holiday",
                "2026-12-25",
                "2026-12-26",
                overrides(&[900]),
            )],
        );
        let berlin = plan_of(&store, Tz::Europe__Berlin);
        // Midnight on the 25th in Berlin (UTC+1) is 23:00 UTC on the 24th; 15 h before is 08:00 UTC on the 24th.
        assert_eq!(berlin[0].fire_at, utc(24, 8, 0));
        assert!(berlin[0].all_day);
        assert_eq!(
            berlin[0].start_date,
            NaiveDate::from_ymd_opt(2026, 12, 25).unwrap()
        );
        let new_york = plan_of(&store, Tz::America__New_York);
        // Midnight on the 25th in New York (UTC-5) is 05:00 UTC.
        assert_eq!(new_york[0].fire_at, utc(24, 14, 0));
        let utc_plan = plan_of(&store, Tz::UTC);
        assert_eq!(utc_plan[0].fire_at, utc(24, 9, 0));
    }

    #[test]
    fn an_all_day_event_does_not_count_as_ended_until_its_last_day_is_over() {
        let mut store = store();
        put(
            &mut store,
            "a",
            vec![all_day("trip", "2026-12-25", "2026-12-27", overrides(&[0]))],
        );
        let mut scheduler = scheduler(plan_of(&store, Tz::UTC));
        assert_eq!(scheduler.take_due(utc(25, 0, 5)).len(), 1);
    }

    #[test]
    fn declined_events_give_no_reminder() {
        let mut store = store();
        let mut declined = timed("no", (23, 10, 0), 60, overrides(&[10]));
        declined["attendees"] =
            json!([{"email": "a@x.test", "self": true, "responseStatus": "declined"}]);
        let mut accepted = timed("yes", (23, 10, 0), 60, overrides(&[10]));
        accepted["attendees"] =
            json!([{"email": "a@x.test", "self": true, "responseStatus": "accepted"}]);
        let mut tentative = timed("maybe", (23, 10, 0), 60, overrides(&[10]));
        tentative["attendees"] =
            json!([{"email": "a@x.test", "self": true, "responseStatus": "tentative"}]);
        put(&mut store, "a", vec![declined, accepted, tentative]);
        let titles: Vec<_> = plan_of(&store, Tz::UTC)
            .into_iter()
            .filter_map(|r| r.title)
            .collect();
        assert_eq!(titles, vec!["maybe", "yes"]);
    }

    #[test]
    fn a_hidden_calendar_gives_no_reminder() {
        let mut store = store();
        put(
            &mut store,
            "a",
            vec![timed("m", (23, 10, 0), 60, overrides(&[10]))],
        );
        assert_eq!(plan_of(&store, Tz::UTC).len(), 1);
        store.set_calendar_visible("a", "cal", Some(false)).unwrap();
        assert!(plan_of(&store, Tz::UTC).is_empty());
        store.set_calendar_visible("a", "cal", Some(true)).unwrap();
        assert_eq!(plan_of(&store, Tz::UTC).len(), 1);
    }

    #[test]
    fn the_same_event_on_two_accounts_reminds_once() {
        let mut store = store();
        let event = timed("shared", (23, 10, 0), 60, overrides(&[10]));
        put(&mut store, "a", vec![event.clone()]);
        put(&mut store, "b", vec![event]);
        let planned = plan_of(&store, Tz::UTC);
        assert_eq!(planned.len(), 1);
        let mut scheduler = scheduler(planned);
        assert_eq!(scheduler.take_due(utc(23, 9, 50)).len(), 1);
    }

    #[test]
    fn a_declined_copy_does_not_hide_the_accepted_one() {
        let mut store = store();
        let mut declined = timed("shared", (23, 10, 0), 60, overrides(&[10]));
        declined["attendees"] =
            json!([{"email": "a@x.test", "self": true, "responseStatus": "declined"}]);
        put(&mut store, "a", vec![declined]);
        put(
            &mut store,
            "b",
            vec![timed("shared", (23, 10, 0), 60, overrides(&[10]))],
        );
        let planned = plan_of(&store, Tz::UTC);
        assert_eq!(planned.len(), 1);
        assert_eq!(planned[0].event.account_id, "b");
    }

    #[test]
    fn copies_with_different_reminders_keep_all_of_them() {
        let mut store = store();
        put(
            &mut store,
            "a",
            vec![timed("shared", (23, 10, 0), 60, overrides(&[10]))],
        );
        put(
            &mut store,
            "b",
            vec![timed("shared", (23, 10, 0), 60, overrides(&[10, 30]))],
        );
        let minutes: Vec<_> = plan_of(&store, Tz::UTC).iter().map(|r| r.minutes).collect();
        assert_eq!(minutes, vec![30, 10]);
    }

    #[test]
    fn events_with_no_reminder_or_only_email_give_none() {
        let mut store = store();
        let mut email = timed(
            "email",
            (23, 10, 0),
            60,
            json!({"useDefault": false,
            "overrides": [{"method": "email", "minutes": 10}]}),
        );
        email["summary"] = json!("email");
        let mut none = timed("none", (23, 10, 0), 60, json!({"useDefault": false}));
        none["summary"] = json!("none");
        let mut absent = timed("absent", (23, 10, 0), 60, json!(null));
        absent.as_object_mut().unwrap().remove("reminders");
        put(&mut store, "a", vec![email, none, absent]);
        assert!(plan_of(&store, Tz::UTC).is_empty());
    }

    #[test]
    fn several_due_at_once_come_back_in_start_order() {
        let mut store = store();
        put(
            &mut store,
            "a",
            vec![
                timed("b", (23, 10, 30), 30, overrides(&[40])),
                timed("a", (23, 10, 0), 30, overrides(&[10])),
            ],
        );
        let mut scheduler = scheduler(plan_of(&store, Tz::UTC));
        let due = scheduler.take_due(utc(23, 9, 55));
        let titles: Vec<_> = due.iter().filter_map(|r| r.title.as_deref()).collect();
        assert_eq!(titles, vec!["a", "b"]);
    }

    #[test]
    fn the_ledger_is_pruned_but_never_inside_the_grace_period() {
        let mut store = store();
        put(
            &mut store,
            "a",
            vec![timed("m", (23, 10, 0), 60, overrides(&[10]))],
        );
        let mut scheduler = scheduler(plan_of(&store, Tz::UTC));
        scheduler.take_due(utc(23, 9, 50));
        scheduler.take_due(utc(23, 10, 0));
        assert_eq!(scheduler.ledger_mut().len(), 1);
        scheduler.take_due(utc(25, 10, 0));
        assert!(scheduler.ledger_mut().is_empty());
    }
}
