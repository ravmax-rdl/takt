use chrono::{Duration, NaiveDate, NaiveTime, TimeZone as _, Utc, Weekday};
use chrono_tz::Tz;
use takt_store::{PastEvent, PastGuest, TaskRow, When};

use super::*;
use crate::quick::{Context, Mode, Off, Person, read};

const TZ: Tz = chrono_tz::Europe::London;

fn t(h: u32, m: u32) -> NaiveTime {
    NaiveTime::from_hms_opt(h, m, 0).unwrap()
}

/// A timed event on `date` (a Monday is the 7th of December 2026), in London.
fn past(
    title: &str,
    date: (i32, u32, u32),
    at: (u32, u32),
    minutes: i64,
    calendar: &str,
) -> PastEvent {
    let start = TZ
        .with_ymd_and_hms(date.0, date.1, date.2, at.0, at.1, 0)
        .unwrap()
        .with_timezone(&Utc);
    PastEvent {
        account_id: "a".into(),
        calendar_id: calendar.into(),
        title: title.into(),
        location: String::new(),
        start: When::At(start),
        end: When::At(start + Duration::minutes(minutes)),
        guests: Vec::new(),
    }
}

fn guest(email: &str, name: &str) -> PastGuest {
    PastGuest {
        email: email.into(),
        name: name.into(),
    }
}

fn task(title: &str, list: &str) -> TaskRow {
    TaskRow {
        account_id: "a".into(),
        list_id: list.into(),
        task_id: title.into(),
        title: title.into(),
        notes: String::new(),
        completed: false,
        due_date: None,
        time: None,
        parent: None,
        position: "1".into(),
        completed_at: None,
    }
}

/// Mondays at seven, an hour, in "personal"; one Thursday at six.
fn gym() -> Vec<PastEvent> {
    let mut events = vec![
        past("Gym", (2026, 12, 21), (7, 0), 60, "personal"),
        past("Gym", (2026, 12, 14), (7, 0), 60, "personal"),
        past("Gym", (2026, 12, 7), (7, 0), 60, "personal"),
        past("Gym", (2026, 12, 3), (18, 0), 45, "work"),
        past("Gym", (2026, 11, 30), (7, 0), 60, "personal"),
    ];
    for event in &mut events {
        event.location = "Pure Gym".into();
    }
    events[0].guests = vec![guest("sam@example.com", "Sam Lee")];
    events[1].guests = vec![guest("sam@example.com", "Sam Lee")];
    events[2].guests = vec![
        guest("sam@example.com", "Sam Lee"),
        guest("kim@example.com", ""),
    ];
    events
}

#[test]
fn a_title_brings_its_usual() {
    let history = History::new(&gym(), &[], TZ);
    let found = history.suggest("gym", Mode::Event, 3);
    assert_eq!(found.len(), 1);
    let usual = &found[0];
    assert_eq!(usual.title, "Gym");
    assert_eq!(usual.start, Some(t(7, 0)));
    assert_eq!(usual.length, Some(60));
    assert_eq!(usual.calendar, Some(("a".into(), "personal".into())));
    assert_eq!(usual.place.as_deref(), Some("Pure Gym"));
    // Sam came to most of them, Kim to one.
    assert_eq!(usual.guests.len(), 1);
    assert_eq!(usual.guests[0].email, "sam@example.com");
    assert_eq!(usual.times, 5);
    // Four of five were Mondays.
    assert_eq!(usual.weekday, Some(Weekday::Mon));
}

#[test]
fn a_few_events_make_no_weekday() {
    let history = History::new(&gym()[..2], &[], TZ);
    let usual = &history.suggest("gym", Mode::Event, 3)[0];
    assert_eq!(usual.weekday, None);
    assert_eq!(usual.start, Some(t(7, 0)));
}

