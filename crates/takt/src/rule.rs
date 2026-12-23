//! A repeat rule as the editor shows it, and its `RRULE` text. Pure: no GPUI
//! types.

use std::collections::HashMap;

use chrono::{Datelike as _, NaiveDate, NaiveDateTime, TimeDelta, TimeZone as _, Utc, Weekday};
use chrono_tz::Tz;
use serde_json::Value;

use takt_store::When;

use crate::draft::{DraftTime, local_instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

impl Freq {
    fn name(self) -> &'static str {
        match self {
            Freq::Daily => "DAILY",
            Freq::Weekly => "WEEKLY",
            Freq::Monthly => "MONTHLY",
            Freq::Yearly => "YEARLY",
        }
    }
}

/// Which days a rule falls on, relative to the event's start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum On {
    /// The start's weekday (weekly), day of the month (monthly) or date
    /// (yearly). Daily rules always have this.
    Start,
    /// Weekly on these days, in the order the rule lists them: the web
    /// writes its "Every weekday" preset alphabetically (`FR,MO,TH,TU,WE`)
    /// and its custom form in week order. No day twice.
    Weekdays(Vec<Weekday>),
    /// Monthly on the start's weekday, counted from the start of the month:
    /// "the third Tuesday".
    Nth,
    /// Monthly on the last such weekday of the month.
    Last,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Never,
    /// The last day an occurrence can start on.
    Until(NaiveDate),
    Count(u32),
}

/// A rule the web's own editor can show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub freq: Freq,
    /// Every `interval` days, weeks, months or years; at least 1.
    pub interval: u32,
    pub on: On,
    pub end: End,
    /// The `WKST` part, the day the week starts on. The web's custom form
    /// writes it on daily and weekly rules; its presets and its monthly
    /// rules have none (A1).
    pub week_start: Option<Weekday>,
}

/// Whether and how an event repeats.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Repeat {
    None,
    Simple(Rule),
    /// It repeats by a rule takt shows in words but cannot edit.
    Other,
}

const DAYS: [(Weekday, &str); 7] = [
    (Weekday::Mon, "MO"),
    (Weekday::Tue, "TU"),
    (Weekday::Wed, "WE"),
    (Weekday::Thu, "TH"),
    (Weekday::Fri, "FR"),
    (Weekday::Sat, "SA"),
    (Weekday::Sun, "SU"),
];

fn day_code(day: Weekday) -> &'static str {
    DAYS.iter()
        .find(|(d, _)| *d == day)
        .map_or("MO", |(_, code)| code)
}

fn day_of(code: &str) -> Option<Weekday> {
    DAYS.iter()
        .find(|(_, c)| c.eq_ignore_ascii_case(code))
        .map(|(day, _)| *day)
}

/// The day an event starts on, in its own zone.
pub fn start_date(time: &DraftTime) -> NaiveDate {
    match time {
        DraftTime::AllDay { first, .. } => *first,
        DraftTime::Timed { start, .. } => start.date(),
    }
}

/// Which of its weekday in the month `date` is: 1 for the first.
pub fn nth_in_month(date: NaiveDate) -> u32 {
    (date.day() - 1) / 7 + 1
}

/// Whether `date` is the last of its weekday in the month.
pub fn is_last_in_month(date: NaiveDate) -> bool {
    (date + TimeDelta::days(7)).month() != date.month()
}

/// The last second of `day` in `zone`, in UTC, as an `UNTIL` value.
pub(crate) fn last_second(day: NaiveDate, zone: Tz) -> String {
    let end = day.and_hms_opt(23, 59, 59).unwrap_or_default();
    local_instant(end, zone)
        .with_timezone(&Utc)
        .format("%Y%m%dT%H%M%SZ")
        .to_string()
}

/// The upper-case name of a recurrence line: `RRULE`, `EXDATE`, ...
pub(crate) fn line_name(line: &str) -> String {
    line.split([':', ';'])
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_uppercase()
}

/// The day an `UNTIL` value falls on. A UTC value is read in `zone`.
fn until_date(until: &str, zone: Option<Tz>) -> Option<NaiveDate> {
    if let Some(utc) = until.strip_suffix(['Z', 'z']) {
        let at = Utc.from_utc_datetime(&NaiveDateTime::parse_from_str(utc, "%Y%m%dT%H%M%S").ok()?);
        return Some(match zone {
            Some(zone) => at.with_timezone(&zone).date_naive(),
            None => at.date_naive(),
        });
    }
    NaiveDateTime::parse_from_str(until, "%Y%m%dT%H%M%S")
        .map(|t| t.date())
        .or_else(|_| NaiveDate::parse_from_str(until, "%Y%m%d"))
        .ok()
}

const KNOWN_PARTS: [&str; 7] = [
    "FREQ",
    "INTERVAL",
    "BYDAY",
    "BYMONTHDAY",
    "COUNT",
    "UNTIL",
    "WKST",
];

