//! Tracked time driven through a headless window: the timer and its keys,
//! the lane and the compare view, the timesheet, events made from entries,
//! and the question about time away.

use chrono::{DateTime, NaiveDate, NaiveTime, TimeDelta, Utc};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Entity, SharedString, TestAppContext};
use serde_json::{Value, json};
use takt_sync::{WriteError, WriteOp};
use takt_time::{Entry, NewEntry, Origin, TimeStore};

use crate::clock;
use crate::ui::editing_tests::{Rig, lunch};
use crate::ui::timing::TIME_WRITE_BASE;
use crate::ui::tracker::Tracker;
use crate::view::ViewKind;

fn tracker(rig: &Rig, cx: &mut TestAppContext) -> Entity<Tracker> {
    cx.read(|cx| rig.view.read(cx).tracker().clone())
}

fn running(rig: &Rig, cx: &mut TestAppContext) -> Option<Entry> {
    let tracker = tracker(rig, cx);
    cx.read(|cx| tracker.read(cx).running.clone())
}

fn exists(rig: &Rig, id: &str, cx: &mut TestAppContext) -> bool {
    let id = SharedString::from(id.to_owned());
    let mut found = false;
    rig.act(cx, |window, _| found = window.try_find(id).is_some());
    found
}

/// Today at `hour`:`minute`, in UTC, which is the zone these windows show.
fn at(day: NaiveDate, hour: u32, minute: u32) -> DateTime<Utc> {
    day.and_time(NaiveTime::from_hms_opt(hour, minute, 0).unwrap())
        .and_utc()
}

/// An entry that is over, in the cache's calendar unless another is given.
fn finished(
    rig: &Rig,
    title: &str,
    start: DateTime<Utc>,
    minutes: i64,
    cx: &mut TestAppContext,
) -> Entry {
    let new = NewEntry {
        account_id: Some("acc".into()),
        calendar_id: Some("cal".into()),
        ..NewEntry::titled(title)
    };
    finished_new(rig, new, start, minutes, cx)
}

fn finished_new(
    rig: &Rig,
    new: NewEntry,
    start: DateTime<Utc>,
    minutes: i64,
    cx: &mut TestAppContext,
) -> Entry {
    let tracker = tracker(rig, cx);
    let end = start + TimeDelta::minutes(minutes);
    let entry = tracker.update(cx, |tracker, cx| {
        tracker.insert_finished(new, start, end, cx).unwrap()
    });
    cx.run_until_parked();
    rig.frame(cx);
    entry
}

/// How far apart two instants are, in whole seconds: the store keeps no
/// fractions of one.
fn seconds_apart(a: DateTime<Utc>, b: DateTime<Utc>) -> i64 {
    (a - b).num_seconds().abs()
}

fn entries(rig: &Rig, cx: &mut TestAppContext) -> Vec<Entry> {
    let tracker = tracker(rig, cx);
    let (from, to) = (
        clock::now() - TimeDelta::days(30),
        clock::now() + TimeDelta::days(30),
    );
    cx.read(|cx| tracker.read(cx).query(from, to))
}

fn get(rig: &Rig, id: i64, cx: &mut TestAppContext) -> Option<Entry> {
    let tracker = tracker(rig, cx);
    cx.read(|cx| tracker.read(cx).get(id))
}

/// A timer that has been running for `minutes`.
fn start_earlier(rig: &Rig, title: &str, minutes: i64, cx: &mut TestAppContext) -> Entry {
    let tracker = tracker(rig, cx);
    let new = NewEntry {
        account_id: Some("acc".into()),
        calendar_id: Some("cal".into()),
        ..NewEntry::titled(title)
    };
    let started = clock::now() - TimeDelta::minutes(minutes);
    let entry = tracker.update(cx, |tracker, cx| {
        tracker.start_at(new, started, cx).unwrap()
    });
    cx.run_until_parked();
    rig.frame(cx);
    entry
}

fn with_view(
    rig: &Rig,
    cx: &mut TestAppContext,
    f: impl FnOnce(
        &mut crate::ui::main_view::MainView,
        &mut gpui_kit::Window,
        &mut gpui_kit::Context<crate::ui::main_view::MainView>,
    ),
) {
    let view = rig.view.clone();
    rig.act(cx, |window, cx| {
        view.update(cx, |view, cx| f(view, window, cx))
    });
}

// ---- The timer ----

#[gpui_kit::test]
fn s_asks_what_you_work_on_and_a_typed_title_starts_the_timer(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    assert!(!exists(&rig, "timer-pill", cx), "no timer, no pill");
    rig.press("s", cx);
    assert!(exists(&rig, "start-box", cx));
    rig.input("Write the report", cx);
    rig.press("enter", cx);
    assert!(!exists(&rig, "start-box", cx));
    let entry = running(&rig, cx).expect("the timer runs");
    assert_eq!(entry.title, "Write the report");
    assert_eq!(
        entry.calendar(),
        Some(("acc", "cal")),
        "the primary calendar"
    );
    assert!(exists(&rig, "timer-pill", cx));
    // The keys of the calendar work again.
    rig.press("m", cx);
    assert_eq!(rig.shown_view(cx), ViewKind::Month);
}

