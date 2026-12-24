//! Where the time goes: hours by calendar and by day, meetings against own
//! time against free working time, the longest uninterrupted stretch, the
//! titles that take the most time, and a year of busy hours.
//!
//! Pure: no GPUI types and no clock. Everything is worked out in the display
//! zone, one local day at a time, so a day with a DST change is 23 or 25 hours
//! long and a working day starts when the wall clock says so.
//!
//! What counts. An [`Event`] is a timed or all-day event that was not declined
//! and not marked free; [`Event::from_occurrence`] leaves the others out.
//! All-day events add no hours; they only make a day one of the "days with
//! all-day events". A calendar the caller marks hidden is left out of every
//! number, as if its events did not exist.
//!
//! Overlaps. Time covered by several events counts once in the totals. When
//! the events belong to different calendars, that time is split evenly between
//! the calendars involved, so the calendars still add up to the total. Two
//! overlapping events of one calendar are that calendar's time, once.

use std::collections::HashMap;

use chrono::{
    DateTime, Datelike as _, Months, NaiveDate, NaiveTime, TimeDelta, TimeZone as _, Timelike as _,
    Utc, Weekday,
};
use chrono_tz::Tz;
use takt_store::{Occurrence, When, day_start_utc};

use crate::entry::format_minutes;
use crate::free::WorkHours;

/// Titles listed under "Most time on".
pub const TOP_TITLES: usize = 5;

/// A stretch of this many minutes or more is one the week can be focused in.
pub const LONG_STRETCH: f64 = 90.;

/// How many periods before the shown one make "usual".
pub const USUAL_PERIODS: u32 = 4;

/// When the working day is: 09:00 to 17:30 from Monday to Friday unless
/// `[work]` in config.toml says otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkWeek {
    /// Minutes after midnight.
    pub start: u32,
    pub end: u32,
    /// Monday first.
    pub days: [bool; 7],
}

impl Default for WorkWeek {
    fn default() -> Self {
        Self {
            start: 9 * 60,
            end: 17 * 60 + 30,
            days: [true, true, true, true, true, false, false],
        }
    }
}

impl From<&WorkHours> for WorkWeek {
    fn from(hours: &WorkHours) -> Self {
        let minutes = |time: chrono::NaiveTime| time.hour() * 60 + time.minute();
        let mut days = [false; 7];
        for day in &hours.days {
            days[day.num_days_from_monday() as usize] = true;
        }
        Self {
            start: minutes(hours.start),
            end: minutes(hours.end),
            days,
        }
    }
}

impl WorkWeek {
    pub fn works_on(&self, day: Weekday) -> bool {
        self.days[day.num_days_from_monday() as usize]
    }
}

/// What the numbers depend on besides the events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub tz: Tz,
    pub work: WorkWeek,
    /// By calendar index: left out of everything. A calendar with an index
    /// past the end is left out too.
    pub hidden: Vec<bool>,
}

impl Options {
    pub fn new(tz: Tz, work: WorkWeek, calendars: usize) -> Self {
        Self {
            tz,
            work,
            hidden: vec![false; calendars],
        }
    }

    fn shows(&self, calendar: usize) -> bool {
        self.hidden.get(calendar) == Some(&false)
    }

    fn calendars(&self) -> usize {
        self.hidden.len()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Span {
    /// From an instant to a later one.
    Timed(DateTime<Utc>, DateTime<Utc>),
    /// Whole days, the last one excluded.
    AllDay(NaiveDate, NaiveDate),
}

/// One event, reduced to what the numbers need.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// Index into the caller's list of calendars.
    pub calendar: usize,
    pub title: Option<String>,
    pub span: Span,
    /// Attendees besides the user. Any makes it a meeting.
    pub guests: u32,
}

impl Event {
    /// `None` for what is left out: declined events, those marked free and
    /// anything without a readable span. `titles` is false when only hours
    /// matter, which saves the memory of a year of titles.
    pub fn from_occurrence(occurrence: &Occurrence, calendar: usize, titles: bool) -> Option<Self> {
        if occurrence.free || occurrence.self_response.as_deref() == Some("declined") {
            return None;
        }
        let span = match (occurrence.start, occurrence.end) {
            (When::At(start), When::At(end)) => Span::Timed(start, end),
            (When::Date(start), When::Date(end)) => Span::AllDay(start, end),
            _ => return None,
        };
        Some(Self {
            calendar,
            title: titles.then(|| occurrence.summary.clone()).flatten(),
            span,
            guests: occurrence.guests,
        })
    }
}

/// A day, a week or a month: the days `from..to`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Period {
    pub kind: Kind,
    pub from: NaiveDate,
    pub to: NaiveDate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Day,
    Week,
    Month,
}

impl Kind {
    /// What the period is called after "the usual".
    pub fn noun(self) -> &'static str {
        match self {
            Kind::Day => "day",
            Kind::Week => "week",
            Kind::Month => "month",
        }
    }
}

impl Period {
    /// The day, the week or the calendar month around `anchor`.
    pub fn of(kind: Kind, anchor: NaiveDate, week_start: Weekday) -> Self {
        let (from, to) = match kind {
            Kind::Day => (anchor, anchor + TimeDelta::days(1)),
            Kind::Week => {
                let back = (7 + anchor.weekday().num_days_from_monday()
                    - week_start.num_days_from_monday())
                    % 7;
                let from = anchor - TimeDelta::days(i64::from(back));
                (from, from + TimeDelta::days(7))
            }
            Kind::Month => {
                let from = anchor.with_day(1).unwrap_or(anchor);
                (
                    from,
                    from.checked_add_months(Months::new(1)).unwrap_or(from),
                )
            }
        };
        Self { kind, from, to }
    }

    pub fn days(&self) -> i64 {
        (self.to - self.from).num_days()
    }

    /// The period `count` before this one. A day goes back by weeks, so it is
    /// compared with the same weekday.
    pub fn before(&self, count: u32) -> Self {
        match self.kind {
            Kind::Day | Kind::Week => {
                let shift = TimeDelta::days(7 * i64::from(count));
                Self {
                    from: self.from - shift,
                    to: self.to - shift,
                    ..*self
                }
            }
            Kind::Month => {
                let from = self
                    .from
                    .checked_sub_months(Months::new(count))
                    .unwrap_or(self.from);
                Self::of(Kind::Month, from, Weekday::Mon)
            }
        }
    }

