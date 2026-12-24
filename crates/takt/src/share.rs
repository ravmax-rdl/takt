//! Free time as words to paste into a message. Pure: no GPUI types.
//!
//! ```text
//! Thu 24 Dec  10:00–11:30, 14:00–16:00
//! Mon 28 Dec  09:00–12:00
//! (times in GMT+5:30)
//! ```
//!
//! Slots are cleaned first: joined where they touch or overlap, and the ones
//! shorter than the minimum dropped. A slot that crosses midnight is written
//! as one on each day. With a second zone every range also says what it is
//! there, in brackets. Bullets give each slot a line of its own.

use chrono::{NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, Utc};
use chrono_tz::Tz;

use crate::entry::format_time;
use crate::free::{Span, WorkHours, merge};
use crate::view::zone_label;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Style {
    /// One line a day.
    #[default]
    Plain,
    /// One line a slot, each with a bullet.
    Bullets,
}

/// How the text is written.
#[derive(Debug, Clone, Copy)]
pub struct Format {
    pub tz: Tz,
    pub second: Option<Tz>,
    pub style: Style,
    pub use_24h: bool,
}

/// Slots joined and the short ones dropped.
pub fn clean(slots: &[Span], min_minutes: u32) -> Vec<Span> {
    merge(slots.to_vec())
        .into_iter()
        .filter(|slot| slot.minutes() >= i64::from(min_minutes))
        .collect()
}

/// The zones to offer as a second one, the configured one first, and never
/// the main zone itself.
pub fn zone_choices(main: Tz, configured: Option<Tz>) -> Vec<Tz> {
    const COMMON: [Tz; 6] = [
        Tz::UTC,
        Tz::Europe__London,
        Tz::Europe__Berlin,
        Tz::America__New_York,
        Tz::America__Los_Angeles,
        Tz::Asia__Tokyo,
    ];
    let mut zones: Vec<Tz> = configured.into_iter().collect();
    for zone in COMMON {
        if !zones.contains(&zone) {
            zones.push(zone);
        }
    }
    zones.retain(|zone| *zone != main);
    zones
}

/// A zone by its city: "New York", "UTC".
pub fn zone_name(tz: Tz) -> String {
    tz.name()
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .replace('_', " ")
}

/// The first `count` working days from `first` on.
pub fn working_days(first: NaiveDate, hours: &WorkHours, count: usize) -> Vec<NaiveDate> {
    let mut days = Vec::new();
    let mut day = first;
    // A week with no working day would never end.
    for _ in 0..(7 * count.max(1) + 7) {
        if days.len() == count {
            break;
        }
        if hours.works_on(day) {
            days.push(day);
        }
        day += TimeDelta::days(1);
    }
    days
}

/// A slot cut at midnight into what lies on each day, as wall-clock times.
fn by_day(slot: &Span, tz: Tz) -> Vec<(NaiveDate, NaiveTime, NaiveTime, Span)> {
    let (start, end) = slot.local(tz);
    let mut pieces = Vec::new();
    let mut from = start;
    while from < end {
        let midnight = from.date().and_time(NaiveTime::MIN) + TimeDelta::days(1);
        let to = end.min(midnight);
        let end_time = if to == midnight {
            // 24:00 is written as the last minute of the day.
            NaiveTime::from_hms_opt(23, 59, 0).unwrap_or_default()
        } else {
            to.time()
        };
        let instant = |t: NaiveDateTime, fallback| {
            t.and_local_timezone(tz)
                .earliest()
                .map_or(fallback, |t| t.with_timezone(&Utc))
        };
        pieces.push((
            from.date(),
            from.time(),
            end_time,
            Span::new(instant(from, slot.start), instant(to, slot.end)),
        ));
        from = to;
    }
    pieces
}

fn range(from: NaiveTime, to: NaiveTime, use_24h: bool) -> String {
    format!(
        "{}–{}",
        format_time(from, use_24h),
        format_time(to, use_24h)
    )
}

/// The slot as it is in the second zone, in brackets.
fn second_text(piece: &Span, date: NaiveDate, format: &Format) -> Option<String> {
    let second = format.second?;
    let (start, end) = piece.local(second);
    let day = if start.date() == date {
        String::new()
    } else {
        format!("{} ", start.format("%a %-d %b"))
    };
    Some(format!(
        "({day}{} {})",
        range(start.time(), end.time(), format.use_24h),
        zone_label(second, piece.start)
    ))
}

fn date_text(date: NaiveDate) -> String {
    date.format("%a %-d %b").to_string()
}

