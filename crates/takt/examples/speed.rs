//! Times what takt does while it runs, over a big made-up cache: every read
//! behind the views, a page of sync, and frames of the main window drawn
//! without a screen.
//!
//! ```text
//! cargo run -p takt --release --example speed
//! cargo run -p takt --release --example speed -- reads
//! cargo run -p takt --release --example speed -- frames
//! ```
//!
//! The cache holds three accounts with nine calendars, 20,000 single events
//! over six years, 240 repeating ones that began up to ten years ago with one
//! in eight of their occurrences moved or cancelled, 600 tasks, and 12,000
//! tracked entries over four years. Times are medians. Frames are drawn with
//! GPUI's test platform: layout and painting are real, glyphs are not, so they
//! are for comparing with each other and not with what a screen shows.

use std::path::Path;
use std::time::{Duration, Instant};

use chrono::{DateTime, Datelike as _, NaiveDate, TimeDelta, TimeZone as _, Utc, Weekday};
use chrono_tz::Tz;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, InputEvent as _, Point, ScrollDelta,
    ScrollWheelEvent, TestAppContext, WindowBounds, WindowOptions, point, px, size,
};
use serde_json::{Value, json};
use takt::config::ViewSettings;
use takt::insights::{self, Kind, Options, Period, WorkWeek};
use takt::model::{Query, load_snapshot};
use takt::view::{ViewKind, visible_days};
use takt_google::model::{CalendarListEntry, EventFields, Item, TaskFields, TaskListFields};
use takt_store::{Range, Store, local_days};
use takt_time::{NewEntry, TimeStore};

const TZ: Tz = Tz::Europe__Berlin;
const TITLES: [&str; 8] = [
    "Standup",
    "Design review",
    "Lunch",
    "Gym",
    "1:1 with Sam",
    "Planning",
    "Interview",
    "Budget",
];

fn times(start: DateTime<Utc>, minutes: i64) -> (Value, Value) {
    let at = |t: DateTime<Utc>| json!({"dateTime": t.with_timezone(&TZ).to_rfc3339(), "timeZone": "Europe/Berlin"});
    (at(start), at(start + TimeDelta::minutes(minutes)))
}

/// An event about as long as Google sends them.
fn event(id: String, n: i64, start: DateTime<Utc>, minutes: i64) -> Value {
    let (from, to) = times(start, minutes);
    let guests: Vec<Value> = (0..n % 6)
        .map(|g| {
            json!({"email": format!("guest{g}@example.com"), "displayName": format!("Guest {g}"),
                   "responseStatus": "accepted"})
        })
        .collect();
    json!({
        "kind": "calendar#event", "etag": "\"3456789012345678\"", "id": id,
        "status": "confirmed", "htmlLink": "https://www.google.com/calendar/event?eid=abcdefghijkl",
        "created": "2024-03-01T09:00:00.000Z", "updated": "2024-03-02T09:00:00.000Z",
        "summary": TITLES[n as usize % TITLES.len()],
        "description": "Agenda and notes, a few hundred bytes of them. ".repeat(6),
        "location": "Room 4", "creator": {"email": "me@example.com", "self": true},
        "organizer": {"email": "me@example.com", "self": true},
        "start": from, "end": to, "iCalUID": format!("{id}@google.com"), "sequence": 0,
        "attendees": guests, "reminders": {"useDefault": true}, "eventType": "default"
    })
}

