//! Above the calendar: the shown dates, previous and next, today, and the
//! view switch and the tasks button.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Selectable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::ui::controls::{button, icon_button, segment, segmented};
use crate::ui::main_view::MainView;
use crate::ui::theme::{TextStyles as _, tokens};
use crate::view::ViewKind;

pub const TOOLBAR_HEIGHT: f32 = 48.;

fn view_button_id(view: ViewKind) -> &'static str {
    match view {
        ViewKind::Day => "view-day",
        ViewKind::Week => "view-week",
        ViewKind::Month => "view-month",
        ViewKind::Agenda => "view-agenda",
    }
}

fn view_tooltip(view: ViewKind) -> &'static str {
    match view {
        ViewKind::Day => "Day (D or 1)",
        ViewKind::Week => "Week (W or 2)",
        ViewKind::Month => "Month (M or 3)",
        ViewKind::Agenda => "Agenda (A or 4)",
    }
}

pub fn render(
    title: String,
    subtitle: Option<String>,
    view: ViewKind,
    tasks_shown: bool,
    this: &WeakEntity<MainView>,
    cx: &App,
) -> AnyElement {
    let t = tokens(cx);
    let step = |id: &'static str, name: IconName, tooltip: &'static str, count: i64| {
        let this = this.clone();
        icon_button(id, name, tooltip).on_click(move |_, window, cx| {
            let _ = this.update(cx, |view, cx| view.step(count, window, cx));
        })
    };
    let today = {
        let this = this.clone();
        button("today", "Today")
            .tooltip("Today (T)")
            .on_click(move |_, window, cx| {
                let _ = this.update(cx, |view, cx| view.go_today(window, cx));
            })
    };
    let tasks = {
        let this = this.clone();
        icon_button("toggle-tasks", IconName::ListTodo, "Tasks (G)")
            .selected(tasks_shown)
            .on_click(move |_, window, cx| {
                let _ = this.update(cx, |view, cx| view.toggle_tasks(window, cx));
            })
    };
    h_flex()
        .w_full()
        .h(px(TOOLBAR_HEIGHT))
        .flex_none()
        .pl_4()
        .pr_3()
        .gap_2()
        .items_center()
        .border_b_1()
        .border_color(t.border)
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_2()
                .items_center()
                .child(div().min_w_0().truncate().title_medium().child(title))
                .when_some(subtitle, |row, subtitle| {
                    row.child(
                        div()
                            .flex_none()
                            .body()
                            .text_color(t.text_tertiary)
                            .child(subtitle),
                    )
                }),
        )
        .child(
            h_flex()
                .flex_none()
                .child(step("prev", IconName::ChevronLeft, "Previous (K or P)", -1))
                .child(step("next", IconName::ChevronRight, "Next (J or N)", 1)),
        )
        .child(today)
        .child(
            segmented(cx).children(ViewKind::ALL.into_iter().map(|kind| {
                let this = this.clone();
                segment(view_button_id(kind), kind.label(), kind == view, cx)
                    .tooltip(view_tooltip(kind))
                    .on_click(move |_, window, cx| {
                        let _ = this.update(cx, |view, cx| view.show_view(kind, window, cx));
                    })
            })),
        )
        .child(tasks)
        .into_any_element()
}