fn read_rule(line: &str, anchor: NaiveDate, zone: Option<Tz>) -> Option<Rule> {
    let (_, value) = line.split_once(':')?;
    let mut parts: HashMap<String, &str> = HashMap::new();
    for piece in value.split(';').filter(|p| !p.trim().is_empty()) {
        let (key, value) = piece.split_once('=')?;
        let key = key.trim().to_ascii_uppercase();
        if !KNOWN_PARTS.contains(&key.as_str()) {
            return None;
        }
        parts.insert(key, value.trim());
    }
    let freq = match parts.get("FREQ")?.to_ascii_uppercase().as_str() {
        "DAILY" => Freq::Daily,
        "WEEKLY" => Freq::Weekly,
        "MONTHLY" => Freq::Monthly,
        "YEARLY" => Freq::Yearly,
        _ => return None,
    };
    let interval = match parts.get("INTERVAL") {
        Some(n) => n.parse::<u32>().ok().filter(|n| *n > 0)?,
        None => 1,
    };
    let end = match (parts.get("COUNT"), parts.get("UNTIL")) {
        (None, None) => End::Never,
        (Some(n), None) => End::Count(n.parse::<u32>().ok().filter(|n| *n > 0)?),
        (None, Some(until)) => End::Until(until_date(until, zone)?),
        (Some(_), Some(_)) => return None,
    };
    let week_start = match parts.get("WKST") {
        Some(code) => Some(day_of(code)?),
        None => None,
    };
    let (by_day, by_month_day) = (parts.get("BYDAY"), parts.get("BYMONTHDAY"));
    let on = match (freq, by_day, by_month_day) {
        (Freq::Daily | Freq::Yearly, None, None) => On::Start,
        (Freq::Weekly, None, None) => On::Start,
        (Freq::Weekly, Some(list), None) => {
            // The order is kept, so the line is written back as it was read.
            let days = list
                .split(',')
                .map(|code| day_of(code.trim()))
                .collect::<Option<Vec<_>>>()?;
            if (1..days.len()).any(|i| days[..i].contains(&days[i])) {
                return None;
            }
            if days == [anchor.weekday()] {
                On::Start
            } else {
                On::Weekdays(days)
            }
        }
        (Freq::Monthly, None, None) => On::Start,
        (Freq::Monthly, None, Some(day)) if day.parse::<u32>().ok()? == anchor.day() => On::Start,
        (Freq::Monthly, Some(token), None) => {
            let split = token.len().checked_sub(2)?;
            let (ordinal, day) = (token.get(..split)?, day_of(token.get(split..)?)?);
            if day != anchor.weekday() {
                return None;
            }
            match ordinal.trim_start_matches('+').parse::<i32>().ok()? {
                -1 if is_last_in_month(anchor) => On::Last,
                n if u32::try_from(n).ok() == Some(nth_in_month(anchor)) => On::Nth,
                _ => return None,
            }
        }
        _ => return None,
    };
    Some(Rule {
        freq,
        interval,
        on,
        end,
        week_start,
    })
}

impl Repeat {
    /// Reads an event's `recurrence` lines. `anchor` is the day the rule
    /// placed the event on: an occurrence's original start, else its start.
    /// A UTC `UNTIL` is read as a day in `zone`.
    pub fn read(recurrence: &Value, anchor: NaiveDate, zone: Option<Tz>) -> Repeat {
        let lines: Vec<&str> = recurrence
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        if lines.is_empty() {
            return Repeat::None;
        }
        let mut rules = lines.iter().filter(|line| line_name(line) == "RRULE");
        let (Some(rule), None) = (rules.next(), rules.next()) else {
            return Repeat::Other;
        };
        if lines
            .iter()
            .any(|line| matches!(line_name(line).as_str(), "RDATE" | "EXRULE"))
        {
            return Repeat::Other;
        }
        read_rule(rule, anchor, zone).map_or(Repeat::Other, Repeat::Simple)
    }

    /// The `recurrence` value for an event that starts at `time`. Lines of
    /// `old` other than the rule are kept; `null` clears the field.
    pub fn lines(&self, time: &DraftTime, old: &Value) -> Value {
        match self {
            Repeat::None => Value::Null,
            Repeat::Other => old.clone(),
            Repeat::Simple(rule) => {
                let kept = old
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|line| line.as_str().is_some_and(|l| line_name(l) != "RRULE"))
                    .cloned();
                Value::Array(
                    std::iter::once(Value::from(rule.to_rrule(time)))
                        .chain(kept)
                        .collect(),
                )
            }
        }
    }
}

impl Rule {
    /// The `RRULE` line for an event that starts at `time`, in the form the
    /// Google Calendar web UI writes (A1): `FREQ`, `WKST`, the end (`UNTIL`
    /// or `COUNT`), `INTERVAL`, `BYDAY`.
    pub fn to_rrule(&self, time: &DraftTime) -> String {
        let date = start_date(time);
        let mut parts = vec![format!("FREQ={}", self.freq.name())];
        if let Some(day) = self.week_start {
            parts.push(format!("WKST={}", day_code(day)));
        }
        match self.end {
            End::Never => {}
            End::Count(count) => parts.push(format!("COUNT={count}")),
            End::Until(day) => parts.push(format!(
                "UNTIL={}",
                match time {
                    DraftTime::AllDay { .. } => day.format("%Y%m%d").to_string(),
                    DraftTime::Timed { zone, .. } => last_second(day, *zone),
                }
            )),
        }
        if self.interval > 1 {
            parts.push(format!("INTERVAL={}", self.interval));
        }
        let today = day_code(date.weekday());
        match (self.freq, &self.on) {
            (Freq::Weekly, On::Weekdays(days)) => {
                let codes: Vec<&str> = days.iter().map(|day| day_code(*day)).collect();
                parts.push(format!("BYDAY={}", codes.join(",")));
            }
            (Freq::Weekly, _) => parts.push(format!("BYDAY={today}")),
            (Freq::Monthly, On::Nth) => {
                parts.push(format!("BYDAY={}{today}", nth_in_month(date)));
            }
            (Freq::Monthly, On::Last) => parts.push(format!("BYDAY=-1{today}")),
            _ => {}
        }
        format!("RRULE:{}", parts.join(";"))
    }
}

