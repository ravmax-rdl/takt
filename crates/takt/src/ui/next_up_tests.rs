//! Joining calls, the pill under the dates and the "up next" card, driven
//! through a headless window.

use std::time::Duration;

use chrono::TimeDelta;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{SharedString, TestAppContext};
use serde_json::{Value, json};

use crate::clock;
use crate::ui::detail_panel::DetailContent;
use crate::ui::editing_tests::{Rig, lunch};
use crate::ui::up_next::OPENED;
use crate::view::ViewKind;

const ZOOM: &str = "https://us02web.zoom.us/j/81234567890?pwd=abc&from=addon";
const MEET: &str = "https://meet.google.com/abc-defg-hij";

fn today() -> chrono::NaiveDate {
    clock::now().date_naive()
}

/// Lunch with a Zoom link in its (HTML) description.
fn lunch_on_zoom() -> Value {
    let mut event = lunch(today());
    event["description"] = json!(format!(
        "Bring snacks<br><a href=\"{}\">Join Zoom Meeting</a>",
        ZOOM.replace('&', "&amp;")
    ));
    event
}

/// An hour from 14:00 with no call.
fn plain() -> Value {
    json!({
        "id": "plain", "etag": "\"1\"", "summary": "Reading group",
        "start": {"dateTime": format!("{}T14:00:00Z", today())},
        "end": {"dateTime": format!("{}T15:00:00Z", today())}
    })
}

/// An event with a Meet call that starts `minutes` from now (negative: began).
fn meet_in(minutes: i64, length: i64) -> Value {
    let start = clock::now() + TimeDelta::minutes(minutes);
    json!({
        "id": "standup", "etag": "\"1\"", "summary": "Standup",
        "start": {"dateTime": start.to_rfc3339()},
        "end": {"dateTime": (start + TimeDelta::minutes(length)).to_rfc3339()},
        "hangoutLink": MEET
    })
}

fn opened() -> Vec<String> {
    OPENED.with_borrow(Clone::clone)
}

fn forget_opened() {
    OPENED.with_borrow_mut(Vec::clear);
}

#[gpui_kit::test]
fn o_joins_the_selected_events_call(cx: &mut TestAppContext) {
    forget_opened();
    let rig = Rig::open(ViewKind::Week, &[lunch_on_zoom(), plain()], cx);
    rig.click(rig.block("lunch"), cx);
    rig.press("o", cx);
    assert_eq!(opened(), [ZOOM]);
}

#[gpui_kit::test]
fn o_on_an_event_without_a_call_joins_the_next_call_and_says_so(cx: &mut TestAppContext) {
    forget_opened();
    let rig = Rig::open(ViewKind::Week, &[plain(), meet_in(30, 30)], cx);
    rig.click(rig.block("plain"), cx);
    rig.press("o", cx);
    assert_eq!(opened(), [MEET]);
    let said = cx.read(|cx| rig.view.read(cx).up_next_said().map(str::to_owned));
    assert_eq!(
        said.as_deref(),
        Some("Reading group has no call. Joining Standup.")
    );
}

#[gpui_kit::test]
fn o_with_nothing_selected_joins_the_call_that_is_on(cx: &mut TestAppContext) {
    forget_opened();
    let rig = Rig::open(ViewKind::Week, &[meet_in(-10, 50)], cx);
    rig.press("o", cx);
    assert_eq!(opened(), [MEET]);
}

#[gpui_kit::test]
fn o_with_no_call_anywhere_says_so(cx: &mut TestAppContext) {
    forget_opened();
    let rig = Rig::open(ViewKind::Week, &[plain()], cx);
    rig.press("o", cx);
    assert!(opened().is_empty());
    let said = cx.read(|cx| rig.view.read(cx).up_next_said().map(str::to_owned));
    assert_eq!(said.as_deref(), Some("No call to join."));
    // With a plain event selected, too.
    rig.click(rig.block("plain"), cx);
    rig.press("o", cx);
    let said = cx.read(|cx| rig.view.read(cx).up_next_said().map(str::to_owned));
    assert_eq!(said.as_deref(), Some("Reading group has no call."));
    assert!(opened().is_empty());
}

#[gpui_kit::test]
fn the_details_offer_to_join_and_to_copy_the_link(cx: &mut TestAppContext) {
    forget_opened();
    let rig = Rig::open(ViewKind::Week, &[lunch_on_zoom(), plain()], cx);
    rig.click(rig.block("plain"), cx);
    let shown = cx.read(|cx| rig.view.read(cx).detail_actions.call.clone());
    assert!(shown.is_none(), "no call, no buttons");

    rig.click(rig.block("lunch"), cx);
    let call = cx
        .read(|cx| rig.view.read(cx).detail_actions.call.clone())
        .expect("the details know the call");
    assert_eq!(call.join_label(), "Join Zoom");
    assert!(cx.read(|cx| rig.view.read(cx).detail.is_some()));

    rig.click("detail-copy-link", cx);
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some(ZOOM));
    assert!(opened().is_empty(), "copying does not open it");

    rig.click("detail-join", cx);
    assert_eq!(opened(), [ZOOM]);
}

