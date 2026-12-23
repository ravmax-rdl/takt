//! The GPUI side of reminders: reads the cache, asks the scheduler what is
//! due, shows OS notifications and reports clicks on them.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use chrono_tz::Tz;
use gpui_kit::{App, SystemNotification, SystemNotificationAction, Task};
use takt_store::{Range, Store};

use crate::calls::{Call, find_call};
use crate::clock;

use super::Ledger;
use super::scheduler::{EventRef, Reminder, Scheduler, plan};
use super::text::toast_text;
use crate::clock;

/// How often the scheduler looks at the clock. A reminder is at most this late.
const TICK: Duration = Duration::from_secs(15);
/// The cache is read again at least this often, so the window of planned
/// reminders keeps moving forward even when nothing is synced.
const REPLAN_EVERY: TimeDelta = TimeDelta::minutes(30);
/// Google allows reminders up to four weeks ahead; plan a little further.
const HORIZON: TimeDelta = TimeDelta::days(29);

/// What a click on a reminder notification should show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reveal {
    pub event: EventRef,
    /// The local day the event starts on.
    pub date: NaiveDate,
    /// Where its call is, if it has one.
    pub call: Option<Call>,
}

/// The id of the notification's button that joins the call.
const JOIN_ACTION: &str = "join";

/// Called when the user clicks a reminder.
pub type ClickHandler = Box<dyn Fn(Reveal, &mut App)>;

pub struct ServiceOptions {
    pub db_file: PathBuf,
    pub ledger_file: PathBuf,
    pub tz: Tz,
    /// How late a reminder may still be shown.
    pub grace: TimeDelta,
    pub on_click: ClickHandler,
}

/// What reading the cache gave.
struct Planned {
    reminders: Vec<Reminder>,
    /// Per account: does it use a 24-hour clock?
    use_24h: HashMap<String, bool>,
}

/// Reads the cache and plans every reminder from just before `now` to the horizon.
fn compute_plan(db_file: &Path, now: DateTime<Utc>, tz: Tz, grace: TimeDelta) -> Option<Planned> {
    let store = match Store::open_read_only(db_file) {
        Ok(store) => store,
        Err(error) => {
            tracing::warn!(%error, "reminders: cannot open the cache");
            return None;
        }
    };
    // An occurrence whose reminder is still showable started at or after now - grace.
    let range = Range {
        start: now - grace - TimeDelta::hours(1),
        end: now + HORIZON,
    };
    let sources = match store.reminder_sources(&range, tz) {
        Ok(sources) => sources,
        Err(error) => {
            tracing::warn!(%error, "reminders: cannot read the cache");
            return None;
        }
    };
    let mut use_24h = HashMap::new();
    for source in &sources {
        let account = &source.occurrence.account_id;
        if !use_24h.contains_key(account) {
            let flag = store
                .settings(account)
                .map(|settings| {
                    settings
                        .get("format24HourTime")
                        .is_some_and(|v| v == "true")
                })
                .unwrap_or(false);
            use_24h.insert(account.clone(), flag);
        }
    }
    let mut reminders = plan(&sources, tz);
    // Which of the events have a call is in their JSON, read once for each.
    let mut calls: HashMap<(String, String, String), Option<Call>> = HashMap::new();
    for reminder in &mut reminders {
        let event = &reminder.event;
        let id = (
            event.account_id.clone(),
            event.calendar_id.clone(),
            event.event_id.clone(),
        );
        reminder.call = calls
            .entry(id)
            .or_insert_with_key(|(account, calendar, event)| {
                let raw = store.event_raw(account, calendar, event).ok().flatten();
                raw.as_ref().and_then(find_call)
            })
            .clone();
    }
    Some(Planned { reminders, use_24h })
}

