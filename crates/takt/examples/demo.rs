//! Opens takt's main view over made-up events, with no Google account and no
//! sync. For looking at the views and the editor while working on them:
//!
//! ```text
//! cargo run -p takt --example demo -- month
//! ```
//!
//! The argument is the view to open in: day, week (the default), month or agenda.
//! Add `new` to open with the editor on a new event, `tasks` to open with
//! the tasks panel, or `insights` to open with where the time goes. The demo
//! holds half a year of made-up weeks, for the insights to average.
//!
//! Add `notify` to try reminders and the tray without an account: a tray icon
//! with the menu, a test notification two seconds after start, and a made-up
//! event "Reminder demo" three minutes out whose reminders come one and two
//! minutes ahead of it. Closing the window hides it in the tray; click the
//! icon to bring it back, or use Quit in the tray menu. On Windows this
//! registers takt's notification identity under
//! `HKCU\Software\Classes\AppUserModelId\dev.takt.takt`.
//!
//! Add `underway` to start with an event that began twenty minutes ago, so the
//! title bar shows the time left rather than the next event.
//!
//! Calls: "Team sync" (Zoom) starts four minutes after the demo opens, then
//! come a Google Meet and a Teams event today. Nothing is opened: the demo has
//! no browser to hand the links to, but `O` does ask for it.
//!/n//! Add `away` to start as if takt had been closed for 20 minutes with the
//! timer running, which it asks about. The demo has a week of tracked time,
//! a timer that runs, and `s`, `y` and Shift+T to try it with.
//!
//! Add `idle` to be asked about time away after 1 minute without input, not
//! 10: leave the mouse and the keyboard alone, then move the mouse.
//!
//! Add `first-run` to see the setup screen shown before Google access is set up.
//!
//! Add `light` or `dark` to override the system's appearance.
//!
//! Changes are answered by a stand-in for the sync thread that applies them
//! to the temporary cache, so creating, editing, dragging and deleting can be
//! tried, and so can adding, completing, editing, moving and deleting tasks.
//! Repeating events answer all three scopes of the prompt. It does not reset
//! occurrences changed on their own when a series changes, as Google does.

use chrono::{Datelike as _, NaiveDate, NaiveDateTime, TimeDelta, Timelike as _, Utc};
use gpui_kit::component::TitleBar;
use gpui_kit::*;
use serde_json::{Value, json};
use takt::appearance::Mode;
use takt::config::{ReminderSettings, TimeSettings, ViewSettings};
use takt::draft::{merge_patch, occurrence_raw};
use takt::series::when_of;
use takt::ui::MainView;
use takt::ui::controls::{message_frame, window_frame};
use takt::ui::first_run::FirstRun;
use takt::view::ViewKind;
use takt_google::model::{
    CalendarListEntry, Colors, EventFields, Item, Setting, TaskFields, TaskListFields,
};
use takt_store::{ChangeSet, Store, When};
use takt_sync::{
    Command, Recreate, SyncEvent, SyncState, TaskOp, TaskWriteRequest, WriteError, WriteOp,
    WriteOutcome, WriteRequest,
};

struct Demo {
    main: Entity<MainView>,
    /// Show the setup screen instead.
    first_run: bool,
}

impl Render for Demo {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.first_run {
            let first_run = FirstRun {
                path: "config.toml".into(),
                problem: None,
                on_retry: std::rc::Rc::new(|_, _| {}),
            };
            message_frame(first_run, cx)
        } else {
            window_frame(cx).child(self.main.clone())
        }
    }
}

fn timed(id: &str, title: &str, day: NaiveDate, start: (u32, u32), minutes: i64) -> Value {
    let from = day.and_hms_opt(start.0, start.1, 0).unwrap().and_utc();
    json!({
        "id": id, "summary": title,
        "start": {"dateTime": from.to_rfc3339(), "timeZone": "UTC"},
        "end": {"dateTime": (from + TimeDelta::minutes(minutes)).to_rfc3339(), "timeZone": "UTC"}
    })
}

fn timed_from(id: &str, title: &str, from: chrono::DateTime<Utc>, minutes: i64) -> Value {
    json!({
        "id": id, "summary": title,
        "start": {"dateTime": from.to_rfc3339(), "timeZone": "UTC"},
        "end": {"dateTime": (from + TimeDelta::minutes(minutes)).to_rfc3339(), "timeZone": "UTC"}
    })
}

