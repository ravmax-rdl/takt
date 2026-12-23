//! What a [`Quick`] reading becomes: the event or task to create, with
//! everything the line did not say taken from where the person was. Pure: no
//! GPUI types.

use chrono::{NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, Weekday};
use chrono_tz::Tz;

use crate::draft::{DraftTime, EventDraft, Guest, Meet, Reminder, ReminderMethod, Reminders};
use crate::quick::{Clock, Day, Quick};
use crate::rule::{On, Repeat};

/// What a new event is when the line says nothing about it.
#[derive(Debug, Clone, Copy)]
pub struct Defaults {
    pub tz: Tz,
    pub today: NaiveDate,
    /// The time of day now, in `tz`.
    pub now: NaiveTime,
    /// The day, time and length a new event gets from the view (see
    /// `MainView::usual_time`).
    pub usual: DraftTime,
}

/// The shortest an event is made when only its start is said.
const HOUR: i64 = 60;

fn first_matching(from: NaiveDate, days: &[Weekday]) -> NaiveDate {
    (0..7)
        .map(|ahead| from + TimeDelta::days(ahead))
        .find(|date| days.contains(&chrono::Datelike::weekday(date)))
        .unwrap_or(from)
}

/// The event `quick` describes. Its title may be empty: the caller asks for one.
pub fn plan_event(quick: &Quick, defaults: &Defaults) -> EventDraft {
    let time = event_time(quick, defaults);
    let mut draft = EventDraft::new(time);
    draft.summary = quick.title.clone();
    if let Some(place) = &quick.place {
        draft.location = place.clone();
    }
    draft.guests = quick
        .guests
        .iter()
        .map(|person| {
            let mut guest = Guest::new(&person.email);
            if !person.name.is_empty() {
                guest.name = Some(person.name.clone());
            }
            guest
        })
        .collect();
    if let Some(minutes) = quick.reminder {
        draft.reminders = Reminders::Custom(vec![Reminder {
            method: ReminderMethod::Popup,
            minutes,
        }]);
    }
    if quick.meet {
        draft.meet = Meet::Add;
    }
    if let Some(rule) = &quick.repeat {
        draft.repeat = Repeat::Simple(rule.clone());
    }
    draft
}

fn event_time(quick: &Quick, defaults: &Defaults) -> DraftTime {
    let Defaults {
        tz,
        today,
        now,
        usual,
    } = *defaults;
    let usual_day = crate::rule::start_date(&usual);
    let usual_start = match usual {
        DraftTime::Timed { start, .. } => Some(start.time()),
        DraftTime::AllDay { .. } => None,
    };
    let usual_minutes = match usual {
        DraftTime::Timed { start, end, .. } => (end - start).num_minutes().max(1),
        DraftTime::AllDay { .. } => HOUR,
    };
    // A rule on some weekdays starts on the first of them.
    let weekdays = quick.repeat.as_ref().and_then(|rule| match &rule.on {
        On::Weekdays(days) => Some(days.as_slice()),
        _ => None,
    });
    let timed = quick.clock.is_some() || quick.length.is_some();
    let spans_days = matches!(quick.day, Some(Day::Span(..)));
    if quick.all_day || spans_days || (!timed && usual.is_all_day()) {
        let (first, last) = match quick.day {
            Some(Day::On(day)) => (day, day),
            Some(Day::Span(first, last)) => (first, last),
            None => {
                let first = weekdays.map_or(usual_day, |days| first_matching(usual_day, days));
                (first, first)
            }
        };
        return DraftTime::AllDay { first, last };
    }
    // The day: said, else the first of the repeat's, else today when what
    // was said is still to come, else tomorrow.
    let start_time = match quick.clock {
        Some(Clock::At(time) | Clock::Between(time, _)) => Some(time),
        None => None,
    };
    let day = match quick.day {
        Some(Day::On(day)) => day,
        Some(Day::Span(first, _)) => first,
        None => match (start_time, weekdays) {
            (Some(time), Some(days)) => {
                let first = first_matching(today, days);
                if first == today && time <= now {
                    first_matching(today + TimeDelta::days(1), days)
                } else {
                    first
                }
            }
            (None, Some(days)) => first_matching(usual_day, days),
            (Some(time), None) if time > now => today,
            (Some(_), None) => today + TimeDelta::days(1),
            (None, None) => usual_day,
        },
    };
    let from = start_time.unwrap_or_else(|| match usual_start {
        Some(time) if day == usual_day => time,
        _ => NaiveTime::from_hms_opt(9, 0, 0).unwrap_or_default(),
    });
    let start = day.and_time(from);
    let end: NaiveDateTime = match quick.clock {
        Some(Clock::Between(_, to)) => {
            let end = day.and_time(to);
            if end <= start {
                end + TimeDelta::days(1)
            } else {
                end
            }
        }
        _ => {
            let minutes = quick.length.unwrap_or(if quick.clock.is_some() {
                HOUR
            } else {
                usual_minutes
            });
            start + TimeDelta::minutes(minutes)
        }
    };
    DraftTime::Timed {
        start,
        end,
        zone: tz,
    }
}

