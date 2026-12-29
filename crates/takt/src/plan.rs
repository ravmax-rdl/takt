//! Putting open tasks into free time. Pure: no GPUI types, no clock.
//!
//! The rules, which make the same input give the same plan:
//!
//! 1. **Which tasks.** Open tasks that are not already planned (an event made
//!    from them exists from now on, or they were put on a time still to come),
//!    have a title, and are not the parent of open subtasks (the subtasks are
//!    the work). A task with an estimate
//!    ("~45m", "(1h)", "1h30" in its title or notes) takes that long, one
//!    without takes `block_minutes`. No task takes longer than `max_minutes`
//!    in one block: a longer one goes into several.
//! 2. **In what order.** First what is overdue, the oldest due date first;
//!    then what is due on the first day of the range; then by due date up to
//!    the range's last day; then, only when asked, what has no date. Within
//!    one tier, in the order of the lists and, inside a list, of the list. A
//!    task due after the range is left alone.
//! 3. **Where.** One task at a time, in that order, each into the earliest
//!    free slot it fits whole. Free slots are the working hours of the range
//!    without events (which keep `break_minutes` free around them, as does
//!    every block this puts down) and without the blocks the user pinned,
//!    and today's start at `now`.
//! 4. **When it does not fit whole.** Tasks that are longer than `max_minutes`
//!    or than any slot go into parts, each at least 25 minutes (the last one
//!    too) and at most `max_minutes`, into the earliest slots that take one.
//!    When the parts do not all fit, nothing of the task is placed, and it is
//!    left out with the reason.
//! 5. **Pinned blocks.** A block the user placed by hand stays where it is
//!    and counts as busy for the rest. Time already pinned for a task is
//!    taken off what is left to place for it. A task the user dropped is not
//!    planned at all.

use std::collections::HashSet;
use std::ops::Range;

use chrono::{DateTime, Datelike as _, NaiveDate, TimeDelta, Utc, Weekday};
use chrono_tz::Tz;

use crate::config::PlanSettings;
use crate::entry::format_minutes;
use crate::free::{Span, WorkHours, free_slots, merge, padded};
use crate::tasks::{PanelList, TaskRef};

/// The shortest piece a task is split into.
pub const MIN_PART_MINUTES: u32 = 25;
/// The shortest estimate that counts; a shorter one is a mistake.
const MIN_ESTIMATE: u32 = 5;
/// The longest, twelve hours.
const MAX_ESTIMATE: u32 = 12 * 60;

// ---- Estimates ----

/// A time written in a task's text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Estimate {
    pub minutes: u32,
    /// Where it is written, delimiters included, as bytes of the text.
    pub range: Range<usize>,
}

/// Reads "45m", "1h", "1h30", "1h 30m", "1.5h", "90min", "2 hrs" and the like,
/// with nothing around them.
fn parse_amount(text: &str) -> Option<u32> {
    let text = text.trim();
    let digits_end = |s: &str, dot: bool| {
        s.char_indices()
            .find(|(_, c)| !(c.is_ascii_digit() || (dot && *c == '.')))
            .map_or(s.len(), |(ix, _)| ix)
    };
    let end = digits_end(text, true);
    let (number, rest) = text.split_at(end);
    if number.is_empty() {
        return None;
    }
    let rest = rest.trim_start();
    let unit_len = rest
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(rest.len());
    let (unit, after) = rest.split_at(unit_len);
    let unit = unit.to_ascii_lowercase();
    let minutes_unit = |unit: &str| matches!(unit, "m" | "min" | "mins" | "minute" | "minutes");
    let total = match unit.as_str() {
        "h" | "hr" | "hrs" | "hour" | "hours" => {
            let hours: f64 = number.parse().ok()?;
            let mut minutes = (hours * 60.).round() as u32;
            let after = after.trim_start();
            if !after.is_empty() {
                let end = digits_end(after, false);
                let (extra, tail) = after.split_at(end);
                if extra.is_empty() || number.contains('.') {
                    return None;
                }
                let tail = tail.trim().to_ascii_lowercase();
                if !(tail.is_empty() || minutes_unit(&tail)) {
                    return None;
                }
                minutes += extra.parse::<u32>().ok().filter(|m| *m < 60)?;
            }
            minutes
        }
        unit if minutes_unit(unit) && after.trim().is_empty() && !number.contains('.') => {
            number.parse().ok()?
        }
        _ => return None,
    };
    (MIN_ESTIMATE..=MAX_ESTIMATE)
        .contains(&total)
        .then_some(total)
}

