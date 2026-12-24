//! What the calendar's own past says about the line being typed: the usual
//! calendar, time, length, place and guests of an event with that title, and
//! the words that finish a `/calendar`, a `with name` or an `at place`. All
//! of it comes from the local cache; nothing is sent anywhere. Pure: no GPUI
//! types.

use std::collections::HashMap;
use std::ops::Range;

use chrono::{DateTime, Datelike as _, NaiveTime, Timelike as _, Utc, Weekday};
use chrono_tz::Tz;
use takt_store::{PastEvent, TaskRow, When, display_instant};

use crate::quick::{Kind, Mode, Off, Person, Quick};

/// An event of the past, as far as habits go.
#[derive(Debug, Clone, PartialEq)]
struct Past {
    title: String,
    /// The title as words in lower case, to match against.
    key: String,
    calendar: (String, String),
    weekday: Weekday,
    /// `None` for a whole day.
    start: Option<NaiveTime>,
    length: i64,
    place: String,
    guests: Vec<Person>,
    at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct History {
    events: Vec<Past>,
    /// Open and done tasks' titles, with the list each was in.
    tasks: Vec<(String, (String, String), usize)>,
    people: Vec<(Person, usize)>,
    places: Vec<(String, usize)>,
}

/// The usual of one title.
#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub title: String,
    /// The weekday it is nearly always on.
    pub weekday: Option<Weekday>,
    pub start: Option<NaiveTime>,
    pub length: Option<i64>,
    /// The account and the ID of the calendar, or the list of a task.
    pub calendar: Option<(String, String)>,
    pub place: Option<String>,
    pub guests: Vec<Person>,
    /// How many times it was done.
    pub times: usize,
}

fn key(title: &str) -> String {
    title
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// The value that comes up most, the later one when several tie.
fn modal<T: Clone + PartialEq>(values: &[T]) -> Option<(T, usize)> {
    let mut best: Option<(T, usize)> = None;
    for value in values {
        let count = values.iter().filter(|v| *v == value).count();
        if best.as_ref().is_none_or(|(_, n)| count >= *n) {
            best = Some((value.clone(), count));
        }
    }
    best
}

impl History {
    /// The past as habits see it. `events` come latest first, as the store
    /// lists them.
    pub fn new(events: &[PastEvent], tasks: &[TaskRow], tz: Tz) -> History {
        let mut past = Vec::new();
        let mut people: HashMap<String, (Person, usize)> = HashMap::new();
        let mut places: HashMap<String, (String, usize)> = HashMap::new();
        for event in events {
            let all_day = matches!(event.start, When::Date(_));
            let (start, end) = (
                display_instant(&event.start, tz),
                display_instant(&event.end, tz),
            );
            let local = start.with_timezone(&tz);
            let guests: Vec<Person> = event
                .guests
                .iter()
                .map(|g| Person {
                    name: g.name.clone(),
                    email: g.email.clone(),
                })
                .collect();
            for person in &guests {
                let entry = people
                    .entry(person.email.to_lowercase())
                    .or_insert_with(|| (person.clone(), 0));
                // A name Google gave is better than none.
                if entry.0.name.is_empty() {
                    entry.0.name = person.name.clone();
                }
                entry.1 += 1;
            }
            let place = event.location.trim();
            if !place.is_empty() && !place.contains(['\n', ',']) && place.len() <= 60 {
                places
                    .entry(place.to_lowercase())
                    .or_insert_with(|| (place.to_owned(), 0))
                    .1 += 1;
            }
            past.push(Past {
                title: event.title.trim().to_owned(),
                key: key(&event.title),
                calendar: (event.account_id.clone(), event.calendar_id.clone()),
                weekday: local.weekday(),
                start: (!all_day).then(|| local.time().with_second(0).unwrap_or(local.time())),
                length: (end - start).num_minutes().max(0),
                place: place.to_owned(),
                guests,
                at: start,
            });
        }
        let mut seen: HashMap<String, usize> = HashMap::new();
        let mut kept = Vec::new();
        for task in tasks {
            let title = task.title.trim();
            if title.is_empty() {
                continue;
            }
            let count = seen.entry(key(title)).or_insert(0);
            *count += 1;
            kept.push((
                title.to_owned(),
                (task.account_id.clone(), task.list_id.clone()),
            ));
        }
        let tasks = kept
            .into_iter()
            .map(|(title, list)| {
                let n = seen.get(&key(&title)).copied().unwrap_or(1);
                (title, list, n)
            })
            .collect();
        let mut people: Vec<(Person, usize)> = people.into_values().collect();
        people.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.email.cmp(&b.0.email)));
        let mut places: Vec<(String, usize)> = places.into_values().collect();
        places.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        History {
            events: past,
            tasks,
            people,
            places,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty() && self.tasks.is_empty()
    }

    /// People invited before, the most often first.
    pub fn people(&self) -> Vec<Person> {
        self.people
            .iter()
            .map(|(person, _)| person.clone())
            .collect()
    }

    /// Places used before, the most often first.
    pub fn places(&self) -> Vec<String> {
        self.places.iter().map(|(place, _)| place.clone()).collect()
    }

    /// What usually goes with an event whose title starts with `typed`:
    /// one entry per title, the best first.
    pub fn suggest(&self, typed: &str, mode: Mode, limit: usize) -> Vec<Suggestion> {
        let typed = key(typed);
        if typed.chars().count() < 2 || limit == 0 {
            return Vec::new();
        }
        match mode {
            Mode::Event => self.suggest_events(&typed, limit),
            Mode::Task => self.suggest_tasks(&typed, limit),
        }
    }

    fn suggest_tasks(&self, typed: &str, limit: usize) -> Vec<Suggestion> {
        let mut seen: Vec<(String, Suggestion)> = Vec::new();
        for (title, list, times) in &self.tasks {
            let k = key(title);
            if !k.starts_with(typed) || seen.iter().any(|(other, _)| *other == k) {
                continue;
            }
            seen.push((
                k.clone(),
                Suggestion {
                    title: title.clone(),
                    weekday: None,
                    start: None,
                    length: None,
                    calendar: Some(list.clone()),
                    place: None,
                    guests: Vec::new(),
                    times: *times,
                },
            ));
        }
        let mut found: Vec<Suggestion> = seen.into_iter().map(|(_, s)| s).collect();
        found.sort_by(|a, b| {
            let exact = |s: &Suggestion| key(&s.title) == typed;
            exact(b).cmp(&exact(a)).then_with(|| b.times.cmp(&a.times))
        });
        found.truncate(limit);
        found
    }

    fn suggest_events(&self, typed: &str, limit: usize) -> Vec<Suggestion> {
        let mut groups: Vec<(String, Vec<&Past>)> = Vec::new();
        for event in &self.events {
            if !event.key.starts_with(typed) {
                continue;
            }
            match groups.iter_mut().find(|(other, _)| *other == event.key) {
                Some((_, list)) => list.push(event),
                None => groups.push((event.key.clone(), vec![event])),
            }
        }
        let mut found: Vec<(bool, DateTime<Utc>, Suggestion)> = groups
            .into_iter()
            .map(|(k, list)| (k == typed, list))
            .map(|(exact, list)| {
                let latest = list.iter().map(|e| e.at).max().unwrap_or_default();
                (exact, latest, usual(&list))
            })
            .collect();
        found.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| b.2.times.cmp(&a.2.times))
                .then_with(|| b.1.cmp(&a.1))
        });
        found.into_iter().take(limit).map(|(_, _, s)| s).collect()
    }
}

