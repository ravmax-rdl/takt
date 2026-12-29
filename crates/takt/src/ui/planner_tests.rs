//! Dragging tasks to the hours, planning a day and sharing free time, driven
//! through a headless window. The planner's clock is set to a Monday morning
//! of the shown week, so the results do not depend on when the tests run.

use std::cell::Cell;

use chrono::{DateTime, Datelike as _, NaiveDate, NaiveTime, TimeDelta, TimeZone as _, Utc};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Point, TestAppContext};
use serde_json::{Value, json};
use takt_google::model::{Item, TaskFields, TaskListFields};
use takt_sync::{Command, TaskOp, WriteError, WriteOp, WriteOutcome};

use crate::clock;
use crate::grid::GridDay;
use crate::tasks::TaskRef;
use crate::ui::editing_tests::{Rig, lunch};
use crate::ui::planner::{GRID_IN_MODE, MAIN_IN_MODE, MODE_CONTEXT, Mode};
use crate::view::ViewKind;

fn monday() -> NaiveDate {
    let today = clock::now().date_naive();
    today - TimeDelta::days(today.weekday().num_days_from_monday().into())
}

fn at(day: NaiveDate, hour: u32, minute: u32) -> DateTime<Utc> {
    Utc.from_utc_datetime(&day.and_hms_opt(hour, minute, 0).unwrap())
}

/// A timed event of the Monday of this week, in UTC.
fn event(id: &str, title: &str, start: (u32, u32), end: (u32, u32)) -> Value {
    json!({
        "id": id, "etag": "\"1\"", "summary": title,
        "start": {"dateTime": at(monday(), start.0, start.1).to_rfc3339()},
        "end": {"dateTime": at(monday(), end.0, end.1).to_rfc3339()},
    })
}

fn task(id: &str, title: &str, due: Option<NaiveDate>) -> Value {
    let mut task = json!({
        "id": id, "title": title, "status": "needsAction",
        "position": format!("{:020}", id.bytes().map(u32::from).sum::<u32>()),
    });
    if let Some(due) = due {
        task["due"] = format!("{due}T00:00:00.000Z").into();
    }
    task
}

fn row(id: &str) -> String {
    format!("task-row-L-{id}")
}

fn slot_of(day: NaiveDate, hour: u32) -> String {
    format!("slot-{day}-{hour:02}")
}

fn task_ref(id: &str) -> TaskRef {
    TaskRef {
        account_id: "acc".into(),
        list_id: "L".into(),
        task_id: id.into(),
    }
}

impl Rig {
    /// Puts tasks in a list "L" and has the panel read them.
    fn seed_tasks(&self, tasks: Vec<Value>, cx: &mut TestAppContext) {
        {
            let mut store = takt_store::Store::open(&self.db).unwrap();
            let list: Item<TaskListFields> =
                Item::from_value(json!({"id": "L", "title": "Home"})).unwrap();
            store.apply_task_lists("acc", &[list]).unwrap();
            let tasks: Vec<Item<TaskFields>> = tasks
                .into_iter()
                .map(|t| Item::from_value(t).unwrap())
                .collect();
            store.apply_tasks_page("acc", "L", &tasks, None).unwrap();
        }
        self.reload_tasks(cx);
    }

    fn reload_tasks(&self, cx: &mut TestAppContext) {
        let panel = cx.read(|cx| self.view.read(cx).tasks.clone());
        panel.update(cx, |panel, cx| panel.reload(cx));
        cx.run_until_parked();
        self.frame(cx);
    }

    /// The planner thinks it is this time.
    fn set_clock(&self, now: DateTime<Utc>, cx: &mut TestAppContext) {
        let panel = cx.read(|cx| self.view.read(cx).tasks.clone());
        panel.update(cx, |panel, _| panel.clock = Some(now));
        self.view
            .update(cx, |view, _| view.planner.clock = Some(now));
        self.reload_tasks(cx);
    }

    /// An event arrives from sync: it is stored and the model reloads.
    fn sync_in(&self, event: Value, cx: &mut TestAppContext) {
        let changes = takt_store::Store::open(&self.db)
            .unwrap()
            .apply_event("acc", "cal", &crate::ui::editing_tests::item(event))
            .unwrap();
        let model = cx.read(|cx| self.view.read(cx).model().clone());
        model.update(cx, |model, cx| {
            model.handle_sync_event(
                takt_sync::SyncEvent::Changed {
                    account_id: "acc".into(),
                    changes,
                },
                cx,
            );
        });
        cx.run_until_parked();
        self.frame(cx);
    }

    fn plan(&self, cx: &mut TestAppContext) -> Vec<(String, String)> {
        cx.read(|cx| {
            let mode = self.view.read(cx).plan_mode().expect("a plan is shown");
            mode.plan
                .placements
                .iter()
                .map(|p| {
                    (
                        p.title.clone(),
                        format!(
                            "{}-{}",
                            p.span.start.format("%a %H:%M"),
                            p.span.end.format("%H:%M")
                        ),
                    )
                })
                .collect()
        })
    }

    fn in_mode(&self, cx: &mut TestAppContext) -> bool {
        cx.read(|cx| self.view.read(cx).in_mode())
    }

    fn has(&self, id: &'static str, cx: &mut TestAppContext) -> bool {
        let mut found = false;
        self.act(cx, |window, _| found = window.try_find(id).is_some());
        found
    }

    fn clipboard(&self, cx: &mut TestAppContext) -> String {
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default()
    }

    fn share_text(&self, cx: &mut TestAppContext) -> String {
        cx.read(|cx| self.view.read(cx).share_text(cx))
    }

    fn planned(&self, task: &str, cx: &mut TestAppContext) -> bool {
        cx.read(|cx| {
            self.view
                .read(cx)
                .tasks
                .read(cx)
                .planned_tasks()
                .contains(&task_ref(task))
        })
    }
}

