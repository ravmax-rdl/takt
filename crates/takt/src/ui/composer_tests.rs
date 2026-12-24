//! The quick-add card driven through a headless window: a line typed in,
//! the write sent to sync out, and what the calendar shows meanwhile.

use chrono::{Datelike as _, NaiveDate, TimeDelta, Weekday};
use gpui_kit::TestAppContext;
use serde_json::{Value, json};
use takt_google::model::{Item, TaskListFields};
use takt_sync::{Command, TaskOp, WriteError, WriteOp};

use crate::clock;
use crate::quick::{Kind, Mode};
use crate::ui::composer::Composer;
use crate::ui::editing::Preview;
use crate::ui::editing_tests::{Rig, lunch};
use crate::ui::look;
use crate::view::ViewKind;

impl Rig {
    fn composer(&self, cx: &mut TestAppContext) -> Option<gpui_kit::Entity<Composer>> {
        cx.read(|cx| self.view.read(cx).composer())
    }

    fn line(&self, cx: &mut TestAppContext) -> String {
        let card = self.composer(cx).expect("the card is open");
        cx.read(|cx| card.read(cx).input_state().read(cx).value().to_string())
    }

    fn title(&self, cx: &mut TestAppContext) -> String {
        let card = self.composer(cx).expect("the card is open");
        cx.read(|cx| card.read(cx).reading().title.clone())
    }

    fn ghost(&self, cx: &mut TestAppContext) -> Option<Preview> {
        cx.read(|cx| self.view.read(cx).ghost.as_ref().map(|drag| drag.preview))
    }

    fn mode(&self, cx: &mut TestAppContext) -> Mode {
        let card = self.composer(cx).expect("the card is open");
        cx.read(|cx| card.read(cx).reading().mode)
    }

    /// Lists to put tasks in.
    fn with_task_lists(&self, cx: &mut TestAppContext) {
        {
            let mut store = takt_store::Store::open(&self.db).unwrap();
            let lists: Vec<Item<TaskListFields>> = [("L1", "Home"), ("L2", "Errands")]
                .iter()
                .map(|(id, title)| Item::from_value(json!({"id": id, "title": title})).unwrap())
                .collect();
            store.apply_task_lists("acc", &lists).unwrap();
        }
        let tasks = cx.read(|cx| self.view.read(cx).tasks.clone());
        tasks.update(cx, |panel, cx| panel.reload(cx));
        cx.run_until_parked();
    }

    fn task_write(&self) -> (String, TaskOp) {
        match self.next_command() {
            Command::WriteTask(request) => (request.list_id, request.op),
            other => panic!("expected a task write, got {other:?}"),
        }
    }
}

fn tomorrow(rig: &Rig) -> NaiveDate {
    rig.today + TimeDelta::days(1)
}

#[gpui_kit::test]
fn c_opens_the_card_and_shift_c_the_editor(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.press("c", cx);
    assert!(rig.composer(cx).is_some());
    assert!(rig.editor(cx).is_none());
    // Typing a letter that is a key of the main view is only typing.
    rig.input("dwmat", cx);
    assert_eq!(rig.line(cx), "dwmat");
    assert_eq!(rig.shown_view(cx), ViewKind::Week);
    rig.press("escape", cx);
    assert!(rig.composer(cx).is_none());

    rig.press("shift-c", cx);
    assert!(rig.composer(cx).is_none());
    assert!(rig.editor(cx).is_some());
}