#[test]
fn the_start_of_a_title_finds_it_and_a_short_one_finds_nothing() {
    let history = History::new(&gym(), &[], TZ);
    assert_eq!(history.suggest("gy", Mode::Event, 3).len(), 1);
    assert_eq!(history.suggest("  GYM  ", Mode::Event, 3).len(), 1);
    assert!(history.suggest("g", Mode::Event, 3).is_empty());
    assert!(history.suggest("ym", Mode::Event, 3).is_empty());
    assert!(history.suggest("swim", Mode::Event, 3).is_empty());
    assert!(history.suggest("", Mode::Event, 3).is_empty());
}

#[test]
fn the_exact_title_comes_first_then_the_commoner() {
    let mut events = gym();
    events.push(past("Gym buddy call", (2026, 12, 22), (9, 0), 30, "work"));
    events.push(past("Gym buddy call", (2026, 12, 15), (9, 0), 30, "work"));
    events.push(past("Gymnastics", (2026, 12, 20), (10, 0), 90, "personal"));
    let history = History::new(&events, &[], TZ);
    let titles: Vec<String> = history
        .suggest("gym", Mode::Event, 5)
        .into_iter()
        .map(|s| s.title)
        .collect();
    assert_eq!(titles, ["Gym", "Gym buddy call", "Gymnastics"]);
    assert_eq!(history.suggest("gym", Mode::Event, 2).len(), 2);
}

#[test]
fn whole_days_have_no_time() {
    let day = NaiveDate::from_ymd_opt(2026, 12, 25).unwrap();
    let event = PastEvent {
        account_id: "a".into(),
        calendar_id: "family".into(),
        title: "Christmas".into(),
        location: String::new(),
        start: When::Date(day),
        end: When::Date(day + Duration::days(1)),
        guests: Vec::new(),
    };
    let history = History::new(&[event], &[], TZ);
    let usual = &history.suggest("chri", Mode::Event, 3)[0];
    assert_eq!((usual.start, usual.length), (None, None));
    assert_eq!(usual.calendar, Some(("a".into(), "family".into())));
}

#[test]
fn a_place_or_guest_that_is_rare_is_not_usual() {
    let mut events = gym();
    for event in &mut events[1..] {
        event.location = String::new();
        event.guests.clear();
    }
    let history = History::new(&events, &[], TZ);
    let usual = &history.suggest("gym", Mode::Event, 3)[0];
    assert_eq!(usual.place, None);
    assert!(usual.guests.is_empty());
}

#[test]
fn tasks_are_suggested_by_their_titles() {
    let tasks = [
        task("Buy milk", "groceries"),
        task("Buy milk", "groceries"),
        task("Buy bread", "groceries"),
        task("Book dentist", "inbox"),
    ];
    let history = History::new(&[], &tasks, TZ);
    let titles: Vec<String> = history
        .suggest("buy", Mode::Task, 5)
        .into_iter()
        .map(|s| s.title)
        .collect();
    assert_eq!(titles, ["Buy milk", "Buy bread"]);
    let found = &history.suggest("book", Mode::Task, 5)[0];
    assert_eq!(found.calendar, Some(("a".into(), "inbox".into())));
    assert!(history.suggest("buy", Mode::Event, 5).is_empty());
}

#[test]
fn people_and_places_by_how_often() {
    let history = History::new(&gym(), &[], TZ);
    let people = history.people();
    assert_eq!(people[0].email, "sam@example.com");
    assert_eq!(people[0].name, "Sam Lee");
    assert_eq!(people.len(), 2);
    assert_eq!(history.places(), ["Pure Gym"]);
}

fn words() -> Words {
    Words {
        weekday: Some("monday".into()),
        time: Some("7am".into()),
        length: Some("for 1h".into()),
        calendar: Some("/per".into()),
        place: Some("at Pure Gym".into()),
        guests: Some("with sam@example.com".into()),
    }
}

fn quick(text: &str, off: Off) -> Quick {
    let calendars = ["Personal".to_owned(), "Work".to_owned()];
    let places = ["Pure Gym".to_owned()];
    let ctx = Context {
        calendars: &calendars,
        places: &places,
        off,
        ..Context::new(
            Mode::Event,
            NaiveDate::from_ymd_opt(2026, 12, 23).unwrap(),
            t(19, 20),
        )
    };
    read(text, &ctx)
}