/// The event Google would answer a block's create with.
fn created(request: &takt_sync::WriteRequest, id: &str) -> Value {
    let WriteOp::Create { body } = &request.op else {
        panic!("expected a create, got {:?}", request.op)
    };
    let mut event = body.clone();
    event["id"] = id.into();
    event
}

fn body_of(request: &takt_sync::WriteRequest) -> &Value {
    match &request.op {
        WriteOp::Create { body } => body,
        other => panic!("expected a create, got {other:?}"),
    }
}

// ---- Dragging a task to the hours ----

/// The next command, which puts a task somewhere: its write's ID, the day and
/// the time.
fn scheduled(rig: &Rig) -> (u64, Option<NaiveDate>, Option<NaiveTime>) {
    match rig.next_command() {
        Command::WriteTask(request) => match request.op {
            TaskOp::Schedule { task_id, due, time } => {
                assert_eq!((request.list_id.as_str(), task_id.as_str()), ("L", "t1"));
                (request.id, due, time)
            }
            other => panic!("expected a schedule, got {other:?}"),
        },
        other => panic!("expected a task write, got {other:?}"),
    }
}

fn time(hour: u32, minute: u32) -> Option<NaiveTime> {
    NaiveTime::from_hms_opt(hour, minute, 0)
}

/// The chip of the task "t1" on `day`.
fn chip(day: NaiveDate) -> String {
    format!("task-acc-L-t1-{day}")
}

impl Rig {
    /// What sync does once Google has the date of the task "t1".
    fn accept_schedule(
        &self,
        (id, due, time): (u64, Option<NaiveDate>, Option<NaiveTime>),
        cx: &mut TestAppContext,
    ) {
        let mut store = takt_store::Store::open(&self.db).unwrap();
        let mut raw = store.task_raw("acc", "L", "t1").unwrap().unwrap();
        raw["due"] = takt_sync::due_patch(due)["due"].clone();
        let mut changes = store
            .apply_task("acc", "L", &Item::from_value(raw).unwrap())
            .unwrap();
        let at = due.zip(time).map(|(due, time)| due.and_time(time));
        changes.merge(store.set_task_time("acc", "L", "t1", at).unwrap());
        self.answer(
            id,
            Some(changes),
            Ok(WriteOutcome {
                calendar_id: "L".into(),
                event_id: "t1".into(),
            }),
            cx,
        );
        cx.run_until_parked();
        self.frame(cx);
    }

    /// Where "t1" is on the hours: its day and the minute it is drawn at.
    fn on_the_hours(&self, cx: &mut TestAppContext) -> Option<(NaiveDate, u32)> {
        cx.read(|cx| {
            let grid = &self.view.read(cx).model().read(cx).snapshot.grid;
            let on = |day: &GridDay| day.tasks.first().map(|task| (day.date, task.top));
            grid.days.iter().find_map(on)
        })
    }

    fn found(&self, id: String, cx: &mut TestAppContext) -> bool {
        let mut found = false;
        self.act(cx, |window, _| found = window.try_find(id).is_some());
        found
    }
}

#[gpui_kit::test]
fn a_task_beside_an_event_gives_its_checkbox_up_for_its_title(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[lunch(clock::now().date_naive())], cx);
    rig.seed_tasks(vec![task("t1", "Tax return", None)], cx);
    // The panel leaves the days of the week little room. Lunch is at 12.
    rig.press("g", cx);
    let check = format!("task-check-acc-L-t1-{}", rig.today);
    for (hour, shown) in [(14, true), (12, false)] {
        let due = Some(rig.today);
        rig.accept_schedule((1, due, time(hour, 0)), cx);
        let model = cx.read(|cx| rig.view.read(cx).model().clone());
        model.update(cx, |model, cx| model.reload(cx));
        cx.run_until_parked();
        rig.frame(cx);
        assert_eq!(rig.on_the_hours(cx), Some((rig.today, hour * 60)));
        assert!(rig.found(chip(rig.today), cx));
        assert_eq!(rig.found(check.clone(), cx), shown, "at {hour}");
    }
}

#[gpui_kit::test]
fn the_panel_writes_times_on_the_clock_google_is_set_to(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    let panel = cx.read(|cx| rig.view.read(cx).tasks_panel().clone());
    assert!(cx.read(|cx| panel.read(cx).use_24h));
    let setting = json!({"id": "format24HourTime", "value": "false"});
    takt_store::Store::open(&rig.db)
        .unwrap()
        .put_settings("acc", &[Item::from_value(setting).unwrap()])
        .unwrap();
    let model = cx.read(|cx| rig.view.read(cx).model().clone());
    model.update(cx, |model, cx| model.reload(cx));
    cx.run_until_parked();
    assert!(!cx.read(|cx| panel.read(cx).use_24h));
}

#[gpui_kit::test]
fn a_task_dropped_on_the_hours_stays_a_task_and_takes_the_time(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.seed_tasks(vec![task("t1", "Tax return ~45m", None)], cx);
    // Early today, so the time is still to come.
    rig.set_clock(at(rig.today, 8, 0), cx);
    rig.press("g", cx);
    assert!(
        rig.has("task-estimate-L-t1", cx),
        "the estimate has a label"
    );

    rig.drag(row("t1"), rig.slot(14), cx);
    let write = scheduled(&rig);
    // The pointer was in the middle of the hour; times are on a quarter.
    assert_eq!((write.1, write.2), (Some(rig.today), time(14, 30)));
    rig.no_write();
    // It is drawn where it was dropped while Google is asked.
    assert!(cx.read(|cx| rig.view.read(cx).planner.dropped.is_some()));

    rig.accept_schedule(write, cx);
    assert!(cx.read(|cx| rig.view.read(cx).planner.dropped.is_none()));
    assert_eq!(rig.on_the_hours(cx), Some((rig.today, 14 * 60 + 30)));
    assert!(rig.found(chip(rig.today), cx));
    assert!(!rig.has("task-strip", cx), "it is not above the hours too");
    assert!(rig.planned("t1", cx), "Plan my day leaves it where it is");
}

