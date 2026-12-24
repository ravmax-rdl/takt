use chrono::{NaiveDate, NaiveTime, Weekday};
use proptest::prelude::*;

use super::*;
use crate::rule::{End, Freq, On};

/// A Wednesday, at twenty past seven in the evening.
fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, 23).unwrap()
}

fn d(y: i32, m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, day).unwrap()
}

fn t(h: u32, m: u32) -> NaiveTime {
    NaiveTime::from_hms_opt(h, m, 0).unwrap()
}

fn calendars() -> Vec<String> {
    ["Personal", "Birthdays", "Family", "Work", "Workout"]
        .map(String::from)
        .to_vec()
}

fn people() -> Vec<Person> {
    vec![
        Person {
            name: "Sam Lee".into(),
            email: "sam@example.com".into(),
        },
        Person {
            name: "Alex Kim".into(),
            email: "alex@example.com".into(),
        },
        Person {
            name: "Alex Ng".into(),
            email: "alexng@example.com".into(),
        },
    ]
}

fn places() -> Vec<String> {
    vec!["home".into(), "Café Nero".into()]
}

fn event(text: &str) -> Quick {
    let (calendars, people, places) = (calendars(), people(), places());
    let ctx = Context {
        calendars: &calendars,
        people: &people,
        places: &places,
        ..Context::new(Mode::Event, today(), t(19, 20))
    };
    read(text, &ctx)
}

fn task(text: &str) -> Quick {
    let lists = ["Inbox", "Groceries"].map(String::from).to_vec();
    let ctx = Context {
        calendars: &lists,
        ..Context::new(Mode::Task, today(), t(19, 20))
    };
    read(text, &ctx)
}

fn day(text: &str) -> Option<Day> {
    event(text).day
}

fn on(text: &str) -> NaiveDate {
    match day(text) {
        Some(Day::On(date)) => date,
        other => panic!("{text:?} read as {other:?}"),
    }
}

fn clock(text: &str) -> Option<Clock> {
    event(text).clock
}

fn at(text: &str) -> NaiveTime {
    match clock(text) {
        Some(Clock::At(time)) => time,
        other => panic!("{text:?} read as {other:?}"),
    }
}

fn between(text: &str) -> (NaiveTime, NaiveTime) {
    match clock(text) {
        Some(Clock::Between(a, b)) => (a, b),
        other => panic!("{text:?} read as {other:?}"),
    }
}

fn title(text: &str) -> String {
    event(text).title
}

/// What `read` made of `text`, as the words of each part.
fn words(text: &str) -> Vec<(Kind, String)> {
    event(text)
        .parts
        .iter()
        .map(|part| (part.kind, text[part.range.clone()].to_owned()))
        .collect()
}

// ---- days ----

#[test]
fn relative_days() {
    assert_eq!(on("Lunch today"), today());
    assert_eq!(on("Lunch tomorrow"), d(2026, 12, 24));
    assert_eq!(on("Lunch tmr"), d(2026, 12, 24));
    assert_eq!(on("Lunch tmrw"), d(2026, 12, 24));
    assert_eq!(on("Lunch in 3 days"), d(2026, 12, 26));
    assert_eq!(on("Lunch in 2 weeks"), d(2027, 1, 6));
    assert_eq!(on("Lunch in a week"), d(2026, 12, 30));
    assert_eq!(on("Lunch in 1 month"), d(2027, 1, 23));
    assert_eq!(on("Lunch next week"), d(2026, 12, 30));
    assert_eq!(on("Lunch next month"), d(2027, 1, 23));
    assert_eq!(title("Lunch in 3 days"), "Lunch");
    assert_eq!(title("Lunch next week"), "Lunch");
}

#[test]
fn weekdays_come_from_today_on() {
    // Wednesday the 23rd.
    assert_eq!(on("Lunch friday"), d(2026, 12, 25));
    assert_eq!(on("Lunch fri"), d(2026, 12, 25));
    assert_eq!(on("Lunch on fri"), d(2026, 12, 25));
    assert_eq!(on("Lunch wednesday"), today());
    assert_eq!(on("Lunch monday"), d(2026, 12, 28));
    assert_eq!(on("Lunch this fri"), d(2026, 12, 25));
    assert_eq!(on("Lunch next fri"), d(2027, 1, 1));
    assert_eq!(on("Lunch next monday"), d(2026, 12, 28));
    assert_eq!(on("Lunch next wed"), d(2026, 12, 30));
    assert_eq!(title("Lunch next fri"), "Lunch");
}

#[test]
fn next_follows_the_week_start() {
    let ctx = Context {
        week_start: Weekday::Sun,
        ..Context::new(Mode::Event, today(), t(9, 0))
    };
    // The week of Sunday the 20th ends on Saturday the 26th.
    let quick = read("Lunch next sun", &ctx);
    assert_eq!(quick.day, Some(Day::On(d(2026, 12, 27))));
}

