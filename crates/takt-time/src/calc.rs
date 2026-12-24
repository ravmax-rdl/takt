//! What can be worked out from entries alone: how long, on which day,
//! rounded, next to a plan. Pure: no database and no clock.
//!
//! Days are the display zone's. A day is not always 24 hours long, so
//! lengths are real elapsed time, clipped to the day's own start and end.

use std::collections::BTreeMap;

use chrono::{DateTime, NaiveDate, NaiveTime, TimeDelta, TimeZone as _, Timelike as _, Utc};
use chrono_tz::Tz;

use crate::entry::Entry;

/// Minutes in the grid's day: the grid draws wall-clock hours.
pub const DAY_MINUTES: u32 = 24 * 60;

/// The instant a local date begins. When local midnight does not exist (a
/// jump at 00:00), the first time that day that does.
pub fn day_start(date: NaiveDate, tz: Tz) -> DateTime<Utc> {
    let midnight = date.and_time(NaiveTime::MIN);
    (0..=12)
        .map(|quarter| midnight + TimeDelta::minutes(15 * quarter))
        .find_map(|local| tz.from_local_datetime(&local).earliest())
        .map_or_else(|| midnight.and_utc(), |t| t.with_timezone(&Utc))
}

/// A stretch of time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
}

impl Span {
    pub fn new(start: DateTime<Utc>, end: DateTime<Utc>) -> Self {
        Self { start, end }
    }

    pub fn of(entry: &Entry, now: DateTime<Utc>) -> Self {
        Self::new(entry.start, entry.end_or(now))
    }

    pub fn seconds(&self) -> i64 {
        (self.end - self.start).num_seconds().max(0)
    }

    pub fn overlap(&self, other: &Span) -> i64 {
        Span::new(self.start.max(other.start), self.end.min(other.end)).seconds()
    }
}

/// The part of an entry that is on one day, in the grid's minutes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Piece {
    pub entry: i64,
    /// Wall-clock minutes from midnight.
    pub start: u32,
    pub end: u32,
    /// The entry began on an earlier day.
    pub continues_before: bool,
    /// The entry goes on past this day, or is still running.
    pub continues_after: bool,
}

/// The pieces of `entries` that fall on `date`, in the order of the entries.
/// An entry over midnight has one on each day.
pub fn pieces_on(entries: &[Entry], date: NaiveDate, tz: Tz, now: DateTime<Utc>) -> Vec<Piece> {
    let (from, to) = (
        day_start(date, tz),
        day_start(date + TimeDelta::days(1), tz),
    );
    let midnight = date.and_time(NaiveTime::MIN);
    let minute = |t: DateTime<Utc>| {
        let local = t.with_timezone(&tz).naive_local();
        (local - midnight)
            .num_minutes()
            .clamp(0, i64::from(DAY_MINUTES)) as u32
    };
    entries
        .iter()
        .filter_map(|entry| {
            let span = Span::of(entry, now);
            // An entry that has not lasted a second still shows, as a mark.
            let touches = span.start < to && (span.end > from || span.start >= from);
            if !touches {
                return None;
            }
            let (start, end) = (span.start.max(from), span.end.min(to));
            Some(Piece {
                entry: entry.id,
                start: minute(start),
                end: if span.end >= to {
                    DAY_MINUTES
                } else {
                    minute(end)
                },
                continues_before: span.start < from,
                continues_after: entry.is_running() || span.end >= to,
            })
        })
        .collect()
}

/// Seconds of `entry` inside `from..to`.
pub fn seconds_within(
    entry: &Entry,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    now: DateTime<Utc>,
) -> i64 {
    Span::of(entry, now).overlap(&Span::new(from, to))
}

/// Tracked seconds on each of the days `from..to`. An entry over midnight
/// counts on both days, for the time it has on each.
pub fn totals_by_day(
    entries: &[Entry],
    from: NaiveDate,
    to: NaiveDate,
    tz: Tz,
    now: DateTime<Utc>,
) -> Vec<(NaiveDate, i64)> {
    let mut days = Vec::new();
    let mut day = from;
    while day < to {
        let (start, end) = (day_start(day, tz), day_start(day + TimeDelta::days(1), tz));
        let seconds = entries
            .iter()
            .map(|entry| seconds_within(entry, start, end, now))
            .sum();
        days.push((day, seconds));
        day += TimeDelta::days(1);
    }
    days
}