/// A repeating event and the occurrences of it that were changed.
fn series(n: i64, now: DateTime<Utc>) -> Vec<Value> {
    let first = (now - TimeDelta::days(n * 15 + 20))
        .with_timezone(&TZ)
        .date_naive();
    // Never a weekend, which the rule for workdays would skip.
    let first = first - TimeDelta::days(first.weekday().num_days_from_monday().into()) // Monday
        + TimeDelta::days(n % 5);
    let local = |date: NaiveDate| {
        TZ.from_local_datetime(&date.and_hms_opt(8 + (n % 9) as u32, 0, 0).unwrap())
            .unwrap()
            .to_utc()
    };
    let id = format!("series{n}");
    let mut master = event(id.clone(), n, local(first), 30);
    // Half have ended, as when "this and following" was changed.
    let ended = n % 2 == 1;
    let until = if ended { ";UNTIL=20260901T000000Z" } else { "" };
    let (rule, step) = match n % 20 {
        0..12 => (format!("FREQ=WEEKLY{until}"), Some(7)),
        12 | 13 => (format!("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR{until}"), Some(1)),
        14 | 15 => (format!("FREQ=WEEKLY;INTERVAL=2{until}"), Some(14)),
        16 | 17 => (format!("FREQ=MONTHLY{until}"), None),
        18 => ("FREQ=WEEKLY;COUNT=600".to_owned(), Some(7)),
        _ => ("FREQ=YEARLY".to_owned(), None),
    };
    master["recurrence"] = json!([format!("RRULE:{rule}")]);
    let mut out = vec![master];
    let Some(step) = step else { return out };
    let mut date = first + TimeDelta::days(step);
    let mut count = 1;
    while local(date) < now {
        if !matches!(date.weekday(), Weekday::Sat | Weekday::Sun) {
            if count % 8 == 0 {
                let start = local(date);
                let key = format!("{id}_{}", start.format("%Y%m%dT%H%M%SZ"));
                let mut changed = event(key.clone(), n, start + TimeDelta::hours(1), 30);
                if count % 16 == 0 {
                    changed = json!({"id": key, "status": "cancelled"});
                }
                changed["recurringEventId"] = json!(id);
                changed["originalStartTime"] = times(start, 0).0;
                out.push(changed);
            }
            count += 1;
        }
        date += TimeDelta::days(step);
    }
    out
}

const CALENDARS: i64 = 9;

fn place(n: i64) -> (String, String) {
    let calendar = n % CALENDARS;
    (format!("acc{}", calendar / 3), format!("cal{calendar}"))
}

fn items(events: Vec<Value>) -> Vec<Item<EventFields>> {
    events
        .into_iter()
        .map(|e| Item::from_value(e).unwrap())
        .collect()
}

/// Fills the cache the way a first sync does, and returns how long the store
/// took over it.
fn fill(db: &Path, now: DateTime<Utc>) -> (Duration, usize) {
    let mut store = Store::open(db).unwrap();
    for account in 0..3 {
        let id = format!("acc{account}");
        store
            .upsert_account(&id, &format!("me{account}@example.com"))
            .unwrap();
        let calendars: Vec<Item<CalendarListEntry>> = (account * 3..account * 3 + 3)
            .map(|c| {
                Item::from_value(json!({
                    "id": format!("cal{c}"), "summary": format!("Calendar {c}"), "selected": c != 8,
                    "primary": c % 3 == 0, "accessRole": "owner", "timeZone": "Europe/Berlin",
                    "backgroundColor": "#039be5",
                    "defaultReminders": [{"method": "popup", "minutes": 10}]
                }))
                .unwrap()
            })
            .collect();
        store
            .apply_calendar_list_page(&id, &calendars, None)
            .unwrap();
    }
    let mut by_calendar: Vec<Vec<Value>> = (0..CALENDARS).map(|_| Vec::new()).collect();
    for n in 0..20_000 {
        // Working hours of the days from five years ago to a year ahead.
        let day = now - TimeDelta::days(5 * 365) + TimeDelta::days(n * 157 % (6 * 365));
        let start = day.date_naive().and_hms_opt(7, 0, 0).unwrap().and_utc()
            + TimeDelta::minutes(n * 7 % 44 * 15);
        by_calendar[(n % CALENDARS) as usize].push(event(format!("single{n}"), n, start, 45));
    }
    for n in 0..240 {
        by_calendar[(n % CALENDARS) as usize].extend(series(n, now));
    }
    let mut spent = Duration::ZERO;
    let mut rows = 0;
    for (n, events) in by_calendar.into_iter().enumerate() {
        let (account, calendar) = place(n as i64);
        let events = items(events);
        rows += events.len();
        for page in events.chunks(250) {
            let begun = Instant::now();
            store
                .apply_events_page(&account, &calendar, page, None)
                .unwrap();
            spent += begun.elapsed();
        }
    }
    let list: Item<TaskListFields> =
        Item::from_value(json!({"id": "tasks", "title": "Tasks"})).unwrap();
    store.apply_task_lists("acc0", &[list]).unwrap();
    let today = now.date_naive();
    let tasks: Vec<Item<TaskFields>> = (0..600)
        .map(|n| {
            let mut task = json!({
                "id": format!("task{n}"), "title": format!("Write part {n} of the report"),
                "notes": "What it is about.", "status": "needsAction",
                "position": format!("{n:020}"),
            });
            if n % 3 == 0 {
                let due = today + TimeDelta::days(n / 3 % 60 - 20);
                task["due"] = json!(format!("{due}T00:00:00.000Z"));
            }
            if n % 3 != 1 {
                task["status"] = json!("completed");
                task["completed"] = json!((now - TimeDelta::hours(n)).to_rfc3339());
            }
            Item::from_value(task).unwrap()
        })
        .collect();
    store
        .apply_tasks_page("acc0", "tasks", &tasks, None)
        .unwrap();
    (spent, rows)
}

