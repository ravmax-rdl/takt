//! Repeating events through a headless window: the scope prompt from delete,
//! drop, reply and save, and the Repeats field.

use chrono::{NaiveDate, TimeDelta};
use gpui_kit::TestAppContext;
use serde_json::{Value, json};
use takt_store::When;
use takt_sync::{InstanceOf, WriteOp};

use super::editing_tests::{Rig, lunch, patch_of, with_guests};
use crate::clock;
use crate::view::ViewKind;

/// "Lunch" every day at 12:00 UTC since the day before yesterday, so that
/// today's occurrence is the third.
fn daily(today: NaiveDate) -> Value {
    let mut series = lunch(today - TimeDelta::days(2));
    series["id"] = "daily".into();
    series["recurrence"] = json!(["RRULE:FREQ=DAILY"]);
    // Google requires a zone on a repeating event.
    series["start"]["timeZone"] = "UTC".into();
    series["end"]["timeZone"] = "UTC".into();
    series
}

fn instance(today: NaiveDate) -> String {
    format!("daily_{}T120000Z", today.format("%Y%m%d"))
}

/// The rule of `daily` ended before today's occurrence.
fn ended(today: NaiveDate) -> Value {
    let yesterday = (today - TimeDelta::days(1)).format("%Y%m%d");
    json!({"recurrence": [format!("RRULE:FREQ=DAILY;UNTIL={yesterday}T235959Z")]})
}

fn open(events: &[Value], cx: &mut TestAppContext) -> (Rig, NaiveDate) {
    let today = clock::now().date_naive();
    (Rig::open(ViewKind::Day, events, cx), today)
}

// ---- Delete ----

#[gpui_kit::test]
fn delete_asks_which_events_and_each_key_picks_one(cx: &mut TestAppContext) {
    let today = clock::now().date_naive();
    let (rig, _) = open(&[daily(today)], cx);
    rig.click(rig.block(&instance(today)), cx);

    rig.press("delete", cx);
    rig.no_write();
    rig.press("1", cx);
    assert_eq!(
        rig.write().op,
        WriteOp::Delete {
            event_id: instance(today),
            instance: Some(InstanceOf {
                series_id: "daily".into(),
                original_start: When::At(today.and_hms_opt(12, 0, 0).unwrap().and_utc()),
            }),
        }
    );

    rig.press("delete", cx);
    rig.press("3", cx);
    assert_eq!(
        rig.write().op,
        WriteOp::Delete {
            event_id: "daily".into(),
            instance: None
        }
    );

    rig.press("delete", cx);
    rig.press("2", cx);
    let request = rig.write();
    let (event_id, etag, patch) = patch_of(&request);
    assert_eq!((event_id, etag), ("daily", Some("\"1\"")));
    assert_eq!(patch, &ended(today));
}

#[gpui_kit::test]
fn enter_takes_the_focused_choice_and_the_arrows_move_it(cx: &mut TestAppContext) {
    let today = clock::now().date_naive();
    let (rig, _) = open(&[daily(today)], cx);
    rig.click(rig.block(&instance(today)), cx);

    rig.press("delete", cx);
    rig.press("enter", cx);
    assert!(matches!(
        rig.write().op,
        WriteOp::Delete {
            instance: Some(_),
            ..
        }
    ));

    rig.press("delete", cx);
    rig.press("down", cx);
    rig.press("down", cx);
    rig.press("enter", cx);
    assert_eq!(
        rig.write().op,
        WriteOp::Delete {
            event_id: "daily".into(),
            instance: None
        }
    );

    rig.press("delete", cx);
    rig.click("scope-following", cx);
    assert!(matches!(rig.write().op, WriteOp::Update { .. }));
}

#[gpui_kit::test]
fn the_first_occurrence_is_not_offered_this_and_following(cx: &mut TestAppContext) {
    let today = clock::now().date_naive();
    let mut series = lunch(today);
    series["id"] = "daily".into();
    series["recurrence"] = json!(["RRULE:FREQ=DAILY"]);
    let (rig, _) = open(&[series], cx);
    rig.click(rig.block(&instance(today)), cx);
    rig.press("delete", cx);
    rig.press("2", cx);
    rig.no_write();
    rig.press("3", cx);
    assert!(matches!(
        rig.write().op,
        WriteOp::Delete { instance: None, .. }
    ));
}

