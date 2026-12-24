//! What sits in the title bar: the sidebar's switch, the shown dates,
//! previous and next, today, the view switch, search and tasks.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Selectable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::ui::controls::{button, icon_button, segment, segmented};
use crate::ui::look;
use crate::ui::main_view::MainView;
use crate::ui::sidebar::SIDEBAR_WIDTH;
use crate::ui::theme::{TextStyles as _, tokens};
use crate::ui::up_next;
use crate::view::{self, ViewKind};

/// Room gpui-kit's title bar leaves at its left edge: the traffic lights on
/// macOS, a margin elsewhere.
const BAR_INSET: f32 = if cfg!(target_os = "macos") { 80. } else { 12. };

/// Below this window width the views are named by their first letter, which is
/// also their key, and the week number goes, so the dates keep their room.
const NARROW: f32 = 960.;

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

/// Everything else in the bar drags the window, so what can be clicked has to
/// cover the bar beneath it.
fn clickable(element: impl IntoElement) -> Div {
    div().flex_none().occlude().child(element)
}

/// What the bar has left for the pill: the window without the sidebar's share
/// of the bar, the window's buttons, and what the dates, the arrows, Today,
/// the view switch and the two icons need.
fn pill_room(window: &Window, sidebar: bool) -> f32 {
    let width = f32::from(window.viewport_size().width);
    let narrow = width < NARROW;
    let left = if sidebar { SIDEBAR_WIDTH } else { 76. };
    let rest = if narrow { 600. } else { 740. };
    width - left - rest
}

pub fn render(
    main: &MainView,
    this: &WeakEntity<MainView>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let t = tokens(cx);
    let narrow = window.viewport_size().width < px(NARROW);
    let model = main.model().read(cx);
    let shown = model.view();
    let title = view::title(shown, model.anchor(), model.from, model.to);
    let subtitle = view::subtitle(shown, model.from).filter(|_| !narrow);
    let sidebar = main.sidebar_visible(window, cx);

    let step = |id: &'static str, name: IconName, tooltip: &'static str, count: i64| {
        let this = this.clone();
        icon_button(id, name, tooltip)
            .text_color(t.text_secondary)
            .on_click(move |_, window, cx| {
                let _ = this.update(cx, |view, cx| view.step(count, window, cx));
            })
    };
    let today = {
        let this = this.clone();
        button("today", "Today")
            .h(px(26.))
            .tooltip("Today (T)")
            .on_click(move |_, window, cx| {
                let _ = this.update(cx, |view, cx| view.go_today(window, cx));
            })
    };
    let toggle_sidebar = icon_button(
        "toggle-sidebar",
        IconName::PanelLeft,
        if sidebar {
            "Hide the sidebar (Ctrl+B)"
        } else {
            "Show the sidebar (Ctrl+B)"
        },
    )
    .text_color(t.text_tertiary)
    .on_click(move |_, _, cx| look::update(cx, |look| look.sidebar = !sidebar));
    // Without the sidebar its New event button moves up here.
    let new_event = (!sidebar).then(|| {
        let this = this.clone();
        clickable(
            icon_button("bar-new-event", IconName::Plus, "New event (C)")
                .text_color(t.text_tertiary)
                .on_click(move |_, window, cx| {
                    let _ = this.update(cx, |view, cx| view.new_event(None, window, cx));
                }),
        )
    });
    let search = {
        let this = this.clone();
        icon_button("open-palette", IconName::Search, "Search (Ctrl+K)")
            .text_color(t.text_tertiary)
            .on_click(move |_, window, cx| {
                let _ = this.update(cx, |view, cx| view.open_palette(window, cx));
            })
    };
    let tasks = {
        let this = this.clone();
        icon_button("toggle-tasks", IconName::ListTodo, "Tasks (G)")
            .text_color(t.text_tertiary)
            .selected(main.tasks_visible())
            .on_click(move |_, window, cx| {
                let _ = this.update(cx, |view, cx| view.toggle_tasks(window, cx));
            })
    };
    let insights = {
        let this = this.clone();
        icon_button(
            "toggle-insights",
            IconName::ChartNoAxesColumn,
            "Insights (Shift+I)",
        )
        .text_color(t.text_tertiary)
        .selected(main.insights_visible())
        .on_click(move |_, window, cx| {
            let _ = this.update(cx, |view, cx| view.toggle_insights(window, cx));
        })
    };
    let views = segmented().children(ViewKind::ALL.into_iter().map(|kind| {
        let this = this.clone();
        let label = if narrow {
            &kind.label()[..1]
        } else {
            kind.label()
        };
        segment(view_button_id(kind), label, kind == shown, cx)
            .tooltip(view_tooltip(kind))
            .on_click(move |_, window, cx| {
                let _ = this.update(cx, |view, cx| view.show_view(kind, window, cx));
            })
    }));

    h_flex()
        .size_full()
        .pr_2()
        .gap_2()
        .items_center()
        .child(
            h_flex()
                .flex_none()
                .gap_1()
                .items_center()
                // The dates line up with the calendar under them.
                .when(sidebar, |d| d.w(px(SIDEBAR_WIDTH - BAR_INSET - 4.)))
                .child(clickable(toggle_sidebar))
                .children(new_event),
        )
        .child(
            h_flex()
                .min_w_0()
                .gap_2()
                .items_center()
                .child(div().min_w_0().truncate().heading().child(title))
                .when_some(subtitle, |row, subtitle| {
                    row.child(
                        div()
                            .flex_none()
                            .caption()
                            .text_color(t.text_tertiary)
                            .child(subtitle),
                    )
                }),
        )
        .child(
            h_flex()
                .flex_none()
                .occlude()
                .child(step("prev", IconName::ChevronLeft, "Previous (K or P)", -1))
                .child(step("next", IconName::ChevronRight, "Next (J or N)", 1)),
        )
        .child(clickable(today))
        .child(
            up_next::pill(main, this, pill_room(window, sidebar), cx)
                .unwrap_or_else(|| div().flex_1().into_any_element()),
        )
        .child(clickable(views))
        .child(
            h_flex()
                .flex_none()
                .occlude()
                .gap_1()
                .child(search)
                .child(insights)
                .child(tasks),
        )
        .into_any_element()
}
