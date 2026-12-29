//! The tasks side panel: every task list of every account, with adding,
//! completing, editing, deleting and reordering. It reads the cache and
//! sends `Command::WriteTask`; it never writes the cache itself.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use async_channel::Sender;
use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::input::{InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Disableable as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use takt_store::Store;
use takt_sync::{Command, TaskOp, TaskWriteRequest, WriteError, WriteOutcome};

use crate::clock;
use crate::tasks::{
    PanelList, PanelTask, Place, Shift, TaskRef, build_panel, completion_patch, create_body,
    edit_patch, read_due,
};
use crate::ui::controls::{
    PANEL_HEADER_HEIGHT, field, ghost_button, icon, icon_button, pill, primary_button, quiet_field,
    small_icon_button, task_check,
};
use crate::ui::theme::{CONTROL_HEIGHT, RADIUS_LG, RADIUS_MD, RADIUS_SM, TextStyles as _, tokens};

/// Width of the panel.
pub const PANEL_WIDTH: f32 = 360.;
/// Task writes use ids from here up, so they never meet an event write's id.
pub const TASK_WRITE_BASE: u64 = 1 << 40;

/// Key context of the panel. It is beside the main view's context, not
/// inside it, so its inputs do not trigger the single-letter keys.
pub const TASKS_CONTEXT: &str = "Tasks";
/// Key context of the list of tasks, inside [`TASKS_CONTEXT`] but not around
/// the inputs: its single-letter keys never fire while typing.
pub const TASKS_LIST_CONTEXT: &str = "TasksList";
/// What the list's context is while a task is being edited: its inputs are
/// inside, so none of the list's single-letter keys may be bound in it.
pub const TASKS_EDIT_CONTEXT: &str = "TasksEdit";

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
        TasksBlock,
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
        KeyBinding::new("b", TasksBlock, Some(TASKS_LIST_CONTEXT)),
        KeyBinding::new("shift-p", crate::keys::PlanDay, Some(TASKS_LIST_CONTEXT)),
    ]);
}

pub enum TasksEvent {
    /// Escape or `g` in the panel: the owner hides it.
    Close,
    /// Track the time spent on this task.
    StartTimer(TaskRef, String),
    /// `b` on a task: put it into the next free slot.
    Block(TaskRef),
    /// The planner button in the header.
    Plan,
    /// The tasks were read again from the cache.
    Loaded,
    /// The place a planned task was put was clicked.
    ShowPlanned(Planned),
}

/// The event a task was planned into.
#[derive(Debug, Clone, PartialEq)]
pub struct Planned {
    pub start: DateTime<Utc>,
    pub account_id: String,
    pub calendar_id: String,
    pub event_id: String,
}