#[gpui_kit::test]
fn a_series_with_guests_has_the_email_tick_box(cx: &mut TestAppContext) {
    let today = clock::now().date_naive();
    let (rig, _) = open(&[with_guests(daily(today), true)], cx);
    rig.click(rig.block(&instance(today)), cx);

    rig.press("delete", cx);
    rig.press("3", cx);
    assert!(rig.write().notify_guests, "ticked to begin with");

    rig.press("delete", cx);
    rig.click("scope-notify", cx);
    rig.press("3", cx);
    assert!(!rig.write().notify_guests);
}

#[gpui_kit::test]
fn a_single_event_still_gets_the_yes_or_no_question(cx: &mut TestAppContext) {
    let today = clock::now().date_naive();
    let (rig, _) = open(&[lunch(today)], cx);
    rig.click(rig.block("lunch"), cx);
    rig.press("delete", cx);
    rig.no_write();
    rig.click("ok", cx);
    assert!(matches!(
        rig.write().op,
        WriteOp::Delete { instance: None, .. }
    ));
}

// ---- Drop ----

#[gpui_kit::test]
fn a_drop_asks_and_all_events_goes_to_the_series(cx: &mut TestAppContext) {
    let today = clock::now().date_naive();
    let (rig, _) = open(&[daily(today)], cx);
    rig.drag(rig.block(&instance(today)), rig.slot(15), cx);
    rig.no_write();
    rig.press("3", cx);
    let request = rig.write();
    let (event_id, etag, patch) = patch_of(&request);
    assert_eq!((event_id, etag), ("daily", Some("\"1\"")));
    assert!(
        patch.get("start").is_some() && patch.get("end").is_some(),
        "{patch}"
    );
    // The series keeps its first day and takes the new time of day.
    let first = today - TimeDelta::days(2);
    assert_eq!(patch["start"]["dateTime"], format!("{first}T15:00:00Z"));
    assert_eq!(patch["end"]["dateTime"], format!("{first}T16:00:00Z"));
}

#[gpui_kit::test]
fn a_drop_for_this_event_goes_to_the_occurrence(cx: &mut TestAppContext) {
    let today = clock::now().date_naive();
    let (rig, _) = open(&[daily(today)], cx);
    rig.drag(rig.block(&instance(today)), rig.slot(15), cx);
    rig.press("1", cx);
    let request = rig.write();
    let (event_id, etag, _) = patch_of(&request);
    assert_eq!(event_id, instance(today));
    assert_eq!(etag, None);
}

#[gpui_kit::test]
fn escape_after_a_drop_sends_nothing_and_clears_the_preview(cx: &mut TestAppContext) {
    let today = clock::now().date_naive();
    let (rig, _) = open(&[daily(today)], cx);
    rig.drag(rig.block(&instance(today)), rig.slot(15), cx);
    assert!(
        cx.read(|cx| rig.view.read(cx).drag.is_some()),
        "the preview waits"
    );
    rig.press("escape", cx);
    rig.no_write();
    assert!(
        cx.read(|cx| rig.view.read(cx).drag.is_none()),
        "the preview is gone"
    );
}

// ---- Reply ----

#[gpui_kit::test]
fn a_reply_is_for_this_event_or_all_events(cx: &mut TestAppContext) {
    let today = clock::now().date_naive();
    let (rig, _) = open(&[with_guests(daily(today), false)], cx);
    rig.click(rig.block(&instance(today)), cx);
    rig.click("detail-reply-accepted", cx);
    rig.no_write();
    rig.press("2", cx);
    rig.no_write();
    rig.press("3", cx);
    let request = rig.write();
    assert!(!request.notify_guests, "a reply never emails");
    let (event_id, _, patch) = patch_of(&request);
    assert_eq!(event_id, "daily");
    assert_eq!(patch["attendees"][0]["responseStatus"], "accepted");
    assert_eq!(
        patch.as_object().unwrap().len(),
        1,
        "only the reply: {patch}"
    );
}

// ---- The editor ----

use chrono::{DateTime, Datelike as _, Weekday};
use takt_sync::WriteError;

use crate::rule::{End, Freq, On, Repeat, Rule};