    /// The first day a read has to cover to know the usual.
    pub fn lookback_from(&self) -> NaiveDate {
        self.before(USUAL_PERIODS).from
    }
}

/// One day's hours.
#[derive(Debug, Clone, PartialEq)]
pub struct DayLoad {
    pub date: NaiveDate,
    /// Minutes by calendar index.
    pub by_calendar: Vec<f64>,
    pub total: f64,
    /// An all-day event covers the day.
    pub all_day: bool,
    /// Longest stretch without a meeting in the working hours, in minutes.
    pub longest_gap: f64,
}

/// A stretch of working time without a meeting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stretch {
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
}

impl Stretch {
    pub fn minutes(&self) -> f64 {
        (self.end - self.start).num_seconds() as f64 / 60.
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Focus {
    /// The longest one in the period; the earliest when two are as long.
    pub longest: Option<Stretch>,
    /// How many are [`LONG_STRETCH`] or longer.
    pub long_stretches: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TitleTime {
    pub title: String,
    pub minutes: f64,
    pub count: u32,
}

/// The numbers of one period.
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub period: Period,
    pub days: Vec<DayLoad>,
    /// Minutes with at least one event, each counted once.
    pub total: f64,
    /// Minutes by calendar index; they add up to `total`.
    pub by_calendar: Vec<f64>,
    /// Within the working hours: time in meetings (with another guest), time
    /// in own events, and the rest. They add up to `work`. Time outside the
    /// working hours is in `total` only.
    pub meeting: f64,
    pub own: f64,
    pub free: f64,
    /// Minutes of working hours in the period.
    pub work: f64,
    pub focus: Focus,
    /// The titles that take the most time, longest first.
    pub titles: Vec<TitleTime>,
    /// Days with an all-day event.
    pub all_day_days: u32,
}

impl Summary {
    /// Whether the period has anything to show.
    pub fn is_empty(&self) -> bool {
        self.total <= 0. && self.all_day_days == 0
    }

    fn longest_minutes(&self) -> f64 {
        self.focus.longest.map_or(0., |stretch| stretch.minutes())
    }
}

/// The average of the periods before. A period without a single event is not
/// counted: the calendar may not reach back that far.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Usual {
    pub total: f64,
    pub meeting: f64,
    pub own: f64,
    pub free: f64,
    pub longest: f64,
    pub long_stretches: f64,
    /// How many periods it is the average of, one to four.
    pub periods: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub now: Summary,
    pub usual: Option<Usual>,
}

/// The shown period against the usual. `events` must reach back to
/// [`Period::lookback_from`].
pub fn report(events: &[Event], period: Period, options: &Options) -> Report {
    let now = summarize(events, period, options);
    let before: Vec<Summary> = (1..=USUAL_PERIODS)
        .map(|count| summarize(events, period.before(count), options))
        .filter(|summary| !summary.is_empty())
        .collect();
    let usual = (!before.is_empty()).then(|| {
        let mean = |value: fn(&Summary) -> f64| {
            before.iter().map(value).sum::<f64>() / before.len() as f64
        };
        Usual {
            total: mean(|s| s.total),
            meeting: mean(|s| s.meeting),
            own: mean(|s| s.own),
            free: mean(|s| s.free),
            longest: mean(Summary::longest_minutes),
            long_stretches: mean(|s| f64::from(s.focus.long_stretches)),
            periods: before.len() as u32,
        }
    });
    Report { now, usual }
}

/// An event's time inside one day, in seconds since the epoch.
struct Slice {
    start: i64,
    end: i64,
    calendar: usize,
    meeting: bool,
}

/// Time with at least one event, cut where the set of events changes.
struct Segment {
    start: i64,
    end: i64,
    /// Each calendar once.
    calendars: Vec<usize>,
    meeting: bool,
}

fn segments(slices: &[Slice]) -> Vec<Segment> {
    let mut cuts: Vec<i64> = slices.iter().flat_map(|s| [s.start, s.end]).collect();
    cuts.sort_unstable();
    cuts.dedup();
    cuts.windows(2)
        .filter_map(|pair| {
            let (start, end) = (pair[0], pair[1]);
            let mut calendars = Vec::new();
            let mut meeting = false;
            for slice in slices.iter().filter(|s| s.start <= start && s.end >= end) {
                if !calendars.contains(&slice.calendar) {
                    calendars.push(slice.calendar);
                }
                meeting |= slice.meeting;
            }
            (!calendars.is_empty()).then_some(Segment {
                start,
                end,
                calendars,
                meeting,
            })
        })
        .collect()
}

/// The instant a wall clock shows `minutes` after midnight on `date`. In the
/// gap of a spring-forward it is the first time after the gap, and in the
/// repeated hour of an autumn change the first one.
pub fn local_instant(date: NaiveDate, minutes: u32, tz: Tz) -> DateTime<Utc> {
    let base = date.and_time(NaiveTime::MIN) + TimeDelta::minutes(i64::from(minutes));
    (0..=8)
        .map(|quarter| base + TimeDelta::minutes(15 * quarter))
        .find_map(|local| tz.from_local_datetime(&local).earliest())
        .map_or_else(|| base.and_utc(), |time| time.with_timezone(&Utc))
}

/// Everything about one day from the events that touch it.
fn day_load(
    date: NaiveDate,
    slices: &[Slice],
    all_day: bool,
    options: &Options,
) -> (DayLoad, DayWork) {
    let (day_start, day_end) = (
        day_start_utc(date, options.tz).timestamp(),
        day_start_utc(date + TimeDelta::days(1), options.tz).timestamp(),
    );
    let clipped: Vec<Slice> = slices
        .iter()
        .filter_map(|slice| {
            let (start, end) = (slice.start.max(day_start), slice.end.min(day_end));
            (end > start).then_some(Slice {
                start,
                end,
                calendar: slice.calendar,
                meeting: slice.meeting,
            })
        })
        .collect();
    let segments = segments(&clipped);
    let mut by_calendar = vec![0.; options.calendars()];
    let mut total = 0.;
    for segment in &segments {
        let minutes = (segment.end - segment.start) as f64 / 60.;
        total += minutes;
        let share = minutes / segment.calendars.len() as f64;
        for calendar in &segment.calendars {
            by_calendar[*calendar] += share;
        }
    }

    let mut work = DayWork::default();
    if options.work.works_on(date.weekday()) && options.work.end > options.work.start {
        let window = (
            local_instant(date, options.work.start, options.tz).timestamp(),
            local_instant(date, options.work.end, options.tz).timestamp(),
        );
        work.minutes = (window.1 - window.0).max(0) as f64 / 60.;
        let mut busy = 0.;
        // Meetings, merged where they touch, for the stretches between them.
        let mut meetings: Vec<(i64, i64)> = Vec::new();
        for segment in &segments {
            let inside = (segment.start.max(window.0), segment.end.min(window.1));
            if inside.1 <= inside.0 {
                continue;
            }
            let minutes = (inside.1 - inside.0) as f64 / 60.;
            busy += minutes;
            if segment.meeting {
                work.meeting += minutes;
                match meetings.last_mut() {
                    Some(last) if last.1 == inside.0 => last.1 = inside.1,
                    _ => meetings.push(inside),
                }
            }
        }
        work.own = busy - work.meeting;
        work.free = work.minutes - busy;
        let mut at = window.0;
        for (start, end) in meetings.iter().copied().chain([(window.1, window.1)]) {
            if start > at {
                work.gaps.push(Stretch {
                    start: instant(at),
                    end: instant(start),
                });
            }
            at = at.max(end);
        }
    }
    let longest_gap = work.gaps.iter().map(Stretch::minutes).fold(0., f64::max);
    (
        DayLoad {
            date,
            by_calendar,
            total,
            all_day,
            longest_gap,
        },
        work,
    )
}

fn instant(seconds: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(seconds, 0).unwrap_or_default()
}

/// A day's working hours.
#[derive(Default)]
struct DayWork {
    minutes: f64,
    meeting: f64,
    own: f64,
    free: f64,
    gaps: Vec<Stretch>,
}

/// The events of each day `from..to`, as slices of the instants they cover,
/// and which days an all-day event covers.
fn bucket(
    events: &[Event],
    from: NaiveDate,
    to: NaiveDate,
    options: &Options,
) -> (Vec<Vec<Slice>>, Vec<bool>) {
    let days = (to - from).num_days().max(0) as usize;
    let mut buckets: Vec<Vec<Slice>> = (0..days).map(|_| Vec::new()).collect();
    let mut all_day = vec![false; days];
    let limits = (
        day_start_utc(from, options.tz),
        day_start_utc(to, options.tz),
    );
    let index = |date: NaiveDate| {
        usize::try_from((date - from).num_days())
            .ok()
            .filter(|ix| *ix < days)
    };
    for event in events.iter().filter(|e| options.shows(e.calendar)) {
        match event.span {
            Span::Timed(start, end) => {
                let (start, end) = (start.max(limits.0), end.min(limits.1));
                if end <= start {
                    continue;
                }
                let first = start.with_timezone(&options.tz).date_naive();
                let last = (end - TimeDelta::seconds(1))
                    .with_timezone(&options.tz)
                    .date_naive();
                let mut date = first;
                while date <= last {
                    if let Some(ix) = index(date) {
                        buckets[ix].push(Slice {
                            start: start.timestamp(),
                            end: end.timestamp(),
                            calendar: event.calendar,
                            meeting: event.guests > 0,
                        });
                    }
                    date += TimeDelta::days(1);
                }
            }
            Span::AllDay(start, end) => {
                let mut date = start.max(from);
                while date < end.min(to) {
                    if let Some(ix) = index(date) {
                        all_day[ix] = true;
                    }
                    date += TimeDelta::days(1);
                }
            }
        }
    }
    (buckets, all_day)
}

/// The numbers of `period`. `events` may reach beyond it.
pub fn summarize(events: &[Event], period: Period, options: &Options) -> Summary {
    let (buckets, all_day) = bucket(events, period.from, period.to, options);
    let mut summary = Summary {
        period,
        days: Vec::with_capacity(buckets.len()),
        total: 0.,
        by_calendar: vec![0.; options.calendars()],
        meeting: 0.,
        own: 0.,
        free: 0.,
        work: 0.,
        focus: Focus::default(),
        titles: Vec::new(),
        all_day_days: all_day.iter().filter(|day| **day).count() as u32,
    };
    let mut date = period.from;
    for (slices, all_day) in buckets.iter().zip(&all_day) {
        let (load, work) = day_load(date, slices, *all_day, options);
        summary.total += load.total;
        for (sum, minutes) in summary.by_calendar.iter_mut().zip(&load.by_calendar) {
            *sum += minutes;
        }
        summary.work += work.minutes;
        summary.meeting += work.meeting;
        summary.own += work.own;
        summary.free += work.free;
        for stretch in &work.gaps {
            let minutes = stretch.minutes();
            if minutes >= LONG_STRETCH {
                summary.focus.long_stretches += 1;
            }
            if summary
                .focus
                .longest
                .is_none_or(|longest| minutes > longest.minutes())
            {
                summary.focus.longest = Some(*stretch);
            }
        }
        summary.days.push(load);
        date += TimeDelta::days(1);
    }
    summary.titles = top_titles(events, period, options);
    summary
}

/// The titles with the most time in `period`, each event's own length cut to
/// the period. Overlaps are not shared out here: "Standup, 3h" should be what
/// the standups add up to. Capitals and spaces at the ends do not make two
/// titles.
fn top_titles(events: &[Event], period: Period, options: &Options) -> Vec<TitleTime> {
    let limits = (
        day_start_utc(period.from, options.tz),
        day_start_utc(period.to, options.tz),
    );
    let mut by_title: HashMap<String, TitleTime> = HashMap::new();
    for event in events.iter().filter(|e| options.shows(e.calendar)) {
        let (Span::Timed(start, end), Some(title)) = (event.span, &event.title) else {
            continue;
        };
        let (start, end) = (start.max(limits.0), end.min(limits.1));
        let title = title.trim();
        if end <= start || title.is_empty() {
            continue;
        }
        let entry = by_title
            .entry(title.to_lowercase())
            .or_insert_with(|| TitleTime {
                title: title.to_owned(),
                minutes: 0.,
                count: 0,
            });
        entry.minutes += (end - start).num_seconds() as f64 / 60.;
        entry.count += 1;
    }
    let mut titles: Vec<TitleTime> = by_title.into_values().collect();
    titles.sort_by(|a, b| {
        b.minutes
            .total_cmp(&a.minutes)
            .then_with(|| a.title.cmp(&b.title))
    });
    titles.truncate(TOP_TITLES);
    titles
}

/// Busy minutes for each day of a year, from 1 January.
#[derive(Debug, Clone, PartialEq)]
pub struct YearLoad {
    pub year: i32,
    pub minutes: Vec<f64>,
}

impl YearLoad {
    pub fn on(&self, date: NaiveDate) -> Option<f64> {
        if date.year() != self.year {
            return None;
        }
        self.minutes.get(date.ordinal0() as usize).copied()
    }
}

pub fn year_load(events: &[Event], year: i32, options: &Options) -> YearLoad {
    let (Some(from), Some(to)) = (
        NaiveDate::from_ymd_opt(year, 1, 1),
        NaiveDate::from_ymd_opt(year + 1, 1, 1),
    ) else {
        return YearLoad {
            year,
            minutes: Vec::new(),
        };
    };
    let (buckets, _) = bucket(events, from, to, options);
    let mut minutes = Vec::with_capacity(buckets.len());
    let mut date = from;
    for slices in &buckets {
        // Only the day's hours are wanted: no working hours.
        let options = Options {
            work: WorkWeek {
                days: [false; 7],
                ..options.work
            },
            ..options.clone()
        };
        minutes.push(day_load(date, slices, false, &options).0.total);
        date += TimeDelta::days(1);
    }
    YearLoad { year, minutes }
}

/// How dark a day is drawn: 0 for an empty day, then four strengths.
pub fn level(minutes: f64) -> u8 {
    match minutes {
        m if m < 1. => 0,
        m if m < 120. => 1,
        m if m < 240. => 2,
        m if m < 360. => 3,
        _ => 4,
    }
}

/// Where each day of a year sits in columns of weeks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YearGrid {
    pub year: i32,
    pub columns: usize,
    /// One per day; `row` counts from the first day of the week.
    pub cells: Vec<Cell>,
    /// The column of each month's first day, to put its name over.
    pub months: Vec<(usize, u32)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub date: NaiveDate,
    pub column: usize,
    pub row: usize,
}

