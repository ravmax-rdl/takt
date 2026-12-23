//! Starts an old daily or weekly series close to the range asked for.
//!
//! `rrule` steps through a rule from its first occurrence, so a standup that
//! began in 2015 costs thousands of steps on every read of this week. A daily
//! or weekly rule without a count is the same rule when its start moves on by
//! whole periods, and then only the steps near the range are left.

use chrono::{
    DateTime, LocalResult, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, TimeZone, Utc,
};
use chrono_tz::Tz;

use crate::{Master, When};

/// Days between the starts of two periods of the rule, when moving the start
/// by that many days changes nothing but where the rule begins.
fn period_days(recurrence: &[String]) -> Option<i64> {
    let mut period = None;
    for line in recurrence {
        let (head, value) = line.trim().split_once(':')?;
        let name = head.split(';').next().unwrap_or_default().trim();
        if name.eq_ignore_ascii_case("EXDATE") || name.eq_ignore_ascii_case("RDATE") {
            // Dates of their own, wherever the rule starts.
            continue;
        }
        if !name.eq_ignore_ascii_case("RRULE") || period.is_some() {
            return None;
        }
        let (mut days, mut interval) = (None, 1);
        for part in value.split(';').filter(|part| !part.is_empty()) {
            let (key, value) = part.split_once('=')?;
            match key.trim().to_ascii_uppercase().as_str() {
                "FREQ" if value.eq_ignore_ascii_case("DAILY") => days = Some(1),
                "FREQ" if value.eq_ignore_ascii_case("WEEKLY") => days = Some(7),
                "INTERVAL" => interval = value.parse::<u16>().ok().filter(|n| *n > 0)?.into(),
                // A weekday filter, the first day of a week, and an end do not
                // depend on the start. A count does, and so may the rest.
                "BYDAY" | "WKST" | "UNTIL" => {}
                _ => return None,
            }
        }
        period = Some(days? * interval);
    }
    period
}

/// The series as if it had begun shortly before `after`, or `None` when that
/// is not known to give the same occurrences from there on.
pub(crate) fn begin_near(master: &Master, after: DateTime<Utc>) -> Option<Master> {
    let period = period_days(&master.recurrence)?;
    // Two days more than the zones and a DST change can shift things.
    let gap = (after - master.start.as_utc()).num_days() - 2;
    let mut periods = gap.div_euclid(period);
    // Below this, stepping there costs less than working it out.
    if periods < 8 {
        return None;
    }
    let length = master.end.as_utc() - master.start.as_utc();
    let start = match master.start {
        When::Date(first) => When::Date(first + TimeDelta::days(periods * period)),
        When::At(first) => {
            let local = first.with_timezone(&master.tz).naive_local();
            // The wall-clock time repeats, not the instant. A day where it is
            // skipped, repeated or has no plain midnight is a bad place to
            // begin, so go back to one where it is not.
            let at = (0..8).find_map(|_| {
                let at = plain_time(local + TimeDelta::days(periods * period), master.tz);
                periods -= 1;
                at
            })?;
            When::At(at)
        }
    };
    let end = match start {
        When::Date(d) => When::Date(d + TimeDelta::days(length.num_days())),
        When::At(t) => When::At(t + length),
    };
    Some(Master {
        start,
        end,
        ..master.clone()
    })
}

/// The instant of a local time that exists once, on a day whose midnight does.
fn plain_time(local: NaiveDateTime, tz: Tz) -> Option<DateTime<Utc>> {
    let once = |local: NaiveDateTime| match tz.from_local_datetime(&local) {
        LocalResult::Single(t) => Some(t.with_timezone(&Utc)),
        _ => None,
    };
    let midnight: NaiveDate = local.date();
    once(midnight.and_time(NaiveTime::MIN))?;
    once(local)
}

#[cfg(test)]
mod tests {
    use chrono::{NaiveDate, TimeDelta, TimeZone, Utc};
    use chrono_tz::Tz;
    use proptest::prelude::*;

    use super::{begin_near, period_days};
    use crate::{Master, Range, When, expand, expand_from_start};

    fn lines(rule: &str) -> Vec<String> {
        vec![rule.to_owned()]
    }