fn fill_time(path: &Path, now: DateTime<Utc>) {
    {
        TimeStore::open(path).unwrap();
    }
    let mut store = TimeStore::open(path).unwrap();
    for n in 0..12_000 {
        let start = now - TimeDelta::minutes((n + 1) * 175);
        store
            .insert_finished(
                NewEntry::titled(TITLES[n as usize % TITLES.len()]),
                start,
                start + TimeDelta::minutes(50),
            )
            .unwrap();
    }
}

fn print(name: &str, time: Duration, what: &str) {
    println!("{name:28} {:>9.2} ms  {what}", time.as_secs_f64() * 1000.);
}

/// Prints the median time of runs that take a second and a half between them.
fn timed(name: &str, unit: &str, mut run: impl FnMut() -> usize) {
    let mut found = run();
    let mut times = Vec::new();
    let begun = Instant::now();
    while times.len() < 5 || (begun.elapsed() < Duration::from_millis(1500) && times.len() < 200) {
        let at = Instant::now();
        found = run();
        times.push(at.elapsed());
    }
    times.sort();
    print(name, times[times.len() / 2], &format!("{found} {unit}"));
}

fn reads(db: &Path, time_db: &Path, now: DateTime<Utc>) {
    let today = now.with_timezone(&TZ).date_naive();
    for view in [
        ViewKind::Day,
        ViewKind::Week,
        ViewKind::Month,
        ViewKind::Agenda,
    ] {
        let (from, to) = visible_days(view, today, Weekday::Mon);
        let query = Query {
            tz: TZ,
            secondary_tz: None,
            today,
            view,
            from,
            to,
        };
        timed(&format!("view: {view:?}"), "events", || {
            let s = load_snapshot(db, &query).unwrap();
            s.grid.order.len()
                + s.month.order.len()
                + s.sections.iter().map(|s| s.rows.len()).sum::<usize>()
        });
    }
    timed("title bar: up next", "events", || {
        takt::next_up::read(db, now, TZ).unwrap().events.len()
    });
    timed("reminders: four weeks", "occurrences", || {
        let range = Range {
            start: now - TimeDelta::hours(2),
            end: now + TimeDelta::days(29),
        };
        let store = Store::open_read_only(db).unwrap();
        store.reminder_sources(&range, TZ).unwrap().len()
    });
    let options = |calendars: usize| Options {
        tz: TZ,
        work: WorkWeek::default(),
        hidden: vec![false; calendars],
    };
    timed("insights: week", "events", || {
        let period = Period::of(Kind::Week, today, Weekday::Mon);
        let read = takt::insights_read::read(db, TZ, period.lookback_from(), period.to, true);
        let read = read.unwrap();
        insights::report(&read.events, period, &options(read.calendars.len()));
        read.events.len()
    });
    timed("insights: year", "events", || {
        let day = |year| NaiveDate::from_ymd_opt(year, 1, 1).unwrap();
        let (from, to) = (day(today.year()), day(today.year() + 1));
        let read = takt::insights_read::read(db, TZ, from, to, false).unwrap();
        insights::year_load(&read.events, today.year(), &options(read.calendars.len()));
        read.events.len()
    });
    timed("palette: search", "found", || {
        let found = takt::search::find_events(db, "review", now, TZ, true, 8);
        found.unwrap().len()
    });
    timed("quick add: history", "events", || {
        let store = Store::open_read_only(db).unwrap();
        let past = store.past_events(now - TimeDelta::days(365), 4000).unwrap();
        past.len() + store.tasks_all().unwrap().len()
    });
    let time = TimeStore::open(time_db).unwrap();
    let day = local_days(today, today + TimeDelta::days(1), TZ);
    timed("timesheet: day", "entries", || {
        time.between(day.start, day.end, now).unwrap().len()
    });
    let mut store = Store::open(db).unwrap();
    let mut round = 0;
    timed("sync: one changed event", "rows", || {
        round += 1;
        let changed = items(vec![event("single3".into(), round, now, 45)]);
        let (account, calendar) = place(3);
        store
            .apply_events_page(&account, &calendar, &changed, None)
            .unwrap();
        changed.len()
    });
}

