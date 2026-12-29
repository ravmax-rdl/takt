//! Tasks in time: dragging a task onto the hours, "Plan my day", and "Share
//! free time". What they work out is in `plan.rs`, `free.rs` and `share.rs`;
//! this is how the main view holds and carries it out.
//!
//! Plan and share are modes of the calendar. Only one is on at a time. While
//! one is on, the grid's own clicks, drags and menus are off (they ask
//! [`MainView::in_mode`] first), the keys Enter and Escape mean "do it" and
//! "leave", and the bar says which mode it is. Nothing is sent to Google
//! before the person says so: plan proposals are only drawn, and the share
//! text only goes to the clipboard.
//!
//! A task dragged onto the hours stays a task: it gets the day and the time it
//! was dropped on, and no length. "Block time" and the plan make events, which
//! do have one.
//!
//! Drawing is in `planner_view.rs`.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, Timelike as _, Utc};
use chrono_tz::Tz;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::*;
use takt_store::{Store, StoreError, local_days};
use takt_sync::{Command, TaskOp, TaskWriteRequest, WriteError, WriteOp, WriteOutcome};

use crate::clock;
use crate::config::PlanSettings;
use crate::draft::{DraftTime, EventDraft, local_instant};
use crate::entry::format_minutes;
use crate::free::{self, Span};
use crate::keys::{
    PlannerCancel, PlannerConfirm, PlannerEarlier, PlannerLater, PlannerNext, PlannerPrevious,
    PlannerRemove, PlannerToggle,
};
use crate::plan::{self, Pin, Plan, PlanInput, Reach};
use crate::share::{self, Format, Style};
use crate::tasks::TaskRef;
use crate::ui::editing::{Pending, calendar_choices};
use crate::ui::main_view::MainView;
use crate::ui::undo_ui::Offer;
use crate::undo::{Entry, Step, TaskWhen};
use crate::view::ViewKind;

/// Events snap to this many minutes.
const SNAP_MINUTES: i64 = 15;
/// How far the pointer must go before a press on a task becomes a drag.
const DRAG_DISTANCE: f32 = 4.;
/// How many days ahead "Block time" looks for room.
const BLOCK_DAYS: u32 = 14;
/// Free time shorter than this is not worth lighting up.
const LIGHT_MINUTES: u32 = 15;

/// The key context the grid and the main view also have while a mode is on.
pub const MODE_CONTEXT: &str = "Planning";
/// The main view's and the grid's contexts while a mode is on: their usual
/// one, and [`MODE_CONTEXT`].
pub(super) const MAIN_IN_MODE: &str = "Takt Planning";
pub(super) const GRID_IN_MODE: &str = "Grid Planning";

// ---- Settings ----

struct PlanConfig(PlanSettings);

impl Global for PlanConfig {}

/// Gives the planner the `[plan]` and `[work]` sections of config.toml.
pub fn init(settings: PlanSettings, cx: &mut App) {
    cx.set_global(PlanConfig(settings));
}

pub(super) fn settings(cx: &App) -> PlanSettings {
    cx.try_global::<PlanConfig>()
        .map(|config| config.0.clone())
        .unwrap_or_default()
}

// ---- State ----

/// What the planner holds. Everything is `Off` until a key or button asks.
#[derive(Default)]
pub(super) struct Planner {
    pub mode: Mode,
    /// A task being carried to the hours.
    pub carrying: Option<Carrying>,
    /// The one last dropped on them, until the calendar shows it.
    pub dropped: Option<Dropped>,
    /// Event writes sent for tasks, until sync answers them.
    writes: HashMap<u64, Block>,
    /// The calendar the last block went to.
    last_calendar: Option<(String, String)>,
    /// The read of busy time under way; a newer one replaces (cancels) it.
    load: Option<Task<()>>,
    generation: u64,
    /// A fixed "now", for tests.
    #[cfg(test)]
    pub clock: Option<DateTime<Utc>>,
}

impl Planner {
    /// The time plans and free time start from.
    pub(super) fn now(&self) -> DateTime<Utc> {
        #[cfg(test)]
        if let Some(clock) = self.clock {
            return clock;
        }
        clock::now()
    }
}

#[derive(Default)]
pub(super) enum Mode {
    #[default]
    Off,
    Plan(Box<PlanMode>),
    Share(Box<ShareMode>),
}

/// Where a carried task would go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Target {
    /// Over the hours.
    Time(NaiveDateTime),
    /// Over what is above them: that day, without a time.
    Day(NaiveDate),
}

/// A task that was let go over the hours.
pub(super) struct Dropped {
    /// The write that puts it there.
    write: u64,
    pub title: String,
    pub start: NaiveDateTime,
    /// Google has it; the read that shows it is under way.
    answered: bool,
}

/// A task on its way to the hours.
pub(super) struct Carrying {
    pub task: TaskRef,
    pub title: String,
    /// Where the button went down, and where the pointer is.
    pressed_at: Point<Pixels>,
    pub pointer: Point<Pixels>,
    /// Past [`DRAG_DISTANCE`]: it is a drag, not a click.
    pub moved: bool,
    /// Where it would go if dropped now.
    pub target: Option<Target>,
}

/// An event write sent for a task.
struct Block {
    task: TaskRef,
    title: String,
    start: NaiveDateTime,
    end: NaiveDateTime,
    account_id: String,
    /// Part of adding a plan, not a block of its own.
    /// The plan it was added with; `None` for a block of its own.
    batch: Option<u64>,
}

pub(super) struct PlanMode {
    pub reach: Reach,
    /// The first day with working time left, which "again" counts from.
    pub first: NaiveDate,
    pub days: (NaiveDate, NaiveDate),
    /// What events block over the days, once it is read.
    busy: Option<Vec<Span>>,
    pub include_undated: bool,
    /// Blocks the person put somewhere by hand.
    pins: Vec<Pin>,
    /// Tasks the person dropped from the plan.
    dropped: HashSet<TaskRef>,
    pub plan: Plan,
    /// A proposal being dragged to another time.
    pub moving: Option<Moving>,
    /// Writes still to be answered while adding; `None` before Add.
    pub adding: Option<Adding>,
    /// What went wrong with the last Add.
    pub error: Option<String>,
    /// The proposal the keys act on.
    pub cursor: Option<usize>,
}

pub(super) struct Moving {
    /// Which placement of the plan.
    pub index: usize,
    /// Minutes from the block's start to where it was picked up.
    grab: i64,
    pub start: NaiveDateTime,
    pub moved: bool,
}

#[derive(Default)]
pub(super) struct Adding {
    outstanding: usize,
    added: Vec<TaskRef>,
    /// Where the events that were made are, which count as busy.
    spans: Vec<Span>,
    failed: Vec<(plan::Placement, String)>,
}