#[gpui_kit::test]
fn s_stops_the_timer_that_runs(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    let entry = start_earlier(&rig, "Draft", 30, cx);
    assert!(exists(&rig, "timer-pill", cx));
    rig.press("s", cx);
    assert!(running(&rig, cx).is_none());
    assert!(!exists(&rig, "timer-pill", cx));
    let stopped = get(&rig, entry.id, cx).expect("kept");
    assert!(stopped.end.is_some());
    assert!(
        (stopped.length(clock::now()) - TimeDelta::minutes(30))
            .num_seconds()
            .abs()
            < 5
    );
}

#[gpui_kit::test]
fn the_pills_button_stops_the_timer(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    start_earlier(&rig, "Draft", 5, cx);
    rig.click("timer-stop", cx);
    assert!(running(&rig, cx).is_none());
}

#[gpui_kit::test]
fn the_pill_ticks_only_while_a_timer_runs(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    let pill = cx.read(|cx| rig.view.read(cx).time_pill().clone());
    assert!(!cx.read(|cx| pill.read(cx).is_ticking()));
    start_earlier(&rig, "Draft", 5, cx);
    assert!(cx.read(|cx| pill.read(cx).is_ticking()));
    rig.press("s", cx);
    assert!(!cx.read(|cx| pill.read(cx).is_ticking()));
}

#[gpui_kit::test]
fn s_tracks_the_event_selected(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[lunch(clock::now().date_naive())], cx);
    rig.click(rig.block("lunch"), cx);
    rig.press("s", cx);
    let entry = running(&rig, cx).expect("it runs");
    assert_eq!(entry.title, "Lunch");
    assert_eq!(entry.calendar(), Some(("acc", "cal")));
    assert!(matches!(entry.from, Origin::Event { ref event_id, .. } if event_id == "lunch"));
}

#[gpui_kit::test]
fn the_details_have_a_button_that_tracks_the_event(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[lunch(clock::now().date_naive())], cx);
    rig.click(rig.block("lunch"), cx);
    rig.click("detail-timer", cx);
    assert_eq!(running(&rig, cx).map(|e| e.title).as_deref(), Some("Lunch"));
}

#[gpui_kit::test]
fn starting_another_entry_stops_the_first(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    let first = start_earlier(&rig, "Draft", 20, cx);
    rig.press("s", cx);
    // Stopped by the key; start again with a new title.
    rig.press("s", cx);
    rig.input("Review", cx);
    rig.press("enter", cx);
    let second = running(&rig, cx).unwrap();
    assert_eq!(second.title, "Review");
    assert_ne!(second.id, first.id);
    assert_eq!(
        entries(&rig, cx).iter().filter(|e| e.is_running()).count(),
        1
    );
}

#[gpui_kit::test]
fn escape_closes_the_start_box_and_gives_the_keyboard_back(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.press("s", cx);
    assert!(exists(&rig, "start-box", cx));
    rig.press("escape", cx);
    assert!(!exists(&rig, "start-box", cx));
    assert!(running(&rig, cx).is_none());
    rig.press("m", cx);
    assert_eq!(rig.shown_view(cx), ViewKind::Month);
}

#[gpui_kit::test]
fn the_event_on_now_is_offered_first(cx: &mut TestAppContext) {
    let start = clock::now() - TimeDelta::minutes(10);
    let event = json!({
        "id": "crit", "etag": "\"1\"", "summary": "Design crit",
        "start": {"dateTime": start.to_rfc3339()},
        "end": {"dateTime": (start + TimeDelta::minutes(60)).to_rfc3339()}
    });
    let rig = Rig::open(ViewKind::Week, &[event], cx);
    rig.press("s", cx);
    rig.press("enter", cx);
    let entry = running(&rig, cx).expect("it runs");
    assert_eq!(entry.title, "Design crit");
    assert!(matches!(entry.from, Origin::Event { ref event_id, .. } if event_id == "crit"));
}

#[gpui_kit::test]
fn a_recent_title_is_picked_by_its_number(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    finished(&rig, "Alpha", clock::now() - TimeDelta::hours(5), 30, cx);
    finished(&rig, "Beta", clock::now() - TimeDelta::hours(3), 30, cx);
    rig.press("s", cx);
    // The latest is first; nothing is typed, so a digit is a pick.
    rig.press("2", cx);
    assert_eq!(running(&rig, cx).map(|e| e.title).as_deref(), Some("Alpha"));
    assert!(!exists(&rig, "start-box", cx));

    // Once something is typed a digit is text.
    rig.press("s", cx);
    rig.press("s", cx);
    rig.input("Phase ", cx);
    rig.press("2", cx);
    rig.press("enter", cx);
    assert_eq!(
        running(&rig, cx).map(|e| e.title).as_deref(),
        Some("Phase 2")
    );
}

#[gpui_kit::test]
fn a_running_timer_is_still_there_after_a_restart(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    let entry = start_earlier(&rig, "Long task", 90, cx);
    let path = rig.db.with_file_name(takt_time::FILE_NAME);
    let reopened = crate::ui::tracker::Tracker::new(&path, Default::default(), chrono_tz::UTC);
    assert_eq!(reopened.running.map(|e| e.id), Some(entry.id));
}