#[gpui_kit::test]
fn a_task_on_the_hours_can_be_dragged_again_and_taken_off_them(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Day, &[], cx);
    rig.seed_tasks(vec![task("t1", "Tax return", Some(rig.today))], cx);
    let model = cx.read(|cx| rig.view.read(cx).model().clone());
    model.update(cx, |model, cx| model.reload(cx));
    cx.run_until_parked();
    rig.frame(cx);
    assert!(rig.has("task-strip", cx));
    // From above the hours, without the panel.
    rig.drag(chip(rig.today), rig.slot(14), cx);
    let write = scheduled(&rig);
    assert_eq!((write.1, write.2), (Some(rig.today), time(14, 30)));
    rig.accept_schedule(write, cx);

    rig.drag(chip(rig.today), rig.slot(12), cx);
    let write = scheduled(&rig);
    assert_eq!((write.1, write.2), (Some(rig.today), time(12, 30)));
    rig.accept_schedule(write, cx);
    assert_eq!(rig.on_the_hours(cx), Some((rig.today, 12 * 60 + 30)));

    // Dropped where it already is, nothing is sent.
    rig.drag(chip(rig.today), rig.slot(12), cx);
    rig.no_write();

    rig.drag(chip(rig.today), "all-day", cx);
    let write = scheduled(&rig);
    assert_eq!((write.1, write.2), (Some(rig.today), None));
    rig.accept_schedule(write, cx);
    assert_eq!(rig.on_the_hours(cx), None);
    assert!(rig.has("task-strip", cx));
    // None of it drew or opened an event.
    rig.no_write();
    assert!(cx.read(|cx| rig.view.read(cx).drag.is_none()));
}

#[gpui_kit::test]
fn ctrl_z_puts_a_dropped_task_back(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.seed_tasks(vec![task("t1", "Tax return", None)], cx);
    rig.press("g", cx);
    rig.drag(row("t1"), rig.slot(14), cx);
    let write = scheduled(&rig);
    rig.accept_schedule(write, cx);
    rig.drag(chip(rig.today), rig.slot(12), cx);
    let write = scheduled(&rig);
    rig.accept_schedule(write, cx);

    rig.press("ctrl-z", cx);
    let write = scheduled(&rig);
    assert_eq!((write.1, write.2), (Some(rig.today), time(14, 30)));
    rig.accept_schedule(write, cx);
    rig.press("ctrl-z", cx);
    let write = scheduled(&rig);
    assert_eq!((write.1, write.2), (None, None), "it had no date");
    rig.accept_schedule(write, cx);
    rig.press("ctrl-z", cx);
    rig.no_write();
}

#[gpui_kit::test]
fn a_task_changed_since_it_was_dropped_is_not_put_back(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.seed_tasks(vec![task("t1", "Tax return", None)], cx);
    rig.press("g", cx);
    rig.drag(row("t1"), rig.slot(14), cx);
    let write = scheduled(&rig);
    rig.accept_schedule(write, cx);
    // Another device gives it another date.
    let later = rig.today + TimeDelta::days(20);
    rig.seed_tasks(vec![task("t1", "Tax return", Some(later))], cx);
    rig.press("ctrl-z", cx);
    rig.no_write();
}

#[gpui_kit::test]
fn a_drop_google_refuses_leaves_the_task_where_it_was(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.seed_tasks(vec![task("t1", "Tax return", None)], cx);
    rig.press("g", cx);
    rig.drag(row("t1"), rig.slot(14), cx);
    let (id, ..) = scheduled(&rig);
    rig.answer(id, None, Err(WriteError::Offline), cx);
    assert!(cx.read(|cx| rig.view.read(cx).planner.dropped.is_none()));
    assert_eq!(rig.on_the_hours(cx), None);
    rig.press("ctrl-z", cx);
    rig.no_write();
}

#[gpui_kit::test]
fn the_panel_says_where_a_block_of_a_task_is(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.seed_tasks(vec![task("t1", "Tax return ~45m", None)], cx);
    rig.set_clock(at(rig.today, 8, 0), cx);
    rig.press("g", cx);
    rig.click(row("t1"), cx);
    rig.press("b", cx);
    let request = rig.write();
    assert_eq!(
        (request.account_id.as_str(), request.calendar_id.as_str()),
        ("acc", "cal"),
        "the account's main calendar"
    );
    let private = &body_of(&request)["extendedProperties"]["private"];
    assert_eq!(
        (&private["takt_task"], &private["takt_list"]),
        (&json!("t1"), &json!("L"))
    );

    // Once Google has it, the panel says where the task is.
    assert!(!rig.planned("t1", cx));
    let event = created(&request, "blocked1");
    rig.accept(request.id, event, cx);
    assert!(rig.planned("t1", cx));
    assert!(rig.has("task-planned-L-t1", cx));

    // Clicking the label goes to the event.
    rig.click("view-month", cx);
    assert_eq!(rig.shown_view(cx), ViewKind::Month);
    rig.click("task-planned-L-t1", cx);
    assert_eq!(rig.selected(cx).as_deref(), Some("blocked1"));
}

#[gpui_kit::test]
fn a_press_on_a_task_that_does_not_move_is_still_a_click(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.seed_tasks(vec![task("t1", "Tax return", None)], cx);
    rig.press("g", cx);
    rig.click(row("t1"), cx);
    rig.no_write();
    let selected = cx.read(|cx| rig.view.read(cx).tasks.read(cx).selected().cloned());
    assert_eq!(selected, Some(task_ref("t1")));
    assert!(cx.read(|cx| rig.view.read(cx).planner.carrying.is_none()));
}