/// The task `quick` describes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskDraft {
    pub title: String,
    pub due: Option<NaiveDate>,
}

pub fn plan_task(quick: &Quick) -> TaskDraft {
    TaskDraft {
        title: quick.title.clone(),
        due: quick.day.map(Day::first),
    }
}

// ---------------------------------------------------------------------------
// What a pill offers

/// One row of a pill's menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pick {
    pub label: String,
    /// What is on the row's right: the date a weekday is, the time.
    pub hint: String,
    /// What it puts in the line.
    pub words: PickWords,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickWords {
    Say(String),
    /// Whole days: the time goes, "all day" comes.
    AllDay,
    /// Not set: what was read goes back into the title.
    Clear,
}

fn say(label: impl Into<String>, hint: impl Into<String>, words: impl Into<String>) -> Pick {
    Pick {
        label: label.into(),
        hint: hint.into(),
        words: PickWords::Say(words.into()),
    }
}

/// Days to pick from: today, tomorrow, the days of the week after, and a
/// week from today.
pub fn day_picks(today: NaiveDate) -> Vec<Pick> {
    let hint = |date: NaiveDate| date.format("%-d %b").to_string();
    let mut picks = vec![
        say("Today", hint(today), "today"),
        say("Tomorrow", hint(today + TimeDelta::days(1)), "tomorrow"),
    ];
    for ahead in 2..=6 {
        let date = today + TimeDelta::days(ahead);
        picks.push(say(
            date.format("%A").to_string(),
            hint(date),
            crate::quick::day_words(date, today),
        ));
    }
    let week = today + TimeDelta::days(7);
    picks.push(say("In a week", hint(week), "in a week"));
    picks
}

/// Times to start at; the last row makes the event all day.
pub fn time_picks(use_24h: bool) -> Vec<Pick> {
    let mut picks: Vec<Pick> = (9..=17)
        .map(|hour| {
            let time = NaiveTime::from_hms_opt(hour, 0, 0).unwrap_or_default();
            say(
                crate::entry::format_time(time, use_24h),
                "",
                crate::quick::time_words(time),
            )
        })
        .collect();
    picks.push(Pick {
        label: "All day".into(),
        hint: String::new(),
        words: PickWords::AllDay,
    });
    picks
}

pub fn length_picks() -> Vec<Pick> {
    [15, 30, 45, 60, 90, 120, 180]
        .into_iter()
        .map(|minutes| {
            say(
                crate::entry::format_minutes(minutes),
                "",
                crate::quick::length_words(minutes),
            )
        })
        .collect()
}

pub fn repeat_picks() -> Vec<Pick> {
    let mut picks: Vec<Pick> = [
        ("Every day", "every day"),
        ("Every weekday", "every weekday"),
        ("Every week", "every week"),
        ("Every 2 weeks", "every 2 weeks"),
        ("Every month", "every month"),
        ("Every year", "every year"),
    ]
    .into_iter()
    .map(|(label, words)| say(label, "", words))
    .collect();
    picks.push(Pick {
        label: "Does not repeat".into(),
        hint: String::new(),
        words: PickWords::Clear,
    });
    picks
}

