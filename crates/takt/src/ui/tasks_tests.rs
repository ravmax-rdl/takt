//! The tasks panel and the task chips driven through a headless window:
//! keys, clicks and typing in, the write sent to sync out.

use chrono::{NaiveDate, TimeDelta};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Entity, Point, SharedString, TestAppContext,
    WindowBounds, WindowOptions, px, size,
};
use serde_json::{Value, json};
use takt_google::model::{Item, TaskFields, TaskListFields};
use takt_sync::{Command, SyncEvent, TaskOp, TaskWriteRequest, WriteError, WriteOutcome};

use crate::clock;
use crate::config::ViewSettings;
use crate::tasks::TaskRef;
use crate::ui::detail_panel::DetailContent;
use crate::ui::main_view::MainView;
use crate::ui::tasks_panel::TasksPanel;
use crate::view::ViewKind;

struct Rig {
    _dir: tempfile::TempDir,
    db: std::path::PathBuf,
    window: AnyWindowHandle,
    view: Entity<MainView>,
    commands: async_channel::Receiver<Command>,
    today: NaiveDate,
}

fn task(value: Value) -> Item<TaskFields> {
    Item::from_value(value).unwrap()
}

fn due(date: NaiveDate) -> String {
    format!("{date}T00:00:00.000Z")
}

fn tref(list: &str, id: &str) -> TaskRef {
    TaskRef {
        account_id: if list == "L3" { "acc2" } else { "acc" }.into(),
        list_id: list.into(),
        task_id: id.into(),
    }
}

fn position(n: u32) -> String {
    format!("{n:020}")
}