#[gpui_kit::test]
fn the_palette_starts_the_timer(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.press("ctrl-k", cx);
    rig.input("start timer", cx);
    rig.press("enter", cx);
    assert!(exists(&rig, "start-box", cx));
}

#[gpui_kit::test]
fn typing_in_a_task_does_not_start_the_timer_or_the_other_keys(cx: &mut TestAppContext) {
    let rig = Rig::open_with(
        ViewKind::Week,
        &[],
        |db| {
            let mut store = takt_store::Store::open(db).unwrap();
            let lists: Vec<takt_google::model::Item<takt_google::model::TaskListFields>> = vec![
                takt_google::model::Item::from_value(json!({"id": "L1", "title": "Home"})).unwrap(),
            ];
            store.apply_task_lists("acc", &lists).unwrap();
            let tasks: Vec<takt_google::model::Item<takt_google::model::TaskFields>> = vec![
                takt_google::model::Item::from_value(json!({
                    "id": "plan", "title": "Plan trip", "status": "needsAction",
                    "position": "00000000000000000001"
                }))
                .unwrap(),
            ];
            store.apply_tasks_page("acc", "L1", &tasks, None).unwrap();
        },
        cx,
    );
    rig.press("g", cx);
    rig.click("task-row-L1-plan", cx);
    // `s` in the list tracks the task selected.
    rig.press("s", cx);
    let entry = running(&rig, cx).expect("the task is tracked");
    assert_eq!(entry.title, "Plan trip");
    assert!(matches!(entry.from, Origin::Task { ref task_id, .. } if task_id == "plan"));
    rig.press("s", cx);
    assert!(running(&rig, cx).is_none());

    // Typing "s" and "y" in its edit form is only typing.
    rig.click("task-row-L1-plan", cx);
    rig.click("task-edit-L1-plan", cx);
    let panel = cx.read(|cx| rig.view.read(cx).tasks_panel().clone());
    rig.act(cx, |window, cx| {
        panel.update(cx, |panel, cx| {
            if let Some(form) = &panel.edit {
                form.title.update(cx, |input, cx| input.focus(window, cx));
            }
        });
    });
    rig.input("sssYyyTt ae jk", cx);
    let typed = cx.read(|cx| {
        let panel = rig.view.read(cx).tasks_panel().read(cx);
        panel
            .edit
            .as_ref()
            .map(|form| form.title.read(cx).value().to_string())
    });
    assert_eq!(
        typed.as_deref(),
        Some("sssYyyTt ae jkPlan trip"),
        "it was typed, all of it"
    );
    assert!(running(&rig, cx).is_none(), "no timer was started");
    assert!(!cx.read(|cx| rig.view.read(cx).compare_shown()));
    assert!(!cx.read(|cx| rig.view.read(cx).timesheet_open()));
}

// ---- On the calendar ----

#[gpui_kit::test]
fn tracked_time_is_a_lane_at_the_edge_of_the_day_and_a_click_opens_its_card(
    cx: &mut TestAppContext,
) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    let entry = finished(&rig, "Write", at(rig.today, 12, 0), 60, cx);
    let lane = format!("lane-{}-{}", entry.id, rig.today);
    assert!(exists(&rig, &lane, cx));
    assert!(!exists(
        &rig,
        &format!("tracked-{}-{}", entry.id, rig.today),
        cx
    ));
    rig.click(lane, cx);
    assert!(exists(&rig, "entry-card", cx));
    // Escape closes it without changing anything.
    rig.press("escape", cx);
    assert!(!exists(&rig, "entry-card", cx));
    assert_eq!(get(&rig, entry.id, cx).unwrap().title, "Write");
}

#[gpui_kit::test]
fn the_card_changes_the_title_and_the_times(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    let entry = finished(&rig, "Write", at(rig.today, 12, 0), 60, cx);
    rig.click(format!("lane-{}-{}", entry.id, rig.today), cx);
    let card = cx.read(|cx| rig.view.read(cx).entry_card().expect("the card is open"));
    rig.act(cx, |window, cx| {
        card.update(cx, |card, cx| {
            card.form
                .title
                .update(cx, |input, cx| input.set_value("Write more", window, cx));
        });
    });
    rig.click("entry-save", cx);
    assert!(!exists(&rig, "entry-card", cx));
    let saved = get(&rig, entry.id, cx).unwrap();
    assert_eq!(saved.title, "Write more");
    assert_eq!(
        (saved.start, saved.end),
        (entry.start, entry.end),
        "times untouched"
    );
}

#[gpui_kit::test]
fn the_pill_opens_a_card_that_discards_the_timer_on_a_second_click(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    let entry = start_earlier(&rig, "Draft", 15, cx);
    rig.click("timer-open", cx);
    assert!(exists(&rig, "entry-card", cx));
    rig.click("entry-delete", cx);
    assert!(get(&rig, entry.id, cx).is_some(), "asks first");
    rig.click("entry-delete", cx);
    assert!(get(&rig, entry.id, cx).is_none());
    assert!(running(&rig, cx).is_none());
}