/// Events with a video call, counted from the moment the demo opens.
fn seed_calls(db: &std::path::Path, underway: bool) {
    let mut store = Store::open(db).unwrap();
    let now = Utc::now();
    let mut sync = timed_from("sync", "Team sync", now + TimeDelta::minutes(4), 30);
    sync["description"] = json!(
        "Weekly sync.<br><br>Join Zoom Meeting<br><a href=\"https://us02web.zoom.us/j/81234567890?pwd=abc&amp;from=addon\">https://us02web.zoom.us/j/81234567890</a>"
    );
    let mut roadmap = timed_from(
        "roadmap",
        "Roadmap review",
        now + TimeDelta::minutes(75),
        45,
    );
    roadmap["hangoutLink"] = json!("https://meet.google.com/abc-defg-hij");
    roadmap["conferenceData"] = json!({"entryPoints": [
        {"entryPointType": "video", "uri": "https://meet.google.com/abc-defg-hij"}]});
    let mut customer = timed_from(
        "customer",
        "Customer call",
        now + TimeDelta::minutes(190),
        30,
    );
    customer["location"] =
        json!("https://teams.microsoft.com/l/meetup-join/19%3ameeting_demo%40thread.v2/0");
    let mut events = vec![sync, roadmap, customer];
    if underway {
        let mut debrief = timed_from(
            "debrief",
            "Interview debrief",
            now - TimeDelta::minutes(20),
            60,
        );
        debrief["hangoutLink"] = json!("https://meet.google.com/xyz-wxyz-abc");
        events.push(debrief);
    }
    let items: Vec<Item<EventFields>> = events
        .into_iter()
        .map(|v| Item::from_value(v).unwrap())
        .collect();
    store
        .apply_events_page("work", "work", &items, None)
        .unwrap();
}

fn all_day(id: &str, title: &str, day: NaiveDate, days: i64) -> Value {
    json!({
        "id": id, "summary": title,
        "start": {"date": day.to_string()},
        "end": {"date": (day + TimeDelta::days(days)).to_string()}
    })
}

fn seed(db: &std::path::Path, notify: bool) {
    let mut store = Store::open(db).unwrap();
    let today = Utc::now().date_naive();
    let monday = today - TimeDelta::days(i64::from(today.weekday().num_days_from_monday()));
    let day = |n: i64| monday + TimeDelta::days(n);
    let items = |values: Vec<Value>| -> Vec<Item<EventFields>> {
        values
            .into_iter()
            .map(|v| Item::from_value(v).unwrap())
            .collect()
    };
    let calendar = |v: Value| -> Item<CalendarListEntry> { Item::from_value(v).unwrap() };

    store.upsert_account("home", "you@example.com").unwrap();
    store.upsert_account("work", "you@work.example").unwrap();
    let settings: Vec<Item<Setting>> = vec![
        Item::from_value(json!({"id": "weekStart", "value": "1"})).unwrap(),
        Item::from_value(json!({"id": "format24HourTime", "value": "true"})).unwrap(),
    ];
    store.put_settings("home", &settings).unwrap();
    // Google's event colours, so the editor has swatches.
    let palette: Item<Colors> = Item::from_value(json!({"calendar": {}, "event": {
        "1": {"background": "#a4bdfc", "foreground": "#1d1d1d"},
        "2": {"background": "#7ae7bf", "foreground": "#1d1d1d"},
        "3": {"background": "#dbadff", "foreground": "#1d1d1d"},
        "4": {"background": "#ff887c", "foreground": "#1d1d1d"},
        "5": {"background": "#fbd75b", "foreground": "#1d1d1d"},
        "6": {"background": "#ffb878", "foreground": "#1d1d1d"},
        "7": {"background": "#46d6db", "foreground": "#1d1d1d"},
        "8": {"background": "#e1e1e1", "foreground": "#1d1d1d"},
        "9": {"background": "#5484ed", "foreground": "#1d1d1d"},
        "10": {"background": "#51b749", "foreground": "#1d1d1d"},
        "11": {"background": "#dc2127", "foreground": "#1d1d1d"}
    }}))
    .unwrap();
    store.put_colors("home", &palette).unwrap();
    store.put_colors("work", &palette).unwrap();
    store
        .apply_calendar_list_page(
            "home",
            &[
                calendar(
                    json!({"id": "personal", "summary": "Personal", "primary": true,
                    "accessRole": "owner", "selected": true, "backgroundColor": "#7986cb"}),
                ),
                calendar(
                    json!({"id": "family", "summary": "Family", "selected": true,
                    "accessRole": "writer", "backgroundColor": "#33b679"}),
                ),
                calendar(
                    json!({"id": "birthdays", "summary": "Birthdays", "selected": false,
                    "accessRole": "reader", "backgroundColor": "#f6bf26"}),
                ),
            ],
            None,
        )
        .unwrap();
    store
        .apply_calendar_list_page(
            "work",
            &[calendar(
                json!({"id": "work", "summary": "Work", "primary": true,
                "accessRole": "owner", "selected": true, "backgroundColor": "#e67c73"}),
            )],
            None,
        )
        .unwrap();

    let mut weekly = timed("standup", "Standup", day(-28), (9, 0), 15);
    weekly["recurrence"] = json!(["RRULE:FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR"]);
    let mut declined = timed("optional", "Optional sync", day(3), (15, 0), 60);
    declined["attendees"] = json!([{"email": "you@work.example", "self": true,
        "responseStatus": "declined"}]);
    // An event this account organizes, with a guest: changes offer to email.
    let mut one = timed("one", "1:1", day(1), (14, 0), 30);
    one["organizer"] = json!({"email": "you@work.example", "self": true});
    one["attendees"] = json!([
        {"email": "you@work.example", "self": true, "organizer": true, "responseStatus": "accepted"},
        {"email": "sam@work.example", "displayName": "Sam", "responseStatus": "needsAction"}
    ]);
    let mut abroad = timed("call", "Call with New York", day(2), (15, 0), 45);
    abroad["start"]["timeZone"] = json!("America/New_York");
    abroad["end"]["timeZone"] = json!("America/New_York");
    store
        .apply_events_page(
            "work",
            "work",
            &items(vec![
                weekly,
                declined,
                abroad,
                timed("planning", "Sprint planning", day(0), (10, 0), 90),
                timed("review", "Design review", day(0), (10, 30), 60),
                timed("pair", "Pairing", day(0), (11, 0), 120),
                one,
                timed("demo", "Demo", day(3), (16, 0), 45),
                timed("retro", "Retro", day(4), (15, 30), 60),
                timed("deploy", "Deploy window", day(1), (22, 0), 240),
                all_day("offsite", "Team offsite", day(2), 2),
                all_day("release", "Release freeze", day(-3), 6),
            ]),
            None,
        )
        .unwrap();
    if notify {
        let soon = Utc::now() + TimeDelta::minutes(3);
        let mut event = timed(
            "reminder",
            "Reminder demo",
            soon.date_naive(),
            (soon.hour(), soon.minute()),
            30,
        );
        event["location"] = json!("Room 3");
        event["reminders"] = json!({"useDefault": false, "overrides": [
            {"method": "popup", "minutes": 2}, {"method": "popup", "minutes": 1}]});
        store
            .apply_events_page("home", "personal", &items(vec![event]), None)
            .unwrap();
    }
    store
        .apply_events_page(
            "home",
            "personal",
            &items(vec![
                timed("gym", "Gym", day(0), (7, 0), 60),
                timed("lunch", "Lunch with Sam", day(1), (12, 30), 60),
                timed("dentist", "Dentist", day(2), (8, 30), 45),
                timed("dinner", "Dinner", day(4), (19, 0), 120),
                timed("run", "Long run", day(5), (9, 0), 90),
                timed("quick", "Call the bank", day(3), (9, 0), 10),
                all_day("trip", "Weekend trip", day(5), 2),
                all_day("rent", "Pay rent", day(0), 1),
            ]),
            None,
        )
        .unwrap();
    let busy = today.with_day(15).unwrap_or(today);
    let mut family: Vec<Value> = (0..7)
        .map(|n| timed(&format!("busy{n}"), "Errand", busy, (9 + n, 0), 30))
        .collect();
    family.push(timed("school", "School play", day(3), (18, 0), 90));
    family.push(all_day("visit", "Grandparents visit", day(8), 4));
    store
        .apply_events_page("home", "family", &items(family), None)
        .unwrap();
    store
        .apply_events_page(
            "home",
            "birthdays",
            &items(vec![all_day("bday", "Alex's birthday", day(2), 1)]),
            None,
        )
        .unwrap();
}