/// A proposal that began this long ago is still added.
const JUST_BEGUN: TimeDelta = TimeDelta::minutes(5);

impl PlanMode {
    fn new(reach: Reach, days: (NaiveDate, NaiveDate), first: NaiveDate) -> Self {
        Self {
            reach,
            days,
            first,
            busy: None,
            include_undated: false,
            pins: Vec::new(),
            dropped: HashSet::new(),
            plan: Plan::default(),
            moving: None,
            adding: None,
            error: None,
            cursor: None,
        }
    }

    pub fn ready(&self) -> bool {
        self.busy.is_some()
    }
}

/// A free slot, or a stretch the person drew, in the share mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ShareSlot {
    pub span: Span,
    pub picked: bool,
    /// Drawn by hand, so a second click removes it.
    pub custom: bool,
}

pub(super) struct ShareMode {
    /// The days busy time and free slots are known for.
    loaded: (NaiveDate, NaiveDate),
    busy: Option<Vec<Span>>,
    pub slots: Vec<ShareSlot>,
    pub min_minutes: u32,
    pub second: Option<Tz>,
    pub style: Style,
    /// A stretch being drawn: where it began and where the pointer is.
    pub drawing: Option<(NaiveDateTime, NaiveDateTime)>,
    /// The zones the second one cycles through.
    pub zones: Vec<Tz>,
    /// The slot the keys act on.
    pub cursor: Option<Span>,
}

/// Where "Share free time" starts from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    /// All free time of the days shown, or of a week when no hours are shown.
    Shown,
    /// All free time of the shown week.
    Week,
    /// The next five working days.
    NextFive,
}

fn snap(time: NaiveDateTime) -> NaiveDateTime {
    let minutes = i64::from(time.time().num_seconds_from_midnight()) / 60;
    let snapped = (minutes + SNAP_MINUTES / 2) / SNAP_MINUTES * SNAP_MINUTES;
    time.date().and_time(chrono::NaiveTime::MIN) + TimeDelta::minutes(snapped)
}

/// The stretch a drawing from `anchor` to `current` covers: at least one
/// snap step, the anchor's step included whichever way it goes.
pub(super) fn drawn_range(
    anchor: NaiveDateTime,
    current: NaiveDateTime,
) -> (NaiveDateTime, NaiveDateTime) {
    let step = TimeDelta::minutes(SNAP_MINUTES);
    if current >= anchor {
        (anchor, current.max(anchor + step))
    } else {
        (current, anchor + step)
    }
}

fn instant(local: NaiveDateTime, tz: Tz) -> DateTime<Utc> {
    local_instant(local, tz).with_timezone(&Utc)
}

/// "Thu 14:00–14:45".
fn when_text(start: NaiveDateTime, end: NaiveDateTime, use_24h: bool) -> String {
    format!(
        "{} {}–{}",
        start.format("%a"),
        crate::entry::format_time(start.time(), use_24h),
        crate::entry::format_time(end.time(), use_24h)
    )
}

impl MainView {
    // ---- Asking ----

    /// Whether the pointer is carrying a task or moving something of a mode:
    /// only the calendar follows it.
    pub(super) fn pointer_is_dragging(&self) -> bool {
        self.planner.carrying.as_ref().is_some_and(|c| c.moved)
            || self.plan_mode().is_some_and(|mode| mode.moving.is_some())
            || self.share_mode().is_some_and(|mode| mode.drawing.is_some())
    }

    /// Whether a mode is on: the grid's normal clicks are off.
    pub(crate) fn in_mode(&self) -> bool {
        !matches!(self.planner.mode, Mode::Off)
    }

    pub(super) fn plan_mode(&self) -> Option<&PlanMode> {
        match &self.planner.mode {
            Mode::Plan(mode) => Some(mode),
            _ => None,
        }
    }

    pub(super) fn share_mode(&self) -> Option<&ShareMode> {
        match &self.planner.mode {
            Mode::Share(mode) => Some(mode),
            _ => None,
        }
    }

    fn plan_mode_mut(&mut self) -> Option<&mut PlanMode> {
        match &mut self.planner.mode {
            Mode::Plan(mode) => Some(mode),
            _ => None,
        }
    }

    fn share_mode_mut(&mut self) -> Option<&mut ShareMode> {
        match &mut self.planner.mode {
            Mode::Share(mode) => Some(mode),
            _ => None,
        }
    }

    // ---- Leaving ----

