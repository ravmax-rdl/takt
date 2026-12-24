//! Tracked time as part of the main view: the timer and its keys, what it
//! watches while it runs, and the panel and overlays that belong to it.

use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use chrono_tz::Tz;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{WindowExt as _, h_flex};
use gpui_kit::*;
use takt_time::{Away, Entry, IdleWatch, NewEntry, Origin, format_clock, stale_since};

use crate::agenda::{DEFAULT_COLOR, RowKey, parse_hex};
use crate::clock;
use crate::entry::format_minutes;
use crate::keys::{ToggleCompare, ToggleTimer, ToggleTimesheet};
use crate::tasks::TaskRef;
use crate::tracked::{Target, entry_for_task, target_for};
use crate::ui::controls::{floating_card, ghost_button, icon, primary_button};
use crate::ui::editing::EventRef;
use crate::ui::main_view::MainView;
use crate::ui::theme::{TextStyles as _, tokens};
use crate::ui::timer_pill::TimerPill;
use crate::ui::timesheet::Timesheet;
use crate::ui::tracker::{Changed, Tracker, settings};
use crate::view::ViewKind;

/// Writes of events made from tracked time use IDs from here up, so they
/// never meet an event's or a task's.
pub const TIME_WRITE_BASE: u64 = 1 << 41;

/// How often the timer looks for input, in seconds, and how many looks make
/// a minute.
const WATCH_SECONDS: u64 = 5;
const LOOKS_PER_MINUTE: u32 = 12;

/// A running entry that no one has been seen with for this long was left
/// behind by a crash or a shutdown.
const LEFT_BEHIND: TimeDelta = TimeDelta::minutes(3);

/// A calendar tracked time can count for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalChoice {
    pub account_id: String,
    pub calendar_id: String,
    /// What a list of calendars calls it: with the account when several have
    /// the same name.
    pub label: String,
    /// Its name alone, unless another calendar has the same.
    pub name: String,
    pub color: u32,
    pub writable: bool,
    pub primary: bool,
}

/// A question about time that went by without anyone at the computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AwayPrompt {
    /// Input stopped and came back.
    Idle(Away),
    /// takt was not running: it was shut down or crashed at `since`.
    Closed { since: DateTime<Utc> },
}

/// What a write sent for tracked time is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum TimeWrite {
    /// A new event for the entry.
    Create(i64, String),
    /// The end of the event the entry was tracked from.
    SetEnd(i64),
}

pub(super) struct TimeUi {
    pub tracker: Entity<Tracker>,
    pub pill: Entity<TimerPill>,
    pub sheet: Entity<Timesheet>,
    pub sheet_open: bool,
    /// The plan and the tracked time side by side.
    pub compare: bool,
    /// The tracked block selected in the compare view.
    pub selected: Option<i64>,
    /// A press on the block that was selected before asks to delete it.
    pub confirm_delete: Option<i64>,
    pub drag: Option<crate::ui::time_drag::EntryDrag>,
    /// The question, and the id of the entry it is about.
    pub away: Option<(i64, AwayPrompt)>,
    pub writes: HashMap<u64, TimeWrite>,
    pub next_write: u64,
    idle: IdleWatch,
    /// The entry the idle watch is about.
    watched: Option<i64>,
    watch: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl TimeUi {
    pub fn new(db: &Path, tz: Tz, window: &mut Window, cx: &mut Context<MainView>) -> Self {
        let options = settings(cx);
        let path = db.with_file_name(takt_time::FILE_NAME);
        let tracker = cx.new(|_| Tracker::new(&path, options, tz));
        let main = cx.entity().downgrade();
        let pill = cx.new(|cx| TimerPill::new(&tracker, main.clone(), window, cx));
        let sheet = cx.new(|cx| Timesheet::new(&tracker, main, tz, window, cx));
        let subscriptions = vec![
            cx.subscribe_in(&tracker, window, |this, _, _: &Changed, window, cx| {
                this.on_time_changed(window, cx)
            }),
            cx.subscribe_in(&sheet, window, |this, _, event, window, cx| {
                this.on_sheet_event(event, window, cx)
            }),
        ];
        // A timer that was running when takt was last closed, and not seen
        // since: ask what to do with the time in between.
        let tracker_state = tracker.read(cx);
        let away = tracker_state.running.as_ref().and_then(|running| {
            stale_since(
                running,
                tracker_state.last_seen(),
                clock::now(),
                LEFT_BEHIND,
            )
            .map(|since| (running.id, since))
        });
        Self {
            tracker,
            pill,
            sheet,
            sheet_open: false,
            compare: false,
            selected: None,
            confirm_delete: None,
            drag: None,
            away: away.map(|(id, since)| (id, AwayPrompt::Closed { since })),
            writes: HashMap::new(),
            next_write: TIME_WRITE_BASE,
            idle: IdleWatch::new(options.idle_minutes),
            watched: None,
            watch: None,
            _subscriptions: subscriptions,
        }
    }
}

/// A calendar's name for a list, with the account's email when there are
/// several accounts.
fn calendar_label(summary: &str, email: Option<&str>) -> String {
    match email {
        Some(email) => format!("{summary} · {email}"),
        None => summary.to_owned(),
    }
}

impl MainView {
    pub fn tracker(&self) -> &Entity<Tracker> {
        &self.time.tracker
    }