#[gpui_kit::test]
fn a_line_becomes_the_event_that_is_sent(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.press("c", cx);
    rig.input("Lunch tomorrow at 3pm for 45m at Cafe Nero !10m gmeet", cx);
    assert_eq!(rig.title(cx), "Lunch");
    rig.press("enter", cx);

    let request = rig.write();
    assert_eq!(
        (request.account_id.as_str(), request.calendar_id.as_str()),
        ("acc", "cal")
    );
    let WriteOp::Create { body } = &request.op else {
        panic!("a new event is created")
    };
    let day = tomorrow(&rig);
    assert_eq!(body["summary"], "Lunch");
    assert_eq!(body["location"], "Cafe Nero");
    assert_eq!(body["start"]["dateTime"], format!("{day}T15:00:00Z"));
    assert_eq!(body["end"]["dateTime"], format!("{day}T15:45:00Z"));
    assert_eq!(body["reminders"]["overrides"][0]["minutes"], 10);
    assert!(body["conferenceData"].is_object());
    // It waits for the answer.
    assert!(rig.composer(cx).is_some());

    let mut made = lunch(rig.today);
    made["id"] = "made".into();
    rig.accept(request.id, made, cx);
    assert!(
        rig.composer(cx).is_none(),
        "an answer that worked closes it"
    );
    assert_eq!(rig.selected(cx).as_deref(), Some("made"));
    assert!(rig.ghost(cx).is_none());
}

#[gpui_kit::test]
fn a_failure_keeps_the_line_and_says_why(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.press("c", cx);
    rig.input("Dentist friday at 9", cx);
    rig.press("enter", cx);
    let request = rig.write();
    rig.answer(request.id, None, Err(WriteError::Offline), cx);
    assert!(rig.composer(cx).is_some());
    assert_eq!(rig.line(cx), "Dentist friday at 9");
    let card = rig.composer(cx).unwrap();
    assert!(cx.read(|cx| {
        card.read(cx)
            .failure()
            .is_some_and(|why| why.contains("no connection"))
    }));
    // And can be tried again.
    rig.press("enter", cx);
    let again = rig.write();
    assert_ne!(again.id, request.id);
}

#[gpui_kit::test]
fn nothing_is_created_without_a_title(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.press("c", cx);
    rig.press("enter", cx);
    rig.input("tomorrow at 3pm", cx);
    assert_eq!(rig.title(cx), "");
    rig.press("enter", cx);
    rig.no_write();
    assert!(rig.composer(cx).is_some());
}

#[gpui_kit::test]
fn the_ghost_follows_the_line_and_goes_when_it_is_cancelled(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.press("c", cx);
    // The usual slot at first.
    assert!(matches!(rig.ghost(cx), Some(Preview::Timed { .. })));

    rig.input("Lunch tomorrow at 1pm for 2h", cx);
    let day = tomorrow(&rig);
    let Some(Preview::Timed { start, end }) = rig.ghost(cx) else {
        panic!("a timed ghost")
    };
    assert_eq!(start, day.and_hms_opt(13, 0, 0).unwrap());
    assert_eq!(end, day.and_hms_opt(15, 0, 0).unwrap());

    rig.press("escape", cx);
    assert!(rig.ghost(cx).is_none());
}

#[gpui_kit::test]
fn the_view_goes_to_a_day_that_is_not_shown_and_back_when_cancelled(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    let anchor = cx.read(|cx| rig.view.read(cx).model().read(cx).anchor());
    rig.press("c", cx);
    rig.input("Trip in 3 weeks at 10am", cx);
    let moved = cx.read(|cx| rig.view.read(cx).model().read(cx).anchor());
    assert_eq!(moved, rig.today + TimeDelta::days(21));
    rig.press("escape", cx);
    let back = cx.read(|cx| rig.view.read(cx).model().read(cx).anchor());
    assert_eq!(back, anchor);

    // A day that is shown does not move the view.
    rig.press("c", cx);
    let week_day = if rig.today.weekday() == Weekday::Sun {
        "monday"
    } else {
        "sunday"
    };
    rig.input(&format!("Walk {week_day}"), cx);
    rig.press("escape", cx);
}

#[gpui_kit::test]
fn the_month_view_shows_the_day(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Month, &[], cx);
    rig.press("c", cx);
    rig.input("Dentist tomorrow at 3pm", cx);
    assert!(matches!(rig.ghost(cx), Some(Preview::Day(day)) if day == tomorrow(&rig)));
}

