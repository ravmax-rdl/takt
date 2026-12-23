//! The tasks side panel: every task list of every account, with adding,
//! completing, editing, deleting and reordering. It reads the cache and
//! sends `Command::WriteTask`; it never writes the cache itself.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use async_channel::Sender;
use chrono::Utc;
use chrono_tz::Tz;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use takt_store::Store;
use takt_sync::{Command, TaskOp, TaskWriteRequest, WriteError, WriteOutcome};

use crate::tasks::{
    PanelList, PanelTask, Place, Shift, TaskRef, build_panel, completion_patch, create_body,
    edit_patch, read_due,
};

/// Width of the panel.
pub const PANEL_WIDTH: f32 = 340.;
/// Task writes use ids from here up, so they never meet an event write's id.
pub const TASK_WRITE_BASE: u64 = 1 << 40;

/// Key context of the panel. It is beside the main view's context, not
/// inside it, so its inputs do not trigger the single-letter keys.
pub const TASKS_CONTEXT: &str = "Tasks";
/// Key context of the list of tasks, inside [`TASKS_CONTEXT`] but not around
/// the inputs: its single-letter keys never fire while typing.
pub const TASKS_LIST_CONTEXT: &str = "TasksList";

gpui_kit::actions!(
    takt_tasks,
    [
        ToggleTasks,
        TasksClose,
        TasksNext,
        TasksPrevious,
        TasksToggleDone,
        TasksEdit,
        TasksDelete,
        TasksMoveUp,
        TasksMoveDown,
        TasksIndent,
        TasksOutdent,
        TasksAdd,
    ]
);

pub fn bind(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("g", ToggleTasks, Some(crate::keys::CONTEXT)),
        KeyBinding::new("g", ToggleTasks, Some(TASKS_LIST_CONTEXT)),
        KeyBinding::new("escape", TasksClose, Some(TASKS_CONTEXT)),
        KeyBinding::new("down", TasksNext, Some(TASKS_LIST_CONTEXT)),
        KeyBinding::new("j", TasksNext, Some(TASKS_LIST_CONTEXT)),
        KeyBinding::new("up", TasksPrevious, Some(TASKS_LIST_CONTEXT)),
        KeyBinding::new("k", TasksPrevious, Some(TASKS_LIST_CONTEXT)),
        KeyBinding::new("space", TasksToggleDone, Some(TASKS_LIST_CONTEXT)),
        KeyBinding::new("x", TasksToggleDone, Some(TASKS_LIST_CONTEXT)),
        KeyBinding::new("enter", TasksEdit, Some(TASKS_LIST_CONTEXT)),
        KeyBinding::new("e", TasksEdit, Some(TASKS_LIST_CONTEXT)),
        KeyBinding::new("delete", TasksDelete, Some(TASKS_LIST_CONTEXT)),
        KeyBinding::new("backspace", TasksDelete, Some(TASKS_LIST_CONTEXT)),
        KeyBinding::new("alt-up", TasksMoveUp, Some(TASKS_LIST_CONTEXT)),
        KeyBinding::new("alt-down", TasksMoveDown, Some(TASKS_LIST_CONTEXT)),
        KeyBinding::new("tab", TasksIndent, Some(TASKS_LIST_CONTEXT)),
        KeyBinding::new("shift-tab", TasksOutdent, Some(TASKS_LIST_CONTEXT)),
        KeyBinding::new("a", TasksAdd, Some(TASKS_LIST_CONTEXT)),
    ]);
}

pub enum TasksEvent {
    /// Escape or `g` in the panel: the owner hides it.
    Close,
}

/// What a write was for, kept until sync answers it.
enum Pending {
    Add,
    Edit,
    Done(TaskRef),
    Move,
    Delete,
}

/// The inline form that edits one task.
pub(super) struct EditForm {
    pub(super) task: PanelTask,
    pub(super) title: Entity<InputState>,
    pub(super) notes: Entity<TextareaState>,
    pub(super) due: Entity<InputState>,
}

