//! The tasks panel as part of the main view: showing and hiding it, and
//! what the task chips on the grids call.

use chrono::NaiveDate;
use gpui_kit::*;
use takt_sync::{WriteError, WriteOutcome};

use crate::agenda::RowKey;
use crate::tasks::{TaskChip, TaskRef};
use crate::ui::detail_panel::DetailContent;
use crate::ui::main_view::MainView;
use crate::ui::tasks_panel::{TasksEvent, TasksPanel};

impl MainView {
    /// Shows or hides the tasks panel. A toolbar button can call this.
    pub fn toggle_tasks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_tasks_open(!self.tasks_visible(), window, cx);
    }

    pub fn tasks_open(&self) -> bool {
        self.tasks_open
    }

    /// Whether the panel is on screen: the editor takes its place while it is
    /// open.
    pub fn tasks_visible(&self) -> bool {
        self.tasks_open && self.editor.is_none()
    }

    pub fn tasks_panel(&self) -> &Entity<TasksPanel> {
        &self.tasks
    }

    pub(super) fn set_tasks_open(
        &mut self,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tasks_visible() == open {
            return;
        }
        self.tasks_open = open;
        if open {
            self.close_insights(cx);
            // One panel at a time on this side.
            self.time.sheet_open = false;
            self.tasks.update(cx, |panel, cx| {
                panel.reload(cx);
                panel.focus_list(window, cx);
            });
        } else {
            self.focus_view(window, cx);
        }
        cx.notify();
    }

    pub(super) fn on_tasks_event(
        &mut self,
        event: &TasksEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            TasksEvent::Close => self.set_tasks_open(false, window, cx),
            TasksEvent::StartTimer(task, title) => {
                self.start_timer_for_task(task, title, window, cx)
            }
            TasksEvent::Block(task) => self.block_time(task.clone(), window, cx),
            TasksEvent::Loaded => self.planner_after_tasks(cx),
            TasksEvent::Plan => self.start_plan(crate::plan::Reach::Day, window, cx),
            TasksEvent::ShowPlanned(at) => {
                let tz = self.model.read(cx).tz;
                let key = RowKey::Event {
                    account_id: at.account_id.clone(),
                    calendar_id: at.calendar_id.clone(),
                    event_id: at.event_id.clone(),
                    instance_id: at.event_id.clone(),
                };
                let date = at.start.with_timezone(&tz).date_naive();
                self.reveal_event(key, date, window, cx);
            }
        }
    }

    /// Completes or un-completes a task from a checkbox on a grid.
    pub(crate) fn complete_task(&mut self, task: TaskRef, done: bool, cx: &mut Context<Self>) {
        self.tasks
            .update(cx, |panel, cx| panel.set_done(task, done, cx));
    }

    /// Shows a task's details, from a chip on `day`.
    pub(crate) fn open_task_chip(
        &mut self,
        chip: &TaskChip,
        day: NaiveDate,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.detail_load = None;
        let key = RowKey::Task {
            account_id: chip.task.account_id.clone(),
            list_id: chip.task.list_id.clone(),
            task_id: chip.task.task_id.clone(),
        };
        self.detail_at = self.drawn_at(&key, cx);
        self.detail_key = Some(key);
        let model = self.model.read(cx);
        let time = chip.time.map_or_else(
            || "all day".to_owned(),
            |time| crate::entry::format_time(time, model.snapshot.use_24h),
        );
        self.detail = Some(DetailContent::Task {
            title: chip.title.clone(),
            when: format!("{}, {time}", crate::agenda::short_date(day, model.today())),
            list: chip.list_title.clone(),
            completed: chip.done,
        });
        cx.notify();
    }

    /// Hands a write answer to the panel. False when it was not a task write.
    pub(super) fn on_task_write_done(
        &mut self,
        id: u64,
        result: &Result<WriteOutcome, WriteError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.tasks
            .update(cx, |panel, cx| panel.on_write_done(id, result, window, cx))
    }
}