/// The repeat choices the web offers for an event starting on `date`, with
/// their labels, in menu order (A1, recorded). There is no "monthly on day
/// N"; the custom form has it.
pub fn presets(date: NaiveDate) -> Vec<(String, Rule)> {
    let rule = |freq, on| Rule {
        freq,
        interval: 1,
        on,
        end: End::Never,
        week_start: None,
    };
    let day = date.weekday();
    let mut list = vec![
        ("Daily".to_owned(), rule(Freq::Daily, On::Start)),
        (format!("Weekly on {day}"), rule(Freq::Weekly, On::Start)),
    ];
    const ORDINALS: [&str; 4] = ["first", "second", "third", "fourth"];
    if let Some(ordinal) = ORDINALS.get(nth_in_month(date) as usize - 1) {
        list.push((
            format!("Monthly on the {ordinal} {day}"),
            rule(Freq::Monthly, On::Nth),
        ));
    }
    if is_last_in_month(date) {
        list.push((
            format!("Monthly on the last {day}"),
            rule(Freq::Monthly, On::Last),
        ));
    }
    list.push((
        format!("Annually on {}", date.format("%-d %b")),
        rule(Freq::Yearly, On::Start),
    ));
    // The web writes these days in alphabetical order (A1, recorded).
    list.push((
        "Every weekday (Mon to Fri)".to_owned(),
        rule(
            Freq::Weekly,
            On::Weekdays(vec![
                Weekday::Fri,
                Weekday::Mon,
                Weekday::Thu,
                Weekday::Tue,
                Weekday::Wed,
            ]),
        ),
    ));
    list
}

/// The index of the one `RRULE` line. `None` with no rule, several, an
/// `RDATE` or an `EXRULE`: such a series cannot be ended by editing a line.
fn only_rule(lines: &[String]) -> Option<usize> {
    let mut rules = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line_name(line) == "RRULE");
    let (Some((index, _)), None) = (rules.next(), rules.next()) else {
        return None;
    };
    let extra = lines
        .iter()
        .any(|line| matches!(line_name(line).as_str(), "RDATE" | "EXRULE"));
    (!extra).then_some(index)
}

/// The parts of a rule line after `RRULE:`, without those named in `drop`.
fn parts_without<'a>(line: &'a str, drop: &[&str]) -> Vec<&'a str> {
    line.split_once(':')
        .map_or("", |(_, value)| value)
        .split(';')
        .filter(|part| !part.trim().is_empty())
        .filter(|part| {
            let key = part.split('=').next().unwrap_or_default().trim();
            !drop.iter().any(|name| key.eq_ignore_ascii_case(name))
        })
        .collect()
}

/// Puts `part` after `FREQ` and `WKST`, where the web writes the end of a
/// rule (A1).
fn with_end<'a>(mut parts: Vec<&'a str>, part: &'a str) -> String {
    let after = parts
        .iter()
        .rposition(|p| {
            let key = p.split('=').next().unwrap_or_default().trim();
            key.eq_ignore_ascii_case("FREQ") || key.eq_ignore_ascii_case("WKST")
        })
        .map_or(parts.len(), |index| index + 1);
    parts.insert(after, part);
    format!("RRULE:{}", parts.join(";"))
}

/// The lines with the rule ending before the occurrence that starts at
/// `split`: on the last second of the day before in `zone`, or on the day
/// before for an all-day series. A `COUNT` is replaced by the `UNTIL`.
pub fn shortened(lines: &[String], split: When, zone: Tz) -> Option<Vec<String>> {
    let index = only_rule(lines)?;
    let until = match split {
        When::Date(day) => (day - TimeDelta::days(1)).format("%Y%m%d").to_string(),
        When::At(at) => last_second(
            at.with_timezone(&zone).date_naive() - TimeDelta::days(1),
            zone,
        ),
    };
    let mut out = lines.to_vec();
    out[index] = with_end(
        parts_without(&lines[index], &["COUNT", "UNTIL"]),
        &format!("UNTIL={until}"),
    );
    Some(out)
}

/// The rule's `COUNT`, if it ends after a number of occurrences.
pub fn count_of(lines: &[String]) -> Option<u32> {
    let rule = &lines[only_rule(lines)?];
    rule.split_once(':')?.1.split(';').find_map(|part| {
        let (key, value) = part.split_once('=')?;
        key.trim()
            .eq_ignore_ascii_case("COUNT")
            .then(|| value.trim().parse().ok())?
    })
}

/// The lines with the rule's `COUNT` set to `count`.
pub fn with_count(lines: &[String], count: u32) -> Vec<String> {
    let Some(index) = only_rule(lines) else {
        return lines.to_vec();
    };
    let mut out = lines.to_vec();
    out[index] = with_end(
        parts_without(&lines[index], &["COUNT", "UNTIL"]),
        &format!("COUNT={count}"),
    );
    out
}

/// The rule after its event moved from one weekday to another: a listed
/// weekday goes along, in its place in the list (A9). Rules that follow the
/// start need no change.
pub fn moved_weekday(rule: &Rule, from: Weekday, to: Weekday) -> Rule {
    let mut rule = rule.clone();
    if let On::Weekdays(days) = &mut rule.on
        && from != to
        && days.contains(&from)
    {
        let mut moved = Vec::with_capacity(days.len());
        for day in days.iter().map(|day| if *day == from { to } else { *day }) {
            if !moved.contains(&day) {
                moved.push(day);
            }
        }
        *days = moved;
    }
    rule
}

