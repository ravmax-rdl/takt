//! The insights side panel: where the shown week (or day, or month) went, and
//! a year of busy days. It follows the calendar and works everything out from
//! the local cache.
//!
//! Reads run on the background executor. The period on screen is read with
//! the four before it, so the usual can be told, whenever the calendar moves
//! out of what was read. A year is read once for each year shown and each
//! version of the cache, and kept; the panel opens with the period's numbers
//! and the year follows. Hiding a calendar here only takes its part out of
//! the numbers: it works them out again from what was read.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use chrono::{Datelike as _, NaiveDate, TimeDelta, Weekday};
use chrono_tz::Tz;
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::agenda::format_time;
use crate::insights::{
    self, DayLoad, Kind, Options, Period, Report, WorkWeek, YearGrid, YearLoad, duration, level,
    signed,
};
use crate::insights_read::{CalendarInfo, Read, read};
use crate::model::CalendarModel;
use crate::ui::controls::{PANEL_HEADER_HEIGHT, icon_button, small_icon_button};
use crate::ui::insights_charts::{self as charts, Area, BarDay, Bars, Year};
use crate::ui::main_view::MainView;
use crate::ui::theme::{RADIUS_MD, TextStyles as _, Tokens, tokens};
use crate::view::ViewKind;

pub const PANEL_WIDTH: f32 = 384.;

/// Room at the panel's left and right.
const INSET: f32 = 16.;

/// What the sections' contents have to fit in.
const CONTENT_WIDTH: f32 = PANEL_WIDTH - 2. * INSET;

/// A stretch of days that was read, and which version of the cache it is from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ReadKey {
    from: NaiveDate,
    to: NaiveDate,
    epoch: u64,
}

impl ReadKey {
    fn covers(&self, other: &ReadKey) -> bool {
        self.epoch == other.epoch && self.from <= other.from && self.to >= other.to
    }
}

struct WeekRead {
    key: ReadKey,
    /// Told apart from the one before it.
    serial: u64,
    read: Arc<Read>,
}

/// The numbers on screen, and what they were worked out from.
struct Shown {
    inputs: (Period, u64, u64),
    report: Report,
    /// The days of the bars: those of the period, or of its week for a day.
    chart: Vec<DayLoad>,
    calendars: Vec<CalendarInfo>,
    /// Which calendars are taken out, by index.
    hidden: Vec<bool>,
    /// Each calendar's minutes with none taken out: what the list is in the
    /// order of, so a row stays where it is when it is hidden.
    ranking: Vec<f64>,
}

impl Shown {
    /// Events are there, but every calendar they are in is taken out.
    fn all_hidden(&self) -> bool {
        self.report.now.is_empty() && self.ranking.iter().any(|minutes| *minutes > 0.)
    }
}

struct YearEntry {
    epoch: u64,
    read: Option<Arc<Read>>,
    load: Option<Arc<YearLoad>>,
    /// The hidden calendars `load` was worked out with.
    mask: Vec<bool>,
    task: Option<Task<()>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Hover {
    #[default]
    None,
    Bar(usize),
    Day(NaiveDate),
}

pub struct InsightsPanel {
    main: WeakEntity<MainView>,
    model: Entity<CalendarModel>,
    work: WorkWeek,
    open: bool,
    week_read: Option<WeekRead>,
    week_load: Option<(ReadKey, Task<()>)>,
    serial: u64,
    shown: Option<Shown>,
    failed: bool,
    years: BTreeMap<i32, YearEntry>,
    /// A year picked with the arrows, and the day the calendar was on then:
    /// moving the calendar elsewhere goes back to its own year.
    year_choice: Option<(i32, NaiveDate)>,
    /// Calendars taken out of the numbers, by account and calendar ID.
    hidden: HashSet<(String, String)>,
    /// Changes with `hidden`.
    hidden_version: u64,
    hover: Hover,
    bars_area: Area,
    year_area: Area,
    _watch: Subscription,
}

impl InsightsPanel {
    pub fn new(
        main: WeakEntity<MainView>,
        model: &Entity<CalendarModel>,
        work: WorkWeek,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            main,
            model: model.clone(),
            work,
            open: false,
            week_read: None,
            week_load: None,
            serial: 0,
            shown: None,
            failed: false,
            years: BTreeMap::new(),
            year_choice: None,
            hidden: HashSet::new(),
            hidden_version: 0,
            hover: Hover::None,
            bars_area: Area::default(),
            year_area: Area::default(),
            _watch: cx.observe(model, |panel, _, cx| panel.follow(cx)),
        }
    }