#[gpui_kit::test]
fn the_right_click_menu_offers_the_call(cx: &mut TestAppContext) {
    forget_opened();
    let rig = Rig::open(ViewKind::Week, &[lunch_on_zoom(), plain()], cx);
    let block = SharedString::from(rig.block("lunch"));
    rig.act(cx, |window, cx| window.right_click(block, cx));
    assert!(cx.read(|cx| rig.view.read(cx).menu.is_some()));
    // The first row is the join row: down and enter pick it.
    rig.press("down", cx);
    rig.press("enter", cx);
    assert_eq!(opened(), [ZOOM]);
}

#[gpui_kit::test]
fn the_pill_names_the_next_event_and_joins_it(cx: &mut TestAppContext) {
    forget_opened();
    let rig = Rig::open(ViewKind::Week, &[plain(), meet_in(6, 30)], cx);
    cx.run_until_parked();
    rig.frame(cx);
    let events = cx.read(|cx| rig.view.read(cx).up_next_data().events.clone());
    assert!(events.iter().any(|e| e.title == "Standup"));

    // Six minutes ahead: inside the last ten, so Join is there.
    rig.click("join-next", cx);
    assert_eq!(opened(), [MEET]);

    // A click on the text shows the event.
    rig.click("up-next-pill", cx);
    cx.run_until_parked();
    assert_eq!(rig.selected(cx).as_deref(), Some("standup"));
    let title = cx.read(|cx| match &rig.view.read(cx).detail {
        Some(DetailContent::Event(d)) => Some(d.title.clone()),
        _ => None,
    });
    assert_eq!(title.as_deref(), Some("Standup"));
}

#[gpui_kit::test]
fn the_pill_has_no_join_button_while_the_call_is_far_off(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[meet_in(45, 30)], cx);
    cx.run_until_parked();
    rig.frame(cx);
    // The pill is drawn, but its button waits for the last ten minutes.
    let now = clock::now();
    let data = cx.read(|cx| rig.view.read(cx).up_next_data().clone());
    let focus = crate::next_up::focus(&data.events, now).expect("something is next");
    assert!(focus.joinable(now).is_none());
}

#[gpui_kit::test]
fn i_opens_the_card_and_arrows_and_enter_open_an_event(cx: &mut TestAppContext) {
    forget_opened();
    let rig = Rig::open(
        ViewKind::Week,
        &[
            meet_in(20, 30),
            json!({
                "id": "later", "etag": "\"1\"", "summary": "Retro",
                "start": {"dateTime": (clock::now() + TimeDelta::minutes(120)).to_rfc3339()},
                "end": {"dateTime": (clock::now() + TimeDelta::minutes(150)).to_rfc3339()}
            }),
        ],
        cx,
    );
    cx.run_until_parked();
    rig.frame(cx);
    assert!(!card_open(&rig, cx));
    rig.press("i", cx);
    assert!(card_open(&rig, cx));

    // The first event is picked; down goes to the second; Enter opens it.
    rig.press("down", cx);
    rig.press("enter", cx);
    assert!(!card_open(&rig, cx), "opening an event closes the card");
    cx.run_until_parked();
    assert_eq!(rig.selected(cx).as_deref(), Some("later"));

    // Escape closes it too, and `o` in it joins the picked event.
    rig.press("i", cx);
    rig.press("escape", cx);
    assert!(!card_open(&rig, cx));
    rig.press("i", cx);
    rig.press("o", cx);
    assert_eq!(opened(), [MEET]);
    assert!(!card_open(&rig, cx));
}

#[gpui_kit::test]
fn the_pointer_opens_the_card_and_leaving_closes_it(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[meet_in(20, 30)], cx);
    cx.run_until_parked();
    rig.frame(cx);
    let view = rig.view.clone();
    view.update(cx, |view, cx| view.hover_pill_for_test(true, cx));
    assert!(!card_open(&rig, cx), "not at once");
    cx.executor().advance_clock(Duration::from_millis(300));
    cx.run_until_parked();
    assert!(card_open(&rig, cx));

    // A pointer that moves from the pill to the card keeps it.
    view.update(cx, |view, cx| {
        view.hover_pill_for_test(false, cx);
        view.hover_card_for_test(true, cx);
    });
    cx.executor().advance_clock(Duration::from_millis(400));
    cx.run_until_parked();
    assert!(card_open(&rig, cx));

    view.update(cx, |view, cx| view.hover_card_for_test(false, cx));
    cx.executor().advance_clock(Duration::from_millis(400));
    cx.run_until_parked();
    assert!(!card_open(&rig, cx));

    // One opened with the keyboard stays until it is closed.
    rig.press("i", cx);
    view.update(cx, |view, cx| view.hover_card_for_test(false, cx));
    cx.executor().advance_clock(Duration::from_millis(400));
    cx.run_until_parked();
    assert!(card_open(&rig, cx));
}

fn card_open(rig: &Rig, cx: &mut TestAppContext) -> bool {
    cx.read(|cx| rig.view.read(cx).glance_is_open())
}