impl YearGrid {
    pub fn new(year: i32, week_start: Weekday) -> Self {
        let Some(first) = NaiveDate::from_ymd_opt(year, 1, 1) else {
            return Self {
                year,
                columns: 0,
                cells: Vec::new(),
                months: Vec::new(),
            };
        };
        let offset = ((7 + first.weekday().num_days_from_monday()
            - week_start.num_days_from_monday())
            % 7) as usize;
        let cells: Vec<Cell> = first
            .iter_days()
            .take_while(|date| date.year() == year)
            .map(|date| {
                let at = date.ordinal0() as usize + offset;
                Cell {
                    date,
                    column: at / 7,
                    row: at % 7,
                }
            })
            .collect();
        let months = cells
            .iter()
            .filter(|cell| cell.date.day() == 1)
            .map(|cell| (cell.column, cell.date.month()))
            .collect();
        Self {
            year,
            columns: cells.last().map_or(0, |cell| cell.column + 1),
            cells,
            months,
        }
    }

    pub fn cell(&self, date: NaiveDate) -> Option<&Cell> {
        if date.year() != self.year {
            return None;
        }
        self.cells.get(date.ordinal0() as usize)
    }

    /// The day under a column and row, if there is one.
    pub fn at(&self, column: usize, row: usize) -> Option<&Cell> {
        let ix = (column * 7 + row).checked_sub(self.cells.first()?.row)?;
        self.cells
            .get(ix)
            .filter(|cell| cell.column == column && cell.row == row)
    }
}