#[cfg(test)]
mod tests {
    use chrono::{NaiveDate, Weekday};
    use chrono_tz::Tz;
    use serde_json::json;

    use super::*;
    use crate::draft::DraftTime;

    const LONDON: Tz = chrono_tz::Europe::London;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    /// 12:00 to 13:00 on `day` in `zone`.
    fn timed(day: NaiveDate, zone: Tz) -> DraftTime {
        DraftTime::Timed {
            start: day.and_hms_opt(12, 0, 0).unwrap(),
            end: day.and_hms_opt(13, 0, 0).unwrap(),
            zone,
        }
    }

    fn rule(freq: Freq, on: On) -> Rule {
        Rule {
            freq,
            interval: 1,
            on,
            end: End::Never,
            week_start: None,
        }
    }

    /// 20 Oct 2026 is the third Tuesday; 27 Oct 2026 the fourth and last.
    const THIRD_TUE: (i32, u32, u32) = (2026, 10, 20);
    const LAST_TUE: (i32, u32, u32) = (2026, 10, 27);

    fn read(line: &str, (y, m, day): (i32, u32, u32)) -> Repeat {
        Repeat::read(&json!([line]), d(y, m, day), Some(chrono_tz::UTC))
    }

    #[test]
    fn no_lines_is_no_repeat() {
        assert_eq!(
            Repeat::read(&json!(null), d(2026, 10, 20), None),
            Repeat::None
        );
        assert_eq!(
            Repeat::read(&json!([]), d(2026, 10, 20), None),
            Repeat::None
        );
    }

    #[test]
    fn the_shapes_the_form_shows_are_read() {
        let cases = [
            ("RRULE:FREQ=DAILY", THIRD_TUE, rule(Freq::Daily, On::Start)),
            (
                "RRULE:FREQ=WEEKLY",
                THIRD_TUE,
                rule(Freq::Weekly, On::Start),
            ),
            (
                "RRULE:FREQ=WEEKLY;BYDAY=TU",
                THIRD_TUE,
                rule(Freq::Weekly, On::Start),
            ),
            // The days keep the order they were read in.
            (
                "RRULE:FREQ=WEEKLY;BYDAY=WE,MO",
                THIRD_TUE,
                rule(Freq::Weekly, On::Weekdays(vec![Weekday::Wed, Weekday::Mon])),
            ),
            (
                "RRULE:FREQ=MONTHLY",
                THIRD_TUE,
                rule(Freq::Monthly, On::Start),
            ),
            (
                "RRULE:FREQ=MONTHLY;BYMONTHDAY=20",
                THIRD_TUE,
                rule(Freq::Monthly, On::Start),
            ),
            (
                "RRULE:FREQ=MONTHLY;BYDAY=3TU",
                THIRD_TUE,
                rule(Freq::Monthly, On::Nth),
            ),
            (
                "RRULE:FREQ=MONTHLY;BYDAY=-1TU",
                LAST_TUE,
                rule(Freq::Monthly, On::Last),
            ),
            (
                "RRULE:FREQ=MONTHLY;BYDAY=4TU",
                LAST_TUE,
                rule(Freq::Monthly, On::Nth),
            ),
            (
                "RRULE:FREQ=YEARLY",
                THIRD_TUE,
                rule(Freq::Yearly, On::Start),
            ),
            (
                "rrule:freq=weekly;wkst=SU;byday=tu",
                THIRD_TUE,
                Rule {
                    week_start: Some(Weekday::Sun),
                    ..rule(Freq::Weekly, On::Start)
                },
            ),
        ];
        for (line, anchor, expected) in cases {
            assert_eq!(read(line, anchor), Repeat::Simple(expected), "{line}");
        }
    }

    #[test]
    fn interval_and_end_are_read() {
        assert_eq!(
            read("RRULE:FREQ=WEEKLY;COUNT=10;INTERVAL=2;BYDAY=TU", THIRD_TUE),
            Repeat::Simple(Rule {
                freq: Freq::Weekly,
                interval: 2,
                on: On::Start,
                end: End::Count(10),
                week_start: None,
            })
        );
        // The end of 19 Dec in New York is 04:59:59 UTC on the 20th.
        let ny = Repeat::read(
            &json!(["RRULE:FREQ=DAILY;UNTIL=20261220T045959Z"]),
            d(2026, 10, 20),
            Some(chrono_tz::America::New_York),
        );
        let Repeat::Simple(rule) = ny else {
            panic!("{ny:?}")
        };
        assert_eq!(rule.end, End::Until(d(2026, 12, 19)));
        let all_day = read("RRULE:FREQ=DAILY;UNTIL=20261220", THIRD_TUE);
        let Repeat::Simple(rule) = all_day else {
            panic!("{all_day:?}")
        };
        assert_eq!(rule.end, End::Until(d(2026, 12, 20)));
    }

    #[test]
    fn other_lines_do_not_hide_a_simple_rule() {
        let lines = json!([
            "EXDATE;TZID=UTC:20261103T120000",
            "RRULE:FREQ=WEEKLY;BYDAY=TU"
        ]);
        assert_eq!(
            Repeat::read(&lines, d(2026, 10, 20), None),
            Repeat::Simple(rule(Freq::Weekly, On::Start))
        );
    }