    /// The entry that runs, if one does.
    pub fn running_entry(&self, cx: &App) -> Option<Entry> {
        self.time.tracker.read(cx).running.clone()
    }

    #[cfg(test)]
    pub(super) fn time_pill(&self) -> &Entity<TimerPill> {
        &self.time.pill
    }

    #[cfg(test)]
    pub(super) fn timesheet(&self) -> &Entity<Timesheet> {
        &self.time.sheet
    }

    pub fn timesheet_open(&self) -> bool {
        self.time.sheet_open
    }

    pub fn compare_shown(&self) -> bool {
        self.time.compare
    }

    /// The calendars an entry can count for: the ones takt shows.
    pub(super) fn time_calendars(&self, cx: &App) -> Vec<CalChoice> {
        let snapshot = &self.model.read(cx).snapshot;
        let several = snapshot.accounts.len() > 1;
        let mut choices: Vec<CalChoice> = snapshot
            .calendars
            .iter()
            .filter(|c| c.visible)
            .map(|c| {
                let email = snapshot
                    .accounts
                    .iter()
                    .find(|a| a.account_id == c.account_id)
                    .map(|a| a.email.as_str())
                    .filter(|_| several);
                CalChoice {
                    account_id: c.account_id.clone(),
                    calendar_id: c.calendar_id.clone(),
                    label: calendar_label(&c.summary, email),
                    name: c.summary.clone(),
                    color: c
                        .background_color
                        .as_deref()
                        .and_then(parse_hex)
                        .unwrap_or(DEFAULT_COLOR),
                    writable: matches!(c.access_role.as_deref(), Some("owner" | "writer")),
                    primary: c.primary,
                }
            })
            .collect();
        // Two calendars of one name need more than the name.
        let names: Vec<String> = choices.iter().map(|c| c.name.clone()).collect();
        for choice in &mut choices {
            if names.iter().filter(|n| **n == choice.name).count() > 1 {
                choice.name = calendar_label(&choice.name, Some(&choice.account_id));
            }
        }
        // The select tells rows apart by label.
        for ix in 0..choices.len() {
            if choices[..ix].iter().any(|c| c.label == choices[ix].label) {
                choices[ix].label = format!("{} ({})", choices[ix].label, choices[ix].calendar_id);
            }
        }
        choices
    }

    /// The calendars events can be added to.
    pub(super) fn time_targets(&self, cx: &App) -> Vec<Target> {
        self.time_calendars(cx)
            .into_iter()
            .filter(|c| c.writable)
            .map(|c| Target {
                account_id: c.account_id,
                calendar_id: c.calendar_id,
                primary: c.primary,
            })
            .collect()
    }

    /// The colour an entry is drawn in.
    pub(crate) fn entry_color(&self, entry: &Entry, cx: &App) -> u32 {
        let snapshot = &self.model.read(cx).snapshot;
        crate::tracked::color_of(entry, |account, calendar| {
            snapshot
                .calendars
                .iter()
                .find(|c| c.account_id == account && c.calendar_id == calendar)
                .and_then(|c| c.background_color.clone())
        })
    }

    /// The calendar a new entry counts for when nothing says: the one that
    /// events are added to first.
    pub(super) fn default_calendar(&self, cx: &App) -> Option<(String, String)> {
        let blank = NewEntry::titled("");
        let entry = Entry {
            id: 0,
            title: blank.title,
            start: clock::now(),
            end: None,
            account_id: None,
            calendar_id: None,
            color: None,
            from: Origin::Free,
            added: None,
            note: String::new(),
        };
        let targets = self.time_targets(cx);
        target_for(&entry, &targets).map(|t| (t.account_id.clone(), t.calendar_id.clone()))
    }

    // ---- Starting and stopping ----

