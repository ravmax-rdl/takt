//! Reading one line of plain language as an event or a task. Pure: no GPUI
//! types.
//!
//! `read` finds the words that mean something (a day, a time, a length, a
//! repeat, a place, a guest, a calendar, a reminder, a Meet link) and leaves
//! every other word in the title. Each understood part keeps the byte range
//! it came from, so the window can mark those words and write new ones in
//! their place.
//!
//! The rules are cautious: a word that is also an ordinary word ("sat",
//! "may", "morning") is read as a date or time only when what is around it
//! says so. A line that means nothing special is all title, and nothing a
//! person typed is ever dropped.

use std::cell::Cell;
use std::ops::Range;

use chrono::{Datelike as _, Months, NaiveDate, NaiveTime, TimeDelta, Timelike as _, Weekday};

use crate::draft::looks_like_email;
use crate::rule::{End, Freq, On, Rule};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Event,
    Task,
}

/// What a part of the line is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Date,
    Time,
    Length,
    Repeat,
    Place,
    Guests,
    Calendar,
    Reminder,
    Meet,
    AllDay,
}

impl Kind {
    fn bit(self) -> u16 {
        1 << self as u16
    }
}

/// The kinds that are not read: their words stay in the title.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Off(u16);

impl Off {
    pub fn has(self, kind: Kind) -> bool {
        self.0 & kind.bit() != 0
    }

    #[must_use]
    pub fn with(self, kind: Kind) -> Off {
        Off(self.0 | kind.bit())
    }

    #[must_use]
    pub fn without(self, kind: Kind) -> Off {
        Off(self.0 & !kind.bit())
    }
}

/// Someone takt knows from past events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub name: String,
    pub email: String,
}

/// What the reader needs to know besides the text.
#[derive(Debug, Clone)]
pub struct Context<'a> {
    pub mode: Mode,
    pub today: NaiveDate,
    /// The time of day now, in the zone the days are in.
    pub now: NaiveTime,
    pub week_start: Weekday,
    /// The names of the calendars, or of the task lists, `/work` is matched
    /// against.
    pub calendars: &'a [String],
    pub people: &'a [Person],
    /// Places that were used before: `at home` is a place only when it is one.
    pub places: &'a [String],
    pub off: Off,
}