/// Where a new task goes.
#[derive(Clone, PartialEq, Eq)]
struct AddTarget {
    account_id: String,
    list_id: String,
}

pub struct TasksPanel {
    db: PathBuf,
    commands: Sender<Command>,
    tz: Tz,
    pub lists: Vec<PanelList>,
    pub(super) selected: Option<TaskRef>,
    /// Lists whose completed section is open. Collapsed by default.
    done_open: HashSet<(String, String)>,
    focus: FocusHandle,
    list_focus: FocusHandle,
    pub(super) add_title: Entity<InputState>,
    pub(super) add_due: Entity<InputState>,
    /// Where the next new task goes; the first list when unset or gone.
    add_target: Option<AddTarget>,
    /// Set when adding a subtask.
    adding_under: Option<TaskRef>,
    pub(super) edit: Option<EditForm>,
    /// A delete waiting for its second click or key press.
    confirm_delete: Option<TaskRef>,
    /// What a completion write is about to make true, shown at once.
    pending_done: HashMap<TaskRef, bool>,
    pending: HashMap<u64, Pending>,
    next_write: u64,
    /// The last problem, shown in the panel until the next action.
    pub error: Option<String>,
    load: Option<Task<()>>,
    generation: u64,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<TasksEvent> for TasksPanel {}

impl Focusable for TasksPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TasksPanel {
    pub fn new(
        db: PathBuf,
        commands: Sender<Command>,
        tz: Tz,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let add_title = cx.new(|cx| InputState::new(window, cx).placeholder("Add a task"));
        let add_due = cx.new(|cx| InputState::new(window, cx).placeholder("Date"));
        let subscriptions = [&add_title, &add_due]
            .map(|input| {
                cx.subscribe_in(input, window, |this, _, event: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        this.add_task(window, cx);
                    }
                })
            })
            .into();
        let mut panel = Self {
            db,
            commands,
            tz,
            lists: Vec::new(),
            selected: None,
            done_open: HashSet::new(),
            focus: cx.focus_handle(),
            list_focus: cx.focus_handle(),
            add_title,
            add_due,
            add_target: None,
            adding_under: None,
            edit: None,
            confirm_delete: None,
            pending_done: HashMap::new(),
            pending: HashMap::new(),
            next_write: TASK_WRITE_BASE,
            error: None,
            load: None,
            generation: 0,
            _subscriptions: subscriptions,
        };
        panel.reload(cx);
        panel
    }

    pub fn selected(&self) -> Option<&TaskRef> {
        self.selected.as_ref()
    }

    pub fn is_editing(&self) -> bool {
        self.edit.is_some()
    }

    /// Gives the keyboard to the list of tasks.
    pub fn focus_list(&self, window: &mut Window, cx: &mut App) {
        self.list_focus.focus(window, cx);
    }

    /// Reads the cache again. A newer read replaces an older one.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        let (db, tz) = (self.db.clone(), self.tz);
        let job = cx.background_spawn(async move {
            let store = Store::open_read_only(&db)?;
            let today = Utc::now().with_timezone(&tz).date_naive();
            Ok::<_, takt_store::StoreError>(build_panel(
                &store.task_lists()?,
                &store.tasks_all()?,
                &store.accounts()?,
                today,
            ))
        });
        self.load = Some(cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |panel, cx| panel.finish_load(generation, result, cx));
        }));
    }

    fn finish_load(
        &mut self,
        generation: u64,
        result: Result<Vec<PanelList>, takt_store::StoreError>,
        cx: &mut Context<Self>,
    ) {
        if generation != self.generation {
            return;
        }
        self.load = None;
        match result {
            Ok(lists) => {
                self.lists = lists;
                if self
                    .selected
                    .as_ref()
                    .is_some_and(|s| self.find(s).is_none())
                {
                    self.selected = None;
                }
                if self
                    .edit
                    .as_ref()
                    .is_some_and(|form| self.find(&form.task.task).is_none())
                {
                    self.edit = None;
                }
            }
            Err(error) => {
                tracing::error!(%error, "cannot read the tasks");
                self.error = Some(format!("Cannot read the local cache: {error}"));
            }
        }
        cx.notify();
    }

    fn find(&self, task: &TaskRef) -> Option<&PanelTask> {
        self.lists
            .iter()
            .filter(|l| l.account_id == task.account_id && l.list_id == task.list_id)
            .flat_map(|l| l.open.iter().chain(&l.done))
            .find(|t| t.task == *task)
    }

    /// The tasks on screen, top to bottom.
    fn visible(&self) -> Vec<TaskRef> {
        self.lists
            .iter()
            .flat_map(|l| {
                let done_shown = self
                    .done_open
                    .contains(&(l.account_id.clone(), l.list_id.clone()));
                l.open
                    .iter()
                    .chain(l.done.iter().filter(move |_| done_shown))
                    .map(|t| t.task.clone())
            })
            .collect()
    }

    fn target(&self) -> Option<AddTarget> {
        let exists = |t: &AddTarget| {
            self.lists
                .iter()
                .any(|l| l.account_id == t.account_id && l.list_id == t.list_id)
        };
        self.add_target.clone().filter(exists).or_else(|| {
            self.lists.first().map(|l| AddTarget {
                account_id: l.account_id.clone(),
                list_id: l.list_id.clone(),
            })
        })
    }

    // ---- Selecting ----

    pub fn select(&mut self, task: TaskRef, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.as_ref() != Some(&task) {
            self.confirm_delete = None;
        }
        self.selected = Some(task);
        self.list_focus.focus(window, cx);
        cx.notify();
    }

    fn step_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let visible = self.visible();
        if visible.is_empty() {
            return;
        }
        let current = self
            .selected
            .as_ref()
            .and_then(|s| visible.iter().position(|t| t == s));
        let ix = match current {
            Some(ix) => (ix as isize + delta).clamp(0, visible.len() as isize - 1) as usize,
            None if delta >= 0 => 0,
            None => visible.len() - 1,
        };
        self.selected = Some(visible[ix].clone());
        self.confirm_delete = None;
        cx.notify();
    }

    // ---- Writing ----

    fn send(
        &mut self,
        account_id: String,
        list_id: String,
        op: TaskOp,
        pending: Pending,
        cx: &mut Context<Self>,
    ) {
        self.next_write += 1;
        let id = self.next_write;
        self.pending.insert(id, pending);
        let request = TaskWriteRequest {
            id,
            account_id,
            list_id,
            op,
        };
        if self
            .commands
            .try_send(Command::WriteTask(Box::new(request)))
            .is_err()
        {
            tracing::error!("sync is not running; the change was not sent");
            self.pending.remove(&id);
            self.error = Some("Sync is not running; nothing was changed.".into());
        }
        cx.notify();
    }

    /// Adds the typed task to the chosen list, or under the task a subtask
    /// is being added to. What was typed stays until Google accepts it.
    pub fn add_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.add_title.read(cx).value().trim().to_owned();
        if title.is_empty() {
            return;
        }
        let today = Utc::now().with_timezone(&self.tz).date_naive();
        let due_text = self.add_due.read(cx).value().to_string();
        let due = match read_due(&due_text, today) {
            Ok(due) => due,
            Err(message) => {
                self.error = Some(message);
                cx.notify();
                return;
            }
        };
        self.error = None;
        let (target, parent, previous) = match self.adding_under.clone() {
            Some(parent) => {
                let last_child = self
                    .lists
                    .iter()
                    .filter(|l| l.account_id == parent.account_id && l.list_id == parent.list_id)
                    .flat_map(|l| &l.open)
                    .filter(|t| t.depth == 1)
                    .rfind(|t| self.parent_of(&t.task) == Some(parent.task_id.as_str()))
                    .map(|t| t.task.task_id.clone());
                (
                    Some(AddTarget {
                        account_id: parent.account_id.clone(),
                        list_id: parent.list_id.clone(),
                    }),
                    Some(parent.task_id),
                    last_child,
                )
            }
            None => (self.target(), None, None),
        };
        let Some(target) = target else {
            self.error = Some("There is no task list to add to yet.".into());
            cx.notify();
            return;
        };
        let _ = window;
        self.send(
            target.account_id,
            target.list_id,
            TaskOp::Create {
                body: create_body(&title, "", due),
                parent,
                previous,
            },
            Pending::Add,
            cx,
        );
    }

    /// The parent a subtask sits under, from the order of the open list:
    /// the nearest depth-0 task above it.
    fn parent_of(&self, task: &TaskRef) -> Option<&str> {
        let list = self
            .lists
            .iter()
            .find(|l| l.account_id == task.account_id && l.list_id == task.list_id)?;
        let ix = list.open.iter().position(|t| t.task == *task)?;
        list.open[..ix]
            .iter()
            .rfind(|t| t.depth == 0)
            .map(|t| t.task.task_id.as_str())
    }

    /// Completes or un-completes a task. The checkbox follows at once and
    /// goes back if Google refuses.
    pub fn set_done(&mut self, task: TaskRef, done: bool, cx: &mut Context<Self>) {
        self.error = None;
        self.pending_done.insert(task.clone(), done);
        self.send(
            task.account_id.clone(),
            task.list_id.clone(),
            TaskOp::Update {
                task_id: task.task_id.clone(),
                patch: completion_patch(done),
            },
            Pending::Done(task),
            cx,
        );
    }

    fn toggle_selected(&mut self, cx: &mut Context<Self>) {
        let Some(task) = self.selected.clone() else {
            return;
        };
        let Some(done) = self.find(&task).map(|t| t.done) else {
            return;
        };
        let shown = self.pending_done.get(&task).copied().unwrap_or(done);
        self.set_done(task, !shown, cx);
    }

    pub fn shift(&mut self, task: TaskRef, shift: Shift, cx: &mut Context<Self>) {
        let Some(place) = self.find(&task).and_then(|t| t.moves.get(shift)).cloned() else {
            return;
        };
        self.error = None;
        let Place { parent, previous } = place;
        self.send(
            task.account_id.clone(),
            task.list_id.clone(),
            TaskOp::Move {
                task_id: task.task_id.clone(),
                parent,
                previous,
            },
            Pending::Move,
            cx,
        );
    }

    fn shift_selected(&mut self, shift: Shift, cx: &mut Context<Self>) {
        if let Some(task) = self.selected.clone() {
            self.shift(task, shift, cx);
        }
    }

    /// The first call asks; the second deletes.
    pub fn delete(&mut self, task: TaskRef, cx: &mut Context<Self>) {
        if self.confirm_delete.as_ref() != Some(&task) {
            self.confirm_delete = Some(task);
            cx.notify();
            return;
        }
        self.confirm_delete = None;
        self.error = None;
        self.send(
            task.account_id.clone(),
            task.list_id.clone(),
            TaskOp::Delete {
                task_id: task.task_id.clone(),
            },
            Pending::Delete,
            cx,
        );
    }

    pub fn start_subtask(&mut self, task: TaskRef, window: &mut Window, cx: &mut Context<Self>) {
        self.adding_under = Some(task);
        self.add_title
            .update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    fn cancel_subtask(&mut self, cx: &mut Context<Self>) {
        self.adding_under = None;
        cx.notify();
    }

    pub fn start_edit(&mut self, task: TaskRef, window: &mut Window, cx: &mut Context<Self>) {
        let Some(task) = self.find(&task).cloned() else {
            return;
        };
        let title = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Title")
                .default_value(task.title.clone())
        });
        let due = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Date")
                .default_value(task.due.map(crate::entry::format_date).unwrap_or_default())
        });
        let notes = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx)
                .placeholder("Notes")
                .default_value(task.notes.clone());
            state.set_auto_grow(2, 8, cx);
            state
        });
        for input in [&title, &due] {
            cx.subscribe_in(input, window, |this, _, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.save_edit(window, cx);
                }
            })
            .detach();
        }
        title.update(cx, |input, cx| input.focus(window, cx));
        self.error = None;
        self.edit = Some(EditForm {
            task,
            title,
            notes,
            due,
        });
        cx.notify();
    }

    pub fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.edit.take().is_some() {
            self.error = None;
            self.list_focus.focus(window, cx);
            cx.notify();
        }
    }

    pub fn save_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.edit else {
            return;
        };
        let title = form.title.read(cx).value().trim().to_owned();
        if title.is_empty() {
            self.error = Some("A task needs a title.".into());
            cx.notify();
            return;
        }
        let notes = form.notes.read(cx).value().trim_end().to_owned();
        let today = Utc::now().with_timezone(&self.tz).date_naive();
        let due = match read_due(&form.due.read(cx).value(), today) {
            Ok(due) => due,
            Err(message) => {
                self.error = Some(message);
                cx.notify();
                return;
            }
        };
        let patch = edit_patch(&form.task, &title, &notes, due);
        let task = form.task.task.clone();
        if patch.as_object().is_some_and(|p| p.is_empty()) {
            return self.cancel_edit(window, cx);
        }
        self.error = None;
        self.send(
            task.account_id.clone(),
            task.list_id.clone(),
            TaskOp::Update {
                task_id: task.task_id,
                patch,
            },
            Pending::Edit,
            cx,
        );
    }

    fn cycle_target(&mut self, cx: &mut Context<Self>) {
        let Some(current) = self.target() else {
            return;
        };
        let ix = self
            .lists
            .iter()
            .position(|l| l.account_id == current.account_id && l.list_id == current.list_id)
            .unwrap_or(0);
        let next = &self.lists[(ix + 1) % self.lists.len()];
        self.add_target = Some(AddTarget {
            account_id: next.account_id.clone(),
            list_id: next.list_id.clone(),
        });
        cx.notify();
    }

    fn toggle_done_section(&mut self, list: &PanelList, cx: &mut Context<Self>) {
        let key = (list.account_id.clone(), list.list_id.clone());
        if !self.done_open.remove(&key) {
            self.done_open.insert(key);
        }
        cx.notify();
    }

    /// Sync answered a write. False when the write was not the panel's.
    pub fn on_write_done(
        &mut self,
        id: u64,
        result: &Result<WriteOutcome, WriteError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(pending) = self.pending.remove(&id) else {
            return false;
        };
        match (pending, result) {
            (Pending::Add, Ok(outcome)) => {
                self.add_title
                    .update(cx, |input, cx| input.set_value("", window, cx));
                self.add_due
                    .update(cx, |input, cx| input.set_value("", window, cx));
                self.adding_under = None;
                if let Some(list) = self.lists.iter().find(|l| l.list_id == outcome.calendar_id) {
                    self.selected = Some(TaskRef {
                        account_id: list.account_id.clone(),
                        list_id: outcome.calendar_id.clone(),
                        task_id: outcome.event_id.clone(),
                    });
                }
            }
            (Pending::Edit, Ok(_)) => {
                self.edit = None;
                self.list_focus.focus(window, cx);
            }
            (Pending::Done(task), Ok(_)) => {
                self.pending_done.remove(&task);
            }
            (Pending::Delete, Ok(_)) => self.selected = None,
            (Pending::Move, Ok(_)) => {}
            // What was typed stays where it was typed.
            (Pending::Add | Pending::Edit, Err(error)) => self.error = Some(error.to_string()),
            (Pending::Done(task), Err(error)) => {
                self.pending_done.remove(&task);
                self.notice(format!("The task was not changed: {error}."), window, cx);
            }
            (Pending::Move, Err(error)) => {
                self.notice(format!("The task was not moved: {error}."), window, cx);
            }
            (Pending::Delete, Err(error)) => {
                self.notice(format!("The task was not deleted: {error}."), window, cx);
            }
        }
        cx.notify();
        true
    }

    fn notice(&mut self, message: String, window: &mut Window, cx: &mut Context<Self>) {
        window.push_notification(Notification::error(message.clone()), cx);
        self.error = Some(message);
    }
}