fn rule(freq: Freq, on: On) -> Repeat {
    Repeat::Simple(Rule {
        freq,
        interval: 1,
        on,
        end: End::Never,
        week_start: None,
    })
}

fn code(day: Weekday) -> &'static str {
    ["MO", "TU", "WE", "TH", "FR", "SA", "SU"][day.num_days_from_monday() as usize]
}

/// Sets the editor's repeat as choosing from the select or filling the
/// Custom rows would.
fn set_repeat(rig: &Rig, repeat: Repeat, custom: bool, cx: &mut TestAppContext) {
    let editor = rig.editor(cx).expect("the editor is open");
    rig.act(cx, |window, cx| {
        editor.update(cx, |editor, cx| {
            editor.set_repeat(repeat, custom, window, cx)
        });
    });
}

#[gpui_kit::test]
fn a_new_event_can_repeat(cx: &mut TestAppContext) {
    let (rig, _) = open(&[], cx);
    rig.press("shift-c", cx);
    rig.input("Standup", cx);
    set_repeat(&rig, rule(Freq::Weekly, On::Start), false, cx);
    rig.press("enter", cx);
    let request = rig.write();
    let WriteOp::Create { body } = &request.op else {
        panic!("a new event is created")
    };
    let start = DateTime::parse_from_rfc3339(body["start"]["dateTime"].as_str().unwrap()).unwrap();
    assert_eq!(
        body["recurrence"],
        json!([format!("RRULE:FREQ=WEEKLY;BYDAY={}", code(start.weekday()))])
    );
}

#[gpui_kit::test]
fn the_custom_rows_are_read_into_the_rule(cx: &mut TestAppContext) {
    let (rig, _) = open(&[], cx);
    rig.press("shift-c", cx);
    rig.input("Review", cx);
    let custom = Repeat::Simple(Rule {
        freq: Freq::Weekly,
        interval: 2,
        on: On::Weekdays(vec![Weekday::Mon, Weekday::Wed]),
        end: End::Count(6),
        week_start: None,
    });
    set_repeat(&rig, custom, true, cx);
    // The interval and the count are what their inputs hold.
    rig.set(cx, |e| e.repeat.interval.clone(), "3");
    rig.set(cx, |e| e.repeat.count.clone(), "4");
    rig.click("editor-save", cx);
    let request = rig.write();
    let WriteOp::Create { body } = &request.op else {
        panic!("a new event is created")
    };
    assert_eq!(
        body["recurrence"],
        json!(["RRULE:FREQ=WEEKLY;COUNT=4;INTERVAL=3;BYDAY=MO,WE"])
    );

    // A count that is not a number is a problem, not a write.
    rig.answer(request.id, None, Err(WriteError::Offline), cx);
    rig.set(cx, |e| e.repeat.count.clone(), "many");
    rig.click("editor-save", cx);
    rig.no_write();
    let editor = rig.editor(cx).unwrap();
    assert!(cx.read(|cx| editor.read(cx).problem.is_some()));
}

#[gpui_kit::test]
fn a_preset_follows_the_start_date(cx: &mut TestAppContext) {
    let (rig, today) = open(&[], cx);
    rig.press("shift-c", cx);
    set_repeat(&rig, rule(Freq::Weekly, On::Start), false, cx);
    let editor = rig.editor(cx).unwrap();
    let label = |cx: &mut TestAppContext| cx.read(|cx| editor.read(cx).repeat_label(cx));
    let shown = label(cx);
    assert!(shown.starts_with("Weekly on "), "{shown}");

    let moved = today + TimeDelta::days(3);
    rig.set(
        cx,
        |e| e.start_date.clone(),
        &crate::entry::format_date(moved),
    );
    rig.press("enter", cx);
    rig.write();
    assert_eq!(label(cx), format!("Weekly on {}", moved.weekday()));
}

