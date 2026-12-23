//! Repeating events through a headless window: the scope prompt from delete,
//! drop, reply and save, and the Repeats field.

use chrono::{NaiveDate, TimeDelta, Utc};
use gpui_kit::TestAppContext;
use serde_json::{Value, json};
use takt_store::When;
use takt_sync::{InstanceOf, WriteOp};

use super::editing_tests::{Rig, lunch, patch_of, with_guests};
use crate::view::ViewKind;

/// "Lunch" every day at 12:00 UTC since the day before yesterday, so that
/// today's occurrence is the third.
fn daily(today: NaiveDate) -> Value {
    let mut series = lunch(today - TimeDelta::days(2));
    series["id"] = "daily".into();
    series["recurrence"] = json!(["RRULE:FREQ=DAILY"]);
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
    let today = Utc::now().date_naive();
    (Rig::open(ViewKind::Day, events, cx), today)
}

// ---- Delete ----

#[gpui_kit::test]
fn delete_asks_which_events_and_each_key_picks_one(cx: &mut TestAppContext) {
    let today = Utc::now().date_naive();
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
    let today = Utc::now().date_naive();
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
    let today = Utc::now().date_naive();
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
    let today = Utc::now().date_naive();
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
    let today = Utc::now().date_naive();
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
    let today = Utc::now().date_naive();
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
    let today = Utc::now().date_naive();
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
    let today = Utc::now().date_naive();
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
    let today = Utc::now().date_naive();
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