/// A length of time for these panels: the usual words, except that a long
/// stretch is hours ("42h 30m") rather than days, since a week's work is
/// not counted in days.
pub fn duration(minutes: f64) -> String {
    let whole = minutes.round().max(0.) as i64;
    if whole >= 24 * 60 {
        let (hours, rest) = (whole / 60, whole % 60);
        if rest == 0 {
            format!("{hours}h")
        } else {
            format!("{hours}h {rest}m")
        }
    } else {
        format_minutes(whole)
    }
}

/// A difference with its sign: "+2h 30m", "−45m", "±0m".
pub fn signed(minutes: f64) -> String {
    let whole = minutes.round() as i64;
    match whole {
        0 => "±0m".to_owned(),
        w if w > 0 => format!("+{}", duration(w as f64)),
        w => format!("\u{2212}{}", duration(-w as f64)),
    }
}

#[cfg(test)]
mod tests {
    use chrono::Weekday;
    use chrono_tz::{America::New_York, Europe::London, UTC};

    use super::*;

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn at(date: NaiveDate, hour: u32, minute: u32) -> DateTime<Utc> {
        date.and_hms_opt(hour, minute, 0).unwrap().and_utc()
    }

    /// An event in calendar `calendar` from `from` to `to` o'clock on `date`, UTC.
    fn event(calendar: usize, date: NaiveDate, from: (u32, u32), to: (u32, u32)) -> Event {
        Event {
            calendar,
            title: None,
            span: Span::Timed(at(date, from.0, from.1), at(date, to.0, to.1)),
            guests: 0,
        }
    }

    fn meeting(mut event: Event) -> Event {
        event.guests = 2;
        event
    }

    fn titled(mut event: Event, title: &str) -> Event {
        event.title = Some(title.to_owned());
        event
    }

    fn options(calendars: usize) -> Options {
        Options::new(UTC, WorkWeek::default(), calendars)
    }

    /// Monday 5 January 2026.
    fn monday() -> NaiveDate {
        day(2026, 1, 5)
    }

    fn week() -> Period {
        Period::of(Kind::Week, monday() + TimeDelta::days(2), Weekday::Mon)
    }