    /// Starts tracking `new`. A timer that runs stops at this moment.
    pub(crate) fn start_timer(
        &mut self,
        mut new: NewEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if new.calendar_id.is_none()
            && new.account_id.is_none()
            && matches!(new.from, Origin::Free)
            && let Some((account, calendar)) = self.default_calendar(cx)
        {
            new.account_id = Some(account);
            new.calendar_id = Some(calendar);
        }
        let started = self
            .time
            .tracker
            .update(cx, |tracker, cx| tracker.start(new, cx));
        if let Err(message) = started {
            self.notice(format!("The timer did not start: {message}"), window, cx);
        }
        self.focus_view(window, cx);
    }

    pub(crate) fn start_timer_for_event(
        &mut self,
        event: &EventRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let new = NewEntry {
            title: event.title.clone(),
            account_id: Some(event.account_id.clone()),
            calendar_id: Some(event.calendar_id.clone()),
            color: Some(event.color),
            from: Origin::Event {
                account_id: event.account_id.clone(),
                calendar_id: event.calendar_id.clone(),
                event_id: event.event_id.clone(),
                instance_id: event.instance_id.clone(),
            },
            note: String::new(),
        };
        self.start_timer(new, window, cx);
    }

    pub(crate) fn start_timer_for_task(
        &mut self,
        task: &TaskRef,
        title: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let new = entry_for_task(&task.account_id, &task.list_id, &task.task_id, title);
        self.start_timer(new, window, cx);
    }

    /// Tracks the task whose details are open.
    pub(crate) fn start_timer_for_shown_task(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let (Some(key), Some(crate::ui::detail_panel::DetailContent::Task { title, .. })) =
            (&self.detail_key, &self.detail)
            && let Some(task) = TaskRef::from_key(key)
        {
            let title = title.clone();
            self.start_timer_for_task(&task, &title, window, cx);
        }
    }

    /// Stops the timer and says how long it ran.
    pub(crate) fn stop_timer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(running) = self.running_entry(cx) else {
            return;
        };
        match self.time.tracker.update(cx, |tracker, cx| tracker.stop(cx)) {
            Ok(Some(entry)) => {
                let minutes = entry.length(clock::now()).num_minutes();
                let title = if running.title.is_empty() {
                    "(No title)".to_owned()
                } else {
                    running.title.clone()
                };
                window.push_notification(
                    Notification::success(format!("{} on {title}.", format_minutes(minutes))),
                    cx,
                );
            }
            Ok(None) => {}
            Err(message) => self.notice(format!("The timer did not stop: {message}"), window, cx),
        }
    }

    /// What the timer key acts on: the task selected in the tasks panel when
    /// that has the keyboard, else the event selected, else a task whose
    /// details are open.
    fn timer_target(&self, window: &Window, cx: &App) -> Option<TimerTarget> {
        let panel = self.tasks.read(cx);
        if panel.focus_handle(cx).contains_focused(window, cx)
            && let Some(task) = panel.selected()
        {
            let title = panel
                .lists
                .iter()
                .flat_map(|list| list.open.iter().chain(&list.done))
                .find(|t| t.task == *task)
                .map(|t| t.title.clone())?;
            return Some(TimerTarget::Task(task.clone(), title));
        }
        if let Some(event) = self.target_event(cx) {
            return Some(TimerTarget::Event(event));
        }
        if let (
            Some(RowKey::Task { .. }),
            Some(crate::ui::detail_panel::DetailContent::Task { title, .. }),
        ) = (&self.detail_key, &self.detail)
        {
            let task = TaskRef::from_key(self.detail_key.as_ref()?)?;
            return Some(TimerTarget::Task(task, title.clone()));
        }
        None
    }

    /// `s`: stops the timer that runs, else tracks what is selected, else
    /// asks what to track.
    pub(super) fn on_toggle_timer(
        &mut self,
        _: &ToggleTimer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.running_entry(cx).is_some() {
            return self.stop_timer(window, cx);
        }
        match self.timer_target(window, cx) {
            Some(TimerTarget::Event(event)) => self.start_timer_for_event(&event, window, cx),
            Some(TimerTarget::Task(task, title)) => {
                self.start_timer_for_task(&task, &title, window, cx)
            }
            None => self.open_start_box(window, cx),
        }
    }