#[gpui_kit::test]
fn letting_go_away_from_the_hours_plans_nothing(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.seed_tasks(vec![task("t1", "Tax return", None)], cx);
    rig.press("g", cx);
    rig.drag(row("t1"), "new-event", cx);
    rig.no_write();
    assert!(cx.read(|cx| rig.view.read(cx).planner.carrying.is_none()));
}

#[gpui_kit::test]
fn a_completed_task_cannot_be_carried_or_blocked(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    let mut done = task("t1", "Tax return", None);
    done["status"] = "completed".into();
    done["completed"] = at(rig.today, 8, 0).to_rfc3339().into();
    rig.seed_tasks(vec![done, task("t2", "Other ~20m", None)], cx);
    let block = |id: &str, cx: &mut TestAppContext| {
        cx.read(|cx| rig.view.read(cx).tasks.read(cx).block_of(&task_ref(id), 30))
    };
    assert_eq!(block("t1", cx), None);
    assert_eq!(block("t2", cx), Some(("Other".to_owned(), 20)));
}

#[gpui_kit::test]
fn b_blocks_the_next_free_slot_that_holds_the_task(cx: &mut TestAppContext) {
    let rig = Rig::open(
        ViewKind::Week,
        &[event("mtg", "Meeting", (9, 0), (10, 0))],
        cx,
    );
    rig.seed_tasks(
        vec![
            task("t1", "Tax return ~1h", None),
            task("t2", "Short", None),
        ],
        cx,
    );
    rig.set_clock(at(monday(), 8, 30), cx);
    rig.press("g", cx);
    rig.click(row("t1"), cx);
    rig.press("b", cx);
    let request = rig.write();
    let body = body_of(&request);
    // 09:00 is the meeting; with its break the hour starts at 10:05.
    let day = monday();
    assert_eq!(
        body["start"]["dateTime"],
        format!("{day}T10:05:00Z").as_str()
    );
    assert_eq!(body["end"]["dateTime"], format!("{day}T11:05:00Z").as_str());
    assert_eq!(body["summary"], "Tax return");
    assert_eq!(body["extendedProperties"]["private"]["takt_task"], "t1");

    // A task with no estimate takes the usual half hour.
    rig.accept(request.id, created(&request, "b1"), cx);
    rig.click(row("t2"), cx);
    rig.press("b", cx);
    let request = rig.write();
    let body = body_of(&request);
    // The first block is an event now: half an hour after its break.
    assert_eq!(
        body["start"]["dateTime"],
        format!("{day}T11:10:00Z").as_str()
    );
    assert_eq!(body["end"]["dateTime"], format!("{day}T11:40:00Z").as_str());
}

// ---- Plan my day ----

fn seed_plan(rig: &Rig, cx: &mut TestAppContext) {
    let day = monday();
    rig.seed_tasks(
        vec![
            task("a", "Reply to Priya ~30m", Some(day)),
            task("b", "Quarterly report ~1h", Some(day)),
            task("c", "Water the plants", None),
            task("later", "Next month", Some(day + TimeDelta::days(30))),
        ],
        cx,
    );
    rig.set_clock(at(day, 8, 30), cx);
}

#[gpui_kit::test]
fn shift_p_proposes_a_plan_and_sends_nothing_until_add(cx: &mut TestAppContext) {
    let rig = Rig::open(
        ViewKind::Week,
        &[event("mtg", "Meeting", (10, 0), (11, 0))],
        cx,
    );
    seed_plan(&rig, cx);
    rig.press("shift-p", cx);
    assert!(rig.in_mode(cx));
    rig.no_write();
    // The meeting keeps a break clear; the hour goes after it.
    assert_eq!(
        rig.plan(cx),
        [
            ("Reply to Priya".into(), "Mon 09:00-09:30".into()),
            ("Quarterly report".into(), "Mon 11:05-12:05".into()),
        ],
        "undated and far-off tasks are not planned"
    );
    cx.read(|cx| {
        let mode = rig.view.read(cx).plan_mode().unwrap();
        assert_eq!(crate::plan::summary(&mode.plan), "2 tasks · 1h 30m");
    });
    assert!(rig.has("plan-bar", cx));
    assert!(rig.has("mode-badge", cx), "the bar names the mode");

    rig.press("enter", cx);
    let (first, second) = (rig.write(), rig.write());
    for (request, title) in [(&first, "Reply to Priya"), (&second, "Quarterly report")] {
        let body = body_of(request);
        assert_eq!(body["summary"], title);
        assert!(body["extendedProperties"]["private"]["takt_task"].is_string());
    }
    // Still waiting for Google.
    assert!(rig.in_mode(cx));
    rig.accept(first.id, created(&first, "e1"), cx);
    assert!(rig.in_mode(cx), "one answer is not all");
    rig.accept(second.id, created(&second, "e2"), cx);
    assert!(!rig.in_mode(cx), "all added: the plan is over");
    assert!(rig.planned("a", cx) && rig.planned("b", cx));

    // The plan was one change: Ctrl+Z takes all of it back.
    rig.press("ctrl-z", cx);
    let mut removed = [rig.write(), rig.write()].map(|request| match request.op {
        WriteOp::Delete { event_id, .. } => event_id,
        other => panic!("expected a delete, got {other:?}"),
    });
    removed.sort();
    assert_eq!(removed, ["e1", "e2"]);
    rig.press("ctrl-z", cx);
    rig.no_write();
}