impl Rig {
    /// Two accounts. "acc" has the list "Home" (L1) with `plan` (due today),
    /// its subtasks `book` and `pack`, `rent` (due four days ago, overdue),
    /// `later`, and a completed `done`; and an empty list "Errands" (L2).
    /// "acc2" has "Work" (L3) with `report`.
    fn open(view: ViewKind, cx: &mut TestAppContext) -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("takt.sqlite3");
        let today = clock::now().date_naive();
        {
            let mut store = takt_store::Store::open(&db).unwrap();
            store.upsert_account("acc", "me@example.com").unwrap();
            store.upsert_account("acc2", "work@example.com").unwrap();
            let lists = |ids: &[(&str, &str)]| -> Vec<Item<TaskListFields>> {
                ids.iter()
                    .map(|(id, title)| Item::from_value(json!({"id": id, "title": title})).unwrap())
                    .collect()
            };
            store
                .apply_task_lists("acc", &lists(&[("L1", "Home"), ("L2", "Errands")]))
                .unwrap();
            store
                .apply_task_lists("acc2", &lists(&[("L3", "Work")]))
                .unwrap();
            let p = position;
            store
                .apply_tasks_page(
                    "acc",
                    "L1",
                    &[
                        task(
                            json!({"id": "plan", "title": "Plan trip", "status": "needsAction",
                            "due": due(today), "position": p(1), "notes": "Check the dates"}),
                        ),
                        task(
                            json!({"id": "book", "title": "Book hotel", "status": "needsAction",
                            "parent": "plan", "position": p(1)}),
                        ),
                        task(
                            json!({"id": "pack", "title": "Pack bags", "status": "needsAction",
                            "parent": "plan", "position": p(2)}),
                        ),
                        task(
                            json!({"id": "rent", "title": "Pay rent", "status": "needsAction",
                            "due": due(today - TimeDelta::days(4)), "position": p(2)}),
                        ),
                        task(
                            json!({"id": "later", "title": "Call Sam", "status": "needsAction",
                            "position": p(3)}),
                        ),
                        task(
                            json!({"id": "done", "title": "Old chore", "status": "completed",
                            "completed": "2026-12-20T10:00:00.000Z", "position": p(4)}),
                        ),
                    ],
                    None,
                )
                .unwrap();
            store
                .apply_tasks_page(
                    "acc2",
                    "L3",
                    &[task(json!({"id": "report", "title": "Write report",
                        "status": "needsAction", "position": p(1)}))],
                    None,
                )
                .unwrap();
        }
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::keys::bind(cx);
        });
        let (commands, commands_rx) = async_channel::unbounded();
        let (_events_tx, events_rx) = async_channel::unbounded();
        let path = db.clone();
        let (window, main) = cx.update(|cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(1500.), px(1200.)),
                })),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                let settings = ViewSettings {
                    default_view: view,
                    time_zone: Some(chrono_tz::UTC),
                    ..ViewSettings::default()
                };
                cx.new(|cx| MainView::new(path, settings, commands, events_rx, window, cx))
            })
            .unwrap()
        });
        cx.run_until_parked();
        let rig = Rig {
            _dir: dir,
            db,
            window,
            view: main,
            commands: commands_rx,
            today,
        };
        rig.frame(cx);
        while rig.commands.try_recv().is_ok() {}
        rig
    }

    fn frame(&self, cx: &mut TestAppContext) {
        cx.update_window(self.window, |_, window, cx| window.render_frame(cx))
            .unwrap();
        cx.run_until_parked();
        cx.update_window(self.window, |_, window, cx| window.render_frame(cx))
            .unwrap();
    }

    fn act(
        &self,
        cx: &mut TestAppContext,
        f: impl FnOnce(&mut gpui_kit::Window, &mut gpui_kit::App),
    ) {
        cx.update_window(self.window, |_, window, cx| f(window, cx))
            .unwrap();
        cx.run_until_parked();
        self.frame(cx);
    }

    fn click(&self, id: impl Into<String>, cx: &mut TestAppContext) {
        let id = SharedString::from(id.into());
        self.act(cx, |window, cx| window.click(id, cx));
    }

    fn press(&self, key: &str, cx: &mut TestAppContext) {
        self.act(cx, |window, cx| window.press(key, cx));
    }

    fn input(&self, text: &str, cx: &mut TestAppContext) {
        self.act(cx, |window, cx| window.input(text, cx));
    }

    fn exists(&self, id: &str, cx: &mut TestAppContext) -> bool {
        let id = SharedString::from(id.to_owned());
        cx.update_window(self.window, |_, window, _| window.try_find(id).is_some())
            .unwrap()
    }

    fn panel(&self, cx: &mut TestAppContext) -> Entity<TasksPanel> {
        cx.read(|cx| self.view.read(cx).tasks_panel().clone())
    }

    fn open_panel(&self, cx: &mut TestAppContext) {
        self.press("g", cx);
        assert!(cx.read(|cx| self.view.read(cx).tasks_open()));
    }

    fn selected(&self, cx: &mut TestAppContext) -> Option<TaskRef> {
        let panel = self.panel(cx);
        cx.read(|cx| panel.read(cx).selected().cloned())
    }

    fn error(&self, cx: &mut TestAppContext) -> Option<String> {
        let panel = self.panel(cx);
        cx.read(|cx| panel.read(cx).error.clone())
    }

    fn set_add(&self, title: &str, date: &str, cx: &mut TestAppContext) {
        let panel = self.panel(cx);
        self.act(cx, |window, cx| {
            let (t, d) = {
                let p = panel.read(cx);
                (p.add_title.clone(), p.add_due.clone())
            };
            t.update(cx, |i, cx| i.set_value(title, window, cx));
            d.update(cx, |i, cx| i.set_value(date, window, cx));
        });
    }

    fn typed(&self, cx: &mut TestAppContext) -> (String, String) {
        let panel = self.panel(cx);
        cx.read(|cx| {
            let p = panel.read(cx);
            (
                p.add_title.read(cx).value().to_string(),
                p.add_due.read(cx).value().to_string(),
            )
        })
    }

    /// Replaces the edit form's title and date.
    fn set_edit(&self, title: &str, date: &str, cx: &mut TestAppContext) {
        let panel = self.panel(cx);
        self.act(cx, |window, cx| {
            let (t, d) = {
                let p = panel.read(cx);
                let form = p.edit.as_ref().expect("the edit form is open");
                (form.title.clone(), form.due.clone())
            };
            t.update(cx, |i, cx| i.set_value(title, window, cx));
            d.update(cx, |i, cx| i.set_value(date, window, cx));
        });
    }

    fn editing(&self, cx: &mut TestAppContext) -> bool {
        let panel = self.panel(cx);
        cx.read(|cx| panel.read(cx).is_editing())
    }

    /// The one task write sent since the last call.
    fn write(&self) -> TaskWriteRequest {
        match self.commands.try_recv() {
            Ok(Command::WriteTask(request)) => *request,
            other => panic!("expected a task write, got {other:?}"),
        }
    }

    fn no_write(&self) {
        assert!(self.commands.try_recv().is_err(), "nothing is sent");
    }

    /// What sync does after Google accepts a write: store the task, say what
    /// changed, then answer.
    fn accept(&self, request: &TaskWriteRequest, task_json: Value, cx: &mut TestAppContext) {
        let id = task_json["id"].as_str().unwrap().to_owned();
        let changes = takt_store::Store::open(&self.db)
            .unwrap()
            .apply_task(&request.account_id, &request.list_id, &task(task_json))
            .unwrap();
        self.answer(
            request.id,
            Some(changes),
            Ok(WriteOutcome {
                calendar_id: request.list_id.clone(),
                event_id: id,
            }),
            cx,
        );
    }

    fn answer(
        &self,
        id: u64,
        changes: Option<takt_store::ChangeSet>,
        result: Result<WriteOutcome, WriteError>,
        cx: &mut TestAppContext,
    ) {
        let model = cx.read(|cx| self.view.read(cx).model().clone());
        model.update(cx, |model, cx| {
            if let Some(changes) = changes {
                model.handle_sync_event(
                    SyncEvent::Changed {
                        account_id: "acc".into(),
                        changes,
                    },
                    cx,
                );
            }
            model.handle_sync_event(SyncEvent::WriteDone { id, result }, cx);
        });
        cx.run_until_parked();
        self.frame(cx);
    }

    fn fail(&self, id: u64, error: WriteError, cx: &mut TestAppContext) {
        self.answer(id, None, Err(error), cx);
    }

    /// Task ID, depth and whether it is completed, in panel order.
    fn rows(&self, list: &str, cx: &mut TestAppContext) -> Vec<(String, usize, bool)> {
        let panel = self.panel(cx);
        cx.read(|cx| {
            panel
                .read(cx)
                .lists
                .iter()
                .find(|l| l.list_id == list)
                .map(|l| {
                    l.open
                        .iter()
                        .chain(&l.done)
                        .map(|t| (t.task.task_id.clone(), t.depth, t.done))
                        .collect()
                })
                .unwrap_or_default()
        })
    }

    fn select(&self, list: &str, id: &str, cx: &mut TestAppContext) {
        self.click(format!("task-row-{list}-{id}"), cx);
        assert_eq!(self.selected(cx), Some(tref(list, id)));
    }
}