    /// Ends the mode, sending nothing.
    pub(crate) fn leave_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.in_mode() {
            return;
        }
        self.planner.mode = Mode::Off;
        self.planner.load = None;
        self.planner.generation += 1;
        self.focus_view(window, cx);
        cx.notify();
    }

    pub(super) fn on_planner_cancel(
        &mut self,
        _: &PlannerCancel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_mode(window, cx);
    }

    pub(super) fn on_planner_confirm(
        &mut self,
        _: &PlannerConfirm,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.planner.mode {
            Mode::Plan(_) => self.add_plan(window, cx),
            Mode::Share(_) => self.copy_share(window, cx),
            Mode::Off => {}
        }
    }

    /// A reload landed: a mode needs the grid, and share mode needs the free
    /// time of days it did not know yet.
    pub(super) fn planner_after_reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // What the tasks were planned into may have changed.
        if self.tasks_visible() {
            self.tasks.update(cx, |panel, cx| panel.reload(cx));
        }
        if !self.in_mode() {
            return;
        }
        let snapshot = &self.model.read(cx).snapshot;
        if !snapshot.view.has_time_grid() {
            return self.leave_mode(window, cx);
        }
        if matches!(self.planner.mode, Mode::Share(_)) {
            self.share_extend(window, cx);
        } else {
            self.refresh_plan(window, cx);
        }
    }

    /// Reads busy time again and works the plan out again, keeping what the
    /// person pinned and dropped. Not while adding: the plan is being sent.
    /// Working a plan out does not reload anything, so this cannot loop.
    fn refresh_plan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mode) = self.plan_mode() else {
            return;
        };
        if mode.adding.is_some() {
            return;
        }
        let days = mode.days;
        self.read_busy(days, window, cx, |view, busy, _, cx| {
            let Some(mode) = view.plan_mode_mut() else {
                return;
            };
            mode.busy = Some(busy);
            view.replan_unless_moving(cx);
        });
    }

    /// The tasks were read again: what is planned follows them.
    pub(super) fn planner_after_tasks(&mut self, cx: &mut Context<Self>) {
        if self
            .plan_mode()
            .is_some_and(|mode| mode.adding.is_none() && mode.ready())
        {
            self.replan_unless_moving(cx);
        }
    }

    /// For news from outside. A proposal in the person's hand is known by its
    /// place in the plan, so the plan holds still until it is let go, which
    /// works it out again.
    fn replan_unless_moving(&mut self, cx: &mut Context<Self>) {
        if self.plan_mode().is_some_and(|mode| mode.moving.is_none()) {
            self.replan(cx);
        }
    }

    // ---- Reading busy time ----

    /// Reads what events block over `days` in the background, then runs `then`.
    fn read_busy(
        &mut self,
        days: (NaiveDate, NaiveDate),
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, Vec<Span>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.planner.generation += 1;
        let generation = self.planner.generation;
        let model = self.model.read(cx);
        let (db, tz) = (model.db().to_path_buf(), model.tz);
        // A day either side: an event that began the evening before.
        let (from, to) = (days.0 - TimeDelta::days(1), days.1 + TimeDelta::days(2));
        let job = cx.background_spawn(async move {
            let store = Store::open_read_only(&db)?;
            let occurrences = store.occurrences(&local_days(from, to, tz), tz)?;
            Ok::<_, StoreError>(free::merge(free::busy_spans(&occurrences, tz)))
        });
        self.planner.load = Some(cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |view, window, cx| {
                if view.planner.generation != generation {
                    return;
                }
                view.planner.load = None;
                match result {
                    Ok(busy) => then(view, busy, window, cx),
                    Err(error) => {
                        tracing::error!(%error, "cannot read the cache for a plan");
                        view.leave_mode(window, cx);
                        view.notice(format!("Cannot read the local cache: {error}"), window, cx);
                    }
                }
            });
        }));
    }

    /// Shows a day or week with time, for a mode that needs one.
    fn show_hours(
        &mut self,
        day: NaiveDate,
        week: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.model.read(cx).view();
        let wanted = match (view, week) {
            (_, true) => ViewKind::Week,
            (view, false) if view.has_time_grid() => view,
            _ => ViewKind::Day,
        };
        if wanted != view {
            self.show_view(wanted, window, cx);
        }
        self.go_to(day, window, cx);
    }

    /// Scrolls the hours so the start of the working day is on top.
    fn scroll_to_work(&mut self, cx: &mut Context<Self>) {
        let hours = settings(cx).hours;
        let start = f32::from(u8::try_from(hours.start.hour()).unwrap_or(9));
        let top = ((start - 0.5).max(0.)) * crate::ui::look::hour_height(cx);
        self.grid_scroll.set_offset(point(px(0.), px(-top)));
    }

    // ---- Plan my day ----

    /// Starts a plan over `reach`: proposals are worked out and drawn, and
    /// nothing is sent until Add.
    pub(crate) fn start_plan(&mut self, reach: Reach, window: &mut Window, cx: &mut Context<Self>) {
        if !self.editor_is_free(window, cx) {
            return;
        }
        let settings = settings(cx);
        let model = self.model.read(cx);
        let (tz, week_start) = (model.tz, model.week_start());
        let first = free::first_day(self.planner.now(), tz, &settings.hours);
        let days = plan::days_for(reach, first, &settings.hours, week_start);
        self.planner.mode = Mode::Plan(Box::new(PlanMode::new(reach, days, first)));
        self.planner.carrying = None;
        self.show_hours(days.0, reach == Reach::Week, window, cx);
        self.scroll_to_work(cx);
        self.focus_view(window, cx);
        self.read_busy(days, window, cx, |view, busy, _, cx| {
            if let Some(mode) = view.plan_mode_mut() {
                mode.busy = Some(busy);
            }
            view.replan(cx);
        });
        cx.notify();
    }

    /// Works the plan out again from the tasks, the busy time, and what the
    /// person pinned and dropped.
    fn replan(&mut self, cx: &mut Context<Self>) {
        let settings = settings(cx);
        let tz = self.model.read(cx).tz;
        let now = self.planner.now();
        let panel = self.tasks.read(cx);
        let planned = panel.planned_tasks();
        let candidates = plan::candidates(&panel.lists, settings.block_minutes, &planned);
        let Some(mode) = self.plan_mode_mut() else {
            return;
        };
        let Some(busy) = &mode.busy else {
            return;
        };
        let at_cursor = mode
            .cursor
            .and_then(|cursor| mode.plan.placements.get(cursor))
            .map(|placement| (placement.task.clone(), placement.part));
        mode.plan = plan::plan(&PlanInput {
            candidates: &candidates,
            busy,
            days: mode.days,
            now,
            tz,
            hours: &settings.hours,
            break_minutes: settings.break_minutes,
            max_minutes: settings.max_minutes,
            include_undated: mode.include_undated,
            pins: &mode.pins,
            dropped: &mode.dropped,
        });
        // The cursor stays on its task. When that one is gone, it is on the
        // one that took its place.
        let placements = &mode.plan.placements;
        mode.cursor = at_cursor
            .and_then(|(task, part)| {
                placements
                    .iter()
                    .position(|p| p.task == task && p.part == part)
                    .or_else(|| placements.iter().position(|p| p.task == task))
            })
            .or(mode.cursor.filter(|cursor| *cursor < placements.len()));
        cx.notify();
    }

    /// Switches the plan's range: "Again tomorrow", "This week".
    pub(crate) fn plan_reach(&mut self, reach: Reach, window: &mut Window, cx: &mut Context<Self>) {
        if self.plan_mode().is_some_and(|mode| mode.adding.is_some()) {
            return;
        }
        self.start_plan(reach, window, cx);
    }

    pub(crate) fn plan_toggle_undated(&mut self, cx: &mut Context<Self>) {
        if let Some(mode) = self.plan_mode_mut() {
            mode.include_undated = !mode.include_undated;
        }
        self.replan(cx);
    }

    /// The × on a proposal: the task is left out of this plan.
    pub(crate) fn plan_drop(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(mode) = self.plan_mode_mut() else {
            return;
        };
        if mode.adding.is_some() {
            return;
        }
        let Some(placement) = mode.plan.placements.get(index).cloned() else {
            return;
        };
        mode.pins.retain(|pin| pin.task != placement.task);
        mode.dropped.insert(placement.task);
        self.replan(cx);
    }

    /// The button went down on a proposal: it may be dragged.
    pub(crate) fn plan_press(
        &mut self,
        index: usize,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(at) = self.time_at(position, cx) else {
            return;
        };
        let tz = self.model.read(cx).tz;
        let Some(mode) = self.plan_mode_mut() else {
            return;
        };
        if mode.adding.is_some() {
            return;
        }
        let Some(placement) = mode.plan.placements.get(index) else {
            return;
        };
        let start = placement.span.start.with_timezone(&tz).naive_local();
        mode.moving = Some(Moving {
            index,
            grab: (at - start).num_minutes(),
            start,
            moved: false,
        });
    }

    pub(super) fn plan_move_to(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let at = self.time_at(position, cx);
        let Some(mode) = self.plan_mode_mut() else {
            return;
        };
        let (Some(at), Some(moving)) = (at, mode.moving.as_mut()) else {
            return;
        };
        let start = snap(at - TimeDelta::minutes(moving.grab));
        if start != moving.start {
            moving.start = start;
            moving.moved = true;
            cx.notify();
        }
    }

    pub(super) fn plan_move_end(&mut self, cx: &mut Context<Self>) {
        let Some(mode) = self.plan_mode_mut() else {
            return;
        };
        let Some(moving) = mode.moving.take() else {
            return;
        };
        if !moving.moved {
            return self.replan(cx);
        }
        self.pin_to(moving.index, moving.start, cx);
    }

    /// Puts proposal `index` at `start`, where it stays whatever else changes.
    fn pin_to(&mut self, index: usize, start: NaiveDateTime, cx: &mut Context<Self>) {
        let tz = self.model.read(cx).tz;
        let Some(mode) = self.plan_mode_mut() else {
            return;
        };
        let Some(placement) = mode.plan.placements.get(index).cloned() else {
            return;
        };
        let start = instant(start, tz);
        let span = Span::new(start, start + (placement.span.end - placement.span.start));
        // The block it was, when it was one the person had placed already.
        mode.pins
            .retain(|pin| !(pin.task == placement.task && pin.span == placement.span));
        mode.pins.push(Pin {
            task: placement.task.clone(),
            title: placement.title,
            span,
        });
        self.replan(cx);
        // The cursor follows it to where it went.
        if let Some(mode) = self.plan_mode_mut() {
            mode.cursor = mode
                .plan
                .placements
                .iter()
                .position(|p| p.task == placement.task && p.span == span);
        }
    }

    /// Enter or Add: every proposal becomes an event.
    pub(crate) fn add_plan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mode) = self.plan_mode() else {
            return;
        };
        if mode.adding.is_some() || mode.plan.placements.is_empty() {
            return;
        }
        let placements = mode.plan.placements.clone();
        let tz = self.model.read(cx).tz;
        // A time that has gone by is no place for an event. One that has only
        // just begun is: the person looked at the plan for a moment.
        let now = self.planner.now() - JUST_BEGUN;
        if placements
            .iter()
            .any(|placement| placement.span.start < now)
        {
            if let Some(mode) = self.plan_mode_mut() {
                mode.pins.retain(|pin| pin.span.start >= now);
            }
            self.replan(cx);
            return self.notice(
                "Some times have passed, so the plan was worked out again. Check it, then add.",
                window,
                cx,
            );
        }
        let batch = Some(self.planner.generation);
        let mut outstanding = 0;
        let mut failed = Vec::new();
        for placement in placements {
            let (start, end) = placement.span.local(tz);
            match self.send_block(&placement.task, &placement.title, start, end, batch, cx) {
                Ok(()) => outstanding += 1,
                Err(message) => failed.push((placement, message)),
            }
        }
        let Some(mode) = self.plan_mode_mut() else {
            return;
        };
        mode.error = None;
        mode.adding = Some(Adding {
            outstanding,
            added: Vec::new(),
            spans: Vec::new(),
            failed,
        });
        if outstanding == 0 {
            self.finish_adding(window, cx);
        }
        cx.notify();
    }

    /// All the writes of Add are answered: leave if they all worked, else
    /// stay with what did not, and say which.
    fn finish_adding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mode) = self.plan_mode_mut() else {
            return;
        };
        let Some(adding) = mode.adding.take() else {
            return;
        };
        let added = adding.added.len();
        if adding.failed.is_empty() {
            self.leave_mode(window, cx);
            return self.show_undo_notice(
                match added {
                    1 => "Added 1 event".to_owned(),
                    n => format!("Added {n} events"),
                },
                window,
                cx,
            );
        }
        let names: Vec<String> = adding
            .failed
            .iter()
            .map(|(placement, _)| placement.title.clone())
            .collect();
        let reason = adding.failed[0].1.clone();
        let message = format!(
            "{} {} not added: {reason}",
            names.join(", "),
            if names.len() == 1 { "was" } else { "were" }
        );
        mode.pins = adding
            .failed
            .iter()
            .map(|(placement, _)| Pin {
                task: placement.task.clone(),
                title: placement.title.clone(),
                span: placement.span,
            })
            .collect();
        mode.dropped.extend(adding.added);
        // The events just made are busy time, whether or not the cache has
        // them yet.
        if let Some(busy) = mode.busy.take() {
            mode.busy = Some(free::merge(busy.into_iter().chain(adding.spans).collect()));
        }
        mode.error = Some(message.clone());
        self.replan(cx);
        self.refresh_plan(window, cx);
        self.notice(message, window, cx);
    }

    // ---- Dragging a task to the hours ----

    /// The button went down on a task: it may be carried to the hours.
    pub(crate) fn begin_carry(
        &mut self,
        task: TaskRef,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if self.in_mode() {
            return;
        }
        let minutes = settings(cx).block_minutes;
        let Some((title, _)) = self.tasks.read(cx).block_of(&task, minutes) else {
            return;
        };
        self.planner.carrying = Some(Carrying {
            task,
            title,
            pressed_at: position,
            pointer: position,
            moved: false,
            target: None,
        });
    }

    /// The time or the day the pointer is over, in the day and week views.
    fn carry_target(&self, position: Point<Pixels>, cx: &App) -> Option<Target> {
        if !self.model.read(cx).snapshot.view.has_time_grid() {
            return None;
        }
        // The hours as they are on screen, not the part scrolled away.
        let shown = self.grid_scroll.bounds();
        if self.time_area.get()?.contains(&position) && shown.contains(&position) {
            let at = self.time_at(position, cx)?;
            // The end of the day is not the next one's start.
            let last =
                at.date().and_time(NaiveTime::MIN) + TimeDelta::minutes(24 * 60 - SNAP_MINUTES);
            return Some(Target::Time(snap(at).min(last)));
        }
        // From the all-day events down to the hours: those and the tasks.
        let heads = self.day_area.get()?;
        let over = (heads.left()..heads.right()).contains(&position.x)
            && (heads.top()..shown.top()).contains(&position.y);
        over.then(|| self.day_at(position, cx).map(Target::Day))?
    }

    /// The pointer moved, or the button was let go somewhere unseen.
    pub(super) fn carry_to(
        &mut self,
        position: Point<Pixels>,
        pressed: bool,
        cx: &mut Context<Self>,
    ) {
        if !pressed {
            self.planner.carrying = None;
            cx.notify();
            return;
        }
        let target = self.carry_target(position, cx);
        let Some(carrying) = &mut self.planner.carrying else {
            return;
        };
        let (dx, dy) = (
            f32::from(position.x - carrying.pressed_at.x),
            f32::from(position.y - carrying.pressed_at.y),
        );
        carrying.pointer = position;
        if !carrying.moved && dx.hypot(dy) < DRAG_DISTANCE {
            return;
        }
        carrying.moved = true;
        carrying.target = target;
        cx.notify();
    }

    /// The button came up: a task over the hours or a day goes there.
    pub(super) fn carry_end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(carrying) = self.planner.carrying.take() else {
            return;
        };
        cx.notify();
        let (true, Some(target)) = (carrying.moved, carrying.target) else {
            return;
        };
        let after = match target {
            Target::Time(start) => (Some(start.date()), Some(start.time())),
            Target::Day(day) => (Some(day), None),
        };
        let Some(before) = self.tasks.read(cx).when_of(&carrying.task) else {
            return;
        };
        if before == after {
            return;
        }
        let use_24h = self.model.read(cx).snapshot.use_24h;
        let label = match target {
            Target::Time(start) => format!(
                "Moved to {} {}",
                start.format("%a"),
                crate::entry::format_time(start.time(), use_24h)
            ),
            Target::Day(day) => format!("Moved to {}", day.format("%a %-d %b")),
        };
        let entry = Entry {
            account_id: carrying.task.account_id.clone(),
            calendar_id: carrying.task.list_id.clone(),
            event_id: carrying.task.task_id.clone(),
            label,
            etag: None,
            step: Step::Reschedule { before, after },
            has_guests: false,
            group: None,
        };
        let Some(write) =
            self.send_schedule(&carrying.task, after, Pending::Schedule(Box::new(entry)))
        else {
            return self.notice("The task was not moved: sync is not running.", window, cx);
        };
        self.planner.dropped = match target {
            Target::Time(start) => Some(Dropped {
                write,
                title: carrying.title,
                start,
                answered: false,
            }),
            Target::Day(_) => None,
        };
    }

    /// Sends the day and time a task goes on; the ID of the write, or `None`
    /// when sync is not there to take it.
    fn send_schedule(
        &mut self,
        task: &TaskRef,
        (due, time): TaskWhen,
        pending: Pending,
    ) -> Option<u64> {
        self.next_write += 1;
        let id = self.next_write;
        let write = TaskWriteRequest {
            id,
            account_id: task.account_id.clone(),
            list_id: task.list_id.clone(),
            op: TaskOp::Schedule {
                task_id: task.task_id.clone(),
                due,
                time,
            },
        };
        if self
            .commands
            .try_send(Command::WriteTask(Box::new(write)))
            .is_err()
        {
            tracing::error!("sync is not running; the task was not sent");
            return None;
        }
        self.pending.insert(id, pending);
        Some(id)
    }

    /// Google answered a drop.
    pub(super) fn on_scheduled(
        &mut self,
        id: u64,
        entry: Entry,
        result: &Result<WriteOutcome, WriteError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let loading = self.model.read(cx).is_loading();
        if let Some(dropped) = self.planner.dropped.as_mut().filter(|d| d.write == id) {
            dropped.answered = true;
            if result.is_err() || !loading {
                self.planner.dropped = None;
            }
        }
        match result {
            Ok(_) => self.made(entry, window, cx),
            Err(error) => self.notice(format!("The task was not moved: {error}."), window, cx),
        }
        cx.notify();
    }

    /// A read landed: a dropped task whose write was answered is now drawn
    /// where it was dropped.
    pub(super) fn settle_dropped(&mut self) {
        if self.planner.dropped.as_ref().is_some_and(|d| d.answered) {
            self.planner.dropped = None;
        }
    }

    /// Puts a task back where it was before it was dropped.
    pub(super) fn unschedule(
        &mut self,
        entry: Entry,
        before: TaskWhen,
        after: TaskWhen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let task = TaskRef {
            account_id: entry.account_id.clone(),
            list_id: entry.calendar_id.clone(),
            task_id: entry.event_id.clone(),
        };
        // Google does not guard changes to tasks: look for others here.
        if self.tasks.read(cx).when_of(&task) != Some(after) {
            return self.notice(
                "Could not undo: the task changed since it was moved.",
                window,
                cx,
            );
        }
        let sent = self.send_schedule(&task, before, Pending::Undo(Box::new(entry)));
        if sent.is_none() {
            self.notice("Could not undo: sync is not running.", window, cx);
        }
    }

    /// The calendar a block for `account_id` goes to: the one the last block
    /// went to, else the account's main calendar.
    fn block_calendar(&self, account_id: &str, cx: &App) -> Option<(String, String)> {
        let snapshot = &self.model.read(cx).snapshot;
        let mut choices = calendar_choices(snapshot, Some(account_id));
        if choices.is_empty() {
            choices = calendar_choices(snapshot, None);
        }
        let last = self.planner.last_calendar.as_ref();
        choices
            .iter()
            .find(|c| last.is_some_and(|(a, cal)| *a == c.account_id && *cal == c.calendar_id))
            .or_else(|| choices.iter().find(|c| c.primary))
            .or_else(|| choices.first())
            .map(|c| (c.account_id.clone(), c.calendar_id.clone()))
    }

    /// Creates an event for a task, linked to it. The answer comes later.
    fn send_block(
        &mut self,
        task: &TaskRef,
        title: &str,
        start: NaiveDateTime,
        end: NaiveDateTime,
        batch: Option<u64>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let tz = self.model.read(cx).tz;
        let (account_id, calendar_id) = self
            .block_calendar(&task.account_id, cx)
            .ok_or("There is no calendar you can add events to.")?;
        let mut draft = EventDraft::new(DraftTime::Timed {
            start,
            end,
            zone: tz,
        });
        draft.summary = title.to_owned();
        let mut body = draft.insert_body("");
        body["extendedProperties"] = serde_json::json!({"private": {
            takt_store::TASK_PROPERTY: task.task_id,
            takt_store::LIST_PROPERTY: task.list_id,
        }});
        let id = self.send_write(
            account_id.clone(),
            calendar_id,
            WriteOp::Create { body },
            false,
            Pending::Quick {
                failed: "The event was not added",
                closes_editor: None,
            },
        );
        self.planner.writes.insert(
            id,
            Block {
                task: task.clone(),
                title: title.to_owned(),
                start,
                end,
                account_id,
                batch,
            },
        );
        Ok(())
    }

    /// Sync answered a write. False when it was not a task's block.
    pub(super) fn on_block_done(
        &mut self,
        id: u64,
        result: &Result<WriteOutcome, WriteError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(block) = self.planner.writes.remove(&id) else {
            return false;
        };
        // This view keeps the answer, not the generic handler.
        self.pending.remove(&id);
        let (use_24h, tz) = {
            let model = self.model.read(cx);
            (model.snapshot.use_24h, model.tz)
        };
        let when = when_text(block.start, block.end, use_24h);
        let offer = Offer {
            label: match block.batch {
                Some(_) => "Added the plan".into(),
                None => format!("Blocked {when} for {}", block.title),
            },
            group: block.batch,
        };
        self.offer_undo(id, result, Some(offer), window, cx);
        match result {
            Ok(outcome) => {
                self.planner.last_calendar =
                    Some((block.account_id.clone(), outcome.calendar_id.clone()));
                self.tasks.update(cx, |panel, cx| panel.reload(cx));
                if let Some(adding) = self.plan_mode_mut().and_then(|mode| mode.adding.as_mut()) {
                    adding.outstanding = adding.outstanding.saturating_sub(1);
                    adding.added.push(block.task);
                    adding
                        .spans
                        .push(Span::new(instant(block.start, tz), instant(block.end, tz)));
                }
            }
            Err(error) => {
                let message = format!("{error}.");
                if let Some(adding) = self.plan_mode_mut().and_then(|mode| mode.adding.as_mut()) {
                    adding.outstanding = adding.outstanding.saturating_sub(1);
                    let span = Span::new(instant(block.start, tz), instant(block.end, tz));
                    adding.failed.push((
                        plan::Placement {
                            task: block.task,
                            title: block.title,
                            span,
                            part: None,
                            pinned: false,
                        },
                        message,
                    ));
                } else {
                    self.notice(
                        format!("{} was not planned: {message}", block.title),
                        window,
                        cx,
                    );
                }
            }
        }
        if self
            .plan_mode()
            .and_then(|mode| mode.adding.as_ref())
            .is_some_and(|adding| adding.outstanding == 0)
        {
            self.finish_adding(window, cx);
        }
        cx.notify();
        true
    }

    // ---- Block time ----

    /// `b` on a task: it goes into the next free slot that holds it.
    pub(crate) fn block_time(
        &mut self,
        task: TaskRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A mode is reading busy time of its own.
        if self.in_mode() {
            return;
        }
        let settings = settings(cx);
        let Some((title, minutes)) = self.tasks.read(cx).block_of(&task, settings.block_minutes)
        else {
            return;
        };
        let model = self.model.read(cx);
        let tz = model.tz;
        let now = self.planner.now();
        let first = free::first_day(now, tz, &settings.hours);
        let days = (first, first + TimeDelta::days(i64::from(BLOCK_DAYS)));
        self.read_busy(days, window, cx, move |view, busy, window, cx| {
            let slot = plan::next_slot(&busy, first, BLOCK_DAYS, minutes, &settings, tz, now);
            let Some(slot) = slot else {
                return view.notice(
                    format!(
                        "No free time of {} in the next {BLOCK_DAYS} days.",
                        format_minutes(minutes.into())
                    ),
                    window,
                    cx,
                );
            };
            let (start, end) = slot.local(tz);
            if let Err(message) = view.send_block(&task, &title, start, end, None, cx) {
                view.notice(message, window, cx);
            }
        });
    }

    // ---- Share free time ----

    /// Starts picking free time to copy as text.
    pub(crate) fn start_share(
        &mut self,
        preset: Preset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.editor_is_free(window, cx) {
            return;
        }
        let settings = settings(cx);
        let model = self.model.read(cx);
        let tz = model.tz;
        let configured = model.secondary_tz();
        let first = free::first_day(self.planner.now(), tz, &settings.hours);
        let shown = model.view().has_time_grid();
        let week = crate::view::visible_days(ViewKind::Week, model.anchor(), model.week_start());
        // The days it covers, and the day to show them from, if the view
        // has to change for it.
        let ((from, last), show) = match preset {
            Preset::Shown if shown => ((model.from, model.to - TimeDelta::days(1)), None),
            Preset::Shown => ((week.0, week.1 - TimeDelta::days(1)), Some(model.anchor())),
            Preset::Week => ((week.0, week.1 - TimeDelta::days(1)), Some(model.anchor())),
            Preset::NextFive => {
                let days = share::working_days(first, &settings.hours, 5);
                let from = days.first().copied().unwrap_or(first);
                ((from, days.last().copied().unwrap_or(first)), Some(from))
            }
        };
        let shown_days = (from, last.max(from));
        self.planner.mode = Mode::Share(Box::new(ShareMode {
            loaded: shown_days,
            busy: None,
            slots: Vec::new(),
            min_minutes: 30,
            second: None,
            style: Style::Plain,
            drawing: None,
            zones: share::zone_choices(tz, configured),
            cursor: None,
        }));
        self.planner.carrying = None;
        if let Some(day) = show {
            self.show_hours(day, true, window, cx);
        }
        self.scroll_to_work(cx);
        self.focus_view(window, cx);
        self.read_busy(shown_days, window, cx, move |view, busy, _, cx| {
            if let Some(mode) = view.share_mode_mut() {
                mode.busy = Some(busy);
                mode.slots = Vec::new();
            }
            view.share_fill(shown_days, true, cx);
        });
        cx.notify();
    }

    /// Adds the free slots of `days` that are not there yet; `picked` says
    /// whether they start picked.
    fn share_fill(&mut self, days: (NaiveDate, NaiveDate), picked: bool, cx: &mut Context<Self>) {
        let settings = settings(cx);
        let tz = self.model.read(cx).tz;
        let now = self.planner.now();
        let Some(mode) = self.share_mode_mut() else {
            return;
        };
        let Some(busy) = &mode.busy else {
            return;
        };
        let free = free::free_by_day(
            busy,
            days.0,
            days.1,
            &settings.hours,
            tz,
            now,
            LIGHT_MINUTES,
        );
        for (_, slots) in free {
            for span in slots {
                if !mode.slots.iter().any(|slot| slot.span == span) {
                    mode.slots.push(ShareSlot {
                        span,
                        picked,
                        custom: false,
                    });
                }
            }
        }
        mode.slots
            .sort_by_key(|slot| (slot.span.start, slot.span.end));
        cx.notify();
    }

    /// The shown days have moved: free time of days not read yet is read.
    fn share_extend(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let model = self.model.read(cx);
        let shown = (model.from, (model.to - TimeDelta::days(1)).max(model.from));
        let Some(mode) = self.share_mode() else {
            return;
        };
        let (from, to) = mode.loaded;
        if mode.busy.is_none() || (shown.0 >= from && shown.1 <= to) {
            return;
        }
        let all = (from.min(shown.0), to.max(shown.1));
        if let Some(mode) = self.share_mode_mut() {
            mode.loaded = all;
        }
        self.read_busy(all, window, cx, move |view, busy, _, cx| {
            if let Some(mode) = view.share_mode_mut() {
                mode.busy = Some(busy);
            }
            view.share_fill(all, false, cx);
        });
    }

    /// A press in share mode: on a slot it takes or leaves it; elsewhere it
    /// starts drawing a stretch of your own.
    pub(crate) fn share_press(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(at) = self.time_at(position, cx) else {
            return;
        };
        let tz = self.model.read(cx).tz;
        let Some(mode) = self.share_mode_mut() else {
            return;
        };
        let min = mode.min_minutes;
        let hit = mode.slots.iter().rposition(|slot| {
            let (start, end) = slot.span.local(tz);
            (slot.custom || slot.span.minutes() >= i64::from(min)) && start <= at && at < end
        });
        match hit {
            Some(ix) if mode.slots[ix].custom => {
                mode.slots.remove(ix);
            }
            Some(ix) => mode.slots[ix].picked = !mode.slots[ix].picked,
            None => {
                let from = snap(at - TimeDelta::minutes(SNAP_MINUTES / 2));
                mode.drawing = Some((from, from));
            }
        }
        cx.notify();
    }

    fn share_draw_to(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let at = self.time_at(position, cx).map(snap);
        let Some(mode) = self.share_mode_mut() else {
            return;
        };
        if let (Some(at), Some((_, current))) = (at, &mut mode.drawing)
            && *current != at
        {
            *current = at;
            cx.notify();
        }
    }

    fn share_draw_end(&mut self, cx: &mut Context<Self>) {
        let tz = self.model.read(cx).tz;
        let Some(mode) = self.share_mode_mut() else {
            return;
        };
        let Some((anchor, current)) = mode.drawing.take() else {
            return;
        };
        let (from, to) = drawn_range(anchor, current);
        // A press that did not go anywhere draws nothing.
        if (to - from).num_minutes() > SNAP_MINUTES {
            mode.slots.push(ShareSlot {
                span: Span::new(instant(from, tz), instant(to, tz)),
                picked: true,
                custom: true,
            });
        }
        cx.notify();
    }

    pub(crate) fn share_min(&mut self, minutes: u32, cx: &mut Context<Self>) {
        if let Some(mode) = self.share_mode_mut() {
            mode.min_minutes = minutes;
        }
        cx.notify();
    }

    pub(crate) fn share_style(&mut self, style: Style, cx: &mut Context<Self>) {
        if let Some(mode) = self.share_mode_mut() {
            mode.style = style;
        }
        cx.notify();
    }

    /// Cycles the second zone: none, then each of the choices.
    pub(crate) fn share_cycle_zone(&mut self, cx: &mut Context<Self>) {
        if let Some(mode) = self.share_mode_mut() {
            let next = match mode.second {
                None => mode.zones.first().copied(),
                Some(zone) => mode
                    .zones
                    .iter()
                    .position(|z| *z == zone)
                    .and_then(|ix| mode.zones.get(ix + 1).copied()),
            };
            mode.second = next;
        }
        cx.notify();
    }

    /// Picks everything free of the days read so far, or nothing.
    pub(crate) fn share_preset(
        &mut self,
        preset: Preset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_share(preset, window, cx);
    }

    /// The text for what is picked, as it would be copied now.
    pub(super) fn share_text(&self, cx: &App) -> String {
        let Some(mode) = self.share_mode() else {
            return String::new();
        };
        let model = self.model.read(cx);
        let picked = |custom: bool| -> Vec<Span> {
            mode.slots
                .iter()
                .filter(|slot| slot.picked && slot.custom == custom)
                .map(|slot| slot.span)
                .collect()
        };
        // The minimum hides short gaps of free time; a stretch the person
        // drew is theirs, however short.
        let mut spans = share::clean(&picked(false), mode.min_minutes);
        spans.extend(picked(true));
        share::text(
            &share::clean(&spans, 0),
            &Format {
                tz: model.tz,
                second: mode.second,
                style: mode.style,
                use_24h: model.snapshot.use_24h,
            },
        )
    }

    /// Enter or Copy: the text goes to the clipboard and the mode ends.
    pub(crate) fn copy_share(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.share_text(cx);
        if text.is_empty() {
            return self.notice("Pick some free time first.", window, cx);
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.leave_mode(window, cx);
        window.push_notification(Notification::success("Copied your free time."), cx);
    }

    // ---- Presses and drags the grid hands over ----

    /// A press on the hours while a mode is on. True when it was one.
    pub(crate) fn mode_press(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        match self.planner.mode {
            Mode::Off => false,
            Mode::Plan(_) => true,
            Mode::Share(_) => {
                self.share_press(position, cx);
                true
            }
        }
    }

    /// The pointer moved; true when a mode's drag took it.
    pub(super) fn mode_drag_to(
        &mut self,
        position: Point<Pixels>,
        pressed: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        // A button went down on a task in the panel.
        if self.tasks.read(cx).has_press() {
            let down = self.tasks.update(cx, |panel, _| panel.take_pressed());
            if let Some((task, at)) = down.filter(|_| pressed) {
                self.begin_carry(task, at, cx);
            }
        }
        if self.planner.carrying.is_some() {
            self.carry_to(position, pressed, cx);
            return true;
        }
        let moving = self.plan_mode().is_some_and(|mode| mode.moving.is_some());
        let drawing = self.share_mode().is_some_and(|mode| mode.drawing.is_some());
        if !pressed && (moving || drawing) {
            // Let go somewhere unseen: what was moved stays where it was.
            if let Some(mode) = self.plan_mode_mut() {
                mode.moving = None;
                self.replan(cx);
            }
            if let Some(mode) = self.share_mode_mut() {
                mode.drawing = None;
            }
            cx.notify();
            return true;
        }
        if moving {
            self.plan_move_to(position, cx);
        } else if drawing {
            self.share_draw_to(position, cx);
        }
        moving || drawing
    }

    /// The button came up; true when a mode's drag ended.
    pub(super) fn mode_drag_end(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // A press on a task that never became a drag is a click.
        if self.tasks.read(cx).has_press() {
            self.tasks.update(cx, |panel, _| panel.take_pressed());
        }
        if self.planner.carrying.is_some() {
            self.carry_end(window, cx);
            return true;
        }
        if self.plan_mode().is_some_and(|mode| mode.moving.is_some()) {
            self.plan_move_end(cx);
            return true;
        }
        if self.share_mode().is_some_and(|mode| mode.drawing.is_some()) {
            self.share_draw_end(cx);
            return true;
        }
        false
    }

    /// A stretch drawn by hand, as a drag would leave it.
    #[cfg(test)]
    pub(super) fn draw_stretch(&mut self, span: Span) {
        if let Some(mode) = self.share_mode_mut() {
            mode.slots.push(ShareSlot {
                span,
                picked: true,
                custom: true,
            });
        }
    }

    /// The day of the week, for tests and labels.
    #[cfg(test)]
    pub(super) fn plan_days(&self) -> Option<(NaiveDate, NaiveDate)> {
        self.plan_mode().map(|mode| mode.days)
    }
}

