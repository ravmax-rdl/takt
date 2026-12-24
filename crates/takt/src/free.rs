//! Free time: which parts of a working day nothing else claims. Pure: no GPUI
//! types, no clock (callers pass `now`).
//!
//! What blocks time:
//!
//! - A timed event blocks its time, unless the user declined it or marked it
//!   "free" (`transparency: transparent` in Google's JSON). Tentative and
//!   unanswered invitations still block.
//! - An all-day event blocks nothing, unless it is an out-of-office event,
//!   which blocks the whole of its days.
//! - Overlapping and touching blocks merge.
//!
//! Free time is what is left of the working hours (`[work]` in config.toml) of
//! each working day. All times are instants, and the hours are turned into
//! instants in the display zone, so a day with a clock change has the right
//! length: 09:00 to 17:30 is 8 hours 30 minutes whatever the zone does at
//! night. Today's free time starts at `now`, rounded up to five minutes.

use chrono::{
    DateTime, Datelike as _, LocalResult, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta,
    TimeZone as _, Utc, Weekday,
};
use chrono_tz::Tz;
use takt_store::{Occurrence, display_instant};

/// Free time of today is not offered in pieces shorter than this, nor does it
/// start between two of these steps.
const NOW_STEP_MINUTES: i64 = 5;

/// A stretch of time, `[start, end)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Span {
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
}

impl Span {
    pub fn new(start: DateTime<Utc>, end: DateTime<Utc>) -> Self {
        Self { start, end }
    }

    pub fn minutes(&self) -> i64 {
        (self.end - self.start).num_minutes()
    }

    pub fn is_empty(&self) -> bool {
        self.end <= self.start
    }

    pub fn overlaps(&self, other: &Span) -> bool {
        self.start < other.end && other.start < self.end
    }

    /// The span as wall-clock times in `tz`.
    pub fn local(&self, tz: Tz) -> (NaiveDateTime, NaiveDateTime) {
        (
            self.start.with_timezone(&tz).naive_local(),
            self.end.with_timezone(&tz).naive_local(),
        )
    }
}

/// The days and times of a working day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkHours {
    pub start: NaiveTime,
    pub end: NaiveTime,
    pub days: Vec<Weekday>,
}

impl Default for WorkHours {
    fn default() -> Self {
        Self {
            start: NaiveTime::from_hms_opt(9, 0, 0).unwrap_or_default(),
            end: NaiveTime::from_hms_opt(17, 30, 0).unwrap_or_default(),
            days: vec![
                Weekday::Mon,
                Weekday::Tue,
                Weekday::Wed,
                Weekday::Thu,
                Weekday::Fri,
            ],
        }
    }
}

impl WorkHours {
    pub fn works_on(&self, day: NaiveDate) -> bool {
        self.days.contains(&day.weekday())
    }

    /// The next working day after `day`, within a week; `None` when no day of
    /// the week is a working day.
    pub fn next_working_day(&self, day: NaiveDate) -> Option<NaiveDate> {
        (1..=7)
            .map(|n| day + TimeDelta::days(n))
            .find(|d| self.works_on(*d))
    }
}

/// Which end of an hour that happens twice is meant.
#[derive(Clone, Copy)]
enum Side {
    Start,
    End,
}

/// The instant of a wall-clock time. One that never happens (a clock change
/// skipped it) is the first time after the gap.
fn instant_of(day: NaiveDate, time: NaiveTime, tz: Tz, side: Side) -> DateTime<Utc> {
    let wanted = day.and_time(time);
    let mut local = wanted;
    // A gap is an hour at most in practice; look half a day on to be safe.
    for _ in 0..=(12 * 4) {
        match tz.from_local_datetime(&local) {
            LocalResult::Single(t) => return t.with_timezone(&Utc),
            LocalResult::Ambiguous(first, second) => {
                return match side {
                    Side::Start => first,
                    Side::End => second,
                }
                .with_timezone(&Utc);
            }
            LocalResult::None => local += TimeDelta::minutes(15),
        }
    }
    wanted.and_utc()
}

/// A working day's hours as a span; `None` on a day off.
pub fn work_span(day: NaiveDate, hours: &WorkHours, tz: Tz) -> Option<Span> {
    if !hours.works_on(day) || hours.end <= hours.start {
        return None;
    }
    Some(Span::new(
        instant_of(day, hours.start, tz, Side::Start),
        instant_of(day, hours.end, tz, Side::End),
    ))
}