    #[test]
    fn shapes_outside_the_form_are_other() {
        for line in [
            "RRULE:FREQ=HOURLY",
            "RRULE:FREQ=MONTHLY;BYSETPOS=-1;BYDAY=MO,TU,WE,TH,FR",
            "RRULE:FREQ=YEARLY;BYMONTH=11;BYDAY=4TH",
            "RRULE:FREQ=MONTHLY;BYDAY=2TU", // the anchor is the third
            "RRULE:FREQ=MONTHLY;BYDAY=3WE", // the anchor is a Tuesday
            "RRULE:FREQ=MONTHLY;BYMONTHDAY=15", // the anchor is the 20th
            "RRULE:FREQ=MONTHLY;BYDAY=TU;BYMONTHDAY=20",
            "RRULE:FREQ=WEEKLY;BYDAY=1TU",
            "RRULE:FREQ=WEEKLY;BYDAY=TU,TU",
            "RRULE:FREQ=WEEKLY;WKST=XX;BYDAY=TU",
            "RRULE:FREQ=WEEKLY;BYDAY=",
            "RRULE:FREQ=WEEKLY;INTERVAL=0",
            "RRULE:FREQ=WEEKLY;COUNT=3;UNTIL=20261220",
            "RRULE:FREQ=WEEKLY;UNTIL=garbage",
            "RRULE:",
            "RRULE:FREQ=WEEKLY;BYDAY=\u{e9}x",
        ] {
            assert_eq!(read(line, THIRD_TUE), Repeat::Other, "{line}");
        }
        let two = json!(["RRULE:FREQ=DAILY", "RRULE:FREQ=WEEKLY"]);
        assert_eq!(Repeat::read(&two, d(2026, 10, 20), None), Repeat::Other);
        let extra = json!(["RRULE:FREQ=DAILY", "RDATE;VALUE=DATE:20261224"]);
        assert_eq!(Repeat::read(&extra, d(2026, 10, 20), None), Repeat::Other);
        let only_dates = json!(["EXDATE;VALUE=DATE:20261224"]);
        assert_eq!(
            Repeat::read(&only_dates, d(2026, 10, 20), None),
            Repeat::Other
        );
    }

    #[test]
    fn rules_are_written_as_the_web_writes_them() {
        // A1, recorded: `S12 daily`, `S12 weekly`, `S12 monthly nth`,
        // `S12 yearly` and `S12 weekdays`, made on Tue 2 Feb 2027.
        let start = timed(d(2027, 2, 2), chrono_tz::UTC);
        let weekdays = On::Weekdays(vec![
            Weekday::Fri,
            Weekday::Mon,
            Weekday::Thu,
            Weekday::Tue,
            Weekday::Wed,
        ]);
        let cases = [
            (rule(Freq::Daily, On::Start), "RRULE:FREQ=DAILY"),
            (rule(Freq::Weekly, On::Start), "RRULE:FREQ=WEEKLY;BYDAY=TU"),
            (rule(Freq::Monthly, On::Nth), "RRULE:FREQ=MONTHLY;BYDAY=1TU"),
            (rule(Freq::Yearly, On::Start), "RRULE:FREQ=YEARLY"),
            (
                rule(Freq::Weekly, weekdays),
                "RRULE:FREQ=WEEKLY;BYDAY=FR,MO,TH,TU,WE",
            ),
            // Not recorded: the web has no "monthly on day 2" preset, and the
            // custom form's "on day 2" was not made in the recording.
            (rule(Freq::Monthly, On::Start), "RRULE:FREQ=MONTHLY"),
        ];
        for (rule, expected) in cases {
            assert_eq!(rule.to_rrule(&start), expected);
        }
        // A1, recorded: `S12 custom last`, made on Fri 26 Feb 2027, the
        // month's last Friday. No `WKST` on a monthly rule.
        let last = rule(Freq::Monthly, On::Last).to_rrule(&timed(d(2027, 2, 26), chrono_tz::UTC));
        assert_eq!(last, "RRULE:FREQ=MONTHLY;BYDAY=-1FR");
    }

    #[test]
    fn week_start_end_and_interval_come_before_the_days() {
        // A1 and A2, recorded: `S12 custom until`, every 2 weeks on Monday
        // and Wednesday, ends on 30 Jan 2027, made on 2 Feb 2027 in UTC.
        let every_other = Rule {
            freq: Freq::Weekly,
            interval: 2,
            on: On::Weekdays(vec![Weekday::Mon, Weekday::Wed]),
            end: End::Until(d(2027, 1, 30)),
            week_start: Some(Weekday::Sun),
        };
        assert_eq!(
            every_other.to_rrule(&timed(d(2027, 2, 2), chrono_tz::UTC)),
            "RRULE:FREQ=WEEKLY;WKST=SU;UNTIL=20270130T235959Z;INTERVAL=2;BYDAY=MO,WE"
        );
        // All-day: the end is the date (A3).
        let all_day = DraftTime::AllDay {
            first: d(2027, 2, 2),
            last: d(2027, 2, 2),
        };
        assert_eq!(
            every_other.to_rrule(&all_day),
            "RRULE:FREQ=WEEKLY;WKST=SU;UNTIL=20270130;INTERVAL=2;BYDAY=MO,WE"
        );
        // A1, recorded: `S12 custom count`, daily, ends after 5 times.
        let five = Rule {
            end: End::Count(5),
            week_start: Some(Weekday::Sun),
            ..rule(Freq::Daily, On::Start)
        };
        assert_eq!(
            five.to_rrule(&timed(d(2027, 2, 2), chrono_tz::UTC)),
            "RRULE:FREQ=DAILY;WKST=SU;COUNT=5"
        );
        // A2, recorded in Asia/Colombo (UTC+5:30): the last second of 25 Jan
        // there is 18:29:59 UTC.
        let colombo = Rule {
            end: End::Until(d(2027, 1, 25)),
            ..rule(Freq::Weekly, On::Start)
        };
        assert_eq!(
            colombo.to_rrule(&timed(d(2027, 1, 5), chrono_tz::Asia::Colombo)),
            "RRULE:FREQ=WEEKLY;UNTIL=20270125T182959Z;BYDAY=TU"
        );
    }