    /// Shown or hidden. Nothing is read while it is hidden.
    pub fn set_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.open != open {
            self.open = open;
            self.hover = Hover::None;
            if open {
                self.follow(cx);
            }
            cx.notify();
        }
    }

    // ---- what the calendar shows

    fn period(&self, cx: &App) -> Period {
        let model = self.model.read(cx);
        let kind = match model.view() {
            ViewKind::Day => Kind::Day,
            ViewKind::Month => Kind::Month,
            ViewKind::Week | ViewKind::Agenda => Kind::Week,
        };
        Period::of(kind, model.anchor(), model.week_start())
    }

    /// The days of the bars: the period's, and for a day, its week's.
    fn chart_period(&self, period: Period, cx: &App) -> Period {
        match period.kind {
            Kind::Day => Period::of(Kind::Week, period.from, self.model.read(cx).week_start()),
            _ => period,
        }
    }

    fn read_key(&self, period: Period, cx: &App) -> ReadKey {
        let chart = self.chart_period(period, cx);
        ReadKey {
            from: period.lookback_from().min(chart.from),
            to: period.to.max(chart.to),
            epoch: self.model.read(cx).data_epoch(),
        }
    }

    pub fn year(&self, cx: &App) -> i32 {
        let model = self.model.read(cx);
        match self.year_choice {
            Some((year, _)) => year,
            None => model.anchor().year(),
        }
    }

    /// The calendar moved, or what it shows changed: bring the numbers along.
    fn follow(&mut self, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }
        let anchor = self.model.read(cx).anchor();
        if self.year_choice.is_some_and(|(_, at)| at != anchor) {
            self.year_choice = None;
        }
        let period = self.period(cx);
        let key = self.read_key(period, cx);
        let covered = self.week_read.as_ref().is_some_and(|r| r.key.covers(&key));
        let loading = self.week_load.as_ref().is_some_and(|(k, _)| k.covers(&key));
        if !covered && !loading {
            self.start_week_read(key, cx);
        }
        self.derive(cx);
        self.ensure_year(self.year(cx), cx);
        cx.notify();
    }

    fn start_week_read(&mut self, key: ReadKey, cx: &mut Context<Self>) {
        let (db, tz) = {
            let model = self.model.read(cx);
            (model.db().to_path_buf(), model.tz)
        };
        let job = cx.background_spawn(async move { read(&db, tz, key.from, key.to, true) });
        let task = cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |panel, cx| panel.week_arrived(key, result, cx));
        });
        self.week_load = Some((key, task));
    }

    fn week_arrived(
        &mut self,
        key: ReadKey,
        result: Result<Read, takt_store::StoreError>,
        cx: &mut Context<Self>,
    ) {
        self.week_load = None;
        match result {
            Ok(read) => {
                self.failed = false;
                self.serial += 1;
                self.week_read = Some(WeekRead {
                    key,
                    serial: self.serial,
                    read: Arc::new(read),
                });
            }
            Err(error) => {
                tracing::error!(%error, "cannot read the cache for the insights");
                self.failed = true;
            }
        }
        // The calendar may have moved on while it was read.
        self.follow(cx);
    }

    fn options(&self, calendars: &[CalendarInfo], cx: &App) -> Options {
        Options {
            tz: self.model.read(cx).tz,
            work: self.work,
            hidden: self.mask(calendars),
        }
    }

    fn mask(&self, calendars: &[CalendarInfo]) -> Vec<bool> {
        calendars
            .iter()
            .map(|calendar| self.hidden.contains(&calendar.key()))
            .collect()
    }

    /// Works out the numbers of the period on screen from what was read, unless
    /// they are those already shown.
    fn derive(&mut self, cx: &App) {
        let Some(week) = &self.week_read else {
            return;
        };
        let period = self.period(cx);
        if !week.key.covers(&self.read_key(period, cx)) {
            return;
        }
        let inputs = (period, week.serial, self.hidden_version);
        if self
            .shown
            .as_ref()
            .is_some_and(|shown| shown.inputs == inputs)
        {
            return;
        }
        let options = self.options(&week.read.calendars, cx);
        let report = insights::report(&week.read.events, period, &options);
        let chart_period = self.chart_period(period, cx);
        let chart = if chart_period == period {
            report.now.days.clone()
        } else {
            insights::summarize(&week.read.events, chart_period, &options).days
        };
        let ranking = if options.hidden.iter().any(|hidden| *hidden) {
            let none = Options {
                hidden: vec![false; options.hidden.len()],
                ..options.clone()
            };
            insights::summarize(&week.read.events, period, &none).by_calendar
        } else {
            report.now.by_calendar.clone()
        };
        self.shown = Some(Shown {
            inputs,
            report,
            chart,
            calendars: week.read.calendars.clone(),
            hidden: options.hidden,
            ranking,
        });
    }

    // ---- the year

    /// Reads `year` unless it is read or on its way, and keeps the years near.
    fn ensure_year(&mut self, year: i32, cx: &mut Context<Self>) {
        let epoch = self.model.read(cx).data_epoch();
        self.years.retain(|y, _| (y - year).abs() <= 1);
        if self
            .years
            .get(&year)
            .is_none_or(|entry| entry.epoch != epoch)
        {
            let (db, tz) = {
                let model = self.model.read(cx);
                (model.db().to_path_buf(), model.tz)
            };
            let hidden = self.hidden.clone();
            let work = self.work;
            let (Some(from), Some(to)) = (
                NaiveDate::from_ymd_opt(year, 1, 1),
                NaiveDate::from_ymd_opt(year + 1, 1, 1),
            ) else {
                return;
            };
            let job = cx.background_spawn(async move {
                let read = read(&db, tz, from, to, false)?;
                let mask: Vec<bool> = read
                    .calendars
                    .iter()
                    .map(|calendar| hidden.contains(&calendar.key()))
                    .collect();
                let options = Options {
                    tz,
                    work,
                    hidden: mask.clone(),
                };
                let load = insights::year_load(&read.events, year, &options);
                Ok::<_, takt_store::StoreError>((Arc::new(read), mask, load))
            });
            let task = cx.spawn(async move |this, cx| {
                let result = job.await;
                let _ = this.update(cx, |panel, cx| panel.year_arrived(year, epoch, result, cx));
            });
            self.years.insert(
                year,
                YearEntry {
                    epoch,
                    read: None,
                    load: None,
                    mask: Vec::new(),
                    task: Some(task),
                },
            );
        }
        self.refresh_year_load(year, cx);
    }

    fn year_arrived(
        &mut self,
        year: i32,
        epoch: u64,
        result: Result<(Arc<Read>, Vec<bool>, YearLoad), takt_store::StoreError>,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.years.get_mut(&year).filter(|e| e.epoch == epoch) else {
            return;
        };
        entry.task = None;
        match result {
            Ok((read, mask, load)) => {
                entry.read = Some(read);
                entry.mask = mask;
                entry.load = Some(Arc::new(load));
            }
            Err(error) => tracing::error!(%error, year, "cannot read a year for the insights"),
        }
        self.refresh_year_load(year, cx);
        cx.notify();
    }

    /// Works a year out again when calendars were hidden or shown since.
    fn refresh_year_load(&mut self, year: i32, cx: &mut Context<Self>) {
        let Some(entry) = self.years.get(&year) else {
            return;
        };
        let (Some(read), true) = (entry.read.clone(), entry.task.is_none()) else {
            return;
        };
        let mask = self.mask(&read.calendars);
        if entry.mask == mask {
            return;
        }
        let (tz, work, epoch) = {
            let model = self.model.read(cx);
            (model.tz, self.work, model.data_epoch())
        };
        let job = cx.background_spawn(async move {
            let options = Options {
                tz,
                work,
                hidden: mask.clone(),
            };
            let load = insights::year_load(&read.events, year, &options);
            Ok::<_, takt_store::StoreError>((read, mask, load))
        });
        let task = cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |panel, cx| panel.year_arrived(year, epoch, result, cx));
        });
        if let Some(entry) = self.years.get_mut(&year) {
            entry.task = Some(task);
        }
    }

    /// The arrows: a year before or after the one shown.
    pub fn step_year(&mut self, count: i32, cx: &mut Context<Self>) {
        let year = self.year(cx) + count;
        let anchor = self.model.read(cx).anchor();
        self.year_choice = Some((year, anchor));
        self.hover = Hover::None;
        self.ensure_year(year, cx);
        cx.notify();
    }

    // ---- what the pointer does

    fn toggle_calendar(&mut self, key: (String, String), cx: &mut Context<Self>) {
        if !self.hidden.remove(&key) {
            self.hidden.insert(key);
        }
        self.hidden_version += 1;
        self.derive(cx);
        let year = self.year(cx);
        self.ensure_year(year, cx);
        cx.notify();
    }

    fn go_to(&self, date: NaiveDate, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self
            .main
            .update(cx, |main, cx| main.go_to(date, window, cx));
    }

    fn set_hover(&mut self, hover: Hover, cx: &mut Context<Self>) {
        if self.hover != hover {
            self.hover = hover;
            cx.notify();
        }
    }

    fn bar_under(&self, position: Point<Pixels>) -> Option<usize> {
        let area = self.bars_area.get()?;
        let slots = self.shown.as_ref()?.chart.len();
        if !area.contains(&position) {
            return None;
        }
        charts::slot_at(area, position.x, slots)
    }

    fn day_under(&self, position: Point<Pixels>, cx: &App) -> Option<NaiveDate> {
        let area = self.year_area.get()?;
        let grid = YearGrid::new(self.year(cx), self.model.read(cx).week_start());
        let (column, row) = charts::cell_at(area, position, grid.columns)?;
        grid.at(column, row).map(|cell| cell.date)
    }

    fn bars_moved(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let hover = self.bar_under(position).map_or(Hover::None, Hover::Bar);
        self.set_hover(hover, cx);
    }

    fn bars_pressed(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let date = self
            .bar_under(position)
            .and_then(|ix| self.shown.as_ref()?.chart.get(ix).map(|day| day.date));
        if let Some(date) = date {
            self.go_to(date, window, cx);
        }
    }

    fn year_moved(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let hover = self.day_under(position, cx).map_or(Hover::None, Hover::Day);
        self.set_hover(hover, cx);
    }

    fn year_pressed(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(date) = self.day_under(position, cx) {
            self.go_to(date, window, cx);
        }
    }

    /// A title in "Most time on" opens the palette with it typed in, when it
    /// is made of words the search can use.
    fn search_for(&self, title: &str, window: &mut Window, cx: &mut Context<Self>) {
        if title.chars().filter(|c| c.is_alphanumeric()).count() < 2 {
            return;
        }
        let title = title.to_owned();
        let _ = self
            .main
            .update(cx, |main, cx| main.open_palette_with(&title, window, cx));
    }
}