/// Starts the loop. It lives as long as the returned task.
pub fn start(cx: &mut App, options: ServiceOptions) -> Task<()> {
    let ServiceOptions {
        db_file,
        ledger_file,
        tz,
        grace,
        on_click,
    } = options;
    // Notification tag -> where its click goes.
    let shown: Rc<RefCell<HashMap<String, Reveal>>> = Rc::default();
    let clicks = shown.clone();
    cx.on_system_notification_response(move |response, cx| {
        let reveal = clicks.borrow().get(response.tag.as_ref()).cloned();
        let Some(reveal) = reveal else { return };
        // The "Join" button goes straight to the call; a click on the
        // notification shows the event.
        if response.action_id.as_deref() == Some(JOIN_ACTION)
            && let Some(call) = &reveal.call
        {
            cx.open_url(&call.url);
            return;
        }
        on_click(reveal, cx);
    });

    cx.spawn(async move |cx| {
        let mut scheduler = Scheduler::new(Ledger::load(&ledger_file), grace);
        let mut use_24h: HashMap<String, bool> = HashMap::new();
        // A connection kept open only to see whether sync has written.
        let mut watcher: Option<Store> = None;
        let mut last_version: Option<i64> = None;
        let mut last_plan: Option<DateTime<Utc>> = None;
        loop {
            let now = clock::now();
            if watcher.is_none() {
                watcher = Store::open_read_only(&db_file).ok();
            }
            let version = watcher.as_ref().and_then(|s| s.data_version().ok());
            if version.is_none() {
                watcher = None;
            }
            let stale = last_plan.is_none_or(|at| now - at >= REPLAN_EVERY || now < at);
            if stale || version != last_version {
                let db = db_file.clone();
                let planned = cx
                    .background_executor()
                    .spawn(async move { compute_plan(&db, now, tz, grace) })
                    .await;
                if let Some(planned) = planned {
                    scheduler.replan(planned.reminders);
                    use_24h = planned.use_24h;
                    last_plan = Some(now);
                    last_version = version;
                }
            }

            let due = scheduler.take_due(clock::now());
            if !due.is_empty() {
                // Remember before showing: a crash in between loses a
                // notification rather than repeating it forever.
                if scheduler.ledger_mut().is_dirty()
                    && let Err(error) = scheduler.ledger_mut().save(&ledger_file)
                {
                    tracing::warn!(%error, "cannot save the reminder ledger");
                }
                let shown = shown.clone();
                cx.update(|cx| {
                    for reminder in &due {
                        let clock24 = use_24h.get(&reminder.event.account_id).copied();
                        show(reminder, tz, clock24.unwrap_or(false), &shown, cx);
                    }
                });
            } else if scheduler.ledger_mut().is_dirty()
                && let Err(error) = scheduler.ledger_mut().save(&ledger_file)
            {
                tracing::warn!(%error, "cannot save the reminder ledger");
            }
            cx.background_executor().timer(TICK).await;
        }
    })
}

fn show(
    reminder: &Reminder,
    tz: Tz,
    use_24h: bool,
    shown: &RefCell<HashMap<String, Reveal>>,
    cx: &mut App,
) {
    let text = toast_text(reminder, clock::now(), tz, use_24h);
    let tag = reminder.key.clone();
    shown.borrow_mut().insert(
        tag.clone(),
        Reveal {
            event: reminder.event.clone(),
            date: reminder.start_date,
            call: reminder.call.clone(),
        },
    );
    tracing::info!(title = %text.title, "showing a reminder");
    // Where the system can draw buttons, an event with a call gets "Join".
    let actions = reminder
        .call
        .iter()
        .map(|_| SystemNotificationAction {
            id: JOIN_ACTION.into(),
            label: "Join".into(),
        })
        .collect();
    cx.show_system_notification(SystemNotification {
        tag: tag.into(),
        title: text.title.into(),
        body: text.body.into(),
        actions,
    });
}