#[test]
fn dates_with_a_month_name() {
    assert_eq!(on("Party 24 dec"), d(2026, 12, 24));
    assert_eq!(on("Party 24th december"), d(2026, 12, 24));
    assert_eq!(on("Party dec 24"), d(2026, 12, 24));
    assert_eq!(on("Party December 24th"), d(2026, 12, 24));
    assert_eq!(on("Party 5 jan"), d(2027, 1, 5));
    assert_eq!(on("Party 1 jan 2028"), d(2028, 1, 1));
    assert_eq!(on("Party jan 1 2028"), d(2028, 1, 1));
    assert_eq!(on("Party 23 dec"), today());
    // A date that has passed this year is next year's.
    assert_eq!(on("Party 22 dec"), d(2027, 12, 22));
    assert_eq!(on("Party on 29 feb"), d(2028, 2, 29));
    assert_eq!(title("Party 24 dec"), "Party");
    assert_eq!(title("Party on 24 dec"), "Party");
}

#[test]
fn numeric_dates_are_day_first() {
    assert_eq!(on("Party 24/12"), d(2026, 12, 24));
    assert_eq!(on("Party 5/1"), d(2027, 1, 5));
    assert_eq!(on("Party 24/12/2027"), d(2027, 12, 24));
    assert_eq!(on("Party 2027-01-05"), d(2027, 1, 5));
    // Only month first makes a date.
    assert_eq!(on("Party 12/24"), d(2026, 12, 24));
    assert_eq!(title("Party 24/12"), "Party");
}

#[test]
fn a_fraction_is_not_a_date() {
    assert_eq!(day("Add 1/2 cup of sugar"), None);
    assert_eq!(title("Add 1/2 cup of sugar"), "Add 1/2 cup of sugar");
    assert_eq!(day("Check the a/b test"), None);
}

#[test]
fn a_weekday_may_decorate_a_date() {
    assert_eq!(on("Party Fri 25 Dec"), d(2026, 12, 25));
    assert_eq!(title("Party Fri 25 Dec"), "Party");
    assert_eq!(on("Party Sat, 26 dec"), d(2026, 12, 26));
}

#[test]
fn ranges_of_days_are_all_day_spans() {
    assert_eq!(
        day("Trip 24-27 dec"),
        Some(Day::Span(d(2026, 12, 24), d(2026, 12, 27)))
    );
    assert_eq!(
        day("Trip dec 24-27"),
        Some(Day::Span(d(2026, 12, 24), d(2026, 12, 27)))
    );
    assert_eq!(
        day("Offsite mon-wed"),
        Some(Day::Span(d(2026, 12, 28), d(2026, 12, 30)))
    );
    assert_eq!(
        day("Offsite fri-mon"),
        Some(Day::Span(d(2026, 12, 25), d(2026, 12, 28)))
    );
    assert_eq!(title("Trip 24-27 dec"), "Trip");
    // Not a time range.
    assert_eq!(clock("Trip 10-12 dec"), None);
}

// ---- times ----

#[test]
fn clock_times() {
    assert_eq!(at("Call 3pm"), t(15, 0));
    assert_eq!(at("Call 3 pm"), t(15, 0));
    assert_eq!(at("Call 3:30pm"), t(15, 30));
    assert_eq!(at("Call 15:00"), t(15, 0));
    assert_eq!(at("Call 9:30"), t(9, 30));
    assert_eq!(at("Call 930am"), t(9, 30));
    assert_eq!(at("Call 12am"), t(0, 0));
    assert_eq!(at("Call 12pm"), t(12, 0));
    assert_eq!(at("Call noon"), t(12, 0));
    assert_eq!(at("Call midnight"), t(0, 0));
    assert_eq!(at("Call @5pm"), t(17, 0));
    assert_eq!(title("Call 3pm"), "Call");
    assert_eq!(title("Call at 3pm"), "Call");
}

#[test]
fn a_bare_hour_after_at_takes_the_sensible_half() {
    assert_eq!(at("Call at 1"), t(13, 0));
    assert_eq!(at("Call at 3"), t(15, 0));
    assert_eq!(at("Call at 7"), t(19, 0));
    assert_eq!(at("Call at 8"), t(8, 0));
    assert_eq!(at("Call at 9"), t(9, 0));
    assert_eq!(at("Call at 11"), t(11, 0));
    assert_eq!(at("Call at 12"), t(12, 0));
    assert_eq!(at("Call at 15"), t(15, 0));
    assert_eq!(at("Call at 3:30"), t(15, 30));
    assert_eq!(at("Call at 09:30"), t(9, 30));
    assert_eq!(at("Call at 1530"), t(15, 30));
    // Without "at" a number is a number.
    assert_eq!(clock("Call 3"), None);
    assert_eq!(title("Call 3"), "Call 3");
}