// ---- drawing

/// Digits of equal width, so a column of times lines up.
fn figures<T: Styled>(element: T) -> T {
    element.font_features(FontFeatures(Arc::new(vec![("tnum".to_owned(), 1)])))
}

fn day_name(date: NaiveDate) -> String {
    date.format("%a %-d %b").to_string()
}

fn period_label(period: Period) -> String {
    let last = period.to - TimeDelta::days(1);
    match period.kind {
        Kind::Day => period.from.format("%A %-d %B").to_string(),
        Kind::Week if period.from.month() == last.month() => {
            format!(
                "{} \u{2013} {}",
                period.from.format("%-d"),
                last.format("%-d %B")
            )
        }
        Kind::Week => format!(
            "{} \u{2013} {}",
            period.from.format("%-d %b"),
            last.format("%-d %b")
        ),
        Kind::Month => period.from.format("%B %Y").to_string(),
    }
}

/// "+3h 10m" against the usual, when there is one.
fn against(now: f64, usual: Option<f64>) -> Option<String> {
    usual.map(|usual| signed(now - usual))
}

/// A section's quiet name.
fn heading(label: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .h(px(20.))
        .flex()
        .items_center()
        .caption_medium()
        .text_color(tokens(cx).text_tertiary)
        .child(label.into())
}