/// The median time of drawing a frame after `before`, which is not counted.
fn frames(
    name: &str,
    what: &str,
    window: AnyWindowHandle,
    cx: &mut TestAppContext,
    before: impl Fn(usize, &mut gpui_kit::Window, &mut gpui_kit::App),
) {
    let mut times: Vec<Duration> = (0..60)
        .map(|n| {
            cx.update_window(window, |_, window, cx| {
                before(n, window, cx);
                let begun = Instant::now();
                window.draw(cx).clear(cx);
                begun.elapsed()
            })
            .unwrap()
        })
        .collect();
    times.sort();
    print(name, times[times.len() / 2], what);
}

fn draw(db: &Path) {
    let mut cx = TestAppContext::single();
    let cx = &mut cx;
    cx.update(|cx| {
        gpui_kit::init(cx);
        takt::ui::look::init(None, cx);
        cx.set_reduce_motion(true);
        takt::keys::bind(cx);
    });
    let (commands, _commands_rx) = async_channel::unbounded();
    let (_events_tx, events) = async_channel::unbounded();
    let (window, _view) = cx.update(|cx| {
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: Point::default(),
                size: size(px(1600.), px(1000.)),
            })),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            let settings = ViewSettings {
                time_zone: Some(TZ),
                ..Default::default()
            };
            let db = db.to_path_buf();
            cx.new(|cx| takt::ui::MainView::new(db, settings, commands, events, window, cx))
        })
        .unwrap()
    });
    cx.run_until_parked();
    let settle = |cx: &mut TestAppContext, key: Option<&str>| {
        for key in key.into_iter().map(Some).chain([None, None]) {
            cx.update_window(window, |_, window, cx| match key {
                Some(key) => window.press(key, cx),
                None => window.render_frame(cx),
            })
            .unwrap();
            cx.run_until_parked();
        }
    };
    // A wheel step over the calendar, or over the panel at the right.
    let wheel = |x: f32| {
        move |n: usize, window: &mut gpui_kit::Window, cx: &mut gpui_kit::App| {
            let step = if n % 20 < 10 { -40. } else { 40. };
            window.dispatch_event(
                ScrollWheelEvent {
                    position: point(px(x), px(600.)),
                    delta: ScrollDelta::Pixels(point(px(0.), px(step))),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
        }
    };
    let all = |_: usize, window: &mut gpui_kit::Window, _: &mut gpui_kit::App| window.refresh();
    settle(cx, None);
    frames("frame: week, all of it", "", window, cx, all);
    frames("frame: week, wheel", "", window, cx, wheel(800.));
    settle(cx, Some("g"));
    frames("frame: tasks, wheel there", "", window, cx, wheel(1500.));
    frames("frame: tasks, wheel on week", "", window, cx, wheel(800.));
    settle(cx, Some("g"));
    settle(cx, Some("shift-t"));
    frames("frame: timesheet, wheel", "", window, cx, wheel(800.));
    settle(cx, Some("shift-t"));
    settle(cx, Some("shift-i"));
    frames("frame: insights, wheel", "", window, cx, wheel(800.));
    settle(cx, Some("shift-i"));
    settle(cx, Some("m"));
    frames("frame: month, all of it", "", window, cx, all);
    settle(cx, Some("a"));
    frames("frame: agenda, wheel", "", window, cx, wheel(800.));
}

fn main() {
    let only = std::env::args().nth(1);
    let wants = |part: &str| only.as_deref().is_none_or(|only| only == part);
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("takt.sqlite3");
    let time_db = dir.path().join(takt_time::FILE_NAME);
    let now = Utc::now();
    let (spent, rows) = fill(&db, now);
    print("sync: the whole cache", spent, &format!("{rows} rows"));
    fill_time(&time_db, now);
    if wants("reads") {
        reads(&db, &time_db, now);
    }
    if wants("frames") {
        draw(&db);
    }
}