// ---- Drawing ----

fn eid(name: String) -> ElementId {
    ElementId::from(SharedString::from(name))
}

fn row_id(task: &TaskRef) -> String {
    format!("{}-{}", task.list_id, task.task_id)
}

impl TasksPanel {
    fn header(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        h_flex()
            .w_full()
            .px_3()
            .py_2()
            .items_center()
            .justify_between()
            .child(div().font_semibold().child("Tasks"))
            .child(
                Button::new("tasks-close")
                    .ghost()
                    .xsmall()
                    .label("Close")
                    .tooltip("Close (G)")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(TasksEvent::Close))),
            )
            .border_b_1()
            .border_color(theme.border)
    }

    fn add_row(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let target = self.target().and_then(|t| {
            self.lists
                .iter()
                .find(|l| l.account_id == t.account_id && l.list_id == t.list_id)
        });
        let subtask_of = self
            .adding_under
            .as_ref()
            .and_then(|t| self.find(t))
            .map(|t| t.title.clone());
        let destination = match (&subtask_of, target) {
            (Some(parent), _) => h_flex()
                .gap_1()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!("Subtask of {parent}")),
                )
                .child(
                    Button::new("task-add-cancel")
                        .ghost()
                        .xsmall()
                        .label("Cancel")
                        .on_click(cx.listener(|this, _, _, cx| this.cancel_subtask(cx))),
                ),
            (None, Some(list)) => h_flex().gap_1().items_center().child(
                Button::new("task-add-list")
                    .ghost()
                    .xsmall()
                    .label(format!("In {}", list.title))
                    .tooltip("Change the list")
                    .disabled(self.lists.len() < 2)
                    .on_click(cx.listener(|this, _, _, cx| this.cycle_target(cx))),
            ),
            (None, None) => h_flex(),
        };
        v_flex()
            .w_full()
            .px_3()
            .py_2()
            .gap_1()
            .border_b_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .gap_1()
                    .child(div().flex_1().child(Input::new(&self.add_title).small()))
                    .child(div().w(px(84.)).child(Input::new(&self.add_due).small()))
                    .child(
                        Button::new("task-add")
                            .xsmall()
                            .label("Add")
                            .on_click(cx.listener(|this, _, window, cx| this.add_task(window, cx))),
                    ),
            )
            .child(destination)
    }

    fn list_section(&self, list: &PanelList, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let key = (list.account_id.clone(), list.list_id.clone());
        let expanded = self.done_open.contains(&key);
        let toggle_list = list.clone();
        let heading = h_flex()
            .w_full()
            .px_3()
            .pt_3()
            .pb_1()
            .gap_2()
            .items_baseline()
            .child(div().text_sm().font_semibold().child(list.title.clone()))
            .when_some(list.badge.clone(), |row, badge| {
                row.child(div().text_xs().text_color(muted).child(badge))
            })
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(list.open.len().to_string()),
            );
        v_flex()
            .id(eid(format!("tasks-list-{}", list.list_id)))
            .w_full()
            .child(heading)
            .children(list.open.iter().map(|task| self.task_row(task, cx)))
            .when(list.open.is_empty(), |column| {
                column.child(
                    div()
                        .px_3()
                        .py_1()
                        .text_xs()
                        .text_color(muted)
                        .child("Nothing to do"),
                )
            })
            .when(!list.done.is_empty(), |column| {
                column
                    .child(
                        Button::new(eid(format!("tasks-done-{}", list.list_id)))
                            .ghost()
                            .xsmall()
                            .label(format!(
                                "{} Completed ({})",
                                if expanded { "▾" } else { "▸" },
                                list.done.len()
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_done_section(&toggle_list, cx)
                            })),
                    )
                    .when(expanded, |column| {
                        column.children(list.done.iter().map(|task| self.task_row(task, cx)))
                    })
            })
            .test_support()
            .into_any_element()
    }

    fn task_row(&self, task: &PanelTask, cx: &mut Context<Self>) -> AnyElement {
        if let Some(form) = self.edit.as_ref().filter(|f| f.task.task == task.task) {
            return self.edit_form(form, cx);
        }
        let theme = cx.theme();
        let selected = self.selected.as_ref() == Some(&task.task);
        let done = self
            .pending_done
            .get(&task.task)
            .copied()
            .unwrap_or(task.done);
        let id = row_id(&task.task);
        let (toggle, pick) = (task.task.clone(), task.task.clone());
        let line = h_flex()
            .w_full()
            .gap_2()
            .items_start()
            .child(
                Checkbox::new(eid(format!("task-check-{id}")))
                    .checked(done)
                    .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                        this.set_done(toggle.clone(), *checked, cx)
                    })),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_sm()
                            .when(done, |d| {
                                d.line_through().text_color(theme.muted_foreground)
                            })
                            .child(if task.title.is_empty() {
                                "(No title)".to_owned()
                            } else {
                                task.title.clone()
                            }),
                    )
                    .when(!task.notes.is_empty(), |column| {
                        column.child(
                            div()
                                .text_xs()
                                .truncate()
                                .text_color(theme.muted_foreground)
                                .child(task.notes.lines().next().unwrap_or_default().to_owned()),
                        )
                    }),
            )
            .when_some(task.due_label.clone(), |row, label| {
                row.child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(if task.overdue && !done {
                            theme.danger
                        } else {
                            theme.muted_foreground
                        })
                        .child(label),
                )
            });
        v_flex()
            .id(eid(format!("task-row-{id}")))
            .w_full()
            .pl(px(12. + task.depth as f32 * 22.))
            .pr_3()
            .py_1()
            .when(selected, |d| d.bg(theme.list_active))
            .hover(|s| s.bg(theme.list_hover))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| this.select(pick.clone(), window, cx)))
            .child(line)
            .when(selected, |column| column.child(self.task_actions(task, cx)))
            .test_support()
            .into_any_element()
    }

    /// The buttons under the selected task.
    fn task_actions(&self, task: &PanelTask, cx: &mut Context<Self>) -> Div {
        let id = row_id(&task.task);
        let confirming = self.confirm_delete.as_ref() == Some(&task.task);
        let shift = |name: &'static str, label: &'static str, tip: &'static str, which: Shift| {
            let target = task.task.clone();
            task.moves.get(which).map(|_| {
                Button::new(eid(format!("task-{name}-{id}")))
                    .ghost()
                    .xsmall()
                    .label(label)
                    .tooltip(tip)
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.shift(target.clone(), which, cx)),
                    )
            })
        };
        let (edit, sub, delete) = (task.task.clone(), task.task.clone(), task.task.clone());
        h_flex()
            .w_full()
            .pl(px(26.))
            .pt_1()
            .gap_1()
            .flex_wrap()
            .children(shift("up", "↑", "Move up (Alt+Up)", Shift::Up))
            .children(shift("down", "↓", "Move down (Alt+Down)", Shift::Down))
            .children(shift("indent", "⇥", "Make a subtask (Tab)", Shift::Indent))
            .children(shift(
                "outdent",
                "⇤",
                "Make a task (Shift+Tab)",
                Shift::Outdent,
            ))
            .when(!task.done, |row| {
                row.when(task.depth == 0, |row| {
                    row.child(
                        Button::new(eid(format!("task-subtask-{id}")))
                            .ghost()
                            .xsmall()
                            .label("Subtask")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.start_subtask(sub.clone(), window, cx)
                            })),
                    )
                })
            })
            .child(
                Button::new(eid(format!("task-edit-{id}")))
                    .ghost()
                    .xsmall()
                    .label("Edit")
                    .tooltip("Edit (E)")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.start_edit(edit.clone(), window, cx)
                    })),
            )
            .child(
                Button::new(eid(format!("task-delete-{id}")))
                    .ghost()
                    .xsmall()
                    .label(if confirming {
                        "Delete? Click again"
                    } else {
                        "Delete"
                    })
                    .tooltip("Delete (Del)")
                    .on_click(cx.listener(move |this, _, _, cx| this.delete(delete.clone(), cx))),
            )
    }

    fn edit_form(&self, form: &EditForm, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        v_flex()
            .id("task-edit-form")
            .w_full()
            .px_3()
            .py_2()
            .gap_1()
            .bg(theme.muted.opacity(0.5))
            .child(Input::new(&form.title).small())
            .child(Textarea::new(&form.notes))
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .child(div().text_xs().child("Date"))
                    .child(div().w(px(110.)).child(Input::new(&form.due).small())),
            )
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        Button::new("task-edit-save")
                            .xsmall()
                            .label("Save")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.save_edit(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("task-edit-cancel")
                            .ghost()
                            .xsmall()
                            .label("Cancel")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.cancel_edit(window, cx)),
                            ),
                    ),
            )
            .test_support()
            .into_any_element()
    }
}