    #[test]
    fn the_recorded_lines_are_written_back_unchanged() {
        let (utc, colombo) = (chrono_tz::UTC, chrono_tz::Asia::Colombo);
        // Every rule line in `crates/takt/tests/fixtures/web` (the seed, the
        // S12 events, what the edits left) and in `fixtures/api`, with the
        // day its event starts on, its zone and whether it is all-day.
        let lines = [
            (
                "RRULE:FREQ=WEEKLY;COUNT=10;BYDAY=TU",
                d(2027, 1, 5),
                utc,
                false,
            ),
            ("RRULE:FREQ=WEEKLY;BYDAY=TU", d(2027, 1, 5), utc, false),
            ("RRULE:FREQ=DAILY", d(2027, 2, 2), utc, false),
            ("RRULE:FREQ=MONTHLY;BYDAY=1TU", d(2027, 2, 2), utc, false),
            ("RRULE:FREQ=YEARLY", d(2027, 2, 2), utc, false),
            (
                "RRULE:FREQ=WEEKLY;BYDAY=FR,MO,TH,TU,WE",
                d(2027, 2, 2),
                utc,
                false,
            ),
            (
                "RRULE:FREQ=WEEKLY;WKST=SU;UNTIL=20270130T235959Z;INTERVAL=2;BYDAY=MO,WE",
                d(2027, 2, 2),
                utc,
                false,
            ),
            (
                "RRULE:FREQ=DAILY;WKST=SU;COUNT=5",
                d(2027, 2, 2),
                utc,
                false,
            ),
            ("RRULE:FREQ=MONTHLY;BYDAY=-1FR", d(2027, 2, 26), utc, false),
            (
                "RRULE:FREQ=WEEKLY;UNTIL=20270125T235959Z;BYDAY=TU",
                d(2027, 1, 5),
                utc,
                false,
            ),
            (
                "RRULE:FREQ=WEEKLY;UNTIL=20270118T235959Z;BYDAY=TU",
                d(2027, 1, 5),
                utc,
                false,
            ),
            (
                "RRULE:FREQ=WEEKLY;COUNT=7;BYDAY=TU",
                d(2027, 1, 26),
                utc,
                false,
            ),
            (
                "RRULE:FREQ=WEEKLY;WKST=SU;BYDAY=TU,TH",
                d(2027, 1, 5),
                utc,
                false,
            ),
            (
                "RRULE:FREQ=WEEKLY;COUNT=10;BYDAY=WE",
                d(2027, 1, 20),
                utc,
                false,
            ),
            (
                "RRULE:FREQ=WEEKLY;UNTIL=20270125;BYDAY=TU",
                d(2027, 1, 5),
                utc,
                true,
            ),
            (
                "RRULE:FREQ=WEEKLY;COUNT=10;BYDAY=WE",
                d(2027, 1, 27),
                utc,
                true,
            ),
            (
                "RRULE:FREQ=WEEKLY;UNTIL=20270125T182959Z;BYDAY=TU",
                d(2027, 1, 5),
                colombo,
                false,
            ),
        ];
        for (line, day, zone, all_day) in lines {
            let time = if all_day {
                DraftTime::AllDay {
                    first: day,
                    last: day,
                }
            } else {
                timed(day, zone)
            };
            let read = Repeat::read(&json!([line]), day, (!all_day).then_some(zone));
            let Repeat::Simple(rule) = read else {
                panic!("{line} is not a rule the form shows: {read:?}")
            };
            assert_eq!(rule.to_rrule(&time), line);
        }
    }

    #[test]
    fn until_is_the_last_local_second_across_a_clock_change() {
        // London's clocks go back on 25 Oct 2026: the 24th ends in summer
        // time (UTC+1), the 25th in winter time (UTC).
        assert_eq!(last_second(d(2026, 10, 24), LONDON), "20261024T225959Z");
        assert_eq!(last_second(d(2026, 10, 25), LONDON), "20261025T235959Z");
    }

    #[test]
    fn what_is_written_reads_back() {
        let start = timed(d(2026, 10, 27), LONDON);
        let rules = [
            rule(Freq::Daily, On::Start),
            rule(Freq::Weekly, On::Start),
            rule(Freq::Weekly, On::Weekdays(vec![Weekday::Tue, Weekday::Thu])),
            rule(Freq::Weekly, On::Weekdays(vec![Weekday::Fri, Weekday::Mon])),
            rule(Freq::Monthly, On::Start),
            rule(Freq::Monthly, On::Nth),
            rule(Freq::Monthly, On::Last),
            rule(Freq::Yearly, On::Start),
            Rule {
                interval: 3,
                end: End::Until(d(2027, 3, 1)),
                ..rule(Freq::Weekly, On::Start)
            },
            Rule {
                end: End::Count(4),
                ..rule(Freq::Monthly, On::Nth)
            },
            Rule {
                interval: 2,
                end: End::Count(5),
                week_start: Some(Weekday::Sun),
                ..rule(Freq::Daily, On::Start)
            },
        ];
        for rule in rules {
            let line = rule.to_rrule(&start);
            let back = Repeat::read(&json!([line]), d(2026, 10, 27), Some(LONDON));
            assert_eq!(back, Repeat::Simple(rule), "{line}");
        }
    }