    #[test]
    fn a_week_starts_where_the_week_starts() {
        let p = Period::of(Kind::Week, day(2026, 1, 8), Weekday::Mon);
        assert_eq!((p.from, p.to), (monday(), day(2026, 1, 12)));
        let p = Period::of(Kind::Week, day(2026, 1, 8), Weekday::Sun);
        assert_eq!((p.from, p.to), (day(2026, 1, 4), day(2026, 1, 11)));
        let p = Period::of(Kind::Week, day(2026, 1, 4), Weekday::Sun);
        assert_eq!(p.from, day(2026, 1, 4));
    }

    #[test]
    fn a_month_is_the_calendar_month_and_goes_back_by_months() {
        let p = Period::of(Kind::Month, day(2026, 3, 17), Weekday::Mon);
        assert_eq!((p.from, p.to), (day(2026, 3, 1), day(2026, 4, 1)));
        let before = p.before(2);
        assert_eq!((before.from, before.to), (day(2026, 1, 1), day(2026, 2, 1)));
        // Across a year.
        let p = Period::of(Kind::Month, day(2026, 2, 3), Weekday::Mon).before(3);
        assert_eq!(p.from, day(2025, 11, 1));
    }

    #[test]
    fn a_day_and_a_week_go_back_by_whole_weeks() {
        let d = Period::of(Kind::Day, day(2026, 1, 8), Weekday::Mon).before(2);
        assert_eq!((d.from, d.to), (day(2025, 12, 25), day(2025, 12, 26)));
        let w = week().before(4);
        assert_eq!(w.from, monday() - TimeDelta::days(28));
        assert_eq!(week().lookback_from(), w.from);
    }

    #[test]
    fn hours_are_counted_by_calendar_and_by_day() {
        let events = [
            event(0, monday(), (9, 0), (10, 30)),
            event(1, monday(), (13, 0), (14, 0)),
            event(0, monday() + TimeDelta::days(2), (9, 0), (9, 30)),
        ];
        let s = summarize(&events, week(), &options(2));
        assert_eq!(s.total, 180.);
        assert_eq!(s.by_calendar, vec![120., 60.]);
        assert_eq!(s.days.len(), 7);
        assert_eq!(s.days[0].total, 150.);
        assert_eq!(s.days[0].by_calendar, vec![90., 60.]);
        assert_eq!(s.days[1].total, 0.);
        assert_eq!(s.days[2].total, 30.);
    }

    #[test]
    fn overlapping_time_counts_once_and_is_split_between_calendars() {
        // 10:00-11:00 and 10:30-11:30 in two calendars: 90 minutes, of which
        // 30 are shared.
        let events = [
            event(0, monday(), (10, 0), (11, 0)),
            event(1, monday(), (10, 30), (11, 30)),
        ];
        let s = summarize(&events, week(), &options(2));
        assert_eq!(s.total, 90.);
        assert_eq!(s.by_calendar, vec![45., 45.]);
        assert_eq!(s.by_calendar.iter().sum::<f64>(), s.total);
    }

    #[test]
    fn overlap_inside_one_calendar_is_not_split() {
        let events = [
            event(0, monday(), (10, 0), (11, 0)),
            event(0, monday(), (10, 30), (11, 30)),
        ];
        let s = summarize(&events, week(), &options(1));
        assert_eq!(s.total, 90.);
        assert_eq!(s.by_calendar, vec![90.]);
    }

    #[test]
    fn three_way_overlap_is_shared_between_the_calendars_involved() {
        let events = [
            event(0, monday(), (10, 0), (11, 0)),
            event(1, monday(), (10, 0), (11, 0)),
            event(2, monday(), (10, 0), (11, 0)),
        ];
        let s = summarize(&events, week(), &options(3));
        assert_eq!(s.total, 60.);
        for share in &s.by_calendar {
            assert!((share - 20.).abs() < 1e-9);
        }
    }

    #[test]
    fn an_event_over_midnight_is_cut_at_midnight() {
        let events = [Event {
            span: Span::Timed(at(monday(), 22, 0), at(monday() + TimeDelta::days(1), 2, 0)),
            ..event(0, monday(), (0, 0), (0, 0))
        }];
        let s = summarize(&events, week(), &options(1));
        assert_eq!(s.days[0].total, 120.);
        assert_eq!(s.days[1].total, 120.);
        assert_eq!(s.total, 240.);
        // A period that holds only the second night sees only its part.
        let tuesday = Period::of(Kind::Day, monday() + TimeDelta::days(1), Weekday::Mon);
        assert_eq!(summarize(&events, tuesday, &options(1)).total, 120.);
    }

    #[test]
    fn an_event_ending_at_midnight_does_not_touch_the_next_day() {
        let events = [event(0, monday(), (22, 0), (23, 59))];
        let events = [Event {
            span: Span::Timed(at(monday(), 22, 0), at(monday() + TimeDelta::days(1), 0, 0)),
            ..events[0].clone()
        }];
        let s = summarize(&events, week(), &options(1));
        assert_eq!(s.days[0].total, 120.);
        assert_eq!(s.days[1].total, 0.);
    }

    #[test]
    fn a_day_with_a_dst_change_is_as_long_as_it_was() {
        // New York springs forward on 8 March 2026 and falls back on 1 November.
        let whole_day = |date: NaiveDate| Event {
            span: Span::Timed(
                day_start_utc(date, New_York),
                day_start_utc(date + TimeDelta::days(1), New_York),
            ),
            ..event(0, date, (0, 0), (0, 0))
        };
        let options = Options::new(New_York, WorkWeek::default(), 1);
        for (date, hours) in [
            (day(2026, 3, 7), 24.),
            (day(2026, 3, 8), 23.),
            (day(2026, 11, 1), 25.),
        ] {
            let s = summarize(
                &[whole_day(date)],
                Period::of(Kind::Day, date, Weekday::Mon),
                &options,
            );
            assert_eq!(s.total, hours * 60., "{date}");
        }
        // And the days around it do not receive a share.
        let s = summarize(
            &[whole_day(day(2026, 3, 8))],
            Period::of(Kind::Week, day(2026, 3, 8), Weekday::Mon),
            &options,
        );
        assert_eq!(s.total, 23. * 60.);
        assert_eq!(s.days.iter().filter(|d| d.total > 0.).count(), 1);
    }