impl<'a> Context<'a> {
    pub fn new(mode: Mode, today: NaiveDate, now: NaiveTime) -> Context<'a> {
        Context {
            mode,
            today,
            now,
            week_start: Weekday::Mon,
            calendars: &[],
            people: &[],
            places: &[],
            off: Off::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Day {
    On(NaiveDate),
    /// Several whole days, first to last.
    Span(NaiveDate, NaiveDate),
}

impl Day {
    pub fn first(self) -> NaiveDate {
        match self {
            Day::On(day) | Day::Span(day, _) => day,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clock {
    At(NaiveTime),
    /// An end earlier than the start is the next day's.
    Between(NaiveTime, NaiveTime),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub kind: Kind,
    /// The words it was read from, in the text.
    pub range: Range<usize>,
    /// The words stay in the title too ("with Sam").
    pub keep: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quick {
    pub mode: Mode,
    /// What is left of the line, tidied. Empty when the line said nothing else.
    pub title: String,
    /// What was understood, in the order of the text.
    pub parts: Vec<Part>,
    pub day: Option<Day>,
    pub clock: Option<Clock>,
    /// Minutes.
    pub length: Option<i64>,
    pub repeat: Option<Rule>,
    pub place: Option<String>,
    pub guests: Vec<Person>,
    /// An index into the context's calendars.
    pub calendar: Option<usize>,
    /// Minutes before the start.
    pub reminder: Option<u32>,
    pub meet: bool,
    pub all_day: bool,
}

impl Quick {
    /// The first part of `kind`.
    pub fn part(&self, kind: Kind) -> Option<&Part> {
        self.parts.iter().find(|part| part.kind == kind)
    }

    /// Whether any word of `kind` was understood.
    pub fn has(&self, kind: Kind) -> bool {
        self.part(kind).is_some()
    }
}

// ---------------------------------------------------------------------------
// Words

#[derive(Debug)]
struct Tok {
    /// The whole word, with the punctuation around it.
    span: Range<usize>,
    /// The word without the punctuation around it.
    core: Range<usize>,
    lower: String,
    quoted: bool,
    upper_start: bool,
    digit_start: bool,
}

const LEADING: &[char] = &['"', '“', '(', '[', '{', '\'', '‘'];
const TRAILING: &[char] = &[
    '.', ',', ';', ':', '!', '?', ')', ']', '}', '"', '”', '\'', '’', '…',
];

fn tokenize(text: &str) -> (Vec<Tok>, Vec<Range<usize>>) {
    // Quoted text is the title whatever it says.
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut marks = Vec::new();
    let mut inside: Vec<Range<usize>> = Vec::new();
    let mut k = 0;
    while k < chars.len() {
        let (pos, c) = chars[k];
        if c == '"' || c == '“' {
            let close = chars[k + 1..]
                .iter()
                .position(|&(_, d)| d == '"' || d == '”')
                .map(|rel| k + 1 + rel);
            if let Some(m) = close {
                let (end, d) = chars[m];
                marks.push(pos..pos + c.len_utf8());
                marks.push(end..end + d.len_utf8());
                inside.push(pos + c.len_utf8()..end);
                k = m + 1;
                continue;
            }
        }
        k += 1;
    }
    let mut toks = Vec::new();
    let mut start: Option<usize> = None;
    let mut push = |s: usize, e: usize| {
        let raw = &text[s..e];
        let lead = raw.len() - raw.trim_start_matches(LEADING).len();
        let trimmed = raw[lead..].trim_end_matches(TRAILING);
        let core = s + lead..s + lead + trimmed.len();
        let word = &text[core.clone()];
        toks.push(Tok {
            lower: word.replace('–', "-").to_lowercase(),
            quoted: inside.iter().any(|r| s < r.end && r.start < e),
            upper_start: word.chars().next().is_some_and(char::is_uppercase),
            digit_start: word.chars().next().is_some_and(|c| c.is_ascii_digit()),
            span: s..e,
            core,
        });
    };
    for (pos, c) in text.char_indices() {
        if c.is_whitespace() {
            if let Some(s) = start.take() {
                push(s, pos);
            }
        } else if start.is_none() {
            start = Some(pos);
        }
    }
    if let Some(s) = start {
        push(s, text.len());
    }
    (toks, marks)
}

// ---------------------------------------------------------------------------
// Names of days and months

fn month_of(word: &str) -> Option<u32> {
    const MONTHS: [(&str, &str); 12] = [
        ("jan", "january"),
        ("feb", "february"),
        ("mar", "march"),
        ("apr", "april"),
        ("may", "may"),
        ("jun", "june"),
        ("jul", "july"),
        ("aug", "august"),
        ("sep", "september"),
        ("oct", "october"),
        ("nov", "november"),
        ("dec", "december"),
    ];
    let word = word.trim_end_matches('.');
    MONTHS
        .iter()
        .position(|(short, long)| {
            word == *short || word == *long || (word == "sept" && *short == "sep")
        })
        .map(|ix| ix as u32 + 1)
}

/// A weekday's name, and whether it was spelled out.
fn weekday_of(word: &str) -> Option<(Weekday, bool)> {
    let word = word.trim_end_matches('.');
    let found = match word {
        "monday" => (Weekday::Mon, true),
        "tuesday" => (Weekday::Tue, true),
        "wednesday" => (Weekday::Wed, true),
        "thursday" => (Weekday::Thu, true),
        "friday" => (Weekday::Fri, true),
        "saturday" => (Weekday::Sat, true),
        "sunday" => (Weekday::Sun, true),
        "mon" => (Weekday::Mon, false),
        "tue" | "tues" => (Weekday::Tue, false),
        "wed" | "weds" => (Weekday::Wed, false),
        "thu" | "thur" | "thurs" => (Weekday::Thu, false),
        "fri" => (Weekday::Fri, false),
        "sat" => (Weekday::Sat, false),
        "sun" => (Weekday::Sun, false),
        _ => return None,
    };
    Some(found)
}

/// Short names that are rarely anything else, so that at the end of a line
/// they still mean the day.
fn is_safe_short(word: &str) -> bool {
    matches!(
        word,
        "mon" | "tue" | "tues" | "thu" | "thur" | "thurs" | "fri"
    )
}

fn day_number(word: &str) -> Option<u32> {
    let digits = ["st", "nd", "rd", "th"]
        .iter()
        .find_map(|suffix| word.strip_suffix(suffix))
        .unwrap_or(word);
    if digits.is_empty() || digits.len() > 2 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().filter(|n| (1..=31).contains(n))
}

fn all_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

fn year_of(word: &str) -> Option<i32> {
    (word.len() == 4 && all_digits(word))
        .then(|| word.parse().ok())
        .flatten()
        .filter(|year| (2000..=2100).contains(year))
}

/// The first of `month`/`day` that is `today` or later.
fn next_occurrence(today: NaiveDate, month: u32, day: u32) -> Option<NaiveDate> {
    (0..=8).find_map(|ahead| {
        NaiveDate::from_ymd_opt(today.year() + ahead, month, day).filter(|date| *date >= today)
    })
}

fn weekday_offset(from: Weekday, to: Weekday) -> i64 {
    i64::from((7 + to.num_days_from_monday() - from.num_days_from_monday()) % 7)
}

/// The first `weekday` on or after `today`.
fn coming(today: NaiveDate, weekday: Weekday) -> NaiveDate {
    today + TimeDelta::days(weekday_offset(today.weekday(), weekday))
}

/// `weekday` of the week after this one.
fn next_week_of(today: NaiveDate, week_start: Weekday, weekday: Weekday) -> NaiveDate {
    let start = today - TimeDelta::days(weekday_offset(week_start, today.weekday()));
    start + TimeDelta::days(7 + weekday_offset(week_start, weekday))
}

// ---------------------------------------------------------------------------
// Times of day

/// A time as typed, before the half of the day is chosen.
#[derive(Debug, Clone, Copy)]
struct Tm {
    hour: u32,
    minute: u32,
    pm: Option<bool>,
    /// Said so outright: a suffix, or a colon.
    explicit: bool,
    /// Written as 24-hour time: `15:00`, `09:30`, `0:15`.
    exact: bool,
}

fn tm_of(word: &str, allow_bare4: bool) -> Option<Tm> {
    let (digits, pm) = if let Some(rest) = word.strip_suffix("pm") {
        (rest, Some(true))
    } else if let Some(rest) = word.strip_suffix("am") {
        (rest, Some(false))
    } else {
        (word, None)
    };
    let (hour, minute, colon, wide) = if let Some((h, m)) = digits.split_once(':') {
        if m.len() != 2 || h.is_empty() || h.len() > 2 || !all_digits(h) || !all_digits(m) {
            return None;
        }
        (h.parse().ok()?, m.parse().ok()?, true, h.len() == 2)
    } else if all_digits(digits) {
        match digits.len() {
            1 | 2 => (digits.parse().ok()?, 0, false, false),
            3 | 4 if pm.is_some() || allow_bare4 => {
                let (h, m) = digits.split_at(digits.len() - 2);
                (h.parse().ok()?, m.parse().ok()?, true, h.len() == 2)
            }
            _ => return None,
        }
    } else {
        return None;
    };
    let valid = match pm {
        Some(_) => (1..=12).contains(&hour),
        None => hour <= 23,
    };
    if !valid || minute > 59 {
        return None;
    }
    Some(Tm {
        hour,
        minute,
        pm,
        explicit: pm.is_some() || colon,
        exact: pm.is_none() && colon && (wide || hour >= 13 || hour == 0),
    })
}

fn clock_time(hour: u32, minute: u32) -> NaiveTime {
    NaiveTime::from_hms_opt(hour % 24, minute % 60, 0).unwrap_or_default()
}

/// The time `tm` means, given which half of the day the line leans to.
fn resolve_tm(tm: Tm, lean: Option<bool>) -> NaiveTime {
    if let Some(pm) = tm.pm {
        return clock_time(tm.hour % 12 + if pm { 12 } else { 0 }, tm.minute);
    }
    if tm.exact || tm.hour == 0 || tm.hour > 12 || tm.hour == 12 {
        return clock_time(tm.hour, tm.minute);
    }
    // One to seven mean the afternoon, eight to eleven the morning.
    let pm = lean.unwrap_or(tm.hour <= 7);
    clock_time(tm.hour + if pm { 12 } else { 0 }, tm.minute)
}

/// A range's two ends. `None` when the end cannot come after the start.
fn resolve_range(a: Tm, b: Tm) -> Option<(NaiveTime, NaiveTime)> {
    let other_half = |t: NaiveTime| clock_time((t.hour() + 12) % 24, t.minute());
    match (a.pm, b.pm) {
        (None, Some(end_pm)) if !a.exact => {
            let end = resolve_tm(b, None);
            // The start is in the end's half, unless that is after the end.
            let same = clock_time(a.hour % 12 + if end_pm { 12 } else { 0 }, a.minute);
            let start = if a.hour > 12 || a.hour == 0 {
                clock_time(a.hour, a.minute)
            } else if same < end {
                same
            } else {
                other_half(same)
            };
            (start < end).then_some((start, end))
        }
        (Some(_), None) if !b.exact => {
            let start = resolve_tm(a, None);
            let sensible = resolve_tm(b, None);
            let end = if b.hour == 0 || b.hour > 12 || sensible > start {
                sensible
            } else {
                other_half(sensible)
            };
            (end > start).then_some((start, end))
        }
        _ => {
            let start = resolve_tm(a, None);
            let mut end = resolve_tm(b, None);
            if end <= start && b.pm.is_none() && !b.exact && (1..=12).contains(&b.hour) {
                end = other_half(end);
            }
            let said = |t: Tm| t.exact || t.pm.is_some();
            if end > start {
                Some((start, end))
            } else {
                // 22:00-02:00 runs past midnight, but not for most of a day:
                // "5pm-3pm" is a slip, not a 22-hour event.
                let length = TimeDelta::hours(24) - (start - end);
                let over_midnight = said(a) && said(b) && end != start;
                (over_midnight && length <= TimeDelta::hours(12)).then_some((start, end))
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Lengths

struct Dur {
    minutes: i64,
    /// The unit is a bare `m`, `d` or `w`: too easily something else to read
    /// without a "for".
    loose: bool,
}

fn parse_dur(word: &str) -> Option<Dur> {
    let split = word.find(|c: char| !(c.is_ascii_digit() || c == '.'))?;
    let (num, unit) = word.split_at(split);
    if num.is_empty() || num.starts_with('.') || num.ends_with('.') {
        return None;
    }
    let amount: f64 = num.parse().ok()?;
    let unit_minutes = |unit: &str| -> Option<(i64, bool)> {
        Some(match unit {
            "m" => (1, true),
            "min" | "mins" | "minute" | "minutes" => (1, false),
            "h" | "hr" | "hrs" | "hour" | "hours" => (60, false),
            "d" | "day" | "days" => (1440, true),
            "w" | "week" | "weeks" => (10080, true),
            _ => return None,
        })
    };
    if let Some((each, loose)) = unit_minutes(unit) {
        return Some(Dur {
            minutes: (amount * each as f64).round() as i64,
            loose,
        });
    }
    // 1h30, 1h30m
    let hours_unit = ["hours", "hour", "hrs", "hr", "h"]
        .iter()
        .find_map(|u| unit.strip_prefix(u))?;
    let rest = hours_unit
        .strip_suffix("minutes")
        .or_else(|| hours_unit.strip_suffix("mins"))
        .or_else(|| hours_unit.strip_suffix("min"))
        .or_else(|| hours_unit.strip_suffix('m'))
        .unwrap_or(hours_unit);
    if !all_digits(rest) || amount.fract() != 0. {
        return None;
    }
    let extra: i64 = rest.parse().ok()?;
    (extra < 60).then_some(Dur {
        minutes: amount as i64 * 60 + extra,
        loose: false,
    })
}

fn unit_word(word: &str) -> bool {
    matches!(
        word,
        "m" | "min"
            | "mins"
            | "minute"
            | "minutes"
            | "h"
            | "hr"
            | "hrs"
            | "hour"
            | "hours"
            | "d"
            | "day"
            | "days"
            | "w"
            | "week"
            | "weeks"
    )
}

// ---------------------------------------------------------------------------
// The reader

#[derive(Debug, Clone)]
enum Set {
    Day(Day),
    /// A time that many minutes from now.
    FromNow(i64),
    Tonight(NaiveDate),
    Clock(RawClock),
    Daypart(bool, NaiveTime),
    Length(i64),
    Repeat(Rule),
    Until(NaiveDate),
    Count(u32),
    Place(String),
    Guests(Vec<Person>),
    Calendar(usize),
    Reminder(u32),
    Meet,
    AllDay,
}

#[derive(Debug, Clone, Copy)]
enum RawClock {
    At(Tm),
    Range(NaiveTime, NaiveTime),
}

#[derive(Debug)]
struct Hit {
    /// Words used, from the first.
    n: usize,
    kind: Kind,
    keep: bool,
    set: Set,
}

fn hit(n: usize, kind: Kind, set: Set) -> Option<Hit> {
    Some(Hit {
        n,
        kind,
        keep: false,
        set,
    })
}

struct Reader<'a> {
    text: &'a str,
    ctx: &'a Context<'a>,
    toks: Vec<Tok>,
    /// Probing for where a place ends: what is already read does not count.
    probing: Cell<bool>,
    day: Option<Day>,
    clock: Option<RawClock>,
    daypart: Option<(bool, NaiveTime)>,
    length: Option<i64>,
    repeat: Option<Rule>,
    until: Option<(NaiveDate, usize)>,
    count: Option<(u32, usize)>,
    place: Option<String>,
    guests: Vec<Person>,
    calendar: Option<usize>,
    reminder: Option<u32>,
    meet: bool,
    all_day: bool,
    parts: Vec<Part>,
    taken: Vec<bool>,
}

/// Words that start something else, where a bare number is not a time.
const NUMBER_GUARDS: &[&str] = &[
    "page", "pages", "pp", "p", "chapter", "chapters", "ch", "section", "sections", "slide",
    "slides", "week", "weeks", "day", "days", "item", "items", "line", "lines", "level", "lesson",
    "unit", "grade", "room", "table", "seat", "no", "number", "step", "part", "episode", "ep",
    "season", "game", "score", "vs", "round", "figure", "fig",
];

impl<'a> Reader<'a> {
    fn free(&self, i: usize) -> bool {
        self.toks.get(i).is_some_and(|t| !t.quoted) && !self.taken.get(i).copied().unwrap_or(true)
    }

    fn lower(&self, i: usize) -> &str {
        if self.free(i) {
            self.toks[i].lower.as_str()
        } else {
            ""
        }
    }

    fn open(&self, kind: Kind) -> bool {
        if self.ctx.off.has(kind) {
            return false;
        }
        if self.probing.get() {
            return true;
        }
        match kind {
            Kind::Date => self.day.is_none(),
            Kind::Time => self.clock.is_none(),
            Kind::Length => self.length.is_none(),
            Kind::Repeat => self.repeat.is_none(),
            Kind::Place => self.place.is_none(),
            Kind::Guests => true,
            Kind::Calendar => self.calendar.is_none(),
            Kind::Reminder => self.reminder.is_none(),
            Kind::Meet => !self.meet,
            Kind::AllDay => !self.all_day,
        }
    }

    fn is_event(&self) -> bool {
        self.ctx.mode == Mode::Event
    }

    // ---- calendars, reminders, guests ----

    fn m_calendar(&self, i: usize) -> Option<Hit> {
        if !self.open(Kind::Calendar) || !self.free(i) {
            return None;
        }
        let word = self.toks[i].lower.as_str();
        let rest = word.strip_prefix('/').or_else(|| word.strip_prefix('#'))?;
        let rest: String = rest.chars().filter(|c| *c != '-' && *c != '_').collect();
        if rest.is_empty() || !rest.chars().all(char::is_alphanumeric) {
            return None;
        }
        let normal = |name: &str| -> String {
            name.to_lowercase()
                .chars()
                .filter(|c| c.is_alphanumeric())
                .collect()
        };
        let names: Vec<String> = self.ctx.calendars.iter().map(|n| normal(n)).collect();
        let mut found: Vec<usize> = (0..names.len())
            .filter(|ix| names[*ix].starts_with(&rest))
            .collect();
        if found.is_empty() {
            // A word of the name: "friends" for "Family & friends".
            found = (0..names.len())
                .filter(|ix| {
                    self.ctx.calendars[*ix]
                        .to_lowercase()
                        .split(|c: char| !c.is_alphanumeric())
                        .any(|w| !w.is_empty() && w.starts_with(&rest))
                })
                .collect();
        }
        if found.len() > 1 {
            let exact: Vec<usize> = found
                .iter()
                .copied()
                .filter(|ix| names[*ix] == rest)
                .collect();
            if exact.len() == 1 {
                found = exact;
            }
        }
        // "/2" is the second calendar when it has no name to say.
        if found.is_empty()
            && all_digits(&rest)
            && let Some(ix) = rest.parse::<usize>().ok().and_then(|n| n.checked_sub(1))
            && names.get(ix).is_some_and(String::is_empty)
        {
            found = vec![ix];
        }
        match found.as_slice() {
            [ix] => hit(1, Kind::Calendar, Set::Calendar(*ix)),
            _ => None,
        }
    }

    fn amount_minutes(&self, word: &str) -> Option<u32> {
        let number: String = word.chars().take_while(|c| c.is_ascii_digit()).collect();
        let unit = &word[number.len()..];
        let amount: u32 = number.parse().ok()?;
        let each = match unit {
            "" | "m" | "min" | "mins" | "minute" | "minutes" => 1,
            "h" | "hr" | "hrs" | "hour" | "hours" => 60,
            "d" | "day" | "days" => 1440,
            "w" | "week" | "weeks" => 10080,
            _ => return None,
        };
        let minutes = amount.checked_mul(each)?;
        (minutes <= 40320).then_some(minutes)
    }

    fn m_reminder(&self, i: usize) -> Option<Hit> {
        if !self.is_event() || !self.open(Kind::Reminder) || !self.free(i) {
            return None;
        }
        let word = self.toks[i].lower.as_str();
        if let Some(rest) = word.strip_prefix('!') {
            return self
                .amount_minutes(rest)
                .map(|m| hit(1, Kind::Reminder, Set::Reminder(m)))?;
        }
        if word != "remind" && word != "reminder" {
            return None;
        }
        let mut j = i + 1;
        if self.lower(j) == "me" {
            j += 1;
        }
        let first = self.lower(j).to_owned();
        let (minutes, mut used) = if let Some(m) = self.amount_minutes(&first)
            && !first.is_empty()
            && !first.chars().all(|c| c.is_ascii_digit())
        {
            (m, 1)
        } else if all_digits(&first) && unit_word(self.lower(j + 1)) {
            (
                self.amount_minutes(&format!("{first}{}", self.lower(j + 1)))?,
                2,
            )
        } else {
            return None;
        };
        if self.lower(j + used) == "before" {
            used += 1;
        }
        hit(j + used - i, Kind::Reminder, Set::Reminder(minutes))
    }

    fn email_at(&self, j: usize) -> Option<Person> {
        if !self.free(j) {
            return None;
        }
        let word = &self.text[self.toks[j].core.clone()];
        (looks_like_email(word) && !word.starts_with('@')).then(|| Person {
            name: String::new(),
            email: word.to_owned(),
        })
    }

    fn m_email(&self, i: usize) -> Option<Hit> {
        if !self.is_event() || !self.open(Kind::Guests) || !self.free(i) {
            return None;
        }
        // "with a@b.com and c@d.com", "invite a@b.com".
        let mut j = i;
        if matches!(self.lower(i), "with" | "invite" | "cc" | "inviting") {
            j += 1;
        }
        let mut people = vec![self.email_at(j)?];
        j += 1;
        while matches!(self.lower(j), "and" | "&") && self.email_at(j + 1).is_some() {
            people.extend(self.email_at(j + 1));
            j += 2;
        }
        hit(j - i, Kind::Guests, Set::Guests(people))
    }

    fn m_people(&self, i: usize) -> Option<Hit> {
        if !self.is_event() || !self.open(Kind::Guests) || self.lower(i) != "with" {
            return None;
        }
        let mut found = Vec::new();
        let mut j = i + 1;
        loop {
            let (person, used) = self.person_at(j)?;
            found.push(person);
            j += used;
            if matches!(self.lower(j), "and" | "&") && self.person_at(j + 1).is_some() {
                j += 1;
                continue;
            }
            break;
        }
        Some(Hit {
            n: j - i,
            kind: Kind::Guests,
            keep: true,
            set: Set::Guests(found),
        })
    }

    /// A known person named at `j`: a full name, or a first name that only
    /// one person has.
    fn person_at(&self, j: usize) -> Option<(Person, usize)> {
        if !self.free(j) {
            return None;
        }
        let first = self.toks[j].lower.as_str();
        if self.free(j + 1) {
            let both = format!("{first} {}", self.toks[j + 1].lower);
            let full: Vec<&Person> = self
                .ctx
                .people
                .iter()
                .filter(|p| p.name.to_lowercase() == both)
                .collect();
            if let [person] = full.as_slice() {
                return Some(((*person).clone(), 2));
            }
        }
        let firsts: Vec<&Person> = self
            .ctx
            .people
            .iter()
            .filter(|p| {
                p.name
                    .split_whitespace()
                    .next()
                    .map(str::to_lowercase)
                    .as_deref()
                    == Some(first)
            })
            .collect();
        match firsts.as_slice() {
            [person] => Some(((*person).clone(), 1)),
            _ => None,
        }
    }

    // ---- video calls, all day ----

    fn meet_phrase(&self, j: usize) -> Option<usize> {
        match self.lower(j) {
            "gmeet" | "g-meet" | "googlemeet" | "videocall" => Some(1),
            "google" if self.lower(j + 1) == "meet" => Some(2),
            "meet" if self.lower(j + 1) == "link" => Some(2),
            "video" if matches!(self.lower(j + 1), "call" | "chat") => Some(2),
            _ => None,
        }
    }

    fn m_meet(&self, i: usize) -> Option<Hit> {
        if !self.is_event() || !self.open(Kind::Meet) || !self.free(i) {
            return None;
        }
        let connector = matches!(self.lower(i), "with" | "via" | "on" | "add" | "plus" | "+");
        let j = if connector { i + 1 } else { i };
        let used = self.meet_phrase(j)?;
        let end = j + used;
        let plain = matches!(self.lower(j), "gmeet" | "g-meet" | "googlemeet" | "google");
        // "Video call with Sam" is a title; "Sync, video call" is not.
        let said = connector || plain || (i > 0 && self.ends_the_title(end));
        said.then(|| hit(end - i, Kind::Meet, Set::Meet))?
    }

    /// Whether the title can end before word `j`: it is the end of the line,
    /// or something understood starts there.
    fn ends_the_title(&self, j: usize) -> bool {
        j >= self.toks.len() || self.probe(j)
    }

    fn m_all_day(&self, i: usize) -> Option<Hit> {
        if !self.is_event() || !self.open(Kind::AllDay) || !self.free(i) {
            return None;
        }
        match self.lower(i) {
            "allday" | "all-day" => hit(1, Kind::AllDay, Set::AllDay),
            "all" if self.lower(i + 1) == "day" => hit(2, Kind::AllDay, Set::AllDay),
            _ => None,
        }
    }

    // ---- repeats ----

    fn weekday_list(&self, mut j: usize) -> Option<(Vec<Weekday>, usize)> {
        let start = j;
        let mut days: Vec<Weekday> = Vec::new();
        while self.free(j) {
            let word = self.toks[j].lower.as_str();
            let pieces: Vec<&str> = word.split([',', '/']).filter(|p| !p.is_empty()).collect();
            let all: Option<Vec<Weekday>> = pieces
                .iter()
                .map(|p| weekday_of(p).map(|(d, _)| d))
                .collect();
            match all {
                Some(found) if !found.is_empty() => {
                    for day in found {
                        if !days.contains(&day) {
                            days.push(day);
                        }
                    }
                    j += 1;
                    if matches!(self.lower(j), "and" | "&")
                        && weekday_of(self.lower(j + 1)).is_some()
                    {
                        j += 1;
                    }
                }
                _ => break,
            }
        }
        (j > start).then_some((days, j - start))
    }

    fn rule(freq: Freq, interval: u32, on: On) -> Rule {
        Rule {
            freq,
            interval,
            on,
            end: End::Never,
            week_start: None,
        }
    }

    fn m_repeat(&self, i: usize) -> Option<Hit> {
        if !self.is_event() || !self.free(i) {
            return None;
        }
        let word = self.toks[i].lower.as_str();
        if self.open(Kind::Repeat) {
            let weekdays = || {
                On::Weekdays(vec![
                    Weekday::Fri,
                    Weekday::Mon,
                    Weekday::Thu,
                    Weekday::Tue,
                    Weekday::Wed,
                ])
            };
            let simple = match word {
                "daily" => Some(Self::rule(Freq::Daily, 1, On::Start)),
                "weekly" => Some(Self::rule(Freq::Weekly, 1, On::Start)),
                "monthly" => Some(Self::rule(Freq::Monthly, 1, On::Start)),
                "yearly" | "annually" => Some(Self::rule(Freq::Yearly, 1, On::Start)),
                "weekdays" => Some(Self::rule(Freq::Weekly, 1, weekdays())),
                "biweekly" | "fortnightly" => Some(Self::rule(Freq::Weekly, 2, On::Start)),
                _ => None,
            };
            if let Some(rule) = simple {
                return hit(1, Kind::Repeat, Set::Repeat(rule));
            }
            if matches!(word, "every" | "each") {
                let (interval, j) = match self.lower(i + 1) {
                    "other" => (2, i + 2),
                    n if all_digits(n) && n.len() <= 3 && n != "0" => {
                        (n.parse().unwrap_or(1), i + 2)
                    }
                    _ => (1, i + 1),
                };
                let rule = match self.lower(j) {
                    "day" | "days" => Some(Self::rule(Freq::Daily, interval, On::Start)),
                    "week" | "weeks" => Some(Self::rule(Freq::Weekly, interval, On::Start)),
                    "month" | "months" => Some(Self::rule(Freq::Monthly, interval, On::Start)),
                    "year" | "years" => Some(Self::rule(Freq::Yearly, interval, On::Start)),
                    "weekday" | "weekdays" if interval == 1 => {
                        Some(Self::rule(Freq::Weekly, 1, weekdays()))
                    }
                    "weekend" | "weekends" if interval == 1 => Some(Self::rule(
                        Freq::Weekly,
                        1,
                        On::Weekdays(vec![Weekday::Sat, Weekday::Sun]),
                    )),
                    _ => None,
                };
                if let Some(rule) = rule {
                    return hit(j + 1 - i, Kind::Repeat, Set::Repeat(rule));
                }
                if interval == 1
                    && j == i + 1
                    && let Some((mut days, used)) = self.weekday_list(j)
                {
                    days.sort_by_key(|d| d.num_days_from_monday());
                    return hit(
                        1 + used,
                        Kind::Repeat,
                        Set::Repeat(Self::rule(Freq::Weekly, 1, On::Weekdays(days))),
                    );
                }
            }
        }
        // The end of a rule: "until 1 mar", "for 10 times", "10 times".
        if word == "until" && self.until.is_none() {
            let (day, used) = self.day_at(i + 1, false)?;
            return match day {
                Day::On(date) => hit(1 + used, Kind::Repeat, Set::Until(date)),
                Day::Span(..) => None,
            };
        }
        let (count_at, lead) = if word == "for" { (i + 1, 1) } else { (i, 0) };
        if self.count.is_none()
            && let Some(n) = self
                .lower(count_at)
                .parse::<u32>()
                .ok()
                .filter(|n| (1..=999).contains(n))
            && matches!(
                self.lower(count_at + 1),
                "times" | "time" | "x" | "occurrences"
            )
        {
            return hit(lead + 2, Kind::Repeat, Set::Count(n));
        }
        None
    }

    // ---- lengths ----

    fn m_length(&self, i: usize) -> Option<Hit> {
        if !self.is_event() || !self.open(Kind::Length) || !self.free(i) {
            return None;
        }
        let said_for = self.lower(i) == "for";
        let j = if said_for { i + 1 } else { i };
        let lead = j - i;
        let ok = |minutes: i64| (1..=1440).contains(&minutes).then_some(minutes);
        if said_for {
            let words = (self.lower(j), self.lower(j + 1), self.lower(j + 2));
            let named = match words {
                ("an" | "a", "hour" | "hr", _) => Some((60, 2)),
                ("half", "an", "hour" | "hr") => Some((30, 3)),
                ("half", "hour" | "hr", _) | ("a", "half", "hour") => {
                    Some((30, if words.0 == "a" { 3 } else { 2 }))
                }
                _ => None,
            };
            if let Some((minutes, used)) = named {
                return hit(lead + used, Kind::Length, Set::Length(minutes));
            }
        }
        // "45m", "1h30", "90min", "1.5h"
        if let Some(dur) = parse_dur(self.lower(j))
            && (said_for || !dur.loose)
        {
            return ok(dur.minutes).map(|m| hit(lead + 1, Kind::Length, Set::Length(m)))?;
        }
        // "2 hours", "1 hour 30 min", "45 min"
        let number = self.lower(j);
        let amount = number
            .parse::<f64>()
            .ok()
            .filter(|n| *n > 0. && number.bytes().all(|b| b.is_ascii_digit() || b == b'.'));
        // Apart from its number, a length needs its "for": "wait 2 hours"
        // may be a title.
        if let Some(amount) = amount
            && said_for
            && unit_word(self.lower(j + 1))
            && let Some(first) = parse_dur(&format!("{number}{}", self.lower(j + 1)))
        {
            let mut minutes = first.minutes;
            let mut used = 2;
            if let (Some(more), true) = (
                self.lower(j + 2).parse::<u32>().ok(),
                matches!(
                    self.lower(j + 3),
                    "m" | "min" | "mins" | "minute" | "minutes"
                ) && matches!(self.lower(j + 1), "h" | "hr" | "hrs" | "hour" | "hours")
                    && amount.fract() == 0.,
            ) && more < 60
            {
                minutes += i64::from(more);
                used = 4;
            }
            return ok(minutes).map(|m| hit(lead + used, Kind::Length, Set::Length(m)))?;
        }
        None
    }

    // ---- times ----

    /// A time at `j`: its words, and the number of words.
    fn read_tm(&self, j: usize, allow_bare4: bool) -> Option<(Tm, usize)> {
        if !self.free(j) {
            return None;
        }
        match self.lower(j) {
            "noon" => {
                return Some((
                    Tm {
                        hour: 12,
                        minute: 0,
                        pm: Some(true),
                        explicit: true,
                        exact: true,
                    },
                    1,
                ));
            }
            "midnight" => {
                return Some((
                    Tm {
                        hour: 0,
                        minute: 0,
                        pm: None,
                        explicit: true,
                        exact: true,
                    },
                    1,
                ));
            }
            _ => {}
        }
        let mut tm = tm_of(self.lower(j), allow_bare4)?;
        let mut used = 1;
        if tm.pm.is_none() {
            let pm = match self.lower(j + 1) {
                "pm" | "p.m" => Some(true),
                "am" | "a.m" => Some(false),
                _ => None,
            };
            if let Some(pm) = pm {
                if !(1..=12).contains(&tm.hour) {
                    return None;
                }
                tm.pm = Some(pm);
                tm.explicit = true;
                used = 2;
            }
        }
        Some((tm, used))
    }

    fn is_month(&self, j: usize) -> bool {
        self.free(j) && month_of(&self.toks[j].lower).is_some()
    }

    fn guarded(&self, i: usize) -> bool {
        i > 0 && self.free(i - 1) && NUMBER_GUARDS.contains(&self.toks[i - 1].lower.as_str())
            || i > 0 && self.toks[i - 1].quoted
    }

    /// Whether a bare number after "at" is a time: not when a name follows,
    /// as in "at 5 Park Lane".
    fn bare_ok(&self, next: usize) -> bool {
        match self.toks.get(next) {
            None => true,
            Some(t) if self.taken[next] || t.quoted => true,
            Some(t) => {
                !(t.upper_start || t.digit_start)
                    || weekday_of(&t.lower).is_some()
                    || month_of(&t.lower).is_some()
                    || matches!(
                        t.lower.as_str(),
                        "today" | "tomorrow" | "tonight" | "am" | "pm"
                    )
            }
        }
    }

    fn m_time(&self, i: usize) -> Option<Hit> {
        if !self.is_event() || !self.open(Kind::Time) || !self.free(i) {
            return None;
        }
        let word = self.toks[i].lower.as_str();
        // "@3pm"
        if let Some(rest) = word.strip_prefix('@')
            && let Some(tm) = tm_of(rest, false).filter(|tm| tm.explicit)
        {
            return hit(1, Kind::Time, Set::Clock(RawClock::At(tm)));
        }
        // "in 2 hours", "in 45 minutes", "in half an hour"
        if word == "in" {
            let minutes = match (self.lower(i + 1), self.lower(i + 2), self.lower(i + 3)) {
                ("an" | "a", "hour" | "hr", _) => Some((60, 3)),
                ("half", "an", "hour" | "hr") => Some((30, 4)),
                (n, "minute" | "minutes" | "min" | "mins", _) if all_digits(n) => {
                    n.parse::<i64>().ok().map(|n| (n, 3))
                }
                (n, "hour" | "hours" | "hr" | "hrs", _) if all_digits(n) => {
                    n.parse::<i64>().ok().map(|n| (n * 60, 3))
                }
                _ => None,
            };
            return minutes
                .filter(|(m, _)| (1..=1440).contains(m))
                .map(|(m, n)| hit(n, Kind::Time, Set::FromNow(m)))?;
        }
        let (j, prefixed) = match word {
            "at" | "from" | "@" => (i + 1, true),
            _ => (i, false),
        };
        let lead = j - i;
        let from = word == "from";
        // A range in one word: "3-4pm", "14:00-15:30", "9-5".
        if self.free(j)
            && let Some((left, right)) = self.toks[j].lower.split_once('-')
            && let (Some(a), Some(b)) = (tm_of(left, false), tm_of(right, false))
        {
            // "10-11 pm": the suffix is a word of its own.
            let (b, tail) = match (b.pm, self.lower(j + 1)) {
                (None, "pm" | "p.m") if (1..=12).contains(&b.hour) => (
                    Tm {
                        pm: Some(true),
                        explicit: true,
                        ..b
                    },
                    1,
                ),
                (None, "am" | "a.m") if (1..=12).contains(&b.hour) => (
                    Tm {
                        pm: Some(false),
                        explicit: true,
                        ..b
                    },
                    1,
                ),
                _ => (b, 0),
            };
            let said = prefixed || a.explicit || b.explicit;
            if (said || (!self.guarded(j) && !self.is_month(j + 1)))
                && !self.is_month(j + 1)
                && let Some((start, end)) = resolve_range(a, b)
            {
                return hit(
                    lead + 1 + tail,
                    Kind::Time,
                    Set::Clock(RawClock::Range(start, end)),
                );
            }
        }
        let (first, used) = self.read_tm(j, prefixed)?;
        // A range in several words: "9 to 5", "from 14:00 to 15:30".
        let connector = j + used;
        if matches!(self.lower(connector), "to" | "-" | "until" | "till" | "til")
            && let Some((second, used2)) = self.read_tm(connector + 1, prefixed)
        {
            let said = prefixed || first.explicit || second.explicit;
            if (said || !self.guarded(j))
                && !(self.is_month(connector + 1 + used2))
                && let Some((start, end)) = resolve_range(first, second)
            {
                return hit(
                    lead + used + 1 + used2,
                    Kind::Time,
                    Set::Clock(RawClock::Range(start, end)),
                );
            }
        }
        if from && !first.explicit {
            return None;
        }
        if first.explicit || (prefixed && !from && self.bare_ok(j + used)) {
            // "at 9" is a time, "at 5th Avenue" is not (it is no number).
            return hit(lead + used, Kind::Time, Set::Clock(RawClock::At(first)));
        }
        None
    }

    fn m_daypart(&self, i: usize) -> Option<Hit> {
        if !self.is_event() || !self.free(i) {
            return None;
        }
        // "this morning", "in the morning", "early evening"
        let (lead, word) = match self.lower(i) {
            "this" | "early" | "late" => (1, self.lower(i + 1)),
            "in" if self.lower(i + 1) == "the" => (2, self.lower(i + 2)),
            word => (0, word),
        };
        let (pm, time) = match word {
            "morning" => (false, clock_time(9, 0)),
            "afternoon" => (true, clock_time(14, 0)),
            "evening" => (true, clock_time(18, 0)),
            _ => return None,
        };
        if self.ctx.off.has(Kind::Time) || (self.daypart.is_some() && !self.probing.get()) {
            return None;
        }
        let end = i + lead + 1;
        let said = lead > 0 || self.follows_a_day(i) || self.ends_the_title(end);
        said.then(|| hit(lead + 1, Kind::Time, Set::Daypart(pm, time)))?
    }

    /// Whether the word before `i` was read as a day or a time.
    fn follows_a_day(&self, i: usize) -> bool {
        i > 0
            && self.parts.last().is_some_and(|part| {
                matches!(part.kind, Kind::Date | Kind::Time)
                    && part.range.end == self.toks[i - 1].core.end
            })
    }

    // ---- days ----

    /// A day at `j`, without a leading "on". The number of words used.
    /// `loose`: a short weekday name needs no company.
    fn day_at(&self, j: usize, loose: bool) -> Option<(Day, usize)> {
        if !self.free(j) {
            return None;
        }
        let today = self.ctx.today;
        let word = self.toks[j].lower.clone();
        let on = |date: NaiveDate, n: usize| Some((Day::On(date), n));
        match word.as_str() {
            "today" => return on(today, 1),
            "tomorrow" | "tmr" | "tmrw" | "tmw" => return on(today + TimeDelta::days(1), 1),
            "this" | "next" => {
                let next = word == "next";
                if let Some((weekday, _)) = weekday_of(self.lower(j + 1)) {
                    let date = if next {
                        next_week_of(today, self.ctx.week_start, weekday)
                    } else {
                        coming(today, weekday)
                    };
                    return on(date, 2);
                }
                if next {
                    match self.lower(j + 1) {
                        "week" => return on(today + TimeDelta::days(7), 2),
                        "month" => return on(today.checked_add_months(Months::new(1))?, 2),
                        _ => {}
                    }
                }
                return None;
            }
            "in" => {
                let (amount, unit_at) = match self.lower(j + 1) {
                    "a" | "an" => (1, j + 2),
                    n if all_digits(n) && n.len() <= 3 => (n.parse::<u32>().ok()?, j + 2),
                    _ => return None,
                };
                let date = match self.lower(unit_at) {
                    "day" | "days" => today + TimeDelta::days(i64::from(amount)),
                    "week" | "weeks" => today + TimeDelta::days(i64::from(amount) * 7),
                    "month" | "months" => today.checked_add_months(Months::new(amount))?,
                    _ => return None,
                };
                return on(date, unit_at + 1 - j);
            }
            _ => {}
        }
        let core = word.as_str();
        // 2027-01-05
        if core.len() == 10
            && let Ok(date) = NaiveDate::parse_from_str(core, "%Y-%m-%d")
        {
            return on(date, 1);
        }
        // 24/12, 24/12/2026
        if core.contains('/')
            && let Some(date) = self.slash_date(j, loose)
        {
            return on(date, 1);
        }
        // mon-wed, 24-27 dec, dec 24-27
        if self.is_event()
            && let Some((a, b)) = core.split_once('-')
        {
            if let (Some((from, _)), Some((to, _))) = (weekday_of(a), weekday_of(b)) {
                let first = coming(today, from);
                let last = first + TimeDelta::days(weekday_offset(from, to));
                return Some((Day::Span(first, last), 1));
            }
            if let (Some(d1), Some(d2), Some(month)) = (
                day_number(a),
                day_number(b),
                self.lower(j + 1)
                    .parse::<String>()
                    .ok()
                    .and_then(|m| month_of(&m)),
            ) {
                let first = next_occurrence(today, month, d1)?;
                let last = NaiveDate::from_ymd_opt(first.year(), month, d2)?;
                return (last >= first).then_some((Day::Span(first, last), 2));
            }
        }
        if self.is_event()
            && let Some(month) = month_of(core)
            && let Some((a, b)) = self.lower(j + 1).split_once('-')
            && let (Some(d1), Some(d2)) = (day_number(a), day_number(b))
        {
            let first = next_occurrence(today, month, d1)?;
            let last = NaiveDate::from_ymd_opt(first.year(), month, d2)?;
            return (last >= first).then_some((Day::Span(first, last), 2));
        }
        // 24 dec [2026], 24th december
        if let Some(day) = day_number(core)
            && let Some(month) = month_of(self.lower(j + 1))
        {
            return self.dated(j, day, month);
        }
        // dec 24 [2026], december 24th
        if let Some(month) = month_of(core)
            && let Some(day) = day_number(self.lower(j + 1))
        {
            return self.dated(j, day, month);
        }
        // fri, friday
        if let Some((weekday, spelled)) = weekday_of(core) {
            let original = &self.text[self.toks[j].core.clone()];
            let next = j + 1;
            // "Fri 25 Dec": the name only decorates the date.
            if let Some((date, used)) = self.day_at(next, true)
                && matches!(date, Day::On(_))
                && (day_number(self.lower(next)).is_some()
                    || month_of(self.lower(next)).is_some()
                    || self.toks[next].lower.contains(['-', '/']))
            {
                return Some((date, 1 + used));
            }
            let upper = original.len() > 1 && original == original.to_uppercase();
            let said = spelled
                || loose
                || (!upper
                    && (self.followed_by_when(next)
                        || (is_safe_short(core) && next >= self.toks.len())));
            if said {
                return on(coming(today, weekday), 1);
            }
        }
        None
    }

    /// Whether a day, a time or a length starts at `j`.
    fn followed_by_when(&self, j: usize) -> bool {
        if !self.free(j) {
            return false;
        }
        self.probing.set(true);
        let found = self.m_time(j).is_some()
            || self.m_length(j).is_some()
            || self.m_repeat(j).is_some()
            || self.day_at(j, false).is_some_and(|(d, _)| {
                // "sat sun" is not a date.
                !matches!(d, Day::On(_)) || weekday_of(self.lower(j)).is_none()
            });
        self.probing.set(false);
        found
    }

    /// A day and a month in the words from `j`, with a year after them.
    fn dated(&self, j: usize, day: u32, month: u32) -> Option<(Day, usize)> {
        let year = year_of(self.lower(j + 2));
        let date = match year {
            Some(year) => NaiveDate::from_ymd_opt(year, month, day)?,
            None => next_occurrence(self.ctx.today, month, day)?,
        };
        Some((Day::On(date), 2 + usize::from(year.is_some())))
    }

    /// A date written `24/12` or `24/12/2026`. Day first, unless only
    /// month first makes a date. When both numbers could be either, it is a
    /// date only where a date is said (`on`) or something follows that
    /// needs one, so that "add 1/2 cup" stays text.
    fn slash_date(&self, j: usize, loose: bool) -> Option<NaiveDate> {
        let word = &self.toks[j].lower;
        let pieces: Vec<&str> = word.split('/').collect();
        if !(2..=3).contains(&pieces.len()) || !pieces.iter().all(|p| all_digits(p)) {
            return None;
        }
        let (a, b): (u32, u32) = (pieces[0].parse().ok()?, pieces[1].parse().ok()?);
        let (day, month) = if b <= 12 { (a, b) } else { (b, a) };
        if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
            return None;
        }
        let ambiguous = a <= 12 && b <= 12 && a != b;
        if ambiguous
            && pieces.len() == 2
            && !loose
            && j + 1 < self.toks.len()
            && !self.followed_by_when(j + 1)
        {
            return None;
        }
        match pieces.get(2) {
            Some(year) => {
                let year: i32 = year.parse().ok()?;
                let year = if year < 100 { year + 2000 } else { year };
                NaiveDate::from_ymd_opt(year, month, day)
            }
            None => next_occurrence(self.ctx.today, month, day),
        }
    }

    fn m_day(&self, i: usize) -> Option<Hit> {
        if !self.open(Kind::Date) || !self.free(i) {
            return None;
        }
        if self.lower(i) == "tonight" && self.is_event() {
            return hit(1, Kind::Date, Set::Tonight(self.ctx.today));
        }
        let on = self.lower(i) == "on";
        let (j, lead) = if on { (i + 1, 1) } else { (i, 0) };
        let (day, used) = self.day_at(j, on)?;
        if !self.is_event() && matches!(day, Day::Span(..)) {
            return None;
        }
        hit(lead + used, Kind::Date, Set::Day(day))
    }

    // ---- places ----

    fn m_place(&self, i: usize) -> Option<Hit> {
        if !self.is_event() || !self.open(Kind::Place) || !self.free(i) {
            return None;
        }
        let word = &self.text[self.toks[i].core.clone()];
        let (first, at_sign) = if self.toks[i].lower == "at" {
            (i + 1, false)
        } else if word == "@" {
            (i + 1, true)
        } else if word.starts_with('@') && word.len() > 1 {
            (i, true)
        } else {
            return None;
        };
        if !self.free(first) {
            return None;
        }
        let start = if self.toks[first].lower.starts_with('@') {
            self.toks[first].core.start + 1
        } else {
            self.toks[first].core.start
        };
        // A place used before is taken as it was written.
        let known = self
            .ctx
            .places
            .iter()
            .filter_map(|place| {
                let words: Vec<String> = place.split_whitespace().map(str::to_lowercase).collect();
                let spelled: Vec<&str> = (first..first + words.len())
                    .map(|k| {
                        if k == first {
                            self.toks[k].lower.trim_start_matches('@')
                        } else {
                            self.lower(k)
                        }
                    })
                    .collect();
                (!words.is_empty() && words.iter().map(String::as_str).eq(spelled.iter().copied()))
                    .then_some((words.len(), place.clone()))
            })
            .max_by_key(|(n, _)| *n);
        if let Some((n, place)) = known {
            return hit(first + n - i, Kind::Place, Set::Place(place));
        }
        let head = &self.toks[first];
        let after_the = |k: usize| -> bool {
            self.lower(k) == "the"
                && matches!(
                    self.lower(k + 1),
                    "office"
                        | "gym"
                        | "park"
                        | "pub"
                        | "library"
                        | "studio"
                        | "station"
                        | "airport"
                        | "hospital"
                        | "clinic"
                        | "restaurant"
                        | "bar"
                        | "mall"
                        | "beach"
                        | "cinema"
                        | "theatre"
                        | "theater"
                        | "cafe"
                        | "café"
                )
        };
        let plausible = at_sign
            || head.upper_start
            || head.digit_start
            || matches!(head.lower.as_str(), "home" | "work")
            || after_the(first);
        // "at 1pm" is a time even where times are not read.
        let numeric = tm_of(&head.lower, true).is_some() || all_digits(&head.lower);
        if !plausible || head.lower.is_empty() || (numeric && !at_sign) {
            return None;
        }
        // The words of the place run up to whatever else is understood.
        let mut end = first + 1;
        while self.free(end) && self.lower(end) != "with" && !self.probe(end) {
            end += 1;
        }
        let place = self.text[start..self.toks[end - 1].core.end].to_owned();
        if place.is_empty() {
            return None;
        }
        hit(end - i, Kind::Place, Set::Place(place))
    }

    // ---- putting it together ----

    /// Everything but a place, ignoring what is already read.
    fn hit_without_place(&self, i: usize) -> Option<Hit> {
        self.m_calendar(i)
            .or_else(|| self.m_reminder(i))
            .or_else(|| self.m_email(i))
            .or_else(|| self.m_meet(i))
            .or_else(|| self.m_all_day(i))
            .or_else(|| self.m_repeat(i))
            .or_else(|| self.m_length(i))
            .or_else(|| self.m_time(i))
            .or_else(|| self.m_daypart(i))
            .or_else(|| self.m_day(i))
            .or_else(|| self.m_people(i))
    }

    fn probe(&self, i: usize) -> bool {
        let before = self.probing.replace(true);
        let found = self.hit_without_place(i).is_some();
        self.probing.set(before);
        found
    }

    fn hit_at(&self, i: usize) -> Option<Hit> {
        self.hit_without_place(i).or_else(|| self.m_place(i))
    }

    fn mark(&mut self, from: usize, n: usize, kind: Kind, keep: bool) {
        let range = self.toks[from].core.start..self.toks[from + n - 1].core.end;
        for slot in &mut self.taken[from..from + n] {
            *slot = true;
        }
        self.parts.push(Part { kind, range, keep });
    }

    fn apply(&mut self, i: usize, hit: Hit) {
        let Hit { n, kind, keep, set } = hit;
        match set {
            Set::Day(day) => self.day = Some(day),
            Set::Tonight(date) => {
                self.day = Some(Day::On(date));
                if !self.ctx.off.has(Kind::Time) && self.daypart.is_none() {
                    self.daypart = Some((true, clock_time(19, 0)));
                }
            }
            Set::Clock(clock) => self.clock = Some(clock),
            Set::FromNow(minutes) => {
                // To the nearest five minutes, as a person would say it.
                let now = self.ctx.today.and_time(self.ctx.now) + TimeDelta::minutes(minutes);
                let rounded = (now.time().hour() * 60 + now.time().minute() + 2) / 5 * 5;
                let mut at =
                    now.date().and_time(NaiveTime::MIN) + TimeDelta::minutes(i64::from(rounded));
                // Rounding down must not land at or before now, or the plan
                // would call it tomorrow.
                if at <= self.ctx.today.and_time(self.ctx.now) {
                    at += TimeDelta::minutes(5);
                }
                self.clock = Some(RawClock::At(Tm {
                    hour: at.time().hour(),
                    minute: at.time().minute(),
                    pm: None,
                    explicit: true,
                    exact: true,
                }));
                if self.day.is_none()
                    && !self.ctx.off.has(Kind::Date)
                    && at.date() != self.ctx.today
                {
                    self.day = Some(Day::On(at.date()));
                }
            }
            Set::Daypart(pm, time) => self.daypart = Some((pm, time)),
            Set::Length(minutes) => self.length = Some(minutes),
            Set::Repeat(rule) => self.repeat = Some(rule),
            Set::Until(date) => self.until = Some((date, self.parts.len())),
            Set::Count(count) => self.count = Some((count, self.parts.len())),
            Set::Place(place) => self.place = Some(place),
            Set::Guests(people) => {
                for person in people {
                    if !self
                        .guests
                        .iter()
                        .any(|g| g.email.eq_ignore_ascii_case(&person.email))
                    {
                        self.guests.push(person);
                    }
                }
            }
            Set::Calendar(ix) => self.calendar = Some(ix),
            Set::Reminder(minutes) => self.reminder = Some(minutes),
            Set::Meet => self.meet = true,
            Set::AllDay => self.all_day = true,
        }
        self.mark(i, n, kind, keep);
    }

    fn scan(&mut self) {
        let mut i = 0;
        while i < self.toks.len() {
            if self.taken[i] || self.toks[i].quoted || self.toks[i].lower.is_empty() {
                i += 1;
                continue;
            }
            match self.hit_at(i) {
                Some(hit) => {
                    let n = hit.n;
                    self.apply(i, hit);
                    i += n;
                }
                None => i += 1,
            }
        }
    }
}

/// Reads `text` as one line.
pub fn read(text: &str, ctx: &Context) -> Quick {
    let (toks, marks) = tokenize(text);
    let taken = vec![false; toks.len()];
    let mut reader = Reader {
        text,
        ctx,
        toks,
        probing: Cell::new(false),
        day: None,
        clock: None,
        daypart: None,
        length: None,
        repeat: None,
        until: None,
        count: None,
        place: None,
        guests: Vec::new(),
        calendar: None,
        reminder: None,
        meet: false,
        all_day: false,
        parts: Vec::new(),
        taken,
    };
    if ctx.mode == Mode::Task {
        reader.scan_task();
    } else {
        reader.scan();
    }
    reader.finish(&marks)
}

impl Reader<'_> {
    /// A task has a day and a list, nothing else.
    fn scan_task(&mut self) {
        let mut i = 0;
        while i < self.toks.len() {
            if self.taken[i] || self.toks[i].quoted || self.toks[i].lower.is_empty() {
                i += 1;
                continue;
            }
            match self.m_calendar(i).or_else(|| self.m_day(i)) {
                Some(hit) => {
                    let n = hit.n;
                    self.apply(i, hit);
                    i += n;
                }
                None => i += 1,
            }
        }
    }

    fn finish(mut self, marks: &[Range<usize>]) -> Quick {
        // The end of a rule means something only to a rule.
        let mut drop_parts: Vec<usize> = Vec::new();
        let mut rule = self.repeat.take();
        match (&mut rule, self.until, self.count) {
            (Some(rule), until, count) => {
                if let Some((date, _)) = until {
                    rule.end = End::Until(date);
                } else if let Some((n, _)) = count {
                    rule.end = End::Count(n);
                }
                // One end only: the other's words go back to the title.
                if until.is_some() {
                    drop_parts.extend(count.map(|(_, ix)| ix));
                }
            }
            (None, until, count) => {
                drop_parts.extend(until.map(|(_, ix)| ix));
                drop_parts.extend(count.map(|(_, ix)| ix));
            }
        }
        let mut parts = Vec::new();
        for (ix, part) in self.parts.drain(..).enumerate() {
            if !drop_parts.contains(&ix) {
                parts.push(part);
            }
        }
        let lean = self.daypart.map(|(pm, _)| pm);
        let clock = match self.clock {
            Some(RawClock::At(tm)) => Some(Clock::At(resolve_tm(tm, lean))),
            Some(RawClock::Range(a, b)) => Some(Clock::Between(a, b)),
            None => self.daypart.map(|(_, time)| Clock::At(time)),
        };
        // The words of the title: what is not understood, tidied.
        let mut removed: Vec<Range<usize>> = Vec::new();
        for part in &parts {
            if !part.keep {
                removed.push(self.removal(part));
            }
        }
        let title = tidy(self.text, &removed, marks);
        Quick {
            mode: self.ctx.mode,
            title,
            parts,
            day: self.day,
            clock,
            length: self.length,
            repeat: rule,
            place: self.place,
            guests: self.guests,
            calendar: self.calendar,
            reminder: self.reminder,
            meet: self.meet,
            all_day: self.all_day,
        }
    }

    /// The whole words of a part, with the punctuation hanging on them.
    fn removal(&self, part: &Part) -> Range<usize> {
        let first = self.toks.iter().find(|t| t.core.start == part.range.start);
        let last = self.toks.iter().find(|t| t.core.end == part.range.end);
        match (first, last) {
            (Some(first), Some(last)) => first.span.start..last.span.end,
            _ => part.range.clone(),
        }
    }
}

/// `text` without the ranges in `removed`, which are whole words, and without
/// the quote marks in `marks`, as one line of single spaces.
fn tidy(text: &str, removed: &[Range<usize>], marks: &[Range<usize>]) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut cuts: Vec<(&Range<usize>, bool)> = removed
        .iter()
        .map(|r| (r, true))
        .chain(marks.iter().map(|r| (r, false)))
        .collect();
    cuts.sort_by_key(|(r, _)| r.start);
    let mut last = 0;
    for (range, apart) in cuts {
        if range.start >= last {
            kept.push_str(&text[last..range.start]);
            // A removed word separates what is on either side.
            if apart {
                kept.push(' ');
            }
        }
        last = last.max(range.end);
    }
    kept.push_str(&text[last..]);
    kept.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches(|c: char| matches!(c, ',' | ';' | ':' | '-' | '–' | '—'))
        .trim()
        .to_owned()
}

// ---------------------------------------------------------------------------
// Words for a choice, to be read again

/// A day in the fewest words that read back as it: "today", "fri", "24 dec".
pub fn day_words(date: NaiveDate, today: NaiveDate) -> String {
    let ahead = (date - today).num_days();
    match ahead {
        0 => "today".into(),
        1 => "tomorrow".into(),
        2..=6 => date.format("%A").to_string().to_lowercase(),
        _ if date.year() == today.year() || (date - today).num_days() < 300 => {
            date.format("%-d %b").to_string().to_lowercase()
        }
        _ => date.format("%-d %b %Y").to_string().to_lowercase(),
    }
}

/// A time that reads back as it: "3pm", "9:30", "15:45".
pub fn time_words(time: NaiveTime) -> String {
    let (hour, minute) = (time.hour(), time.minute());
    match (hour, minute) {
        (0, 0) => "midnight".into(),
        (12, 0) => "noon".into(),
        (h, 0) => {
            let h12 = if h % 12 == 0 { 12 } else { h % 12 };
            format!("{h12}{}", if h < 12 { "am" } else { "pm" })
        }
        (h, m) => format!("{h:02}:{m:02}"),
    }
}

/// A length that reads back as it: "for 45m", "for 1h30".
pub fn length_words(minutes: i64) -> String {
    let (hours, rest) = (minutes / 60, minutes % 60);
    match (hours, rest) {
        (0, m) => format!("for {m}m"),
        (h, 0) => format!("for {h}h"),
        (h, m) => format!("for {h}h{m:02}"),
    }
}

/// The word that picks calendar `ix` of `names`: the shortest start of its
/// name that no other name starts with, but at least three letters.
pub fn calendar_word(names: &[String], ix: usize) -> Option<String> {
    let normal = |name: &str| -> String {
        name.to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric())
            .collect()
    };
    let mine = normal(names.get(ix)?);
    let others: Vec<String> = names
        .iter()
        .enumerate()
        .filter(|(other, _)| *other != ix)
        .map(|(_, name)| normal(name))
        .collect();
    let chars: Vec<char> = mine.chars().collect();
    (3.min(chars.len())..=chars.len())
        .map(|len| chars[..len].iter().collect::<String>())
        .find(|prefix| {
            !others
                .iter()
                .any(|other| other.starts_with(prefix.as_str()))
        })
        // "work" is a name in full and the start of "workout".
        .or_else(|| (!mine.is_empty()).then_some(mine))
        .map(|prefix| format!("/{prefix}"))
        // A name of no letters or digits (an emoji) is picked by its place.
        .or_else(|| (normal(names.get(ix)?).is_empty()).then(|| format!("/{}", ix + 1)))
}

/// A reminder that reads back as it: "!10m", "!1h", "!2d".
pub fn reminder_words(minutes: u32) -> String {
    match minutes {
        m if m % 10080 == 0 && m > 0 => format!("!{}w", m / 10080),
        m if m % 1440 == 0 && m > 0 => format!("!{}d", m / 1440),
        m if m % 60 == 0 && m > 0 => format!("!{}h", m / 60),
        m => format!("!{m}m"),
    }
}

/// A rule in the words that read back as it, for the presets.
pub fn repeat_words(rule: &Rule) -> Option<String> {
    let every = |unit: &str| {
        if rule.interval > 1 {
            format!("every {} {unit}s", rule.interval)
        } else {
            format!("every {unit}")
        }
    };
    let day = |d: Weekday| format!("{d}").to_lowercase();
    Some(match (&rule.freq, &rule.on) {
        (Freq::Daily, _) => every("day"),
        (Freq::Weekly, On::Start) => every("week"),
        (Freq::Weekly, On::Weekdays(days)) if rule.interval == 1 => {
            let mut sorted = days.clone();
            sorted.sort_by_key(|d| d.num_days_from_monday());
            if sorted
                == [
                    Weekday::Mon,
                    Weekday::Tue,
                    Weekday::Wed,
                    Weekday::Thu,
                    Weekday::Fri,
                ]
            {
                "every weekday".into()
            } else {
                let words: Vec<String> = sorted.into_iter().map(day).collect();
                format!("every {}", words.join(" and "))
            }
        }
        (Freq::Monthly, On::Start) => every("month"),
        (Freq::Yearly, _) => every("year"),
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