#[test]
fn time_ranges() {
    assert_eq!(between("Meet 3-4pm"), (t(15, 0), t(16, 0)));
    assert_eq!(between("Meet 11-1pm"), (t(11, 0), t(13, 0)));
    assert_eq!(between("Meet 9am-5pm"), (t(9, 0), t(17, 0)));
    assert_eq!(between("Meet 9 to 5"), (t(9, 0), t(17, 0)));
    assert_eq!(between("Meet 9-5"), (t(9, 0), t(17, 0)));
    assert_eq!(between("Meet 14:00-15:30"), (t(14, 0), t(15, 30)));
    assert_eq!(between("Meet from 14:00 to 15:30"), (t(14, 0), t(15, 30)));
    assert_eq!(between("Meet from 2 to 3"), (t(14, 0), t(15, 0)));
    assert_eq!(between("Meet 9am to 5pm"), (t(9, 0), t(17, 0)));
    assert_eq!(between("Meet 9am-5"), (t(9, 0), t(17, 0)));
    assert_eq!(between("Meet 10pm-2am"), (t(22, 0), t(2, 0)));
    assert_eq!(title("Meet 3-4pm"), "Meet");
    assert_eq!(title("Meet from 14:00 to 15:30"), "Meet");
}

#[test]
fn something_that_is_not_a_range_of_hours_stays_text() {
    // The end would come before the start.
    assert_eq!(clock("Game 3-2"), None);
    assert_eq!(title("Game 3-2"), "Game 3-2");
    assert_eq!(clock("Read pages 3 to 5"), None);
    assert_eq!(clock("Read chapter 9-12"), None);
}

#[test]
fn parts_of_the_day() {
    assert_eq!(at("Run tomorrow morning"), t(9, 0));
    assert_eq!(at("Run this afternoon"), t(14, 0));
    assert_eq!(at("Run in the evening"), t(18, 0));
    assert_eq!(at("Run tonight"), t(19, 0));
    assert_eq!(on("Run tonight"), today());
    assert_eq!(title("Run tonight"), "Run");
    assert_eq!(title("Run tomorrow morning"), "Run");
    // The word leans the hour: tonight at 9 is 21:00.
    assert_eq!(at("Film tonight at 9"), t(21, 0));
    assert_eq!(at("Film tomorrow evening at 6"), t(18, 0));
    assert_eq!(at("Run tomorrow morning at 8"), t(8, 0));
    assert_eq!(title("Film tonight at 9"), "Film");
}

#[test]
fn a_part_of_the_day_is_a_title_word_when_it_starts_the_title() {
    assert_eq!(clock("Morning run"), None);
    assert_eq!(title("Morning run"), "Morning run");
    assert_eq!(title("Evening class notes"), "Evening class notes");
    assert_eq!(at("Run morning"), t(9, 0));
}

#[test]
fn bare_hours_are_not_times_before_a_name() {
    assert_eq!(clock("Meet at 5 Park Lane"), None);
    assert_eq!(title("Meet at 5th Avenue"), "Meet");
    assert_eq!(clock("Meet at 5th Avenue"), None);
    assert_eq!(
        event("Meet at 5th Avenue").place.as_deref(),
        Some("5th Avenue")
    );
}

#[test]
fn what_is_in_the_title_stays() {
    assert_eq!(title("Call 555 1234"), "Call 555 1234");
    assert_eq!(title("Windows 11 upgrade"), "Windows 11 upgrade");
    assert_eq!(title("Read 1984"), "Read 1984");
    assert_eq!(title("Sat exam prep"), "Sat exam prep");
    assert_eq!(title("SAT exam prep"), "SAT exam prep");
    assert_eq!(title("May report"), "May report");
    assert_eq!(title("Walk in the sun"), "Walk in the sun");
    assert_eq!(title("Sun salutation"), "Sun salutation");
    assert_eq!(title("We sat down and wed"), "We sat down and wed");
    assert_eq!(title("Order 66 pizza"), "Order 66 pizza");
    assert_eq!(title("Monday.com setup"), "Monday.com setup");
    assert_eq!(title("iPhone 15 pro"), "iPhone 15 pro");
    for text in [
        "Call 555 1234",
        "Windows 11 upgrade",
        "Read 1984",
        "Sat exam prep",
        "May report",
    ] {
        assert!(event(text).parts.is_empty(), "{text}");
    }
}

#[test]
fn a_short_weekday_needs_company() {
    // At the end or before a time, a short name is the day.
    assert_eq!(on("Lunch fri"), d(2026, 12, 25));
    assert_eq!(on("Standup mon 9am"), d(2026, 12, 28));
    assert_eq!(on("Sat 3pm exam prep"), d(2026, 12, 26));
    assert_eq!(on("Gym sat at 7"), d(2026, 12, 26));
    // Where it could be a word, not.
    assert_eq!(day("Gym sat"), None);
    assert_eq!(day("Gym FRI"), None);
    // Spelled out, it is the day.
    assert_eq!(on("Saturday exam prep"), d(2026, 12, 26));
    assert_eq!(title("Saturday exam prep"), "exam prep");
}

#[test]
fn a_time_already_past_is_left_for_the_plan() {
    // The reading says 15:00; the plan moves it to tomorrow.
    let quick = event("Call at 3");
    assert_eq!(quick.day, None);
    assert_eq!(quick.clock, Some(Clock::At(t(15, 0))));
}

// ---- lengths ----