    #[test]
    fn working_hours_follow_the_wall_clock_across_a_dst_change() {
        // Monday 9 March 2026, the day after New York sprang forward: the
        // working day starts at 13:00 UTC, not at 14:00.
        let date = day(2026, 3, 9);
        let start = local_instant(date, 9 * 60, New_York);
        assert_eq!(start, at(date, 13, 0));
        let before = local_instant(day(2026, 3, 6), 9 * 60, New_York);
        assert_eq!(before, at(day(2026, 3, 6), 14, 0));
        // A meeting from 09:00 to 10:00 local is in the working hours on both.
        let options = Options::new(New_York, WorkWeek::default(), 1);
        let on = |date: NaiveDate, hour: u32| Event {
            guests: 1,
            span: Span::Timed(at(date, hour, 0), at(date, hour + 1, 0)),
            ..event(0, date, (0, 0), (0, 0))
        };
        for (date, hour) in [(day(2026, 3, 6), 14), (day(2026, 3, 9), 13)] {
            let s = summarize(
                &[on(date, hour)],
                Period::of(Kind::Day, date, Weekday::Mon),
                &options,
            );
            assert_eq!(s.meeting, 60., "{date}");
        }
    }

    #[test]
    fn a_working_time_inside_a_dst_gap_does_not_vanish() {
        // 02:30 does not exist in New York on 8 March 2026: it becomes 03:00.
        let moved = local_instant(day(2026, 3, 8), 2 * 60 + 30, New_York);
        assert_eq!(moved, at(day(2026, 3, 8), 7, 0));
        // 01:30 on 1 November exists twice: the first one.
        let first = local_instant(day(2026, 11, 1), 90, New_York);
        assert_eq!(first, at(day(2026, 11, 1), 5, 30));
    }

    #[test]
    fn utc_offsets_move_the_day_edges() {
        // 23:30 UTC on Sunday is Monday 00:30 in a zone at UTC+1 (London in BST).
        let date = day(2026, 7, 5);
        let events = [Event {
            span: Span::Timed(at(date, 23, 0), at(date, 23, 59)),
            ..event(0, date, (0, 0), (0, 0))
        }];
        let london = Options::new(London, WorkWeek::default(), 1);
        let s = summarize(
            &events,
            Period::of(Kind::Day, date + TimeDelta::days(1), Weekday::Mon),
            &london,
        );
        assert_eq!(s.total, 59.);
        let s = summarize(&events, Period::of(Kind::Day, date, Weekday::Mon), &london);
        assert_eq!(s.total, 0.);
    }

    #[test]
    fn meetings_own_time_and_free_time_fill_the_working_hours() {
        // Working 09:00-17:30 = 510 minutes. A 60-minute meeting, a 30-minute
        // own event, and an own event outside the working hours.
        let events = [
            meeting(event(0, monday(), (10, 0), (11, 0))),
            event(0, monday(), (12, 0), (12, 30)),
            event(0, monday(), (18, 0), (19, 0)),
        ];
        let s = summarize(&events, week(), &options(1));
        assert_eq!(s.work, 5. * 510.);
        assert_eq!(s.meeting, 60.);
        assert_eq!(s.own, 30.);
        assert_eq!(s.free, 5. * 510. - 90.);
        assert_eq!(s.meeting + s.own + s.free, s.work);
        // The evening is only in the total.
        assert_eq!(s.total, 150.);
    }

    #[test]
    fn a_meeting_over_own_time_is_meeting_time() {
        let events = [
            event(0, monday(), (10, 0), (12, 0)),
            meeting(event(0, monday(), (11, 0), (12, 30))),
        ];
        let s = summarize(&events, week(), &options(1));
        assert_eq!(s.meeting, 90.);
        assert_eq!(s.own, 60.);
    }

    #[test]
    fn working_days_and_hours_can_be_changed() {
        // Tuesday to Saturday, 10:00 to 12:00.
        let work = WorkWeek {
            start: 600,
            end: 720,
            days: [false, true, true, true, true, true, false],
        };
        let events = [meeting(event(0, monday(), (10, 0), (11, 0)))];
        let s = summarize(&events, week(), &Options::new(UTC, work, 1));
        assert_eq!(s.work, 5. * 120.);
        // Monday is not a working day: the meeting is in the total only.
        assert_eq!(s.meeting, 0.);
        assert_eq!(s.total, 60.);
        assert!(!work.works_on(Weekday::Mon) && work.works_on(Weekday::Sat));
    }

    #[test]
    fn the_longest_stretch_lies_between_meetings() {
        let tuesday = monday() + TimeDelta::days(1);
        let events = [
            // Monday: 09:00-17:30 with meetings 10:00-11:00 and 15:00-16:00:
            // gaps of 60, 240 and 90 minutes.
            meeting(event(0, monday(), (10, 0), (11, 0))),
            meeting(event(0, monday(), (15, 0), (16, 0))),
            // Own time does not break a stretch.
            event(0, monday(), (12, 0), (13, 0)),
            // Tuesday: a meeting in the middle, gaps of 180 and 270 minutes...
            meeting(event(0, tuesday, (12, 0), (12, 30))),
        ];
        let s = summarize(&events, week(), &options(1));
        // Wednesday to Friday are one 510-minute stretch each; the earliest
        // of them is the longest.
        let longest = s.focus.longest.unwrap();
        assert_eq!(longest.minutes(), 510.);
        assert_eq!(longest.start, at(monday() + TimeDelta::days(2), 9, 0));
        // Monday: 240 and 90. Tuesday: 180 and 300. Then three whole days.
        assert_eq!(s.focus.long_stretches, 2 + 2 + 3);
        assert_eq!(s.days[0].longest_gap, 240.);
        assert_eq!(s.days[1].longest_gap, 300.);
        assert_eq!(s.days[2].longest_gap, 510.);
        // A weekend has none.
        assert_eq!(s.days[5].longest_gap, 0.);
        let tuesday_only = Period::of(Kind::Day, tuesday, Weekday::Mon);
        let s = summarize(&events, tuesday_only, &options(1));
        assert_eq!(s.focus.longest.unwrap().start, at(tuesday, 12, 30));
    }

