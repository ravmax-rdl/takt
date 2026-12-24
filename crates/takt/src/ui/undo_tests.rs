//! Undo, driven through a headless window: the write each change makes, and
//! the write that takes it back.

use std::cell::Cell;
use std::time::Duration;

use gpui_kit::TestAppContext;
use gpui_kit::component::WindowExt as _;
use serde_json::json;
use takt_sync::{WriteError, WriteOp, WriteOutcome};

use crate::clock;
use crate::ui::editing_tests::{Rig, lunch, patch_of};
use crate::view::ViewKind;

fn today() -> chrono::NaiveDate {
    clock::now().date_naive()
}

/// How many notifications are on screen.
fn notices(rig: &Rig, cx: &mut TestAppContext) -> usize {
    let count = Cell::new(0);
    rig.act(cx, |window, cx| count.set(window.notifications(cx).len()));
    count.get()
}

fn depth(rig: &Rig, cx: &mut TestAppContext) -> usize {
    cx.read(|cx| rig.view.read(cx).undo_depth())
}

fn said(rig: &Rig, cx: &mut TestAppContext) -> Option<String> {
    cx.read(|cx| rig.view.read(cx).up_next_said().map(str::to_owned))
}

fn moved_to_14() -> serde_json::Value {
    let today = today();
    let mut moved = lunch(today);
    moved["etag"] = "\"2\"".into();
    moved["start"]["dateTime"] = format!("{today}T14:00:00Z").into();
    moved["end"]["dateTime"] = format!("{today}T15:00:00Z").into();
    moved
}

#[gpui_kit::test]
fn a_move_is_taken_back_with_the_old_times_against_the_new_etag(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[lunch(today())], cx);
    rig.drag(rig.block("lunch"), rig.slot(14), cx);
    let moving = rig.write();
    let (_, _, patch) = patch_of(&moving);
    let new_values = patch.clone();
    let WriteOp::Update { base: old, .. } = &moving.op else {
        unreachable!()
    };
    let old_values = old.clone();
    assert_eq!(depth(&rig, cx), 0, "nothing to undo before Google agrees");
    rig.accept(moving.id, moved_to_14(), cx);
    assert_eq!(depth(&rig, cx), 1);
    assert_eq!(notices(&rig, cx), 1, "a notification offers the undo");

    rig.press("ctrl-z", cx);
    let back = rig.write();
    assert_eq!(
        (back.account_id.as_str(), back.calendar_id.as_str()),
        ("acc", "cal")
    );
    let WriteOp::Update {
        event_id,
        etag,
        patch,
        base,
        move_to,
    } = &back.op
    else {
        panic!("an update is undone by an update");
    };
    assert_eq!(event_id, "lunch");
    assert_eq!(etag.as_deref(), Some("\"2\""), "the etag after the move");
    assert_eq!(patch, &old_values);
    assert_eq!(base, &new_values);
    assert!(move_to.is_none());
    assert_eq!(depth(&rig, cx), 0);

    // Undoing is not undone: when Google agrees, nothing is added.
    rig.accept(back.id, lunch(today()), cx);
    assert_eq!(depth(&rig, cx), 0);
    rig.press("ctrl-z", cx);
    rig.no_write();
    assert_eq!(said(&rig, cx).as_deref(), Some("Nothing to undo."));
}

#[gpui_kit::test]
fn undo_goes_back_through_the_changes_newest_first(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[lunch(today())], cx);
    rig.drag(rig.block("lunch"), rig.slot(14), cx);
    let first = rig.write();
    rig.accept(first.id, moved_to_14(), cx);

    rig.double_click(rig.block("lunch"), cx);
    rig.set(cx, |e| e.title.clone(), "Late lunch");
    rig.click("editor-save", cx);
    let rename = rig.write();
    let mut renamed = moved_to_14();
    renamed["summary"] = "Late lunch".into();
    renamed["etag"] = "\"3\"".into();
    rig.accept(rename.id, renamed, cx);
    assert_eq!(depth(&rig, cx), 2);

    rig.press("ctrl-z", cx);
    let back = rig.write();
    let (_, etag, patch) = patch_of(&back);
    assert_eq!(etag, Some("\"3\""));
    assert_eq!(
        patch,
        &json!({"summary": "Lunch"}),
        "the name comes back first"
    );
}

