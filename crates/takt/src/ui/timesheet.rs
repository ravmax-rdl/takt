//! The timesheet: tracked time of a day or a week in a panel beside the
//! calendar, with what it adds up to, and the way into the calendar.

use std::collections::BTreeMap;

use chrono::{DateTime, Datelike as _, NaiveDate, TimeDelta, Utc, Weekday};
use chrono_tz::Tz;
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::input::{Escape, InputEvent};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use takt_store::{Occurrence, Store, local_days};
use takt_time::{
    Added, Entry, NewEntry, Origin, Span, day_start, format_clock, total, totals_by_calendar,
    totals_by_day,
};

use crate::agenda::{DEFAULT_COLOR, title_of};
use crate::clock;
use crate::entry::{format_minutes, format_time};
use crate::keys::{TIMESHEET_CONTEXT, TIMESHEET_EDIT_CONTEXT};
use crate::tracked::{entry_for_event, without_tracking};
use crate::ui::controls::{
    PANEL_HEADER_HEIGHT, ghost_button, icon, icon_button, primary_button, segment, segmented,
    small_icon_button,
};
use crate::ui::entry_form::EntryForm;
use crate::ui::main_view::MainView;
use crate::ui::theme::{CONTROL_HEIGHT, RADIUS_MD, TextStyles as _, tokens};
use crate::ui::timing::CalChoice;
use crate::ui::tracker::{Changed, Tracker};

pub const PANEL_WIDTH: f32 = 380.;
const INSET: f32 = 16.;

pub enum TimesheetEvent {
    /// Escape or the close button: the owner hides the panel.
    Close,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Day,
    Week,
}

/// The days a period covers: `from` and the day after the last.
pub fn period(scope: Scope, anchor: NaiveDate, week_start: Weekday) -> (NaiveDate, NaiveDate) {
    match scope {
        Scope::Day => (anchor, anchor + TimeDelta::days(1)),
        Scope::Week => {
            let back = (anchor.weekday().num_days_from_monday() + 7
                - week_start.num_days_from_monday())
                % 7;
            let from = anchor - TimeDelta::days(i64::from(back));
            (from, from + TimeDelta::days(7))
        }
    }
}

/// What the period is called: "Today", "This week", "Mon 21 – Sun 27 Dec".
pub fn period_label(scope: Scope, from: NaiveDate, to: NaiveDate, today: NaiveDate) -> String {
    let last = to - TimeDelta::days(1);
    match scope {
        Scope::Day => match (from - today).num_days() {
            0 => "Today".into(),
            -1 => "Yesterday".into(),
            1 => "Tomorrow".into(),
            _ => from.format("%a %-d %b").to_string(),
        },
        Scope::Week if (from..to).contains(&today) => "This week".into(),
        Scope::Week if (from..to).contains(&(today - TimeDelta::days(7))) => "Last week".into(),
        Scope::Week => {
            if from.month() == last.month() {
                format!("{} – {}", from.format("%-d"), last.format("%-d %b"))
            } else {
                format!("{} – {}", from.format("%-d %b"), last.format("%-d %b"))
            }
        }
    }
}

/// An event that has no tracked time, ready to become an entry.
#[derive(Clone)]
struct FillRow {
    title: String,
    color: u32,
    times: String,
    new: NewEntry,
    span: Span,
    event: Added,
}

pub(super) struct Timesheet {
    tracker: Entity<Tracker>,
    main: WeakEntity<MainView>,
    tz: Tz,
    scope: Scope,
    anchor: NaiveDate,
    /// The entry being changed in place.
    edit: Option<Edit>,
    /// "Add all" asked and waiting for its answer.
    confirm_all: bool,
    /// The events offered to track, while that section is open.
    fill: Option<Vec<FillRow>>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

struct Edit {
    form: EntryForm,
    error: Option<String>,
    confirm_delete: bool,
    _inputs: Vec<Subscription>,
}

impl EventEmitter<TimesheetEvent> for Timesheet {}

fn eid(name: impl Into<String>) -> ElementId {
    ElementId::from(SharedString::from(name.into()))
}

impl Timesheet {
    pub fn new(
        tracker: &Entity<Tracker>,
        main: WeakEntity<MainView>,
        tz: Tz,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let watch = cx.subscribe(tracker, |this, _, _: &Changed, cx| {
            // What was offered may have been taken.
            if this.fill.is_some() {
                this.fill = this.load_fill(cx);
            }
            cx.notify();
        });
        Self {
            tracker: tracker.clone(),
            main,
            tz,
            scope: Scope::Day,
            anchor: clock::now().with_timezone(&tz).date_naive(),
            edit: None,
            confirm_all: false,
            fill: None,
            focus: cx.focus_handle(),
            _subscriptions: vec![watch],
        }
    }