/// Half a year of made-up weeks before this one, so the insights have
/// something to average and a year to show: a few series, and meetings, focus
/// time and evenings that differ from week to week.
fn seed_history(db: &std::path::Path) {
    let mut store = Store::open(db).unwrap();
    let today = Utc::now().date_naive();
    let monday = today - TimeDelta::days(i64::from(today.weekday().num_days_from_monday()));
    let first = monday - TimeDelta::days(182);
    let guests = |mut event: Value, who: &[&str]| {
        let mut people = vec![json!({"email": "you@work.example", "self": true,
            "responseStatus": "accepted"})];
        people.extend(who.iter().map(|email| {
            json!({"email": email,
            "responseStatus": "accepted"})
        }));
        event["attendees"] = json!(people);
        event
    };
    // They end where this week begins: `seed` fills that one.
    let until = (monday - TimeDelta::days(1)).format("%Y%m%d");
    let series = |mut event: Value, rule: &str| {
        event["recurrence"] = json!([format!("{rule};UNTIL={until}T235959Z")]);
        event
    };
    // The same numbers every run.
    let mut seed = 7_u64;
    let mut next = move |bound: u64| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % bound
    };
    let (mut work, mut personal, mut family) = (Vec::new(), Vec::new(), Vec::new());
    work.push(series(
        guests(
            timed("h-sync", "Team sync", first, (10, 0), 30),
            &["sam@work.example", "kim@work.example"],
        ),
        "RRULE:FREQ=WEEKLY;BYDAY=MO,WE,FR",
    ));
    work.push(series(
        guests(
            timed(
                "h-one",
                "1:1 with Sam",
                first + TimeDelta::days(1),
                (14, 0),
                30,
            ),
            &["sam@work.example"],
        ),
        "RRULE:FREQ=WEEKLY;BYDAY=TU",
    ));
    work.push(series(
        guests(
            timed("h-plan", "Planning", first, (13, 0), 60),
            &["sam@work.example", "kim@work.example", "lee@work.example"],
        ),
        "RRULE:FREQ=WEEKLY;BYDAY=MO",
    ));
    let titles = [
        "Design review",
        "Customer call",
        "Interview",
        "Roadmap",
        "Retro",
        "Demo",
    ];
    let focus = ["Focus time", "Writing", "Code review"];
    let mut count = 0;
    let mut day = first;
    while day < monday {
        let weekday = day.weekday().num_days_from_monday();
        // Some weeks are heavy, some light.
        let week = (day - first).num_days() / 7;
        let load = [1, 3, 2, 4, 2, 1, 3, 2][(week as usize + next(2) as usize) % 8];
        if weekday < 5 {
            for _ in 0..next(load + 1) {
                count += 1;
                let hour = 10 + next(6) as u32;
                let minutes = [30, 45, 60, 90][next(4) as usize];
                let title = titles[next(titles.len() as u64) as usize];
                let who = ["sam@work.example", "kim@work.example"];
                work.push(guests(
                    timed(&format!("h{count}"), title, day, (hour, 0), minutes),
                    &who[..1 + next(2) as usize],
                ));
            }
            if next(3) > 0 {
                count += 1;
                let title = focus[next(focus.len() as u64) as usize];
                let hour = 9 + next(5) as u32;
                work.push(timed(
                    &format!("h{count}"),
                    title,
                    day,
                    (hour, 0),
                    60 + 30 * next(4) as i64,
                ));
            }
            if weekday == 4 && next(3) == 0 {
                count += 1;
                work.push(timed(
                    &format!("h{count}"),
                    "Deploy window",
                    day,
                    (16, 0),
                    90,
                ));
            }
        }
        if matches!(weekday, 0 | 2 | 4) && next(4) > 0 {
            count += 1;
            personal.push(timed(&format!("h{count}"), "Gym", day, (7, 0), 60));
        }
        if weekday >= 4 && next(2) == 0 {
            count += 1;
            personal.push(timed(&format!("h{count}"), "Dinner out", day, (19, 0), 150));
        }
        if weekday == 5 && next(3) > 0 {
            count += 1;
            personal.push(timed(&format!("h{count}"), "Long run", day, (9, 0), 90));
        }
        if weekday >= 5 && next(2) == 0 {
            count += 1;
            family.push(timed(&format!("h{count}"), "Family day", day, (11, 0), 240));
        }
        day += TimeDelta::days(1);
    }
    let items = |values: Vec<Value>| -> Vec<Item<EventFields>> {
        values
            .into_iter()
            .map(|v| Item::from_value(v).unwrap())
            .collect()
    };
    store
        .apply_events_page("work", "work", &items(work), None)
        .unwrap();
    store
        .apply_events_page("home", "personal", &items(personal), None)
        .unwrap();
    store
        .apply_events_page("home", "family", &items(family), None)
        .unwrap();
}