#[gpui_kit::test]
fn y_puts_the_plan_beside_the_tracked_time(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[lunch(clock::now().date_naive())], cx);
    let entry = finished(&rig, "Write", at(rig.today, 12, 0), 60, cx);
    rig.press("y", cx);
    assert!(cx.read(|cx| rig.view.read(cx).compare_shown()));
    assert!(exists(&rig, &format!("tracked-area-{}", rig.today), cx));
    assert!(exists(
        &rig,
        &format!("tracked-{}-{}", entry.id, rig.today),
        cx
    ));
    assert!(!exists(
        &rig,
        &format!("lane-{}-{}", entry.id, rig.today),
        cx
    ));
    assert!(
        exists(&rig, &rig.block("lunch"), cx),
        "the plan is still there"
    );
    rig.press("y", cx);
    assert!(exists(
        &rig,
        &format!("lane-{}-{}", entry.id, rig.today),
        cx
    ));
}

#[gpui_kit::test]
fn compare_needs_hours_so_the_month_becomes_a_week(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Month, &[], cx);
    rig.press("y", cx);
    assert_eq!(rig.shown_view(cx), ViewKind::Week);
}

#[gpui_kit::test]
fn a_block_is_dragged_to_another_time_and_resized(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    let entry = finished(&rig, "Write", at(rig.today, 12, 0), 60, cx);
    rig.press("y", cx);
    let block = format!("tracked-{}-{}", entry.id, rig.today);
    rig.drag(block, rig.slot(16), cx);
    let moved = get(&rig, entry.id, cx).unwrap();
    assert_eq!(moved.start, at(rig.today, 16, 0));
    assert_eq!(moved.end, Some(at(rig.today, 17, 0)), "its length stays");

    let handle = format!("tracked-resize-{}-{}", entry.id, rig.today);
    rig.drag(handle, rig.slot(19), cx);
    let longer = get(&rig, entry.id, cx).unwrap();
    assert_eq!(longer.start, at(rig.today, 16, 0));
    assert!(
        longer.end.unwrap() > at(rig.today, 18, 0),
        "{:?}",
        longer.end
    );
}

#[gpui_kit::test]
fn a_block_is_drawn_on_the_empty_side_and_named(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.press("y", cx);
    rig.drag(format!("tracked-area-{}", rig.today), rig.slot(15), cx);
    let all = entries(&rig, cx);
    assert_eq!(all.len(), 1, "{all:?}");
    assert_eq!(all[0].start, at(rig.today, 12, 0));
    assert!(all[0].end.unwrap() > at(rig.today, 15, 0));
    assert_eq!(all[0].calendar(), Some(("acc", "cal")));
    // Its card is open with the caret in the title.
    assert!(exists(&rig, "entry-card", cx));
    rig.input("Planning", cx);
    rig.press("enter", cx);
    assert!(!exists(&rig, "entry-card", cx));
    assert_eq!(entries(&rig, cx)[0].title, "Planning");
}

#[gpui_kit::test]
fn delete_asks_twice_before_a_block_goes(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    let entry = finished(&rig, "Write", at(rig.today, 12, 0), 60, cx);
    rig.press("y", cx);
    rig.click(format!("tracked-{}-{}", entry.id, rig.today), cx);
    rig.press("delete", cx);
    assert!(get(&rig, entry.id, cx).is_some());
    rig.press("delete", cx);
    assert!(get(&rig, entry.id, cx).is_none());
}

#[gpui_kit::test]
fn delete_still_deletes_an_event_when_no_block_is_selected(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[lunch(clock::now().date_naive())], cx);
    finished(&rig, "Write", at(rig.today, 9, 0), 60, cx);
    rig.press("y", cx);
    rig.click(rig.block("lunch"), cx);
    rig.press("delete", cx);
    // The editing keys act on events: it asks what to delete or sends it.
    assert!(entries(&rig, cx).len() == 1, "the tracked block stayed");
}

// ---- Events from tracked time ----

fn created_body(request: &takt_sync::WriteRequest) -> &Value {
    match &request.op {
        WriteOp::Create { body } => body,
        other => panic!("expected a create, got {other:?}"),
    }
}

#[gpui_kit::test]
fn adding_to_the_calendar_sends_a_rounded_marked_event_and_remembers_it(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    let entry = finished(&rig, "Write report", at(rig.today, 9, 2), 56, cx);
    with_view(&rig, cx, |view, window, cx| {
        view.add_entry_to_calendar(entry.id, window, cx)
    });
    let request = rig.write();
    assert!(request.id >= TIME_WRITE_BASE);
    assert_eq!(
        (request.account_id.as_str(), request.calendar_id.as_str()),
        ("acc", "cal")
    );
    assert!(!request.notify_guests);
    let body = created_body(&request);
    assert_eq!(body["summary"], "Write report");
    assert_eq!(
        body["start"]["dateTime"],
        format!("{}T09:00:00Z", rig.today)
    );
    assert_eq!(body["end"]["dateTime"], format!("{}T10:00:00Z", rig.today));
    assert_eq!(body["extendedProperties"]["private"]["takt"], "tracked");

    // While it is on its way it is not sent again.
    with_view(&rig, cx, |view, window, cx| {
        view.add_entry_to_calendar(entry.id, window, cx)
    });
    rig.no_write();

    let mut made = lunch(rig.today);
    made["id"] = "made1".into();
    made["summary"] = "Write report".into();
    rig.accept(request.id, made, cx);
    let added = get(&rig, entry.id, cx).unwrap().added.expect("remembered");
    assert_eq!(
        (added.calendar_id.as_str(), added.event_id.as_str()),
        ("cal", "made1")
    );

    // Once there it is never added twice.
    with_view(&rig, cx, |view, window, cx| {
        view.add_entry_to_calendar(entry.id, window, cx)
    });
    rig.no_write();
}

