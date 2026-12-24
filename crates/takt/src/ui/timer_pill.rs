//! The running entry in the title bar: a dot in its calendar's colour, its
//! title, the time it has run and a stop button.
//!
//! The pill is a view of its own, so that the one second tick redraws it and
//! not the window. The tick runs only while a timer runs and the window is
//! on screen.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::h_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use takt_time::format_clock;

use crate::clock;
use crate::ui::controls::small_icon_button;
use crate::ui::main_view::MainView;
use crate::ui::theme::{TextStyles as _, tokens};
use crate::ui::toolbar::bar_room;
use crate::ui::tracker::Tracker;

/// Below this window width the stop button goes: the bar has no room for it. The
/// pill's card has a Stop button of its own.
const COMPACT: f32 = 960.;

pub(super) struct TimerPill {
    tracker: Entity<Tracker>,
    main: WeakEntity<MainView>,
    tick: Option<Task<()>>,
    _watch: Subscription,
}

impl TimerPill {
    pub fn new(
        tracker: &Entity<Tracker>,
        main: WeakEntity<MainView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let watch = cx.observe_in(tracker, window, |pill, _, window, cx| {
            pill.sync_tick(window, cx);
            cx.notify();
        });
        let mut pill = Self {
            tracker: tracker.clone(),
            main,
            tick: None,
            _watch: watch,
        };
        pill.sync_tick(window, cx);
        pill
    }

    /// Whether the one second tick is running.
    #[cfg(test)]
    pub fn is_ticking(&self) -> bool {
        self.tick.is_some()
    }

    /// Ticks while a timer runs, and not otherwise.
    fn sync_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let running = self.tracker.read(cx).running.is_some();
        match (running, self.tick.is_some()) {
            (true, false) => {
                self.tick = Some(cx.spawn_in(window, async move |this, cx| {
                    loop {
                        cx.background_executor().timer(Duration::from_secs(1)).await;
                        let go = this.update_in(cx, |pill, window, cx| {
                            if pill.tracker.read(cx).running.is_none() {
                                return false;
                            }
                            // A window in the tray, or minimised, shows
                            // nothing to keep up.
                            if crate::shell::window_showing(window) {
                                cx.notify();
                            }
                            true
                        });
                        if !go.unwrap_or(false) {
                            break;
                        }
                    }
                }));
            }
            (false, true) => self.tick = None,
            _ => {}
        }
    }
}

impl Render for TimerPill {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(entry) = self.tracker.read(cx).running.clone() else {
            return Empty.into_any_element();
        };
        let t = tokens(cx);
        let color = self
            .main
            .upgrade()
            .map_or(crate::agenda::DEFAULT_COLOR, |main| {
                main.read(cx).entry_color(&entry, cx)
            });
        let clock = format_clock((clock::now() - entry.start).num_seconds());
        let title_room = self
            .main
            .upgrade()
            .and_then(|main| bar_room(main.read(cx), window, cx).title);
        let compact = window.viewport_size().width < px(COMPACT);
        let title = if entry.title.is_empty() {
            "(No title)".to_owned()
        } else {
            entry.title.clone()
        };
        let (card, stop) = (self.main.clone(), self.main.clone());
        // What can be clicked has to cover the bar, which drags the window.
        h_flex()
            .id("timer-pill")
            .flex_none()
            .occlude()
            .h(px(26.))
            .pl(px(10.))
            .pr(px(2.))
            .gap(px(8.))
            .items_center()
            .rounded_full()
            .border_1()
            .border_color(t.border)
            .child(
                div()
                    .id("timer-open")
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .tooltip(|window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new("Change the entry")
                            .build(window, cx)
                    })
                    .on_click(move |_, window, cx| {
                        let _ = card.update(cx, |view, cx| view.open_timer_card(window, cx));
                    })
                    .child(
                        div()
                            .flex_none()
                            .size(px(8.))
                            .rounded_full()
                            .bg(rgb(t.event(color).bar)),
                    )
                    .when_some(title_room, |row, room| {
                        row.child(
                            div()
                                .max_w(px(room))
                                .truncate()
                                .caption_medium()
                                .text_color(t.text)
                                .child(title),
                        )
                    })
                    .child(
                        div()
                            .flex_none()
                            .mono(cx)
                            .text_color(t.text_secondary)
                            .child(clock),
                    )
                    .test_support(),
            )
            .when(!compact, |pill| {
                pill.child(
                    small_icon_button("timer-stop", IconName::CircleStop, "Stop the timer (S)")
                        .text_color(t.text_secondary)
                        .on_click(move |_, window, cx| {
                            let _ = stop.update(cx, |view, cx| view.stop_timer(window, cx));
                        }),
                )
            })
            .when(compact, |pill| pill.pr(px(10.)))
            .test_support()
            .into_any_element()
    }
}