fn update_parts(request: &TaskWriteRequest) -> (&str, &Value) {
    match &request.op {
        TaskOp::Update { task_id, patch } => (task_id, patch),
        other => panic!("expected an update, got {other:?}"),
    }
}

fn move_parts(request: &TaskWriteRequest) -> (&str, Option<&str>, Option<&str>) {
    match &request.op {
        TaskOp::Move {
            task_id,
            parent,
            previous,
        } => (task_id, parent.as_deref(), previous.as_deref()),
        other => panic!("expected a move, got {other:?}"),
    }
}

// ---- The panel ----

#[gpui_kit::test]
fn g_toggles_the_panel_which_groups_tasks_by_list_across_accounts(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, cx);
    assert!(!rig.exists("tasks-panel", cx), "hidden at first");
    rig.open_panel(cx);
    assert!(rig.exists("tasks-panel", cx));
    for id in ["tasks-list-L1", "tasks-list-L2", "tasks-list-L3"] {
        assert!(rig.exists(id, cx), "{id}");
    }
    assert!(rig.exists("task-row-L1-plan", cx));
    assert!(rig.exists("task-row-L3-report", cx));
    assert_eq!(
        rig.rows("L1", cx),
        [
            ("plan".to_owned(), 0, false),
            ("book".to_owned(), 1, false),
            ("pack".to_owned(), 1, false),
            ("rent".to_owned(), 0, false),
            ("later".to_owned(), 0, false),
            ("done".to_owned(), 0, true),
        ],
        "subtasks follow their parent; completed ones come last"
    );
    // The panel's own `g` closes it, and the main view's opens it again.
    rig.press("g", cx);
    assert!(!rig.exists("tasks-panel", cx));
    rig.press("g", cx);
    assert!(rig.exists("tasks-panel", cx));
    rig.press("escape", cx);
    assert!(!rig.exists("tasks-panel", cx), "escape closes it too");
}