#[test]
fn lengths() {
    assert_eq!(event("Gym for 45m").length, Some(45));
    assert_eq!(event("Gym for 1h30").length, Some(90));
    assert_eq!(event("Gym for 1h30m").length, Some(90));
    assert_eq!(event("Gym for 2 hours").length, Some(120));
    assert_eq!(event("Gym for 1 hour 30 min").length, Some(90));
    assert_eq!(event("Gym for 1.5h").length, Some(90));
    assert_eq!(event("Gym 30min").length, Some(30));
    assert_eq!(event("Gym for 45 min").length, Some(45));
    assert_eq!(event("Gym 45min").length, Some(45));
    assert_eq!(event("Gym 1h").length, Some(60));
    assert_eq!(event("Gym for an hour").length, Some(60));
    assert_eq!(event("Gym for half an hour").length, Some(30));
    assert_eq!(title("Gym for 45m"), "Gym");
    assert_eq!(title("Gym 30min at 7am"), "Gym");
}

#[test]
fn a_length_in_two_words_needs_for() {
    assert_eq!(event("Wait 2 hours").length, None);
    assert_eq!(title("Wait 2 hours"), "Wait 2 hours");
    assert_eq!(title("Take 5 min break"), "Take 5 min break");
}

#[test]
fn a_time_from_now() {
    // 19:20 now.
    assert_eq!(at("Call in 2 hours"), t(21, 20));
    // Today is the day it is already.
    assert_eq!(day("Call in 2 hours"), None);
    assert_eq!(at("Call in 45 minutes"), t(20, 5));
    assert_eq!(at("Call in half an hour"), t(19, 50));
    assert_eq!(at("Call in an hour"), t(20, 20));
    assert_eq!(title("Call in 2 hours"), "Call");
    // Past midnight it is the next day.
    assert_eq!(at("Call in 6 hours"), t(1, 20));
    assert_eq!(on("Call in 6 hours"), d(2026, 12, 24));
    // Days are days.
    assert_eq!(on("Call in 2 days"), d(2026, 12, 25));
    assert_eq!(clock("Call in 2 days"), None);
    assert_eq!(clock("Pay in 2 installments"), None);
}

#[test]
fn a_loose_unit_needs_for() {
    assert_eq!(event("Run 5m").length, None);
    assert_eq!(title("Run 5m"), "Run 5m");
    assert_eq!(event("Print 3d model").length, None);
    assert_eq!(event("Take 2 pills for 5 days").length, None);
    assert_eq!(title("Take 2 pills for 5 days"), "Take 2 pills for 5 days");
}

// ---- repeats ----

fn repeat(text: &str) -> Rule {
    event(text).repeat.unwrap_or_else(|| panic!("{text:?}"))
}