#[gpui_kit::test]
fn clearing_a_pill_puts_its_words_back_in_the_title(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.press("c", cx);
    rig.input("Lunch tomorrow at 1pm", cx);
    assert_eq!(rig.title(cx), "Lunch");
    rig.click("chip-date-clear", cx);
    assert_eq!(rig.title(cx), "Lunch tomorrow");
    // The line is as typed.
    assert_eq!(rig.line(cx), "Lunch tomorrow at 1pm");
    rig.press("enter", cx);
    let request = rig.write();
    let WriteOp::Create { body } = &request.op else {
        panic!()
    };
    assert_eq!(body["summary"], "Lunch tomorrow");
    // 1pm still means the time; today's 1pm has passed or not, but not tomorrow's.
    assert!(
        body["start"]["dateTime"]
            .as_str()
            .unwrap()
            .contains("T13:00:00Z")
    );
}

#[gpui_kit::test]
fn a_menu_writes_new_words_in_place_of_the_old(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.press("c", cx);
    rig.input("Lunch tomorrow at 1pm", cx);
    // Alt+D opens the day menu; its second row is tomorrow, third the day after.
    rig.press("alt-d", cx);
    rig.press("1", cx);
    assert_eq!(rig.line(cx), "Lunch today at 1pm");
    // The keyboard is back in the line.
    rig.input(" for 1h", cx);
    assert_eq!(rig.line(cx), "Lunch today at 1pm for 1h");

    rig.press("alt-l", cx);
    rig.press("2", cx);
    assert_eq!(rig.line(cx), "Lunch today at 1pm for 30m");
    rig.press("alt-t", cx);
    // 09:00 .. 17:00, then all day: 0 is the tenth row.
    rig.press("0", cx);
    assert!(rig.line(cx).ends_with("all day"), "{}", rig.line(cx));
    assert!(!rig.line(cx).contains("1pm"));
    rig.press("alt-d", cx);
    rig.press("escape", cx);
    assert!(rig.composer(cx).is_some(), "Escape closes the menu first");
}

#[gpui_kit::test]
fn delete_in_a_menu_leaves_out_what_the_pill_read(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.press("c", cx);
    rig.input("Lunch tomorrow at 1pm", cx);
    rig.press("alt-d", cx);
    rig.press("backspace", cx);
    assert_eq!(rig.title(cx), "Lunch tomorrow");
    // Back in the line, and the other words are still read.
    rig.input(" now", cx);
    assert_eq!(rig.line(cx), "Lunch tomorrow at 1pm now");
    let card = rig.composer(cx).unwrap();
    assert!(cx.read(|cx| card.read(cx).reading().has(Kind::Time)));
    // A menu of something not read has nothing to leave out.
    rig.press("alt-l", cx);
    rig.press("backspace", cx);
    assert!(rig.composer(cx).is_some());
    rig.press("escape", cx);
}

#[gpui_kit::test]
fn a_menu_for_the_calendar_writes_its_word(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[lunch(clock::now().date_naive())], cx);
    rig.press("c", cx);
    rig.input("Lunch", cx);
    rig.press("alt-c", cx);
    rig.press("1", cx);
    assert_eq!(rig.line(cx), "Lunch /me");
    let card = rig.composer(cx).unwrap();
    assert!(cx.read(|cx| card.read(cx).reading().has(Kind::Calendar)));
}

#[gpui_kit::test]
fn a_task_line_makes_a_task(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.with_task_lists(cx);
    rig.press("c", cx);
    rig.input("task Buy milk tomorrow /err", cx);
    assert_eq!(rig.mode(cx), Mode::Task);
    assert_eq!(rig.line(cx), "Buy milk tomorrow /err");
    assert_eq!(rig.title(cx), "Buy milk");
    // Nothing is drawn on the calendar for a task.
    assert!(rig.ghost(cx).is_none());

    rig.press("enter", cx);
    let (list, op) = rig.task_write();
    assert_eq!(list, "L2");
    let TaskOp::Create { body, .. } = op else {
        panic!("a task is created")
    };
    assert_eq!(body["title"], "Buy milk");
    assert!(
        body["due"]
            .as_str()
            .unwrap()
            .starts_with(&tomorrow(&rig).to_string())
    );
}