#[gpui_kit::test]
fn the_panel_can_be_toggled_from_code(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, cx);
    let view = rig.view.clone();
    rig.act(cx, |window, cx| {
        view.update(cx, |view, cx| view.toggle_tasks(window, cx))
    });
    assert!(rig.exists("tasks-panel", cx));
    rig.act(cx, |window, cx| {
        view.update(cx, |view, cx| view.toggle_tasks(window, cx))
    });
    assert!(!rig.exists("tasks-panel", cx));
}

#[gpui_kit::test]
fn the_completed_section_is_collapsed_until_opened(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, cx);
    rig.open_panel(cx);
    assert!(!rig.exists("task-row-L1-done", cx));
    assert!(rig.exists("tasks-done-L1", cx));
    rig.click("tasks-done-L1", cx);
    assert!(rig.exists("task-row-L1-done", cx));
    rig.click("tasks-done-L1", cx);
    assert!(!rig.exists("task-row-L1-done", cx));
}

// ---- Adding ----

#[gpui_kit::test]
fn adding_a_task_sends_the_title_and_the_typed_date_and_clears_on_success(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, cx);
    rig.open_panel(cx);
    rig.set_add("Buy stamps", "tomorrow", cx);
    rig.click("task-add", cx);
    let request = rig.write();
    assert_eq!(
        (request.account_id.as_str(), request.list_id.as_str()),
        ("acc", "L2"),
        "the first list, by title, is the default"
    );
    let TaskOp::Create {
        body,
        parent,
        previous,
    } = &request.op
    else {
        panic!("a new task is created")
    };
    assert_eq!(body["title"], "Buy stamps");
    assert_eq!(body["due"], due(rig.today + TimeDelta::days(1)));
    assert_eq!((parent, previous), (&None, &None));
    assert_eq!(rig.typed(cx).0, "Buy stamps", "kept until Google answers");

    rig.accept(
        &request,
        json!({"id": "stamps", "title": "Buy stamps", "status": "needsAction", "position": "0"}),
        cx,
    );
    assert_eq!(rig.typed(cx), (String::new(), String::new()));
    assert!(rig.exists("task-row-L2-stamps", cx));
    assert_eq!(rig.selected(cx), Some(tref("L2", "stamps")));
}

#[gpui_kit::test]
fn a_task_is_added_from_the_keyboard(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, cx);
    rig.open_panel(cx);
    rig.press("a", cx);
    rig.input("Call Sam back", cx);
    rig.press("enter", cx);
    let request = rig.write();
    let TaskOp::Create { body, .. } = &request.op else {
        panic!("create")
    };
    assert_eq!(body["title"], "Call Sam back");
    assert!(body.get("due").is_none());
}

#[gpui_kit::test]
fn the_list_button_chooses_where_a_task_goes(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, cx);
    rig.open_panel(cx);
    rig.click("task-add-list", cx);
    rig.set_add("Fix the tap", "", cx);
    rig.click("task-add", cx);
    let first = rig.write();
    assert_eq!(first.list_id, "L1");
    // A task is not sent again while its first send is unanswered.
    rig.fail(first.id, WriteError::Offline, cx);
    // Lists of every account are offered, in turn.
    rig.click("task-add-list", cx);
    rig.click("task-add", cx);
    let request = rig.write();
    assert_eq!(
        (request.account_id.as_str(), request.list_id.as_str()),
        ("acc2", "L3")
    );
}

#[gpui_kit::test]
fn a_failed_add_keeps_what_was_typed_and_says_why(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, cx);
    rig.open_panel(cx);
    rig.set_add("Buy stamps", "fri", cx);
    rig.click("task-add", cx);
    let request = rig.write();
    rig.fail(request.id, WriteError::Offline, cx);
    assert_eq!(rig.typed(cx), ("Buy stamps".into(), "fri".into()));
    assert!(rig.error(cx).unwrap().contains("no connection"));
    assert!(rig.exists("tasks-error", cx));
    assert!(!rig.exists("task-row-L2-stamps", cx));

    // Trying again sends the same task.
    rig.click("task-add", cx);
    let again = rig.write();
    let TaskOp::Create { body, .. } = &again.op else {
        panic!("create")
    };
    assert_eq!(body["title"], "Buy stamps");
}