#[gpui_kit::test]
fn a_failed_write_says_why_and_leaves_the_entry_as_it_was(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    let entry = finished(&rig, "Write report", at(rig.today, 9, 0), 60, cx);
    with_view(&rig, cx, |view, window, cx| {
        view.add_entry_to_calendar(entry.id, window, cx)
    });
    let request = rig.write();
    rig.answer(
        request.id,
        None,
        Err(WriteError::Rejected("Quota exceeded".into())),
        cx,
    );
    let notice = rig.notice(cx).expect("it says why");
    assert!(notice.contains("Quota exceeded"), "{notice}");
    assert!(get(&rig, entry.id, cx).unwrap().added.is_none());
    // And it can be tried again.
    with_view(&rig, cx, |view, window, cx| {
        view.add_entry_to_calendar(entry.id, window, cx)
    });
    rig.write();
}

#[gpui_kit::test]
fn an_entry_goes_to_a_calendar_that_can_be_written_to(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    // "feed" is read-only; the event goes to the primary calendar instead.
    let new = NewEntry {
        account_id: Some("acc".into()),
        calendar_id: Some("feed".into()),
        ..NewEntry::titled("Read the feed")
    };
    let entry = finished_new(&rig, new, at(rig.today, 9, 0), 30, cx);
    with_view(&rig, cx, |view, window, cx| {
        view.add_entry_to_calendar(entry.id, window, cx)
    });
    assert_eq!(rig.write().calendar_id, "cal");
}

#[gpui_kit::test]
fn a_timer_that_runs_is_not_added(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    let entry = start_earlier(&rig, "Draft", 10, cx);
    with_view(&rig, cx, |view, window, cx| {
        view.add_entry_to_calendar(entry.id, window, cx)
    });
    rig.no_write();
    assert!(rig.notice(cx).unwrap().contains("Stop the timer"));
}

#[gpui_kit::test]
fn an_entry_from_an_event_can_set_the_events_end(cx: &mut TestAppContext) {
    let today = clock::now().date_naive();
    let rig = Rig::open(ViewKind::Week, &[lunch(today)], cx);
    let new = NewEntry {
        account_id: Some("acc".into()),
        calendar_id: Some("cal".into()),
        from: Origin::Event {
            account_id: "acc".into(),
            calendar_id: "cal".into(),
            event_id: "lunch".into(),
            instance_id: "lunch".into(),
        },
        ..NewEntry::titled("Lunch")
    };
    // The event is 12:00 to 13:00; the timer was stopped at 13:25.
    let entry = finished_new(&rig, new, at(today, 12, 1), 84, cx);
    with_view(&rig, cx, |view, window, cx| {
        view.set_event_end(entry.id, window, cx)
    });
    cx.run_until_parked();
    let request = rig.write();
    assert!(request.id >= TIME_WRITE_BASE);
    let (event_id, etag, patch) = crate::ui::editing_tests::patch_of(&request);
    assert_eq!((event_id, etag), ("lunch", Some("\"1\"")));
    assert!(
        patch["end"]["dateTime"]
            .as_str()
            .unwrap()
            .contains("T13:25:00"),
        "{patch}"
    );
    assert!(patch.get("start").is_none(), "only the end moves");

    let mut changed = lunch(today);
    changed["end"] = json!({"dateTime": format!("{today}T13:25:00Z")});
    rig.accept(request.id, changed, cx);
    let added = get(&rig, entry.id, cx).unwrap().added.expect("done");
    assert_eq!(added.event_id, "lunch");
}

// ---- The timesheet ----

#[gpui_kit::test]
fn shift_t_opens_the_timesheet_and_adds_up_the_day(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    finished(&rig, "Write", at(rig.today, 9, 0), 60, cx);
    finished(&rig, "Review", at(rig.today, 11, 0), 30, cx);
    rig.press("shift-t", cx);
    assert!(exists(&rig, "timesheet", cx));
    assert!(cx.read(|cx| rig.view.read(cx).timesheet_open()));
    let sheet = cx.read(|cx| rig.view.read(cx).timesheet().clone());
    assert_eq!(cx.read(|cx| sheet.read(cx).total_seconds(cx)), 90 * 60);
    // Escape closes it once it has the keyboard, which a click gives it.
    rig.click("timesheet-today", cx);
    rig.press("escape", cx);
    assert!(!exists(&rig, "timesheet", cx));
    rig.press("shift-t", cx);
    assert!(exists(&rig, "timesheet", cx));
    rig.click("toggle-timesheet", cx);
    assert!(!exists(&rig, "timesheet", cx));
}