// ---- By key ----

impl MainView {
    /// What Tab walks over, in time order: the proposals, or the free slots
    /// and stretches, that are on the shown days. Plan gives indexes of
    /// placements, share of slots.
    fn cursor_targets(&self, cx: &App) -> Vec<usize> {
        let model = self.model.read(cx);
        let (tz, from, to) = (model.tz, model.from, model.to);
        let shown = |start: DateTime<Utc>| {
            let day = start.with_timezone(&tz).date_naive();
            day >= from && day < to
        };
        match &self.planner.mode {
            Mode::Off => Vec::new(),
            Mode::Plan(mode) => (0..mode.plan.placements.len())
                .filter(|ix| shown(mode.plan.placements[*ix].span.start))
                .collect(),
            Mode::Share(mode) => (0..mode.slots.len())
                .filter(|ix| {
                    let slot = &mode.slots[*ix];
                    (slot.custom || slot.span.minutes() >= i64::from(mode.min_minutes))
                        && shown(slot.span.start)
                })
                .collect(),
        }
    }

    /// Where the keys are, as an index into `cursor_targets`.
    fn cursor_position(&self, targets: &[usize]) -> Option<usize> {
        let at = match &self.planner.mode {
            Mode::Off => return None,
            Mode::Plan(mode) => mode.cursor,
            Mode::Share(mode) => mode
                .cursor
                .and_then(|span| mode.slots.iter().position(|slot| slot.span == span)),
        }?;
        targets.iter().position(|target| *target == at)
    }