#[test]
fn taking_a_suggestion_writes_its_words() {
    let q = quick("gym", Off::default());
    let line = take("gym", &q, Off::default(), "Gym", &words());
    assert_eq!(
        line,
        "Gym monday 7am for 1h /per at Pure Gym with sam@example.com"
    );
    // And the line reads back as it.
    let again = quick(&line, Off::default());
    assert_eq!(again.title, "Gym");
    assert_eq!(again.length, Some(60));
    assert_eq!(again.calendar, Some(0));
    assert_eq!(again.place.as_deref(), Some("Pure Gym"));
    assert_eq!(again.guests.len(), 1);
}

#[test]
fn what_was_said_is_kept() {
    let text = "gy at 6pm";
    let q = quick(text, Off::default());
    assert_eq!(q.title, "gy");
    let line = take(text, &q, Off::default(), "Gym", &words());
    assert!(line.starts_with("Gym at 6pm"), "{line}");
    assert!(!line.contains("7am"), "{line}");
    assert!(line.contains("for 1h"), "{line}");
    let again = quick(&line, Off::default());
    assert_eq!(again.title, "Gym");
}

#[test]
fn a_cleared_kind_is_not_added_again() {
    let off = Off::default().with(Kind::Length);
    let q = quick("gym /work", off);
    let line = take("gym /work", &q, off, "Gym", &words());
    assert!(!line.contains("for 1h"), "{line}");
    // The calendar was said.
    assert!(!line.contains("/per"), "{line}");
}

#[test]
fn a_title_that_does_not_continue_the_typed_one_is_left() {
    let text = "swim tomorrow";
    let q = quick(text, Off::default());
    let line = take(text, &q, Off::default(), "Gym", &Words::default());
    assert_eq!(line, "swim tomorrow");
}

fn at_end(text: &str, mode: Mode) -> Option<Trigger> {
    trigger(text, text.len(), mode)
}

#[test]
fn words_that_can_be_finished() {
    let found = at_end("Lunch /wo", Mode::Event).unwrap();
    assert_eq!(
        (found.want, found.typed.as_str(), found.range),
        (Want::Calendar, "wo", 6..9)
    );
    let found = at_end("Lunch #", Mode::Task).unwrap();
    assert_eq!((found.want, found.typed.as_str()), (Want::Calendar, ""));
    let found = at_end("Lunch with Sa", Mode::Event).unwrap();
    assert_eq!(
        (found.want, found.typed.as_str(), found.range),
        (Want::Person, "Sa", 11..13)
    );
    let found = at_end("Lunch with Sam L", Mode::Event).unwrap();
    assert_eq!((found.want, found.typed.as_str()), (Want::Person, "Sam L"));
    let found = at_end("Lunch at Caf", Mode::Event).unwrap();
    assert_eq!(
        (found.want, found.typed.as_str(), found.range),
        (Want::Place, "Caf", 9..12)
    );
    let found = at_end("Lunch at The Cro", Mode::Event).unwrap();
    assert_eq!((found.want, found.typed.as_str()), (Want::Place, "The Cro"));
    let found = at_end("Lunch @", Mode::Event).unwrap();
    assert_eq!((found.want, found.typed.as_str()), (Want::Place, ""));
    let found = at_end("Lunch @Caf", Mode::Event).unwrap();
    assert_eq!(found.typed, "Caf");
}

#[test]
fn nothing_to_finish() {
    assert_eq!(at_end("Lunch", Mode::Event), None);
    assert_eq!(at_end("Lunch ", Mode::Event), None);
    assert_eq!(at_end("Lunch with ", Mode::Event), None);
    assert_eq!(at_end("Lunch at ", Mode::Event), None);
    assert_eq!(at_end("Lunch at 3", Mode::Event), None);
    assert_eq!(at_end("Lunch at 3pm for", Mode::Event), None);
    // A task has no place or guest.
    assert_eq!(at_end("Call with Sa", Mode::Task), None);
    assert_eq!(at_end("Call at Caf", Mode::Task), None);
    // The caret is in the middle of a word.
    assert_eq!(trigger("Lunch /wo", 3, Mode::Event), None);
    assert_eq!(trigger("é", 1, Mode::Event), None);
}