#[gpui_kit::test]
fn a_delete_is_taken_back_by_making_the_event_again(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[lunch(today())], cx);
    rig.press("tab", cx);
    rig.press("delete", cx);
    rig.click("ok", cx);
    let delete = rig.write();
    rig.answer(
        delete.id,
        None,
        Ok(WriteOutcome {
            calendar_id: "cal".into(),
            event_id: "lunch".into(),
        }),
        cx,
    );
    assert_eq!(depth(&rig, cx), 1);

    rig.press("ctrl-z", cx);
    let again = rig.write();
    assert!(!again.notify_guests);
    let WriteOp::Create { body } = &again.op else {
        panic!("a delete is undone by creating the event");
    };
    assert_eq!(body["summary"], "Lunch");
    assert_eq!(body["start"]["dateTime"], format!("{}T12:00:00Z", today()));
    assert!(body.get("id").is_none() && body.get("etag").is_none());

    let mut back = lunch(today());
    back["id"] = "lunch2".into();
    rig.accept(again.id, back, cx);
    assert_eq!(depth(&rig, cx), 0);
}

#[gpui_kit::test]
fn deleting_with_an_email_to_guests_makes_the_event_again_with_one(cx: &mut TestAppContext) {
    use crate::ui::editing_tests::with_guests;
    let rig = Rig::open(ViewKind::Week, &[with_guests(lunch(today()), true)], cx);
    rig.click(rig.block("lunch"), cx);
    rig.click("detail-delete", cx);
    rig.click("guests-notify", cx);
    let delete = rig.write();
    rig.answer(
        delete.id,
        None,
        Ok(WriteOutcome {
            calendar_id: "cal".into(),
            event_id: "lunch".into(),
        }),
        cx,
    );
    rig.press("ctrl-z", cx);
    let again = rig.write();
    assert!(
        again.notify_guests,
        "the guests were told, so they are told"
    );
    let WriteOp::Create { body } = &again.op else {
        panic!("create");
    };
    assert_eq!(
        body["attendees"],
        json!([{"email": "sam@example.com"}]),
        "without the user's own reply and the others' answers"
    );
}

#[gpui_kit::test]
fn a_new_event_is_taken_back_by_deleting_it(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.press("c", cx);
    rig.input("Team decamp", cx);
    rig.press("enter", cx);
    let create = rig.write();
    let mut created = lunch(today());
    created["id"] = "new01".into();
    created["summary"] = "Team decamp".into();
    rig.accept(create.id, created, cx);
    assert_eq!(depth(&rig, cx), 1);

    rig.press("ctrl-z", cx);
    let delete = rig.write();
    assert_eq!(
        delete.op,
        WriteOp::Delete {
            event_id: "new01".into(),
            instance: None
        }
    );
}

#[gpui_kit::test]
fn an_event_changed_in_google_since_is_not_undone(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[lunch(today())], cx);
    rig.drag(rig.block("lunch"), rig.slot(14), cx);
    let moving = rig.write();
    rig.accept(moving.id, moved_to_14(), cx);
    rig.press("ctrl-z", cx);
    let back = rig.write();
    // Google says the event is no longer as it was after the move.
    rig.answer(back.id, None, Err(WriteError::Conflict), cx);
    assert_eq!(
        rig.notice(cx).as_deref(),
        Some("Could not undo: the event changed in Google since.")
    );
    assert_eq!(depth(&rig, cx), 0, "the entry is used up");
}

#[gpui_kit::test]
fn a_created_event_that_was_edited_since_is_left_alone(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.press("c", cx);
    rig.input("Team decamp", cx);
    rig.press("enter", cx);
    let create = rig.write();
    let mut created = lunch(today());
    created["id"] = "new01".into();
    rig.accept(create.id, created.clone(), cx);

    // Sync brings in a newer version.
    created["etag"] = "\"9\"".into();
    takt_store::Store::open(&rig.db)
        .unwrap()
        .apply_event("acc", "cal", &crate::ui::editing_tests::item(created))
        .unwrap();
    rig.press("ctrl-z", cx);
    rig.no_write();
    assert_eq!(
        rig.notice(cx).as_deref(),
        Some("Could not undo: the event changed since it was made.")
    );
}