#[gpui_kit::test]
fn a_date_that_cannot_be_read_sends_nothing(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, cx);
    rig.open_panel(cx);
    rig.set_add("Buy stamps", "someday", cx);
    rig.click("task-add", cx);
    rig.no_write();
    assert!(rig.error(cx).unwrap().contains("not a date"));
    // An empty title is not a task either.
    rig.set_add("  ", "", cx);
    rig.click("task-add", cx);
    rig.no_write();
}

// ---- Completing ----

#[gpui_kit::test]
fn the_checkbox_completes_and_uncompletes_a_task(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, cx);
    rig.open_panel(cx);
    rig.click("task-check-L1-later", cx);
    let request = rig.write();
    let (id, patch) = update_parts(&request);
    assert_eq!(id, "later");
    assert_eq!(patch, &json!({"status": "completed"}));
    rig.accept(
        &request,
        json!({"id": "later", "title": "Call Sam", "status": "completed",
               "completed": "2026-12-23T09:00:00.000Z", "position": position(3)}),
        cx,
    );
    assert!(rig.rows("L1", cx).contains(&("later".to_owned(), 0, true)));

    // It is in the collapsed completed section now; opening it shows it.
    assert!(!rig.exists("task-row-L1-later", cx));
    rig.click("tasks-done-L1", cx);
    rig.click("task-check-L1-later", cx);
    let request = rig.write();
    let (_, patch) = update_parts(&request);
    assert_eq!(
        patch,
        &json!({"status": "needsAction", "completed": null}),
        "un-completing also clears the completion time"
    );
}

#[gpui_kit::test]
fn a_refused_completion_is_reported(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, cx);
    rig.open_panel(cx);
    rig.click("task-check-L1-later", cx);
    let request = rig.write();
    rig.fail(
        request.id,
        WriteError::Rejected("Google says no".into()),
        cx,
    );
    let error = rig.error(cx).unwrap();
    assert!(error.contains("Google says no"), "{error}");
    assert!(
        rig.rows("L1", cx).contains(&("later".to_owned(), 0, false)),
        "the task is still open"
    );
}

#[gpui_kit::test]
fn space_completes_the_selected_task_and_j_and_k_move_the_selection(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, cx);
    rig.open_panel(cx);
    rig.press("j", cx);
    assert_eq!(rig.selected(cx), Some(tref("L1", "plan")));
    rig.press("j", cx);
    assert_eq!(rig.selected(cx), Some(tref("L1", "book")));
    rig.press("k", cx);
    assert_eq!(rig.selected(cx), Some(tref("L1", "plan")));
    rig.press("space", cx);
    let request = rig.write();
    assert_eq!(update_parts(&request).0, "plan");
}

// ---- Editing and deleting ----

#[gpui_kit::test]
fn editing_a_task_sends_only_what_changed(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, cx);
    rig.open_panel(cx);
    rig.select("L1", "plan", cx);
    rig.click("task-edit-L1-plan", cx);
    assert!(rig.editing(cx));
    assert!(rig.exists("task-edit-form", cx));

    rig.set_edit("Plan the trip", &crate::entry::format_date(rig.today), cx);
    rig.click("task-edit-save", cx);
    let request = rig.write();
    let (id, patch) = update_parts(&request);
    assert_eq!(id, "plan");
    assert_eq!(patch, &json!({"title": "Plan the trip"}));
    assert!(rig.editing(cx), "the form waits for the answer");

    rig.accept(
        &request,
        json!({"id": "plan", "title": "Plan the trip", "status": "needsAction",
               "due": due(rig.today), "position": position(1), "notes": "Check the dates"}),
        cx,
    );
    assert!(!rig.editing(cx));
    assert_eq!(rig.rows("L1", cx)[0].0, "plan");
}