    #[test]
    fn touching_meetings_make_one_block() {
        let events = [
            meeting(event(0, monday(), (10, 0), (11, 0))),
            meeting(event(0, monday(), (11, 0), (12, 0))),
        ];
        let s = summarize(
            &events,
            Period::of(Kind::Day, monday(), Weekday::Mon),
            &options(1),
        );
        // 09:00-10:00 and 12:00-17:30.
        assert_eq!(s.focus.long_stretches, 1);
        assert_eq!(s.focus.longest.unwrap().minutes(), 330.);
    }

    #[test]
    fn a_week_with_no_meetings_has_whole_days_to_focus() {
        let s = summarize(&[], week(), &options(1));
        assert_eq!(s.focus.long_stretches, 5);
        assert_eq!(s.focus.longest.unwrap().minutes(), 510.);
        assert!(s.is_empty());
    }

    #[test]
    fn all_day_events_are_counted_apart() {
        let events = [
            Event {
                span: Span::AllDay(monday(), monday() + TimeDelta::days(3)),
                ..event(0, monday(), (0, 0), (0, 0))
            },
            // Starts the week before, so only one of its days is here.
            Event {
                span: Span::AllDay(monday() - TimeDelta::days(2), monday() + TimeDelta::days(1)),
                ..event(0, monday(), (0, 0), (0, 0))
            },
            // Outside.
            Event {
                span: Span::AllDay(
                    monday() + TimeDelta::days(9),
                    monday() + TimeDelta::days(10),
                ),
                ..event(0, monday(), (0, 0), (0, 0))
            },
        ];
        let s = summarize(&events, week(), &options(1));
        assert_eq!(s.all_day_days, 3);
        assert_eq!(s.total, 0.);
        assert!(s.days[2].all_day && !s.days[3].all_day);
        assert!(!s.is_empty());
    }

    #[test]
    fn declined_and_free_events_are_left_out_and_all_day_ones_have_no_hours() {
        let mut occurrence = Occurrence {
            account_id: "a".into(),
            calendar_id: "c".into(),
            event_id: "e".into(),
            instance_id: "e".into(),
            start: When::At(at(monday(), 10, 0)),
            end: When::At(at(monday(), 11, 0)),
            summary: Some("Sync".into()),
            location: None,
            color_id: None,
            self_response: None,
            guests: 2,
            free: false,
            out_of_office: false,
            recurrence_error: false,
        };
        let kept = Event::from_occurrence(&occurrence, 3, true).unwrap();
        assert_eq!((kept.calendar, kept.guests), (3, 2));
        assert_eq!(kept.title.as_deref(), Some("Sync"));
        assert_eq!(
            Event::from_occurrence(&occurrence, 0, false).unwrap().title,
            None
        );
        occurrence.self_response = Some("tentative".into());
        assert!(Event::from_occurrence(&occurrence, 0, true).is_some());
        occurrence.self_response = Some("declined".into());
        assert!(Event::from_occurrence(&occurrence, 0, true).is_none());
        occurrence.self_response = None;
        occurrence.free = true;
        assert!(Event::from_occurrence(&occurrence, 0, true).is_none());
        occurrence.free = false;
        occurrence.start = When::Date(monday());
        occurrence.end = When::Date(monday() + TimeDelta::days(1));
        assert_eq!(
            Event::from_occurrence(&occurrence, 0, true).unwrap().span,
            Span::AllDay(monday(), monday() + TimeDelta::days(1))
        );
        occurrence.end = When::At(at(monday(), 11, 0));
        assert!(Event::from_occurrence(&occurrence, 0, true).is_none());
    }

    #[test]
    fn a_hidden_calendar_is_left_out_of_every_number() {
        let events = [
            titled(meeting(event(0, monday(), (10, 0), (11, 0))), "Sync"),
            titled(event(1, monday(), (10, 0), (12, 0)), "Deep work"),
        ];
        let mut options = options(2);
        let all = summarize(&events, week(), &options);
        assert_eq!(all.total, 120.);
        options.hidden[1] = true;
        let s = summarize(&events, week(), &options);
        assert_eq!(s.total, 60.);
        assert_eq!(s.by_calendar, vec![60., 0.]);
        assert_eq!(s.own, 0.);
        assert_eq!(s.titles.len(), 1);
        // An event of a calendar nobody listed is left out too.
        let stray = [event(7, monday(), (10, 0), (11, 0))];
        assert_eq!(summarize(&stray, week(), &options).total, 0.);
    }

    #[test]
    fn titles_are_added_up_whatever_their_case_and_ranked_by_time() {
        let mut events = vec![
            titled(event(0, monday(), (9, 0), (9, 15)), "Standup"),
            titled(
                event(0, monday() + TimeDelta::days(1), (9, 0), (9, 15)),
                "standup ",
            ),
            titled(event(0, monday(), (10, 0), (12, 0)), "Planning"),
            titled(event(0, monday(), (14, 0), (14, 45)), "1:1"),
            // No title, and a title that is only spaces, are not listed.
            event(0, monday(), (15, 0), (16, 0)),
            titled(event(0, monday(), (16, 0), (17, 0)), "  "),
        ];
        for (i, name) in ["A", "B", "C", "D"].into_iter().enumerate() {
            events.push(titled(
                event(0, monday(), (17 + i as u32 % 2, 0), (17 + i as u32 % 2, 5)),
                name,
            ));
        }
        let s = summarize(&events, week(), &options(1));
        let names: Vec<_> = s
            .titles
            .iter()
            .map(|t| (t.title.as_str(), t.minutes, t.count))
            .collect();
        assert_eq!(names[0], ("Planning", 120., 1));
        assert_eq!(names[1], ("1:1", 45., 1));
        assert_eq!(names[2], ("Standup", 30., 2));
        assert_eq!(s.titles.len(), TOP_TITLES);
    }

    #[test]
    fn titles_count_only_the_part_inside_the_period() {
        let events = [Event {
            title: Some("Offsite".into()),
            span: Span::Timed(at(monday() - TimeDelta::days(1), 20, 0), at(monday(), 2, 0)),
            ..event(0, monday(), (0, 0), (0, 0))
        }];
        let s = summarize(&events, week(), &options(1));
        assert_eq!(s.titles[0].minutes, 120.);
    }