pub fn reminder_picks() -> Vec<Pick> {
    [5, 10, 30, 60, 1440]
        .into_iter()
        .map(|minutes| {
            say(
                format!("{} before", crate::entry::format_minutes(minutes)),
                "",
                crate::quick::reminder_words(minutes as u32),
            )
        })
        .chain([Pick {
            label: "No reminder".into(),
            hint: String::new(),
            words: PickWords::Clear,
        }])
        .collect()
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::*;
    use crate::quick::{Context, Mode, Person, read};

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn at(day: NaiveDate, h: u32, m: u32) -> NaiveDateTime {
        day.and_hms_opt(h, m, 0).unwrap()
    }

    const TZ: Tz = chrono_tz::Europe::London;

    /// Wednesday 23 December, 19:20; the view shows today, so a new event
    /// would start at 19:30 for an hour.
    fn defaults() -> Defaults {
        let today = d(2026, 12, 23);
        Defaults {
            tz: TZ,
            today,
            now: NaiveTime::from_hms_opt(19, 20, 0).unwrap(),
            usual: DraftTime::Timed {
                start: at(today, 19, 30),
                end: at(today, 20, 30),
                zone: TZ,
            },
        }
    }

    fn plan_with(text: &str, defaults: &Defaults) -> EventDraft {
        let people = vec![Person {
            name: "Sam Lee".into(),
            email: "sam@example.com".into(),
        }];
        let ctx = Context {
            people: &people,
            ..Context::new(Mode::Event, defaults.today, defaults.now)
        };
        plan_event(&read(text, &ctx), defaults)
    }

    fn plan(text: &str) -> EventDraft {
        plan_with(text, &defaults())
    }

    fn timed(draft: &EventDraft) -> (NaiveDateTime, NaiveDateTime) {
        match draft.time {
            DraftTime::Timed { start, end, zone } => {
                assert_eq!(zone, TZ);
                (start, end)
            }
            DraftTime::AllDay { .. } => panic!("{draft:?}"),
        }
    }

    #[test]
    fn a_title_alone_gets_the_usual_time() {
        let draft = plan("Lunch");
        assert_eq!(draft.summary, "Lunch");
        assert_eq!(
            timed(&draft),
            (at(d(2026, 12, 23), 19, 30), at(d(2026, 12, 23), 20, 30))
        );
    }

    #[test]
    fn a_time_is_an_hour_unless_told() {
        let (start, end) = timed(&plan("Lunch tomorrow at 1pm"));
        assert_eq!(start, at(d(2026, 12, 24), 13, 0));
        assert_eq!(end, at(d(2026, 12, 24), 14, 0));
        let (start, end) = timed(&plan("Lunch tomorrow at 1pm for 45m"));
        assert_eq!(
            (start, end),
            (at(d(2026, 12, 24), 13, 0), at(d(2026, 12, 24), 13, 45))
        );
        let (start, end) = timed(&plan("Lunch tomorrow 12:30-14:00"));
        assert_eq!(
            (start, end),
            (at(d(2026, 12, 24), 12, 30), at(d(2026, 12, 24), 14, 0))
        );
        // Past midnight.
        let (start, end) = timed(&plan("Party fri 10pm-2am"));
        assert_eq!(
            (start, end),
            (at(d(2026, 12, 25), 22, 0), at(d(2026, 12, 26), 2, 0))
        );
    }

    #[test]
    fn a_time_already_past_today_means_tomorrow() {
        // 19:20 now.
        let (start, _) = timed(&plan("Call at 3"));
        assert_eq!(start, at(d(2026, 12, 24), 15, 0));
        let (start, _) = timed(&plan("Call at 9pm"));
        assert_eq!(start, at(d(2026, 12, 23), 21, 0));
        // A day that was said is kept, past or not.
        let (start, _) = timed(&plan("Call today at 3pm"));
        assert_eq!(start, at(d(2026, 12, 23), 15, 0));
    }

    #[test]
    fn a_day_alone_keeps_the_usual_time_of_day_on_another_day() {
        let (start, end) = timed(&plan("Dentist friday"));
        assert_eq!(start, at(d(2026, 12, 25), 9, 0));
        assert_eq!(end, at(d(2026, 12, 25), 10, 0));
        // The view's own day keeps the view's time.
        let (start, _) = timed(&plan("Dentist today"));
        assert_eq!(start, at(d(2026, 12, 23), 19, 30));
    }

    #[test]
    fn a_length_alone_keeps_the_usual_start() {
        let (start, end) = timed(&plan("Gym for 45m"));
        assert_eq!(start, at(d(2026, 12, 23), 19, 30));
        assert_eq!(end, at(d(2026, 12, 23), 20, 15));
    }

    #[test]
    fn days_without_a_time_are_all_day() {
        let draft = plan("Trip 24-27 dec");
        assert_eq!(
            draft.time,
            DraftTime::AllDay {
                first: d(2026, 12, 24),
                last: d(2026, 12, 27)
            }
        );
        let draft = plan("Holiday all day tomorrow");
        assert_eq!(
            draft.time,
            DraftTime::AllDay {
                first: d(2026, 12, 24),
                last: d(2026, 12, 24)
            }
        );
        // The month view makes events all day.
        let month = Defaults {
            usual: DraftTime::AllDay {
                first: d(2026, 12, 29),
                last: d(2026, 12, 29),
            },
            ..defaults()
        };
        let draft = plan_with("Dentist", &month);
        assert_eq!(
            draft.time,
            DraftTime::AllDay {
                first: d(2026, 12, 29),
                last: d(2026, 12, 29)
            }
        );
        let draft = plan_with("Dentist at 3pm", &month);
        assert_eq!(timed(&draft).0, at(d(2026, 12, 24), 15, 0));
    }

    #[test]
    fn a_repeat_on_weekdays_starts_on_the_first_of_them() {
        // Wednesday: Monday and Friday come next.
        let (start, _) = timed(&plan("Gym every mon and fri at 7am"));
        assert_eq!(start, at(d(2026, 12, 25), 7, 0));
        let (start, _) = timed(&plan("Gym every wed at 9pm"));
        assert_eq!(start, at(d(2026, 12, 23), 21, 0));
        // 9am has passed on today's Wednesday.
        let (start, _) = timed(&plan("Gym every wed at 9am"));
        assert_eq!(start, at(d(2026, 12, 30), 9, 0));
        let draft = plan("Standup every weekday at 9am");
        assert_eq!(timed(&draft).0, at(d(2026, 12, 24), 9, 0));
        assert!(matches!(draft.repeat, Repeat::Simple(_)));
    }

    #[test]
    fn everything_else_the_line_said() {
        let draft = plan("Lunch with Sam at Café Nero !10m gmeet sam@example.com");
        assert_eq!(draft.summary, "Lunch with Sam");
        assert_eq!(draft.location, "Café Nero");
        assert_eq!(draft.guests.len(), 1);
        assert_eq!(draft.guests[0].email, "sam@example.com");
        assert_eq!(draft.guests[0].name.as_deref(), Some("Sam Lee"));
        assert_eq!(draft.meet, Meet::Add);
        assert_eq!(
            draft.reminders,
            Reminders::Custom(vec![Reminder {
                method: ReminderMethod::Popup,
                minutes: 10
            }])
        );
        let body = draft.insert_body("req");
        assert_eq!(body["summary"], "Lunch with Sam");
        assert_eq!(body["attendees"].as_array().map(Vec::len), Some(1));
        assert!(body["conferenceData"].is_object());
    }

    #[test]
    fn a_repeat_is_written_with_the_start() {
        let draft = plan("Review every 2 weeks until 1 mar at 10am");
        let body = draft.insert_body("req");
        let rule = body["recurrence"][0].as_str().unwrap();
        assert!(rule.starts_with("RRULE:FREQ=WEEKLY"), "{rule}");
        assert!(rule.contains("INTERVAL=2"), "{rule}");
        assert!(rule.contains("UNTIL="), "{rule}");
    }

    #[test]
    fn a_task_has_a_day_and_no_time() {
        let ctx = Context::new(Mode::Task, d(2026, 12, 23), NaiveTime::MIN);
        let quick = read("Buy milk tomorrow", &ctx);
        assert_eq!(
            plan_task(&quick),
            TaskDraft {
                title: "Buy milk".into(),
                due: Some(d(2026, 12, 24)),
            }
        );
        let quick = read("Buy milk", &ctx);
        assert_eq!(plan_task(&quick).due, None);
    }
}