/// The usual of a title's events (newest first).
fn usual(list: &[&Past]) -> Suggestion {
    let times = list.len();
    let timed: Vec<&&Past> = list.iter().filter(|e| e.start.is_some()).collect();
    let most_timed = timed.len() * 2 > times;
    let start = most_timed
        .then(|| modal(&timed.iter().filter_map(|e| e.start).collect::<Vec<_>>()))
        .flatten()
        .map(|(time, _)| time);
    let length = most_timed
        .then(|| {
            modal(
                &timed
                    .iter()
                    .map(|e| e.length)
                    .filter(|l| *l > 0)
                    .collect::<Vec<_>>(),
            )
        })
        .flatten()
        .map(|(length, _)| length);
    let calendar = modal(&list.iter().map(|e| e.calendar.clone()).collect::<Vec<_>>())
        .map(|(calendar, _)| calendar);
    // A place or a person counts when most of the events have it.
    let place = modal(
        &list
            .iter()
            .filter(|e| !e.place.is_empty())
            .map(|e| e.place.clone())
            .collect::<Vec<_>>(),
    )
    .filter(|(_, n)| n * 2 > times)
    .map(|(place, _)| place);
    let mut guests: Vec<(Person, usize)> = Vec::new();
    for event in list {
        for guest in &event.guests {
            match guests
                .iter_mut()
                .find(|(g, _)| g.email.eq_ignore_ascii_case(&guest.email))
            {
                Some((known, n)) => {
                    if known.name.is_empty() {
                        known.name = guest.name.clone();
                    }
                    *n += 1;
                }
                None => guests.push((guest.clone(), 1)),
            }
        }
    }
    guests.retain(|(_, n)| n * 2 > times);
    guests.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    // A day of the week is usual when three or more events agree on it.
    let weekday = modal(&list.iter().map(|e| e.weekday).collect::<Vec<_>>())
        .filter(|(_, n)| *n >= 3 && n * 10 >= times * 6)
        .map(|(day, _)| day);
    Suggestion {
        // The latest spelling of the title.
        title: list.first().map(|e| e.title.clone()).unwrap_or_default(),
        weekday,
        start,
        length,
        calendar,
        place,
        guests: guests.into_iter().take(3).map(|(g, _)| g).collect(),
        times,
    }
}