#[gpui_kit::test]
fn a_block_is_taken_back_with_ctrl_z(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.seed_tasks(vec![task("t1", "Tax return ~1h", None)], cx);
    rig.set_clock(at(monday(), 8, 30), cx);
    rig.press("g", cx);
    rig.click(row("t1"), cx);
    rig.press("b", cx);
    let request = rig.write();
    rig.accept(request.id, created(&request, "b1"), cx);
    rig.press("ctrl-z", cx);
    assert_eq!(
        rig.write().op,
        WriteOp::Delete {
            event_id: "b1".into(),
            instance: None
        }
    );
}

#[gpui_kit::test]
fn a_failed_event_is_named_and_the_rest_are_kept(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    seed_plan(&rig, cx);
    rig.press("shift-p", cx);
    rig.press("enter", cx);
    let (first, second) = (rig.write(), rig.write());
    rig.accept(first.id, created(&first, "e1"), cx);
    rig.answer(
        second.id,
        None,
        Err(WriteError::Rejected("quota exceeded".into())),
        cx,
    );
    assert!(rig.in_mode(cx), "what failed stays to be added again");
    let remaining = rig.plan(cx);
    assert_eq!(remaining.len(), 1, "{remaining:?}");
    assert_eq!(remaining[0].0, "Quarterly report");
    let notice = rig.notice(cx).unwrap();
    assert!(notice.contains("Quarterly report"), "{notice}");
    assert!(notice.contains("quota exceeded"), "{notice}");
    assert!(rig.planned("a", cx), "the first one was added");

    // Enter tries the one that is left.
    rig.press("enter", cx);
    let retry = rig.write();
    assert_eq!(body_of(&retry)["summary"], "Quarterly report");
}

#[gpui_kit::test]
fn an_event_that_syncs_in_while_the_plan_is_open_moves_the_proposals(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    seed_plan(&rig, cx);
    rig.press("shift-p", cx);
    assert_eq!(
        rig.plan(cx)[0],
        ("Reply to Priya".into(), "Mon 09:00-09:30".into())
    );
    rig.sync_in(event("late", "Invitation", (9, 0), (10, 0)), cx);
    assert!(rig.in_mode(cx));
    let plan = rig.plan(cx);
    assert_eq!(
        plan[0],
        ("Reply to Priya".into(), "Mon 10:05-10:35".into()),
        "{plan:?}"
    );
    rig.no_write();
}

#[gpui_kit::test]
fn a_task_completed_elsewhere_leaves_the_open_plan(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    seed_plan(&rig, cx);
    rig.press("shift-p", cx);
    assert_eq!(rig.plan(cx).len(), 2);
    let mut done = task("a", "Reply to Priya ~30m", Some(monday()));
    done["status"] = "completed".into();
    done["completed"] = at(monday(), 8, 40).to_rfc3339().into();
    {
        let mut store = takt_store::Store::open(&rig.db).unwrap();
        let done: Item<TaskFields> = Item::from_value(done).unwrap();
        store.apply_tasks_page("acc", "L", &[done], None).unwrap();
    }
    rig.reload_tasks(cx);
    let plan = rig.plan(cx);
    assert_eq!(plan.len(), 1, "{plan:?}");
    assert_eq!(plan[0].0, "Quarterly report");
}

#[gpui_kit::test]
fn a_replan_keeps_what_was_pinned_and_dropped(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    seed_plan(&rig, cx);
    rig.press("shift-p", cx);
    rig.press("tab", cx);
    rig.press("delete", cx);
    let before = rig.plan(cx);
    assert_eq!(before.len(), 1, "{before:?}");
    rig.sync_in(event("far", "Elsewhere", (16, 0), (17, 0)), cx);
    assert_eq!(rig.plan(cx), before, "the dropped task stays out");
}

#[gpui_kit::test]
fn a_reload_while_a_proposal_is_dragged_moves_no_other_task(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    seed_plan(&rig, cx);
    rig.press("shift-p", cx);
    let titles = |rig: &Rig, cx: &mut TestAppContext| -> Vec<String> {
        rig.plan(cx).into_iter().map(|(title, _)| title).collect()
    };
    assert_eq!(titles(&rig, cx), ["Reply to Priya", "Quarterly report"]);

    // The report is picked up and carried to two o'clock ...
    let from = Cell::new(Point::default());
    let to = Cell::new(Point::default());
    let day = monday();
    rig.act(cx, |window, _| {
        from.set(window.find(slot_of(day, 10)).bounds().center());
        to.set(window.find(slot_of(day, 14)).bounds().center());
    });
    rig.view.update(cx, |view, cx| {
        view.plan_press(1, from.get(), cx);
        view.plan_move_to(to.get(), cx);
    });
    // ... when the first task turns out to be done elsewhere.
    let mut done = task("a", "Reply to Priya ~30m", Some(day));
    done["status"] = "completed".into();
    done["completed"] = at(day, 8, 40).to_rfc3339().into();
    {
        let mut store = takt_store::Store::open(&rig.db).unwrap();
        let done: Item<TaskFields> = Item::from_value(done).unwrap();
        store.apply_tasks_page("acc", "L", &[done], None).unwrap();
    }
    rig.reload_tasks(cx);
    rig.sync_in(event("new", "Elsewhere", (16, 0), (17, 0)), cx);
    rig.view.update(cx, |view, cx| view.plan_move_end(cx));
    cx.run_until_parked();

    // Where it was dropped, less where in the block it was held.
    assert_eq!(
        rig.plan(cx),
        [("Quarterly report".into(), "Mon 13:30-14:30".into())]
    );
}