/// Two lists on one account and one on the other, with subtasks, dates
/// around today, an overdue task and completed ones.
fn seed_tasks(db: &std::path::Path) {
    let mut store = Store::open(db).unwrap();
    let today = Utc::now().date_naive();
    let due = |n: i64| format!("{}T00:00:00.000Z", today + TimeDelta::days(n));
    let lists = |values: Vec<Value>| -> Vec<Item<TaskListFields>> {
        values
            .into_iter()
            .map(|v| Item::from_value(v).unwrap())
            .collect()
    };
    store
        .apply_task_lists(
            "home",
            &lists(vec![
                json!({"id": "my-tasks", "title": "My Tasks"}),
                json!({"id": "groceries", "title": "Groceries"}),
            ]),
        )
        .unwrap();
    store
        .apply_task_lists(
            "work",
            &lists(vec![json!({"id": "work-tasks", "title": "Work"})]),
        )
        .unwrap();
    let position = |n: u32| format!("{:020}", n * 1000);
    let tasks = |values: Vec<Value>| -> Vec<Item<TaskFields>> {
        values
            .into_iter()
            .map(|v| Item::from_value(v).unwrap())
            .collect()
    };
    store
        .apply_tasks_page(
            "home",
            "my-tasks",
            &tasks(vec![
                json!({"id": "trip", "title": "Plan the weekend trip", "status": "needsAction",
                    "due": due(2), "position": position(1),
                    "notes": "Check train times first."}),
                json!({"id": "trip-hotel", "title": "Book the hotel ~30m", "status": "needsAction",
                    "parent": "trip", "due": due(1), "position": position(1)}),
                json!({"id": "trip-train", "title": "Buy train tickets (20m)", "status": "needsAction",
                    "parent": "trip", "position": position(2)}),
                json!({"id": "trip-pack", "title": "Pack", "status": "needsAction",
                    "parent": "trip", "position": position(3)}),
                json!({"id": "rent", "title": "Pay rent ~10m", "status": "needsAction",
                    "due": due(-3), "position": position(2)}),
                json!({"id": "passport", "title": "Renew passport", "status": "needsAction",
                    "position": position(3), "notes": "Photos at the chemist.\nForm is on the desk.\n~45m"}),
                json!({"id": "tax", "title": "File the tax return 3h", "status": "needsAction",
                    "due": due(12), "position": position(4)}),
                json!({"id": "dentist", "title": "Book the dentist", "status": "completed",
                    "completed": format!("{}T09:00:00.000Z", today - TimeDelta::days(2)),
                    "due": due(-2), "position": position(5)}),
                json!({"id": "gift", "title": "Order a birthday gift", "status": "completed",
                    "completed": format!("{}T18:30:00.000Z", today - TimeDelta::days(5)),
                    "position": position(6)}),
            ]),
            None,
        )
        .unwrap();
    store
        .apply_tasks_page(
            "home",
            "groceries",
            &tasks(vec![
                json!({"id": "milk", "title": "Milk and eggs ~15m", "status": "needsAction",
                    "due": due(0), "position": position(1)}),
                json!({"id": "bread", "title": "Sourdough", "status": "needsAction",
                    "position": position(2)}),
                json!({"id": "coffee", "title": "Coffee beans ~10m", "status": "needsAction",
                    "due": due(0), "position": position(3)}),
            ]),
            None,
        )
        .unwrap();
    store
        .apply_tasks_page(
            "work",
            "work-tasks",
            &tasks(vec![
                json!({"id": "report", "title": "Send the quarterly report", "status": "needsAction",
                    "due": due(1), "position": position(1)}),
                json!({"id": "report-numbers", "title": "Check the numbers ~1h", "status": "needsAction",
                    "parent": "report", "due": due(1), "position": position(1)}),
                json!({"id": "slides", "title": "Update the slides ~1h30", "status": "needsAction",
                    "due": due(4), "position": position(2)}),
                json!({"id": "expenses", "title": "Submit expenses ~20m", "status": "needsAction",
                    "position": position(3)}),
                json!({"id": "deck", "title": "Prepare the board deck ~2h", "status": "needsAction",
                    "due": due(0), "position": position(4)}),
                json!({"id": "priya", "title": "Reply to Priya (25m)", "status": "needsAction",
                    "due": due(0), "position": position(5)}),
                json!({"id": "review", "title": "Write the annual review ~6h", "status": "needsAction",
                    "due": due(0), "position": position(6)}),
            ]),
            None,
        )
        .unwrap();
}