    #[test]
    fn the_usual_is_the_average_of_the_weeks_that_had_events() {
        let week_of = |back: i64| monday() - TimeDelta::days(7 * back);
        let events = [
            // This week: 3 hours.
            event(0, monday(), (10, 0), (13, 0)),
            // One week back: 1 hour. Two: nothing. Three: 5 hours. Four: nothing.
            event(0, week_of(1), (10, 0), (11, 0)),
            event(0, week_of(3), (9, 0), (14, 0)),
        ];
        let report = report(&events, week(), &options(1));
        assert_eq!(report.now.total, 180.);
        let usual = report.usual.unwrap();
        assert_eq!(usual.periods, 2);
        assert_eq!(usual.total, 180.);
        assert_eq!(signed(report.now.total - usual.total), "±0m");
    }

    #[test]
    fn there_is_no_usual_without_earlier_events() {
        let events = [event(0, monday(), (10, 0), (13, 0))];
        assert!(report(&events, week(), &options(1)).usual.is_none());
    }

    #[test]
    fn the_usual_month_looks_at_months() {
        let march = Period::of(Kind::Month, day(2026, 3, 10), Weekday::Mon);
        let events = [
            event(0, day(2026, 3, 2), (10, 0), (12, 0)),
            event(0, day(2026, 2, 27), (10, 0), (11, 0)),
            event(0, day(2025, 12, 1), (10, 0), (11, 0)),
        ];
        let report = report(&events, march, &options(1));
        assert_eq!(report.now.total, 120.);
        let usual = report.usual.unwrap();
        // February, December (not January, nor November).
        assert_eq!(usual.periods, 2);
        assert_eq!(usual.total, 60.);
    }

    #[test]
    fn a_year_of_busy_minutes() {
        let events = [
            event(0, day(2026, 1, 1), (9, 0), (10, 0)),
            event(1, day(2026, 1, 1), (9, 30), (11, 0)),
            event(0, day(2026, 12, 31), (22, 0), (23, 0)),
            // Another year does not leak in.
            event(0, day(2025, 12, 31), (22, 0), (23, 0)),
        ];
        let year = year_load(&events, 2026, &options(2));
        assert_eq!(year.minutes.len(), 365);
        assert_eq!(year.on(day(2026, 1, 1)), Some(120.));
        assert_eq!(year.on(day(2026, 1, 2)), Some(0.));
        assert_eq!(year.on(day(2026, 12, 31)), Some(60.));
        assert_eq!(year.on(day(2025, 12, 31)), None);
        let leap = year_load(&[], 2028, &options(1));
        assert_eq!(leap.minutes.len(), 366);
        // A hidden calendar is not part of the year either.
        let mut hidden = options(2);
        hidden.hidden[1] = true;
        assert_eq!(
            year_load(&events, 2026, &hidden).on(day(2026, 1, 1)),
            Some(60.)
        );
    }

    #[test]
    fn the_year_counts_a_dst_day_as_it_was() {
        let events = [Event {
            span: Span::Timed(
                day_start_utc(day(2026, 3, 8), New_York),
                day_start_utc(day(2026, 3, 9), New_York),
            ),
            ..event(0, day(2026, 3, 8), (0, 0), (0, 0))
        }];
        let options = Options::new(New_York, WorkWeek::default(), 1);
        assert_eq!(
            year_load(&events, 2026, &options).on(day(2026, 3, 8)),
            Some(23. * 60.)
        );
    }

    #[test]
    fn four_strengths_and_an_empty_one() {
        assert_eq!(level(0.), 0);
        assert_eq!(level(0.4), 0);
        assert_eq!(level(30.), 1);
        assert_eq!(level(119.), 1);
        assert_eq!(level(120.), 2);
        assert_eq!(level(300.), 3);
        assert_eq!(level(360.), 4);
        assert_eq!(level(1440.), 4);
    }

    #[test]
    fn the_year_lies_in_columns_of_weeks() {
        // 1 January 2026 is a Thursday.
        let grid = YearGrid::new(2026, Weekday::Mon);
        assert_eq!(grid.cells.len(), 365);
        let first = grid.cells[0];
        assert_eq!((first.column, first.row), (0, 3));
        // Monday 5 January starts the second column.
        let c = grid.cell(day(2026, 1, 5)).unwrap();
        assert_eq!((c.column, c.row), (1, 0));
        // 31 December 2026 is a Thursday, 53 weeks in.
        let last = grid.cell(day(2026, 12, 31)).unwrap();
        assert_eq!((last.column, last.row), (52, 3));
        assert_eq!(grid.columns, 53);
        assert_eq!(grid.months.len(), 12);
        assert_eq!(grid.months[0], (0, 1));
        assert_eq!(grid.months[1], (4, 2));
        // With Sunday first, Thursday is the fifth row.
        let sunday = YearGrid::new(2026, Weekday::Sun);
        assert_eq!(sunday.cells[0].row, 4);
        // Every cell has its own place, and `at` finds it.
        let mut seen = std::collections::HashSet::new();
        for cell in &grid.cells {
            assert!(seen.insert((cell.column, cell.row)));
            assert_eq!(grid.at(cell.column, cell.row), Some(cell));
        }
        assert!(grid.at(0, 0).is_none());
        assert!(grid.at(52, 6).is_none());
        // A leap year that starts on the last day of the week needs 54.
        assert_eq!(YearGrid::new(2012, Weekday::Mon).columns, 54);
        assert_eq!(YearGrid::new(2012, Weekday::Sun).columns, 53);
    }

    #[test]
    fn durations_are_hours_not_days() {
        assert_eq!(duration(0.), "0m");
        assert_eq!(duration(45.), "45m");
        assert_eq!(duration(150.), "2h 30m");
        assert_eq!(duration(23. * 60.), "23h");
        assert_eq!(duration(42.5 * 60.), "42h 30m");
        assert_eq!(duration(48. * 60.), "48h");
        assert_eq!(signed(150.), "+2h 30m");
        assert_eq!(signed(-45.), "\u{2212}45m");
        assert_eq!(signed(0.2), "±0m");
    }
}