#[gpui_kit::test]
fn the_cursor_stays_on_its_task_when_the_plan_changes(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    seed_plan(&rig, cx);
    rig.press("shift-p", cx);
    rig.press("tab", cx);
    rig.press("tab", cx);
    // The report is second, until the task before it is done elsewhere.
    let mut done = task("a", "Reply to Priya ~30m", Some(monday()));
    done["status"] = "completed".into();
    done["completed"] = at(monday(), 8, 40).to_rfc3339().into();
    {
        let mut store = takt_store::Store::open(&rig.db).unwrap();
        let done: Item<TaskFields> = Item::from_value(done).unwrap();
        store.apply_tasks_page("acc", "L", &[done], None).unwrap();
    }
    rig.reload_tasks(cx);
    let cursor = cx.read(|cx| rig.view.read(cx).plan_mode().unwrap().cursor);
    assert_eq!(cursor, Some(0), "on the report, which is first now");
}

/// Meetings leave a half hour at 09:00 and an hour at 11:00, for "a", "b"
/// and a third task that fits nowhere else.
fn seed_tight_plan(rig: &Rig, cx: &mut TestAppContext) {
    let day = monday();
    rig.seed_tasks(
        vec![
            task("a", "Reply to Priya ~30m", Some(day)),
            task("b", "Quarterly report ~1h", Some(day)),
            task("c", "Tidy the desk ~30m", Some(day)),
        ],
        cx,
    );
    rig.set_clock(at(day, 8, 30), cx);
}

#[gpui_kit::test]
fn what_was_just_added_counts_as_busy_when_the_rest_is_planned_again(cx: &mut TestAppContext) {
    let rig = Rig::open(
        ViewKind::Week,
        &[
            event("m1", "First", (9, 35), (10, 55)),
            event("m2", "Second", (12, 5), (17, 30)),
        ],
        cx,
    );
    seed_tight_plan(&rig, cx);
    rig.press("shift-p", cx);
    assert_eq!(
        rig.plan(cx),
        [
            ("Reply to Priya".into(), "Mon 09:00-09:30".into()),
            ("Quarterly report".into(), "Mon 11:00-12:00".into()),
        ]
    );
    rig.press("enter", cx);
    let (first, second) = (rig.write(), rig.write());
    rig.accept(first.id, created(&first, "e1"), cx);
    rig.answer(
        second.id,
        None,
        Err(WriteError::Rejected("quota exceeded".into())),
        cx,
    );
    let remaining = rig.plan(cx);
    assert_eq!(
        remaining,
        [("Quarterly report".into(), "Mon 11:00-12:00".into())],
        "the new event holds 09:00, so the left-out task does not land on it"
    );
}

#[gpui_kit::test]
fn add_never_makes_an_event_that_starts_in_the_past(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    seed_plan(&rig, cx);
    rig.press("shift-p", cx);
    assert_eq!(
        rig.plan(cx)[0],
        ("Reply to Priya".into(), "Mon 09:00-09:30".into())
    );
    // The bar stays open past nine.
    let later = at(monday(), 9, 10);
    rig.view
        .update(cx, |view, _| view.planner.clock = Some(later));
    rig.press("enter", cx);
    rig.no_write();
    assert!(rig.in_mode(cx));
    let plan = rig.plan(cx);
    assert!(
        plan.iter().all(|(_, when)| !when.contains("09:00-")),
        "{plan:?}"
    );
    let notice = rig.notice(cx).unwrap();
    assert!(notice.contains("passed"), "{notice}");

    // The new proposals are in the future: Add sends them.
    rig.press("enter", cx);
    rig.write();
}

#[gpui_kit::test]
fn escape_leaves_the_plan_and_gives_the_keys_back(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    seed_plan(&rig, cx);
    rig.press("shift-p", cx);
    assert!(rig.in_mode(cx));
    rig.press("escape", cx);
    assert!(!rig.in_mode(cx));
    rig.no_write();
    rig.press("m", cx);
    assert_eq!(rig.shown_view(cx), ViewKind::Month);
}

#[gpui_kit::test]
fn the_x_takes_a_task_out_of_the_plan(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    seed_plan(&rig, cx);
    rig.press("shift-p", cx);
    assert_eq!(rig.plan(cx).len(), 2);
    rig.click("plan-drop-0", cx);
    let left = rig.plan(cx);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].0, "Quarterly report");
    // The rest flows up into the freed time.
    assert_eq!(left[0].1, "Mon 09:00-10:00");
}

#[gpui_kit::test]
fn a_proposal_dragged_elsewhere_stays_and_the_others_flow_around_it(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    seed_plan(&rig, cx);
    rig.press("shift-p", cx);
    let day = monday();
    rig.drag(format!("plan-ghost-0-{day}"), slot_of(day, 9), cx);
    // Dragged to nowhere in particular but the same hour: still a plan.
    let plan = rig.plan(cx);
    assert_eq!(plan.len(), 2);

    // To the afternoon of the same day.
    rig.drag(format!("plan-ghost-0-{day}"), slot_of(day, 15), cx);
    let plan = rig.plan(cx);
    let reply = plan.iter().find(|p| p.0 == "Reply to Priya").unwrap();
    assert!(reply.1.starts_with("Mon 15:"), "{plan:?}");
    let report = plan.iter().find(|p| p.0 == "Quarterly report").unwrap();
    assert_eq!(report.1, "Mon 09:00-10:00", "it flowed into the morning");
    rig.no_write();
    cx.read(|cx| {
        let mode = rig.view.read(cx).plan_mode().unwrap();
        let pinned: Vec<_> = mode.plan.placements.iter().map(|p| p.pinned).collect();
        assert_eq!(pinned.iter().filter(|p| **p).count(), 1);
    });
}