/// The text for `slots`, which are used as they are: call [`clean`] first.
/// Empty when there are none.
pub fn text(slots: &[Span], format: &Format) -> String {
    if slots.is_empty() {
        return String::new();
    }
    let mut pieces: Vec<(NaiveDate, String)> = Vec::new();
    for slot in slots {
        for (date, from, to, piece) in by_day(slot, format.tz) {
            let mut written = range(from, to, format.use_24h);
            if let Some(second) = second_text(&piece, date, format) {
                written = format!("{written} {second}");
            }
            pieces.push((date, written));
        }
    }
    pieces.sort_by_key(|(date, _)| *date);
    let mut lines: Vec<String> = Vec::new();
    match format.style {
        Style::Plain => {
            let mut dates: Vec<NaiveDate> = pieces.iter().map(|(d, _)| *d).collect();
            dates.dedup();
            for date in dates {
                let ranges: Vec<&str> = pieces
                    .iter()
                    .filter(|(d, _)| *d == date)
                    .map(|(_, text)| text.as_str())
                    .collect();
                lines.push(format!("{}  {}", date_text(date), ranges.join(", ")));
            }
        }
        Style::Bullets => {
            for (date, written) in &pieces {
                lines.push(format!("• {}, {written}", date_text(*date)));
            }
        }
    }
    let at = slots[0].start;
    lines.push(match format.second {
        Some(second) => format!(
            "(times in {}, and in brackets {})",
            zone_label(format.tz, at),
            zone_label(second, at)
        ),
        None => format!("(times in {})", zone_label(format.tz, at)),
    });
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use chrono::DateTime;

    use super::*;

    fn utc(text: &str) -> DateTime<Utc> {
        text.parse().unwrap()
    }

    fn span(from: &str, to: &str) -> Span {
        Span::new(utc(from), utc(to))
    }

    fn kolkata() -> Tz {
        "Asia/Kolkata".parse().unwrap()
    }

    fn format(style: Style, second: Option<Tz>) -> Format {
        Format {
            tz: kolkata(),
            second,
            style,
            use_24h: true,
        }
    }

    /// 10:00-11:30 and 14:00-16:00 on Thursday 24 December and 09:00-12:00 on
    /// Monday 28 December, in Kolkata.
    fn slots() -> Vec<Span> {
        vec![
            span("2026-12-24T04:30:00Z", "2026-12-24T06:00:00Z"),
            span("2026-12-24T08:30:00Z", "2026-12-24T10:30:00Z"),
            span("2026-12-28T03:30:00Z", "2026-12-28T06:30:00Z"),
        ]
    }

    #[test]
    fn plain_text_has_a_line_a_day() {
        assert_eq!(
            text(&slots(), &format(Style::Plain, None)),
            "Thu 24 Dec  10:00–11:30, 14:00–16:00\nMon 28 Dec  09:00–12:00\n(times in GMT+5:30)"
        );
    }

    #[test]
    fn bullets_have_a_line_a_slot() {
        assert_eq!(
            text(&slots(), &format(Style::Bullets, None)),
            "• Thu 24 Dec, 10:00–11:30\n• Thu 24 Dec, 14:00–16:00\n• Mon 28 Dec, 09:00–12:00\n(times in GMT+5:30)"
        );
    }

    #[test]
    fn a_second_zone_is_written_beside_every_range() {
        let berlin: Tz = "Europe/Berlin".parse().unwrap();
        let written = text(&slots()[..1], &format(Style::Plain, Some(berlin)));
        assert_eq!(
            written,
            "Thu 24 Dec  10:00–11:30 (05:30–07:00 GMT+1)\n(times in GMT+5:30, and in brackets GMT+1)"
        );
        // A zone far away is on another day.
        let la: Tz = "America/Los_Angeles".parse().unwrap();
        let written = text(&slots()[..1], &format(Style::Plain, Some(la)));
        assert!(
            written.contains("(Wed 23 Dec 20:30–22:00 GMT-8)"),
            "{written}"
        );
    }

    #[test]
    fn twelve_hour_times_are_written_the_way_the_calendar_shows_them() {
        let written = text(
            &slots()[..1],
            &Format {
                use_24h: false,
                ..format(Style::Plain, None)
            },
        );
        assert!(
            written.starts_with("Thu 24 Dec  10:00 AM–11:30 AM"),
            "{written}"
        );
    }

    #[test]
    fn nothing_picked_gives_no_text() {
        assert_eq!(text(&[], &format(Style::Plain, None)), "");
    }

    #[test]
    fn slots_are_joined_and_short_ones_dropped() {
        let cleaned = clean(
            &[
                span("2026-12-24T04:30:00Z", "2026-12-24T05:00:00Z"),
                span("2026-12-24T05:00:00Z", "2026-12-24T05:15:00Z"),
                span("2026-12-24T08:30:00Z", "2026-12-24T08:50:00Z"),
            ],
            30,
        );
        assert_eq!(
            cleaned,
            [span("2026-12-24T04:30:00Z", "2026-12-24T05:15:00Z")]
        );
        assert_eq!(clean(&slots(), 120).len(), 2, "the 90 minute one goes");
    }

    #[test]
    fn a_slot_over_midnight_is_written_on_both_days() {
        // 22:00 to 01:00 in Kolkata.
        let late = span("2026-12-24T16:30:00Z", "2026-12-24T19:30:00Z");
        let written = text(&[late], &format(Style::Plain, None));
        assert_eq!(
            written,
            "Thu 24 Dec  22:00–23:59\nFri 25 Dec  00:00–01:00\n(times in GMT+5:30)"
        );
    }

    #[test]
    fn zone_choices_start_with_the_configured_zone_and_skip_the_main_one() {
        let berlin: Tz = "Europe/Berlin".parse().unwrap();
        let choices = zone_choices(kolkata(), Some(berlin));
        assert_eq!(choices[0], berlin);
        assert_eq!(choices.iter().filter(|z| **z == berlin).count(), 1);
        assert!(!choices.contains(&kolkata()));
        assert!(!zone_choices(berlin, None).contains(&berlin));
        assert_eq!(zone_name("America/New_York".parse().unwrap()), "New York");
        assert_eq!(zone_name(Tz::UTC), "UTC");
    }

    #[test]
    fn working_days_skip_the_weekend() {
        let hours = WorkHours::default();
        // Thursday 24 December 2026.
        let first = NaiveDate::from_ymd_opt(2026, 12, 24).unwrap();
        let days: Vec<_> = working_days(first, &hours, 5)
            .iter()
            .map(|d| d.format("%a %d").to_string())
            .collect();
        assert_eq!(days, ["Thu 24", "Fri 25", "Mon 28", "Tue 29", "Wed 30"]);
        assert!(
            working_days(
                first,
                &WorkHours {
                    days: Vec::new(),
                    ..hours
                },
                5
            )
            .is_empty()
        );
    }
}