#[gpui_kit::test]
fn one_occurrence_or_a_series_deleted_offers_no_undo(cx: &mut TestAppContext) {
    let mut series = lunch(today());
    series["id"] = "weekly".into();
    series["recurrence"] = json!(["RRULE:FREQ=DAILY"]);
    let rig = Rig::open(ViewKind::Day, &[series], cx);
    let instance = format!("weekly_{}T120000Z", today().format("%Y%m%d"));
    rig.double_click(rig.block(&instance), cx);
    rig.click("editor-delete", cx);
    rig.press("1", cx);
    let delete = rig.write();
    rig.answer(
        delete.id,
        None,
        Ok(WriteOutcome {
            calendar_id: "cal".into(),
            event_id: "weekly".into(),
        }),
        cx,
    );
    assert_eq!(depth(&rig, cx), 0);
    assert_eq!(notices(&rig, cx), 0);
}

#[gpui_kit::test]
fn the_offer_stays_for_eight_seconds_and_the_key_still_works_after(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[lunch(today())], cx);
    rig.drag(rig.block("lunch"), rig.slot(14), cx);
    let moving = rig.write();
    rig.accept(moving.id, moved_to_14(), cx);
    assert_eq!(notices(&rig, cx), 1);
    // Past the five seconds other notifications stay.
    cx.executor().advance_clock(Duration::from_secs(7));
    cx.run_until_parked();
    assert_eq!(notices(&rig, cx), 1, "still offered at seven seconds");
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(notices(&rig, cx), 0, "gone after eight");
    assert_eq!(depth(&rig, cx), 1, "the key still takes it back");
}

#[gpui_kit::test]
fn a_failed_change_offers_nothing(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[lunch(today())], cx);
    rig.drag(rig.block("lunch"), rig.slot(14), cx);
    let moving = rig.write();
    rig.answer(moving.id, None, Err(WriteError::Offline), cx);
    assert_eq!(depth(&rig, cx), 0);
    rig.press("ctrl-z", cx);
    rig.no_write();
}

#[gpui_kit::test]
fn a_new_event_can_still_be_taken_back_after_an_edit_of_it_was_undone(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.press("c", cx);
    rig.input("Team decamp", cx);
    rig.press("enter", cx);
    let create = rig.write();
    let mut created = lunch(today());
    created["id"] = "new01".into();
    created["etag"] = "\"1\"".into();
    rig.accept(create.id, created.clone(), cx);

    rig.drag(rig.block("new01"), rig.slot(14), cx);
    let moving = rig.write();
    let mut moved = moved_to_14();
    moved["id"] = "new01".into();
    rig.accept(moving.id, moved, cx);
    assert_eq!(depth(&rig, cx), 2);

    rig.press("ctrl-z", cx);
    let back = rig.write();
    // Google answers the restore with an etag of its own.
    created["etag"] = "\"3\"".into();
    rig.accept(back.id, created, cx);
    assert_eq!(depth(&rig, cx), 1);

    rig.press("ctrl-z", cx);
    assert_eq!(
        rig.write().op,
        WriteOp::Delete {
            event_id: "new01".into(),
            instance: None
        },
        "the person's own undo is not a change from outside"
    );
}

/// Creates "Team decamp" with sam@example.com as a guest, through the editor.
fn create_with_a_guest(rig: &Rig, notify: bool, cx: &mut TestAppContext) -> u64 {
    rig.press("shift-c", cx);
    rig.input("Team decamp", cx);
    let editor = rig.editor(cx).unwrap();
    rig.act(cx, |window, cx| {
        let guest = editor.read(cx).guest.clone();
        guest.update(cx, |guest, cx| guest.focus(window, cx));
    });
    rig.input("sam@example.com", cx);
    rig.press("enter", cx);
    if !notify {
        rig.click("editor-notify", cx);
    }
    rig.click("editor-save", cx);
    let create = rig.write();
    assert_eq!(create.notify_guests, notify);
    let mut created = lunch(today());
    created["id"] = "new01".into();
    rig.accept(create.id, created, cx);
    create.id
}

#[gpui_kit::test]
fn taking_back_a_new_event_tells_the_guests_it_told_before(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    create_with_a_guest(&rig, true, cx);
    rig.press("ctrl-z", cx);
    let delete = rig.write();
    assert!(matches!(delete.op, WriteOp::Delete { .. }));
    assert!(delete.notify_guests, "the guests had the invitation");
}

#[gpui_kit::test]
fn taking_back_a_new_event_does_not_email_guests_that_were_not_emailed(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    create_with_a_guest(&rig, false, cx);
    rig.press("ctrl-z", cx);
    assert!(!rig.write().notify_guests);
}
