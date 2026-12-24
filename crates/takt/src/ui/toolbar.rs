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

/// What the bar has left for its two pills.
pub(super) struct BarRoom {
    /// For the event on now or next.
    pub next: f32,
    /// For the title of the entry that is timed. The clock is always there.
    pub title: Option<f32>,
}

/// Shares the bar out: the window without the sidebar's part of it, the
/// window's buttons, and what the dates, the arrows, Today, the view switch
/// and the icons need. The next event comes before the timer's title, which
/// is one the person at the keyboard gave it.
pub(super) fn bar_room(main: &MainView, window: &Window, cx: &App) -> BarRoom {
    let width = f32::from(window.viewport_size().width);
    let narrow = width < NARROW;
    let left = if main.sidebar_visible(window, cx) {
        SIDEBAR_WIDTH
    } else {
        76.
    };
    let running = main.running_entry(cx).is_some();
    let mut room = width - left - if narrow { 664. } else { 804. };
    if running {
        room -= if narrow { 90. } else { 120. };
    }
    if main.in_mode() {
        // The mode's name, beside the dates.
        room -= 125.;
    }
    let next = if up_next::has_pill(main) { 190. } else { 0. };
    let title = Some((room - next).min(180.)).filter(|title| running && *title >= 70.);
    BarRoom {
        next: room - title.unwrap_or(0.),
        title,
    }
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
                    let _ = this.update(cx, |view, cx| {
                        view.open_composer(crate::quick::Mode::Event, window, cx)
                    });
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
    let timesheet = {
        let this = this.clone();
        icon_button("toggle-timesheet", IconName::Timer, "Timesheet (Shift+T)")
            .text_color(t.text_tertiary)
            .selected(main.timesheet_visible())
            .on_click(move |_, window, cx| {
                let _ = this.update(cx, |view, cx| view.toggle_timesheet(window, cx));
            })
    };
    let running = main.running_entry(cx).is_some();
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
                })
                .children(crate::ui::planner_view::mode_badge(main, narrow, cx)),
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
            up_next::pill(main, this, bar_room(main, window, cx).next, cx)
                .unwrap_or_else(|| div().flex_1().into_any_element()),
        )
        // The timer that runs. It ticks on its own, apart from this bar.
        .when(running, |row| row.child(main.time.pill.clone()))
        .child(clickable(views))
        .child(
            h_flex()
                .flex_none()
                .occlude()
                .gap_1()
                .child(search)
                .child(tasks)
                .child(timesheet)
                .child(insights),
        )
        .into_any_element()
}