/// Puts one of today's tasks on a time of day.
fn seed_task_time(db: &std::path::Path) {
    let at = Utc::now().date_naive().and_hms_opt(17, 30, 0);
    Store::open(db)
        .unwrap()
        .set_task_time("home", "groceries", "coffee", at)
        .unwrap();
}

/// Busy hours around now, in the zone the window shows, so a plan has
/// something to flow around whatever the day is.
fn seed_planner(db: &std::path::Path) {
    use chrono::TimeZone as _;
    let mut store = Store::open(db).unwrap();
    // The zone the demo's window is in.
    let tz = chrono_tz::UTC;
    let today = Utc::now().with_timezone(&tz).date_naive();
    let at = |day: i64, start: (u32, u32), minutes: i64| -> (String, String, String) {
        let from = tz
            .from_local_datetime(
                &(today + TimeDelta::days(day))
                    .and_hms_opt(start.0, start.1, 0)
                    .unwrap(),
            )
            .earliest()
            .unwrap();
        let to = from + TimeDelta::minutes(minutes);
        (from.to_rfc3339(), to.to_rfc3339(), tz.name().to_owned())
    };
    let event = |id: &str, title: &str, day: i64, start: (u32, u32), minutes: i64| -> Value {
        let (from, to, zone) = at(day, start, minutes);
        json!({"id": id, "summary": title,
            "start": {"dateTime": from, "timeZone": zone},
            "end": {"dateTime": to, "timeZone": zone}})
    };
    let items = |values: Vec<Value>| -> Vec<Item<EventFields>> {
        values
            .into_iter()
            .map(|v| Item::from_value(v).unwrap())
            .collect()
    };
    let mut focus = event("pl-focus", "Focus (marked free)", 0, (15, 0), 60);
    focus["transparency"] = json!("transparent");
    let mut away = all_day("pl-away", "Away", today + TimeDelta::days(9), 1);
    away["eventType"] = json!("outOfOffice");
    store
        .apply_events_page(
            "work",
            "work",
            &items(vec![
                event("pl-crit", "Design crit", 0, (10, 30), 60),
                event("pl-sync", "Team sync", 0, (13, 30), 30),
                focus,
                event("pl-review", "Quarterly review", 1, (10, 0), 120),
                event("pl-one", "1:1 with Maya", 1, (15, 30), 30),
                event("pl-prep", "Offsite prep", 2, (11, 0), 90),
                event("pl-workshop", "Workshop", 3, (13, 30), 150),
                event("pl-planning", "Planning", 4, (10, 0), 60),
                event("pl-demo", "Demo day", 7, (14, 0), 60),
                away,
            ]),
            None,
        )
        .unwrap();
    store
        .apply_events_page(
            "home",
            "personal",
            &items(vec![
                event("pl-lunch", "Lunch with Sam", 0, (12, 30), 60),
                event("pl-gym", "Gym", 2, (7, 30), 60),
                event("pl-doctor", "Doctor", 4, (15, 0), 45),
            ]),
            None,
        )
        .unwrap();
}