/// What the entries add up to inside `from..to`.
pub fn total(entries: &[Entry], from: DateTime<Utc>, to: DateTime<Utc>, now: DateTime<Utc>) -> i64 {
    entries
        .iter()
        .map(|entry| seconds_within(entry, from, to, now))
        .sum()
}

/// Seconds for each title inside `from..to`, the most first. Titles that
/// differ only in capitals are one, spelled as the first of them is.
pub fn totals_by_title(
    entries: &[Entry],
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Vec<(String, i64)> {
    let mut totals: Vec<(String, i64)> = Vec::new();
    for entry in entries {
        let seconds = seconds_within(entry, from, to, now);
        if seconds == 0 {
            continue;
        }
        let known = totals
            .iter_mut()
            .find(|(title, _)| title.to_lowercase() == entry.title.to_lowercase());
        match known {
            Some((_, sum)) => *sum += seconds,
            None => totals.push((entry.title.clone(), seconds)),
        }
    }
    totals.sort_by_key(|(title, seconds)| (std::cmp::Reverse(*seconds), title.clone()));
    totals
}

/// A calendar and the seconds tracked for it. `None` is time without one.
pub type CalendarKey = Option<(String, String)>;

/// Seconds for each calendar inside `from..to`, the most first, with time
/// that has no calendar last.
pub fn totals_by_calendar(
    entries: &[Entry],
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Vec<(CalendarKey, i64)> {
    let mut sums: BTreeMap<CalendarKey, i64> = BTreeMap::new();
    for entry in entries {
        let seconds = seconds_within(entry, from, to, now);
        if seconds > 0 {
            let key = entry
                .calendar()
                .map(|(account, calendar)| (account.to_owned(), calendar.to_owned()));
            *sums.entry(key).or_default() += seconds;
        }
    }
    let mut totals: Vec<_> = sums.into_iter().collect();
    totals.sort_by_key(|(key, seconds)| (key.is_none(), std::cmp::Reverse(*seconds), key.clone()));
    totals
}

/// An instant moved to the nearest multiple of `minutes` on the zone's
/// wall clock, so that rounding to 15 minutes lands on :00, :15, :30 and
/// :45 wherever the zone's offset is not a whole hour.
fn round_instant(t: DateTime<Utc>, minutes: u32, tz: Tz) -> DateTime<Utc> {
    let step = i64::from(minutes) * 60;
    let local = t.with_timezone(&tz).naive_local();
    let seconds = i64::from(local.time().num_seconds_from_midnight());
    let rounded = (seconds + step / 2) / step * step;
    // The distance on the wall clock, applied to the instant itself: a time
    // in the repeated hour of a clock going back stays in the pass it was in.
    DateTime::from_timestamp(t.timestamp() + (rounded - seconds), 0).unwrap_or(t)
}

/// An entry's times as they go into a calendar: both moved to the nearest
/// `minutes`. Never to no length at all: an entry that rounds to nothing
/// gets one step. `0` keeps the times exact.
pub fn round_span(
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    minutes: u32,
    tz: Tz,
) -> (DateTime<Utc>, DateTime<Utc>) {
    if minutes == 0 {
        return (start, end.max(start + TimeDelta::minutes(1)));
    }
    let (rounded_start, rounded_end) = (
        round_instant(start, minutes, tz),
        round_instant(end, minutes, tz),
    );
    if rounded_end <= rounded_start {
        (
            rounded_start,
            rounded_start + TimeDelta::minutes(i64::from(minutes)),
        )
    } else {
        (rounded_start, rounded_end)
    }
}

/// How much of the time in `plan` was tracked, and how much of the tracked
/// time was planned. Overlapping spans in either list count once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Coverage {
    pub planned: i64,
    pub tracked: i64,
    /// Seconds that are in both.
    pub both: i64,
}

/// Spans merged: sorted, with the ones that touch or overlap joined.
fn merged(spans: &[Span]) -> Vec<Span> {
    let mut spans: Vec<Span> = spans.iter().copied().filter(|s| s.end > s.start).collect();
    spans.sort_by_key(|s| (s.start, s.end));
    let mut merged: Vec<Span> = Vec::new();
    for span in spans {
        match merged.last_mut() {
            Some(last) if span.start <= last.end => last.end = last.end.max(span.end),
            _ => merged.push(span),
        }
    }
    merged
}

pub fn coverage(plan: &[Span], tracked: &[Span]) -> Coverage {
    let (plan, tracked) = (merged(plan), merged(tracked));
    let mut both = 0;
    let (mut a, mut b) = (0, 0);
    while a < plan.len() && b < tracked.len() {
        both += plan[a].overlap(&tracked[b]);
        if plan[a].end <= tracked[b].end {
            a += 1;
        } else {
            b += 1;
        }
    }
    Coverage {
        planned: plan.iter().map(Span::seconds).sum(),
        tracked: tracked.iter().map(Span::seconds).sum(),
        both,
    }
}

/// Which of the planned spans have less than a minute of tracked time
/// inside them, as positions in `plan`. Spans that end after `now` are not
/// asked about: they have not happened yet.
pub fn untracked(plan: &[Span], tracked: &[Span], now: DateTime<Utc>) -> Vec<usize> {
    let tracked = merged(tracked);
    plan.iter()
        .enumerate()
        .filter(|(_, span)| span.end <= now && span.end > span.start)
        .filter(|(_, span)| tracked.iter().map(|t| t.overlap(span)).sum::<i64>() < 60)
        .map(|(ix, _)| ix)
        .collect()
}

/// Where each of `spans` (wall-clock minutes) goes among the ones it
/// overlaps: its column, and how many columns its cluster has. In input
/// order. Spans that only touch do not share.
pub fn columns(spans: &[(u32, u32)]) -> Vec<(usize, usize)> {
    let mut order: Vec<usize> = (0..spans.len()).collect();
    order.sort_by_key(|&i| (spans[i].0, std::cmp::Reverse(spans[i].1), i));
    let mut slots = vec![(0, 1); spans.len()];
    // The cluster being built: its members, and where each column is free.
    let mut cluster: Vec<usize> = Vec::new();
    let mut free_at: Vec<u32> = Vec::new();
    let mut cluster_end = 0;
    let close = |cluster: &mut Vec<usize>, width: usize, slots: &mut Vec<(usize, usize)>| {
        for &i in cluster.iter() {
            slots[i].1 = width;
        }
        cluster.clear();
    };
    for i in order {
        let (start, end) = spans[i];
        if !cluster.is_empty() && start >= cluster_end {
            close(&mut cluster, free_at.len(), &mut slots);
            free_at.clear();
        }
        let column = free_at.iter().position(|&free| free <= start);
        let column = match column {
            Some(column) => {
                free_at[column] = end;
                column
            }
            None => {
                free_at.push(end);
                free_at.len() - 1
            }
        };
        slots[i].0 = column;
        cluster_end = if cluster.is_empty() {
            end
        } else {
            cluster_end.max(end)
        };
        cluster.push(i);
    }
    close(&mut cluster, free_at.len(), &mut slots);
    slots
}

/// "0:42:10": hours, then minutes and seconds with two digits.
pub fn format_clock(seconds: i64) -> String {
    let seconds = seconds.max(0);
    format!(
        "{}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

/// When takt was last seen running, if the timer has been without an owner
/// for longer than `grace`: the moment the running entry could still be
/// trusted to go on. `None` when it can be left as it is.
pub fn stale_since(
    running: &Entry,
    last_seen: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
    grace: TimeDelta,
) -> Option<DateTime<Utc>> {
    // Not seen since it began, or never: the start is the last moment it is
    // known to have run.
    let seen = last_seen.map_or(running.start, |seen| seen.max(running.start));
    (now - seen > grace).then_some(seen)
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::entry::{Entry, Origin};

    fn utc(d: u32, h: u32, m: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, d, h, m, 0).unwrap()
    }

    fn entry(id: i64, title: &str, start: DateTime<Utc>, end: Option<DateTime<Utc>>) -> Entry {
        Entry {
            id,
            title: title.into(),
            start,
            end,
            account_id: None,
            calendar_id: None,
            color: None,
            from: Origin::Free,
            added: None,
            note: String::new(),
        }
    }

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, d).unwrap()
    }

    #[test]
    fn an_entry_over_midnight_counts_on_both_days() {
        let tz = chrono_tz::UTC;
        let late = entry(1, "Deploy", utc(21, 23, 0), Some(utc(22, 1, 30)));
        let totals = totals_by_day(
            std::slice::from_ref(&late),
            day(21),
            day(23),
            tz,
            utc(23, 0, 0),
        );
        assert_eq!(totals, [(day(21), 3600), (day(22), 5400)]);

        let on_21 = pieces_on(std::slice::from_ref(&late), day(21), tz, utc(23, 0, 0));
        assert_eq!(on_21.len(), 1);
        assert_eq!((on_21[0].start, on_21[0].end), (23 * 60, DAY_MINUTES));
        assert!(on_21[0].continues_after && !on_21[0].continues_before);
        let on_22 = pieces_on(&[late], day(22), tz, utc(23, 0, 0));
        assert_eq!((on_22[0].start, on_22[0].end), (0, 90));
        assert!(on_22[0].continues_before && !on_22[0].continues_after);
    }

    #[test]
    fn days_are_the_display_zones() {
        // 23:30 UTC on the 21st is 00:30 on the 22nd in Berlin.
        let berlin = chrono_tz::Europe::Berlin;
        let e = entry(1, "A", utc(21, 23, 30), Some(utc(22, 0, 30)));
        let on_22 = pieces_on(std::slice::from_ref(&e), day(22), berlin, utc(23, 0, 0));
        assert_eq!((on_22[0].start, on_22[0].end), (30, 90));
        assert!(pieces_on(&[e], day(21), berlin, utc(23, 0, 0)).is_empty());
    }

    #[test]
    fn a_day_with_a_changed_clock_has_its_real_length() {
        // Berlin: the clocks went forward on 2026-03-29 (23 hours long) and
        // back on 2026-10-25 (25 hours).
        let berlin = chrono_tz::Europe::Berlin;
        let spring = NaiveDate::from_ymd_opt(2026, 3, 29).unwrap();
        let (from, to) = (
            day_start(spring, berlin),
            day_start(spring + TimeDelta::days(1), berlin),
        );
        assert_eq!((to - from).num_hours(), 23);
        // An entry across the whole day counts 23 hours, not 24.
        let all_day = entry(
            1,
            "Travel",
            from - TimeDelta::hours(2),
            Some(to + TimeDelta::hours(2)),
        );
        let totals = totals_by_day(
            std::slice::from_ref(&all_day),
            spring,
            spring + TimeDelta::days(1),
            berlin,
            to,
        );
        assert_eq!(totals[0].1, 23 * 3600);
        let autumn = NaiveDate::from_ymd_opt(2026, 10, 25).unwrap();
        let totals = totals_by_day(&[all_day], autumn, autumn + TimeDelta::days(1), berlin, to);
        assert!(totals[0].1 <= 25 * 3600);
        // Wall-clock minutes: an entry at 03:30 local after the jump is at
        // minute 210, though only two and a half hours have passed.
        let after = entry(
            2,
            "B",
            berlin
                .with_ymd_and_hms(2026, 3, 29, 3, 30, 0)
                .unwrap()
                .with_timezone(&Utc),
            Some(
                berlin
                    .with_ymd_and_hms(2026, 3, 29, 4, 0, 0)
                    .unwrap()
                    .with_timezone(&Utc),
            ),
        );
        let pieces = pieces_on(&[after], spring, berlin, to);
        assert_eq!((pieces[0].start, pieces[0].end), (210, 240));
    }

    #[test]
    fn a_running_entry_counts_up_to_now() {
        let e = entry(1, "Now", utc(21, 9, 0), None);
        let totals = totals_by_day(
            std::slice::from_ref(&e),
            day(21),
            day(22),
            chrono_tz::UTC,
            utc(21, 9, 42),
        );
        assert_eq!(totals[0].1, 42 * 60);
        let pieces = pieces_on(&[e], day(21), chrono_tz::UTC, utc(21, 9, 42));
        assert_eq!((pieces[0].start, pieces[0].end), (540, 582));
        assert!(pieces[0].continues_after, "it is still going");
    }

    #[test]
    fn totals_by_title_ignore_capitals_and_sort() {
        let entries = [
            entry(1, "Write", utc(21, 9, 0), Some(utc(21, 10, 0))),
            entry(2, "Email", utc(21, 10, 0), Some(utc(21, 10, 20))),
            entry(3, "write", utc(21, 11, 0), Some(utc(21, 11, 30))),
            // Outside the range.
            entry(4, "Other", utc(22, 9, 0), Some(utc(22, 10, 0))),
        ];
        let totals = totals_by_title(&entries, utc(21, 0, 0), utc(22, 0, 0), utc(23, 0, 0));
        assert_eq!(
            totals,
            [("Write".to_owned(), 5400), ("Email".to_owned(), 1200)]
        );
    }

    #[test]
    fn totals_by_calendar_put_time_without_one_last() {
        let mut work = entry(1, "A", utc(21, 9, 0), Some(utc(21, 10, 0)));
        work.account_id = Some("acc".into());
        work.calendar_id = Some("work".into());
        let none = entry(2, "B", utc(21, 10, 0), Some(utc(21, 14, 0)));
        let mut home = entry(3, "C", utc(21, 14, 0), Some(utc(21, 14, 30)));
        home.account_id = Some("acc".into());
        home.calendar_id = Some("home".into());
        let totals = totals_by_calendar(
            &[work, none, home],
            utc(21, 0, 0),
            utc(22, 0, 0),
            utc(23, 0, 0),
        );
        assert_eq!(
            totals,
            [
                (Some(("acc".to_owned(), "work".to_owned())), 3600),
                (Some(("acc".to_owned(), "home".to_owned())), 1800),
                (None, 4 * 3600),
            ]
        );
    }

    #[test]
    fn rounding_goes_to_the_nearest_step_and_never_to_nothing() {
        let utc_zone = chrono_tz::UTC;
        let (s, e) = round_span(utc(21, 9, 2), utc(21, 9, 58), 5, utc_zone);
        assert_eq!((s, e), (utc(21, 9, 0), utc(21, 10, 0)));
        let (s, e) = round_span(utc(21, 9, 3), utc(21, 9, 28), 5, utc_zone);
        assert_eq!((s, e), (utc(21, 9, 5), utc(21, 9, 30)));
        // A minute of work is not nothing.
        let (s, e) = round_span(utc(21, 9, 1), utc(21, 9, 2), 5, utc_zone);
        assert_eq!((s, e), (utc(21, 9, 0), utc(21, 9, 5)));
        let (s, e) = round_span(utc(21, 9, 1), utc(21, 9, 2), 15, utc_zone);
        assert_eq!(e - s, TimeDelta::minutes(15));
        // Exact stays exact, but not empty.
        let (s, e) = round_span(utc(21, 9, 1), utc(21, 9, 1), 0, utc_zone);
        assert_eq!((s, e), (utc(21, 9, 1), utc(21, 9, 2)));
        let (s, e) = round_span(utc(21, 9, 1), utc(21, 9, 17), 0, utc_zone);
        assert_eq!((s, e), (utc(21, 9, 1), utc(21, 9, 17)));
    }

    #[test]
    fn rounding_follows_the_wall_clock_of_an_odd_zone() {
        // India is five and a half hours ahead: 09:00 UTC is 14:30 there, and
        // rounding to 30 minutes must keep it, not move it to :00 UTC-wise.
        let kolkata = chrono_tz::Asia::Kolkata;
        let (s, e) = round_span(utc(21, 9, 4), utc(21, 9, 56), 30, kolkata);
        assert_eq!((s, e), (utc(21, 9, 0), utc(21, 10, 0)));
        let (s, _) = round_span(utc(21, 9, 14), utc(21, 10, 0), 15, kolkata);
        assert_eq!(s, utc(21, 9, 15));
        // Nepal, +5:45: the quarter hour is at :15 of local time.
        let kathmandu = chrono_tz::Asia::Kathmandu;
        let (s, _) = round_span(utc(21, 9, 14), utc(21, 10, 0), 15, kathmandu);
        assert_eq!(s, utc(21, 9, 15));
    }

    #[test]
    fn rounding_on_a_day_the_clocks_change_stays_on_the_wall_clock() {
        let berlin = chrono_tz::Europe::Berlin;
        let at = |h, m| {
            berlin
                .with_ymd_and_hms(2026, 3, 29, h, m, 0)
                .unwrap()
                .with_timezone(&Utc)
        };
        let (s, e) = round_span(at(3, 2), at(3, 58), 15, berlin);
        assert_eq!((s, e), (at(3, 0), at(4, 0)));
    }

    #[test]
    fn coverage_counts_overlapping_spans_once() {
        let span = |a, b| Span::new(utc(21, a, 0), utc(21, b, 0));
        // Two planned events overlap; one tracked entry covers part of both.
        let plan = [span(9, 11), span(10, 12)];
        let tracked = [span(10, 14)];
        let c = coverage(&plan, &tracked);
        assert_eq!(
            c,
            Coverage {
                planned: 3 * 3600,
                tracked: 4 * 3600,
                both: 2 * 3600
            }
        );
        assert_eq!(coverage(&[], &tracked).both, 0);
    }

    #[test]
    fn untracked_lists_past_events_without_tracked_time() {
        let span = |a, b| Span::new(utc(21, a, 0), utc(21, b, 0));
        let plan = [span(9, 10), span(11, 12), span(13, 14), span(16, 17)];
        let tracked = [
            span(9, 10),
            Span::new(utc(21, 11, 0), utc(21, 11, 0) + TimeDelta::seconds(30)),
        ];
        let now = utc(21, 15, 0);
        // 9-10 was tracked; 11-12 had thirty seconds, which is none; 13-14 is
        // untracked; 16-17 has not happened.
        assert_eq!(untracked(&plan, &tracked, now), [1, 2]);
    }

    #[test]
    fn overlapping_blocks_share_columns_in_their_cluster() {
        assert_eq!(columns(&[]), []);
        assert_eq!(columns(&[(0, 60)]), [(0, 1)]);
        // Touching is not overlapping.
        assert_eq!(columns(&[(0, 60), (60, 120)]), [(0, 1), (0, 1)]);
        // Two overlap; a later one stands alone.
        assert_eq!(
            columns(&[(0, 90), (60, 120), (300, 360)]),
            [(0, 2), (1, 2), (0, 1)]
        );
        // The third fits under the first once it is over.
        assert_eq!(
            columns(&[(0, 60), (30, 150), (60, 120)]),
            [(0, 2), (1, 2), (0, 2)]
        );
    }

    #[test]
    fn the_clock_has_hours_without_padding() {
        assert_eq!(format_clock(0), "0:00:00");
        assert_eq!(format_clock(42 * 60 + 10), "0:42:10");
        assert_eq!(format_clock(3600 * 12 + 61), "12:01:01");
        assert_eq!(format_clock(-5), "0:00:00");
    }

    #[test]
    fn a_running_entry_is_stale_only_after_a_long_silence() {
        let e = entry(1, "A", utc(21, 9, 0), None);
        let grace = TimeDelta::minutes(3);
        assert_eq!(
            stale_since(&e, Some(utc(21, 12, 0)), utc(21, 12, 2), grace),
            None
        );
        assert_eq!(
            stale_since(&e, Some(utc(21, 12, 0)), utc(21, 14, 0), grace),
            Some(utc(21, 12, 0))
        );
        // Never seen, or last seen before it began: it is known to have run
        // since its start, and not after.
        assert_eq!(
            stale_since(&e, None, utc(21, 14, 0), grace),
            Some(utc(21, 9, 0))
        );
        assert_eq!(
            stale_since(&e, Some(utc(20, 8, 0)), utc(21, 19, 0), grace),
            Some(utc(21, 9, 0))
        );
        assert_eq!(stale_since(&e, None, utc(21, 9, 2), grace), None);
    }
}