// ---------------------------------------------------------------------------
// Taking a suggestion

/// The words a suggestion adds to a line, by kind.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Words {
    pub weekday: Option<String>,
    pub time: Option<String>,
    pub length: Option<String>,
    pub calendar: Option<String>,
    pub place: Option<String>,
    pub guests: Option<String>,
}

impl Words {
    #[cfg(test)]
    pub(crate) fn each_text(&self) -> impl Iterator<Item = &str> {
        self.each()
            .into_iter()
            .filter_map(|(_, words)| words.map(String::as_str))
    }

    fn each(&self) -> [(Kind, Option<&String>); 6] {
        [
            (Kind::Date, self.weekday.as_ref()),
            (Kind::Time, self.time.as_ref()),
            (Kind::Length, self.length.as_ref()),
            (Kind::Calendar, self.calendar.as_ref()),
            (Kind::Place, self.place.as_ref()),
            (Kind::Guests, self.guests.as_ref()),
        ]
    }
}

/// The line after taking `suggestion` with `extra` as its words. A line that
/// understood nothing becomes the suggestion's title and its words. Otherwise
/// the title is finished if it was typed in part, and the words of what the
/// line did not already say are added.
pub fn take(text: &str, quick: &Quick, off: Off, title: &str, extra: &Words) -> String {
    let mut line = if quick.parts.is_empty() {
        title.to_owned()
    } else {
        let typed = quick.title.trim();
        let finished = (!typed.is_empty()
            && title.to_lowercase().starts_with(&typed.to_lowercase()))
        .then(|| text.to_lowercase().find(&typed.to_lowercase()))
        .flatten()
        .filter(|at| text.is_char_boundary(*at) && text.is_char_boundary(at + typed.len()));
        match finished {
            Some(at) => format!("{}{}{}", &text[..at], title, &text[at + typed.len()..]),
            None => text.trim_end().to_owned(),
        }
    };
    for (kind, words) in extra.each() {
        let said = quick.has(kind) && !(kind == Kind::Guests && quick.guests.is_empty());
        if let Some(words) = words
            && !said
            && !off.has(kind)
        {
            line.push(' ');
            line.push_str(words);
        }
    }
    line
}

// ---------------------------------------------------------------------------
// Finishing a word

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Want {
    /// After `/` or `#`: a calendar or a list.
    Calendar,
    /// After `with`: someone invited before.
    Person,
    /// After `at` or `@`: a place used before.
    Place,
}

/// A word being typed that can be finished.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trigger {
    pub want: Want,
    /// What has been typed of it, without the sign.
    pub typed: String,
    /// The text a choice replaces: the sign and what follows it, up to the caret.
    pub range: Range<usize>,
}

fn words_before(text: &str, caret: usize) -> Vec<Range<usize>> {
    let mut words = Vec::new();
    let mut start = None;
    for (at, c) in text[..caret].char_indices() {
        if c.is_whitespace() {
            if let Some(s) = start.take() {
                words.push(s..at);
            }
        } else if start.is_none() {
            start = Some(at);
        }
    }
    if let Some(s) = start {
        words.push(s..caret);
    }
    // A caret after a space starts a new, empty word.
    if text[..caret]
        .chars()
        .last()
        .is_some_and(char::is_whitespace)
    {
        words.push(caret..caret);
    }
    words
}

/// What the word at `caret` could be finished as, in an event or a task.
pub fn trigger(text: &str, caret: usize, mode: Mode) -> Option<Trigger> {
    if !text.is_char_boundary(caret) {
        return None;
    }
    let words = words_before(text, caret);
    let last = words.last()?.clone();
    let word = &text[last.clone()];
    if let Some(typed) = word.strip_prefix('/').or_else(|| word.strip_prefix('#')) {
        return Some(Trigger {
            want: Want::Calendar,
            typed: typed.to_owned(),
            range: last,
        });
    }
    if mode == Mode::Task {
        return None;
    }
    if let Some(typed) = word.strip_prefix('@') {
        return Some(Trigger {
            want: Want::Place,
            typed: typed.to_owned(),
            range: last,
        });
    }
    // "with Sa", "with Sam L"
    for back in 1..=2usize {
        let Some(first) = words.len().checked_sub(back) else {
            continue;
        };
        let Some(before) = first.checked_sub(1).and_then(|ix| words.get(ix)) else {
            continue;
        };
        if text[before.clone()].eq_ignore_ascii_case("with")
            && !text[words[first].clone()].is_empty()
        {
            let range = words[first].start..caret;
            return Some(Trigger {
                want: Want::Person,
                typed: text[range.clone()].to_owned(),
                range,
            });
        }
    }
    // "at Caf", "at The Cro" (at most three words)
    for back in 1..=3usize {
        let Some(first) = words.len().checked_sub(back) else {
            continue;
        };
        let Some(before) = first.checked_sub(1).and_then(|ix| words.get(ix)) else {
            continue;
        };
        if text[before.clone()].eq_ignore_ascii_case("at") && !text[words[first].clone()].is_empty()
        {
            let range = words[first].start..caret;
            let typed = text[range.clone()].to_owned();
            // A time is no place.
            if typed.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                return None;
            }
            return Some(Trigger {
                want: Want::Place,
                typed,
                range,
            });
        }
    }
    None
}