#[gpui_kit::test]
fn tab_walks_the_proposals_and_alt_arrows_and_delete_change_them(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    seed_plan(&rig, cx);
    rig.press("shift-p", cx);
    let cursor = |cx: &mut TestAppContext| {
        cx.read(|cx| rig.view.read(cx).plan_mode().and_then(|mode| mode.cursor))
    };
    assert_eq!(cursor(cx), None);
    rig.press("tab", cx);
    assert_eq!(cursor(cx), Some(0));
    rig.press("tab", cx);
    assert_eq!(cursor(cx), Some(1));
    rig.press("tab", cx);
    assert_eq!(cursor(cx), Some(0), "it wraps around");
    rig.press("shift-tab", cx);
    assert_eq!(cursor(cx), Some(1));

    // The reply, which is first, moves a quarter hour later; the report
    // flows around it, and the keys stay with the reply.
    rig.press("shift-tab", cx);
    rig.press("alt-down", cx);
    let plan = rig.plan(cx);
    assert_eq!(plan[0], ("Reply to Priya".into(), "Mon 09:15-09:45".into()));
    assert_eq!(
        plan[1],
        ("Quarterly report".into(), "Mon 09:50-10:50".into())
    );
    assert_eq!(cursor(cx), Some(0));
    rig.press("alt-up", cx);
    assert_eq!(rig.plan(cx)[0].1, "Mon 09:00-09:30");

    rig.press("delete", cx);
    let plan = rig.plan(cx);
    assert_eq!(plan.len(), 1);
    assert_eq!(plan[0].0, "Quarterly report");
    rig.no_write();
    // Delete is not "delete the selected event" here.
    assert_eq!(rig.shown_view(cx), ViewKind::Week);
}

#[gpui_kit::test]
fn space_takes_or_leaves_the_free_slot_the_keys_are_on(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.set_clock(at(monday(), 8, 30), cx);
    rig.press("f", cx);
    let before = rig.share_text(cx);
    rig.press("tab", cx);
    rig.press("space", cx);
    let after = rig.share_text(cx);
    assert_eq!(after.lines().count(), before.lines().count() - 1);
    assert!(!after.starts_with(&before.lines().next().unwrap().to_owned()));
    rig.press("space", cx);
    assert_eq!(rig.share_text(cx), before);
    // Delete leaves it too.
    rig.press("delete", cx);
    assert_eq!(rig.share_text(cx), after);
}

#[gpui_kit::test]
fn the_plan_can_be_asked_again_for_another_range(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    seed_plan(&rig, cx);
    rig.press("shift-p", cx);
    let days = |cx: &mut TestAppContext| cx.read(|cx| rig.view.read(cx).plan_days().unwrap());
    assert_eq!(days(cx), (monday(), monday()));
    rig.click("plan-next-day", cx);
    assert_eq!(
        days(cx),
        (monday() + TimeDelta::days(1), monday() + TimeDelta::days(1))
    );
    rig.click("plan-week", cx);
    assert_eq!(days(cx), (monday(), monday() + TimeDelta::days(6)));
    assert_eq!(rig.shown_view(cx), ViewKind::Week);
    // The undated task joins when asked.
    assert_eq!(rig.plan(cx).len(), 2);
    rig.click("plan-undated", cx);
    assert_eq!(rig.plan(cx).len(), 3);
}

#[gpui_kit::test]
fn while_a_mode_is_on_the_grids_own_clicks_are_off(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[lunch(clock::now().date_naive())], cx);
    seed_plan(&rig, cx);
    rig.press("shift-p", cx);
    rig.double_click(rig.slot(14), cx);
    assert!(rig.editor(cx).is_none(), "no new event from a double click");
    rig.click(rig.block("lunch"), cx);
    assert_eq!(rig.selected(cx), None, "no selecting events");
    rig.drag(rig.block("lunch"), rig.slot(16), cx);
    rig.no_write();
}

#[gpui_kit::test]
fn opening_the_editor_ends_the_mode(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    seed_plan(&rig, cx);
    rig.press("shift-p", cx);
    assert!(rig.in_mode(cx));
    rig.press("shift-c", cx);
    assert!(rig.editor(cx).is_some());
    assert!(!rig.in_mode(cx));
    rig.press("escape", cx);
    // So does the quick-add card, which draws its own event on the calendar.
    rig.press("shift-p", cx);
    assert!(rig.in_mode(cx));
    rig.press("c", cx);
    assert!(cx.read(|cx| rig.view.read(cx).composer().is_some()));
    assert!(!rig.in_mode(cx));
    rig.no_write();
}

#[gpui_kit::test]
fn the_plan_works_in_a_day_and_from_the_agenda(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Agenda, &[], cx);
    seed_plan(&rig, cx);
    rig.press("shift-p", cx);
    assert!(rig.in_mode(cx));
    assert_eq!(
        rig.shown_view(cx),
        ViewKind::Day,
        "it needs hours to draw on"
    );
    assert_eq!(rig.plan(cx).len(), 2);
    // Switching to a view without hours ends it.
    rig.press("m", cx);
    assert!(!rig.in_mode(cx));
}

// ---- Share free time ----

#[gpui_kit::test]
fn f_lights_free_time_and_enter_copies_what_is_picked(cx: &mut TestAppContext) {
    let rig = Rig::open(
        ViewKind::Week,
        &[event("mtg", "Meeting", (10, 0), (11, 0))],
        cx,
    );
    rig.set_clock(at(monday(), 8, 30), cx);
    rig.press("f", cx);
    assert!(rig.in_mode(cx));
    let text = rig.share_text(cx);
    let day = monday();
    let first_line = format!("{}  09:00–10:00, 11:00–17:30", day.format("%a %-d %b"));
    assert!(text.starts_with(&first_line), "{text}");
    assert!(text.ends_with("(times in GMT)"), "{text}");
    // Five working days.
    assert_eq!(text.lines().count(), 6, "{text}");
    assert!(rig.has("share-card", cx));

    // Taking the afternoon back out.
    rig.click(slot_of(day, 14), cx);
    let text = rig.share_text(cx);
    assert!(
        text.starts_with(&format!("{}  09:00–10:00\n", day.format("%a %-d %b"))),
        "{text}"
    );

    rig.press("enter", cx);
    assert!(!rig.in_mode(cx), "copying ends it");
    assert_eq!(rig.clipboard(cx), text);
}