/// The time the given occurrences block, in no particular order and not
/// merged. See the module comment for what blocks.
pub fn busy_spans(occurrences: &[Occurrence], tz: Tz) -> Vec<Span> {
    occurrences
        .iter()
        .filter(|o| !o.free && o.self_response.as_deref() != Some("declined"))
        .filter(|o| !o.start.is_all_day() || o.out_of_office)
        .map(|o| Span::new(display_instant(&o.start, tz), display_instant(&o.end, tz)))
        .filter(|span| !span.is_empty())
        .collect()
}

/// Sorts spans and joins those that overlap or touch.
pub fn merge(mut spans: Vec<Span>) -> Vec<Span> {
    spans.retain(|span| !span.is_empty());
    spans.sort();
    let mut merged: Vec<Span> = Vec::with_capacity(spans.len());
    for span in spans {
        match merged.last_mut() {
            Some(last) if span.start <= last.end => last.end = last.end.max(span.end),
            _ => merged.push(span),
        }
    }
    merged
}

/// Every span grown by `minutes` at both ends: room kept free around it.
pub fn padded(spans: &[Span], minutes: u32) -> Vec<Span> {
    let pad = TimeDelta::minutes(minutes.into());
    spans
        .iter()
        .map(|span| Span::new(span.start - pad, span.end + pad))
        .collect()
}

/// `time` rounded up to a multiple of five minutes.
pub fn round_up(time: DateTime<Utc>) -> DateTime<Utc> {
    let step = NOW_STEP_MINUTES * 60;
    let seconds = time.timestamp();
    let rounded = (seconds + step - 1).div_euclid(step) * step;
    DateTime::from_timestamp(rounded, 0).unwrap_or(time)
}

/// The free time of one day: its working hours, from `now` on, without what
/// `busy` (sorted and merged) covers, in pieces of at least `min_minutes`.
pub fn free_slots(
    busy: &[Span],
    day: NaiveDate,
    hours: &WorkHours,
    tz: Tz,
    now: DateTime<Utc>,
    min_minutes: u32,
) -> Vec<Span> {
    let Some(work) = work_span(day, hours, tz) else {
        return Vec::new();
    };
    let mut cursor = work.start.max(round_up(now));
    let mut slots = Vec::new();
    let mut keep = |start: DateTime<Utc>, end: DateTime<Utc>| {
        let span = Span::new(start, end);
        if !span.is_empty() && span.minutes() >= i64::from(min_minutes.max(1)) {
            slots.push(span);
        }
    };
    for block in busy {
        if block.end <= cursor {
            continue;
        }
        if block.start >= work.end {
            break;
        }
        keep(cursor, block.start.min(work.end));
        cursor = cursor.max(block.end);
    }
    keep(cursor, work.end);
    slots
}

/// The free time of each day of `from..=to` that has any.
pub fn free_by_day(
    busy: &[Span],
    from: NaiveDate,
    to: NaiveDate,
    hours: &WorkHours,
    tz: Tz,
    now: DateTime<Utc>,
    min_minutes: u32,
) -> Vec<(NaiveDate, Vec<Span>)> {
    let mut days = Vec::new();
    let mut day = from;
    while day <= to {
        let slots = free_slots(busy, day, hours, tz, now, min_minutes);
        if !slots.is_empty() {
            days.push((day, slots));
        }
        day += TimeDelta::days(1);
    }
    days
}

/// The first day on which there is still working time at `now`: today before
/// the working day is over, else the next working day.
pub fn first_day(now: DateTime<Utc>, tz: Tz, hours: &WorkHours) -> NaiveDate {
    let local = now.with_timezone(&tz);
    let today = local.date_naive();
    match work_span(today, hours, tz) {
        Some(work) if now < work.end => today,
        _ => hours.next_working_day(today).unwrap_or(today),
    }
}

#[cfg(test)]
mod tests {
    use takt_store::When;

    use super::*;