/// The first estimate written in `text`: after a `~`, in parentheses, or as
/// hours and minutes run together ("1h30"). A bare "45m" is not taken, since
/// it may be anything.
pub fn find_estimate(text: &str) -> Option<Estimate> {
    let mut before: Option<char> = None;
    for (ix, c) in text.char_indices() {
        let boundary = before.is_none_or(|b| b.is_whitespace() || b == '(');
        match c {
            '~' if boundary => {
                let body: String = text[ix + 1..]
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '.')
                    .collect();
                if let Some(minutes) = parse_amount(&body) {
                    return Some(Estimate {
                        minutes,
                        range: ix..ix + 1 + body.len(),
                    });
                }
            }
            '(' => {
                if let Some(close) = text[ix..].find(')')
                    && let Some(minutes) = parse_amount(&text[ix + 1..ix + close])
                    && close <= 16
                {
                    return Some(Estimate {
                        minutes,
                        range: ix..ix + close + 1,
                    });
                }
            }
            c if c.is_ascii_digit() && boundary => {
                let word: String = text[ix..]
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric())
                    .collect();
                // Hours and minutes together only: "1h30", "2h15m".
                let together = word.split_once(['h', 'H']).is_some_and(|(hours, rest)| {
                    !hours.is_empty()
                        && hours.chars().all(|c| c.is_ascii_digit())
                        && rest.starts_with(|c: char| c.is_ascii_digit())
                });
                if together && let Some(minutes) = parse_amount(&word) {
                    return Some(Estimate {
                        minutes,
                        range: ix..ix + word.len(),
                    });
                }
            }
            _ => {}
        }
        before = Some(c);
    }
    None
}

/// The task's estimate: the one in its title, else the one in its notes.
pub fn estimate_of(title: &str, notes: &str) -> Option<u32> {
    find_estimate(title)
        .or_else(|| find_estimate(notes))
        .map(|e| e.minutes)
}

/// The title without its estimate, which is shown on its own.
pub fn strip_estimate(title: &str) -> String {
    let Some(estimate) = find_estimate(title) else {
        return title.to_owned();
    };
    let (head, tail) = (&title[..estimate.range.start], &title[estimate.range.end..]);
    let joined = format!("{} {}", head.trim_end(), tail.trim_start());
    let stripped = joined.trim();
    if stripped.is_empty() {
        // A title that is only an estimate keeps it.
        title.to_owned()
    } else {
        stripped.to_owned()
    }
}

// ---- Planning ----

/// A task that may be planned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub task: TaskRef,
    /// Without its estimate.
    pub title: String,
    pub minutes: u32,
    pub due: Option<NaiveDate>,
    /// Which list, then where in it.
    pub order: (usize, usize),
}

/// The open tasks of `lists` that may be planned; see rule 1.
pub fn candidates(
    lists: &[PanelList],
    block_minutes: u32,
    planned: &HashSet<TaskRef>,
) -> Vec<Candidate> {
    let mut found = Vec::new();
    for (list_ix, list) in lists.iter().enumerate() {
        for (ix, task) in list.open.iter().enumerate() {
            let has_subtasks = list
                .open
                .get(ix + 1)
                .is_some_and(|next| next.depth > task.depth);
            if has_subtasks || planned.contains(&task.task) || task.title.trim().is_empty() {
                continue;
            }
            found.push(Candidate {
                task: task.task.clone(),
                title: strip_estimate(task.title.trim()),
                minutes: estimate_of(&task.title, &task.notes)
                    .unwrap_or(block_minutes)
                    .max(MIN_ESTIMATE),
                due: task.due,
                order: (list_ix, ix),
            });
        }
    }
    found
}

/// A block the user put somewhere by hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pin {
    pub task: TaskRef,
    pub title: String,
    pub span: Span,
}

/// What a plan needs.
pub struct PlanInput<'a> {
    pub candidates: &'a [Candidate],
    /// What the events block, merged and not yet padded.
    pub busy: &'a [Span],
    /// The range's first and last day, both included.
    pub days: (NaiveDate, NaiveDate),
    pub now: DateTime<Utc>,
    pub tz: Tz,
    pub hours: &'a WorkHours,
    pub break_minutes: u32,
    pub max_minutes: u32,
    pub include_undated: bool,
    pub pins: &'a [Pin],
    /// Tasks the user dropped from the plan.
    pub dropped: &'a HashSet<TaskRef>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    pub task: TaskRef,
    pub title: String,
    pub span: Span,
    /// "Part 2 of 3" of a task that was split.
    pub part: Option<(u32, u32)>,
    /// Put there by the user.
    pub pinned: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    /// The task needs `needed` minutes in blocks that fit; `free` is what
    /// there is of time that could hold a part.
    NoRoom { needed: u32, free: u32 },
}