fn section() -> Div {
    v_flex().w_full().flex_none().pt(px(20.))
}

#[cfg(test)]
#[path = "insights_tests.rs"]
mod tests;

impl InsightsPanel {
    fn header(&self, cx: &App) -> Div {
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
                    .text_color(tokens(cx).text_tertiary)
                    .child("Insights"),
            )
            .child(
                icon_button("insights-close", IconName::X, "Close (Shift+I)").on_click(
                    // Not a listener: the main view updates this panel to
                    // close it, which panics while a listener holds it.
                    move |_, window, cx| {
                        let _ = main.update(cx, |main, cx| main.toggle_insights(window, cx));
                    },
                ),
            )
    }

    /// The period's total, large, with how it compares.
    fn total(&self, shown: &Shown, cx: &App) -> Div {
        let t = tokens(cx);
        let (now, usual) = (&shown.report.now, shown.report.usual);
        let kind = now.period.kind;
        let mut column = v_flex().w_full().flex_none().pt(px(4.)).child(
            div()
                .caption()
                .text_color(t.text_tertiary)
                .child(period_label(now.period)),
        );
        if shown.all_hidden() {
            return column.child(
                div()
                    .pt(px(4.))
                    .body()
                    .text_color(t.text_secondary)
                    .child("Every calendar with events is hidden here."),
            );
        }
        if now.is_empty() {
            let free = (now.work > 0.)
                .then(|| format!(" All {} of working time is free.", duration(now.work)));
            return column.child(div().pt(px(4.)).body().text_color(t.text_secondary).child(
                format!(
                    "Nothing planned this {}.{}",
                    kind.noun(),
                    free.unwrap_or_default()
                ),
            ));
        }
        column = column.child(
            h_flex()
                .gap(px(10.))
                .items_baseline()
                .child(figures(div().title_large().child(duration(now.total))))
                .children(against(now.total, usual.map(|u| u.total)).map(|delta| {
                    figures(
                        div()
                            .caption()
                            .text_color(t.text_tertiary)
                            .child(format!("{delta} vs usual {}", kind.noun())),
                    )
                })),
        );
        if now.all_day_days > 0 {
            let days = now.all_day_days;
            column = column.child(div().caption().text_color(t.text_tertiary).child(format!(
                "{days} {} with all-day events",
                if days == 1 { "day" } else { "days" }
            )));
        }
        column
    }

    /// One thin stacked bar for each day, and under them the day's name.
    fn days(&self, shown: &Shown, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let today = self.model.read(cx).today();
        let period = shown.report.now.period;
        let busiest = shown
            .chart
            .iter()
            .max_by(|a, b| a.total.total_cmp(&b.total))
            .filter(|day| day.total > 0.);
        let scale = busiest.map_or(0., |day| day.total).max(4. * 60.);
        let colors: Vec<Hsla> = shown
            .calendars
            .iter()
            .map(|calendar| rgb(t.event(calendar.color).bar).into())
            .collect();
        let selected = (period.kind == Kind::Day)
            .then(|| shown.chart.iter().position(|day| day.date == period.from))
            .flatten();
        let hovered = match self.hover {
            Hover::Bar(ix) => Some(ix),
            _ => None,
        };
        let bars = Bars {
            days: shown
                .chart
                .iter()
                .map(|day| BarDay {
                    by_calendar: day.by_calendar.clone(),
                    total: day.total,
                })
                .collect(),
            scale,
            colors,
            selected,
            hovered,
            stub: t.border,
            hover_fill: t.bg_hover,
            selected_fill: t.bg_selected,
        };
        let count = shown.chart.len();
        let monthly = count > 8;
        let labels = h_flex()
            .w_full()
            .h(px(18.))
            .items_center()
            .children(shown.chart.iter().map(|day| {
                let is_today = day.date == today;
                let text = if monthly {
                    (day.date.day() == 1 || day.date.weekday() == Weekday::Mon)
                        .then(|| day.date.format("%-d").to_string())
                } else {
                    Some(day.date.format("%a").to_string())
                };
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .justify_center()
                    .whitespace_nowrap()
                    .micro()
                    .text_color(if is_today {
                        t.accent_text
                    } else {
                        t.text_tertiary
                    })
                    .when(is_today, |label| label.font_weight(FontWeight::SEMIBOLD))
                    .children(text)
            }));
        let caption = match self.hover {
            Hover::Bar(ix) => shown
                .chart
                .get(ix)
                .map(|day| format!("{}, {}", day_name(day.date), duration(day.total))),
            _ => None,
        }
        .or_else(|| {
            busiest.map(|day| format!("Busiest {}, {}", day_name(day.date), duration(day.total)))
        });
        section()
            .child(
                div()
                    .id("insights-bars")
                    .w_full()
                    .cursor_pointer()
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                        this.bars_moved(event.position, cx)
                    }))
                    .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                        if !hovered {
                            this.set_hover(Hover::None, cx);
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            this.bars_pressed(event.position, window, cx)
                        }),
                    )
                    .child(charts::bars(bars, &self.bars_area))
                    .test_support(),
            )
            .child(labels)
            .child(
                figures(div())
                    .h(px(16.))
                    .mt(px(6.))
                    .caption()
                    .text_color(t.text_tertiary)
                    .children(caption),
            )
    }

    /// Calendars with their hours; a click takes one out of the charts.
    fn by_calendar(&self, shown: &Shown, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let summary = &shown.report.now;
        let mut order: Vec<usize> = (0..shown.calendars.len())
            .filter(|ix| shown.ranking.get(*ix).is_some_and(|m| *m > 0.))
            .collect();
        order.sort_by(|a, b| {
            shown.ranking[*b]
                .total_cmp(&shown.ranking[*a])
                .then_with(|| shown.calendars[*a].name.cmp(&shown.calendars[*b].name))
        });
        let top = order
            .iter()
            .map(|ix| summary.by_calendar[*ix])
            .fold(0., f64::max);
        let rows = order.into_iter().map(|ix| {
            let calendar = &shown.calendars[ix];
            let minutes = summary.by_calendar[ix];
            let hidden = shown.hidden[ix];
            let color: Hsla = rgb(t.event(calendar.color).bar).into();
            let key = calendar.key();
            let share = if summary.total > 0. {
                minutes / summary.total
            } else {
                0.
            };
            let share_text = match share {
                _ if hidden || minutes <= 0. => String::new(),
                s if s < 0.005 => "<1%".to_owned(),
                s => format!("{:.0}%", s * 100.),
            };
            h_flex()
                .id(SharedString::from(format!("insights-calendar-{ix}")))
                .w(px(CONTENT_WIDTH + 12.))
                .h(px(28.))
                .px(px(6.))
                .mx(px(-6.))
                .gap(px(10.))
                .items_center()
                .rounded(px(RADIUS_MD))
                .body()
                .cursor_pointer()
                .hover(|row| row.bg(t.bg_hover))
                .text_color(if hidden { t.text_tertiary } else { t.text })
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_calendar(key.clone(), cx)))
                .child(
                    div()
                        .flex_none()
                        .size(px(10.))
                        .rounded(px(3.))
                        .border_1()
                        .border_color(color)
                        .when(!hidden, |dot| dot.bg(color)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(calendar.name.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .w(px(64.))
                        .h(px(3.))
                        .rounded_full()
                        .bg(t.border_subtle)
                        .when(!hidden && top > 0., |track| {
                            track.child(
                                div()
                                    .h_full()
                                    .rounded_full()
                                    .bg(color)
                                    .w(relative((minutes / top) as f32)),
                            )
                        }),
                )
                .child(figures(
                    div()
                        .flex_none()
                        .w(px(58.))
                        .flex()
                        .justify_end()
                        .text_color(if hidden {
                            t.text_tertiary
                        } else {
                            t.text_secondary
                        })
                        .child(if hidden {
                            "Hidden".to_owned()
                        } else {
                            duration(minutes)
                        }),
                ))
                .child(figures(
                    div()
                        .flex_none()
                        .w(px(34.))
                        .flex()
                        .justify_end()
                        .caption()
                        .text_color(t.text_tertiary)
                        .child(share_text),
                ))
                .test_support()
        });
        section().child(heading("By calendar", cx)).children(rows)
    }

    /// Meetings, own time and free time inside the working hours.
    fn split(&self, shown: &Shown, cx: &App) -> Div {
        let t = tokens(cx);
        let (now, usual) = (&shown.report.now, shown.report.usual);
        if now.work <= 0. {
            return section().child(heading("Working hours", cx)).child(
                div()
                    .body()
                    .text_color(t.text_secondary)
                    .child("No working days in this period."),
            );
        }
        let parts = [
            (
                "Meetings",
                now.meeting,
                usual.map(|u| u.meeting),
                t.text_secondary,
            ),
            ("Own time", now.own, usual.map(|u| u.own), t.text_tertiary),
            ("Free", now.free, usual.map(|u| u.free), t.border_strong),
        ];
        let bar = charts::split(
            parts
                .iter()
                .map(|(_, minutes, _, color)| (minutes / now.work, *color))
                .collect(),
        );
        section()
            .child(heading("Working hours", cx))
            .child(div().w_full().py(px(6.)).child(bar))
            .children(parts.map(|(label, minutes, usual, color)| {
                h_flex()
                    .w_full()
                    .h(px(24.))
                    .gap(px(10.))
                    .items_center()
                    .body()
                    .child(div().flex_none().size(px(8.)).rounded_full().bg(color))
                    .child(div().flex_1().min_w_0().truncate().child(label))
                    .child(figures(
                        div()
                            .flex_none()
                            .w(px(64.))
                            .flex()
                            .justify_end()
                            .text_color(t.text_secondary)
                            .child(duration(minutes)),
                    ))
                    .child(figures(
                        div()
                            .flex_none()
                            .w(px(66.))
                            .flex()
                            .justify_end()
                            .caption()
                            .text_color(t.text_tertiary)
                            .children(against(minutes, usual)),
                    ))
            }))
    }

    /// The longest stretch without a meeting, and how many are long enough
    /// to get something done in.
    fn focus(&self, shown: &Shown, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let (now, usual) = (&shown.report.now, shown.report.usual);
        let model = self.model.read(cx);
        let (tz, use_24h): (Tz, bool) = (model.tz, model.snapshot.use_24h);
        let mut column = section().child(heading("Focus", cx));
        let Some(longest) = now.focus.longest.filter(|_| now.work > 0.) else {
            return column.child(
                div()
                    .body()
                    .text_color(t.text_secondary)
                    .child("No working hours to focus in."),
            );
        };
        let (start, end) = (
            longest.start.with_timezone(&tz),
            longest.end.with_timezone(&tz),
        );
        let date = start.date_naive();
        let long = now.focus.long_stretches;
        let row = |id: &'static str| {
            h_flex()
                .id(id)
                .w(px(CONTENT_WIDTH + 12.))
                .h(px(28.))
                .px(px(6.))
                .mx(px(-6.))
                .gap(px(8.))
                .items_center()
                .rounded(px(RADIUS_MD))
                .body()
        };
        column = column
            .child(
                row("insights-longest")
                    .cursor_pointer()
                    .hover(|row| row.bg(t.bg_hover))
                    .on_click(cx.listener(move |this, _, window, cx| this.go_to(date, window, cx)))
                    .child(figures(
                        div().flex_1().min_w_0().truncate().child(
                            div()
                                .flex()
                                .gap(px(5.))
                                .child(div().text_color(t.text_tertiary).child("Longest stretch"))
                                .child(format!(
                                    "{}, {} {}\u{2013}{}",
                                    duration(longest.minutes()),
                                    start.format("%a"),
                                    format_time(start, use_24h),
                                    format_time(end, use_24h),
                                )),
                        ),
                    ))
                    .children(
                        against(longest.minutes(), usual.map(|u| u.longest)).map(|delta| {
                            figures(
                                div()
                                    .flex_none()
                                    .caption()
                                    .text_color(t.text_tertiary)
                                    .child(delta),
                            )
                        }),
                    )
                    .test_support(),
            )
            .child(
                row("insights-stretches")
                    .child(figures(div().flex_1().min_w_0().truncate().child(format!(
                        "{long} {} of {}m or more",
                        if long == 1 { "stretch" } else { "stretches" },
                        insights::LONG_STRETCH
                    ))))
                    .children(usual.map(|u| long as f64 - u.long_stretches).map(|delta| {
                        let whole = delta.round() as i64;
                        let text = match whole {
                            0 => "\u{b1}0".to_owned(),
                            w if w > 0 => format!("+{w}"),
                            w => format!("\u{2212}{}", -w),
                        };
                        figures(
                            div()
                                .flex_none()
                                .caption()
                                .text_color(t.text_tertiary)
                                .child(text),
                        )
                    })),
            );
        column
    }

    /// The titles that take the most time.
    fn titles(&self, shown: &Shown, cx: &mut Context<Self>) -> Option<Div> {
        let t = tokens(cx);
        let titles = &shown.report.now.titles;
        if titles.is_empty() {
            return None;
        }
        let rows = titles.iter().enumerate().map(|(ix, title)| {
            let name = title.title.clone();
            h_flex()
                .id(SharedString::from(format!("insights-title-{ix}")))
                .w(px(CONTENT_WIDTH + 12.))
                .h(px(28.))
                .px(px(6.))
                .mx(px(-6.))
                .gap(px(10.))
                .items_center()
                .rounded(px(RADIUS_MD))
                .body()
                .cursor_pointer()
                .hover(|row| row.bg(t.bg_hover))
                .on_click(
                    cx.listener(move |this, _, window, cx| this.search_for(&name, window, cx)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(title.title.clone()),
                )
                .when(title.count > 1, |row| {
                    row.child(figures(
                        div()
                            .flex_none()
                            .caption()
                            .text_color(t.text_tertiary)
                            .child(format!("{}\u{d7}", title.count)),
                    ))
                })
                .child(figures(
                    div()
                        .flex_none()
                        .w(px(64.))
                        .flex()
                        .justify_end()
                        .text_color(t.text_secondary)
                        .child(duration(title.minutes)),
                ))
                .test_support()
        });
        Some(section().child(heading("Most time on", cx)).children(rows))
    }

    /// A year of days as squares, shaded by their busy hours.
    fn year_section(&self, cx: &mut Context<Self>) -> Div {
        let t = tokens(cx);
        let model = self.model.read(cx);
        let (week_start, anchor) = (model.week_start(), model.anchor());
        let year = self.year(cx);
        let grid = YearGrid::new(year, week_start);
        let load = self.years.get(&year).and_then(|entry| entry.load.clone());
        let strengths = |ix: usize| {
            load.as_ref()
                .and_then(|load| load.minutes.get(ix))
                .map_or(0, |minutes| level(*minutes))
        };
        let week = {
            let period = Period::of(Kind::Week, anchor, week_start);
            grid.cell(period.from)
                .or_else(|| grid.cell(period.to - TimeDelta::days(1)))
                .map(|cell| cell.column)
        };
        let hovered = match self.hover {
            Hover::Day(date) => grid.cell(date).map(|cell| (cell.column, cell.row)),
            _ => None,
        };
        let accent = |alpha: f32| t.accent.opacity(alpha);
        let data = Year {
            columns: grid.columns,
            cells: charts::year_cells(&grid, strengths),
            week,
            hovered,
            shades: [
                t.border_subtle,
                accent(0.28),
                accent(0.5),
                accent(0.75),
                accent(1.),
            ],
            outline: t.text_secondary,
            hover_outline: t.text,
        };
        let pitch = CONTENT_WIDTH / grid.columns.max(1) as f32;
        let months = div()
            .relative()
            .w_full()
            .h(px(16.))
            .children(grid.months.iter().map(|(column, month)| {
                let name = NaiveDate::from_ymd_opt(year, *month, 1)
                    .map(|date| date.format("%b").to_string())
                    .unwrap_or_default();
                div()
                    .absolute()
                    .left(px(pitch * *column as f32))
                    .top_0()
                    .micro()
                    .text_color(t.text_tertiary)
                    .child(name)
            }));
        let (busy_days, total) = load.as_ref().map_or((0, 0.), |load| {
            (
                load.minutes.iter().filter(|m| **m >= 1.).count(),
                load.minutes.iter().sum::<f64>(),
            )
        });
        let caption = match (self.hover, &load) {
            (Hover::Day(date), Some(load)) if load.on(date).is_some() => Some(format!(
                "{} {}, {}",
                day_name(date),
                date.year(),
                duration(load.on(date).unwrap_or(0.))
            )),
            (Hover::Day(date), None) => Some(format!("{} {}", day_name(date), date.year())),
            (_, Some(_)) if busy_days > 0 => {
                Some(format!("{} over {busy_days} days", duration(total)))
            }
            (_, Some(_)) => Some(format!("Nothing planned in {year}")),
            (_, None) => Some("Reading the year\u{2026}".to_owned()),
        };
        section()
            .child(
                h_flex()
                    .w_full()
                    .h(px(28.))
                    .items_center()
                    .child(
                        h_flex()
                            .flex_1()
                            .gap(px(8.))
                            .items_baseline()
                            .child(heading("Busy hours", cx))
                            .child(figures(div().body_medium().child(year.to_string()))),
                    )
                    .child(
                        small_icon_button(
                            "insights-year-back",
                            IconName::ChevronLeft,
                            "Previous year ([)",
                        )
                        .text_color(t.text_tertiary)
                        .on_click(cx.listener(|this, _, _, cx| this.step_year(-1, cx))),
                    )
                    .child(
                        small_icon_button(
                            "insights-year-next",
                            IconName::ChevronRight,
                            "Next year (])",
                        )
                        .text_color(t.text_tertiary)
                        .on_click(cx.listener(|this, _, _, cx| this.step_year(1, cx))),
                    ),
            )
            .child(months)
            .child(
                div()
                    .id("insights-year")
                    .w_full()
                    .h(px(charts::year_height(CONTENT_WIDTH, grid.columns)))
                    .cursor_pointer()
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                        this.year_moved(event.position, cx)
                    }))
                    .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                        if !hovered {
                            this.set_hover(Hover::None, cx);
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            this.year_pressed(event.position, window, cx)
                        }),
                    )
                    .child(charts::year(data, &self.year_area))
                    .test_support(),
            )
            .child(
                figures(div())
                    .h(px(16.))
                    .mt(px(8.))
                    .caption()
                    .text_color(t.text_tertiary)
                    .children(caption),
            )
    }
}