    /// What the period adds up to, in seconds.
    #[cfg(test)]
    pub fn total_seconds(&self, cx: &App) -> i64 {
        let (from, to) = self.instants_for_tests(cx);
        let entries = self.tracker.read(cx).query(from, to);
        total(&entries, from, to, clock::now())
    }

    #[cfg(test)]
    fn instants_for_tests(&self, cx: &App) -> (DateTime<Utc>, DateTime<Utc>) {
        let (from, to) = self.range(cx);
        (day_start(from, self.tz), day_start(to, self.tz))
    }

    #[cfg(test)]
    pub fn is_editing(&self) -> bool {
        self.edit.is_some()
    }

    #[cfg(test)]
    pub fn edited_title(&self, cx: &App) -> Option<String> {
        let edit = self.edit.as_ref()?;
        Some(edit.form.title.read(cx).value().to_string())
    }

    /// Replaces the title of the entry being changed.
    #[cfg(test)]
    pub fn set_edited_title(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(edit) = &self.edit {
            edit.form
                .title
                .update(cx, |input, cx| input.set_value(text, window, cx));
        }
    }

    /// The panel was opened: today, and nothing half done.
    pub fn opened(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.anchor = clock::now().with_timezone(&self.tz).date_naive();
        self.edit = None;
        self.confirm_all = false;
        self.fill = None;
        // The keyboard stays where it was: the calendar's keys go on working.
        let _ = window;
        cx.notify();
    }

    fn week_start(&self, cx: &App) -> Weekday {
        self.main.upgrade().map_or(Weekday::Mon, |main| {
            main.read(cx).model().read(cx).week_start()
        })
    }

    fn range(&self, cx: &App) -> (NaiveDate, NaiveDate) {
        period(self.scope, self.anchor, self.week_start(cx))
    }

    fn set_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        self.scope = scope;
        self.reset_period(cx);
    }

    fn step(&mut self, count: i64, cx: &mut Context<Self>) {
        let days = match self.scope {
            Scope::Day => count,
            Scope::Week => 7 * count,
        };
        self.anchor += TimeDelta::days(days);
        self.reset_period(cx);
    }

    fn go_today(&mut self, cx: &mut Context<Self>) {
        self.anchor = clock::now().with_timezone(&self.tz).date_naive();
        self.reset_period(cx);
    }

    fn reset_period(&mut self, cx: &mut Context<Self>) {
        self.edit = None;
        self.confirm_all = false;
        if self.fill.is_some() {
            self.fill = self.load_fill(cx);
        }
        cx.notify();
    }

    // ---- Events without tracked time ----

    /// The events of the period that are over and have no tracked time.
    fn load_fill(&self, cx: &App) -> Option<Vec<FillRow>> {
        let main = self.main.upgrade()?;
        let main = main.read(cx);
        let db = main.model().read(cx).db().to_path_buf();
        let use_24h = main.model().read(cx).snapshot.use_24h;
        let (from, to) = self.range(cx);
        let range = local_days(from, to, self.tz);
        let occurrences: Vec<Occurrence> = Store::open_read_only(&db)
            .and_then(|store| store.occurrences(&range, self.tz))
            .map_err(|error| tracing::error!(%error, "cannot read events to fill from"))
            .unwrap_or_default();
        let entries = self.tracker.read(cx).query(range.start, range.end);
        let calendars = main.time_calendars(cx);
        let now = clock::now();
        let mut rows: Vec<FillRow> = without_tracking(&occurrences, &entries, now)
            .into_iter()
            .map(|(o, span)| {
                let color = calendars
                    .iter()
                    .find(|c| c.account_id == o.account_id && c.calendar_id == o.calendar_id)
                    .map_or(DEFAULT_COLOR, |c| c.color);
                let clock =
                    |t: DateTime<Utc>| format_time(t.with_timezone(&self.tz).time(), use_24h);
                FillRow {
                    title: title_of(o),
                    color,
                    times: format!(
                        "{} {}–{}",
                        span.start.with_timezone(&self.tz).format("%a %-d"),
                        clock(span.start),
                        clock(span.end)
                    ),
                    new: entry_for_event(o, Some(color)),
                    span,
                    event: Added {
                        account_id: o.account_id.clone(),
                        calendar_id: o.calendar_id.clone(),
                        event_id: o.event_id.clone(),
                    },
                }
            })
            .collect();
        rows.sort_by_key(|row| row.span.start);
        Some(rows)
    }