#[gpui_kit::test]
fn clearing_the_date_sends_a_null_and_an_unchanged_edit_sends_nothing(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, cx);
    rig.open_panel(cx);
    rig.select("L1", "plan", cx);
    rig.click("task-edit-L1-plan", cx);
    rig.click("task-edit-save", cx);
    rig.no_write();
    assert!(!rig.editing(cx), "nothing changed, so the form closes");

    rig.click("task-edit-L1-plan", cx);
    rig.set_edit("Plan trip", "", cx);
    rig.click("task-edit-save", cx);
    let request = rig.write();
    assert_eq!(update_parts(&request).1, &json!({"due": null}));
}

#[gpui_kit::test]
fn a_failed_edit_keeps_the_form_open(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, cx);
    rig.open_panel(cx);
    rig.select("L1", "plan", cx);
    rig.click("task-edit-L1-plan", cx);
    rig.set_edit("Plan the trip", "someday", cx);
    rig.click("task-edit-save", cx);
    rig.no_write();
    assert!(rig.error(cx).unwrap().contains("not a date"));

    rig.set_edit("Plan the trip", "", cx);
    rig.click("task-edit-save", cx);
    let request = rig.write();
    rig.fail(request.id, WriteError::Offline, cx);
    assert!(rig.editing(cx), "what was typed is still there");
    assert!(rig.error(cx).unwrap().contains("no connection"));
}

#[gpui_kit::test]
fn deleting_asks_first_and_then_sends_the_delete(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, cx);
    rig.open_panel(cx);
    rig.select("L1", "later", cx);
    rig.click("task-delete-L1-later", cx);
    rig.no_write();
    rig.click("task-delete-L1-later", cx);
    let request = rig.write();
    assert_eq!(
        request.op,
        TaskOp::Delete {
            task_id: "later".into()
        }
    );
    let changes = takt_store::Store::open(&rig.db)
        .unwrap()
        .mark_task_deleted("acc", "L1", "later")
        .unwrap();
    rig.answer(
        request.id,
        Some(changes),
        Ok(WriteOutcome {
            calendar_id: "L1".into(),
            event_id: "later".into(),
        }),
        cx,
    );
    assert!(!rig.exists("task-row-L1-later", cx));
    assert_eq!(rig.selected(cx), None);
}

#[gpui_kit::test]
fn the_delete_key_needs_a_second_press(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, cx);
    rig.open_panel(cx);
    rig.select("L1", "later", cx);
    rig.press("delete", cx);
    rig.no_write();
    rig.press("delete", cx);
    assert!(matches!(rig.write().op, TaskOp::Delete { .. }));
}

// ---- Subtasks and reordering ----

#[gpui_kit::test]
fn a_subtask_is_added_after_the_parents_last_subtask(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, cx);
    rig.open_panel(cx);
    rig.select("L1", "plan", cx);
    rig.click("task-subtask-L1-plan", cx);
    rig.set_add("Print tickets", "", cx);
    rig.click("task-add", cx);
    let request = rig.write();
    let TaskOp::Create {
        body,
        parent,
        previous,
    } = &request.op
    else {
        panic!("create")
    };
    assert_eq!(body["title"], "Print tickets");
    assert_eq!(parent.as_deref(), Some("plan"));
    assert_eq!(previous.as_deref(), Some("pack"));
    assert_eq!(request.list_id, "L1");
}

#[gpui_kit::test]
fn the_buttons_move_a_task_through_tasks_move(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, cx);
    rig.open_panel(cx);

    // `later` goes up past `rent`: after `plan`.
    rig.select("L1", "later", cx);
    assert!(!rig.exists("task-down-L1-later", cx), "it is the last");
    rig.click("task-up-L1-later", cx);
    assert_eq!(move_parts(&rig.write()), ("later", None, Some("plan")));

    // `rent` becomes a subtask of `plan`, after its last one.
    rig.select("L1", "rent", cx);
    rig.click("task-indent-L1-rent", cx);
    assert_eq!(
        move_parts(&rig.write()),
        ("rent", Some("plan"), Some("pack"))
    );

    // `book` becomes a task again, right after `plan`.
    rig.select("L1", "book", cx);
    assert!(!rig.exists("task-up-L1-book", cx), "the first subtask");
    rig.click("task-outdent-L1-book", cx);
    assert_eq!(move_parts(&rig.write()), ("book", None, Some("plan")));

    // `book` goes down among the subtasks.
    rig.select("L1", "book", cx);
    rig.click("task-down-L1-book", cx);
    assert_eq!(
        move_parts(&rig.write()),
        ("book", Some("plan"), Some("pack"))
    );
}