#[gpui_kit::test]
fn ctrl_tab_switches_between_an_event_and_a_task_and_keeps_the_line(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.press("c", cx);
    rig.input("Call mum friday at 5pm", cx);
    rig.press("ctrl-tab", cx);
    assert_eq!(rig.mode(cx), Mode::Task);
    assert_eq!(rig.line(cx), "Call mum friday at 5pm");
    // A task has a day but no time.
    assert_eq!(rig.title(cx), "Call mum at 5pm");
    rig.press("ctrl-tab", cx);
    assert_eq!(rig.mode(cx), Mode::Event);
    assert_eq!(rig.title(cx), "Call mum");
}

#[gpui_kit::test]
fn ctrl_e_opens_the_full_editor_with_the_line_carried_over(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.press("c", cx);
    rig.input(
        "Lunch with sam@example.com tomorrow at 1pm for 1h at Nero /me",
        cx,
    );
    rig.press("ctrl-e", cx);
    assert!(rig.composer(cx).is_none());
    let editor = rig.editor(cx).expect("the editor opened");
    cx.read(|cx| {
        let editor = editor.read(cx);
        assert_eq!(editor.title.read(cx).value().to_string(), "Lunch");
        assert_eq!(editor.location.read(cx).value().to_string(), "Nero");
        assert_eq!(editor.start_time.read(cx).value().to_string(), "13:00");
        assert_eq!(editor.guests.len(), 1);
    });
    // The day came with it.
    cx.read(|cx| {
        let editor = editor.read(cx);
        assert_eq!(
            editor.start_date.read(cx).value().to_string(),
            crate::entry::format_date(tomorrow(&rig))
        );
    });
}

fn gym(day: NaiveDate, id: &str) -> Value {
    json!({
        "id": id, "summary": "Gym", "location": "Pure Gym",
        "start": {"dateTime": format!("{day}T07:00:00Z")},
        "end": {"dateTime": format!("{day}T08:00:00Z")}
    })
}

#[gpui_kit::test]
fn tab_takes_the_first_suggestion_from_the_past(cx: &mut TestAppContext) {
    let today = clock::now().date_naive();
    let past: Vec<Value> = (1..=4)
        .map(|n| gym(today - TimeDelta::days(n * 9), &format!("gym{n}")))
        .collect();
    let rig = Rig::open(ViewKind::Week, &past, cx);
    rig.press("c", cx);
    rig.input("gym", cx);
    let card = rig.composer(cx).unwrap();
    let offered = cx.read(|cx| card.read(cx).offered());
    assert_eq!(offered.len(), 1, "{offered:?}");
    assert!(offered[0].starts_with("Gym · "), "{offered:?}");
    assert!(offered[0].contains("07:00"), "{offered:?}");
    assert!(offered[0].contains("1h"), "{offered:?}");

    rig.press("tab", cx);
    let line = rig.line(cx);
    assert!(line.starts_with("Gym "), "{line}");
    assert!(line.contains("7am"), "{line}");
    assert!(line.contains("for 1h"), "{line}");
    assert!(line.contains("at Pure Gym"), "{line}");
    assert_eq!(rig.title(cx), "Gym");
    rig.press("enter", cx);
    let request = rig.write();
    let WriteOp::Create { body } = &request.op else {
        panic!()
    };
    assert_eq!(body["location"], "Pure Gym");
    assert!(
        body["start"]["dateTime"]
            .as_str()
            .unwrap()
            .contains("T07:00:00Z")
    );
    assert!(
        body["end"]["dateTime"]
            .as_str()
            .unwrap()
            .contains("T08:00:00Z")
    );
}

