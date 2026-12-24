//! The right-click menu, duplicating, copying, zooming and the shortcuts
//! sheet, driven through a headless window.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{SharedString, TestAppContext};
use takt_sync::WriteOp;

use crate::clock;
use crate::ui::editing_tests::{Rig, lunch, with_guests};
use crate::view::ViewKind;

impl Rig {
    fn right_click(&self, id: impl Into<String>, cx: &mut TestAppContext) {
        let id = SharedString::from(id.into());
        self.act(cx, |window, cx| window.right_click(id, cx));
    }

    fn menu_is_open(&self, cx: &mut TestAppContext) -> bool {
        cx.read(|cx| self.view.read(cx).menu.is_some())
    }
}

fn today() -> chrono::NaiveDate {
    clock::now().date_naive()
}

#[gpui_kit::test]
fn a_right_click_selects_the_event_and_escape_closes_the_menu(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[lunch(today())], cx);
    rig.right_click(rig.block("lunch"), cx);
    assert!(rig.menu_is_open(cx));
    assert_eq!(rig.selected(cx).as_deref(), Some("lunch"));
    rig.press("escape", cx);
    assert!(!rig.menu_is_open(cx));

    // The keyboard is back in the grid: its keys work.
    rig.press("m", cx);
    assert_eq!(rig.shown_view(cx), ViewKind::Month);
}

#[gpui_kit::test]
fn the_menu_of_an_agenda_row_acts_on_that_row(cx: &mut TestAppContext) {
    let mut dinner = lunch(today());
    dinner["id"] = "dinner".into();
    dinner["summary"] = "Dinner".into();
    dinner["start"]["dateTime"] = format!("{}T18:00:00Z", today()).into();
    dinner["end"]["dateTime"] = format!("{}T19:00:00Z", today()).into();
    let rig = Rig::open(ViewKind::Agenda, &[lunch(today()), dinner], cx);
    // The first row is selected; the second one is right-clicked.
    rig.press("j", cx);
    rig.act(cx, |window, cx| {
        window.right_click(("agenda-row", 1_usize), cx);
    });
    assert!(rig.menu_is_open(cx));
    // Edit, Duplicate, Copy as text.
    for key in ["down", "down", "down", "enter"] {
        rig.press(key, cx);
    }
    let text = cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .unwrap_or_default();
    assert!(text.starts_with("Dinner, "), "{text}");
}

#[gpui_kit::test]
fn the_menu_of_an_empty_hour_keeps_the_keyboard(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    rig.right_click(rig.slot(14), cx);
    assert!(rig.menu_is_open(cx));
    rig.press("escape", cx);
    assert!(!rig.menu_is_open(cx), "the grid did not take the focus");

    // The first row is a new event at the half hour clicked.
    rig.right_click(rig.slot(14), cx);
    rig.press("down", cx);
    rig.press("enter", cx);
    let editor = rig.editor(cx).expect("the menu opened the editor");
    let start = cx.read(|cx| editor.read(cx).start_time.read(cx).value().to_string());
    assert!(start == "14:00" || start == "14:30", "{start}");
}

#[gpui_kit::test]
fn duplicating_opens_a_copy_that_is_saved_as_a_new_event(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[with_guests(lunch(today()), true)], cx);
    rig.click(rig.block("lunch"), cx);
    rig.press("secondary-d", cx);
    let editor = rig.editor(cx).expect("the copy opens in the editor");
    assert!(cx.read(|cx| editor.read(cx).is_new()));
    rig.no_write();

    rig.press("enter", cx);
    let request = rig.write();
    let WriteOp::Create { body } = &request.op else {
        panic!("a copy is a new event, not a change: {:?}", request.op)
    };
    assert_eq!(body["summary"], "Lunch");
    let guests = body["attendees"].as_array().unwrap();
    assert_eq!(guests.len(), 1, "without the account itself");
    assert_eq!(guests[0]["email"], "sam@example.com");
}

#[gpui_kit::test]
fn copying_puts_the_event_on_the_clipboard(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[lunch(today())], cx);
    rig.click(rig.block("lunch"), cx);
    rig.press("secondary-c", cx);
    let text = cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .unwrap_or_default();
    assert!(text.starts_with("Lunch, "), "{text}");
    assert!(text.contains("12:00–13:00"), "{text}");
}

#[gpui_kit::test]
fn zooming_keeps_the_time_in_the_middle_where_it_is(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[lunch(today())], cx);
    let middle = |cx: &mut TestAppContext| {
        cx.read(|cx| {
            let scroll = &rig.view.read(cx).grid_scroll;
            let half = f32::from(scroll.bounds().size.height) / 2.;
            (half - f32::from(scroll.offset().y)) / crate::ui::look::hour_height(cx)
        })
    };
    let before = middle(cx);
    rig.press("secondary-=", cx);
    rig.press("secondary-=", cx);
    assert_eq!(cx.read(crate::ui::look::hour_height), 80.);
    let after = middle(cx);
    assert!((before - after).abs() < 0.1, "{before} then {after}");
    rig.press("secondary-0", cx);
    assert_eq!(cx.read(crate::ui::look::hour_height), 52.);
}

#[gpui_kit::test]
fn an_event_is_still_dragged_to_the_right_time_when_zoomed(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[lunch(today())], cx);
    rig.press("secondary--", cx);
    rig.press("secondary--", cx);
    rig.drag(rig.slot(12), rig.slot(15), cx);
    let request = rig.write();
    let (_, _, patch) = crate::ui::editing_tests::patch_of(&request);
    let start = patch["start"]["dateTime"].as_str().unwrap();
    assert!(start.contains("T15:00"), "{start}");
}

#[gpui_kit::test]
fn the_shortcuts_sheet_opens_and_closes(cx: &mut TestAppContext) {
    let rig = Rig::open(ViewKind::Week, &[], cx);
    let open = |cx: &mut TestAppContext| cx.read(|cx| rig.view.read(cx).overlay.is_some());
    rig.press("?", cx);
    assert!(open(cx));
    rig.press("escape", cx);
    assert!(!open(cx));
    rig.press("d", cx);
    assert_eq!(rig.shown_view(cx), ViewKind::Day, "the keyboard is back");
}