    #[test]
    fn lines_keep_what_is_not_the_rule() {
        let start = timed(d(2026, 10, 20), chrono_tz::UTC);
        let old = json!(["EXDATE;TZID=UTC:20261103T120000", "RRULE:FREQ=DAILY"]);
        let weekly = Repeat::Simple(rule(Freq::Weekly, On::Start));
        assert_eq!(
            weekly.lines(&start, &old),
            json!([
                "RRULE:FREQ=WEEKLY;BYDAY=TU",
                "EXDATE;TZID=UTC:20261103T120000"
            ])
        );
        assert_eq!(Repeat::None.lines(&start, &old), json!(null));
        assert_eq!(Repeat::Other.lines(&start, &old), old);
    }

    use chrono::Utc;
    use takt_store::When;

    fn labels(date: NaiveDate) -> Vec<String> {
        presets(date).into_iter().map(|(label, _)| label).collect()
    }

    fn owned(lines: &[&str]) -> Vec<String> {
        lines.iter().map(|l| (*l).to_owned()).collect()
    }

    fn at(y: i32, m: u32, day: u32, hour: u32) -> When {
        When::At(Utc.with_ymd_and_hms(y, m, day, hour, 0, 0).unwrap())
    }

    #[test]
    fn presets_follow_the_start_date() {
        // A1, recorded: the web offers no "monthly on day 20".
        assert_eq!(
            labels(d(2026, 10, 20)),
            [
                "Daily",
                "Weekly on Tue",
                "Monthly on the third Tue",
                "Annually on 20 Oct",
                "Every weekday (Mon to Fri)",
            ]
        );
        // The fourth Tuesday of October 2026 is also its last.
        assert_eq!(
            labels(d(2026, 10, 27))[2..4],
            ["Monthly on the fourth Tue", "Monthly on the last Tue"]
        );
    }

    #[test]
    fn the_presets_write_what_the_web_wrote() {
        // A1, recorded: the S12 events made from the web's menu on Tue
        // 2 Feb 2027, 09:00 UTC.
        let day = d(2027, 2, 2);
        let start = DraftTime::Timed {
            start: day.and_hms_opt(9, 0, 0).unwrap(),
            end: day.and_hms_opt(10, 0, 0).unwrap(),
            zone: chrono_tz::UTC,
        };
        let written: Vec<(String, String)> = presets(day)
            .into_iter()
            .map(|(label, rule)| (label, rule.to_rrule(&start)))
            .collect();
        let expected = [
            ("Daily", "RRULE:FREQ=DAILY"),
            ("Weekly on Tue", "RRULE:FREQ=WEEKLY;BYDAY=TU"),
            ("Monthly on the first Tue", "RRULE:FREQ=MONTHLY;BYDAY=1TU"),
            ("Annually on 2 Feb", "RRULE:FREQ=YEARLY"),
            (
                "Every weekday (Mon to Fri)",
                "RRULE:FREQ=WEEKLY;BYDAY=FR,MO,TH,TU,WE",
            ),
        ]
        .map(|(label, line)| (label.to_owned(), line.to_owned()));
        assert_eq!(written, expected);
    }

    #[test]
    fn a_fifth_weekday_offers_only_last() {
        // 29 Oct 2026 is the fifth Thursday.
        let offered = labels(d(2026, 10, 29));
        assert!(
            offered.contains(&"Monthly on the last Thu".to_owned()),
            "{offered:?}"
        );
        assert!(!offered.iter().any(|l| l.contains("fifth")), "{offered:?}");
        // Day 31 reads back as the start's day.
        let start = timed(d(2026, 10, 31), chrono_tz::UTC);
        let line = rule(Freq::Monthly, On::Start).to_rrule(&start);
        assert_eq!(
            Repeat::read(&json!([line]), d(2026, 10, 31), None),
            Repeat::Simple(rule(Freq::Monthly, On::Start))
        );
    }

    #[test]
    fn every_preset_writes_a_rule_that_reads_back_as_itself() {
        let day = d(2026, 10, 27);
        let start = timed(day, chrono_tz::UTC);
        for (label, rule) in presets(day) {
            let line = rule.to_rrule(&start);
            assert_eq!(
                Repeat::read(&json!([line]), day, Some(chrono_tz::UTC)),
                Repeat::Simple(rule),
                "{label}"
            );
        }
    }