fn put_task(
    store: &mut Store,
    request: &TaskWriteRequest,
    raw: Value,
) -> Result<ChangeSet, String> {
    let item = Item::<TaskFields>::from_value(raw).map_err(|e| e.to_string())?;
    store
        .apply_task(&request.account_id, &request.list_id, &item)
        .map_err(|e| e.to_string())
}

/// What `tasks.move` does: the task goes under `parent` after `previous`,
/// and its new siblings get fresh positions.
fn place_task(
    store: &mut Store,
    request: &TaskWriteRequest,
    task_id: &str,
    parent: Option<&str>,
    previous: Option<&str>,
) -> Result<ChangeSet, String> {
    let mut siblings: Vec<_> = store
        .tasks_all()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|t| {
            t.account_id == request.account_id
                && t.list_id == request.list_id
                && t.parent.as_deref() == parent
                && t.task_id != task_id
        })
        .collect();
    siblings.sort_by_key(|t| (t.position.len(), t.position.clone()));
    let mut order: Vec<String> = siblings.into_iter().map(|t| t.task_id).collect();
    let at = previous
        .and_then(|p| order.iter().position(|id| id == p))
        .map_or(0, |ix| ix + 1);
    order.insert(at, task_id.to_owned());
    let mut changes = ChangeSet::default();
    for (ix, id) in order.iter().enumerate() {
        let mut raw = store
            .task_raw(&request.account_id, &request.list_id, id)
            .map_err(|e| e.to_string())?
            .ok_or("the task is not in the demo cache")?;
        raw["position"] = format!("{:020}", (ix + 1) * 1000).into();
        if id == task_id {
            match parent {
                Some(parent) => raw["parent"] = parent.into(),
                None => {
                    raw.as_object_mut().map(|o| o.remove("parent"));
                }
            }
        }
        changes.merge(put_task(store, request, raw)?);
    }
    Ok(changes)
}

/// What Google would do with one task write, done to the cache instead.
fn apply_task(
    store: &mut Store,
    request: &TaskWriteRequest,
    version: u32,
) -> Result<(ChangeSet, WriteOutcome), String> {
    let done = |id: &str| WriteOutcome {
        calendar_id: request.list_id.clone(),
        event_id: id.to_owned(),
    };
    let existing = |store: &Store, id: &str| {
        store
            .task_raw(&request.account_id, &request.list_id, id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "the task is not in the demo cache".to_owned())
    };
    match &request.op {
        TaskOp::Create {
            body,
            parent,
            previous,
        } => {
            let id = format!("demo-task-{version}");
            let mut raw = body.clone();
            raw["id"] = id.clone().into();
            raw["status"] = "needsAction".into();
            raw["position"] = format!("{:020}", 0).into();
            let mut changes = put_task(store, request, raw)?;
            changes.merge(place_task(
                store,
                request,
                &id,
                parent.as_deref(),
                previous.as_deref(),
            )?);
            Ok((changes, done(&id)))
        }
        TaskOp::Update { task_id, patch } => {
            let mut raw = existing(store, task_id)?;
            merge_patch(&mut raw, patch);
            if raw["status"] == "completed" && raw.get("completed").is_none() {
                raw["completed"] = Utc::now().to_rfc3339().into();
            }
            Ok((put_task(store, request, raw)?, done(task_id)))
        }
        TaskOp::Schedule { task_id, due, time } => {
            let mut raw = existing(store, task_id)?;
            merge_patch(&mut raw, &takt_sync::due_patch(*due));
            let mut changes = put_task(store, request, raw)?;
            let at = due.zip(*time).map(|(date, time)| date.and_time(time));
            changes.merge(
                store
                    .set_task_time(&request.account_id, &request.list_id, task_id, at)
                    .map_err(|e| e.to_string())?,
            );
            Ok((changes, done(task_id)))
        }
        TaskOp::Move {
            task_id,
            parent,
            previous,
        } => {
            let changes = place_task(
                store,
                request,
                task_id,
                parent.as_deref(),
                previous.as_deref(),
            )?;
            Ok((changes, done(task_id)))
        }
        TaskOp::Delete { task_id } => {
            let changes = store
                .mark_task_deleted(&request.account_id, &request.list_id, task_id)
                .map_err(|e| e.to_string())?;
            Ok((changes, done(task_id)))
        }
    }
}

/// What Google would do with one write, done to the cache instead.
/// The series and the original start an instance ID names.
fn instance_parts(instance_id: &str) -> Option<(&str, When)> {
    let (series, stamp) = instance_id.rsplit_once('_')?;
    let start = match NaiveDateTime::parse_from_str(stamp, "%Y%m%dT%H%M%SZ") {
        Ok(at) => When::At(at.and_utc()),
        Err(_) => When::Date(NaiveDate::parse_from_str(stamp, "%Y%m%d").ok()?),
    };
    Some((series, start))
}