    fn toggle_fill(&mut self, cx: &mut Context<Self>) {
        self.fill = match self.fill {
            Some(_) => None,
            None => self.load_fill(cx).or(Some(Vec::new())),
        };
        cx.notify();
    }

    /// Tracks events that were not: each becomes an entry for its own times,
    /// marked as being in the calendar already.
    fn track_events(&mut self, rows: Vec<FillRow>, window: &mut Window, cx: &mut Context<Self>) {
        let mut failed = None;
        for row in rows {
            let added = self.tracker.update(cx, |tracker, cx| {
                let entry = tracker.insert_finished(row.new, row.span.start, row.span.end, cx)?;
                tracker.set_added(entry.id, Some(&row.event), cx)
            });
            if let Err(message) = added {
                failed = Some(message);
                break;
            }
        }
        if let Some(message) = failed {
            self.show_problem(
                format!("Not all of them were tracked: {message}"),
                window,
                cx,
            );
        }
    }

    fn show_problem(&mut self, message: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(edit) = &mut self.edit {
            edit.error = Some(message);
            cx.notify();
        } else if let Some(main) = self.main.upgrade() {
            main.update(cx, |view, cx| view.notice(message, window, cx));
        }
    }

    // ---- Editing one entry in place ----

    fn start_edit(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.tracker.read(cx).get(id) else {
            return;
        };
        let Some(main) = self.main.upgrade() else {
            return;
        };
        let (calendars, use_24h) = {
            let main = main.read(cx);
            (
                main.time_calendars(cx),
                main.model().read(cx).snapshot.use_24h,
            )
        };
        let form = EntryForm::new(entry, &calendars, self.tz, use_24h, window, cx);
        let mut inputs = vec![form.title.clone()];
        inputs.extend(form.inputs());
        let subscriptions = inputs
            .iter()
            .map(|input| {
                cx.subscribe_in(input, window, |this, _, event: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        this.save_edit(window, cx);
                    }
                })
            })
            .collect();
        form.focus_title(window, cx);
        self.edit = Some(Edit {
            form,
            error: None,
            confirm_delete: false,
            _inputs: subscriptions,
        });
        cx.notify();
    }

    fn save_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = &mut self.edit else {
            return;
        };
        let entry = match edit.form.parse(clock::now(), cx) {
            Ok(entry) => entry,
            Err(message) => {
                edit.error = Some(message);
                cx.notify();
                return;
            }
        };
        match self
            .tracker
            .update(cx, |tracker, cx| tracker.update(&entry, cx))
        {
            Ok(_) => self.stop_edit(window, cx),
            Err(message) => {
                if let Some(edit) = &mut self.edit {
                    edit.error = Some(message);
                }
                cx.notify();
            }
        }
    }

    /// Escape closes what is half done, then the panel.
    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.edit.is_some() {
            self.stop_edit(window, cx);
        } else {
            cx.emit(TimesheetEvent::Close);
        }
    }

    fn stop_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.edit = None;
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn delete_edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = &mut self.edit else {
            return;
        };
        if !std::mem::replace(&mut edit.confirm_delete, true) {
            cx.notify();
            return;
        }
        let id = edit.form.entry.id;
        match self
            .tracker
            .update(cx, |tracker, cx| tracker.delete(id, cx))
        {
            Ok(()) => self.stop_edit(window, cx),
            Err(message) => self.show_problem(message, window, cx),
        }
    }

    // ---- Drawing ----

    fn header(&self, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let running = self.tracker.read(cx).running.is_some();
        let main = self.main.clone();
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
                    .text_color(t.text_tertiary)
                    .child("Timesheet"),
            )
            .child(
                icon_button(
                    "timesheet-timer",
                    if running {
                        IconName::CircleStop
                    } else {
                        IconName::Play
                    },
                    if running {
                        "Stop the timer (S)"
                    } else {
                        "Start the timer (S)"
                    },
                )
                .on_click(move |_, window, cx| {
                    let _ = main.update(cx, |view, cx| {
                        if running {
                            view.stop_timer(window, cx)
                        } else {
                            view.open_start_box(window, cx)
                        }
                    });
                }),
            )
            .child(
                icon_button("timesheet-close", IconName::X, "Close (Esc)")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(TimesheetEvent::Close))),
            )
    }

    /// Back, forward, what the period is called, and day or week.
    fn navigation(&self, label: String, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let scope = self.scope;
        h_flex()
            .w_full()
            .flex_none()
            .px(px(10.))
            .gap(px(2.))
            .items_center()
            .child(
                icon_button("timesheet-previous", IconName::ChevronLeft, "Previous")
                    .text_color(t.text_secondary)
                    .on_click(cx.listener(|this, _, _, cx| this.step(-1, cx))),
            )
            .child(
                icon_button("timesheet-next", IconName::ChevronRight, "Next")
                    .text_color(t.text_secondary)
                    .on_click(cx.listener(|this, _, _, cx| this.step(1, cx))),
            )
            .child(
                div()
                    .id("timesheet-today")
                    .px(px(6.))
                    .h(px(CONTROL_HEIGHT))
                    .flex()
                    .items_center()
                    .rounded(px(RADIUS_MD))
                    .cursor_pointer()
                    .hover(|s| s.bg(t.bg_hover))
                    .body_medium()
                    .on_click(cx.listener(|this, _, _, cx| this.go_today(cx)))
                    .child(label)
                    .test_support(),
            )
            .child(div().flex_1())
            .child(
                segmented()
                    .child(
                        segment("timesheet-day", "Day", scope == Scope::Day, cx)
                            .on_click(cx.listener(|this, _, _, cx| this.set_scope(Scope::Day, cx))),
                    )
                    .child(
                        segment("timesheet-week", "Week", scope == Scope::Week, cx).on_click(
                            cx.listener(|this, _, _, cx| this.set_scope(Scope::Week, cx)),
                        ),
                    ),
            )
    }

    /// The total, a thin bar of what it was spent on, and the biggest parts.
    fn summary(
        &self,
        entries: &[Entry],
        calendars: &[CalChoice],
        bounds: (DateTime<Utc>, DateTime<Utc>),
        cx: &App,
    ) -> Div {
        let t = tokens(cx);
        let now = clock::now();
        let seconds = total(entries, bounds.0, bounds.1, now);
        let parts = totals_by_calendar(entries, bounds.0, bounds.1, now);
        let name_color = |key: &takt_time::CalendarKey| -> (String, Hsla) {
            match key {
                Some((account, calendar)) => calendars
                    .iter()
                    .find(|c| &c.account_id == account && &c.calendar_id == calendar)
                    .map_or_else(
                        || ("Other".to_owned(), t.text_tertiary),
                        |c| (c.name.clone(), rgb(t.event(c.color).bar).into()),
                    ),
                None => ("No calendar".to_owned(), t.text_tertiary),
            }
        };
        v_flex()
            .w_full()
            .flex_none()
            .px(px(INSET))
            .pt(px(8.))
            .pb(px(10.))
            .gap(px(8.))
            .child(
                h_flex()
                    .items_baseline()
                    .gap(px(8.))
                    .child(
                        div()
                            .id("timesheet-total")
                            .title_large()
                            .child(format_minutes((seconds + 30) / 60))
                            .test_support(),
                    )
                    .child(
                        div()
                            .caption()
                            .text_color(t.text_tertiary)
                            .child(format!("{} tracked", entries.len())),
                    ),
            )
            .when(!parts.is_empty(), |column| {
                column
                    .child(
                        h_flex()
                            .w_full()
                            .h(px(6.))
                            .rounded_full()
                            .overflow_hidden()
                            .bg(t.bg_hover)
                            .children(parts.iter().map(|(key, part)| {
                                let (_, color) = name_color(key);
                                div()
                                    .h_full()
                                    .w(relative(*part as f32 / seconds.max(1) as f32))
                                    .border_r_1()
                                    .border_color(t.bg_surface)
                                    .bg(color)
                            })),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .gap_x(px(12.))
                            .gap_y(px(2.))
                            .flex_wrap()
                            .children(parts.iter().take(4).map(|(key, part)| {
                                let (name, color) = name_color(key);
                                h_flex()
                                    .gap(px(5.))
                                    .items_center()
                                    .caption()
                                    .text_color(t.text_secondary)
                                    .child(div().size(px(8.)).rounded_full().bg(color))
                                    .child(div().max_w(px(110.)).truncate().child(name))
                                    .child(
                                        div()
                                            .text_color(t.text_tertiary)
                                            .child(format_minutes((part + 30) / 60)),
                                    )
                            })),
                    )
            })
    }

    fn day_heading(&self, date: NaiveDate, seconds: i64, today: NaiveDate, cx: &App) -> Div {
        let t = tokens(cx);
        let name = match (date - today).num_days() {
            0 => "Today".to_owned(),
            -1 => "Yesterday".to_owned(),
            _ => date.format("%A %-d %b").to_string(),
        };
        h_flex()
            .w_full()
            .h(px(32.))
            .px(px(INSET))
            .items_end()
            .pb(px(4.))
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .caption_medium()
                    .text_color(t.text_secondary)
                    .child(name),
            )
            .child(
                div()
                    .caption()
                    .text_color(t.text_tertiary)
                    .child(format_minutes((seconds + 30) / 60)),
            )
    }

    fn entry_row(
        &self,
        entry: &Entry,
        calendars: &[CalChoice],
        use_24h: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(edit) = self.edit.as_ref().filter(|e| e.form.entry.id == entry.id) {
            return self.edit_form(edit, window, cx);
        }
        let t = tokens(cx);
        let now = clock::now();
        let id = entry.id;
        let color = self
            .main
            .upgrade()
            .map_or(DEFAULT_COLOR, |main| main.read(cx).entry_color(entry, cx));
        let clock = |time: DateTime<Utc>| format_time(time.with_timezone(&self.tz).time(), use_24h);
        let calendar = entry.calendar().and_then(|(account, calendar)| {
            calendars
                .iter()
                .find(|c| c.account_id == account && c.calendar_id == calendar)
                .map(|c| c.name.clone())
        });
        let times = match entry.end {
            Some(end) => format!("{}–{}", clock(entry.start), clock(end)),
            None => format!("Since {}", clock(entry.start)),
        };
        let caption = [Some(times), calendar]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
        let length = if entry.is_running() {
            format_clock(entry.length(now).num_seconds())
        } else {
            format_minutes((entry.length(now).num_seconds() + 30) / 60)
        };
        let adding = self
            .main
            .upgrade()
            .is_some_and(|main| main.read(cx).is_adding(id));
        let from_event = matches!(entry.from, Origin::Event { .. });
        let main = self.main.clone();
        let action = if entry.is_running() {
            let stop = main.clone();
            Some(
                small_icon_button(
                    eid(format!("timesheet-stop-{id}")),
                    IconName::CircleStop,
                    "Stop the timer (S)",
                )
                .on_click(move |_, window, cx| {
                    let _ = stop.update(cx, |view, cx| view.stop_timer(window, cx));
                })
                .into_any_element(),
            )
        } else if entry.added.is_some() {
            Some(
                div()
                    .id(eid(format!("timesheet-added-{id}")))
                    .size(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .tooltip(|window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new("In your calendar")
                            .build(window, cx)
                    })
                    .child(icon(IconName::CalendarCheck, t.text_tertiary))
                    .test_support()
                    .into_any_element(),
            )
        } else if adding {
            Some(
                div()
                    .id(eid(format!("timesheet-adding-{id}")))
                    .caption()
                    .text_color(t.text_tertiary)
                    .child("Adding…")
                    .test_support()
                    .into_any_element(),
            )
        } else if from_event {
            let end = entry.end.map(clock).unwrap_or_default();
            Some(
                small_icon_button(
                    eid(format!("timesheet-set-end-{id}")),
                    IconName::Clock,
                    format!("Set the event's end to when you stopped ({end})"),
                )
                .on_click(move |_, window, cx| {
                    let _ = main.update(cx, |view, cx| view.set_event_end(id, window, cx));
                })
                .into_any_element(),
            )
        } else {
            Some(
                small_icon_button(
                    eid(format!("timesheet-add-{id}")),
                    IconName::CalendarPlus,
                    "Add to calendar",
                )
                .on_click(move |_, window, cx| {
                    let _ = main.update(cx, |view, cx| view.add_entry_to_calendar(id, window, cx));
                })
                .into_any_element(),
            )
        };
        h_flex()
            .id(eid(format!("timesheet-row-{id}")))
            .mx(px(8.))
            .px(px(8.))
            .py(px(5.))
            .gap(px(10.))
            .items_center()
            .rounded(px(RADIUS_MD))
            .cursor_pointer()
            .hover(|s| s.bg(t.bg_hover))
            .on_click(cx.listener(move |this, _, window, cx| this.start_edit(id, window, cx)))
            .child(
                div()
                    .flex_none()
                    .size(px(8.))
                    .rounded_full()
                    .bg(rgb(t.event(color).bar)),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().body().child(if entry.title.is_empty() {
                        "(No title)".to_owned()
                    } else {
                        entry.title.clone()
                    }))
                    .child(
                        div()
                            .truncate()
                            .caption()
                            .text_color(t.text_tertiary)
                            .child(caption),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .body_medium()
                    .text_color(if entry.is_running() {
                        t.text
                    } else {
                        t.text_secondary
                    })
                    .child(length),
            )
            .children(action)
            .test_support()
            .into_any_element()
    }

    fn edit_form(&self, edit: &Edit, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let running = edit.form.entry.is_running();
        v_flex()
            .id("timesheet-edit")
            .mx(px(8.))
            .my(px(4.))
            .p(px(10.))
            .gap(px(6.))
            .rounded(px(RADIUS_MD))
            .border_1()
            .border_color(t.border)
            .child(edit.form.view(window, cx))
            .when_some(edit.error.clone(), |card, message| {
                card.child(
                    div()
                        .id("timesheet-edit-error")
                        .px(px(8.))
                        .caption()
                        .text_color(t.danger_text)
                        .child(message)
                        .test_support(),
                )
            })
            .child(
                h_flex()
                    .gap(px(6.))
                    .child(
                        ghost_button(
                            "timesheet-edit-delete",
                            if edit.confirm_delete {
                                "Delete?"
                            } else if running {
                                "Discard"
                            } else {
                                "Delete"
                            },
                        )
                        .text_color(t.danger_text)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.delete_edited(window, cx)),
                        ),
                    )
                    .child(div().flex_1())
                    .child(
                        ghost_button("timesheet-edit-cancel", "Cancel").on_click(
                            cx.listener(|this, _, window, cx| this.stop_edit(window, cx)),
                        ),
                    )
                    .child(
                        primary_button("timesheet-edit-save", "Save").on_click(
                            cx.listener(|this, _, window, cx| this.save_edit(window, cx)),
                        ),
                    ),
            )
            .test_support()
            .into_any_element()
    }

    /// Events of the period that have no tracked time, one click from being.
    fn fill_section(&self, rows: &[FillRow], cx: &mut Context<Self>) -> Stateful<Div> {
        let t = tokens(cx);
        let all: Vec<FillRow> = rows.to_vec();
        v_flex()
            .id("timesheet-fill")
            .w_full()
            .pb(px(6.))
            .mb(px(4.))
            .border_b_1()
            .border_color(t.border_subtle)
            .child(
                h_flex()
                    .w_full()
                    .h(px(32.))
                    .px(px(INSET))
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .caption_medium()
                            .text_color(t.text_secondary)
                            .child("Events without tracked time"),
                    )
                    .when(rows.len() > 1, |row| {
                        row.child(
                            ghost_button("timesheet-fill-all", format!("Track all {}", rows.len()))
                                .h(px(24.))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.track_events(all.clone(), window, cx)
                                })),
                        )
                    }),
            )
            .when(rows.is_empty(), |column| {
                column.child(
                    div()
                        .px(px(INSET))
                        .pb(px(4.))
                        .caption()
                        .text_color(t.text_tertiary)
                        .child("Every event that is over has time tracked."),
                )
            })
            .children(rows.iter().enumerate().map(|(ix, row)| {
                let one = vec![row.clone()];
                h_flex()
                    .id(eid(format!("timesheet-fill-{ix}")))
                    .mx(px(8.))
                    .px(px(8.))
                    .py(px(4.))
                    .gap(px(10.))
                    .items_center()
                    .rounded(px(RADIUS_MD))
                    .hover(|s| s.bg(t.bg_hover))
                    .child(
                        div()
                            .flex_none()
                            .size(px(8.))
                            .rounded_full()
                            .bg(rgb(t.event(row.color).bar)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().body().child(row.title.clone()))
                            .child(
                                div()
                                    .truncate()
                                    .caption()
                                    .text_color(t.text_tertiary)
                                    .child(row.times.clone()),
                            ),
                    )
                    .child(
                        ghost_button(eid(format!("timesheet-track-{ix}")), "Track")
                            .h(px(24.))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.track_events(one.clone(), window, cx)
                            })),
                    )
                    .test_support()
            }))
    }

    /// Add all, and fill from the calendar; or the question Add all asks.
    fn footer(&self, entries: &[Entry], cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        // Entries from an event change the event; they have their own button.
        let ready: Vec<i64> = entries
            .iter()
            .filter(|e| {
                !e.is_running() && e.added.is_none() && !matches!(e.from, Origin::Event { .. })
            })
            .map(|e| e.id)
            .collect();
        let count = ready.len();
        let frame = h_flex()
            .w_full()
            .flex_none()
            .min_h(px(52.))
            .px(px(12.))
            .gap(px(6.))
            .items_center()
            .border_t_1()
            .border_color(t.border_subtle);
        if self.confirm_all {
            let main = self.main.clone();
            return frame
                .child(
                    div()
                        .id("timesheet-confirm")
                        .flex_1()
                        .body()
                        .child(add_question(count))
                        .test_support(),
                )
                .child(
                    ghost_button("timesheet-confirm-cancel", "Cancel").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.confirm_all = false;
                            cx.notify();
                        },
                    )),
                )
                .child(
                    primary_button("timesheet-confirm-add", "Add").on_click(cx.listener(
                        move |this, _, window, cx| {
                            this.confirm_all = false;
                            let ids = ready.clone();
                            let _ = main.update(cx, |view, cx| {
                                view.add_entries_to_calendar(&ids, window, cx)
                            });
                            cx.notify();
                        },
                    )),
                );
        }
        let filling = self.fill.is_some();
        frame
            .child(
                ghost_button(
                    "timesheet-fill-toggle",
                    if filling {
                        "Hide events"
                    } else {
                        "Fill from calendar"
                    },
                )
                .tooltip("Events that are over and have no tracked time")
                .on_click(cx.listener(|this, _, _, cx| this.toggle_fill(cx))),
            )
            .child(div().flex_1())
            .child(
                button_add_all(count).on_click(cx.listener(|this, _, _, cx| {
                    this.confirm_all = true;
                    cx.notify();
                })),
            )
    }
}