#[test]
fn choices_finish_the_word() {
    let history = History::new(&gym(), &[], TZ);
    let calendars = [
        ("Personal".to_owned(), "/per".to_owned()),
        ("Work".to_owned(), "/work".to_owned()),
        ("Family & friends".to_owned(), "/fam".to_owned()),
    ];
    let pick = |text: &str| {
        let trigger = at_end(text, Mode::Event).unwrap();
        history
            .choices(&trigger, &calendars)
            .into_iter()
            .map(|c| c.insert)
            .collect::<Vec<_>>()
    };
    assert_eq!(pick("x /"), ["/per", "/work", "/fam"]);
    assert_eq!(pick("x /w"), ["/work"]);
    assert_eq!(pick("x /friends"), ["/fam"]);
    // Typed in full, it is done.
    assert_eq!(pick("x /work"), Vec::<String>::new());
    assert_eq!(pick("x /wor"), ["/work"]);
    assert_eq!(pick("x /Pe"), ["/per"]);
    assert_eq!(pick("x /zzz"), Vec::<String>::new());
    // Sam's first name says who he is; Kim has no name, so the address.
    assert_eq!(pick("x with s"), ["Sam"]);
    assert_eq!(pick("x with sam l"), ["Sam"]);
    assert_eq!(pick("x with k"), ["kim@example.com"]);
    assert_eq!(pick("x at pu"), ["Pure Gym"]);
    // A later word of the name finds it too.
    assert_eq!(pick("x at gym"), ["Pure Gym"]);
    assert_eq!(pick("x @"), ["Pure Gym"]);
    // Done is done.
    assert_eq!(pick("x at pure gym"), Vec::<String>::new());
}

#[test]
fn two_people_with_one_first_name_are_told_by_the_whole_name() {
    let mut events = gym();
    events[0].guests = vec![
        guest("alex@x.org", "Alex Kim"),
        guest("alex2@x.org", "Alex Ng"),
    ];
    let history = History::new(&events, &[], TZ);
    let trigger = at_end("x with al", Mode::Event).unwrap();
    let inserts: Vec<String> = history
        .choices(&trigger, &[])
        .into_iter()
        .map(|c| c.insert)
        .collect();
    assert_eq!(inserts.len(), 2);
    assert!(inserts.contains(&"Alex Kim".to_owned()));
    let known: Vec<Person> = history.people();
    assert!(known.iter().any(|p| p.name == "Alex Ng"));
}

proptest::proptest! {
    #[test]
    fn a_word_to_finish_is_always_inside_the_text(text in "\\PC{0,40}", at in 0usize..60) {
        let boundaries: Vec<usize> = text
            .char_indices()
            .map(|(i, _)| i)
            .chain([text.len()])
            .collect();
        let caret = boundaries[at % boundaries.len()];
        for mode in [Mode::Event, Mode::Task] {
            if let Some(found) = trigger(&text, caret, mode) {
                proptest::prop_assert!(found.range.start <= found.range.end);
                proptest::prop_assert_eq!(found.range.end, caret);
                proptest::prop_assert!(text.is_char_boundary(found.range.start));
                proptest::prop_assert!(text[found.range.clone()].contains(found.typed.as_str()));
            }
        }
    }

    #[test]
    fn taking_a_suggestion_never_panics(text in "\\PC{0,40}", title in "\\PC{0,12}") {
        let q = quick(&text, Off::default());
        let line = take(&text, &q, Off::default(), &title, &words());
        // Every word of the line was there, or came from the suggestion.
        for word in line.split_whitespace() {
            proptest::prop_assert!(
                text.contains(word) || title.contains(word) || words().each_text().any(|w| w.contains(word)),
                "{word:?}"
            );
        }
    }
}