#[gpui_kit::test]
fn the_timesheet_and_the_tasks_share_their_side(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.press("shift-t", cx);
    assert!(exists(&rig, "timesheet", cx));
    rig.press("g", cx);
    assert!(!exists(&rig, "timesheet", cx));
    assert!(cx.read(|cx| rig.view.read(cx).tasks_visible()));
    rig.press("shift-t", cx);
    assert!(exists(&rig, "timesheet", cx));
    assert!(!cx.read(|cx| rig.view.read(cx).tasks_visible()));
}

#[gpui_kit::test]
fn add_all_asks_how_many_and_adds_each_entry_that_is_not_there_yet(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    let first = finished(&rig, "Write", at(rig.today, 9, 0), 60, cx);
    finished(&rig, "Review", at(rig.today, 11, 0), 30, cx);
    let done = finished(&rig, "Done already", at(rig.today, 13, 0), 30, cx);
    let tracker = tracker(&rig, cx);
    tracker.update(cx, |tracker, cx| {
        tracker
            .set_added(
                done.id,
                Some(&takt_time::Added {
                    account_id: "acc".into(),
                    calendar_id: "cal".into(),
                    event_id: "x".into(),
                }),
                cx,
            )
            .unwrap()
    });
    rig.press("shift-t", cx);
    rig.click("timesheet-add-all", cx);
    assert!(exists(&rig, "timesheet-confirm", cx), "it asks first");
    rig.no_write();
    rig.click("timesheet-confirm-add", cx);
    let mut titles = vec![
        created_body(&rig.write()).get("summary").cloned().unwrap(),
        created_body(&rig.write()).get("summary").cloned().unwrap(),
    ];
    titles.sort_by_key(|t| t.to_string());
    assert_eq!(titles, [json!("Review"), json!("Write")]);
    rig.no_write();
    let _ = first;
}

#[gpui_kit::test]
fn a_row_is_changed_in_place(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    let entry = finished(&rig, "Write", at(rig.today, 9, 0), 60, cx);
    rig.press("shift-t", cx);
    rig.click(format!("timesheet-row-{}", entry.id), cx);
    assert!(exists(&rig, "timesheet-edit", cx));
    let sheet = cx.read(|cx| rig.view.read(cx).timesheet().clone());
    rig.act(cx, |window, cx| {
        sheet.update(cx, |sheet, cx| {
            sheet.set_edited_title("Write more", window, cx)
        });
    });
    rig.click("timesheet-edit-save", cx);
    assert!(!exists(&rig, "timesheet-edit", cx));
    assert_eq!(get(&rig, entry.id, cx).unwrap().title, "Write more");
}

#[gpui_kit::test]
fn typing_in_a_row_of_the_timesheet_is_only_typing(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    let entry = finished(&rig, "Write", at(rig.today, 9, 0), 60, cx);
    rig.press("shift-t", cx);
    rig.click(format!("timesheet-row-{}", entry.id), cx);
    rig.input("Tt sy", cx);
    let sheet = cx.read(|cx| rig.view.read(cx).timesheet().clone());
    assert!(
        cx.read(|cx| sheet.read(cx).is_editing()),
        "the row stayed open"
    );
    assert!(cx.read(|cx| rig.view.read(cx).timesheet_open()));
    assert!(!cx.read(|cx| rig.view.read(cx).compare_shown()));
    assert_eq!(
        cx.read(|cx| sheet.read(cx).edited_title(cx)).as_deref(),
        Some("Tt syWrite")
    );
}

#[gpui_kit::test]
fn events_without_tracked_time_are_offered_and_tracked_with_one_click(cx: &mut TestAppContext) {
    let yesterday = clock::now().date_naive() - TimeDelta::days(1);
    let rig = Rig::open(ViewKind::Week, &[lunch(yesterday)], cx);
    rig.press("shift-t", cx);
    rig.click("timesheet-previous", cx);
    rig.click("timesheet-fill-toggle", cx);
    assert!(exists(&rig, "timesheet-fill-0", cx));
    rig.click("timesheet-track-0", cx);
    let all = entries(&rig, cx);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].title, "Lunch");
    assert_eq!(
        (all[0].start, all[0].end),
        (at(yesterday, 12, 0), Some(at(yesterday, 13, 0)))
    );
    assert!(
        all[0].added.is_some(),
        "the event is in the calendar already"
    );
    assert!(
        !exists(&rig, "timesheet-fill-0", cx),
        "and no longer offered"
    );
}

// ---- Time away ----

