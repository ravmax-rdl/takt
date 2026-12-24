//! The small card that changes one tracked entry: its title, day, times and
//! calendar, or throws it away. It opens from the timer's pill and from a
//! tracked block of the calendar.

use chrono_tz::Tz;
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::h_flex;
use gpui_kit::component::input::{Escape, InputEvent};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use takt_time::{Entry, Origin};

use crate::clock;
use crate::keys::{CloseSettings, SETTINGS_CONTEXT};
use crate::ui::controls::{floating_card, ghost_button, icon, primary_button, small_icon_button};
use crate::ui::entry_form::EntryForm;
use crate::ui::main_view::MainView;
use crate::ui::theme::{TextStyles as _, tokens};
use crate::ui::timing::CalChoice;
use crate::ui::tracker::Tracker;

const WIDTH: f32 = 380.;

pub(super) struct EntryCard {
    main: WeakEntity<MainView>,
    tracker: Entity<Tracker>,
    pub(super) form: EntryForm,
    color: u32,
    error: Option<String>,
    /// The first press of Delete asks; the second deletes.
    confirm_delete: bool,
    focus: FocusHandle,
    took_focus: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<DismissEvent> for EntryCard {}

impl EntryCard {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        main: WeakEntity<MainView>,
        tracker: Entity<Tracker>,
        entry: Entry,
        color: u32,
        calendars: &[CalChoice],
        tz: Tz,
        use_24h: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let form = EntryForm::new(entry, calendars, tz, use_24h, window, cx);
        let mut inputs = vec![form.title.clone()];
        inputs.extend(form.inputs());
        let subscriptions = inputs
            .iter()
            .map(|input| {
                cx.subscribe_in(input, window, |this, _, event: &InputEvent, window, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        this.save(window, cx);
                    }
                })
            })
            .collect();
        Self {
            main,
            tracker,
            form,
            color,
            error: None,
            confirm_delete: false,
            focus: cx.focus_handle(),
            took_focus: false,
            _subscriptions: subscriptions,
        }
    }

    /// Puts the caret in the title, for an entry that has none yet.
    pub fn focus_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.took_focus = true;
        self.form.focus_title(window, cx);
    }

    fn save(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let entry = match self.form.parse(clock::now(), cx) {
            Ok(entry) => entry,
            Err(message) => {
                self.error = Some(message);
                cx.notify();
                return;
            }
        };
        let saved = self
            .tracker
            .update(cx, |tracker, cx| tracker.update(&entry, cx));
        match saved {
            Ok(_) => cx.emit(DismissEvent),
            Err(message) => {
                self.error = Some(message);
                cx.notify();
            }
        }
    }

    fn delete(&mut self, cx: &mut Context<Self>) {
        if !std::mem::replace(&mut self.confirm_delete, true) {
            cx.notify();
            return;
        }
        let id = self.form.entry.id;
        match self
            .tracker
            .update(cx, |tracker, cx| tracker.delete(id, cx))
        {
            Ok(()) => cx.emit(DismissEvent),
            Err(message) => {
                self.error = Some(message);
                cx.notify();
            }
        }
    }

    fn stop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let main = self.main.clone();
        cx.emit(DismissEvent);
        window.defer(cx, move |window, cx| {
            let _ = main.update(cx, |view, cx| view.stop_timer(window, cx));
        });
    }

    fn add_to_calendar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.form.entry.id;
        let main = self.main.clone();
        cx.emit(DismissEvent);
        window.defer(cx, move |window, cx| {
            let _ = main.update(cx, |view, cx| view.add_entry_to_calendar(id, window, cx));
        });
    }
}

impl Render for EntryCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.took_focus {
            self.took_focus = true;
            self.focus.focus(window, cx);
        }
        let t = tokens(cx);
        let entry = &self.form.entry;
        let (running, added) = (entry.is_running(), entry.added.is_some());
        let heading = if running { "Timer" } else { "Tracked time" };
        floating_card(cx)
            .id("entry-card")
            .key_context(SETTINGS_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &CloseSettings, _, cx| cx.emit(DismissEvent)))
            .on_action(cx.listener(|_, _: &Escape, _, cx| cx.emit(DismissEvent)))
            .w(px(WIDTH))
            .max_w_full()
            .p(px(12.))
            .gap(px(6.))
            .child(
                h_flex()
                    .w_full()
                    .gap(px(8.))
                    .pl(px(2.))
                    .items_center()
                    .child(
                        div()
                            .flex_none()
                            .size(px(10.))
                            .rounded_full()
                            .bg(rgb(t.event(self.color).bar)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .caption_medium()
                            .text_color(t.text_tertiary)
                            .child(heading),
                    )
                    .when(added, |row| {
                        row.child(
                            h_flex()
                                .gap(px(4.))
                                .items_center()
                                .caption()
                                .text_color(t.text_tertiary)
                                .child(icon(IconName::CalendarCheck, t.text_tertiary))
                                .child("In your calendar"),
                        )
                    })
                    .child(
                        small_icon_button("entry-card-close", IconName::X, "Close (Esc)")
                            .text_color(t.text_tertiary)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                    ),
            )
            .child(self.form.view(window, cx))
            .when_some(self.error.clone(), |card, message| {
                card.child(
                    div()
                        .id("entry-card-error")
                        .px(px(8.))
                        .caption()
                        .text_color(t.danger_text)
                        .child(message)
                        .test_support(),
                )
            })
            .child(
                h_flex()
                    .w_full()
                    .pt(px(4.))
                    .gap(px(6.))
                    .items_center()
                    .child(
                        ghost_button(
                            "entry-delete",
                            if self.confirm_delete {
                                "Delete?"
                            } else if running {
                                "Discard"
                            } else {
                                "Delete"
                            },
                        )
                        .text_color(t.danger_text)
                        .tooltip(if running {
                            "Throw the timer away"
                        } else {
                            "Delete this entry"
                        })
                        .on_click(cx.listener(|this, _, _, cx| this.delete(cx))),
                    )
                    .child(div().flex_1())
                    .when(running, |row| {
                        row.child(
                            ghost_button("entry-stop", "Stop")
                                .tooltip("Stop the timer (S)")
                                .on_click(cx.listener(|this, _, window, cx| this.stop(window, cx))),
                        )
                    })
                    .when(!running && !added, |row| {
                        let from_event = matches!(entry.from, Origin::Event { .. });
                        row.child(
                            ghost_button(
                                "entry-add",
                                if from_event {
                                    "Set event end"
                                } else {
                                    "Add to calendar"
                                },
                            )
                            .tooltip(if from_event {
                                "The event ends when you stopped"
                            } else {
                                "Add this entry to your calendar as an event"
                            })
                            .on_click(
                                cx.listener(|this, _, window, cx| this.add_to_calendar(window, cx)),
                            ),
                        )
                    })
                    .child(
                        primary_button("entry-save", "Save")
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    ),
            )
            .test_support()
    }
}