#[gpui_kit::test]
fn saving_an_occurrence_asks_which_events(cx: &mut TestAppContext) {
    let today = clock::now().date_naive();
    let (rig, _) = open(&[daily(today)], cx);
    rig.double_click(rig.block(&instance(today)), cx);
    rig.set(cx, |e| e.title.clone(), "Lunch out");

    rig.click("editor-save", cx);
    rig.no_write();
    rig.press("3", cx);
    let request = rig.write();
    let (event_id, etag, patch) = patch_of(&request);
    assert_eq!((event_id, etag), ("daily", Some("\"1\"")));
    assert_eq!(patch, &json!({"summary": "Lunch out"}));
    rig.answer(request.id, None, Err(WriteError::Offline), cx);

    rig.click("editor-save", cx);
    rig.press("1", cx);
    let request = rig.write();
    let (event_id, etag, patch) = patch_of(&request);
    assert_eq!(event_id, instance(today));
    assert_eq!(etag, None);
    assert_eq!(patch, &json!({"summary": "Lunch out"}));
    rig.answer(request.id, None, Err(WriteError::Offline), cx);

    rig.click("editor-save", cx);
    rig.press("2", cx);
    let request = rig.write();
    let WriteOp::Split {
        series_id,
        etag,
        shorten,
        body,
        recreate,
    } = &request.op
    else {
        panic!("this and following is a split, got {:?}", request.op)
    };
    assert_eq!(
        (series_id.as_str(), etag.as_deref()),
        ("daily", Some("\"1\""))
    );
    assert_eq!(shorten, &ended(today));
    assert_eq!(body["summary"], "Lunch out");
    assert_eq!(body["id"].as_str().unwrap().len(), 26);
    assert_eq!(body["recurrence"], json!(["RRULE:FREQ=DAILY"]));
    assert!(recreate.is_empty(), "no changed occurrences: {recreate:?}");
}

#[gpui_kit::test]
fn a_changed_rule_cannot_be_saved_for_this_event_alone(cx: &mut TestAppContext) {
    let today = clock::now().date_naive();
    let (rig, _) = open(&[daily(today)], cx);
    rig.double_click(rig.block(&instance(today)), cx);
    set_repeat(&rig, rule(Freq::Weekly, On::Start), false, cx);
    rig.click("editor-save", cx);
    rig.press("1", cx);
    rig.no_write();
    rig.press("3", cx);
    let request = rig.write();
    let (event_id, _, patch) = patch_of(&request);
    assert_eq!(event_id, "daily");
    let first = today - TimeDelta::days(2);
    assert_eq!(
        patch,
        &json!({"recurrence": [format!("RRULE:FREQ=WEEKLY;BYDAY={}", code(first.weekday()))]})
    );
}

#[gpui_kit::test]
fn an_untouched_occurrence_closes_without_asking(cx: &mut TestAppContext) {
    let today = clock::now().date_naive();
    let (rig, _) = open(&[daily(today)], cx);
    rig.double_click(rig.block(&instance(today)), cx);
    rig.click("editor-save", cx);
    rig.no_write();
    assert!(rig.editor(cx).is_none());
}

#[gpui_kit::test]
fn escape_in_the_prompt_keeps_the_editor_and_what_was_typed(cx: &mut TestAppContext) {
    let today = clock::now().date_naive();
    let (rig, _) = open(&[daily(today)], cx);
    rig.double_click(rig.block(&instance(today)), cx);
    rig.set(cx, |e| e.title.clone(), "Lunch out");
    rig.click("editor-save", cx);
    rig.press("escape", cx);
    rig.no_write();
    let editor = rig.editor(cx).expect("the editor stays open");
    cx.read(|cx| {
        let editor = editor.read(cx);
        assert!(!editor.saving);
        assert_eq!(editor.title.read(cx).value().as_ref(), "Lunch out");
    });
}

#[gpui_kit::test]
fn a_custom_rule_carries_the_weeks_first_day_for_days_and_weeks_only(cx: &mut TestAppContext) {
    let (rig, _) = open(&[], cx);
    rig.press("shift-c", cx);
    rig.input("Review", cx);
    set_repeat(&rig, rule(Freq::Weekly, On::Start), false, cx);
    let editor = rig.editor(cx).unwrap();
    // Choosing Custom from the select, as the web's form is entered (A1).
    rig.act(cx, |window, cx| {
        editor.update(cx, |editor, cx| {
            let date = editor.start_day(cx);
            editor.repeat.choose("Custom…", date, window, cx);
        });
    });
    rig.click("editor-save", cx);
    let request = rig.write();
    let WriteOp::Create { body } = &request.op else {
        panic!("a new event is created")
    };
    let start = DateTime::parse_from_rfc3339(body["start"]["dateTime"].as_str().unwrap()).unwrap();
    assert_eq!(
        body["recurrence"],
        json!([format!(
            "RRULE:FREQ=WEEKLY;WKST=MO;BYDAY={}",
            code(start.weekday())
        )])
    );
    rig.answer(request.id, None, Err(WriteError::Offline), cx);

    rig.click("editor-repeat-unit-months", cx);
    rig.click("editor-save", cx);
    let request = rig.write();
    let WriteOp::Create { body } = &request.op else {
        panic!("a new event is created")
    };
    assert_eq!(body["recurrence"], json!(["RRULE:FREQ=MONTHLY"]));
}