#[gpui_kit::test]
fn the_minimum_length_hides_short_gaps(cx: &mut TestAppContext) {
    let rig = Rig::open(
        ViewKind::Week,
        &[event("mtg", "Meeting", (9, 30), (10, 30))],
        cx,
    );
    rig.set_clock(at(monday(), 8, 30), cx);
    rig.press("f", cx);
    let day = monday().format("%a %-d %b").to_string();
    assert!(
        rig.share_text(cx)
            .starts_with(&format!("{day}  09:00–09:30, 10:30–17:30"))
    );
    rig.click("share-min-60", cx);
    assert!(
        rig.share_text(cx)
            .starts_with(&format!("{day}  10:30–17:30"))
    );
}

#[gpui_kit::test]
fn a_stretch_drawn_by_hand_is_copied_even_when_shorter_than_the_minimum(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.set_clock(at(monday(), 8, 30), cx);
    rig.press("f", cx);
    let day = monday();
    // Outside working hours, so no free slot touches it.
    let span = crate::free::Span::new(at(day, 19, 0), at(day, 19, 45));
    rig.view.update(cx, |view, _| view.draw_stretch(span));
    rig.click("share-min-60", cx);
    let text = rig.share_text(cx);
    assert!(text.contains("19:00–19:45"), "{text}");
}

#[gpui_kit::test]
fn dragging_on_empty_time_adds_a_stretch_and_a_click_takes_it_away(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.set_clock(at(monday(), 8, 30), cx);
    rig.press("f", cx);
    let day = monday();
    rig.drag(slot_of(day, 18), slot_of(day, 19), cx);
    let text = rig.share_text(cx);
    assert!(text.contains("09:00–17:30, 18:30–19:30"), "{text}");
    rig.click(slot_of(day, 18), cx);
    assert!(
        !rig.share_text(cx).contains("18:30"),
        "a second click removes it"
    );
}

#[gpui_kit::test]
fn the_text_can_be_bullets_and_name_a_second_zone(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.set_clock(at(monday(), 8, 30), cx);
    rig.press("f", cx);
    rig.click("share-style-Bullets", cx);
    assert!(
        rig.share_text(cx).starts_with("• "),
        "{}",
        rig.share_text(cx)
    );
    rig.click("share-zone", cx);
    let text = rig.share_text(cx);
    assert!(text.contains(" (") && text.contains("GMT"), "{text}");
    assert!(text.ends_with(')'), "{text}");
    // Five zones to go through, then none again.
    for _ in 0..5 {
        rig.click("share-zone", cx);
    }
    assert!(rig.share_text(cx).ends_with("(times in GMT)"));
}

#[gpui_kit::test]
fn moving_to_another_week_lights_its_free_time_without_picking_it(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.set_clock(at(monday(), 8, 30), cx);
    rig.press("f", cx);
    let slots = |cx: &mut TestAppContext| {
        cx.read(|cx| {
            let mode = rig.view.read(cx).share_mode().unwrap();
            (
                mode.slots.len(),
                mode.slots.iter().filter(|slot| slot.picked).count(),
            )
        })
    };
    let (all, picked) = slots(cx);
    assert_eq!((all, picked), (5, 5));
    let text = rig.share_text(cx);
    rig.press("n", cx);
    assert_eq!(
        slots(cx),
        (10, 5),
        "the next week's slots are there, not taken"
    );
    assert_eq!(rig.share_text(cx), text);
    // Clicking one takes it.
    rig.click(slot_of(monday() + TimeDelta::days(7), 11), cx);
    assert_eq!(slots(cx), (10, 6));
}

#[gpui_kit::test]
fn escape_leaves_share_without_copying(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.set_clock(at(monday(), 8, 30), cx);
    rig.press("f", cx);
    rig.press("escape", cx);
    assert!(!rig.in_mode(cx));
    assert_eq!(rig.clipboard(cx), "");
    // Another mode replaces this one.
    seed_plan(&rig, cx);
    rig.press("f", cx);
    rig.press("shift-p", cx);
    assert!(cx.read(|cx| matches!(rig.view.read(cx).planner.mode, Mode::Plan(_))));
}

#[gpui_kit::test]
fn next_five_working_days_reaches_past_the_shown_week(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    // Thursday of the shown week, after hours there: Friday and on.
    rig.set_clock(at(monday() + TimeDelta::days(3), 20, 0), cx);
    rig.press("f", cx);
    rig.click("share-five", cx);
    let text = rig.share_text(cx);
    let days: Vec<_> = text
        .lines()
        .filter(|l| !l.starts_with('('))
        .map(|l| l[..3].to_owned())
        .collect();
    assert_eq!(days, ["Fri", "Mon", "Tue", "Wed", "Thu"], "{text}");
}

#[test]
fn the_contexts_of_a_mode_are_the_usual_ones_and_the_mode() {
    assert_eq!(
        MAIN_IN_MODE,
        format!("{} {MODE_CONTEXT}", crate::keys::CONTEXT)
    );
    assert_eq!(
        GRID_IN_MODE,
        format!("{} {MODE_CONTEXT}", crate::keys::GRID_CONTEXT)
    );
}

#[test]
fn a_drawn_stretch_covers_at_least_the_step_it_began_in() {
    use crate::ui::planner::drawn_range;
    let time = |h: u32, m: u32| monday().and_hms_opt(h, m, 0).unwrap();
    let start = time(9, 30);
    assert_eq!(drawn_range(start, start), (start, time(9, 45)));
    assert_eq!(drawn_range(start, time(10, 30)), (start, time(10, 30)));
    // Dragging upwards keeps the step the press was in.
    assert_eq!(drawn_range(start, time(9, 0)), (time(9, 0), time(9, 45)));
}