impl Render for TasksPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (muted, danger, border) = {
            let theme = cx.theme();
            (theme.muted_foreground, theme.danger, theme.border)
        };
        let error = self.error.clone();
        let empty = self.lists.is_empty();
        let body = v_flex()
            .id("tasks-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_focus(&self.list_focus)
            .key_context(TASKS_LIST_CONTEXT)
            .on_action(cx.listener(|_, _: &ToggleTasks, _, cx| cx.emit(TasksEvent::Close)))
            .on_action(cx.listener(|this, _: &TasksNext, _, cx| this.step_selection(1, cx)))
            .on_action(cx.listener(|this, _: &TasksPrevious, _, cx| this.step_selection(-1, cx)))
            .on_action(cx.listener(|this, _: &TasksToggleDone, _, cx| this.toggle_selected(cx)))
            .on_action(cx.listener(|this, _: &TasksEdit, window, cx| {
                if let Some(task) = this.selected.clone() {
                    this.start_edit(task, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &TasksDelete, _, cx| {
                if let Some(task) = this.selected.clone() {
                    this.delete(task, cx);
                }
            }))
            .on_action(
                cx.listener(|this, _: &TasksMoveUp, _, cx| this.shift_selected(Shift::Up, cx)),
            )
            .on_action(
                cx.listener(|this, _: &TasksMoveDown, _, cx| this.shift_selected(Shift::Down, cx)),
            )
            .on_action(
                cx.listener(|this, _: &TasksIndent, _, cx| this.shift_selected(Shift::Indent, cx)),
            )
            .on_action(
                cx.listener(|this, _: &TasksOutdent, _, cx| {
                    this.shift_selected(Shift::Outdent, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &TasksAdd, window, cx| {
                this.add_title
                    .update(cx, |input, cx| input.focus(window, cx))
            }))
            .children(
                self.lists
                    .clone()
                    .iter()
                    .map(|list| self.list_section(list, cx)),
            )
            .when(empty, |column| {
                column.child(
                    div()
                        .p_3()
                        .text_sm()
                        .text_color(muted)
                        .child("No task lists yet. They appear after the first sync."),
                )
            });
        v_flex()
            .id("tasks-panel")
            .track_focus(&self.focus)
            .key_context(TASKS_CONTEXT)
            .on_action(cx.listener(|_, _: &TasksClose, _, cx| cx.emit(TasksEvent::Close)))
            .w(px(PANEL_WIDTH))
            .h_full()
            .flex_none()
            .border_l_1()
            .border_color(border)
            .child(self.header(cx))
            .child(self.add_row(cx))
            .when_some(error, |column, message| {
                column.child(
                    div()
                        .id("tasks-error")
                        .px_3()
                        .py_1()
                        .text_xs()
                        .text_color(danger)
                        .child(message)
                        .test_support(),
                )
            })
            .child(body)
            .test_support()
    }
}
