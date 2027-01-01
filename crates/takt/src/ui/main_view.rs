use std::cell::Cell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use async_channel::{Receiver, Sender};
use chrono::{Datelike as _, NaiveDate, TimeDelta, Timelike as _};
use gpui_kit::component::list::{List, ListEvent, ListState};
use gpui_kit::component::{IndexPath, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use takt_sync::{Command, SyncEvent};

use crate::agenda::RowKey;
use crate::clock;
use crate::config::ViewSettings;
use crate::grid::Chip;
use crate::keys::{
    CONTEXT, CloseDetail, DeleteEvent, EditEvent, GRID_CONTEXT, GridDown, GridUp, InsightsNextYear,
    InsightsPreviousYear, JumpToToday, NewEvent, NewEventInEditor, NextDay, NextEvent, NextPeriod,
    OpenSelected, PlanDay, PreviousDay, PreviousEvent, PreviousPeriod, PreviousRow, ShareFree,
    ShowAgenda, ShowDay, ShowMonth, ShowWeek, SyncNow, ToggleInsights, ZoomIn, ZoomOut, ZoomReset,
};
use crate::model::{CalendarModel, ModelEvent, ModelOptions, Snapshot};
use crate::ui::agenda_list::AgendaDelegate;
use crate::ui::controls::{BAR_HEIGHT, SURFACE_MARGIN, title_bar};
use crate::ui::detail_panel::{CARD_WIDTH, DetailActions, DetailContent};
use crate::ui::editing::{Drag, EventRef, Pending, Unfinished};
use crate::ui::editor::{EDITOR_WIDTH, EventEditor, SaveRequest};
use crate::ui::event_menu::OpenMenu;
use crate::ui::grid_common::GridState;
use crate::ui::insights_panel::{self, InsightsPanel};
use crate::ui::look;
use crate::ui::mini_calendar::{MiniCalendar, shift_month};
use crate::ui::overlay::Overlay;
use crate::ui::panes::{Pane, PaneKind};
use crate::ui::sidebar::SIDEBAR_WIDTH;
use crate::ui::tasks_panel::{self, TasksPanel, ToggleTasks};
use crate::ui::theme::{RADIUS_LG, tokens};
use crate::ui::timing::{TIME_WRITE_BASE, TimeUi};
use crate::ui::undo_ui::UndoState;
use crate::ui::up_next::UpNext;
use crate::ui::{glass, month_grid, time_grid};
use crate::view::ViewKind;

/// With less room than this the calendar gets the sidebar's while something is
/// open beside it.
const CALENDAR_MIN: f32 = 600.;

/// How often the sidebar's "synced 12s ago" texts are redrawn.
const STATUS_TICK: Duration = Duration::from_secs(15);

pub struct MainView {
    pub(super) model: Entity<CalendarModel>,
    pub(super) list: Entity<ListState<AgendaDelegate>>,
    pub(super) commands: Sender<Command>,
    /// Holds the keyboard focus while a grid is shown.
    grid_focus: FocusHandle,
    pub(super) grid_scroll: ScrollHandle,
    /// Scroll the time grid to the current hour on its next draw.
    scroll_pending: bool,
    /// The event selected in a grid.
    pub(super) selected: Option<RowKey>,
    /// The first day of the month the mini calendar shows.
    mini_month: NaiveDate,
    pub(super) detail: Option<DetailContent>,
    /// The row or event `detail` was opened from.
    pub(super) detail_key: Option<RowKey>,
    /// Where that was drawn when the details opened: they stay beside it.
    pub(super) detail_at: Option<Bounds<Pixels>>,
    /// What can be done with the event in `detail`.
    pub(super) detail_actions: DetailActions,
    pub(super) show_raw: bool,
    /// The read behind the detail being opened; a newer open replaces (cancels) it.
    pub(super) detail_load: Option<Task<()>>,
    /// The event editor, shown in place of the details and the tasks.
    pub(super) editor: Option<Entity<EventEditor>>,
    pub(super) editor_events: Option<Subscription>,
    /// The event `editor` is changing; `None` for a new one.
    pub(super) editing: Option<EventRef>,
    /// Writes sent to sync and not yet answered.
    pub(super) pending: HashMap<u64, Pending>,
    pub(super) next_write: u64,
    /// Splits on their way to sync, by write ID.
    pub(super) splits: HashMap<u64, SaveRequest>,
    /// A split that stopped half way; see [`Unfinished`].
    pub(super) unfinished: Option<Unfinished>,
    /// The last problem shown as a notification.
    pub(super) last_notice: Option<String>,
    pub(super) drag: Option<Drag>,
    /// Where the quick-add card would put its event, drawn like a drag.
    pub(super) ghost: Option<Drag>,
    /// The day the view showed before the quick-add card moved it, to go
    /// back to when the card is cancelled.
    pub(super) composer_origin: Option<NaiveDate>,
    pub(super) composer_events: Option<Subscription>,
    /// A drag just ended on an event: its click must not also select it.
    pub(super) suppress_click: bool,
    /// An element already took the mouse press now being delivered.
    pub(super) press_claimed: bool,
    /// Where the time grid's day columns were last drawn.
    pub(super) time_area: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Where the month's weeks, or a week's all-day strip, were last drawn.
    pub(super) day_area: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The tasks side panel and whether it is shown.
    pub(super) tasks: Entity<TasksPanel>,
    pub(super) tasks_open: bool,
    /// The insights side panel and whether it is shown.
    pub(super) insights: Entity<InsightsPanel>,
    pub(super) insights_open: bool,
    /// The palette or the settings, over everything else.
    pub(super) overlay: Option<Overlay>,
    /// The timer, the timesheet and the tracked time on the calendar.
    pub(super) time: TimeUi,
    /// The menu a right click opened.
    pub(super) menu: Option<OpenMenu>,
    /// The pill in the title bar and the card under it.
    pub(super) up_next: UpNext,
    /// The changes that can be taken back.
    pub(super) undo: UndoState,
    /// Plan and share modes, and a task being carried to the hours.
    pub(super) planner: crate::ui::planner::Planner,
    /// What each part of the window is drawn by; see [`Pane`].
    bar: Entity<Pane>,
    sidebar: Entity<Pane>,
    calendar: Entity<Pane>,
    day_heads: Entity<Pane>,
    pub(super) detail_card: Entity<Pane>,
    _subscriptions: Vec<Subscription>,
    _tasks: Vec<Task<()>>,
}

fn month_start(date: NaiveDate) -> NaiveDate {
    date.with_day(1).unwrap_or(date)
}

/// The chip drawn for `key` in the snapshot's grid, wherever it is.
pub(super) fn find_chip<'a>(snapshot: &'a Snapshot, key: &RowKey) -> Option<&'a Chip> {
    let grid = &snapshot.grid;
    grid.days
        .iter()
        .flat_map(|day| day.blocks.iter().map(|block| &block.chip))
        .chain(grid.bars.iter().map(|bar| &bar.chip))
        .chain(
            snapshot
                .month
                .weeks
                .iter()
                .flat_map(|week| week.bars.iter().map(|bar| &bar.chip)),
        )
        .find(|chip| chip.key == *key)
}

/// The shown grid's events in reading order, each with its first shown day.
fn reading_order(snapshot: &Snapshot) -> &[(NaiveDate, RowKey)] {
    match snapshot.view {
        ViewKind::Month => &snapshot.month.order,
        ViewKind::Day | ViewKind::Week => &snapshot.grid.order,
        ViewKind::Agenda => &[],
    }
}

/// The event `delta` steps from `selected` in `order`, wrapping around. With
/// nothing selected, the first event on or after `anchor` going forward, or
/// the last on or before it going back.
fn neighbour<'a>(
    order: &'a [(NaiveDate, RowKey)],
    selected: Option<&RowKey>,
    anchor: NaiveDate,
    delta: isize,
) -> Option<&'a (NaiveDate, RowKey)> {
    if order.is_empty() {
        return None;
    }
    let len = order.len() as isize;
    let current = selected.and_then(|key| order.iter().position(|(_, k)| k == key));
    let ix = match current {
        Some(ix) => (ix as isize + delta).rem_euclid(len),
        None if delta >= 0 => order
            .iter()
            .position(|(date, _)| *date >= anchor)
            .unwrap_or(0) as isize,
        None => order
            .iter()
            .rposition(|(date, _)| *date <= anchor)
            .map_or(len - 1, |ix| ix as isize),
    };
    order.get(ix as usize)
}