impl Why {
    pub fn text(&self) -> String {
        match self {
            Why::NoRoom { needed, free } => format!(
                "needs {}, {} free",
                format_minutes(i64::from(*needed)),
                format_minutes(i64::from(*free))
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftOut {
    pub task: TaskRef,
    pub title: String,
    pub why: Why,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Plan {
    /// In time order.
    pub placements: Vec<Placement>,
    pub left_out: Vec<LeftOut>,
}

impl Plan {
    /// Minutes of work placed.
    pub fn minutes(&self) -> i64 {
        self.placements.iter().map(|p| p.span.minutes()).sum()
    }

    /// How many tasks the placements belong to.
    pub fn tasks(&self) -> usize {
        self.placements
            .iter()
            .map(|p| &p.task)
            .collect::<HashSet<_>>()
            .len()
    }
}

/// Which part of the order a task is in.
fn tier(candidate: &Candidate, first_day: NaiveDate) -> u8 {
    match candidate.due {
        Some(due) if due < first_day => 0,
        Some(due) if due == first_day => 1,
        Some(_) => 2,
        None => 3,
    }
}

/// Takes `minutes` off the start of the slot `ix`, leaving `gap` minutes
/// before what is left.
fn take_from(slots: &mut Vec<Span>, ix: usize, minutes: u32, gap: u32) -> Span {
    let slot = slots[ix];
    let taken = Span::new(slot.start, slot.start + TimeDelta::minutes(minutes.into()));
    let rest = Span::new(taken.end + TimeDelta::minutes(gap.into()), slot.end);
    if rest.is_empty() {
        slots.remove(ix);
    } else {
        slots[ix] = rest;
    }
    taken
}

/// Tries to place `need` minutes in whole or in parts; the slots are only
/// changed when it works. Err holds the minutes that could be held at all.
fn place(slots: &mut Vec<Span>, need: u32, max: u32, gap: u32) -> Result<Vec<Span>, u32> {
    let max = max.max(MIN_PART_MINUTES);
    let need_i = i64::from(need);
    if need <= max
        && let Some(ix) = slots.iter().position(|s| s.minutes() >= need_i)
    {
        return Ok(vec![take_from(slots, ix, need, gap)]);
    }
    // In parts, from a copy.
    let mut trial = slots.clone();
    let mut parts = Vec::new();
    let mut left = need;
    let mut ix = 0;
    while left > 0 && ix < trial.len() {
        let room = u32::try_from(trial[ix].minutes()).unwrap_or(u32::MAX);
        let mut chunk = left.min(max).min(room);
        // What is left over must not be a part that is too short.
        if left > chunk && left - chunk < MIN_PART_MINUTES {
            chunk = left.saturating_sub(MIN_PART_MINUTES);
        }
        if chunk == 0 || chunk < MIN_PART_MINUTES.min(left) {
            ix += 1;
            continue;
        }
        parts.push(take_from(&mut trial, ix, chunk, gap));
        left -= chunk;
    }
    if left == 0 {
        *slots = trial;
        Ok(parts)
    } else {
        let free: i64 = slots
            .iter()
            .filter(|s| s.minutes() >= i64::from(MIN_PART_MINUTES))
            .map(|s| s.minutes())
            .sum();
        Err(u32::try_from(free).unwrap_or(u32::MAX))
    }
}

/// Makes the plan; see the module comment for the rules.
pub fn plan(input: &PlanInput) -> Plan {
    let gap = input.break_minutes;
    let (first, last) = input.days;
    let mut blocks: Vec<Span> = padded(input.busy, gap);
    blocks.extend(padded(
        &input.pins.iter().map(|p| p.span).collect::<Vec<_>>(),
        gap,
    ));
    let blocks = merge(blocks);
    let mut slots = Vec::new();
    let mut day = first;
    while day <= last {
        slots.extend(free_slots(
            &blocks,
            day,
            input.hours,
            input.tz,
            input.now,
            5,
        ));
        day += TimeDelta::days(1);
    }

    let mut order: Vec<&Candidate> = input
        .candidates
        .iter()
        .filter(|c| !input.dropped.contains(&c.task))
        .filter(|c| match c.due {
            Some(due) => due <= last,
            None => input.include_undated,
        })
        .collect();
    order.sort_by_key(|c| (tier(c, first), c.due, c.order, c.task.task_id.clone()));

    let mut placements: Vec<Placement> = input
        .pins
        .iter()
        .map(|pin| Placement {
            task: pin.task.clone(),
            title: pin.title.clone(),
            span: pin.span,
            part: None,
            pinned: true,
        })
        .collect();
    let mut left_out = Vec::new();
    for candidate in order {
        let pinned: i64 = input
            .pins
            .iter()
            .filter(|p| p.task == candidate.task)
            .map(|p| p.span.minutes())
            .sum();
        let need = i64::from(candidate.minutes) - pinned;
        let Ok(need) = u32::try_from(need) else {
            continue;
        };
        if need == 0 {
            continue;
        }
        match place(&mut slots, need, input.max_minutes, gap) {
            Ok(spans) => {
                let parts = u32::try_from(spans.len()).unwrap_or(u32::MAX);
                for (ix, span) in spans.into_iter().enumerate() {
                    placements.push(Placement {
                        task: candidate.task.clone(),
                        title: candidate.title.clone(),
                        span,
                        part: (parts > 1).then(|| (ix as u32 + 1, parts)),
                        pinned: false,
                    });
                }
            }
            Err(free) => left_out.push(LeftOut {
                task: candidate.task.clone(),
                title: candidate.title.clone(),
                why: Why::NoRoom { needed: need, free },
            }),
        }
    }
    placements.sort_by_key(|p| (p.span.start, p.span.end, p.task.task_id.clone()));
    // Parts are numbered in time order.
    let mut seen: Vec<(TaskRef, u32)> = Vec::new();
    for placement in &mut placements {
        if let Some((_, total)) = placement.part {
            let count = match seen.iter_mut().find(|(task, _)| *task == placement.task) {
                Some((_, count)) => {
                    *count += 1;
                    *count
                }
                None => {
                    seen.push((placement.task.clone(), 1));
                    1
                }
            };
            placement.part = Some((count, total));
        }
    }
    Plan {
        placements,
        left_out,
    }
}

/// The earliest free slot, over `days` days from `first_day`, that holds
/// `minutes` whole, with `break_minutes` kept free around events. The block
/// starts where the slot does.
pub fn next_slot(
    busy: &[Span],
    first_day: NaiveDate,
    days: u32,
    minutes: u32,
    settings: &PlanSettings,
    tz: Tz,
    now: DateTime<Utc>,
) -> Option<Span> {
    let blocks = merge(padded(busy, settings.break_minutes));
    (0..days).find_map(|n| {
        let day = first_day + TimeDelta::days(n.into());
        free_slots(&blocks, day, &settings.hours, tz, now, minutes)
            .first()
            .map(|slot| Span::new(slot.start, slot.start + TimeDelta::minutes(minutes.into())))
    })
}

/// Where a planned task is, for the tasks panel: "Today 14:00", "Tomorrow
/// 09:30", "Thu 14:00" within the week, else "24 Dec 14:00".
pub fn planned_label(start: DateTime<Utc>, tz: Tz, today: NaiveDate, use_24h: bool) -> String {
    let local = start.with_timezone(&tz);
    let time = crate::entry::format_time(local.time(), use_24h);
    let day = match (local.date_naive() - today).num_days() {
        0 => "Today".to_owned(),
        1 => "Tomorrow".to_owned(),
        2..=6 => local.format("%a").to_string(),
        _ => local.format("%-d %b").to_string(),
    };
    format!("{day} {time}")
}

// ---- Ranges ----

/// How far a plan reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// The first day with working time left.
    Day,
    /// The next working day after that.
    NextDay,
    /// From the first day to the end of its week.
    Week,
}

/// The days a plan of `reach` covers: its first and last day.
pub fn days_for(
    reach: Reach,
    first_day: NaiveDate,
    hours: &WorkHours,
    week_start: Weekday,
) -> (NaiveDate, NaiveDate) {
    match reach {
        Reach::Day => (first_day, first_day),
        Reach::NextDay => {
            let next = hours.next_working_day(first_day).unwrap_or(first_day);
            (next, next)
        }
        Reach::Week => {
            let into = (7 + first_day.weekday().num_days_from_monday()
                - week_start.num_days_from_monday())
                % 7;
            (first_day, first_day + TimeDelta::days(i64::from(6 - into)))
        }
    }
}

/// How the bar says what was planned: "4 tasks · 3h 15m".
pub fn summary(plan: &Plan) -> String {
    let tasks = plan.tasks();
    format!(
        "{} {} · {}",
        tasks,
        if tasks == 1 { "task" } else { "tasks" },
        format_minutes(plan.minutes())
    )
}

/// What did not fit: "Tax return did not fit.", "Tax return and Mow did not
/// fit." or "3 did not fit.". Empty when everything did.
pub fn left_out_text(plan: &Plan) -> String {
    let titles: Vec<&str> = plan.left_out.iter().map(|l| l.title.as_str()).collect();
    match titles.as_slice() {
        [] => String::new(),
        [one] => format!("{one} did not fit."),
        [a, b] => format!("{a} and {b} did not fit."),
        many => format!("{} did not fit.", many.len()),
    }
}

#[cfg(test)]
mod tests {
    use crate::tasks::{Moves, PanelTask};

    use super::*;

    // ---- estimates ----

    #[test]
    fn estimates_are_read_in_the_forms_people_write() {
        let minutes = |text: &str| find_estimate(text).map(|e| e.minutes);
        assert_eq!(minutes("Tax return ~45m"), Some(45));
        assert_eq!(minutes("Tax return ~1h"), Some(60));
        assert_eq!(minutes("Tax return ~1h30"), Some(90));
        assert_eq!(minutes("Tax return ~1.5h"), Some(90));
        assert_eq!(minutes("Tax return (1h)"), Some(60));
        assert_eq!(minutes("Tax return (1h 30m)"), Some(90));
        assert_eq!(minutes("Tax return (90 min)"), Some(90));
        assert_eq!(minutes("Tax return 1h30"), Some(90));
        assert_eq!(minutes("1h15m Tax return"), Some(75));
        assert_eq!(minutes("Write ~2hrs of notes"), Some(120));
    }

    #[test]
    fn things_that_look_like_estimates_but_are_not_are_left_alone() {
        let minutes = |text: &str| find_estimate(text).map(|e| e.minutes);
        assert_eq!(minutes("Call 5m"), None, "a bare unit is no estimate");
        assert_eq!(minutes("Buy 2h batteries"), None);
        assert_eq!(minutes("Fix (the) bug"), None);
        assert_eq!(minutes("Plan ~2m"), None, "under five minutes");
        assert_eq!(minutes("Plan ~99h"), None, "over twelve hours");
        assert_eq!(minutes("Order 12~15m"), None, "a tilde inside a word");
        assert_eq!(minutes("Version 1h99"), None, "minutes below 60");
        assert_eq!(minutes(""), None);
        assert_eq!(minutes("Päivän ~30m 日本語"), Some(30), "non-ASCII text");
    }

    #[test]
    fn the_title_without_its_estimate_has_tidy_spaces() {
        assert_eq!(strip_estimate("Tax return ~45m"), "Tax return");
        assert_eq!(strip_estimate("(1h) Tax return"), "Tax return");
        assert_eq!(strip_estimate("Write (2h) for Bob"), "Write for Bob");
        assert_eq!(strip_estimate("Tax return"), "Tax return");
        assert_eq!(strip_estimate("~45m"), "~45m", "never an empty title");
    }

    #[test]
    fn the_title_wins_over_the_notes() {
        assert_eq!(estimate_of("A ~30m", "about 2h30"), Some(30));
        assert_eq!(estimate_of("A", "takes ~1h"), Some(60));
        assert_eq!(estimate_of("A", "no idea"), None);
    }

    // ---- planning ----

    fn d(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
    }

    fn at(day: u32, hour: u32, minute: u32) -> DateTime<Utc> {
        d(day).and_hms_opt(hour, minute, 0).unwrap().and_utc()
    }

    fn task(id: &str) -> TaskRef {
        TaskRef {
            account_id: "acc".into(),
            list_id: "L".into(),
            task_id: id.into(),
        }
    }

    fn candidate(id: &str, minutes: u32, due: Option<NaiveDate>, order: usize) -> Candidate {
        Candidate {
            task: task(id),
            title: id.to_uppercase(),
            minutes,
            due,
            order: (0, order),
        }
    }

    struct Setup {
        candidates: Vec<Candidate>,
        busy: Vec<Span>,
        days: (NaiveDate, NaiveDate),
        now: DateTime<Utc>,
        include_undated: bool,
        pins: Vec<Pin>,
        dropped: HashSet<TaskRef>,
        break_minutes: u32,
        max_minutes: u32,
    }

    impl Setup {
        /// Thursday 24 December 2026 at 08:00, for that day.
        fn new(candidates: Vec<Candidate>) -> Self {
            Self {
                candidates,
                busy: Vec::new(),
                days: (d(24), d(24)),
                now: at(24, 8, 0),
                include_undated: false,
                pins: Vec::new(),
                dropped: HashSet::new(),
                break_minutes: 5,
                max_minutes: 120,
            }
        }

        fn plan(&self) -> Plan {
            plan(&PlanInput {
                candidates: &self.candidates,
                busy: &self.busy,
                days: self.days,
                now: self.now,
                tz: chrono_tz::UTC,
                hours: &WorkHours::default(),
                break_minutes: self.break_minutes,
                max_minutes: self.max_minutes,
                include_undated: self.include_undated,
                pins: &self.pins,
                dropped: &self.dropped,
            })
        }
    }

    fn titles(plan: &Plan) -> Vec<String> {
        plan.placements.iter().map(|p| p.title.clone()).collect()
    }

    fn times(plan: &Plan) -> Vec<(String, String)> {
        plan.placements
            .iter()
            .map(|p| {
                (
                    p.span.start.format("%d %H:%M").to_string(),
                    p.span.end.format("%H:%M").to_string(),
                )
            })
            .collect()
    }

    #[test]
    fn overdue_comes_first_then_today_then_by_date_and_undated_only_when_asked() {
        let mut setup = Setup::new(vec![
            candidate("undated", 30, None, 0),
            candidate("later", 30, Some(d(30)), 1),
            candidate("today", 30, Some(d(24)), 2),
            candidate("old", 30, Some(d(20)), 3),
            candidate("older", 30, Some(d(18)), 4),
            candidate("after", 30, Some(d(29)), 5),
        ]);
        setup.days = (d(24), d(29));
        let plan = setup.plan();
        assert_eq!(titles(&plan), ["OLDER", "OLD", "TODAY", "AFTER"]);
        assert!(plan.left_out.is_empty());
        setup.include_undated = true;
        let plan = setup.plan();
        assert_eq!(
            titles(&plan),
            ["OLDER", "OLD", "TODAY", "AFTER", "UNDATED"],
            "undated last; the one due after the range is left alone"
        );
    }

    #[test]
    fn order_within_a_list_is_kept_and_blocks_leave_a_break() {
        let setup = Setup::new(vec![
            candidate("a", 45, Some(d(24)), 0),
            candidate("b", 30, Some(d(24)), 1),
            candidate("c", 30, Some(d(24)), 2),
        ]);
        let plan = setup.plan();
        assert_eq!(titles(&plan), ["A", "B", "C"]);
        assert_eq!(
            times(&plan),
            [
                ("24 09:00".into(), "09:45".into()),
                ("24 09:50".into(), "10:20".into()),
                ("24 10:25".into(), "10:55".into()),
            ]
        );
        assert_eq!(plan.minutes(), 105);
        assert_eq!(plan.tasks(), 3);
    }

    #[test]
    fn events_are_kept_clear_of_with_a_break_and_small_gaps_are_filled_by_later_tasks() {
        let mut setup = Setup::new(vec![
            candidate("long", 90, Some(d(24)), 0),
            candidate("short", 20, Some(d(24)), 1),
        ]);
        // 09:00-09:30 is free, then a meeting to 10:30, then free.
        setup.busy = vec![Span::new(at(24, 9, 40), at(24, 10, 30))];
        let plan = setup.plan();
        // The 90 minutes do not fit before the meeting, so they go after it;
        // the short one then takes the early gap.
        assert_eq!(
            times(&plan),
            [
                ("24 09:00".into(), "09:20".into()),
                ("24 10:35".into(), "12:05".into()),
            ]
        );
        assert_eq!(titles(&plan), ["SHORT", "LONG"]);
    }

    #[test]
    fn today_starts_at_now() {
        let mut setup = Setup::new(vec![candidate("a", 30, Some(d(24)), 0)]);
        setup.now = at(24, 13, 12);
        let plan = setup.plan();
        assert_eq!(times(&plan), [("24 13:15".into(), "13:45".into())]);
    }

    #[test]
    fn a_task_that_fits_nowhere_is_left_out_with_the_reason() {
        let mut setup = Setup::new(vec![
            candidate("big", 600, Some(d(24)), 0),
            candidate("ok", 30, Some(d(24)), 1),
        ]);
        setup.now = at(24, 15, 0);
        let plan = setup.plan();
        assert_eq!(titles(&plan), ["OK"]);
        assert_eq!(plan.left_out.len(), 1);
        assert_eq!(plan.left_out[0].title, "BIG");
        assert_eq!(plan.left_out[0].why.text(), "needs 10h, 2h 30m free");
        assert_eq!(left_out_text(&plan), "BIG did not fit.");
    }

    #[test]
    fn a_long_task_is_split_into_parts_across_slots() {
        let mut setup = Setup::new(vec![candidate("report", 150, Some(d(24)), 0)]);
        // Free: 09:00-10:00, a meeting, 11:00-17:30.
        setup.busy = vec![Span::new(at(24, 10, 0), at(24, 11, 0))];
        setup.max_minutes = 60;
        let plan = setup.plan();
        let parts: Vec<_> = plan.placements.iter().map(|p| p.part).collect();
        assert_eq!(parts, [Some((1, 3)), Some((2, 3)), Some((3, 3))]);
        assert!(plan.placements.iter().all(|p| p.span.minutes() >= 25));
        assert_eq!(plan.minutes(), 150);
        assert_eq!(plan.tasks(), 1);
        // Never longer than the maximum.
        assert!(plan.placements.iter().all(|p| p.span.minutes() <= 60));
    }

    #[test]
    fn a_task_longer_than_every_slot_goes_into_parts_that_fit() {
        let mut setup = Setup::new(vec![candidate("t", 100, Some(d(24)), 0)]);
        setup.busy = vec![
            Span::new(at(24, 9, 55), at(24, 10, 5)),
            Span::new(at(24, 11, 30), at(24, 17, 30)),
        ];
        // Free, with the breaks: 09:00-09:50 and 10:10-11:25. Neither holds 100.
        let plan = setup.plan();
        assert_eq!(plan.left_out.len(), 0);
        let minutes: Vec<_> = plan.placements.iter().map(|p| p.span.minutes()).collect();
        assert_eq!(minutes.iter().sum::<i64>(), 100);
        assert!(minutes.iter().all(|m| *m >= 25), "{minutes:?}");
    }

    #[test]
    fn a_split_that_cannot_be_finished_places_nothing_of_the_task() {
        let mut setup = Setup::new(vec![candidate("t", 100, Some(d(24)), 0)]);
        setup.busy = vec![Span::new(at(24, 9, 40), at(24, 17, 30))];
        let plan = setup.plan();
        assert!(plan.placements.is_empty());
        assert_eq!(plan.left_out.len(), 1);
    }

    #[test]
    fn the_last_part_is_never_too_short() {
        let mut setup = Setup::new(vec![candidate("t", 130, Some(d(24)), 0)]);
        setup.max_minutes = 120;
        let plan = setup.plan();
        let minutes: Vec<_> = plan.placements.iter().map(|p| p.span.minutes()).collect();
        assert_eq!(minutes.iter().sum::<i64>(), 130);
        assert!(
            minutes.iter().all(|m| (25..=120).contains(m)),
            "{minutes:?}"
        );
    }

    #[test]
    fn dropped_tasks_are_not_planned_and_pinned_blocks_stay_and_reflow_the_rest() {
        let mut setup = Setup::new(vec![
            candidate("a", 60, Some(d(24)), 0),
            candidate("b", 60, Some(d(24)), 1),
            candidate("c", 60, Some(d(24)), 2),
        ]);
        setup.dropped.insert(task("c"));
        // B was dragged to 09:00; A flows around it.
        setup.pins = vec![Pin {
            task: task("b"),
            title: "B".into(),
            span: Span::new(at(24, 9, 0), at(24, 10, 0)),
        }];
        let plan = setup.plan();
        assert_eq!(titles(&plan), ["B", "A"]);
        assert!(plan.placements[0].pinned && !plan.placements[1].pinned);
        assert_eq!(times(&plan)[1], ("24 10:05".into(), "11:05".into()));
        // The time already pinned for a task comes off what is placed.
        setup.candidates[1].minutes = 90;
        setup.pins[0].span = Span::new(at(24, 14, 0), at(24, 15, 0));
        let plan = setup.plan();
        let b: i64 = plan
            .placements
            .iter()
            .filter(|p| p.task == task("b"))
            .map(|p| p.span.minutes())
            .sum();
        assert_eq!(b, 90);
    }

    #[test]
    fn the_same_input_gives_the_same_plan() {
        let mut setup = Setup::new(
            (0..12)
                .map(|n| {
                    candidate(
                        &format!("t{n}"),
                        20 + 10 * (n % 4),
                        Some(d(24 + n % 3)),
                        n as usize,
                    )
                })
                .collect(),
        );
        setup.days = (d(24), d(28));
        let first = setup.plan();
        for _ in 0..5 {
            assert_eq!(setup.plan(), first);
        }
        // Placements never overlap and stay in working hours.
        for pair in first.placements.windows(2) {
            assert!(pair[0].span.end <= pair[1].span.start);
        }
    }

    #[test]
    fn a_week_plan_goes_on_to_the_next_day_and_skips_the_weekend() {
        let mut setup = Setup::new(
            (0..5)
                .map(|n| candidate(&format!("t{n}"), 120, Some(d(28)), n as usize))
                .collect(),
        );
        // Friday 25 and Monday 28 December.
        setup.days = (d(25), d(28));
        setup.now = at(25, 8, 0);
        let plan = setup.plan();
        let days: Vec<u32> = plan
            .placements
            .iter()
            .map(|p| p.span.start.date_naive().day())
            .collect();
        assert!(days.iter().all(|d| *d == 25 || *d == 28), "{days:?}");
        assert!(days.contains(&28));
    }

    #[test]
    fn candidates_skip_parents_planned_and_untitled_tasks() {
        let row = |id: &str, title: &str, depth: usize| PanelTask {
            task: task(id),
            title: title.into(),
            notes: String::new(),
            due: None,
            time: None,
            due_label: None,
            done: false,
            overdue: false,
            depth,
            moves: Moves::default(),
        };
        let list = PanelList {
            account_id: "acc".into(),
            list_id: "L".into(),
            title: "Home".into(),
            badge: None,
            open: vec![
                row("parent", "Move house", 0),
                row("child", "Pack books ~1h", 1),
                row("plain", "Water plants", 0),
                row("blank", "  ", 0),
                row("booked", "Dentist", 0),
            ],
            done: Vec::new(),
        };
        let planned: HashSet<_> = [task("booked")].into();
        let found = candidates(&[list], 30, &planned);
        let summary: Vec<_> = found
            .iter()
            .map(|c| (c.title.as_str(), c.minutes))
            .collect();
        assert_eq!(summary, [("Pack books", 60), ("Water plants", 30)]);
    }

    #[test]
    fn ranges_cover_the_day_the_next_working_day_or_the_week() {
        let hours = WorkHours::default();
        // Thursday.
        assert_eq!(
            days_for(Reach::Day, d(24), &hours, Weekday::Mon),
            (d(24), d(24))
        );
        assert_eq!(
            days_for(Reach::NextDay, d(24), &hours, Weekday::Mon),
            (d(25), d(25))
        );
        // After a Friday comes Monday.
        assert_eq!(
            days_for(Reach::NextDay, d(25), &hours, Weekday::Mon),
            (d(28), d(28))
        );
        assert_eq!(
            days_for(Reach::Week, d(24), &hours, Weekday::Mon),
            (d(24), d(27))
        );
        assert_eq!(
            days_for(Reach::Week, d(24), &hours, Weekday::Sun),
            (d(24), d(26))
        );
        assert_eq!(
            days_for(Reach::Week, d(28), &hours, Weekday::Mon),
            (d(28), d(31) + TimeDelta::days(3))
        );
    }

    #[test]
    fn the_next_slot_is_the_first_one_that_holds_the_whole_block() {
        let busy = [Span::new(at(24, 9, 40), at(24, 12, 0))];
        let tz = chrono_tz::UTC;
        // 35 minutes before the meeting, with its break, then from 12:05.
        let settings = PlanSettings::default();
        let slot = |minutes| next_slot(&busy, d(24), 3, minutes, &settings, tz, at(24, 8, 0));
        assert_eq!(slot(30), Some(Span::new(at(24, 9, 0), at(24, 9, 30))));
        assert_eq!(slot(60), Some(Span::new(at(24, 12, 5), at(24, 13, 5))));
        // Nothing holds a day and a half, and the days are counted.
        assert_eq!(slot(1000), None);
        // A day off is skipped over: Saturday and Sunday have no time.
        let later = next_slot(&[], d(26), 5, 30, &settings, tz, at(24, 8, 0));
        assert_eq!(later, Some(Span::new(at(28, 9, 0), at(28, 9, 30))));
    }

    #[test]
    fn planned_tasks_say_when_in_the_words_of_the_panel() {
        let tz: Tz = "Asia/Kolkata".parse().unwrap();
        let today = d(24);
        let label = |start: DateTime<Utc>, h24| planned_label(start, tz, today, h24);
        // 14:00 in Kolkata.
        assert_eq!(label(at(24, 8, 30), true), "Today 14:00");
        assert_eq!(label(at(25, 8, 30), true), "Tomorrow 14:00");
        assert_eq!(label(at(28, 8, 30), true), "Mon 14:00");
        assert_eq!(label(at(28, 8, 30), false), "Mon 2:00 PM");
        assert_eq!(label(at(31, 8, 30), true), "31 Dec 14:00");
        // Late in the evening there is the next local day.
        assert_eq!(label(at(24, 20, 0), true), "Tomorrow 01:30");
    }

    #[test]
    fn the_bar_says_what_was_planned_and_what_was_not() {
        let mut setup = Setup::new(vec![
            candidate("a", 60, Some(d(24)), 0),
            candidate("b", 45, Some(d(24)), 1),
        ]);
        setup.now = at(24, 8, 0);
        let plan = setup.plan();
        assert_eq!(summary(&plan), "2 tasks · 1h 45m");
        assert_eq!(left_out_text(&plan), "");
        let one = Setup::new(vec![candidate("a", 30, Some(d(24)), 0)]).plan();
        assert_eq!(summary(&one), "1 task · 30m");
        let mut full = Setup::new(vec![
            candidate("x", 600, Some(d(24)), 0),
            candidate("y", 600, Some(d(24)), 1),
            candidate("z", 600, Some(d(24)), 2),
            candidate("w", 600, Some(d(24)), 3),
        ])
        .plan();
        assert_eq!(left_out_text(&full), "4 did not fit.");
        full.left_out.truncate(2);
        assert_eq!(left_out_text(&full), "X and Y did not fit.");
    }
}