    #[test]
    fn only_rules_that_do_not_depend_on_their_start_are_moved() {
        for (rule, period) in [
            ("RRULE:FREQ=DAILY", Some(1)),
            ("RRULE:FREQ=DAILY;INTERVAL=3;UNTIL=20300101", Some(3)),
            ("RRULE:FREQ=WEEKLY;BYDAY=MO,WE;WKST=SU;INTERVAL=2", Some(14)),
            ("rrule:freq=weekly", Some(7)),
            ("RRULE:FREQ=WEEKLY;COUNT=10", None),
            ("RRULE:FREQ=MONTHLY", None),
            ("RRULE:FREQ=DAILY;BYMONTH=2", None),
            ("RRULE:FREQ=WEEKLY;BYDAY=MO;BYSETPOS=1", None),
            ("RRULE:FREQ=DAILY;INTERVAL=0", None),
            ("EXRULE:FREQ=DAILY", None),
            ("nonsense", None),
        ] {
            assert_eq!(period_days(&lines(rule)), period, "{rule}");
        }
        let two = [lines("RRULE:FREQ=DAILY"), lines("RRULE:FREQ=WEEKLY")].concat();
        assert_eq!(period_days(&two), None);
        let skipping = [lines("RRULE:FREQ=DAILY"), lines("EXDATE:20260101T090000Z")].concat();
        assert_eq!(period_days(&skipping), Some(1));
    }

    #[test]
    fn a_recent_series_is_left_alone() {
        let start = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let master = Master {
            id: "m".into(),
            start: When::At(start),
            end: When::At(start + TimeDelta::hours(1)),
            tz: Tz::UTC,
            recurrence: lines("RRULE:FREQ=WEEKLY"),
        };
        assert_eq!(begin_near(&master, start + TimeDelta::days(30)), None);
        let moved = begin_near(&master, start + TimeDelta::days(3650)).unwrap();
        assert!(moved.start.as_utc() < start + TimeDelta::days(3650));
        assert!(moved.start.as_utc() > start + TimeDelta::days(3600));
    }

    const ZONES: [Tz; 6] = [
        Tz::UTC,
        Tz::Europe__Berlin,
        Tz::America__New_York,
        Tz::Asia__Colombo,
        Tz::Australia__Lord_Howe,
        // Its clocks change at midnight.
        Tz::America__Santiago,
    ];

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(600))]

        /// The whole claim: the same occurrences as stepping from the start.
        #[test]
        fn a_series_begun_later_gives_the_same_occurrences(
            daily in any::<bool>(),
            interval in 1u32..6,
            by_day in prop::sample::subsequence(vec!["MO", "TU", "WE", "TH", "FR", "SA", "SU"], 0..5),
            week_start in prop::option::of(prop::sample::select(vec!["MO", "SU", "SA"])),
            until in prop::option::of(0i64..4500),
            skipped in prop::collection::vec(0i64..3000, 0..4),
            start_day in 0i64..2500,
            minute in 0i64..1440,
            length in 0i64..3000,
            offset in 0i64..4000,
            days in 1i64..60,
            zone in prop::sample::select(ZONES.to_vec()),
            all_day in any::<bool>(),
        ) {
            let day = NaiveDate::from_ymd_opt(2014, 1, 1).unwrap() + TimeDelta::days(start_day);
            let midnight = day.and_hms_opt(0, 0, 0).unwrap().and_utc();
            let (start, end) = if all_day {
                (When::Date(day), When::Date(day + TimeDelta::days(length / 1440 + 1)))
            } else {
                let at = midnight + TimeDelta::minutes(minute);
                (When::At(at), When::At(at + TimeDelta::minutes(length)))
            };
            let mut rule = format!(
                "RRULE:FREQ={};INTERVAL={interval}",
                if daily { "DAILY" } else { "WEEKLY" }
            );
            if !by_day.is_empty() {
                rule.push_str(&format!(";BYDAY={}", by_day.join(",")));
            }
            if let Some(week_start) = week_start {
                rule.push_str(&format!(";WKST={week_start}"));
            }
            if let Some(until) = until {
                let last = day + TimeDelta::days(until);
                rule.push_str(&format!(";UNTIL={}", last.format("%Y%m%d")));
            }
            let mut recurrence = vec![rule];
            if !skipped.is_empty() {
                let dates: Vec<String> = skipped
                    .iter()
                    .map(|n| {
                        let at = start.as_utc() + TimeDelta::days(*n);
                        if all_day {
                            at.format("%Y%m%d").to_string()
                        } else {
                            at.format("%Y%m%dT%H%M%SZ").to_string()
                        }
                    })
                    .collect();
                let kind = if all_day { "EXDATE;VALUE=DATE" } else { "EXDATE" };
                recurrence.push(format!("{kind}:{}", dates.join(",")));
            }
            let master = Master { id: "m".into(), start, end, tz: zone, recurrence };
            let from = midnight + TimeDelta::days(offset);
            let range = Range { start: from, end: from + TimeDelta::days(days) };
            prop_assert_eq!(
                expand(&master, &[], &range),
                expand_from_start(&master, &[], &range)
            );
        }
    }
}