/// What a write was for, kept until sync answers it.
enum Pending {
    Add,
    /// The task whose form sent it.
    Edit(TaskRef),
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
    /// Where tasks were put on the calendar, the soonest of each.
    planned: HashMap<TaskRef, Planned>,
    /// The task a button went down on, until the main view sees the pointer
    /// move (it may be carried to the hours) or the button come up.
    pressed: Option<(TaskRef, Point<Pixels>)>,
    /// A fixed "now", for tests.
    #[cfg(test)]
    pub clock: Option<DateTime<Utc>>,
    /// Times are written as 13:00, not 1:00 PM.
    pub use_24h: bool,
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
            planned: HashMap::new(),
            pressed: None,
            #[cfg(test)]
            clock: None,
            use_24h: true,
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
        let (db, tz, now) = (self.db.clone(), self.tz, self.now());
        let job = cx.background_spawn(async move {
            let store = Store::open_read_only(&db)?;
            let today = clock::now().with_timezone(&tz).date_naive();
            let lists = build_panel(
                &store.task_lists()?,
                &store.tasks_all()?,
                &store.accounts()?,
                today,
            );
            Ok::<_, takt_store::StoreError>((lists, store.task_links(now)?))
        });
        self.load = Some(cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |panel, cx| panel.finish_load(generation, result, cx));
        }));
    }

    fn finish_load(
        &mut self,
        generation: u64,
        result: Result<(Vec<PanelList>, Vec<takt_store::TaskLink>), takt_store::StoreError>,
        cx: &mut Context<Self>,
    ) {
        if generation != self.generation {
            return;
        }
        self.load = None;
        match result {
            Ok((lists, links)) => {
                self.lists = lists;
                self.planned.clear();
                for link in links {
                    let task = TaskRef {
                        account_id: link.account_id.clone(),
                        list_id: link.list_id,
                        task_id: link.task_id,
                    };
                    // Soonest first: the first one of a task is its next.
                    self.planned.entry(task).or_insert(Planned {
                        start: link.start.as_utc(),
                        account_id: link.account_id,
                        calendar_id: link.calendar_id,
                        event_id: link.event_id,
                    });
                }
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
                cx.emit(TasksEvent::Loaded);
            }
            Err(error) => {
                tracing::error!(%error, "cannot read the tasks");
                self.error = Some(format!("Cannot read the local cache: {error}"));
            }
        }
        cx.notify();
    }

    pub fn has_press(&self) -> bool {
        self.pressed.is_some()
    }

    /// The task a button went down on, if it is still down; taken once.
    pub fn take_pressed(&mut self) -> Option<(TaskRef, Point<Pixels>)> {
        self.pressed.take()
    }

    fn now(&self) -> DateTime<Utc> {
        #[cfg(test)]
        if let Some(clock) = self.clock {
            return clock;
        }
        clock::now()
    }

    /// The tasks that have an event planned from now on, or that were put on
    /// a time still to come.
    pub fn planned_tasks(&self) -> HashSet<TaskRef> {
        let now = self.now().with_timezone(&self.tz).naive_local();
        let timed = self.lists.iter().flat_map(|l| &l.open).filter(|task| {
            task.due
                .zip(task.time)
                .is_some_and(|(due, time)| due.and_time(time) >= now)
        });
        timed
            .map(|task| &task.task)
            .chain(self.planned.keys())
            .cloned()
            .collect()
    }

    /// The day and time a task is on.
    pub fn when_of(&self, task: &TaskRef) -> Option<crate::undo::TaskWhen> {
        self.find(task).map(|task| (task.due, task.time))
    }

    /// A task's title without its estimate, and how long a block for it is.
    pub fn block_of(&self, task: &TaskRef, block_minutes: u32) -> Option<(String, u32)> {
        let task = self.find(task).filter(|t| !t.done)?;
        Some((
            crate::plan::strip_estimate(task.title.trim()),
            crate::plan::estimate_of(&task.title, &task.notes).unwrap_or(block_minutes),
        ))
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

    fn is_pending(&self, kind: impl Fn(&Pending) -> bool) -> bool {
        self.pending.values().any(kind)
    }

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
        // A second Enter before the answer would add the task twice.
        if self.is_pending(|p| matches!(p, Pending::Add)) {
            return;
        }
        let title = self.add_title.read(cx).value().trim().to_owned();
        if title.is_empty() {
            return;
        }
        let today = clock::now().with_timezone(&self.tz).date_naive();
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
        if self.is_pending(|p| matches!(p, Pending::Edit(_))) {
            return;
        }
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
        let today = clock::now().with_timezone(&self.tz).date_naive();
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
                task_id: task.task_id.clone(),
                patch,
            },
            Pending::Edit(task),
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
            (Pending::Edit(task), Ok(_)) => {
                // The form may have been closed, and another opened, since.
                if self
                    .edit
                    .as_ref()
                    .is_some_and(|form| form.task.task == task)
                {
                    self.edit = None;
                    self.list_focus.focus(window, cx);
                }
            }
            (Pending::Done(task), Ok(_)) => {
                self.pending_done.remove(&task);
            }
            (Pending::Delete, Ok(_)) => self.selected = None,
            (Pending::Move, Ok(_)) => {}
            // What was typed stays where it was typed.
            (Pending::Add | Pending::Edit(_), Err(error)) => self.error = Some(error.to_string()),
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

/// Room at the panel's left and right.
const INSET: f32 = 16.;