/// What "Add all" asks before it adds.
fn add_question(count: usize) -> String {
    format!(
        "Add {count} {} to your calendars?",
        if count == 1 { "entry" } else { "entries" }
    )
}

fn button_add_all(count: usize) -> gpui_kit::component::button::Button {
    use gpui_kit::component::Disableable as _;
    primary_button(
        "timesheet-add-all",
        if count == 0 {
            "Add all".to_owned()
        } else {
            format!("Add all {count}")
        },
    )
    .disabled(count == 0)
}

impl Render for Timesheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = tokens(cx);
        let Some(main) = self.main.upgrade() else {
            return Empty.into_any_element();
        };
        let (calendars, today, use_24h) = {
            let main = main.read(cx);
            let model = main.model().read(cx);
            (
                main.time_calendars(cx),
                model.today(),
                model.snapshot.use_24h,
            )
        };
        let (from, to) = self.range(cx);
        let bounds = (day_start(from, self.tz), day_start(to, self.tz));
        let entries = self.tracker.read(cx).query(bounds.0, bounds.1);
        let now = clock::now();

        // Newest first, by the day each began on.
        let mut by_day: BTreeMap<NaiveDate, Vec<&Entry>> = BTreeMap::new();
        for entry in &entries {
            let day = entry.start.with_timezone(&self.tz).date_naive();
            by_day.entry(day.max(from)).or_default().push(entry);
        }
        let day_totals: BTreeMap<NaiveDate, i64> = totals_by_day(&entries, from, to, self.tz, now)
            .into_iter()
            .collect();

        let mut sections: Vec<AnyElement> = Vec::new();
        for (day, list) in by_day.iter().rev() {
            sections.push(
                self.day_heading(*day, day_totals.get(day).copied().unwrap_or(0), today, cx)
                    .into_any_element(),
            );
            for entry in list.iter().rev() {
                sections.push(self.entry_row(entry, &calendars, use_24h, window, cx));
            }
        }
        let body = v_flex()
            .id("timesheet-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .pb(px(12.))
            .overflow_y_scroll()
            .when_some(self.fill.as_ref(), |column, rows| {
                column.child(self.fill_section(rows, cx))
            })
            .children(sections)
            .when(entries.is_empty() && self.fill.is_none(), |column| {
                column.child(
                    div()
                        .id("timesheet-empty")
                        .px(px(INSET))
                        .py(px(12.))
                        .body()
                        .text_color(t.text_tertiary)
                        .child("Nothing tracked. Press S to start the timer.")
                        .test_support(),
                )
            });
        let label = period_label(self.scope, from, to, today);
        v_flex()
            .id("timesheet")
            .track_focus(&self.focus)
            .key_context(if self.edit.is_some() {
                TIMESHEET_EDIT_CONTEXT
            } else {
                TIMESHEET_CONTEXT
            })
            .on_action(cx.listener(|this, _: &Escape, window, cx| this.escape(window, cx)))
            .on_action(
                cx.listener(|this, _: &crate::keys::CloseSettings, window, cx| {
                    this.escape(window, cx)
                }),
            )
            .w(px(PANEL_WIDTH))
            .h_full()
            .flex_none()
            .bg(t.bg_surface)
            .child(self.header(cx))
            .child(self.navigation(label, cx))
            .child(self.summary(&entries, &calendars, bounds, cx))
            .child(div().w_full().h(px(1.)).bg(t.border_subtle))
            .child(body)
            .child(self.footer(&entries, cx))
            .test_support()
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that brings in GPUI's `test` macro, which shadows `#[test]`.
    use chrono::{NaiveDate, Weekday};

    use super::{Scope, add_question, period, period_label};

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, d).unwrap()
    }

    #[test]
    fn a_week_starts_on_the_day_the_calendar_does() {
        // Wednesday the 23rd.
        assert_eq!(
            period(Scope::Week, day(23), Weekday::Mon),
            (day(21), day(28))
        );
        assert_eq!(
            period(Scope::Week, day(21), Weekday::Mon),
            (day(21), day(28))
        );
        assert_eq!(
            period(Scope::Week, day(27), Weekday::Mon),
            (day(21), day(28))
        );
        assert_eq!(
            period(Scope::Week, day(23), Weekday::Sun),
            (day(20), day(27))
        );
        assert_eq!(
            period(Scope::Week, day(20), Weekday::Sun),
            (day(20), day(27))
        );
        assert_eq!(
            period(Scope::Day, day(23), Weekday::Sun),
            (day(23), day(24))
        );
    }

    #[test]
    fn add_all_asks_with_the_number() {
        assert_eq!(add_question(1), "Add 1 entry to your calendars?");
        assert_eq!(add_question(3), "Add 3 entries to your calendars?");
    }

    #[test]
    fn periods_are_named_for_how_far_they_are() {
        let today = day(23);
        let name = |scope, anchor, start| {
            let (from, to) = period(scope, anchor, start);
            period_label(scope, from, to, today)
        };
        assert_eq!(name(Scope::Day, day(23), Weekday::Mon), "Today");
        assert_eq!(name(Scope::Day, day(22), Weekday::Mon), "Yesterday");
        assert_eq!(name(Scope::Day, day(10), Weekday::Mon), "Thu 10 Dec");
        assert_eq!(name(Scope::Week, day(23), Weekday::Mon), "This week");
        assert_eq!(name(Scope::Week, day(16), Weekday::Mon), "Last week");
        assert_eq!(name(Scope::Week, day(2), Weekday::Mon), "30 Nov – 6 Dec");
        assert_eq!(name(Scope::Week, day(9), Weekday::Mon), "7 – 13 Dec");
    }
}