// ---- A split that stopped half way ----

use takt_sync::WriteOutcome;

fn unfinished() -> Result<WriteOutcome, WriteError> {
    Err(WriteError::Unfinished("no connection to Google".into()))
}

fn done() -> Result<WriteOutcome, WriteError> {
    Ok(WriteOutcome {
        calendar_id: "cal".into(),
        event_id: "new".into(),
    })
}

#[gpui_kit::test]
fn an_unfinished_split_is_finished_from_the_editor(cx: &mut TestAppContext) {
    let today = clock::now().date_naive();
    let (rig, _) = open(&[daily(today)], cx);
    rig.double_click(rig.block(&instance(today)), cx);
    rig.set(cx, |e| e.title.clone(), "Lunch out");
    rig.click("editor-save", cx);
    rig.press("2", cx);
    let first = rig.write();
    rig.answer(first.id, None, unfinished(), cx);

    let editor = rig.editor(cx).expect("the editor stays open");
    assert!(!cx.read(|cx| editor.read(cx).saving));
    assert!(
        rig.notice(cx).unwrap().contains("Both"),
        "{:?}",
        rig.notice(cx)
    );

    // What is typed now is not part of the retry.
    rig.set(cx, |e| e.title.clone(), "Something else");
    rig.click("editor-save", cx);
    // No prompt this time: the click sends at once.
    let again = rig.write();
    assert_eq!(again.op, first.op, "the same request, with the same new ID");
    assert_ne!(again.id, first.id);

    rig.answer(again.id, None, done(), cx);
    assert!(
        rig.editor(cx).is_none(),
        "a finished save closes the editor"
    );
    assert!(cx.read(|cx| rig.view.read(cx).unfinished.is_none()));
}

#[gpui_kit::test]
fn an_unfinished_drop_is_retried_or_left_from_the_bar(cx: &mut TestAppContext) {
    let today = clock::now().date_naive();
    let (rig, _) = open(&[daily(today)], cx);
    rig.drag(rig.block(&instance(today)), rig.slot(15), cx);
    rig.press("2", cx);
    let first = rig.write();
    rig.answer(first.id, None, unfinished(), cx);
    assert!(
        cx.read(|cx| rig.view.read(cx).drag.is_none()),
        "the preview is gone"
    );
    assert!(cx.read(|cx| rig.view.read(cx).unfinished.is_some()));

    rig.click("unfinished-retry", cx);
    let again = rig.write();
    assert_eq!(again.op, first.op);
    rig.answer(again.id, None, unfinished(), cx);
    assert!(
        cx.read(|cx| rig.view.read(cx).unfinished.is_some()),
        "still unfinished"
    );

    rig.click("unfinished-dismiss", cx);
    rig.no_write();
    assert!(cx.read(|cx| rig.view.read(cx).unfinished.is_none()));
}

#[gpui_kit::test]
fn a_retry_that_fails_can_be_tried_again(cx: &mut TestAppContext) {
    let today = clock::now().date_naive();
    let (rig, _) = open(&[daily(today)], cx);
    rig.drag(rig.block(&instance(today)), rig.slot(15), cx);
    rig.press("2", cx);
    let first = rig.write();
    rig.answer(first.id, None, unfinished(), cx);

    rig.click("unfinished-retry", cx);
    let second = rig.write();
    rig.answer(second.id, None, Err(WriteError::Offline), cx);
    assert!(
        cx.read(|cx| rig.view.read(cx).unfinished.is_some()),
        "the request is kept"
    );

    rig.click("unfinished-retry", cx);
    let third = rig.write();
    assert_eq!(third.op, first.op);
    rig.answer(third.id, None, done(), cx);
    assert!(cx.read(|cx| rig.view.read(cx).unfinished.is_none()));
}