/// A made-up reminder, to check by hand that notifications reach the screen.
pub fn show_test_notification(now: DateTime<Utc>, cx: &mut App) {
    let start = now + TimeDelta::minutes(10);
    let reminder = Reminder {
        key: "takt.test".into(),
        fire_at: now,
        minutes: 10,
        start,
        end: start + TimeDelta::minutes(30),
        all_day: false,
        start_date: start.date_naive(),
        title: Some("Test reminder from takt".into()),
        location: Some("Notifications are working".into()),
        event: EventRef {
            account_id: String::new(),
            calendar_id: String::new(),
            event_id: String::new(),
            instance_id: String::new(),
        },
        call: None,
    };
    let text = toast_text(&reminder, now, crate::display_zone(), true);
    cx.show_system_notification(SystemNotification {
        tag: "takt.test".into(),
        title: text.title.into(),
        body: text.body.into(),
        actions: Vec::new(),
    });
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone as _;
    use serde_json::json;
    use takt_google::model::{CalendarListEntry, EventFields, Item};

    use super::*;

    #[test]
    fn a_reminder_knows_the_call_of_its_event() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("takt.sqlite3");
        let mut store = Store::open(&db).unwrap();
        store.upsert_account("a", "a@x.test").unwrap();
        let calendar: Item<CalendarListEntry> =
            Item::from_value(json!({"id": "cal", "selected": true})).unwrap();
        store
            .apply_calendar_list_page("a", &[calendar], None)
            .unwrap();
        let event = |id: &str, extra: serde_json::Value| -> Item<EventFields> {
            let mut raw = json!({
                "id": id, "summary": id,
                "start": {"dateTime": "2026-12-23T10:00:00Z"},
                "end": {"dateTime": "2026-12-23T11:00:00Z"},
                "reminders": {"useDefault": false, "overrides": [{"method": "popup", "minutes": 10}]}
            });
            raw.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            Item::from_value(raw).unwrap()
        };
        store
            .apply_events_page(
                "a",
                "cal",
                &[
                    event(
                        "meet",
                        json!({"hangoutLink": "https://meet.google.com/abc-defg-hij"}),
                    ),
                    event("zoom", json!({"location": "https://zoom.us/j/123456789"})),
                    event("none", json!({"location": "Room 3"})),
                ],
                None,
            )
            .unwrap();
        let now = Utc.with_ymd_and_hms(2026, 12, 23, 9, 0, 0).unwrap();
        let planned = compute_plan(&db, now, Tz::UTC, TimeDelta::minutes(15)).unwrap();
        let call = |title: &str| {
            planned
                .reminders
                .iter()
                .find(|r| r.title.as_deref() == Some(title))
                .unwrap()
                .call
                .as_ref()
                .map(|call| call.service.name())
        };
        assert_eq!(call("meet"), Some("Google Meet"));
        assert_eq!(call("zoom"), Some("Zoom"));
        assert_eq!(call("none"), None);
    }

    #[test]
    fn the_plan_is_read_from_the_cache_file_with_each_accounts_clock() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("takt.sqlite3");
        let mut store = Store::open(&db).unwrap();
        store.upsert_account("a", "a@x.test").unwrap();
        let calendar: Item<CalendarListEntry> =
            Item::from_value(json!({"id": "cal", "selected": true})).unwrap();
        store
            .apply_calendar_list_page("a", &[calendar], None)
            .unwrap();
        let event: Item<EventFields> = Item::from_value(json!({
            "id": "e", "summary": "Soon",
            "start": {"dateTime": "2026-12-23T10:00:00Z"},
            "end": {"dateTime": "2026-12-23T11:00:00Z"},
            "reminders": {"useDefault": false, "overrides": [{"method": "popup", "minutes": 10}]}
        }))
        .unwrap();
        store.apply_events_page("a", "cal", &[event], None).unwrap();
        store
            .put_settings(
                "a",
                &[Item::from_value(json!({"id": "format24HourTime", "value": "true"})).unwrap()],
            )
            .unwrap();

        let now = Utc.with_ymd_and_hms(2026, 12, 23, 9, 0, 0).unwrap();
        let planned = compute_plan(&db, now, Tz::UTC, TimeDelta::minutes(15)).unwrap();
        assert_eq!(planned.reminders.len(), 1);
        assert_eq!(
            planned.reminders[0].fire_at,
            Utc.with_ymd_and_hms(2026, 12, 23, 9, 50, 0).unwrap()
        );
        assert_eq!(planned.use_24h.get("a"), Some(&true));

        // Too far ahead is not planned yet; a missing cache gives nothing.
        let early = now - TimeDelta::days(40);
        assert!(
            compute_plan(&db, early, Tz::UTC, TimeDelta::minutes(15))
                .unwrap()
                .reminders
                .is_empty()
        );
        assert!(
            compute_plan(
                &dir.path().join("none"),
                now,
                Tz::UTC,
                TimeDelta::minutes(15)
            )
            .is_none()
        );
    }
}