/// One way to finish a word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// What the list shows.
    pub label: String,
    /// The line under it: an address, a count.
    pub detail: String,
    /// What replaces the typed word.
    pub insert: String,
}

fn starts_like(name: &str, typed: &str) -> bool {
    let (name, typed) = (name.to_lowercase(), typed.trim().to_lowercase());
    name.starts_with(&typed)
        || name
            .split_whitespace()
            .skip(1)
            .any(|w| w.starts_with(&typed))
}

impl History {
    /// How `trigger` can be finished. `calendars` are the names of the
    /// calendars or lists, with the word that picks each.
    pub fn choices(&self, trigger: &Trigger, calendars: &[(String, String)]) -> Vec<Choice> {
        const MAX: usize = 6;
        let typed = trigger.typed.trim();
        match trigger.want {
            Want::Calendar => {
                let normal = |s: &str| -> String {
                    s.to_lowercase()
                        .chars()
                        .filter(|c| c.is_alphanumeric())
                        .collect()
                };
                let needle = normal(typed);
                calendars
                    .iter()
                    .filter(|(name, _)| {
                        needle.is_empty()
                            || normal(name).starts_with(&needle)
                            || name
                                .to_lowercase()
                                .split(|c: char| !c.is_alphanumeric())
                                .any(|w| !w.is_empty() && w.starts_with(&needle))
                    })
                    // Typed in full, it needs no finishing.
                    .filter(|(name, word)| {
                        needle.is_empty()
                            || !(word[1..].eq_ignore_ascii_case(typed) || normal(name) == needle)
                    })
                    .take(MAX)
                    .map(|(name, word)| Choice {
                        label: name.clone(),
                        detail: word.clone(),
                        insert: word.clone(),
                    })
                    .collect()
            }
            Want::Person => {
                let firsts: Vec<String> = self
                    .people
                    .iter()
                    .map(|(p, _)| {
                        p.name
                            .split_whitespace()
                            .next()
                            .unwrap_or_default()
                            .to_lowercase()
                    })
                    .collect();
                self.people
                    .iter()
                    .enumerate()
                    .filter(|(_, (person, _))| {
                        let shown = if person.name.is_empty() {
                            &person.email
                        } else {
                            &person.name
                        };
                        starts_like(shown, typed) || starts_like(&person.email, typed)
                    })
                    .map(|(ix, (person, _))| {
                        let first = &firsts[ix];
                        let unique = !first.is_empty()
                            && firsts.iter().filter(|other| *other == first).count() == 1;
                        // A first name says who, when no one else has it.
                        let insert = if person.name.is_empty() {
                            person.email.clone()
                        } else if unique {
                            person
                                .name
                                .split_whitespace()
                                .next()
                                .unwrap_or_default()
                                .to_owned()
                        } else {
                            person.name.clone()
                        };
                        (person, insert)
                    })
                    // Typed in full, it needs no finishing.
                    .filter(|(person, insert)| {
                        ![insert, &person.name, &person.email]
                            .iter()
                            .any(|full| !full.is_empty() && full.eq_ignore_ascii_case(typed))
                    })
                    .take(MAX)
                    .map(|(person, insert)| Choice {
                        label: if person.name.is_empty() {
                            person.email.clone()
                        } else {
                            person.name.clone()
                        },
                        detail: if person.name.is_empty() {
                            String::new()
                        } else {
                            person.email.clone()
                        },
                        insert,
                    })
                    .collect()
            }
            Want::Place => self
                .places
                .iter()
                .filter(|(place, _)| {
                    starts_like(place, typed) && !place.eq_ignore_ascii_case(typed)
                })
                .take(MAX)
                .map(|(place, n)| Choice {
                    label: place.clone(),
                    detail: if *n > 1 {
                        format!("{n} times")
                    } else {
                        String::new()
                    },
                    insert: place.clone(),
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests;