impl MainView {
    pub fn new(
        db: PathBuf,
        settings: ViewSettings,
        commands: Sender<Command>,
        events: Receiver<SyncEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let tz = settings.time_zone.unwrap_or_else(crate::display_zone);
        let today = clock::now().with_timezone(&tz).date_naive();
        let options = ModelOptions {
            tz,
            secondary_tz: settings.secondary_time_zone,
            week_start: settings.week_start,
            view: settings.default_view,
        };
        let time = TimeUi::new(&db, tz, window, cx);
        let tasks = cx.new(|cx| TasksPanel::new(db.clone(), commands.clone(), tz, window, cx));
        let model = cx.new(|cx| CalendarModel::new(db, options, today, cx));
        let insights = {
            let main = cx.entity().downgrade();
            cx.new(|cx| InsightsPanel::new(main, &model, settings.work, cx))
        };
        let delegate = AgendaDelegate {
            model: model.clone(),
            main: cx.entity().downgrade(),
            sections: Vec::new(),
            selected: None,
        };
        let list = cx.new(|cx| ListState::new(delegate, window, cx).selectable(true));

        let subscriptions = vec![
            cx.subscribe_in(
                &model,
                window,
                |this, _, event: &ModelEvent, window, cx| match event {
                    ModelEvent::Reloaded => this.on_reloaded(window, cx),
                    ModelEvent::TasksChanged => this.tasks.update(cx, |panel, cx| panel.reload(cx)),
                    ModelEvent::WriteDone { id, result } => {
                        if *id >= TIME_WRITE_BASE {
                            this.on_time_write_done(*id, result, window, cx);
                        } else if !this.on_task_write_done(*id, result, window, cx)
                            && !this.on_block_done(*id, result, window, cx)
                        {
                            this.on_write_done(*id, result, window, cx)
                        }
                    }
                },
            ),
            cx.subscribe_in(&tasks, window, |this, _, event, window, cx| {
                this.on_tasks_event(event, window, cx)
            }),
            cx.subscribe_in(&list, window, |this, _, event: &ListEvent, window, cx| {
                this.on_list_event(event, window, cx)
            }),
            // The tasks are drawn from their last frame; see `Pane`.
            cx.observe_self(|this, cx| this.tasks.update(cx, |_, cx| cx.notify())),
            cx.observe(&model, |this, model, cx| {
                let use_24h = model.read(cx).snapshot.use_24h;
                this.tasks.update(cx, |panel, cx| {
                    panel.use_24h = use_24h;
                    cx.notify()
                })
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                let active = window.is_window_active();
                let _ = this.commands.try_send(Command::WindowFocus(active));
                if active {
                    this.model.update(cx, |m, cx| m.refresh_today(cx));
                }
            }),
        ];

        // Weak, so the bridge ends once the model is gone.
        let bridge_model = model.downgrade();
        let bridge = cx.spawn(async move |_, cx| {
            while let Ok(event) = events.recv().await {
                if bridge_model
                    .update(cx, |m, cx| m.handle_sync_event(event, cx))
                    .is_err()
                {
                    break;
                }
            }
        });

        // Redraws the relative sync times and the current-time line, and moves
        // "Today" on past midnight while the window stays focused.
        let ticker = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(STATUS_TICK).await;
                let tick = this.update(cx, |view, cx| {
                    view.model.update(cx, |m, cx| m.refresh_today(cx));
                    view.tick_up_next(cx);
                    cx.notify();
                });
                if tick.is_err() {
                    break;
                }
            }
        });

        let main = cx.entity();
        let mut pane = |kind| cx.new(|cx| Pane::new(kind, &main, &model, cx));
        let (bar, sidebar, calendar, day_heads, detail_card) = (
            pane(PaneKind::Bar),
            pane(PaneKind::Sidebar),
            pane(PaneKind::Calendar),
            pane(PaneKind::DayHeads),
            pane(PaneKind::Detail),
        );
        let mut view = Self {
            model,
            list,
            commands,
            grid_focus: cx.focus_handle(),
            grid_scroll: ScrollHandle::new(),
            scroll_pending: true,
            selected: None,
            mini_month: month_start(today),
            detail: None,
            detail_key: None,
            detail_at: None,
            detail_actions: DetailActions::default(),
            show_raw: false,
            detail_load: None,
            editor: None,
            editor_events: None,
            editing: None,
            pending: HashMap::new(),
            next_write: 0,
            splits: HashMap::new(),
            unfinished: None,
            last_notice: None,
            drag: None,
            ghost: None,
            composer_origin: None,
            composer_events: None,
            suppress_click: false,
            press_claimed: false,
            time_area: Rc::default(),
            day_area: Rc::default(),
            tasks,
            tasks_open: false,
            insights,
            insights_open: false,
            overlay: None,
            time,
            menu: None,
            up_next: UpNext::new(cx),
            undo: UndoState::default(),
            planner: Default::default(),
            bar,
            sidebar,
            calendar,
            day_heads,
            detail_card,
            _subscriptions: subscriptions,
            _tasks: vec![bridge, ticker],
        };
        view.focus_view(window, cx);
        view.resume_time(window, cx);
        Self::register_as_active(cx);
        view
    }

    pub fn model(&self) -> &Entity<CalendarModel> {
        &self.model
    }

    /// The event selected in a grid, if any.
    pub fn selected_event(&self) -> Option<&RowKey> {
        self.selected.as_ref()
    }

    /// Gives the keyboard to whichever of the agenda list and the grid is shown.
    pub(super) fn focus_view(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.model.read(cx).view() == ViewKind::Agenda {
            self.list.update(cx, |list, cx| list.focus(window, cx));
        } else {
            self.grid_focus.focus(window, cx);
        }
    }

    fn on_reloaded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_list(window, cx);
        self.settle_drag();
        self.settle_dropped();
        self.planner_after_reload(window, cx);
        let snapshot = &self.model.read(cx).snapshot;
        // An event that left the grid is no longer selected.
        if snapshot.view != ViewKind::Agenda
            && let Some(key) = &self.selected
            && !reading_order(snapshot).iter().any(|(_, k)| k == key)
        {
            self.selected = None;
        }
        // Open details follow the event: it may have just been changed.
        if let (Some(key @ RowKey::Event { .. }), Some(DetailContent::Event(shown))) =
            (self.detail_key.clone(), &self.detail)
        {
            let when =
                find_chip(snapshot, &key).map_or_else(|| shown.when.clone(), |c| c.when.clone());
            self.open_event_detail(key, when, cx);
        }
        self.finish_reveal(window, cx);
        self.refresh_up_next(cx);
        cx.notify();
    }

    /// Selects a row of the agenda.
    pub(super) fn select_row(
        &mut self,
        ix: IndexPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.list
            .update(cx, |list, cx| list.set_selected_index(Some(ix), window, cx));
    }

    /// Copies new sections into the list and keeps the same row, on the same
    /// day, selected.
    fn refresh_list(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let snapshot = &self.model.read(cx).snapshot;
        let sections = snapshot.sections.clone();
        let account_gone = |key: &RowKey| match key {
            RowKey::Event { account_id, .. } | RowKey::Task { account_id, .. } => !snapshot
                .accounts
                .iter()
                .any(|a| &a.account_id == account_id),
        };
        if self.detail_key.as_ref().is_some_and(account_gone) {
            self.detail_load = None;
            self.detail = None;
            self.detail_key = None;
        }
        self.list.update(cx, |list, cx| {
            let selected = list.selected_index().and_then(|ix| {
                let delegate = list.delegate();
                Some((delegate.date_of(ix)?, delegate.row(ix)?.key.clone()))
            });
            list.delegate_mut().sections = sections;
            let ix = selected.and_then(|(date, key)| list.delegate().index_of(date, &key));
            list.set_selected_index(ix, window, cx);
            cx.notify();
        });
    }

    fn on_list_event(&mut self, event: &ListEvent, _: &mut Window, cx: &mut Context<Self>) {
        match event {
            ListEvent::Confirm(ix) => self.open_detail(*ix, cx),
            ListEvent::Cancel | ListEvent::Select(_) => {}
        }
    }

    /// Opens the details of an agenda row.
    fn open_detail(&mut self, ix: IndexPath, cx: &mut Context<Self>) {
        let Some((row, header)) = self
            .list
            .read(cx)
            .delegate()
            .sections
            .get(ix.section)
            .and_then(|s| s.rows.get(ix.row).map(|r| (r.clone(), s.header.clone())))
        else {
            return;
        };
        let when = format!("{header}, {}", row.time_label);
        match row.key {
            RowKey::Task { .. } => {
                self.detail_load = None;
                self.detail_key = Some(row.key.clone());
                self.detail = Some(DetailContent::Task {
                    title: row.title.clone(),
                    when,
                    list: row.location.clone().unwrap_or_default(),
                    completed: row.completed,
                });
                self.show_raw = false;
                cx.notify();
            }
            RowKey::Event { .. } => self.open_event_detail(row.key, when, cx),
        }
    }

    /// Reads an event's JSON in the background and shows its details.
    pub(super) fn open_event_detail(&mut self, key: RowKey, when: String, cx: &mut Context<Self>) {
        let RowKey::Event {
            account_id,
            calendar_id,
            event_id,
            ..
        } = key.clone()
        else {
            return;
        };
        let model = self.model.read(cx);
        let db = model.db().to_path_buf();
        let (tz, use_24h) = (model.tz, model.snapshot.use_24h);
        let calendar = model
            .snapshot
            .calendars
            .iter()
            .find(|c| c.account_id == account_id && c.calendar_id == calendar_id);
        let color = calendar
            .and_then(|c| c.background_color.as_deref())
            .and_then(crate::agenda::parse_hex);
        let calendar = calendar.map(|c| c.summary.clone()).unwrap_or_default();
        let account = model
            .snapshot
            .accounts
            .iter()
            .find(|a| a.account_id == account_id)
            .map(|a| a.email.clone())
            .unwrap_or_default();
        let writable = model.snapshot.calendars.iter().any(|c| {
            c.account_id == account_id
                && c.calendar_id == calendar_id
                && matches!(c.access_role.as_deref(), Some("owner" | "writer"))
        });
        let read = cx.background_spawn(async move {
            takt_store::Store::open_read_only(&db)?.event_raw(&account_id, &calendar_id, &event_id)
        });
        self.detail_load = Some(cx.spawn(async move |this, cx| {
            let raw = read.await;
            let _ = this.update(cx, |view, cx| {
                view.detail_load = None;
                match raw {
                    Ok(Some(raw)) => {
                        let mut detail = crate::detail::event_detail(&raw, when, calendar, account);
                        detail.zone_note = crate::detail::zone_note(&raw, tz, use_24h);
                        view.detail = Some(DetailContent::Event(Box::new(detail)));
                        view.detail_actions = DetailActions {
                            writable,
                            color,
                            call: crate::calls::find_call(&raw),
                            response: raw["attendees"].as_array().and_then(|guests| {
                                let me =
                                    guests.iter().find(|g| g["self"].as_bool() == Some(true))?;
                                Some(
                                    me["responseStatus"]
                                        .as_str()
                                        .unwrap_or("needsAction")
                                        .to_owned(),
                                )
                            }),
                        };
                        // A refresh of the same event keeps the raw JSON open.
                        if view.detail_key.as_ref() != Some(&key) {
                            view.show_raw = false;
                        }
                        view.detail_at = view.drawn_at(&key, cx);
                        view.detail_key = Some(key);
                    }
                    Ok(None) => {
                        view.detail = None;
                        view.detail_key = None;
                    }
                    Err(error) => {
                        tracing::error!(%error, "cannot read event details");
                        view.detail = None;
                        view.detail_key = None;
                    }
                }
                cx.notify();
            });
        }));
    }

    /// A click on an event in a grid: selects it and opens its details.
    pub(crate) fn select_event(
        &mut self,
        key: RowKey,
        when: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.take_suppressed_click() || self.in_mode() {
            return;
        }
        self.selected = Some(key.clone());
        // With the editor open, a click only selects.
        if self.editor.is_none() {
            self.open_event_detail(key, when, cx);
        }
        self.focus_view(window, cx);
        cx.notify();
    }

    /// The mini calendar follows the selected day.
    pub(super) fn after_move(&mut self, cx: &mut Context<Self>) {
        self.mini_month = month_start(self.model.read(cx).anchor());
        cx.notify();
    }

    pub(crate) fn show_view(
        &mut self,
        view: ViewKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let had_time_grid = self.model.read(cx).view().has_time_grid();
        self.model.update(cx, |m, cx| m.set_view(view, cx));
        if view.has_time_grid() && !had_time_grid {
            self.scroll_pending = true;
        }
        if !view.has_time_grid() {
            // The tracked blocks are not on screen, and cannot stay selected.
            self.time.selected = None;
            self.time.confirm_delete = None;
        }
        self.focus_view(window, cx);
        cx.notify();
    }

    /// Selects `date`, moving the view when it does not show it.
    pub(crate) fn go_to(&mut self, date: NaiveDate, window: &mut Window, cx: &mut Context<Self>) {
        self.model.update(cx, |m, cx| m.go_to(date, cx));
        self.focus_view(window, cx);
        self.after_move(cx);
    }

    /// Shows `date` in the day view.
    pub(crate) fn open_day(
        &mut self,
        date: NaiveDate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.model.update(cx, |m, cx| m.go_to(date, cx));
        self.show_view(ViewKind::Day, window, cx);
        self.after_move(cx);
    }

    /// Moves by `count` of the view's periods.
    pub(crate) fn step(&mut self, count: i64, window: &mut Window, cx: &mut Context<Self>) {
        self.model.update(cx, |m, cx| m.step(count, cx));
        self.focus_view(window, cx);
        self.after_move(cx);
    }

    pub(crate) fn go_today(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.model.update(cx, |m, cx| m.jump_to_today(cx));
        self.scroll_pending = true;
        self.focus_view(window, cx);
        self.after_move(cx);
    }

    pub(crate) fn shift_mini_month(&mut self, count: i32, cx: &mut Context<Self>) {
        self.mini_month = shift_month(self.mini_month, count);
        cx.notify();
    }

    /// Moves the selected day by `days`.
    fn move_days(&mut self, days: i64, window: &mut Window, cx: &mut Context<Self>) {
        let date = self.model.read(cx).anchor() + TimeDelta::days(days);
        self.selected = None;
        self.go_to(date, window, cx);
    }

    /// Selects the next or previous event of the grid. With `same_day`, stays
    /// on the selected day and stops at its ends.
    fn cycle_event(&mut self, delta: isize, same_day: bool, cx: &mut Context<Self>) {
        let model = self.model.read(cx);
        let anchor = model.anchor();
        let order = reading_order(&model.snapshot);
        let target = if same_day {
            let day: Vec<_> = order
                .iter()
                .filter(|(date, _)| *date == anchor)
                .cloned()
                .collect();
            let current = self
                .selected
                .as_ref()
                .and_then(|key| day.iter().position(|(_, k)| k == key));
            let ix = match current {
                Some(ix) => ix as isize + delta,
                None if delta >= 0 => 0,
                None => day.len() as isize - 1,
            };
            usize::try_from(ix).ok().and_then(|ix| day.get(ix).cloned())
        } else {
            neighbour(order, self.selected.as_ref(), anchor, delta).cloned()
        };
        let Some((date, key)) = target else {
            return;
        };
        let when = find_chip(&model.snapshot, &key).map(|chip| chip.when.clone());
        self.selected = Some(key.clone());
        self.model.update(cx, |m, cx| m.go_to(date, cx));
        // Open details follow the selection.
        if self.detail.is_some()
            && let Some(when) = when
        {
            self.open_event_detail(key, when, cx);
        }
        self.after_move(cx);
    }

    fn close_detail(&mut self, _: &CloseDetail, window: &mut Window, cx: &mut Context<Self>) {
        if self.close_glance(window, cx) {
            return;
        }
        if self.detail.is_none() && self.detail_load.is_none() {
            // Nothing to close: a second escape drops the grid's selection.
            self.selected = None;
        }
        self.hide_detail(cx);
    }

    pub(crate) fn hide_detail(&mut self, cx: &mut Context<Self>) {
        self.detail_load = None;
        self.detail = None;
        self.detail_key = None;
        cx.notify();
    }

    fn previous_row(&mut self, _: &PreviousRow, window: &mut Window, cx: &mut Context<Self>) {
        if self.model.read(cx).view() != ViewKind::Agenda {
            return self.step(-1, window, cx);
        }
        let list = self.list.read(cx);
        let at_top = list
            .selected_index()
            .is_none_or(|ix| list.delegate().is_first(ix));
        if at_top {
            self.model.update(cx, |m, cx| m.load_earlier(cx));
        } else {
            window.dispatch_action(Box::new(gpui_kit::base::actions::SelectUp), cx);
        }
    }

    fn jump_to_today(&mut self, _: &JumpToToday, window: &mut Window, cx: &mut Context<Self>) {
        self.go_today(window, cx);
    }

    fn sync_now(&mut self, _: &SyncNow, _: &mut Window, _: &mut Context<Self>) {
        let _ = self.commands.try_send(Command::SyncNow);
    }

    fn next_period(&mut self, _: &NextPeriod, window: &mut Window, cx: &mut Context<Self>) {
        self.step(1, window, cx);
    }

    fn previous_period(&mut self, _: &PreviousPeriod, window: &mut Window, cx: &mut Context<Self>) {
        self.step(-1, window, cx);
    }

    fn next_day(&mut self, _: &NextDay, window: &mut Window, cx: &mut Context<Self>) {
        self.move_days(1, window, cx);
    }

    fn previous_day(&mut self, _: &PreviousDay, window: &mut Window, cx: &mut Context<Self>) {
        self.move_days(-1, window, cx);
    }

    /// Up and down move by a week in the month, and through the selected
    /// day's events in a time grid.
    fn grid_up(&mut self, _: &GridUp, window: &mut Window, cx: &mut Context<Self>) {
        if self.model.read(cx).view() == ViewKind::Month {
            self.move_days(-7, window, cx);
        } else {
            self.cycle_event(-1, true, cx);
        }
    }

    fn grid_down(&mut self, _: &GridDown, window: &mut Window, cx: &mut Context<Self>) {
        if self.model.read(cx).view() == ViewKind::Month {
            self.move_days(7, window, cx);
        } else {
            self.cycle_event(1, true, cx);
        }
    }

    fn next_event(&mut self, _: &NextEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.cycle_event(1, false, cx);
    }

    fn previous_event(&mut self, _: &PreviousEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.cycle_event(-1, false, cx);
    }

    /// Enter opens the selected event; with none selected, the selected day.
    fn open_selected(&mut self, _: &OpenSelected, window: &mut Window, cx: &mut Context<Self>) {
        let model = self.model.read(cx);
        let chip = self
            .selected
            .as_ref()
            .and_then(|key| find_chip(&model.snapshot, key));
        if let Some(chip) = chip {
            let (key, when) = (chip.key.clone(), chip.when.clone());
            self.open_event_detail(key, when, cx);
        } else if model.view() != ViewKind::Day {
            let date = model.anchor();
            self.open_day(date, window, cx);
        }
    }

    fn on_new_event(&mut self, _: &NewEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.open_composer(crate::quick::Mode::Event, window, cx);
    }

    fn on_new_event_in_editor(
        &mut self,
        _: &NewEventInEditor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.new_event(None, window, cx);
    }

    fn on_edit_event(&mut self, _: &EditEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(event) = self.target_event(cx) {
            self.edit_event(event, window, cx);
        }
    }

    fn on_delete_event(&mut self, _: &DeleteEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.delete_selected_entry(window, cx) {
            return;
        }
        if let Some(event) = self.target_event(cx) {
            self.delete_event(event, window, cx);
        }
    }

    /// Makes the hours taller or shorter, or with `None` as tall as usual.
    /// The time at `around`, or in the middle, stays where it is.
    pub(crate) fn zoom(
        &mut self,
        taller: Option<bool>,
        around: Option<Point<Pixels>>,
        cx: &mut Context<Self>,
    ) {
        if !self.model.read(cx).view().has_time_grid() {
            return;
        }
        let before = look::hour_height(cx);
        look::update(cx, |look| match taller {
            Some(taller) => look.zoom(taller),
            None => look.hour_height = crate::appearance::DEFAULT_HOUR_HEIGHT,
        });
        let ratio = look::hour_height(cx) / before;
        if ratio == 1. {
            return;
        }
        let (view, offset) = (self.grid_scroll.bounds(), self.grid_scroll.offset());
        let fixed = around.map_or(view.size.height / 2., |at| at.y - view.top());
        // The new height is only known to the scroll handle after a draw, so
        // the lower end is kept here.
        let content = px(24. * look::hour_height(cx));
        let lowest = (view.size.height - content).min(px(0.));
        let y = (fixed - (fixed - offset.y) * ratio).clamp(lowest, px(0.));
        self.grid_scroll.set_offset(point(offset.x, y));
        cx.notify();
    }

    /// The event whose details are open, for their buttons.
    pub(crate) fn shown_event(&self, cx: &App) -> Option<EventRef> {
        self.detail_key
            .as_ref()
            .and_then(|key| self.find_event(key, cx))
    }

    pub(crate) fn toggle_raw(&mut self, cx: &mut Context<Self>) {
        self.show_raw = !self.show_raw;
        cx.notify();
    }

    fn show_day(&mut self, _: &ShowDay, window: &mut Window, cx: &mut Context<Self>) {
        self.show_view(ViewKind::Day, window, cx);
    }

    fn show_week(&mut self, _: &ShowWeek, window: &mut Window, cx: &mut Context<Self>) {
        self.show_view(ViewKind::Week, window, cx);
    }

    fn show_month(&mut self, _: &ShowMonth, window: &mut Window, cx: &mut Context<Self>) {
        self.show_view(ViewKind::Month, window, cx);
    }

    fn show_agenda(&mut self, _: &ShowAgenda, window: &mut Window, cx: &mut Context<Self>) {
        self.show_view(ViewKind::Agenda, window, cx);
    }

    /// What the mini calendar shows.
    pub(super) fn mini_calendar(&self, cx: &App) -> MiniCalendar {
        let model = self.model.read(cx);
        MiniCalendar {
            month: self.mini_month,
            week_start: model.week_start(),
            today: model.today(),
            anchor: model.anchor(),
            shown: (model.from, model.to),
        }
    }

    /// The calendar's panes: the agenda or the month in one, a day or a week in
    /// two, so scrolling the hours does not draw what stays above them. The two
    /// are side by side here because GPUI does not reuse a cached view inside
    /// one that is being drawn again.
    fn calendar(&self, cx: &App) -> AnyElement {
        let snapshot = &self.model.read(cx).snapshot;
        if !snapshot.view.has_time_grid() {
            // The day heads are not drawn, so they cannot do this themselves.
            glass::forget(glass::Part::DayHeads);
        }
        if snapshot.view == ViewKind::Agenda {
            return Pane::cached(&self.calendar).into_any_element();
        }
        let heads = snapshot.view.has_time_grid().then(|| {
            let height =
                time_grid::day_heads_height(&snapshot.grid, &snapshot.tasks, self.time.compare);
            div()
                .w_full()
                .flex_none()
                .h(px(height))
                .child(Pane::cached(&self.day_heads))
        });
        v_flex()
            .size_full()
            .track_focus(&self.grid_focus)
            .key_context(if self.in_mode() {
                crate::ui::planner::GRID_IN_MODE
            } else {
                GRID_CONTEXT
            })
            .children(heads)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(Pane::cached(&self.calendar)),
            )
            .into_any_element()
    }

    /// The agenda, the month or the hours. The snapshot decides which, so a
    /// view switch never shows an empty frame while its read runs.
    pub(super) fn render_calendar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.model.read(cx).snapshot.view == ViewKind::Agenda {
            return div()
                .size_full()
                .pt_2()
                .child(List::new(&self.list))
                .into_any_element();
        }
        self.render_grid(window, cx)
    }

    /// The month, or the hours of a day or week, for the snapshot on screen.
    fn render_grid(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let model = self.model.read(cx);
        let snapshot = &model.snapshot;
        let now = clock::now().with_timezone(&model.tz);
        if self.scroll_pending && snapshot.view.has_time_grid() && snapshot.range.is_some() {
            // An hour of context above the current time, and its whole label.
            let top = now.hour().saturating_sub(1) as f32 * look::hour_height(cx) - 10.;
            self.grid_scroll.set_offset(point(px(0.), px(-top.max(0.))));
            self.scroll_pending = false;
        }
        let this = cx.entity().downgrade();
        let tracked = self.tracked_layer(cx);
        let mut state = self.grid_state(&this, window, cx);
        state.tracked = Some(&tracked);
        let snapshot = &self.model.read(cx).snapshot;
        let height = f32::from(window.viewport_size().height)
            - BAR_HEIGHT
            - SURFACE_MARGIN
            // The surface's top and bottom edges.
            - 2.;
        if snapshot.view == ViewKind::Month {
            return month_grid::render(&snapshot.month, &snapshot.tasks, height, &state, cx);
        }
        time_grid::render(
            &snapshot.grid,
            &self.grid_scroll,
            height
                - time_grid::day_heads_height(&snapshot.grid, &snapshot.tasks, self.time.compare),
            Some((now.date_naive(), now.hour() * 60 + now.minute())),
            &state,
            cx,
        )
    }

    /// The days, all-day events and tasks above the hours.
    pub(super) fn render_day_heads(
        &self,
        this: &WeakEntity<Self>,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let snapshot = &self.model.read(cx).snapshot;
        let mut state = self.grid_state(this, window, cx);
        // The heads only need to know whether the days are split.
        let split = crate::ui::time_lane::TrackedLayer {
            compare: self.time.compare,
            ..Default::default()
        };
        state.tracked = Some(&split);
        time_grid::day_heads(&snapshot.grid, &snapshot.tasks, &state, cx)
    }

    /// Width of what is beside the calendar at its right: the editor or the
    /// tasks.
    pub(super) fn side_width(&self) -> f32 {
        if self.editor.is_some() {
            EDITOR_WIDTH
        } else if self.insights_visible() {
            insights_panel::PANEL_WIDTH
        } else if self.tasks_open {
            tasks_panel::PANEL_WIDTH
        } else if self.timesheet_visible() {
            crate::ui::timesheet::PANEL_WIDTH
        } else {
            0.
        }
    }

    /// Whether the sidebar is on screen. In a small window it makes room for
    /// what is open at the right, and comes back afterwards.
    pub(super) fn sidebar_visible(&self, window: &Window, cx: &App) -> bool {
        let side = self.side_width();
        let left = f32::from(window.viewport_size().width) - SIDEBAR_WIDTH - side;
        look::sidebar_shown(cx) && (side == 0. || left >= CALENDAR_MIN)
    }

    /// What the grids need to know besides the events.
    fn grid_state<'a>(
        &'a self,
        this: &WeakEntity<Self>,
        window: &Window,
        cx: &'a App,
    ) -> GridState<'a> {
        let model = self.model.read(cx);
        // What is beside the grid takes its room from the days.
        let sidebar = if self.sidebar_visible(window, cx) {
            SIDEBAR_WIDTH
        } else {
            0.
        };
        let width = f32::from(window.viewport_size().width) - sidebar - self.side_width();
        let gutter = time_grid::gutter_width(&model.snapshot.grid);
        GridState {
            this: this.clone(),
            selected: self.selected.as_ref(),
            today: model.today(),
            anchor: model.anchor(),
            use_24h: model.snapshot.use_24h,
            now: clock::now(),
            hour: look::hour_height(cx),
            narrow_days: width / 7. < 130.,
            tight_days: (width - gutter) / 7. < 72.,
            drag: self.drag.as_ref().or(self.ghost.as_ref()),
            time_area: &self.time_area,
            day_area: &self.day_area,
            tracked: None,
            planner: self.paint_planner(cx),
        }
    }

    /// Whether the details go to the left, because what they are about is in
    /// the right half of the grid.
    fn details_on_left(&self, cx: &App) -> bool {
        let snapshot = &self.model.read(cx).snapshot;
        let (Some(key), Some((from, to))) = (&self.detail_key, snapshot.range) else {
            return false;
        };
        let columns = match snapshot.view {
            ViewKind::Week | ViewKind::Month => 7,
            ViewKind::Day | ViewKind::Agenda => return false,
        };
        let day = match key {
            RowKey::Event { .. } => reading_order(snapshot)
                .iter()
                .find(|(_, shown)| shown == key)
                .map(|(day, _)| *day),
            RowKey::Task { .. } => self.task_day(key, cx),
        };
        day.filter(|day| (from..to).contains(day))
            .is_some_and(|day| (day - from).num_days() % columns * 2 >= columns)
    }

    /// The details, floating over the calendar: beside their event, or where
    /// that has no room, in a corner below the header.
    fn details(&self, window: &Window, cx: &App) -> Option<AnyElement> {
        if self.detail.is_none() || self.editor.is_some() {
            return None;
        }
        if let Some(beside) = self.details_beside(window, cx) {
            return Some(beside);
        }
        let snapshot = &self.model.read(cx).snapshot;
        let (top, left) = match snapshot.view {
            ViewKind::Agenda => (12., 12.),
            ViewKind::Month => (40., 12.),
            ViewKind::Day | ViewKind::Week => (
                time_grid::HEADER_HEIGHT + 8.,
                time_grid::gutter_width(&snapshot.grid) + 12.,
            ),
        };
        let place = div()
            .absolute()
            .top(px(top))
            .bottom(px(12.))
            .w(px(CARD_WIDTH))
            .child(self.detail_card.clone());
        let place = if self.details_on_left(cx) {
            place.left(px(left))
        } else {
            place.right(px(14.))
        };
        Some(place.into_any_element())
    }
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Runs on every frame, whichever pane changed: keep it small.
        let unfinished_bar = self.unfinished_bar(cx);
        let sidebar = self.sidebar_visible(window, cx);
        let t = tokens(cx);
        // Window-wide, so a drag keeps following the pointer over anything.
        let pointer = cx.entity().downgrade();
        let pointer_events = canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let (moving, released) = (pointer.clone(), pointer.clone());
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        let pressed = event.pressed_button == Some(MouseButton::Left);
                        let _ =
                            moving.update(cx, |view, cx| view.drag_to(event.position, pressed, cx));
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                        let _ = released.update(cx, |view, cx| view.end_drag(window, cx));
                    }
                });
            },
        )
        .absolute()
        .size_0();
        // One panel at a time: the editor, else the one that is open.
        let side: Option<AnyElement> = match &self.editor {
            Some(editor) => Some(editor.clone().into_any_element()),
            None if self.insights_visible() => Some(self.insights_pane()),
            None if self.timesheet_visible() => Some(self.time.sheet.clone().into_any_element()),
            // Cached like the panes: a long list is most of a frame's work.
            None => self.tasks_visible().then(|| {
                let style = StyleRefinement::default()
                    .w(px(tasks_panel::PANEL_WIDTH))
                    .h_full()
                    .flex_none();
                self.tasks.clone().cached(style).into_any_element()
            }),
        };
        let joined = side.is_some();
        // The calendar's surface. With a side panel its right edge is the
        // line between the two.
        let surface = v_flex()
            .relative()
            .flex_1()
            .min_w_0()
            .mb(px(SURFACE_MARGIN))
            .when(!sidebar, |d| d.ml(px(SURFACE_MARGIN)))
            .border_1()
            .border_color(t.border)
            .bg(t.bg_surface)
            .rounded_l(px(RADIUS_LG))
            .when(!joined, |d| {
                d.mr(px(SURFACE_MARGIN)).rounded_r(px(RADIUS_LG))
            })
            .overflow_hidden()
            .child(div().flex_1().min_h_0().w_full().child(self.calendar(cx)))
            .children(self.details(window, cx))
            .children(self.render_mode(window, cx))
            // At the bottom: notifications cover the top right corner.
            .children(unfinished_bar)
            .children(self.away_card(cx));
        // The editor sits beside this context, not inside it: its inputs must
        // not trigger the single-letter keys.
        let main = h_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .items_stretch()
            .key_context(if self.in_mode() {
                crate::ui::planner::MAIN_IN_MODE
            } else {
                CONTEXT
            })
            .on_action(cx.listener(Self::on_planner_cancel))
            .on_action(cx.listener(Self::on_planner_confirm))
            .on_action(cx.listener(Self::on_planner_next))
            .on_action(cx.listener(Self::on_planner_previous))
            .on_action(cx.listener(Self::on_planner_toggle))
            .on_action(cx.listener(Self::on_planner_remove))
            .on_action(cx.listener(Self::on_planner_earlier))
            .on_action(cx.listener(Self::on_planner_later))
            .on_action(cx.listener(|this, _: &PlanDay, window, cx| {
                this.start_plan(crate::plan::Reach::Day, window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShareFree, window, cx| {
                this.start_share(crate::ui::planner::Preset::Shown, window, cx)
            }))
            .on_action(cx.listener(Self::on_new_event))
            .on_action(cx.listener(Self::on_new_event_in_editor))
            .on_action(cx.listener(Self::on_edit_event))
            .on_action(cx.listener(Self::on_delete_event))
            .on_action(cx.listener(Self::on_duplicate_event))
            .on_action(cx.listener(Self::on_join_call))
            .on_action(cx.listener(Self::toggle_up_next))
            .on_action(cx.listener(Self::on_copy_event))
            .on_action(cx.listener(Self::toggle_shortcuts))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom(Some(true), None, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom(Some(false), None, cx)))
            .on_action(cx.listener(|this, _: &ZoomReset, _, cx| this.zoom(None, None, cx)))
            .on_action(cx.listener(Self::close_detail))
            .on_action(cx.listener(Self::previous_row))
            .on_action(cx.listener(Self::jump_to_today))
            .on_action(cx.listener(Self::sync_now))
            .on_action(cx.listener(Self::next_period))
            .on_action(cx.listener(Self::previous_period))
            .on_action(cx.listener(Self::next_day))
            .on_action(cx.listener(Self::previous_day))
            .on_action(cx.listener(Self::grid_up))
            .on_action(cx.listener(Self::grid_down))
            .on_action(cx.listener(Self::next_event))
            .on_action(cx.listener(Self::previous_event))
            .on_action(cx.listener(Self::open_selected))
            .on_action(cx.listener(Self::show_day))
            .on_action(cx.listener(Self::show_week))
            .on_action(cx.listener(Self::show_month))
            .on_action(cx.listener(Self::show_agenda))
            .on_action(
                cx.listener(|this, _: &ToggleTasks, window, cx| this.toggle_tasks(window, cx)),
            )
            .when(sidebar, |row| {
                row.child(
                    div()
                        .flex_none()
                        .w(px(SIDEBAR_WIDTH))
                        .h_full()
                        .child(Pane::cached(&self.sidebar)),
                )
            })
            .child(surface);
        v_flex()
            .relative()
            .size_full()
            .text_color(t.text)
            .on_action(cx.listener(Self::toggle_palette))
            .on_action(cx.listener(Self::toggle_settings))
            .on_action(cx.listener(Self::toggle_sidebar))
            .on_action(
                cx.listener(|this, _: &ToggleInsights, window, cx| {
                    this.toggle_insights(window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &InsightsPreviousYear, _, cx| {
                    this.step_insights_year(-1, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &InsightsNextYear, _, cx| this.step_insights_year(1, cx)),
            )
            .on_action(cx.listener(Self::on_toggle_timer))
            .on_action(cx.listener(Self::on_undo))
            .on_action(cx.listener(Self::on_toggle_compare))
            .on_action(cx.listener(Self::on_toggle_timesheet))
            .child(pointer_events)
            .child(self.time_pointer_events(cx))
            .child(
                title_bar().child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .child(Pane::cached(&self.bar)),
                ),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .items_stretch()
                    .child(main)
                    .when_some(side, |row, panel| {
                        // Joined to the calendar's surface, as its right-hand part.
                        row.child(
                            div()
                                .flex_none()
                                .mb(px(SURFACE_MARGIN))
                                .mr(px(SURFACE_MARGIN))
                                .border_1()
                                .border_l_0()
                                .border_color(t.border)
                                .bg(t.bg_surface)
                                .rounded_r(px(RADIUS_LG))
                                .overflow_hidden()
                                .child(panel),
                        )
                    }),
            )
            .children(self.render_overlay(window, cx))
            .children(self.render_glance(window, cx))
            .children(self.render_menu())
            .children(self.render_carried(cx))
    }
}

#[cfg(test)]
mod tests {
    // Explicit imports: `gpui_kit::*` would shadow `#[test]` with GPUI's macro.
    use chrono::{Datelike as _, TimeDelta, Utc};
    use gpui_kit::component::IndexPath;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Bounds, Point, TestAppContext, WindowBounds, WindowOptions, point, px,
        size,
    };
    use serde_json::json;
    use takt_google::model::{CalendarListEntry, EventFields, Item};
    use takt_sync::Command;

    use super::MainView;
    use crate::agenda::RowKey;
    use crate::config::ViewSettings;
    use crate::model::PAGE_DAYS;
    use crate::ui::detail_panel::DetailContent;
    use crate::view::ViewKind;

    fn open_main_view(
        db: &std::path::Path,
        cx: &mut TestAppContext,
    ) -> (gpui_kit::AnyWindowHandle, gpui_kit::Entity<MainView>) {
        let (window, view, _commands) = open_main_view_with_commands(db, cx);
        (window, view)
    }

    /// Opens on the agenda, in UTC.
    fn open_main_view_with_commands(
        db: &std::path::Path,
        cx: &mut TestAppContext,
    ) -> (
        gpui_kit::AnyWindowHandle,
        gpui_kit::Entity<MainView>,
        async_channel::Receiver<Command>,
    ) {
        open_in(db, ViewKind::Agenda, cx)
    }

    fn open_in(
        db: &std::path::Path,
        view: ViewKind,
        cx: &mut TestAppContext,
    ) -> (
        gpui_kit::AnyWindowHandle,
        gpui_kit::Entity<MainView>,
        async_channel::Receiver<Command>,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::ui::look::init(None, cx);
            // Dialogs slide in on the wall clock; a click could miss.
            cx.set_reduce_motion(true);
            crate::keys::bind(cx);
        });
        let db = db.to_owned();
        let (commands, commands_rx) = async_channel::unbounded();
        let (_events_tx, events) = async_channel::unbounded();
        let (window, view) = cx.update(|cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(800.), px(600.)),
                })),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                let settings = ViewSettings {
                    default_view: view,
                    time_zone: Some(chrono_tz::UTC),
                    ..ViewSettings::default()
                };
                cx.new(|cx| MainView::new(db.clone(), settings, commands, events, window, cx))
            })
            .unwrap()
        });
        (window, view, commands_rx)
    }

    /// Opens a view over one seeded event, rendered, with its row selected.
    fn open_with_selected_event(
        cx: &mut TestAppContext,
    ) -> (
        tempfile::TempDir,
        gpui_kit::AnyWindowHandle,
        gpui_kit::Entity<MainView>,
        async_channel::Receiver<Command>,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("takt.sqlite3");
        seed_one_event(&db);
        let (window, view, commands) = open_main_view_with_commands(&db, cx);
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let list = view.read(cx).list.clone();
            list.update(cx, |list, cx| {
                list.set_selected_index(Some(IndexPath::new(0)), window, cx)
            });
            window.render_frame(cx);
        })
        .unwrap();
        // Drain WindowFocus and anything else sent while opening.
        while commands.try_recv().is_ok() {}
        (dir, window, view, commands)
    }

    fn press(window: gpui_kit::AnyWindowHandle, key: &str, cx: &mut TestAppContext) {
        cx.update_window(window, |_, window, cx| {
            window.press(key, cx);
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn detail_title(view: &gpui_kit::Entity<MainView>, cx: &mut TestAppContext) -> Option<String> {
        cx.read(|cx| match &view.read(cx).detail {
            Some(DetailContent::Event(d)) => Some(d.title.clone()),
            Some(DetailContent::Task { title, .. }) => Some(title.clone()),
            None => None,
        })
    }

    #[gpui_kit::test]
    fn enter_opens_details_raw_json_toggles_and_escape_closes(cx: &mut TestAppContext) {
        let (_dir, window, view, _commands) = open_with_selected_event(cx);
        press(window, "enter", cx);
        assert_eq!(detail_title(&view, cx).as_deref(), Some("Soon"));
        assert!(!cx.read(|cx| view.read(cx).show_raw));

        cx.update_window(window, |_, window, cx| {
            window.click("toggle-raw", cx);
            window.render_frame(cx);
        })
        .unwrap();
        assert!(cx.read(|cx| view.read(cx).show_raw));

        press(window, "escape", cx);
        assert_eq!(detail_title(&view, cx), None);
    }

    /// The window is 800 px wide: no room for the sidebar, a week and the
    /// tasks together.
    #[gpui_kit::test]
    fn in_a_small_window_the_sidebar_makes_room_for_a_panel(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("takt.sqlite3");
        seed_one_event(&db);
        let (window, view, _commands) = open_in(&db, ViewKind::Week, cx);
        let shown = |cx: &mut TestAppContext| {
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                view.read(cx).sidebar_visible(window, cx)
            })
            .unwrap()
        };
        cx.run_until_parked();
        assert!(shown(cx));
        press(window, "g", cx);
        assert!(!shown(cx));
        press(window, "g", cx);
        assert!(shown(cx), "it comes back once the tasks are closed");
    }

    #[gpui_kit::test]
    fn k_on_the_first_row_loads_earlier_days_and_t_returns(cx: &mut TestAppContext) {
        let (_dir, window, view, _commands) = open_with_selected_event(cx);
        let model = cx.read(|cx| view.read(cx).model().clone());
        let from = cx.read(|cx| model.read(cx).from);

        press(window, "k", cx);
        assert_eq!(
            cx.read(|cx| model.read(cx).from),
            from - TimeDelta::days(PAGE_DAYS)
        );

        press(window, "t", cx);
        let (from_now, today) = cx.read(|cx| (model.read(cx).from, model.read(cx).today()));
        assert_eq!(from_now, today);
    }

    #[gpui_kit::test]
    fn k_below_the_first_row_moves_up(cx: &mut TestAppContext) {
        let (_dir, window, view, _commands) = open_with_selected_event(cx);
        let model = cx.read(|cx| view.read(cx).model().clone());
        // A second event after the first.
        {
            let db = cx.read(|cx| model.read(cx).db().to_owned());
            let mut store = takt_store::Store::open(&db).unwrap();
            let start = today_at(12);
            let event: Item<EventFields> = Item::from_value(json!({
                "id": "e2", "summary": "Later",
                "start": {"dateTime": start.to_rfc3339()},
                "end": {"dateTime": (start + TimeDelta::hours(1)).to_rfc3339()}
            }))
            .unwrap();
            store
                .apply_events_page("acc", "cal", &[event], None)
                .unwrap();
        }
        model.update(cx, |m, cx| m.reload(cx));
        cx.run_until_parked();
        let from = cx.read(|cx| model.read(cx).from);
        let last = cx.read(|cx| {
            let sections = &view.read(cx).list.read(cx).delegate().sections;
            let s = sections.len() - 1;
            IndexPath::new(sections[s].rows.len() - 1).section(s)
        });
        cx.update_window(window, |_, window, cx| {
            let list = view.read(cx).list.clone();
            list.update(cx, |list, cx| {
                list.set_selected_index(Some(last), window, cx)
            });
            window.render_frame(cx);
        })
        .unwrap();

        press(window, "k", cx);
        let selected = cx.read(|cx| view.read(cx).list.read(cx).selected_index());
        assert_eq!(selected.map(|ix| (ix.section, ix.row)), Some((0, 0)));
        assert_eq!(cx.read(|cx| model.read(cx).from), from);
    }

    #[gpui_kit::test]
    fn secondary_r_asks_sync_to_run_now(cx: &mut TestAppContext) {
        let (_dir, window, _view, commands) = open_with_selected_event(cx);
        press(window, "secondary-r", cx);
        assert_eq!(commands.try_recv(), Ok(Command::SyncNow));
    }

    #[cfg(not(target_os = "macos"))]
    #[gpui_kit::test]
    fn ctrl_r_asks_sync_to_run_now(cx: &mut TestAppContext) {
        let (_dir, window, _view, commands) = open_with_selected_event(cx);
        press(window, "ctrl-r", cx);
        assert_eq!(commands.try_recv(), Ok(Command::SyncNow));
    }

    #[gpui_kit::test]
    fn escape_keeps_the_selection_and_k_then_moves_up(cx: &mut TestAppContext) {
        let (_dir, window, view, _commands) = open_with_selected_event(cx);
        let model = cx.read(|cx| view.read(cx).model().clone());
        {
            let db = cx.read(|cx| model.read(cx).db().to_owned());
            let mut store = takt_store::Store::open(&db).unwrap();
            let start = today_at(12);
            let event: Item<EventFields> = Item::from_value(json!({
                "id": "e2", "summary": "Later",
                "start": {"dateTime": start.to_rfc3339()},
                "end": {"dateTime": (start + TimeDelta::hours(1)).to_rfc3339()}
            }))
            .unwrap();
            store
                .apply_events_page("acc", "cal", &[event], None)
                .unwrap();
        }
        model.update(cx, |m, cx| m.reload(cx));
        cx.run_until_parked();
        let from = cx.read(|cx| model.read(cx).from);
        let last = cx.read(|cx| {
            let sections = &view.read(cx).list.read(cx).delegate().sections;
            let s = sections.len() - 1;
            IndexPath::new(sections[s].rows.len() - 1).section(s)
        });
        cx.update_window(window, |_, window, cx| {
            let list = view.read(cx).list.clone();
            list.update(cx, |list, cx| {
                list.set_selected_index(Some(last), window, cx)
            });
            window.render_frame(cx);
        })
        .unwrap();

        press(window, "enter", cx);
        assert_eq!(detail_title(&view, cx).as_deref(), Some("Later"));
        press(window, "escape", cx);
        assert_eq!(detail_title(&view, cx), None);
        let selected = cx.read(|cx| view.read(cx).list.read(cx).selected_index());
        assert_eq!(selected, Some(last));

        press(window, "k", cx);
        let selected = cx.read(|cx| view.read(cx).list.read(cx).selected_index());
        assert_eq!(selected.map(|ix| (ix.section, ix.row)), Some((0, 0)));
        assert_eq!(cx.read(|cx| model.read(cx).from), from);
    }

    #[gpui_kit::test]
    fn remove_asks_first_then_sends_remove_account(cx: &mut TestAppContext) {
        let (_dir, window, _view, commands) = open_with_selected_event(cx);
        cx.update_window(window, |_, window, cx| {
            window.click("remove-acc", cx);
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert!(
            commands.try_recv().is_err(),
            "nothing is sent before confirming"
        );

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click("ok", cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(
            commands.try_recv(),
            Ok(Command::RemoveAccount {
                account_id: "acc".into()
            })
        );
    }

    #[gpui_kit::test]
    fn add_account_sends_add_account(cx: &mut TestAppContext) {
        let (_dir, window, _view, commands) = open_with_selected_event(cx);
        cx.update_window(window, |_, window, cx| window.click("add-account", cx))
            .unwrap();
        assert_eq!(commands.try_recv(), Ok(Command::AddAccount));
    }

    /// An hour of today in UTC, the zone the tests show: counting from now
    /// would put an event on the next day late in the evening.
    fn today_at(hour: u32) -> chrono::DateTime<Utc> {
        let today = crate::clock::now().date_naive();
        today.and_hms_opt(hour, 0, 0).unwrap().and_utc()
    }

    /// Seeds one event today at 10:00.
    fn seed_one_event(db: &std::path::Path) {
        let mut store = takt_store::Store::open(db).unwrap();
        store.upsert_account("acc", "me@example.com").unwrap();
        let cal: Item<CalendarListEntry> =
            Item::from_value(json!({"id": "cal", "selected": true})).unwrap();
        store.apply_calendar_list_page("acc", &[cal], None).unwrap();
        let start = today_at(10);
        let event: Item<EventFields> = Item::from_value(json!({
            "id": "e", "summary": "Soon",
            "start": {"dateTime": start.to_rfc3339()},
            "end": {"dateTime": (start + TimeDelta::hours(1)).to_rfc3339()}
        }))
        .unwrap();
        store
            .apply_events_page("acc", "cal", &[event], None)
            .unwrap();
    }

    #[gpui_kit::test]
    fn load_earlier_is_reachable_with_an_empty_agenda(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("takt.sqlite3");
        takt_store::Store::open(&db).unwrap();
        let (window, view) = open_main_view(&db, cx);
        cx.run_until_parked();
        let model = cx.read(|cx| view.read(cx).model().clone());
        let from = cx.read(|cx| model.read(cx).from);

        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click("load-earlier", cx);
        })
        .unwrap();
        cx.run_until_parked();

        assert_eq!(
            cx.read(|cx| model.read(cx).from),
            from - TimeDelta::days(PAGE_DAYS)
        );
    }

    /// The list asks for more whenever its end is near the bottom; with few
    /// events that used to extend the range forever.
    #[gpui_kit::test]
    fn scrolling_does_not_extend_a_sparse_agenda_forever(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("takt.sqlite3");
        seed_one_event(&db);
        let (window, view) = open_main_view(&db, cx);
        cx.run_until_parked();
        for _ in 0..20 {
            cx.update_window(window, |_, window, cx| window.render_frame(cx))
                .unwrap();
            cx.run_until_parked();
        }
        let model = cx.read(|cx| view.read(cx).model().clone());
        let (from, to, rows) = cx.read(|cx| {
            let m = model.read(cx);
            (m.from, m.to, m.snapshot.sections.len())
        });
        assert_eq!(rows, 1);
        assert!(
            (to - from).num_days() <= 2 * PAGE_DAYS,
            "range grew to {} days",
            (to - from).num_days()
        );

        // "Load later" still goes further by hand.
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.click("load-later", cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(
            cx.read(|cx| model.read(cx).to),
            to + TimeDelta::days(PAGE_DAYS)
        );
    }

    // ---- Day, week and month grids ----

    fn id(text: String) -> gpui_kit::SharedString {
        gpui_kit::SharedString::from(text)
    }

    fn timed(id: &str, title: &str, day: chrono::NaiveDate, hour: u32) -> Item<EventFields> {
        let start = day.and_hms_opt(hour, 0, 0).unwrap().and_utc();
        Item::from_value(json!({
            "id": id, "summary": title,
            "start": {"dateTime": start.to_rfc3339()},
            "end": {"dateTime": (start + TimeDelta::hours(1)).to_rfc3339()}
        }))
        .unwrap()
    }

    /// Seeds "Holiday" all day today and "Lunch" at 12:00 UTC today, plus `extra`.
    fn seed_today(db: &std::path::Path, extra: &[Item<EventFields>]) -> chrono::NaiveDate {
        let today = crate::clock::now().date_naive();
        let mut store = takt_store::Store::open(db).unwrap();
        store.upsert_account("acc", "me@example.com").unwrap();
        let cal: Item<CalendarListEntry> =
            Item::from_value(json!({"id": "cal", "summary": "Me", "selected": true})).unwrap();
        store.apply_calendar_list_page("acc", &[cal], None).unwrap();
        let holiday: Item<EventFields> = Item::from_value(json!({
            "id": "holiday", "summary": "Holiday",
            "start": {"date": today.to_string()},
            "end": {"date": (today + TimeDelta::days(1)).to_string()}
        }))
        .unwrap();
        let mut events = vec![holiday, timed("lunch", "Lunch", today, 12)];
        events.extend(extra.iter().cloned());
        store
            .apply_events_page("acc", "cal", &events, None)
            .unwrap();
        today
    }

    struct Grid {
        _dir: tempfile::TempDir,
        window: gpui_kit::AnyWindowHandle,
        view: gpui_kit::Entity<MainView>,
        commands: async_channel::Receiver<Command>,
        today: chrono::NaiveDate,
    }

    impl Grid {
        /// Opens `view` over today's seeded events, drawn, with the time grid
        /// scrolled to 11:00 so "Lunch" is on screen.
        fn open(view: ViewKind, extra: &[Item<EventFields>], cx: &mut TestAppContext) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let db = dir.path().join("takt.sqlite3");
            let today = seed_today(&db, extra);
            let (window, main, commands) = open_in(&db, view, cx);
            cx.run_until_parked();
            let grid = Self {
                _dir: dir,
                window,
                view: main,
                commands,
                today,
            };
            grid.frame(cx);
            grid.scroll_to_late_morning(cx);
            while grid.commands.try_recv().is_ok() {}
            grid
        }

        fn frame(&self, cx: &mut TestAppContext) {
            cx.update_window(self.window, |_, window, cx| window.render_frame(cx))
                .unwrap();
            cx.run_until_parked();
        }

        fn scroll_to_late_morning(&self, cx: &mut TestAppContext) {
            let view = self.view.clone();
            cx.update_window(self.window, |_, window, cx| {
                let scroll = view.read(cx).grid_scroll.clone();
                scroll.set_offset(point(px(0.), px(-11. * 52.)));
                window.refresh();
                window.render_frame(cx);
            })
            .unwrap();
        }

        fn click(&self, target: String, cx: &mut TestAppContext) {
            cx.update_window(self.window, |_, window, cx| {
                window.click(id(target), cx);
                window.render_frame(cx);
            })
            .unwrap();
            cx.run_until_parked();
            self.frame(cx);
        }

        fn press(&self, key: &str, cx: &mut TestAppContext) {
            press(self.window, key, cx);
            self.frame(cx);
        }

        fn shown(&self, cx: &mut TestAppContext) -> (ViewKind, chrono::NaiveDate) {
            cx.read(|cx| {
                let model = self.view.read(cx).model().read(cx);
                assert_eq!(model.snapshot.view, model.view(), "the read has landed");
                (model.view(), model.anchor())
            })
        }

        fn selected(&self, cx: &mut TestAppContext) -> Option<String> {
            cx.read(|cx| match self.view.read(cx).selected_event() {
                Some(RowKey::Event { event_id, .. }) => Some(event_id.clone()),
                _ => None,
            })
        }
    }

    #[gpui_kit::test]
    fn a_grid_told_to_scroll_past_its_end_draws_what_is_there(cx: &mut TestAppContext) {
        let today = crate::clock::now().date_naive();
        let tea = timed("tea", "Tea", today, 16);
        let grid = Grid::open(ViewKind::Week, &[tea], cx);
        let view = grid.view.clone();
        cx.update_window(grid.window, |_, window, cx| {
            // As it happens at 23:59: the last screenful begins well before it.
            let scroll = view.read(cx).grid_scroll.clone();
            scroll.set_offset(point(px(0.), px(-22. * 52.)));
            window.refresh();
            window.render_frame(cx);
            let block = id(format!("block-acc-cal-tea-{today}"));
            assert!(window.try_find(block).is_some());
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn clicking_a_block_selects_it_and_opens_its_details(cx: &mut TestAppContext) {
        let grid = Grid::open(ViewKind::Week, &[], cx);
        let today = grid.today;
        grid.click(format!("block-acc-cal-lunch-{today}"), cx);
        assert_eq!(detail_title(&grid.view, cx).as_deref(), Some("Lunch"));
        assert_eq!(grid.selected(cx).as_deref(), Some("lunch"));

        // In a window this small the details cover the bar.
        grid.press("escape", cx);
        assert_eq!(detail_title(&grid.view, cx), None);
        // The all-day strip's bar is keyed by the row's first day.
        let row = cx.read(|cx| grid.view.read(cx).model().read(cx).from);
        grid.click(format!("bar-acc-cal-holiday-{row}"), cx);
        assert_eq!(detail_title(&grid.view, cx).as_deref(), Some("Holiday"));

        // Escape closes the panel first, then drops the selection.
        grid.press("escape", cx);
        assert_eq!(detail_title(&grid.view, cx), None);
        assert_eq!(grid.selected(cx).as_deref(), Some("holiday"));
        grid.press("escape", cx);
        assert_eq!(grid.selected(cx), None);
    }

    #[gpui_kit::test]
    fn letter_and_number_keys_switch_views(cx: &mut TestAppContext) {
        let grid = Grid::open(ViewKind::Week, &[], cx);
        let today = grid.today;
        for (key, view) in [
            ("m", ViewKind::Month),
            ("d", ViewKind::Day),
            ("a", ViewKind::Agenda),
            ("w", ViewKind::Week),
            ("1", ViewKind::Day),
            ("3", ViewKind::Month),
            ("4", ViewKind::Agenda),
            ("2", ViewKind::Week),
        ] {
            grid.press(key, cx);
            assert_eq!(grid.shown(cx), (view, today), "after {key}");
        }
    }

    #[gpui_kit::test]
    fn keys_step_periods_and_days(cx: &mut TestAppContext) {
        let grid = Grid::open(ViewKind::Week, &[], cx);
        let today = grid.today;
        let day = |n: i64| today + TimeDelta::days(n);
        for (key, expected) in [
            ("j", day(7)),
            ("k", today),
            ("n", day(7)),
            ("p", today),
            ("pagedown", day(7)),
            ("pageup", today),
            ("right", day(1)),
            ("l", day(2)),
            ("left", day(1)),
            ("h", today),
        ] {
            grid.press(key, cx);
            assert_eq!(grid.shown(cx), (ViewKind::Week, expected), "after {key}");
        }

        grid.press("j", cx);
        grid.press("t", cx);
        assert_eq!(grid.shown(cx), (ViewKind::Week, today));

        // In the month, up and down move a week.
        grid.press("m", cx);
        grid.press("down", cx);
        assert_eq!(grid.shown(cx), (ViewKind::Month, day(7)));
        grid.press("up", cx);
        assert_eq!(grid.shown(cx), (ViewKind::Month, today));

        // In the day view a period is one day.
        grid.press("d", cx);
        grid.press("j", cx);
        assert_eq!(grid.shown(cx), (ViewKind::Day, day(1)));
    }

    #[gpui_kit::test]
    fn tab_walks_the_events_and_enter_opens_the_selected_one(cx: &mut TestAppContext) {
        let grid = Grid::open(ViewKind::Week, &[], cx);
        grid.press("tab", cx);
        assert_eq!(grid.selected(cx).as_deref(), Some("holiday"));
        grid.press("tab", cx);
        assert_eq!(grid.selected(cx).as_deref(), Some("lunch"));
        grid.press("tab", cx);
        assert_eq!(
            grid.selected(cx).as_deref(),
            Some("holiday"),
            "wraps around"
        );
        grid.press("shift-tab", cx);
        assert_eq!(grid.selected(cx).as_deref(), Some("lunch"));
        assert_eq!(
            detail_title(&grid.view, cx),
            None,
            "selecting opens nothing"
        );

        grid.press("enter", cx);
        assert_eq!(detail_title(&grid.view, cx).as_deref(), Some("Lunch"));
        // Open details follow the selection.
        grid.press("up", cx);
        assert_eq!(grid.selected(cx).as_deref(), Some("holiday"));
        assert_eq!(detail_title(&grid.view, cx).as_deref(), Some("Holiday"));
        grid.press("up", cx);
        assert_eq!(
            grid.selected(cx).as_deref(),
            Some("holiday"),
            "stops at the top"
        );
        grid.press("down", cx);
        assert_eq!(detail_title(&grid.view, cx).as_deref(), Some("Lunch"));
    }

    #[gpui_kit::test]
    fn enter_without_a_selection_opens_the_selected_day(cx: &mut TestAppContext) {
        let grid = Grid::open(ViewKind::Month, &[], cx);
        grid.press("right", cx);
        grid.press("enter", cx);
        assert_eq!(
            grid.shown(cx),
            (ViewKind::Day, grid.today + TimeDelta::days(1))
        );
    }

    #[gpui_kit::test]
    fn clicking_a_calendar_asks_to_hide_it(cx: &mut TestAppContext) {
        let grid = Grid::open(ViewKind::Week, &[], cx);
        grid.click("calendar-acc-cal".into(), cx);
        assert_eq!(
            grid.commands.try_recv(),
            Ok(Command::SetCalendarVisible {
                account_id: "acc".into(),
                calendar_id: "cal".into(),
                visible: false,
            })
        );
    }

    #[gpui_kit::test]
    fn toolbar_and_mini_calendar_move_the_view(cx: &mut TestAppContext) {
        let grid = Grid::open(ViewKind::Week, &[], cx);
        let today = grid.today;
        grid.click("next".into(), cx);
        assert_eq!(grid.shown(cx), (ViewKind::Week, today + TimeDelta::days(7)));
        grid.click("prev".into(), cx);
        grid.click("prev".into(), cx);
        assert_eq!(grid.shown(cx), (ViewKind::Week, today - TimeDelta::days(7)));
        grid.click("today".into(), cx);
        assert_eq!(grid.shown(cx), (ViewKind::Week, today));

        grid.click("view-month".into(), cx);
        assert_eq!(grid.shown(cx), (ViewKind::Month, today));
        grid.click("view-day".into(), cx);
        assert_eq!(grid.shown(cx), (ViewKind::Day, today));

        // The mini calendar jumps to a day and keeps the view.
        let first = today.with_day(1).unwrap();
        grid.click(format!("mini-{first}"), cx);
        assert_eq!(grid.shown(cx), (ViewKind::Day, first));

        // Its arrows page the mini month only.
        grid.click("mini-next".into(), cx);
        let next_month = first.checked_add_months(chrono::Months::new(1)).unwrap();
        assert_eq!(cx.read(|cx| grid.view.read(cx).mini_month), next_month);
        assert_eq!(grid.shown(cx), (ViewKind::Day, first));
        grid.click(format!("mini-{next_month}"), cx);
        assert_eq!(grid.shown(cx), (ViewKind::Day, next_month));
    }

    #[gpui_kit::test]
    fn a_week_header_opens_its_day(cx: &mut TestAppContext) {
        let grid = Grid::open(ViewKind::Week, &[], cx);
        let from = cx.read(|cx| grid.view.read(cx).model().read(cx).from);
        grid.click(format!("head-{from}"), cx);
        assert_eq!(grid.shown(cx), (ViewKind::Day, from));
    }

    #[gpui_kit::test]
    fn a_full_month_cell_says_how_many_more_and_opens_the_day(cx: &mut TestAppContext) {
        let today = crate::clock::now().date_naive();
        let extra: Vec<_> = (0..10)
            .map(|n| timed(&format!("extra{n}"), "Extra", today, 8 + n))
            .collect();
        let grid = Grid::open(ViewKind::Month, &extra, cx);
        cx.read(|cx| {
            let month = &grid.view.read(cx).model().read(cx).snapshot.month;
            let week = month
                .weeks
                .iter()
                .find(|week| week.days.contains(&today))
                .unwrap();
            assert_eq!(week.bars.len(), 12);
            assert_eq!(month.order.len(), 12);
        });

        // Selecting a day keeps the month; its number opens the day. Not
        // today's: a click in the middle of its full cell lands on an event.
        let first = today
            .with_day(if today.day() == 1 { 2 } else { 1 })
            .unwrap();
        grid.click(format!("day-{first}"), cx);
        assert_eq!(grid.shown(cx), (ViewKind::Month, first));
        grid.click(format!("more-{today}"), cx);
        assert_eq!(grid.shown(cx), (ViewKind::Day, today));

        grid.press("m", cx);
        grid.click(format!("num-{first}"), cx);
        assert_eq!(grid.shown(cx), (ViewKind::Day, first));
    }

    #[gpui_kit::test]
    fn a_hidden_calendars_events_leave_the_grid(cx: &mut TestAppContext) {
        let grid = Grid::open(ViewKind::Week, &[], cx);
        let model = cx.read(|cx| grid.view.read(cx).model().clone());
        assert_eq!(cx.read(|cx| model.read(cx).snapshot.grid.order.len()), 2);
        grid.press("tab", cx);
        assert!(grid.selected(cx).is_some());

        // What the sync thread does for SetCalendarVisible.
        let changes = {
            let db = cx.read(|cx| model.read(cx).db().to_owned());
            takt_store::Store::open(&db)
                .unwrap()
                .set_calendar_visible("acc", "cal", Some(false))
                .unwrap()
        };
        model.update(cx, |m, cx| {
            m.handle_sync_event(
                takt_sync::SyncEvent::Changed {
                    account_id: "acc".into(),
                    changes,
                },
                cx,
            )
        });
        cx.run_until_parked();
        grid.frame(cx);
        cx.read(|cx| {
            let snapshot = &model.read(cx).snapshot;
            assert!(snapshot.grid.order.is_empty());
            assert!(!snapshot.calendars[0].visible);
        });
        assert_eq!(grid.selected(cx), None, "its selection goes with it");
    }

    fn has(grid: &Grid, target: &'static str, cx: &mut TestAppContext) -> bool {
        cx.update_window(grid.window, |_, window, _| {
            window.try_find(target).is_some()
        })
        .unwrap()
    }

    /// Types into whatever has the keyboard, and lets a search finish.
    fn type_text(grid: &Grid, text: &str, cx: &mut TestAppContext) {
        cx.update_window(grid.window, |_, window, cx| {
            window.input(text, cx);
            window.render_frame(cx);
        })
        .unwrap();
        cx.run_until_parked();
        grid.frame(cx);
    }

    #[gpui_kit::test]
    fn the_palette_finds_an_event_weeks_away_and_opens_it(cx: &mut TestAppContext) {
        let day = crate::clock::now().date_naive() + TimeDelta::days(45);
        let grid = Grid::open(
            ViewKind::Week,
            &[timed("far", "Zebra planning", day, 15)],
            cx,
        );
        grid.press("ctrl-k", cx);
        assert!(has(&grid, "palette", cx));
        type_text(&grid, "plan zeb", cx);
        grid.press("enter", cx);
        assert!(!has(&grid, "palette", cx));
        assert_eq!(
            detail_title(&grid.view, cx).as_deref(),
            Some("Zebra planning")
        );
        assert_eq!(grid.shown(cx), (ViewKind::Week, day));
        assert_eq!(grid.selected(cx).as_deref(), Some("far"));
    }

    #[gpui_kit::test]
    fn the_palette_runs_commands_and_goes_to_dates(cx: &mut TestAppContext) {
        let grid = Grid::open(ViewKind::Week, &[], cx);
        grid.press("ctrl-k", cx);
        // Letters are text here, not the calendar's keys.
        type_text(&grid, "show mon", cx);
        assert_eq!(grid.shown(cx).0, ViewKind::Week);
        grid.press("enter", cx);
        assert_eq!(grid.shown(cx).0, ViewKind::Month);

        grid.press("ctrl-k", cx);
        type_text(&grid, "2027-03-05", cx);
        grid.press("enter", cx);
        assert_eq!(grid.shown(cx).1, "2027-03-05".parse().unwrap());
    }

    #[gpui_kit::test]
    fn closing_the_palette_gives_the_keyboard_back(cx: &mut TestAppContext) {
        let grid = Grid::open(ViewKind::Week, &[], cx);
        for close in ["escape", "ctrl-k"] {
            grid.press("ctrl-k", cx);
            assert!(has(&grid, "palette", cx));
            grid.press(close, cx);
            assert!(!has(&grid, "palette", cx));
        }
        grid.press("m", cx);
        assert_eq!(grid.shown(cx).0, ViewKind::Month);
    }

    #[gpui_kit::test]
    fn settings_apply_as_they_are_changed(cx: &mut TestAppContext) {
        use crate::appearance::{Mode, TextSize};
        use crate::ui::look;
        use crate::ui::theme::tokens;

        let grid = Grid::open(ViewKind::Week, &[], cx);
        grid.click("open-settings".into(), cx);
        assert!(has(&grid, "settings", cx));
        grid.click("mode-dark".into(), cx);
        assert!(cx.read(|cx| tokens(cx).dark));
        grid.click("theme-Nord".into(), cx);
        assert_eq!(cx.read(|cx| look::settings(cx).dark), "Nord");

        // A copy of the theme can be changed.
        grid.click("customize-theme".into(), cx);
        let own = cx.read(look::settings);
        assert_eq!(own.dark, "My Nord");
        assert_eq!(own.themes.len(), 1);
        assert!(has(&grid, "delete-theme", cx));
        grid.click("delete-theme".into(), cx);
        let settings = cx.read(look::settings);
        assert!(settings.themes.is_empty());
        assert_eq!(settings.dark, "takt Dark");
        assert_eq!(settings.mode, Mode::Dark);
        assert_eq!(settings.text_size, TextSize::Default);

        grid.press("escape", cx);
        assert!(!has(&grid, "settings", cx));
        grid.press("m", cx);
        assert_eq!(grid.shown(cx).0, ViewKind::Month);
    }

    #[gpui_kit::test]
    fn the_sidebar_hides_and_leaves_its_button_behind(cx: &mut TestAppContext) {
        let grid = Grid::open(ViewKind::Week, &[], cx);
        assert!(has(&grid, "new-event", cx));
        assert!(!has(&grid, "bar-new-event", cx));
        grid.press("ctrl-b", cx);
        assert!(!has(&grid, "new-event", cx));
        assert!(has(&grid, "bar-new-event", cx));
        grid.click("toggle-sidebar".into(), cx);
        assert!(has(&grid, "new-event", cx));
    }

    /// The heads are a cached view, so their height is worked out beforehand.
    #[gpui_kit::test]
    fn the_hours_start_right_under_the_all_day_events(cx: &mut TestAppContext) {
        for count in [0, 2, 9] {
            let today = crate::clock::now().date_naive();
            let events: Vec<_> = (0..count)
                .map(|n| {
                    Item::from_value(json!({
                        "id": format!("day{n}"), "summary": "All day",
                        "start": {"date": today.to_string()},
                        "end": {"date": (today + TimeDelta::days(1)).to_string()}
                    }))
                    .unwrap()
                })
                .collect();
            let grid = Grid::open(ViewKind::Week, &events, cx);
            let (all_day, hours) = cx
                .update_window(grid.window, |_, window, _| {
                    (
                        window.find("all-day").bounds(),
                        window.find("time-grid").bounds(),
                    )
                })
                .unwrap();
            assert_eq!(all_day.bottom() + px(1.), hours.top(), "{count} events");
        }
    }

    #[gpui_kit::test]
    fn glass_knows_the_events_on_screen(cx: &mut TestAppContext) {
        use crate::ui::glass::{Part, noted};

        let today = crate::clock::now().date_naive();
        let grid = Grid::open(ViewKind::Day, &[timed("one", "One", today, 12)], cx);
        let block = |cx: &mut TestAppContext| {
            cx.update_window(grid.window, |_, window, _| {
                window
                    .find(id(format!("block-acc-cal-one-{today}")))
                    .bounds()
            })
            .unwrap()
        };
        let shown = block(cx);
        let noted_now = noted(Part::Grid);
        assert!(noted_now.contains(&shown), "{noted_now:?}");
        // Opening a card draws the window again, but notes nothing twice.
        grid.click(format!("block-acc-cal-one-{today}"), cx);
        assert_eq!(noted(Part::Grid).len(), noted_now.len());
        // The agenda has no blocks, so nothing is left behind.
        grid.press("escape", cx);
        grid.press("a", cx);
        assert_eq!(noted(Part::Grid).len(), 0);
        assert_eq!(noted(Part::DayHeads).len(), 0);
    }

    #[gpui_kit::test]
    fn details_go_to_the_other_side_of_the_grid(cx: &mut TestAppContext) {
        let today = crate::clock::now().date_naive();
        let monday = today - TimeDelta::days(today.weekday().num_days_from_monday().into());
        let sunday = monday + TimeDelta::days(6);
        let grid = Grid::open(
            ViewKind::Week,
            &[
                timed("first", "First", monday, 14),
                timed("last", "Last", sunday, 14),
            ],
            cx,
        );
        let mut card_beside = |event: &str, day| {
            grid.press("escape", cx);
            grid.click(format!("block-acc-cal-{event}-{day}"), cx);
            cx.update_window(grid.window, |_, window, _| {
                let card = window.find("detail-panel").bounds();
                let block = window
                    .find(id(format!("block-acc-cal-{event}-{day}")))
                    .bounds();
                assert!(
                    !card.intersects(&block),
                    "{event}: {card:?} covers {block:?}"
                );
                let gap = (card.left() - block.right()).max(block.left() - card.right());
                assert!(gap < px(16.), "{event}: {card:?} is far from {block:?}");
                card.left() < block.left()
            })
            .unwrap()
        };
        assert!(!card_beside("first", monday));
        assert!(card_beside("last", sunday));
    }
}