#[gpui_kit::test]
fn coming_back_after_a_gap_asks_and_take_it_off_splits_the_entry(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    let entry = start_earlier(&rig, "Draft", 90, cx);
    // The last input was 20 minutes ago, and is now: it was seen 12 minutes
    // after it, and again when the hand came back.
    let now = clock::now();
    let left = now - TimeDelta::minutes(20);
    with_view(&rig, cx, |view, _, cx| {
        view.idle_sample(left + TimeDelta::minutes(12), TimeDelta::minutes(12), cx)
    });
    assert!(!exists(&rig, "away-card", cx), "not back yet");
    let back = now;
    with_view(&rig, cx, |view, _, cx| {
        view.idle_sample(back, TimeDelta::seconds(2), cx)
    });
    assert!(exists(&rig, "away-card", cx));
    rig.click("away-take-off", cx);
    assert!(!exists(&rig, "away-card", cx));
    let all = entries(&rig, cx);
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].id, entry.id);
    assert!(seconds_apart(all[0].end.unwrap(), left) <= 1);
    assert!(all[1].is_running());
    assert!(seconds_apart(all[1].start, back - TimeDelta::seconds(2)) <= 1);
    assert_eq!(all[1].title, "Draft");
}

#[gpui_kit::test]
fn stopping_at_the_time_someone_left_and_keeping_the_time(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    let entry = start_earlier(&rig, "Draft", 90, cx);
    let now = clock::now();
    let left = now - TimeDelta::minutes(20);
    let ask = |rig: &Rig, cx: &mut TestAppContext| {
        with_view(rig, cx, |view, _, cx| {
            view.idle_sample(left + TimeDelta::minutes(12), TimeDelta::minutes(12), cx)
        });
        with_view(rig, cx, |view, _, cx| {
            view.idle_sample(now, TimeDelta::seconds(2), cx)
        });
    };
    ask(&rig, cx);
    rig.click("away-keep", cx);
    assert!(!exists(&rig, "away-card", cx));
    assert_eq!(
        running(&rig, cx).map(|e| e.id),
        Some(entry.id),
        "kept as it was"
    );

    ask(&rig, cx);
    rig.click("away-stop", cx);
    assert!(running(&rig, cx).is_none());
    let end = get(&rig, entry.id, cx).unwrap().end.unwrap();
    assert!(seconds_apart(end, left) <= 1);
}

#[gpui_kit::test]
fn a_timer_left_behind_by_a_shutdown_asks_what_to_do_on_the_next_start(cx: &mut TestAppContext) {
    let seen = clock::now() - TimeDelta::hours(2);
    let rig = Rig::open_with(
        ViewKind::Week,
        &[],
        |db| {
            let mut store = TimeStore::open(&db.with_file_name(takt_time::FILE_NAME)).unwrap();
            store
                .start_at(
                    NewEntry::titled("Left on"),
                    clock::now() - TimeDelta::hours(5),
                    clock::now(),
                )
                .unwrap();
            store
                .touch_seen(clock::now() - TimeDelta::hours(2))
                .unwrap();
        },
        cx,
    );
    assert!(exists(&rig, "away-card", cx));
    rig.click("away-stop", cx);
    let entry = entries(&rig, cx).pop().unwrap();
    assert_eq!(entry.title, "Left on");
    let end = entry.end.expect("stopped");
    assert!(
        (end - seen).num_seconds().abs() <= 2,
        "{end} against {seen}"
    );
}

#[gpui_kit::test]
fn a_timer_seen_a_moment_ago_is_not_asked_about(cx: &mut TestAppContext) {
    let rig = Rig::open_with(
        ViewKind::Week,
        &[],
        |db| {
            let mut store = TimeStore::open(&db.with_file_name(takt_time::FILE_NAME)).unwrap();
            store
                .start_at(
                    NewEntry::titled("Fine"),
                    clock::now() - TimeDelta::hours(1),
                    clock::now(),
                )
                .unwrap();
            store
                .touch_seen(clock::now() - TimeDelta::seconds(40))
                .unwrap();
        },
        cx,
    );
    assert!(!exists(&rig, "away-card", cx));
    assert!(exists(&rig, "timer-pill", cx));
}

#[gpui_kit::test]
fn a_question_about_one_timer_is_not_put_to_the_next_one(cx: &mut TestAppContext) {
    let rig = Rig::open_with(
        ViewKind::Week,
        &[],
        |db| {
            let mut store = TimeStore::open(&db.with_file_name(takt_time::FILE_NAME)).unwrap();
            store
                .start_at(
                    NewEntry::titled("Left on"),
                    clock::now() - TimeDelta::hours(5),
                    clock::now(),
                )
                .unwrap();
            store
                .touch_seen(clock::now() - TimeDelta::hours(2))
                .unwrap();
        },
        cx,
    );
    assert!(exists(&rig, "away-card", cx));
    // Without an answer, another timer starts and stops the old one.
    with_view(&rig, cx, |view, window, cx| {
        view.start_timer(NewEntry::titled("Fresh"), window, cx)
    });
    cx.run_until_parked();
    rig.frame(cx);
    assert!(
        !exists(&rig, "away-card", cx),
        "the question was about the old timer"
    );
    with_view(&rig, cx, |view, window, cx| {
        view.resolve_away(crate::ui::timing::AwayAnswer::Stop, window, cx)
    });
    assert_eq!(running(&rig, cx).map(|e| e.title), Some("Fresh".into()));
}