/// The row Google makes for an occurrence when it is first changed.
fn new_exception(
    store: &Store,
    account: &str,
    calendar: &str,
    instance_id: &str,
) -> Result<Value, String> {
    const UNKNOWN: &str = "the demo does not know this event";
    let (series_id, start) = instance_parts(instance_id).ok_or(UNKNOWN)?;
    let series = store
        .event_raw(account, calendar, series_id)
        .map_err(|e| e.to_string())?
        .ok_or(UNKNOWN)?;
    let length = match (when_of(&series["start"]), when_of(&series["end"])) {
        (Some(from), Some(to)) => to.as_utc() - from.as_utc(),
        _ => TimeDelta::hours(1),
    };
    let end = match start {
        When::At(at) => When::At(at + length),
        When::Date(day) => When::Date(day + length),
    };
    let mut raw = occurrence_raw(&series, instance_id, start, end);
    raw["recurringEventId"] = series_id.into();
    if let Some(fields) = raw.as_object_mut() {
        fields.remove("recurrence");
    }
    Ok(raw)
}

fn apply(
    store: &mut Store,
    request: &WriteRequest,
    version: u32,
) -> Result<(ChangeSet, WriteOutcome), String> {
    let (account, calendar) = (request.account_id.as_str(), request.calendar_id.as_str());
    let put = |store: &mut Store, calendar: &str, mut raw: Value| -> Result<ChangeSet, String> {
        raw["etag"] = format!("\"demo-{version}\"").into();
        let item = Item::from_value(raw).map_err(|e| e.to_string())?;
        store
            .apply_event(account, calendar, &item)
            .map_err(|e| e.to_string())
    };
    let done = |calendar: &str, event_id: &str| WriteOutcome {
        calendar_id: calendar.to_owned(),
        event_id: event_id.to_owned(),
    };
    match &request.op {
        WriteOp::Create { body } => {
            let mut raw = body.clone();
            let id = takt_google::new_event_id();
            raw["id"] = id.clone().into();
            if raw["conferenceData"]["createRequest"].is_object() {
                raw["hangoutLink"] = "https://meet.google.com/demo-link".into();
            }
            Ok((put(store, calendar, raw)?, done(calendar, &id)))
        }
        WriteOp::Update {
            event_id,
            patch,
            move_to,
            ..
        } => {
            let mut raw = match store
                .event_raw(account, calendar, event_id)
                .map_err(|e| e.to_string())?
            {
                Some(raw) => raw,
                None => new_exception(store, account, calendar, event_id)?,
            };
            merge_patch(&mut raw, patch);
            if raw["conferenceData"]["createRequest"].is_object() {
                raw["hangoutLink"] = "https://meet.google.com/demo-link".into();
            }
            let mut changes = put(store, calendar, raw.clone())?;
            let Some(destination) = move_to else {
                return Ok((changes, done(calendar, event_id)));
            };
            let gone = store
                .mark_event_deleted(account, calendar, event_id, None)
                .map_err(|e| e.to_string())?;
            changes.merge(gone);
            changes.merge(put(store, destination, raw)?);
            Ok((changes, done(destination, event_id)))
        }
        WriteOp::Delete { event_id, instance } => {
            let instance = instance
                .as_ref()
                .map(|i| (i.series_id.as_str(), i.original_start));
            let changes = store
                .mark_event_deleted(account, calendar, event_id, instance)
                .map_err(|e| e.to_string())?;
            Ok((changes, done(calendar, event_id)))
        }
        WriteOp::Split {
            series_id,
            shorten,
            body,
            recreate,
            ..
        } => {
            let mut old = store
                .event_raw(account, calendar, series_id)
                .map_err(|e| e.to_string())?
                .ok_or("the demo does not know this series")?;
            merge_patch(&mut old, shorten);
            let new_id = body["id"]
                .as_str()
                .ok_or("the new series has no id")?
                .to_owned();
            let mut changes = put(store, calendar, body.clone())?;
            changes.merge(put(store, calendar, old)?);
            // The occurrences a title-only split keeps, made again on the
            // new series as Google Calendar's web does.
            for step in recreate {
                match step {
                    Recreate::Patch { id, patch } => {
                        let mut raw = new_exception(store, account, calendar, id)?;
                        merge_patch(&mut raw, patch);
                        changes.merge(put(store, calendar, raw)?);
                    }
                    Recreate::Delete { id } => {
                        let instance = instance_parts(id);
                        changes.merge(
                            store
                                .mark_event_deleted(account, calendar, id, instance)
                                .map_err(|e| e.to_string())?,
                        );
                    }
                }
            }
            Ok((changes, done(calendar, &new_id)))
        }
    }
}