#[gpui_kit::test]
fn the_move_keys_reorder_the_selected_task(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, cx);
    rig.open_panel(cx);
    rig.select("L1", "rent", cx);
    rig.press("alt-up", cx);
    assert_eq!(move_parts(&rig.write()), ("rent", None, None));
    rig.press("alt-down", cx);
    assert_eq!(move_parts(&rig.write()), ("rent", None, Some("later")));
    rig.press("tab", cx);
    assert_eq!(
        move_parts(&rig.write()),
        ("rent", Some("plan"), Some("pack"))
    );
    rig.select("L1", "pack", cx);
    rig.press("shift-tab", cx);
    assert_eq!(move_parts(&rig.write()), ("pack", None, Some("plan")));
}

#[gpui_kit::test]
fn a_move_that_is_not_possible_sends_nothing(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, cx);
    rig.open_panel(cx);
    rig.select("L1", "plan", cx);
    rig.press("alt-up", cx);
    rig.press("shift-tab", cx);
    // `plan` has subtasks of its own and nothing above it.
    rig.press("tab", cx);
    rig.no_write();
}

// ---- Dated tasks on the grids ----

fn chip_id(rig: &Rig, task: &str, day: NaiveDate) -> String {
    let _ = rig;
    format!("task-acc-L1-{task}-{day}")
}

#[gpui_kit::test]
fn a_dated_task_is_a_chip_in_the_week_strip_and_its_checkbox_completes_it(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, cx);
    assert!(rig.exists("task-strip", cx));
    // The strip has exactly the height kept for it, up to the line below.
    let (strip, hours) = cx
        .update_window(rig.window, |_, window, _| {
            (
                window.find("task-strip").bounds(),
                window.find("time-grid").bounds(),
            )
        })
        .unwrap();
    assert_eq!(strip.bottom() + px(1.), hours.top());
    assert!(rig.exists(&chip_id(&rig, "plan", rig.today), cx));
    assert!(
        !rig.exists(&format!("task-acc-L1-later-{}", rig.today), cx),
        "an undated task is not on the grid"
    );
    rig.click(format!("task-check-acc-L1-plan-{}", rig.today), cx);
    let request = rig.write();
    let (id, patch) = update_parts(&request);
    assert_eq!(id, "plan");
    assert_eq!(patch, &json!({"status": "completed"}));
    // The panel did not need to be open for the write to go out.
    assert!(!rig.exists("tasks-panel", cx));
}

#[gpui_kit::test]
fn a_completed_task_stays_on_the_grid_checked(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Day, cx);
    let request = {
        rig.click(format!("task-check-acc-L1-plan-{}", rig.today), cx);
        rig.write()
    };
    rig.accept(
        &request,
        json!({"id": "plan", "title": "Plan trip", "status": "completed",
               "completed": "2026-12-23T09:00:00.000Z", "due": due(rig.today),
               "position": position(1)}),
        cx,
    );
    assert!(rig.exists(&chip_id(&rig, "plan", rig.today), cx));
    // Un-completing sends the other patch.
    rig.click(format!("task-check-acc-L1-plan-{}", rig.today), cx);
    assert_eq!(
        update_parts(&rig.write()).1,
        &json!({"status": "needsAction", "completed": null})
    );
}

#[gpui_kit::test]
fn a_dated_task_is_a_chip_in_its_month_cell(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Month, cx);
    assert!(rig.exists(&chip_id(&rig, "plan", rig.today), cx));
    rig.click(format!("task-check-acc-L1-plan-{}", rig.today), cx);
    assert_eq!(update_parts(&rig.write()).0, "plan");
}

#[gpui_kit::test]
fn clicking_a_chip_opens_the_tasks_details(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, cx);
    rig.click(chip_id(&rig, "plan", rig.today), cx);
    let view = rig.view.clone();
    let title = cx.read(|cx| match &view.read(cx).detail {
        Some(DetailContent::Task { title, .. }) => Some(title.clone()),
        _ => None,
    });
    assert_eq!(title.as_deref(), Some("Plan trip"));
}