impl TasksPanel {
    fn header(&self, cx: &mut Context<Self>) -> Div {
        h_flex()
            .w_full()
            .h(px(PANEL_HEADER_HEIGHT))
            .flex_none()
            .pl(px(INSET))
            .pr(px(10.))
            .gap(px(2.))
            .items_center()
            .child(
                div()
                    .flex_1()
                    .body_medium()
                    .text_color(tokens(cx).text_tertiary)
                    .child("Tasks"),
            )
            .child(
                icon_button("tasks-plan", IconName::Sparkles, "Plan my day (Shift+P)")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(TasksEvent::Plan))),
            )
            .child(
                icon_button("tasks-add", IconName::Plus, "Add a task (A)")
                    .on_click(cx.listener(|this, _, window, cx| this.focus_add(window, cx))),
            )
            .child(
                icon_button("tasks-close", IconName::X, "Close (G)")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(TasksEvent::Close))),
            )
    }

    /// The box a new task is typed into: its title and date, then where it
    /// goes.
    fn add_row(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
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
                .flex_1()
                .min_w_0()
                .gap(px(4.))
                .items_center()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .caption()
                        .text_color(t.text_tertiary)
                        .child(format!("Subtask of {parent}")),
                )
                .child(
                    small_icon_button("task-add-cancel", IconName::X, "Not a subtask")
                        .on_click(cx.listener(|this, _, _, cx| this.cancel_subtask(cx))),
                ),
            (None, Some(list)) => h_flex().flex_1().min_w_0().child(
                pill("task-add-list", list.title.clone(), true, cx)
                    .icon(IconName::ListTodo)
                    .tooltip("Change the list")
                    .disabled(self.lists.len() < 2)
                    .on_click(cx.listener(|this, _, _, cx| this.cycle_target(cx))),
            ),
            (None, None) => h_flex().flex_1(),
        };
        let card =
            v_flex()
                .w_full()
                .p(px(4.))
                .gap(px(4.))
                .rounded(px(RADIUS_LG))
                .border_1()
                .border_color(t.border)
                .bg(t.bg_hover)
                .child(
                    h_flex()
                        .gap(px(2.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(field(&self.add_title).appearance(false)),
                        )
                        .child(div().w(px(88.)).flex_none().child(quiet_field(
                            &self.add_due,
                            window,
                            cx,
                        ))),
                )
                .child(
                    h_flex()
                        .pl(px(4.))
                        .gap(px(8.))
                        .items_center()
                        .child(destination)
                        .child(primary_button("task-add", "Add").h(px(24.)).on_click(
                            cx.listener(|this, _, window, cx| this.add_task(window, cx)),
                        )),
                );
        div()
            .w_full()
            .flex_none()
            .px(px(12.))
            .pb(px(8.))
            .child(card)
    }

    fn list_section(&self, list: &PanelList, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let key = (list.account_id.clone(), list.list_id.clone());
        let expanded = self.done_open.contains(&key);
        let toggle_list = list.clone();
        let heading = h_flex()
            .w_full()
            .h(px(32.))
            .px(px(INSET))
            .gap(px(6.))
            .items_center()
            .child(
                div()
                    .flex_none()
                    .max_w(px(200.))
                    .truncate()
                    .caption_medium()
                    .text_color(t.text_secondary)
                    .child(list.title.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .caption()
                    .text_color(t.text_tertiary)
                    .child(list.open.len().to_string()),
            )
            .when_some(list.badge.clone(), |row, badge| {
                row.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_right()
                        .caption()
                        .text_color(t.text_tertiary)
                        .child(badge),
                )
            });
        v_flex()
            .id(eid(format!("tasks-list-{}", list.list_id)))
            .w_full()
            .pt(px(8.))
            .child(heading)
            .children(list.open.iter().map(|task| self.task_row(task, cx)))
            .when(list.open.is_empty(), |column| {
                column.child(
                    div()
                        .px(px(INSET))
                        .py(px(4.))
                        .caption()
                        .text_color(t.text_tertiary)
                        .child("Nothing to do"),
                )
            })
            .when(!list.done.is_empty(), |column| {
                let chevron = if expanded {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                };
                column
                    .child(
                        h_flex()
                            .id(eid(format!("tasks-done-{}", list.list_id)))
                            .mx(px(8.))
                            .px(px(8.))
                            .h(px(CONTROL_HEIGHT))
                            .gap(px(8.))
                            .items_center()
                            .rounded(px(RADIUS_MD))
                            .cursor_pointer()
                            .hover(|s| s.bg(t.bg_hover))
                            .caption_medium()
                            .text_color(t.text_tertiary)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_done_section(&toggle_list, cx)
                            }))
                            .child(icon(chevron, t.text_tertiary))
                            .child(format!("Completed {}", list.done.len()))
                            .test_support(),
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
        let t = tokens(cx);
        let selected = self.selected.as_ref() == Some(&task.task);
        let done = self
            .pending_done
            .get(&task.task)
            .copied()
            .unwrap_or(task.done);
        let overdue = task.overdue && !done;
        let id = row_id(&task.task);
        let (toggle, pick, carry) = (task.task.clone(), task.task.clone(), task.task.clone());
        let line = h_flex()
            .w_full()
            .gap(px(8.))
            .items_start()
            .child(
                div().pt(px(2.)).child(
                    task_check(eid(format!("task-check-{id}")), done, overdue, cx)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.set_done(toggle.clone(), !done, cx)
                        }))
                        .test_support(),
                ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .body()
                            .when(done, |d| d.line_through().text_color(t.text_tertiary))
                            .child(if task.title.is_empty() {
                                "(No title)".to_owned()
                            } else {
                                // The estimate has a label of its own.
                                crate::plan::strip_estimate(&task.title)
                            }),
                    )
                    .children(self.task_meta(task, done, cx))
                    .when(!task.notes.is_empty(), |column| {
                        column.child(
                            div()
                                .caption()
                                .truncate()
                                .text_color(t.text_tertiary)
                                .child(task.notes.lines().next().unwrap_or_default().to_owned()),
                        )
                    }),
            )
            .when_some(task.due_label.clone(), |row, label| {
                let label = match task.time {
                    Some(time) => {
                        format!("{label} {}", crate::entry::format_time(time, self.use_24h))
                    }
                    None => label,
                };
                row.child(
                    div()
                        .flex_none()
                        .caption()
                        .line_height(px(20.))
                        .text_color(if overdue { t.danger } else { t.text_tertiary })
                        .child(label),
                )
            });
        v_flex()
            .id(eid(format!("task-row-{id}")))
            .mx(px(8.))
            .pl(px(8. + task.depth as f32 * 24.))
            .pr(px(8.))
            .py(px(4.))
            .rounded(px(RADIUS_MD))
            .hover(|s| s.bg(t.bg_hover))
            .when(selected, |d| d.bg(t.bg_selected))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| this.select(pick.clone(), window, cx)))
            // A press may become a drag to the hours; a click is still a click.
            .when(!done, |row| {
                row.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, press: &MouseDownEvent, _, _| {
                        this.pressed = Some((carry.clone(), press.position));
                    }),
                )
            })
            .child(line)
            .when(selected, |column| column.child(self.task_actions(task, cx)))
            .test_support()
            .into_any_element()
    }

    /// The line under a title: how long it takes, and when it is planned.
    fn task_meta(&self, task: &PanelTask, done: bool, cx: &mut Context<Self>) -> Option<Div> {
        let estimate = crate::plan::estimate_of(&task.title, &task.notes);
        let planned = self.planned.get(&task.task).filter(|_| !done);
        if estimate.is_none() && planned.is_none() {
            return None;
        }
        let t = tokens(cx);
        let id = row_id(&task.task);
        Some(
            h_flex()
                .gap(px(10.))
                .items_center()
                .caption()
                .text_color(t.text_tertiary)
                .children(estimate.map(|minutes| {
                    h_flex()
                        .id(eid(format!("task-estimate-{id}")))
                        .gap(px(4.))
                        .items_center()
                        .child(icon(IconName::Clock, t.text_tertiary).with_size(px(12.)))
                        .child(crate::entry::format_minutes(minutes.into()))
                        .test_support()
                }))
                .children(planned.map(|at| {
                    let label =
                        crate::plan::planned_label(at.start, self.tz, self.today(), self.use_24h);
                    let at = at.clone();
                    h_flex()
                        .id(eid(format!("task-planned-{id}")))
                        .gap(px(4.))
                        .items_center()
                        .cursor_pointer()
                        .rounded(px(RADIUS_SM))
                        .text_color(t.accent_text)
                        .hover(|s| s.underline())
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.stop_propagation();
                            cx.emit(TasksEvent::ShowPlanned(at.clone()))
                        }))
                        .child(icon(IconName::CalendarDays, t.accent_text).with_size(px(12.)))
                        .child(label)
                        .test_support()
                })),
        )
    }

    fn today(&self) -> chrono::NaiveDate {
        clock::now().with_timezone(&self.tz).date_naive()
    }

    /// The buttons under the selected task.
    fn task_actions(&self, task: &PanelTask, cx: &mut Context<Self>) -> Div {
        let id = row_id(&task.task);
        let confirming = self.confirm_delete.as_ref() == Some(&task.task);
        let shift = |name: &'static str, image: IconName, tip: &'static str, which: Shift| {
            let target = task.task.clone();
            task.moves.get(which).map(|_| {
                small_icon_button(eid(format!("task-{name}-{id}")), image, tip).on_click(
                    cx.listener(move |this, _, _, cx| this.shift(target.clone(), which, cx)),
                )
            })
        };
        let (edit, sub, delete) = (task.task.clone(), task.task.clone(), task.task.clone());
        let (track, title) = (task.task.clone(), task.title.clone());
        let delete_id = eid(format!("task-delete-{id}"));
        h_flex()
            .w_full()
            // In line with the titles, whose text starts past the checkbox.
            .pl(px(20.))
            .pt(px(4.))
            .gap(px(2.))
            .child(
                small_icon_button(eid(format!("task-edit-{id}")), IconName::Pencil, "Edit (E)")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.start_edit(edit.clone(), window, cx)
                    })),
            )
            .when(!task.done, |row| {
                row.child(
                    small_icon_button(
                        eid(format!("task-timer-{id}")),
                        IconName::Play,
                        "Start timer (S)",
                    )
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(TasksEvent::StartTimer(track.clone(), title.clone()))
                    })),
                )
            })
            .when(!task.done && task.depth == 0, |row| {
                row.child(
                    small_icon_button(
                        eid(format!("task-subtask-{id}")),
                        IconName::CornerDownRight,
                        "Add a subtask",
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.start_subtask(sub.clone(), window, cx)
                    })),
                )
            })
            .children(shift(
                "up",
                IconName::ArrowUp,
                "Move up (Alt+Up)",
                Shift::Up,
            ))
            .children(shift(
                "down",
                IconName::ArrowDown,
                "Move down (Alt+Down)",
                Shift::Down,
            ))
            .children(shift(
                "indent",
                IconName::ListIndentIncrease,
                "Make a subtask (Tab)",
                Shift::Indent,
            ))
            .children(shift(
                "outdent",
                IconName::ListIndentDecrease,
                "Make a task (Shift+Tab)",
                Shift::Outdent,
            ))
            .child(div().flex_1())
            .child(if confirming {
                ghost_button(delete_id, "Delete?")
                    .h(px(24.))
                    .text_color(tokens(cx).danger)
                    .on_click(cx.listener(move |this, _, _, cx| this.delete(delete.clone(), cx)))
            } else {
                small_icon_button(delete_id, IconName::Trash, "Delete (Del)")
                    .on_click(cx.listener(move |this, _, _, cx| this.delete(delete.clone(), cx)))
            })
    }

    fn edit_form(&self, form: &EditForm, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        v_flex()
            .id("task-edit-form")
            .mx(px(8.))
            .my(px(4.))
            .p(px(8.))
            .gap(px(8.))
            .rounded(px(RADIUS_MD))
            .border_1()
            .border_color(t.border)
            .child(field(&form.title))
            .child(Textarea::new(&form.notes))
            .child(
                h_flex()
                    .gap(px(8.))
                    .items_center()
                    .child(div().flex_1().min_w_0().child(field(&form.due)))
                    .child(
                        ghost_button("task-edit-cancel", "Cancel").on_click(
                            cx.listener(|this, _, window, cx| this.cancel_edit(window, cx)),
                        ),
                    )
                    .child(
                        primary_button("task-edit-save", "Save").on_click(
                            cx.listener(|this, _, window, cx| this.save_edit(window, cx)),
                        ),
                    ),
            )
            .test_support()
            .into_any_element()
    }

    fn focus_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.add_title
            .update(cx, |input, cx| input.focus(window, cx));
    }
}