fn weekdays(rule: &Rule) -> Vec<Weekday> {
    match &rule.on {
        On::Weekdays(days) => days.clone(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn simple_repeats() {
    let rule = repeat("Standup every day");
    assert_eq!(
        (rule.freq, rule.interval, rule.on),
        (Freq::Daily, 1, On::Start)
    );
    assert_eq!(repeat("Standup daily").freq, Freq::Daily);
    assert_eq!(repeat("Review weekly").freq, Freq::Weekly);
    assert_eq!(repeat("Review every week").freq, Freq::Weekly);
    assert_eq!(repeat("Rent monthly").freq, Freq::Monthly);
    assert_eq!(repeat("Rent every month").freq, Freq::Monthly);
    assert_eq!(repeat("Tax yearly").freq, Freq::Yearly);
    assert_eq!(repeat("Tax annually").freq, Freq::Yearly);
    assert_eq!(repeat("Tax every year").freq, Freq::Yearly);
    assert_eq!(title("Standup every day"), "Standup");
}

#[test]
fn repeats_with_a_count() {
    let rule = repeat("Review every 2 weeks");
    assert_eq!((rule.freq, rule.interval), (Freq::Weekly, 2));
    let rule = repeat("Review every other week");
    assert_eq!((rule.freq, rule.interval), (Freq::Weekly, 2));
    let rule = repeat("Water plants every 3 days");
    assert_eq!((rule.freq, rule.interval), (Freq::Daily, 3));
    let rule = repeat("Bills every 3 months");
    assert_eq!((rule.freq, rule.interval), (Freq::Monthly, 3));
    assert_eq!(title("Review every 2 weeks"), "Review");
}

#[test]
fn repeats_on_weekdays() {
    let rule = repeat("Standup every weekday");
    assert_eq!(weekdays(&rule).len(), 5);
    assert!(!weekdays(&rule).contains(&Weekday::Sat));
    assert_eq!(
        weekdays(&repeat("Gym every mon and wed")),
        [Weekday::Mon, Weekday::Wed]
    );
    assert_eq!(
        weekdays(&repeat("Gym every wed, mon & fri")),
        [Weekday::Mon, Weekday::Wed, Weekday::Fri]
    );
    assert_eq!(
        weekdays(&repeat("Gym every mon/thu")),
        [Weekday::Mon, Weekday::Thu]
    );
    assert_eq!(weekdays(&repeat("Gym every tue")), [Weekday::Tue]);
    assert_eq!(weekdays(&repeat("Gym every weekend")).len(), 2);
    assert_eq!(title("Gym every mon and wed"), "Gym");
    assert_eq!(title("Gym every tue at 7am"), "Gym");
    // The day of the week is the repeat's, not the event's.
    assert_eq!(day("Gym every tue"), None);
}

#[test]
fn a_repeat_may_end() {
    let rule = repeat("Review weekly until 1 mar");
    assert_eq!(rule.end, End::Until(d(2027, 3, 1)));
    let rule = repeat("Review weekly for 10 times");
    assert_eq!(rule.end, End::Count(10));
    let rule = repeat("Review weekly 6 times");
    assert_eq!(rule.end, End::Count(6));
    assert_eq!(title("Review weekly until 1 mar"), "Review");
    assert_eq!(title("Review weekly for 10 times"), "Review");
    // The date that ends the rule is not the event's.
    assert_eq!(day("Review weekly until 1 mar"), None);
}

#[test]
fn an_end_without_a_repeat_is_title() {
    let quick = event("Hold until 1 mar");
    assert!(quick.repeat.is_none());
    assert_eq!(quick.title, "Hold until 1 mar");
    assert!(quick.parts.is_empty());
    assert_eq!(title("Read for 10 times"), "Read for 10 times");
}

// ---- places and people ----

#[test]
fn places_follow_at_or_an_at_sign() {
    assert_eq!(
        event("Coffee at Café Nero").place.as_deref(),
        Some("Café Nero")
    );
    assert_eq!(title("Coffee at Café Nero"), "Coffee");
    assert_eq!(event("Meeting @ Office").place.as_deref(), Some("Office"));
    assert_eq!(event("Meeting @Office").place.as_deref(), Some("Office"));
    assert_eq!(title("Meeting @ Office"), "Meeting");
    assert_eq!(event("Lunch at home").place.as_deref(), Some("home"));
    assert_eq!(
        event("Lunch at the office").place.as_deref(),
        Some("the office")
    );
}

#[test]
fn a_place_ends_where_something_else_starts() {
    let quick = event("Coffee at Café Nero tomorrow at 3pm for 45m");
    assert_eq!(quick.place.as_deref(), Some("Café Nero"));
    assert_eq!(quick.day, Some(Day::On(d(2026, 12, 24))));
    assert_eq!(quick.clock, Some(Clock::At(t(15, 0))));
    assert_eq!(quick.length, Some(45));
    assert_eq!(quick.title, "Coffee");
    let quick = event("Dinner at Pizza Express on friday");
    assert_eq!(quick.place.as_deref(), Some("Pizza Express"));
    assert_eq!(quick.day, Some(Day::On(d(2026, 12, 25))));
    let quick = event("Pub at The Crown with sam@example.com");
    assert_eq!(quick.place.as_deref(), Some("The Crown"));
    assert_eq!(quick.guests.len(), 1);
}

#[test]
fn a_time_wins_over_a_place() {
    let quick = event("Call at 5pm");
    assert_eq!(quick.place, None);
    assert_eq!(quick.clock, Some(Clock::At(t(17, 0))));
    // And at a name that is no time, it is a place.
    assert_eq!(event("Call at Sam's").place.as_deref(), Some("Sam's"));
}

#[test]
fn a_lower_case_at_is_a_word() {
    let quick = event("Stare at screens less");
    assert_eq!(quick.place, None);
    assert_eq!(quick.title, "Stare at screens less");
    assert_eq!(event("Look at the plan").place, None);
}

#[test]
fn emails_become_guests() {
    let quick = event("Lunch sam@example.com tomorrow");
    assert_eq!(quick.guests.len(), 1);
    assert_eq!(quick.guests[0].email, "sam@example.com");
    assert_eq!(quick.title, "Lunch");
    let quick = event("Lunch with bob@x.org and eve@y.org");
    assert_eq!(quick.guests.len(), 2);
    assert_eq!(quick.title, "Lunch");
    let quick = event("Review invite dan@x.org.");
    assert_eq!(quick.guests[0].email, "dan@x.org");
    assert_eq!(quick.title, "Review");
    // Not an address.
    assert_eq!(event("Email me @ home").guests.len(), 0);
}

#[test]
fn a_known_name_is_a_guest_and_stays_in_the_title() {
    let quick = event("Lunch with Sam tomorrow");
    assert_eq!(quick.guests.len(), 1);
    assert_eq!(quick.guests[0].email, "sam@example.com");
    assert_eq!(quick.title, "Lunch with Sam");
    let part = quick.part(Kind::Guests).unwrap();
    assert!(part.keep);
    assert_eq!(&"Lunch with Sam tomorrow"[part.range.clone()], "with Sam");
    let quick = event("Lunch with sam");
    assert_eq!(quick.guests.len(), 1);
    let quick = event("Lunch with Sam and Alex Kim");
    assert_eq!(quick.guests.len(), 2);
    assert_eq!(quick.title, "Lunch with Sam and Alex Kim");
}

#[test]
fn an_unknown_or_ambiguous_name_is_not_invented() {
    assert!(event("Lunch with Bob").guests.is_empty());
    assert_eq!(title("Lunch with Bob"), "Lunch with Bob");
    // Two Alexes: the first name does not say which.
    assert!(event("Lunch with Alex").guests.is_empty());
    assert_eq!(
        event("Lunch with Alex Ng").guests[0].email,
        "alexng@example.com"
    );
}

// ---- calendars, reminders, calls ----

#[test]
fn a_slash_or_hash_picks_a_calendar_by_its_start() {
    assert_eq!(event("Lunch /work").calendar, Some(3));
    assert_eq!(event("Lunch #work").calendar, Some(3));
    assert_eq!(event("Lunch /per").calendar, Some(0));
    assert_eq!(event("Lunch /fam").calendar, Some(2));
    assert_eq!(title("Lunch /work"), "Lunch");
    // "wor" starts two calendars, "work" is one of them.
    assert_eq!(event("Lunch /wor").calendar, None);
    assert_eq!(title("Lunch /wor"), "Lunch /wor");
    assert_eq!(event("Lunch /workout").calendar, Some(4));
    assert_eq!(event("Lunch /nothing").calendar, None);
    assert_eq!(title("Lunch /nothing"), "Lunch /nothing");
    assert_eq!(title("and/or"), "and/or");
}

#[test]
fn reminders() {
    assert_eq!(event("Call !10m").reminder, Some(10));
    assert_eq!(event("Call !1h").reminder, Some(60));
    assert_eq!(event("Call !1d").reminder, Some(1440));
    assert_eq!(event("Call !30").reminder, Some(30));
    assert_eq!(event("Call remind me 1h before").reminder, Some(60));
    assert_eq!(event("Call remind me 10 min before").reminder, Some(10));
    assert_eq!(event("Call remind 15m before").reminder, Some(15));
    assert_eq!(title("Call remind me 1h before"), "Call");
    assert_eq!(title("Call !10m"), "Call");
    assert_eq!(event("Remind me to call mum").reminder, None);
    assert_eq!(title("Remind me to call mum"), "Remind me to call mum");
}

#[test]
fn a_video_call() {
    assert!(event("Sync gmeet").meet);
    assert!(event("Sync with video call").meet);
    assert!(event("Sync with google meet").meet);
    assert!(event("Sync, meet link").meet);
    assert!(event("Sync video call tomorrow").meet);
    assert_eq!(title("Sync with video call"), "Sync");
    assert_eq!(title("Sync video call tomorrow"), "Sync");
    // As the title.
    assert!(!event("Video call with Sam").meet);
    assert_eq!(title("Video call with Sam"), "Video call with Sam");
    assert!(!event("Meet link prep").meet);
}

#[test]
fn all_day() {
    assert!(event("Holiday all day").all_day);
    assert!(event("Holiday allday tomorrow").all_day);
    assert!(event("Holiday all-day").all_day);
    assert_eq!(title("Holiday all day"), "Holiday");
    assert!(!event("All hands").all_day);
}

// ---- quotes, tasks, switches ----

#[test]
fn quoted_text_is_title() {
    let quick = event("Read \"1984 tomorrow\" tomorrow");
    assert_eq!(quick.title, "Read 1984 tomorrow");
    assert_eq!(quick.day, Some(Day::On(d(2026, 12, 24))));
    let quick = event("\"Lunch at 3pm\" at 4pm");
    assert_eq!(quick.title, "Lunch at 3pm");
    assert_eq!(quick.clock, Some(Clock::At(t(16, 0))));
    let quick = event("Call “Sam at Nero” fri");
    assert_eq!(quick.title, "Call Sam at Nero");
    assert!(quick.place.is_none());
    // An unclosed quote is just a character.
    let quick = event("5\" pipe tomorrow");
    assert_eq!(quick.title, "5\" pipe");
}

#[test]
fn tasks_read_a_day_and_a_list_only() {
    let quick = task("Buy milk tomorrow /groc");
    assert_eq!(quick.day, Some(Day::On(d(2026, 12, 24))));
    assert_eq!(quick.calendar, Some(1));
    assert_eq!(quick.title, "Buy milk");
    // A task has no time, length, repeat or place: they stay in the title.
    let quick = task("Call mum at 3pm for 1h every day at Nero");
    assert_eq!(quick.title, "Call mum at 3pm for 1h every day at Nero");
    assert!(quick.parts.is_empty());
    // And no spans.
    assert_eq!(task("Trip 24-27 dec").day, None);
    assert_eq!(task("Pay rent fri").day, Some(Day::On(d(2026, 12, 25))));
}

#[test]
fn a_cleared_kind_is_left_in_the_title() {
    let calendars = calendars();
    let ctx = Context {
        calendars: &calendars,
        off: Off::default().with(Kind::Date),
        ..Context::new(Mode::Event, today(), t(19, 20))
    };
    let quick = read("Lunch tomorrow at 1pm", &ctx);
    assert_eq!(quick.day, None);
    assert_eq!(quick.title, "Lunch tomorrow");
    assert_eq!(quick.clock, Some(Clock::At(t(13, 0))));
    let ctx = Context {
        off: Off::default().with(Kind::Time).with(Kind::Date),
        ..ctx
    };
    let quick = read("Lunch tomorrow at 1pm", &ctx);
    assert_eq!(quick.title, "Lunch tomorrow at 1pm");
    assert!(quick.parts.is_empty());
}

#[test]
fn the_first_of_a_kind_is_read() {
    let quick = event("Dinner tomorrow at 7 then drinks at 9 friday");
    assert_eq!(quick.day, Some(Day::On(d(2026, 12, 24))));
    assert_eq!(quick.clock, Some(Clock::At(t(19, 0))));
    assert!(quick.title.contains("drinks"));
    assert!(quick.title.contains("friday"));
}

// ---- the whole line ----

#[test]
fn a_whole_sentence() {
    let text = "Lunch with Sam tomorrow at 12:30 for 1h at Café Nero /work !10m gmeet";
    let quick = event(text);
    assert_eq!(quick.title, "Lunch with Sam");
    assert_eq!(quick.day, Some(Day::On(d(2026, 12, 24))));
    assert_eq!(quick.clock, Some(Clock::At(t(12, 30))));
    assert_eq!(quick.length, Some(60));
    assert_eq!(quick.place.as_deref(), Some("Café Nero"));
    assert_eq!(quick.calendar, Some(3));
    assert_eq!(quick.reminder, Some(10));
    assert!(quick.meet);
    assert_eq!(quick.guests.len(), 1);
    let kinds: Vec<Kind> = quick.parts.iter().map(|p| p.kind).collect();
    assert_eq!(
        kinds,
        [
            Kind::Guests,
            Kind::Date,
            Kind::Time,
            Kind::Length,
            Kind::Place,
            Kind::Calendar,
            Kind::Reminder,
            Kind::Meet
        ]
    );
}

#[test]
fn part_ranges_are_the_words() {
    let text = "Lunch tomorrow at 1pm /work";
    assert_eq!(
        words(text),
        [
            (Kind::Date, "tomorrow".to_owned()),
            (Kind::Time, "at 1pm".to_owned()),
            (Kind::Calendar, "/work".to_owned()),
        ]
    );
    let text = "Gym on fri for 45m.";
    assert_eq!(
        words(text),
        [
            (Kind::Date, "on fri".to_owned()),
            (Kind::Length, "for 45m".to_owned()),
        ]
    );
    assert_eq!(title(text), "Gym");
}

#[test]
fn the_title_is_tidy() {
    assert_eq!(title("  Lunch   tomorrow  "), "Lunch");
    assert_eq!(title("Lunch, tomorrow, at 3pm"), "Lunch");
    assert_eq!(title("tomorrow lunch"), "lunch");
    assert_eq!(title("Lunch tomorrow with the team"), "Lunch with the team");
    assert_eq!(title("tomorrow"), "");
    assert_eq!(title(""), "");
    assert_eq!(title("   "), "");
    assert_eq!(title("Meet Sam tomorrow."), "Meet Sam");
    assert_eq!(title("Café ☕ tomorrow"), "Café ☕");
}

#[test]
fn words_for_a_choice_read_back() {
    let today = today();
    for (date, expected) in [
        (today, "today"),
        (d(2026, 12, 24), "tomorrow"),
        (d(2026, 12, 27), "sunday"),
        (d(2026, 12, 31), "31 dec"),
        (d(2027, 1, 5), "5 jan"),
        (d(2028, 1, 5), "5 jan 2028"),
    ] {
        let said = day_words(date, today);
        assert_eq!(said, expected);
        assert_eq!(on(&format!("Lunch {said}")), date, "{said}");
    }
    for (time, expected) in [
        (t(0, 0), "midnight"),
        (t(9, 0), "9am"),
        (t(12, 0), "noon"),
        (t(15, 0), "3pm"),
        (t(15, 30), "15:30"),
        (t(9, 5), "09:05"),
    ] {
        let said = time_words(time);
        assert_eq!(said, expected);
        assert_eq!(at(&format!("Lunch {said}")), time, "{said}");
    }
    for minutes in [5, 15, 30, 45, 60, 90, 120, 135, 600] {
        let said = length_words(minutes);
        assert_eq!(
            event(&format!("Lunch {said}")).length,
            Some(minutes),
            "{said}"
        );
    }
    for minutes in [5, 10, 60, 120, 1440, 10080] {
        let said = reminder_words(minutes);
        assert_eq!(
            event(&format!("Lunch {said}")).reminder,
            Some(minutes),
            "{said}"
        );
    }
    let names = calendars();
    for ix in 0..names.len() {
        let word = calendar_word(&names, ix).unwrap();
        assert_eq!(event(&format!("Lunch {word}")).calendar, Some(ix), "{word}");
    }
}

#[test]
fn a_repeat_reads_back_from_its_words() {
    for text in [
        "every day",
        "every week",
        "every month",
        "every year",
        "every weekday",
        "every mon and wed",
        "every 2 weeks",
        "every 3 days",
    ] {
        let rule = repeat(&format!("Lunch {text}"));
        let said = repeat_words(&rule).unwrap();
        assert_eq!(repeat(&format!("Lunch {said}")), rule, "{text} -> {said}");
    }
}

proptest! {
    #[test]
    fn any_text_is_read_without_losing_a_word(text in "\\PC{0,60}") {
        check(&text)?;
    }

    #[test]
    fn any_sentence_is_read_without_losing_a_word(
        words in proptest::collection::vec(
            prop_oneof![
                Just("at"), Just("tomorrow"), Just("3pm"), Just("for"), Just("45m"),
                Just("every"), Just("mon"), Just("and"), Just("with"), Just("Sam"),
                Just("/work"), Just("!10m"), Just("\""), Just("until"), Just("24"),
                Just("dec"), Just("to"), Just("9"), Just("5"), Just("on"), Just("@"),
                Just("sam@example.com"), Just("Café"), Just("morning"), Just("next"),
                Just("fri"), Just("in"), Just("2"), Just("weeks"), Just("all"), Just("day"),
                Just("1h30"), Just("remind"), Just("me"), Just("before"), Just("noon"),
            ],
            0..12,
        )
    ) {
        check(&words.join(" "))?;
    }
}

/// Whatever the text, the ranges are on character boundaries, in order and
/// apart, and every word of the title is a word of the text.
fn check(text: &str) -> Result<(), TestCaseError> {
    for mode in [Mode::Event, Mode::Task] {
        let (calendars, people, places) = (calendars(), people(), places());
        let ctx = Context {
            calendars: &calendars,
            people: &people,
            places: &places,
            ..Context::new(mode, today(), t(19, 20))
        };
        let quick = read(text, &ctx);
        let mut end = 0;
        for part in &quick.parts {
            prop_assert!(part.range.start <= part.range.end);
            prop_assert!(part.range.end <= text.len());
            prop_assert!(text.is_char_boundary(part.range.start));
            prop_assert!(text.is_char_boundary(part.range.end));
            prop_assert!(part.range.start >= end, "overlap in {text:?}");
            end = part.range.end;
        }
        // Quote marks that closed a pair are not title.
        let bare = |text: &str| text.replace(['"', '“', '”'], "");
        let source: Vec<String> = text.split_whitespace().map(bare).collect();
        for word in quick.title.split_whitespace() {
            let word = bare(word);
            prop_assert!(
                source.iter().any(|w| w.contains(&word)),
                "{word:?} is not in {text:?}"
            );
        }
        prop_assert!(quick.title.len() <= text.len());
    }
    Ok(())
}

#[test]
fn a_space_before_the_suffix_of_a_one_word_range_is_read() {
    assert_eq!(between("Party 10-11 pm"), (t(22, 0), t(23, 0)));
    assert_eq!(title("Party 10-11 pm"), "Party");
    assert_eq!(between("Lunch 1-2 pm"), (t(13, 0), t(14, 0)));
    assert_eq!(title("Lunch 1-2 pm"), "Lunch");
    assert_eq!(between("Run 6-7 am"), (t(6, 0), t(7, 0)));
    assert_eq!(title("Run 6-7 am"), "Run");
}

#[test]
fn a_time_from_now_is_never_rounded_back_to_the_past() {
    // 19:20 now: one minute on rounds to 19:20, which is not ahead.
    assert_eq!(at("Call in 1 minute"), t(19, 25));
    assert_eq!(day("Call in 1 minute"), None);
    let (calendars, people, places) = (calendars(), people(), places());
    let ctx = Context {
        calendars: &calendars,
        people: &people,
        places: &places,
        ..Context::new(
            Mode::Event,
            today(),
            NaiveTime::from_hms_opt(10, 0, 30).unwrap(),
        )
    };
    let quick = read("Call in 2 minutes", &ctx);
    assert_eq!(quick.clock, Some(Clock::At(t(10, 5))));
    assert_eq!(quick.day, None);
}

#[test]
fn an_end_long_before_the_start_is_not_a_range() {
    assert_eq!(clock("Workshop 5pm-3pm"), None);
    assert_eq!(title("Workshop 5pm-3pm"), "Workshop 5pm-3pm");
    assert!(!matches!(
        clock("Workshop 17:00 to 15:00"),
        Some(Clock::Between(..))
    ));
    assert_eq!(between("Party 10pm-2am"), (t(22, 0), t(2, 0)));
    // Exactly twelve hours still runs over midnight.
    assert_eq!(between("Shift 9pm-9am"), (t(21, 0), t(9, 0)));
}

#[test]
fn a_calendar_without_letters_is_picked_by_its_place() {
    let names: Vec<String> = ["Work", "\u{1F4C5}", "Home"].map(String::from).to_vec();
    assert_eq!(calendar_word(&names, 1).as_deref(), Some("/2"));
    let ctx = Context {
        calendars: &names,
        ..Context::new(Mode::Event, today(), t(19, 20))
    };
    assert_eq!(read("Lunch /2", &ctx).calendar, Some(1));
    // A name that is there is still read as a name.
    assert_eq!(read("Lunch /work", &ctx).calendar, Some(0));
    // No such place: only a word.
    assert_eq!(read("Lunch /3", &ctx).calendar, None);
}