/// Stands in for the sync thread: answers each change from the window.
fn answer_commands(
    db: std::path::PathBuf,
    commands: async_channel::Receiver<Command>,
    events: async_channel::Sender<SyncEvent>,
) {
    std::thread::spawn(move || {
        let mut store = Store::open(&db).expect("the demo cache opens");
        let mut version = 0;
        let changed = |account_id: &str, changes: ChangeSet| {
            let _ = events.send_blocking(SyncEvent::Changed {
                account_id: account_id.to_owned(),
                changes,
            });
        };
        for account in store.accounts().unwrap_or_default() {
            let _ = events.send_blocking(SyncEvent::Status {
                account_id: account.account_id,
                state: SyncState::Synced(Utc::now()),
            });
        }
        while let Ok(command) = commands.recv_blocking() {
            match command {
                Command::SetCalendarVisible {
                    account_id,
                    calendar_id,
                    visible,
                } => {
                    if let Ok(changes) =
                        store.set_calendar_visible(&account_id, &calendar_id, Some(visible))
                    {
                        changed(&account_id, changes);
                    }
                }
                Command::Write(request) => {
                    version += 1;
                    let result = match apply(&mut store, &request, version) {
                        Ok((changes, outcome)) => {
                            changed(&request.account_id, changes);
                            Ok(outcome)
                        }
                        Err(message) => Err(WriteError::Rejected(message)),
                    };
                    let _ = events.send_blocking(SyncEvent::WriteDone {
                        id: request.id,
                        result,
                    });
                }
                Command::WriteTask(request) => {
                    version += 1;
                    let result = match apply_task(&mut store, &request, version) {
                        Ok((changes, outcome)) => {
                            changed(&request.account_id, changes);
                            Ok(outcome)
                        }
                        Err(message) => Err(WriteError::Rejected(message)),
                    };
                    let _ = events.send_blocking(SyncEvent::WriteDone {
                        id: request.id,
                        result,
                    });
                }
                _ => {}
            }
        }
    });
}

fn main() {
    let view = std::env::args()
        .nth(1)
        .and_then(|name| ViewKind::parse(&name))
        .unwrap_or_default();
    let has = |name: &str| std::env::args().any(|arg| arg == name);
    let open_editor = has("new");
    let open_tasks = has("tasks");
    let open_insights = has("insights");
    let notify = has("notify");
    let idle = has("idle");
    let first_run = has("first-run");
    let mode = match (has("light"), has("dark")) {
        (true, _) => Some(Mode::Light),
        (_, true) => Some(Mode::Dark),
        _ => None,
    };
    let dir = tempfile::tempdir().expect("a temporary directory");
    let db = dir.path().join("takt.sqlite3");
    seed(&db, notify);
    seed_history(&db);
    seed_calls(&db, has("underway"));
    seed_tasks(&db);
    seed_task_time(&db);
    // `away` pretends takt was closed for 20 minutes with the timer running.
    let closed_for = has("away").then(|| TimeDelta::minutes(20));
    takt::time_demo::seed(&db, Utc::now(), closed_for);
    seed_planner(&db);
    let data_dir = dir.path().to_path_buf();
    takt::ui::icons::application().run(move |cx| {
        gpui_kit::init(cx);
        if notify {
            takt::shell::init(cx, &data_dir);
        }
        // The look can be changed as in takt; it goes with the demo's folder.
        takt::ui::look::init(Some(data_dir.join("appearance.toml")), cx);
        if let Some(mode) = mode {
            takt::ui::look::update(cx, |look| look.mode = mode);
        }
        takt::keys::bind(cx);
        if idle {
            cx.set_global(TimeSettings {
                idle_minutes: 1,
                ..TimeSettings::default()
            });
        }
        let options = WindowOptions {
            titlebar: Some(TitleBar::title_bar_options()),
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(80.), px(60.)),
                size: size(px(1280.), px(820.)),
            })),
            ..Default::default()
        };
        let (commands, command_rx) = async_channel::unbounded();
        let (event_tx, events) = async_channel::unbounded();
        let db = db.clone();
        let db_for_reminders = db.clone();
        answer_commands(db.clone(), command_rx, event_tx);
        let (handle, _) = takt::ui::look::open_window(options, cx, move |window, cx| {
            let settings = ViewSettings {
                default_view: view,
                time_zone: Some(chrono_tz::UTC),
                secondary_time_zone: Some(chrono_tz::America::New_York),
                ..ViewSettings::default()
            };
            let main = cx.new(|cx| MainView::new(db, settings, commands, events, window, cx));
            if open_tasks {
                main.update(cx, |view, cx| view.toggle_tasks(window, cx));
            }
            if open_insights {
                main.update(cx, |view, cx| view.toggle_insights(window, cx));
            }
            if open_editor {
                // Once the first read has landed, so there are calendars to offer.
                let main = main.clone();
                window
                    .spawn(cx, async move |cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(500))
                            .await;
                        let _ = cx.update(|window, cx| {
                            main.update(cx, |view, cx| view.new_event(None, window, cx))
                        });
                    })
                    .detach();
            }
            cx.new(|_| Demo { main, first_run })
        })
        .expect("cannot open the demo window");
        if notify {
            takt::shell::install(
                cx,
                takt::shell::ShellOptions {
                    settings: ReminderSettings::default(),
                    db_file: db_for_reminders.clone(),
                    ledger_file: data_dir.join("reminders.json"),
                    window: handle,
                    tz: chrono_tz::UTC,
                    show_requests: None,
                    test_notification: true,
                },
            );
        }
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
    drop(dir);
}