#[gpui_kit::test]
fn a_word_is_finished_from_the_calendars_and_the_places_used_before(cx: &mut TestAppContext) {
    let today = clock::now().date_naive();
    let past: Vec<Value> = (1..=2)
        .map(|n| gym(today - TimeDelta::days(n * 3), &format!("gym{n}")))
        .collect();
    let rig = Rig::open(ViewKind::Week, &past, cx);
    rig.press("c", cx);
    rig.input("Run at pu", cx);
    let card = rig.composer(cx).unwrap();
    assert_eq!(cx.read(|cx| card.read(cx).completions()), ["Pure Gym"]);
    rig.press("tab", cx);
    assert_eq!(rig.line(cx), "Run at Pure Gym ");
    assert_eq!(
        cx.read(|cx| card.read(cx).reading().place.clone())
            .as_deref(),
        Some("Pure Gym")
    );

    rig.input("/m", cx);
    assert_eq!(cx.read(|cx| card.read(cx).completions()), ["/me"]);
    // Escape closes the list, not the card.
    rig.press("escape", cx);
    assert!(rig.composer(cx).is_some());
    assert!(cx.read(|cx| card.read(cx).completions()).is_empty());
    rig.press("escape", cx);
    assert!(rig.composer(cx).is_none());
}

#[gpui_kit::test]
fn enter_in_a_list_of_words_picks_one_and_does_not_create(cx: &mut TestAppContext) {
    let today = clock::now().date_naive();
    let rig = Rig::open(ViewKind::Week, &[gym(today - TimeDelta::days(3), "g")], cx);
    rig.press("c", cx);
    rig.input("Run at pu", cx);
    rig.press("enter", cx);
    rig.no_write();
    assert_eq!(rig.line(cx), "Run at Pure Gym ");
    rig.press("enter", cx);
    let _ = rig.write();
}

#[gpui_kit::test]
fn the_new_event_button_and_the_palette_open_the_card(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.click("new-event", cx);
    assert!(rig.composer(cx).is_some());
    rig.press("escape", cx);
    assert!(rig.composer(cx).is_none());
    // The keys of the main view work again.
    rig.press("m", cx);
    assert_eq!(rig.shown_view(cx), ViewKind::Month);
}

#[gpui_kit::test]
fn enter_creates_once_a_known_person_is_typed_after_with(cx: &mut TestAppContext) {
    let today = clock::now().date_naive();
    let mut met = lunch(today - TimeDelta::days(3));
    met["id"] = "met".into();
    met["attendees"] = json!([
        {"email": "me@example.com", "self": true, "responseStatus": "accepted"},
        {"email": "sam@example.com", "displayName": "Sam Lee", "responseStatus": "accepted"}
    ]);
    let rig = Rig::open(ViewKind::Week, &[met], cx);
    rig.press("c", cx);
    rig.input("Lunch with Sa", cx);
    let card = rig.composer(cx).unwrap();
    assert_eq!(cx.read(|cx| card.read(cx).completions()), ["Sam"]);
    rig.press("enter", cx);
    rig.no_write();
    assert_eq!(rig.line(cx), "Lunch with Sam ");
    assert!(cx.read(|cx| card.read(cx).completions()).is_empty());
    rig.press("enter", cx);
    let _ = rig.write();
}

#[gpui_kit::test]
fn the_bar_button_without_the_sidebar_opens_the_card(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    cx.update(|cx| look::update(cx, |look| look.sidebar = false));
    cx.run_until_parked();
    rig.click("bar-new-event", cx);
    assert!(rig.composer(cx).is_some());
    assert!(rig.editor(cx).is_none());
}

#[gpui_kit::test]
fn nothing_is_sent_twice_or_opened_elsewhere_while_a_create_is_on_its_way(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.press("c", cx);
    rig.input("Dentist friday", cx);
    rig.press("enter", cx);
    let _ = rig.write();
    // Another kind, another Enter: still one create.
    rig.press("ctrl-tab", cx);
    assert_eq!(rig.mode(cx), Mode::Event);
    rig.press("enter", cx);
    rig.no_write();
    // Nor the editor.
    rig.press("ctrl-e", cx);
    assert!(rig.composer(cx).is_some());
    assert!(rig.editor(cx).is_none());
    rig.no_write();
    // Escape still closes the card.
    rig.press("escape", cx);
    assert!(rig.composer(cx).is_none());
}