    fn step_cursor(&mut self, delta: isize, cx: &mut Context<Self>) {
        let targets = self.cursor_targets(cx);
        if targets.is_empty() {
            return;
        }
        let len = targets.len() as isize;
        let next = match self.cursor_position(&targets) {
            Some(ix) => (ix as isize + delta).rem_euclid(len),
            None if delta >= 0 => 0,
            None => len - 1,
        };
        let target = targets[next as usize];
        match &mut self.planner.mode {
            Mode::Plan(mode) => mode.cursor = Some(target),
            Mode::Share(mode) => mode.cursor = Some(mode.slots[target].span),
            Mode::Off => {}
        }
        self.reveal_cursor(cx);
        cx.notify();
    }

    /// Scrolls the hours so what the keys are on can be seen.
    fn reveal_cursor(&mut self, cx: &mut Context<Self>) {
        let tz = self.model.read(cx).tz;
        let start = match &self.planner.mode {
            Mode::Plan(mode) => mode
                .cursor
                .and_then(|ix| mode.plan.placements.get(ix))
                .map(|p| p.span.start),
            Mode::Share(mode) => mode.cursor.map(|span| span.start),
            Mode::Off => None,
        };
        let (Some(start), height) = (start, f32::from(self.grid_scroll.bounds().size.height))
        else {
            return;
        };
        if height <= 0. {
            return;
        }
        let top = f32::from(
            u16::try_from(start.with_timezone(&tz).time().num_seconds_from_midnight() / 60)
                .unwrap_or(0),
        ) / 60.
            * crate::ui::look::hour_height(cx);
        let seen = -f32::from(self.grid_scroll.offset().y);
        // The bar covers the bottom of the hours.
        if top < seen + 24. || top > seen + height - 150. {
            self.grid_scroll
                .set_offset(point(px(0.), px(-(top - 90.).max(0.))));
        }
    }