    /// The tray's start and stop.
    pub fn tray_toggle_timer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.running_entry(cx).is_some() {
            self.stop_timer(window, cx);
        } else {
            self.open_start_box(window, cx);
        }
    }

    // ---- The compare view and the timesheet ----

    pub(super) fn on_toggle_compare(
        &mut self,
        _: &ToggleCompare,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_compare(!self.time.compare, window, cx);
    }

    pub(crate) fn set_compare(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        // Only the hours have room for two columns.
        if on && !self.model.read(cx).view().has_time_grid() {
            self.show_view(ViewKind::Week, window, cx);
        }
        self.time.compare = on;
        if !on {
            self.time.selected = None;
            self.time.drag = None;
        }
        cx.notify();
    }

    pub(super) fn on_toggle_timesheet(
        &mut self,
        _: &ToggleTimesheet,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_timesheet(window, cx);
    }

    pub fn toggle_timesheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_timesheet_open(!self.timesheet_visible(), window, cx);
    }

    /// Whether the timesheet is on screen: the editor takes its place while
    /// it is open.
    pub fn timesheet_visible(&self) -> bool {
        self.time.sheet_open && self.editor.is_none()
    }

    pub(super) fn set_timesheet_open(
        &mut self,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.timesheet_visible() == open {
            return;
        }
        self.time.sheet_open = open;
        if open {
            // One panel at a time on this side.
            self.tasks_open = false;
            self.close_insights(cx);
            self.time
                .sheet
                .update(cx, |sheet, cx| sheet.opened(window, cx));
            // The tasks list may have held the keyboard, and is gone now.
            self.focus_view(window, cx);
        } else {
            self.focus_view(window, cx);
        }
        cx.notify();
    }

    pub(super) fn on_sheet_event(
        &mut self,
        event: &crate::ui::timesheet::TimesheetEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            crate::ui::timesheet::TimesheetEvent::Close => {
                self.set_timesheet_open(false, window, cx)
            }
        }
    }

    // ---- Overlays ----

    /// Asks what to track, and starts it.
    pub(crate) fn open_start_box(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_start(window, cx);
    }

    /// The card of the entry that runs, from its pill.
    pub(crate) fn open_timer_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(running) = self.running_entry(cx) {
            self.open_entry_card(running.id, window, cx);
        }
    }

    // ---- What happens while it runs ----

    /// The window is new: a timer left running from before is watched again.
    pub(super) fn resume_time(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.on_time_changed(window, cx);
    }

    /// Something about the tracked time changed.
    fn on_time_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let running = self.running_entry(cx);
        let id = running.as_ref().map(|r| r.id);
        if self.time.watched != id {
            // A different timer, or none: a gap before is not about it.
            self.time.idle.reset();
            self.time.watched = id;
        }
        // A question is about the entry that was running when it was asked.
        if self.time.away.is_some_and(|(about, _)| Some(about) != id) {
            self.time.away = None;
        }
        if let Some(selected) = self.time.selected
            && self.time.tracker.read(cx).get(selected).is_none()
        {
            self.time.selected = None;
        }
        match (running.is_some(), self.time.watch.is_some()) {
            (true, false) => {
                self.time.watch = Some(cx.spawn_in(window, async move |this, cx| {
                    let mut looks = 0u32;
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_secs(WATCH_SECONDS))
                            .await;
                        looks += 1;
                        let go = this.update_in(cx, |view, _, cx| {
                            view.watch_timer(looks.is_multiple_of(LOOKS_PER_MINUTE), cx)
                        });
                        if !go.unwrap_or(false) {
                            break;
                        }
                    }
                }));
            }
            (false, true) => self.time.watch = None,
            _ => {}
        }
        self.update_tray_timer(cx);
        cx.notify();
    }

    /// One look at the timer while it runs: has anyone left, and, once a
    /// minute, note that takt is still here. False when it no longer runs.
    fn watch_timer(&mut self, minute: bool, cx: &mut Context<Self>) -> bool {
        if self.running_entry(cx).is_none() {
            self.time.watch = None;
            return false;
        }
        let now = clock::now();
        if let Some(idle) = crate::idle::since_last_input()
            && let Ok(idle) = TimeDelta::from_std(idle)
        {
            self.idle_sample(now, idle, cx);
        }
        if minute {
            self.time
                .tracker
                .update(cx, |tracker, _| tracker.touch_seen(now));
            self.update_tray_timer(cx);
        }
        true
    }

    /// Feeds the idle watch. Public for the tests, which cannot move a mouse.
    pub(crate) fn idle_sample(
        &mut self,
        now: DateTime<Utc>,
        idle: TimeDelta,
        cx: &mut Context<Self>,
    ) {
        let Some(away) = self.time.idle.sample(now, idle) else {
            return;
        };
        if self.time.away.is_none()
            && let Some(running) = self.running_entry(cx)
        {
            self.time.away = Some((running.id, AwayPrompt::Idle(away)));
            cx.notify();
        }
    }

    /// The tray's tooltip and menu say what runs.
    pub(crate) fn update_tray_timer(&self, cx: &mut Context<Self>) {
        let running = self.running_entry(cx);
        let text = match &running {
            Some(entry) => {
                let title = if entry.title.is_empty() {
                    "(No title)"
                } else {
                    entry.title.as_str()
                };
                format!(
                    "takt: {title}, {}",
                    format_clock((clock::now() - entry.start).num_seconds())
                )
            }
            None => "takt".to_owned(),
        };
        crate::shell::set_tray_timer(cx, &text, running.is_some());
    }

    // ---- The question about time away ----

    /// What the card says, and the three things it offers.
    pub(super) fn away_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (about, away) = self.time.away?;
        let running = self.running_entry(cx).filter(|r| r.id == about)?;
        let tz = self.model.read(cx).tz;
        let use_24h = self.model.read(cx).snapshot.use_24h;
        let clock =
            |t: DateTime<Utc>| crate::entry::format_time(t.with_timezone(&tz).time(), use_24h);
        let now = clock::now();
        let (from, to) = match away {
            AwayPrompt::Idle(a) => (a.from, a.to),
            AwayPrompt::Closed { since } => (since, now),
        };
        let length = format_minutes((to - from).num_minutes());
        let text = match away {
            AwayPrompt::Idle(_) => {
                format!("You were away {length} ({}–{}).", clock(from), clock(to))
            }
            AwayPrompt::Closed { .. } => {
                format!("takt was closed for {length}, since {}.", clock(from))
            }
        };
        let t = tokens(cx);
        let title = if running.title.is_empty() {
            "(No title)".to_owned()
        } else {
            running.title.clone()
        };
        Some(
            floating_card(cx)
                .id("away-card")
                .absolute()
                .bottom(px(16.))
                .right(px(16.))
                .w(px(360.))
                .p(px(14.))
                .gap(px(10.))
                .child(
                    h_flex()
                        .gap(px(8.))
                        .items_start()
                        .child(
                            div()
                                .pt(px(2.))
                                .child(icon(gpui_kit::assets::IconName::Clock, t.text_tertiary)),
                        )
                        .child(
                            gpui_kit::component::v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(div().body_medium().child(text))
                                .child(
                                    div()
                                        .caption()
                                        .truncate()
                                        .text_color(t.text_tertiary)
                                        .child(format!("The timer for {title} kept running.")),
                                ),
                        ),
                )
                .child(
                    h_flex()
                        .gap(px(6.))
                        .justify_end()
                        .child(
                            ghost_button("away-keep", "Keep")
                                .tooltip("Leave the time as it is")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.resolve_away(AwayAnswer::Keep, window, cx)
                                })),
                        )
                        .child(
                            primary_button("away-take-off", "Take it off")
                                .tooltip("Remove the time away from the entry")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.resolve_away(AwayAnswer::TakeOff, window, cx)
                                })),
                        )
                        .child(
                            ghost_button("away-stop", format!("Stop at {}", clock(from)))
                                .tooltip("End the entry when you left")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.resolve_away(AwayAnswer::Stop, window, cx)
                                })),
                        ),
                )
                .test_support()
                .into_any_element(),
        )
    }

    pub(crate) fn resolve_away(
        &mut self,
        answer: AwayAnswer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((about, away)) = self.time.away.take() else {
            return;
        };
        let (from, to) = match away {
            AwayPrompt::Idle(a) => (a.from, a.to),
            AwayPrompt::Closed { since } => (since, clock::now()),
        };
        if let Some(running) = self.running_entry(cx).filter(|r| r.id == about) {
            let done = match answer {
                AwayAnswer::Keep => Ok(()),
                AwayAnswer::TakeOff => self
                    .time
                    .tracker
                    .update(cx, |tracker, cx| tracker.take_out(running.id, from, to, cx))
                    .map(|_| ()),
                AwayAnswer::Stop => self
                    .time
                    .tracker
                    .update(cx, |tracker, cx| tracker.stop_at(from, cx))
                    .map(|_| ()),
            };
            if let Err(message) = done {
                self.notice(format!("The time was not changed: {message}"), window, cx);
            }
        }
        self.time.idle.reset();
        cx.notify();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AwayAnswer {
    Keep,
    TakeOff,
    Stop,
}

enum TimerTarget {
    Event(EventRef),
    Task(TaskRef, String),
}