    #[test]
    fn a_rule_is_ended_the_day_before_the_split() {
        // A3 and A4, recorded (S04, S05, S07, S08, S09): split at the 26 Jan
        // 2027 occurrence, the old series ends at the last second of 25 Jan
        // in its zone, and its count goes.
        assert_eq!(
            shortened(
                &owned(&["RRULE:FREQ=WEEKLY;COUNT=10;BYDAY=TU"]),
                at(2027, 1, 26, 12),
                chrono_tz::UTC
            ),
            Some(owned(&[
                "RRULE:FREQ=WEEKLY;UNTIL=20270125T235959Z;BYDAY=TU"
            ]))
        );
        // A3, recorded in Asia/Colombo (`fixtures/api`): 12:00 there is
        // 06:30 UTC, and 25 Jan ends there at 18:29:59 UTC.
        assert_eq!(
            shortened(
                &owned(&["RRULE:FREQ=WEEKLY;COUNT=10;BYDAY=TU"]),
                When::At(Utc.with_ymd_and_hms(2027, 1, 26, 6, 30, 0).unwrap()),
                chrono_tz::Asia::Colombo
            ),
            Some(owned(&[
                "RRULE:FREQ=WEEKLY;UNTIL=20270125T182959Z;BYDAY=TU"
            ]))
        );
        // 17:00 UTC on 10 Nov is 12:00 in New York; the 9th ends there at
        // 04:59:59 UTC on the 10th.
        assert_eq!(
            shortened(
                &owned(&["RRULE:FREQ=WEEKLY;BYDAY=TU"]),
                at(2026, 11, 10, 17),
                chrono_tz::America::New_York
            ),
            Some(owned(&[
                "RRULE:FREQ=WEEKLY;UNTIL=20261110T045959Z;BYDAY=TU"
            ]))
        );
        // A3, recorded (S10): all-day, the date. An earlier UNTIL is
        // replaced, other lines stay.
        assert_eq!(
            shortened(
                &owned(&[
                    "EXDATE;VALUE=DATE:20270119",
                    "RRULE:FREQ=WEEKLY;UNTIL=20270301;BYDAY=TU"
                ]),
                When::Date(d(2027, 1, 26)),
                chrono_tz::UTC
            ),
            Some(owned(&[
                "EXDATE;VALUE=DATE:20270119",
                "RRULE:FREQ=WEEKLY;UNTIL=20270125;BYDAY=TU"
            ]))
        );
        // A1: the end goes after `WKST`.
        assert_eq!(
            shortened(
                &owned(&["RRULE:FREQ=WEEKLY;WKST=SU;INTERVAL=2;BYDAY=MO,WE"]),
                at(2027, 1, 25, 9),
                chrono_tz::UTC
            ),
            Some(owned(&[
                "RRULE:FREQ=WEEKLY;WKST=SU;UNTIL=20270124T235959Z;INTERVAL=2;BYDAY=MO,WE"
            ]))
        );
    }

    #[test]
    fn a_rule_the_form_cannot_show_can_still_be_ended() {
        assert_eq!(
            shortened(
                &owned(&["RRULE:FREQ=MONTHLY;BYSETPOS=-1;BYDAY=MO,TU,WE,TH,FR"]),
                When::Date(d(2026, 11, 10)),
                chrono_tz::UTC
            ),
            Some(owned(&[
                "RRULE:FREQ=MONTHLY;UNTIL=20261109;BYSETPOS=-1;BYDAY=MO,TU,WE,TH,FR"
            ]))
        );
    }

    #[test]
    fn several_rules_or_extra_dates_cannot_be_ended() {
        let split = When::Date(d(2026, 11, 10));
        for lines in [
            owned(&["RRULE:FREQ=DAILY", "RRULE:FREQ=WEEKLY"]),
            owned(&["RRULE:FREQ=DAILY", "RDATE;VALUE=DATE:20261224"]),
            owned(&["EXDATE;VALUE=DATE:20261224"]),
            Vec::new(),
        ] {
            assert_eq!(shortened(&lines, split, chrono_tz::UTC), None, "{lines:?}");
        }
    }

    #[test]
    fn the_count_is_read_and_replaced() {
        let lines = owned(&[
            "RRULE:FREQ=WEEKLY;COUNT=10;BYDAY=TU",
            "EXDATE;VALUE=DATE:20261103",
        ]);
        assert_eq!(count_of(&lines), Some(10));
        assert_eq!(
            with_count(&lines, 7),
            owned(&[
                "RRULE:FREQ=WEEKLY;COUNT=7;BYDAY=TU",
                "EXDATE;VALUE=DATE:20261103"
            ])
        );
        assert_eq!(count_of(&owned(&["RRULE:FREQ=WEEKLY"])), None);
        // The count goes where it was, after `WKST`.
        assert_eq!(
            with_count(&owned(&["RRULE:FREQ=DAILY;WKST=SU;COUNT=5"]), 3),
            owned(&["RRULE:FREQ=DAILY;WKST=SU;COUNT=3"])
        );
    }

    #[test]
    fn a_listed_weekday_moves_with_the_event() {
        use Weekday::{Fri, Mon, Sat, Thu, Tue, Wed};
        let days = |list: &[Weekday]| rule(Freq::Weekly, On::Weekdays(list.to_vec()));
        // A9: the weekday the event was on is replaced, in place, by the one
        // it moved to.
        assert_eq!(
            moved_weekday(&days(&[Mon, Wed]), Mon, Tue),
            days(&[Tue, Wed])
        );
        assert_eq!(
            moved_weekday(&days(&[Wed, Mon]), Mon, Tue),
            days(&[Wed, Tue])
        );
        assert_eq!(moved_weekday(&days(&[Mon, Wed]), Mon, Wed), days(&[Wed]));
        assert_eq!(
            moved_weekday(&days(&[Fri, Mon, Thu, Tue, Wed]), Tue, Sat),
            days(&[Fri, Mon, Thu, Sat, Wed])
        );
        // A rule that follows the start needs no change.
        let weekly = rule(Freq::Weekly, On::Start);
        assert_eq!(moved_weekday(&weekly, Mon, Tue), weekly);
    }
}