#[gpui_kit::test]
fn a_timer_closed_within_its_first_minute_is_asked_about_on_the_next_start(
    cx: &mut TestAppContext,
) {
    let rig = Rig::open_with(
        ViewKind::Week,
        &[],
        |db| {
            let mut store = TimeStore::open(&db.with_file_name(takt_time::FILE_NAME)).unwrap();
            // The last session saw takt a day before this timer began.
            store.touch_seen(clock::now() - TimeDelta::days(1)).unwrap();
            store
                .start_at(
                    NewEntry::titled("Left on"),
                    clock::now() - TimeDelta::hours(10),
                    clock::now(),
                )
                .unwrap();
        },
        cx,
    );
    assert!(exists(&rig, "away-card", cx));
}

#[gpui_kit::test]
fn starting_a_timer_notes_that_takt_is_there(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    with_view(&rig, cx, |view, window, cx| {
        view.start_timer(NewEntry::titled("Now"), window, cx)
    });
    let tracker = tracker(&rig, cx);
    let seen = cx.read(|cx| tracker.read(cx).last_seen());
    assert!(seen.is_some_and(|seen| seconds_apart(seen, clock::now()) <= 1));
}

/// What the card's form makes of a day and a start typed into it.
fn form_entry(
    rig: &Rig,
    entry: &Entry,
    day: NaiveDate,
    start: &str,
    cx: &mut TestAppContext,
) -> Result<Entry, String> {
    rig.click(
        format!("lane-{}-{}", entry.id, entry.start.date_naive()),
        cx,
    );
    let card = cx.read(|cx| rig.view.read(cx).entry_card().expect("the card is open"));
    let mut parsed = Err(String::new());
    rig.act(cx, |window, cx| {
        card.update(cx, |card, cx| {
            let day = crate::entry::format_date(day);
            card.form
                .date
                .update(cx, |input, cx| input.set_value(day, window, cx));
            card.form.start.update(cx, |input, cx| {
                input.set_value(start.to_owned(), window, cx)
            });
            parsed = card.form.parse(clock::now(), cx);
        });
    });
    parsed
}

#[gpui_kit::test]
fn moving_an_entry_to_another_day_keeps_its_length(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    let entry = finished(&rig, "Write", at(rig.today, 9, 0), 60, cx);
    // A day later and half an hour earlier in the day.
    let later = form_entry(&rig, &entry, rig.today.succ_opt().unwrap(), "08:30", cx).unwrap();
    assert_eq!(later.end.unwrap() - later.start, TimeDelta::hours(1));
    assert_eq!(later.start, at(rig.today.succ_opt().unwrap(), 8, 30));
}

#[gpui_kit::test]
fn moving_an_entry_to_an_earlier_day_keeps_its_length(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    let day = rig.today.succ_opt().unwrap();
    let entry = finished(&rig, "Write", at(day, 9, 0), 60, cx);
    let earlier = form_entry(&rig, &entry, rig.today, "09:30", cx).unwrap();
    assert_eq!(earlier.end.unwrap() - earlier.start, TimeDelta::hours(1));
}

#[gpui_kit::test]
fn the_card_of_an_entry_from_an_event_sets_its_end_and_adds_no_second_event(
    cx: &mut TestAppContext,
) {
    let today = clock::now().date_naive();
    let rig = Rig::open(ViewKind::Week, &[lunch(today)], cx);
    let new = NewEntry {
        account_id: Some("acc".into()),
        calendar_id: Some("cal".into()),
        from: Origin::Event {
            account_id: "acc".into(),
            calendar_id: "cal".into(),
            event_id: "lunch".into(),
            instance_id: "lunch".into(),
        },
        ..NewEntry::titled("Lunch")
    };
    let entry = finished_new(&rig, new, at(today, 12, 1), 84, cx);
    rig.click(format!("lane-{}-{}", entry.id, today), cx);
    assert!(exists(&rig, "entry-add", cx));
    rig.click("entry-add", cx);
    cx.run_until_parked();
    let request = rig.write();
    assert!(
        !matches!(request.op, WriteOp::Create { .. }),
        "a second event was made: {request:?}"
    );
    let (event_id, _, _) = crate::ui::editing_tests::patch_of(&request);
    assert_eq!(event_id, "lunch");
}

#[gpui_kit::test]
fn the_calendar_keeps_its_keys_when_the_timesheet_takes_the_place_of_the_tasks(
    cx: &mut TestAppContext,
) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.press("g", cx);
    rig.press("shift-t", cx);
    assert!(exists(&rig, "timesheet", cx));
    rig.press("m", cx);
    assert_eq!(rig.shown_view(cx), ViewKind::Month);
}

#[gpui_kit::test]
fn delete_in_the_agenda_is_about_the_event_not_a_block_selected_before(cx: &mut TestAppContext) {
    let today = clock::now().date_naive();
    let rig = Rig::open(ViewKind::Week, &[lunch(today)], cx);
    let entry = finished(&rig, "Lunch", at(rig.today, 9, 0), 60, cx);
    rig.press("y", cx);
    rig.click(format!("tracked-{}-{}", entry.id, rig.today), cx);
    rig.press("a", cx);
    rig.press("j", cx);
    rig.press("delete", cx);
    rig.press("delete", cx);
    assert!(get(&rig, entry.id, cx).is_some(), "the entry stays");
}