impl Render for InsightsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t: Tokens = tokens(cx);
        let mut body = v_flex().w_full().flex_none().px(px(INSET)).pb(px(28.));
        match self.shown.take() {
            Some(shown) => {
                body = body.child(self.total(&shown, cx));
                if shown.all_hidden() {
                    body = body.child(self.by_calendar(&shown, cx));
                } else if !shown.report.now.is_empty() {
                    body = body.child(self.days(&shown, cx));
                    body = body.child(self.by_calendar(&shown, cx));
                    body = body.child(self.split(&shown, cx));
                    body = body.child(self.focus(&shown, cx));
                    body = body.children(self.titles(&shown, cx));
                }
                self.shown = Some(shown);
            }
            None if self.failed => {
                body = body.child(
                    div()
                        .pt(px(8.))
                        .body()
                        .text_color(t.text_secondary)
                        .child("Cannot read the local cache."),
                );
            }
            None => {
                body = body.child(
                    div()
                        .pt(px(8.))
                        .body()
                        .text_color(t.text_tertiary)
                        .child("Reading\u{2026}"),
                );
            }
        }
        body = body.child(self.year_section(cx));
        v_flex()
            .id("insights-panel")
            .w(px(PANEL_WIDTH))
            .h_full()
            .flex_none()
            .bg(t.bg_surface)
            .child(self.header(cx))
            .child(
                div()
                    .id("insights-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .child(body),
            )
    }
}