    fn d(month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, month, day).unwrap()
    }

    fn utc(text: &str) -> DateTime<Utc> {
        text.parse().unwrap()
    }

    fn span(from: &str, to: &str) -> Span {
        Span::new(utc(from), utc(to))
    }

    fn occurrence(start: When, end: When) -> Occurrence {
        Occurrence {
            account_id: "a".into(),
            calendar_id: "c".into(),
            event_id: "e".into(),
            instance_id: "e".into(),
            start,
            end,
            summary: None,
            location: None,
            color_id: None,
            self_response: None,
            recurrence_error: false,
            guests: 0,
            free: false,
            out_of_office: false,
        }
    }

    fn timed(from: &str, to: &str) -> Occurrence {
        occurrence(When::At(utc(from)), When::At(utc(to)))
    }

    #[test]
    fn declined_and_free_events_do_not_block_but_tentative_ones_do() {
        let mut declined = timed("2026-12-24T10:00:00Z", "2026-12-24T11:00:00Z");
        declined.self_response = Some("declined".into());
        let mut free = timed("2026-12-24T11:00:00Z", "2026-12-24T12:00:00Z");
        free.free = true;
        let mut tentative = timed("2026-12-24T12:00:00Z", "2026-12-24T13:00:00Z");
        tentative.self_response = Some("tentative".into());
        let plain = timed("2026-12-24T14:00:00Z", "2026-12-24T14:00:00Z");
        let zero = plain.clone();
        let spans = busy_spans(&[declined, free, tentative, zero], chrono_tz::UTC);
        assert_eq!(
            spans,
            [span("2026-12-24T12:00:00Z", "2026-12-24T13:00:00Z")]
        );
    }

    #[test]
    fn all_day_events_block_only_when_out_of_office() {
        let day = |n| When::Date(d(12, n));
        let holiday = occurrence(day(24), day(25));
        let mut leave = occurrence(day(28), day(30));
        leave.out_of_office = true;
        let spans = busy_spans(&[holiday, leave], chrono_tz::UTC);
        assert_eq!(
            spans,
            [span("2026-12-28T00:00:00Z", "2026-12-30T00:00:00Z")]
        );
        // Midnight is the display zone's.
        let tz: Tz = "Asia/Kolkata".parse().unwrap();
        let mut leave = occurrence(day(28), day(29));
        leave.out_of_office = true;
        assert_eq!(
            busy_spans(&[leave], tz),
            [span("2026-12-27T18:30:00Z", "2026-12-28T18:30:00Z")]
        );
    }

    #[test]
    fn overlapping_and_touching_blocks_merge() {
        let merged = merge(vec![
            span("2026-12-24T12:00:00Z", "2026-12-24T13:00:00Z"),
            span("2026-12-24T10:00:00Z", "2026-12-24T11:00:00Z"),
            span("2026-12-24T10:30:00Z", "2026-12-24T11:30:00Z"),
            span("2026-12-24T11:30:00Z", "2026-12-24T11:45:00Z"),
            span("2026-12-24T15:00:00Z", "2026-12-24T15:00:00Z"),
        ]);
        assert_eq!(
            merged,
            [
                span("2026-12-24T10:00:00Z", "2026-12-24T11:45:00Z"),
                span("2026-12-24T12:00:00Z", "2026-12-24T13:00:00Z"),
            ]
        );
    }

    #[test]
    fn free_time_is_the_working_hours_without_the_blocks() {
        let tz = chrono_tz::UTC;
        let hours = WorkHours::default();
        let busy = merge(vec![
            span("2026-12-24T08:00:00Z", "2026-12-24T09:30:00Z"),
            span("2026-12-24T11:00:00Z", "2026-12-24T12:00:00Z"),
            span("2026-12-24T17:00:00Z", "2026-12-24T19:00:00Z"),
        ]);
        let early = utc("2026-12-24T00:00:00Z");
        let slots = free_slots(&busy, d(12, 24), &hours, tz, early, 1);
        assert_eq!(
            slots,
            [
                span("2026-12-24T09:30:00Z", "2026-12-24T11:00:00Z"),
                span("2026-12-24T12:00:00Z", "2026-12-24T17:00:00Z"),
            ]
        );
        // Short pieces go when a minimum is asked for.
        let slots = free_slots(&busy, d(12, 24), &hours, tz, early, 120);
        assert_eq!(
            slots,
            [span("2026-12-24T12:00:00Z", "2026-12-24T17:00:00Z")]
        );
    }

    #[test]
    fn today_starts_at_now_rounded_up_and_days_off_have_nothing() {
        let tz = chrono_tz::UTC;
        let hours = WorkHours::default();
        let now = utc("2026-12-24T10:32:10Z");
        let slots = free_slots(&[], d(12, 24), &hours, tz, now, 1);
        assert_eq!(
            slots,
            [span("2026-12-24T10:35:00Z", "2026-12-24T17:30:00Z")]
        );
        // Over: nothing left today.
        let late = utc("2026-12-24T18:00:00Z");
        assert!(free_slots(&[], d(12, 24), &hours, tz, late, 1).is_empty());
        // 26 December 2026 is a Saturday.
        assert!(free_slots(&[], d(12, 26), &hours, tz, now, 1).is_empty());
        // Tomorrow is not cut at now.
        let tomorrow = free_slots(&[], d(12, 25), &hours, tz, now, 1);
        assert_eq!(tomorrow[0].start, utc("2026-12-25T09:00:00Z"));
    }

    #[test]
    fn the_display_zone_decides_where_the_day_is() {
        let tz: Tz = "Asia/Kolkata".parse().unwrap();
        let hours = WorkHours::default();
        let work = work_span(d(12, 24), &hours, tz).unwrap();
        assert_eq!(work, span("2026-12-24T03:30:00Z", "2026-12-24T12:00:00Z"));
        assert_eq!(work.minutes(), 8 * 60 + 30);
    }

    #[test]
    fn a_day_with_a_clock_change_has_its_real_length() {
        // Berlin skips 02:00 to 03:00 on 29 March 2026.
        let tz: Tz = "Europe/Berlin".parse().unwrap();
        let hours = WorkHours {
            start: NaiveTime::from_hms_opt(1, 0, 0).unwrap(),
            end: NaiveTime::from_hms_opt(5, 0, 0).unwrap(),
            days: vec![Weekday::Sun],
        };
        let work = work_span(d(3, 29), &hours, tz).unwrap();
        assert_eq!(work.minutes(), 3 * 60);
        // Hours that start in the gap start when it ends.
        let hours = WorkHours {
            start: NaiveTime::from_hms_opt(2, 30, 0).unwrap(),
            ..hours
        };
        let work = work_span(d(3, 29), &hours, tz).unwrap();
        assert_eq!(work.local(tz).0, d(3, 29).and_hms_opt(3, 0, 0).unwrap());
        assert_eq!(work.minutes(), 2 * 60);
        // In autumn the hour after the change happens twice.
        let hours = WorkHours {
            start: NaiveTime::from_hms_opt(1, 0, 0).unwrap(),
            end: NaiveTime::from_hms_opt(4, 0, 0).unwrap(),
            days: vec![Weekday::Sun],
        };
        let work = work_span(d(10, 25), &hours, tz).unwrap();
        assert_eq!(work.minutes(), 4 * 60);
    }

    #[test]
    fn a_blocked_day_with_a_zone_east_of_utc_is_found_by_local_dates() {
        // An event at 21:00 UTC is 02:30 the next day in Kolkata.
        let tz: Tz = "Asia/Kolkata".parse().unwrap();
        let hours = WorkHours::default();
        let busy = merge(busy_spans(
            &[timed("2026-12-24T04:00:00Z", "2026-12-24T05:00:00Z")],
            tz,
        ));
        let early = utc("2026-12-23T00:00:00Z");
        let slots = free_slots(&busy, d(12, 24), &hours, tz, early, 1);
        // 09:30 to 10:30 local is taken.
        assert_eq!(slots.len(), 2);
        assert_eq!(
            slots[0].local(tz).1,
            d(12, 24).and_hms_opt(9, 30, 0).unwrap()
        );
        assert_eq!(
            slots[1].local(tz).0,
            d(12, 24).and_hms_opt(10, 30, 0).unwrap()
        );
    }

    #[test]
    fn padding_keeps_time_free_around_events() {
        let tz = chrono_tz::UTC;
        let busy = merge(padded(
            &[span("2026-12-24T10:00:00Z", "2026-12-24T11:00:00Z")],
            5,
        ));
        let early = utc("2026-12-24T00:00:00Z");
        let slots = free_slots(&busy, d(12, 24), &WorkHours::default(), tz, early, 1);
        assert_eq!(slots[0].end, utc("2026-12-24T09:55:00Z"));
        assert_eq!(slots[1].start, utc("2026-12-24T11:05:00Z"));
    }

    #[test]
    fn the_first_day_is_today_until_the_hours_are_over() {
        let tz = chrono_tz::UTC;
        let hours = WorkHours::default();
        // Thursday.
        assert_eq!(
            first_day(utc("2026-12-24T16:00:00Z"), tz, &hours),
            d(12, 24)
        );
        assert_eq!(
            first_day(utc("2026-12-24T17:30:00Z"), tz, &hours),
            d(12, 25)
        );
        // Friday evening goes on to Monday; so does the weekend.
        assert_eq!(
            first_day(utc("2026-12-25T18:00:00Z"), tz, &hours),
            d(12, 28)
        );
        assert_eq!(
            first_day(utc("2026-12-26T10:00:00Z"), tz, &hours),
            d(12, 28)
        );
        // Before the hours start, today is still the day.
        assert_eq!(
            first_day(utc("2026-12-24T05:00:00Z"), tz, &hours),
            d(12, 24)
        );
    }

    #[test]
    fn free_by_day_skips_days_without_time() {
        let tz = chrono_tz::UTC;
        let days = free_by_day(
            &[],
            d(12, 25),
            d(12, 29),
            &WorkHours::default(),
            tz,
            utc("2026-12-24T00:00:00Z"),
            30,
        );
        let dates: Vec<_> = days.iter().map(|(day, _)| *day).collect();
        assert_eq!(dates, [d(12, 25), d(12, 28), d(12, 29)]);
    }
}