    pub(super) fn on_planner_next(
        &mut self,
        _: &PlannerNext,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_cursor(1, cx);
    }

    pub(super) fn on_planner_previous(
        &mut self,
        _: &PlannerPrevious,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_cursor(-1, cx);
    }

    /// Space: takes or leaves the free slot the keys are on.
    pub(super) fn on_planner_toggle(
        &mut self,
        _: &PlannerToggle,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(mode) = self.share_mode_mut()
            && let Some(span) = mode.cursor
            && let Some(slot) = mode.slots.iter_mut().find(|slot| slot.span == span)
        {
            slot.picked = !slot.picked;
            cx.notify();
        }
    }

    /// Delete: drops the proposal the keys are on; in share, leaves the slot,
    /// or removes a stretch drawn by hand.
    pub(super) fn on_planner_remove(
        &mut self,
        _: &PlannerRemove,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(index) = self.plan_mode().and_then(|mode| mode.cursor) {
            return self.plan_drop(index, cx);
        }
        if let Some(mode) = self.share_mode_mut()
            && let Some(span) = mode.cursor
            && let Some(ix) = mode.slots.iter().position(|slot| slot.span == span)
        {
            if mode.slots[ix].custom {
                mode.slots.remove(ix);
                mode.cursor = None;
            } else {
                mode.slots[ix].picked = false;
            }
            cx.notify();
        }
    }

    pub(super) fn on_planner_earlier(
        &mut self,
        _: &PlannerEarlier,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.nudge(-SNAP_MINUTES, cx);
    }

    pub(super) fn on_planner_later(
        &mut self,
        _: &PlannerLater,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.nudge(SNAP_MINUTES, cx);
    }

    /// Moves the proposal the keys are on, and pins it there.
    fn nudge(&mut self, minutes: i64, cx: &mut Context<Self>) {
        let tz = self.model.read(cx).tz;
        let Some(mode) = self.plan_mode() else {
            return;
        };
        if mode.adding.is_some() {
            return;
        }
        let Some(index) = mode.cursor else {
            return;
        };
        let Some(placement) = mode.plan.placements.get(index) else {
            return;
        };
        let start = placement.span.start.with_timezone(&tz).naive_local();
        self.pin_to(index, start + TimeDelta::minutes(minutes), cx);
        self.reveal_cursor(cx);
    }
}