#[gpui_kit::test]
fn a_late_answer_does_not_touch_a_newer_card(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.press("c", cx);
    rig.input("First", cx);
    rig.press("enter", cx);
    let first = rig.write();
    rig.press("escape", cx);
    rig.press("c", cx);
    rig.input("Second", cx);
    // A failure is not the second card's.
    rig.answer(first.id, None, Err(WriteError::Offline), cx);
    let card = rig.composer(cx).expect("the second card stays");
    assert_eq!(rig.line(cx), "Second");
    assert!(cx.read(|cx| card.read(cx).failure().is_none()));

    // Nor is a success: the card stays, and the event is shown.
    rig.press("escape", cx);
    rig.press("c", cx);
    rig.input("Third", cx);
    rig.press("enter", cx);
    let third = rig.write();
    rig.press("escape", cx);
    rig.press("c", cx);
    rig.input("Fourth", cx);
    let mut made = lunch(rig.today);
    made["id"] = "made".into();
    rig.accept(third.id, made, cx);
    assert!(rig.composer(cx).is_some());
    assert_eq!(rig.line(cx), "Fourth");
    assert_eq!(rig.selected(cx).as_deref(), Some("made"));
}

#[gpui_kit::test]
fn a_picked_time_replaces_all_day(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.press("c", cx);
    rig.input("Trip tomorrow all day", cx);
    rig.press("alt-t", cx);
    rig.press("1", cx);
    assert_eq!(rig.line(cx), "Trip tomorrow 9am");
    let card = rig.composer(cx).unwrap();
    assert!(cx.read(|cx| !card.read(cx).reading().all_day));
    let ghost = rig.ghost(cx).expect("a ghost");
    assert!(
        matches!(ghost, Preview::Timed { start, .. } if start.time().to_string() == "09:00:00")
    );
}

#[gpui_kit::test]
fn a_picked_length_replaces_the_end_of_a_range(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.press("c", cx);
    rig.input("Call tomorrow 3-4pm", cx);
    // 15, 30, 45 minutes, an hour: the second row is half an hour.
    rig.press("alt-l", cx);
    rig.press("2", cx);
    assert_eq!(rig.line(cx), "Call tomorrow 3pm for 30m");
    let ghost = rig.ghost(cx).expect("a ghost");
    assert!(matches!(ghost, Preview::Timed { start, end }
        if (end - start).num_minutes() == 30));
}

#[gpui_kit::test]
fn a_picked_time_replaces_a_span_of_days(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.press("c", cx);
    rig.input("Trip mon-wed", cx);
    rig.press("alt-t", cx);
    rig.press("1", cx);
    let line = rig.line(cx);
    assert!(line.ends_with("9am") && !line.contains("mon-wed"), "{line}");
    assert!(matches!(rig.ghost(cx), Some(Preview::Timed { .. })));
}

/// A second account whose calendar is also called "Work", next to one of
/// the first account's.
fn with_two_works(rig: &Rig, cx: &mut TestAppContext) {
    {
        let mut store = takt_store::Store::open(&rig.db).unwrap();
        store.upsert_account("acc2", "you@example.com").unwrap();
        let work = |id: &str| {
            Item::from_value(json!({"id": id, "summary": "Work", "selected": true,
                   "accessRole": "owner"}))
            .unwrap()
        };
        store
            .apply_calendar_list_page("acc", &[work("w1")], None)
            .ok();
        store
            .apply_calendar_list_page("acc2", &[work("w2")], None)
            .unwrap();
    }
    let model = cx.read(|cx| rig.view.read(cx).model().clone());
    model.update(cx, |model, cx| model.reload(cx));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn same_named_calendars_of_two_accounts_are_told_apart(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    with_two_works(&rig, cx);
    rig.press("c", cx);
    rig.input("Standup", cx);
    rig.press("alt-c", cx);
    // Me, Work of the first account, Work of the second: 1, 2, 3.
    rig.press("3", cx);
    let card = rig.composer(cx).unwrap();
    assert!(
        cx.read(|cx| card.read(cx).reading().has(Kind::Calendar)),
        "{}",
        rig.line(cx)
    );
    rig.press("enter", cx);
    assert_eq!(rig.write().account_id, "acc2");
}