impl Render for TasksPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let error = self.error.clone();
        let empty = self.lists.is_empty();
        let body = v_flex()
            .id("tasks-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .pb(px(16.))
            .overflow_y_scroll()
            .track_focus(&self.list_focus)
            .key_context(if self.edit.is_some() {
                TASKS_EDIT_CONTEXT
            } else {
                TASKS_LIST_CONTEXT
            })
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
            .on_action(cx.listener(|this, _: &TasksAdd, window, cx| this.focus_add(window, cx)))
            .on_action(cx.listener(|_, _: &crate::keys::PlanDay, _, cx| cx.emit(TasksEvent::Plan)))
            .on_action(cx.listener(|this, _: &TasksBlock, _, cx| {
                if let Some(task) = this.selected.clone() {
                    cx.emit(TasksEvent::Block(task));
                }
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
                        .p(px(INSET))
                        .body()
                        .text_color(t.text_tertiary)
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
            .bg(t.bg_surface)
            .child(self.header(cx))
            .child(self.add_row(window, cx))
            .when_some(error, |column, message| {
                column.child(
                    div()
                        .id("tasks-error")
                        .px(px(INSET))
                        .py(px(8.))
                        .caption()
                        .text_color(t.danger)
                        .child(message)
                        .test_support(),
                )
            })
            .child(body)
            .test_support()
    }
}