#[gpui_kit::test]
fn a_task_change_from_sync_reaches_the_grid_and_the_panel(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, cx);
    rig.open_panel(cx);
    let tomorrow = rig.today + TimeDelta::days(1);
    let item = task(
        json!({"id": "new", "title": "From Google", "status": "needsAction",
        "due": due(tomorrow), "position": position(9)}),
    );
    let changes = takt_store::Store::open(&rig.db)
        .unwrap()
        .apply_task("acc", "L1", &item)
        .unwrap();
    rig.answer(u64::MAX, Some(changes), Err(WriteError::Gone), cx);
    assert!(rig.exists("task-row-L1-new", cx));
    assert!(rig.exists(&chip_id(&rig, "new", tomorrow), cx));
}

#[gpui_kit::test]
fn pressing_add_twice_before_the_answer_sends_one_task(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, cx);
    rig.open_panel(cx);
    rig.set_add("Buy stamps", "", cx);
    rig.click("task-add", cx);
    rig.click("task-add", cx);
    let request = rig.write();
    rig.no_write();

    // Once answered, the next task can be added.
    rig.fail(request.id, WriteError::Offline, cx);
    rig.click("task-add", cx);
    rig.write();
}

#[gpui_kit::test]
fn saving_an_edit_twice_before_the_answer_sends_one_change(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, cx);
    rig.open_panel(cx);
    rig.select("L1", "later", cx);
    rig.click("task-edit-L1-later", cx);
    rig.set_edit("Call Sam back", "", cx);
    rig.click("task-edit-save", cx);
    rig.click("task-edit-save", cx);
    rig.write();
    rig.no_write();
}

#[gpui_kit::test]
fn a_late_answer_does_not_close_the_form_of_another_task(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, cx);
    rig.open_panel(cx);
    rig.select("L1", "later", cx);
    rig.click("task-edit-L1-later", cx);
    rig.set_edit("Call Sam back", "", cx);
    rig.click("task-edit-save", cx);
    let request = rig.write();
    // The form is dropped while the answer is on its way; another opens.
    rig.click("task-edit-cancel", cx);
    rig.select("L1", "rent", cx);
    rig.click("task-edit-L1-rent", cx);
    assert!(rig.editing(cx));

    rig.accept(&request, json!({"id": "later", "title": "Call Sam back", "status": "needsAction", "position": position(3)}), cx);
    assert!(rig.editing(cx), "the form of the other task stays");
}

/// The panel is drawn from its last frame until something in it changes. The
/// other tests refresh the whole window, which would hide a missed change.
#[gpui_kit::test]
fn the_panel_shows_a_change_without_a_refresh_of_the_window(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, cx);
    rig.open_panel(cx);
    let draw = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.update_window(rig.window, |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
    };
    draw(cx);
    assert!(rig.exists("task-row-L1-plan", cx));
    assert!(!rig.exists("task-row-L1-milk", cx));

    // A task that sync brought.
    let changes = takt_store::Store::open(&rig.db)
        .unwrap()
        .apply_task(
            "acc",
            "L1",
            &task(
                json!({"id": "milk", "title": "Buy milk", "status": "needsAction",
                "position": position(9)}),
            ),
        )
        .unwrap();
    let model = cx.read(|cx| rig.view.read(cx).model().clone());
    model.update(cx, |model, cx| {
        let account_id = "acc".into();
        model.handle_sync_event(
            SyncEvent::Changed {
                account_id,
                changes,
            },
            cx,
        )
    });
    draw(cx);
    assert!(rig.exists("task-row-L1-milk", cx));

    // Something done in the panel itself.
    let panel = rig.panel(cx);
    cx.update_window(rig.window, |_, window, cx| {
        panel.update(cx, |panel, cx| {
            panel.start_edit(tref("L1", "milk"), window, cx)
        })
    })
    .unwrap();
    draw(cx);
    assert!(rig.exists("task-edit-form", cx));
    assert!(!rig.exists("task-row-L1-milk", cx));
}
