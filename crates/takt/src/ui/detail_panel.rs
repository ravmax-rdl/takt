//! The selected event or task, in a card that floats over the calendar.

use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::calls::Call;
use crate::detail::EventDetail;
use crate::ui::controls::{
    button, floating_card, ghost_button, icon, primary_button, small_icon_button,
};
use crate::ui::detail_place::max_height;
use crate::ui::main_view::MainView;
use crate::ui::theme::{RADIUS_MD, TextStyles as _, Tokens, tokens};

pub const CARD_WIDTH: f32 = 340.;

/// How long the card takes to fade in.
const APPEAR: std::time::Duration = std::time::Duration::from_millis(120);

pub enum DetailContent {
    Event(Box<EventDetail>),
    Task {
        title: String,
        when: String,
        list: String,
        completed: bool,
    },
}

/// What can be done with the shown event.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DetailActions {
    /// Its calendar can be written to.
    pub writable: bool,
    /// The signed-in account's reply, when it is a guest.
    pub response: Option<String>,
    /// Its calendar's colour.
    pub color: Option<u32>,
    /// Where its video call is, when it has one.
    pub call: Option<Call>,
}

/// Where the item lives, then edit, delete and close.
fn head(
    place: String,
    color: Option<u32>,
    writable: bool,
    this: &WeakEntity<MainView>,
    t: &Tokens,
) -> Div {
    let (edit, delete, close) = (this.clone(), this.clone(), this.clone());
    let timer = this.clone();
    h_flex()
        .w_full()
        .gap(px(2.))
        .items_center()
        .when_some(color, |row, color| {
            row.child(
                div()
                    .flex_none()
                    .mr(px(6.))
                    .size(px(10.))
                    .rounded(px(3.))
                    .bg(rgb(t.event(color).bar)),
            )
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .caption_medium()
                .text_color(t.text_tertiary)
                .child(place),
        )
        .child(
            small_icon_button("detail-timer", IconName::Play, "Start timer (S)")
                .text_color(t.text_tertiary)
                .on_click(move |_, window, cx| {
                    let _ = timer.update(cx, |view, cx| {
                        if let Some(event) = view.shown_event(cx) {
                            view.start_timer_for_event(&event, window, cx);
                        } else {
                            view.start_timer_for_shown_task(window, cx);
                        }
                    });
                }),
        )
        .when(writable, |row| {
            row.child(
                small_icon_button("detail-edit", IconName::Pencil, "Edit (E)")
                    .text_color(t.text_tertiary)
                    .on_click(move |_, window, cx| {
                        let _ = edit.update(cx, |view, cx| {
                            if let Some(event) = view.shown_event(cx) {
                                view.edit_event(event, window, cx);
                            }
                        });
                    }),
            )
            .child(
                small_icon_button("detail-delete", IconName::Trash, "Delete (Del)")
                    .text_color(t.text_tertiary)
                    .on_click(move |_, window, cx| {
                        let _ = delete.update(cx, |view, cx| {
                            if let Some(event) = view.shown_event(cx) {
                                view.delete_event(event, window, cx);
                            }
                        });
                    }),
            )
        })
        .child(
            small_icon_button("detail-close", IconName::X, "Close (Esc)")
                .text_color(t.text_tertiary)
                .on_click(move |_, _, cx| {
                    let _ = close.update(cx, |view, cx| view.hide_detail(cx));
                }),
        )
}

/// "Join Google Meet" and "Copy link", at the top of an event with a call.
fn call_buttons(call: &Call, this: &WeakEntity<MainView>) -> Div {
    let (join, copy) = (this.clone(), this.clone());
    let (to_join, to_copy) = (call.clone(), call.clone());
    h_flex()
        .w_full()
        .gap_2()
        .child(
            primary_button("detail-join", call.join_label())
                .tooltip("Join the call (O)")
                .on_click(move |_, _, cx| {
                    let _ = join.update(cx, |view, cx| view.open_call(&to_join, cx));
                }),
        )
        .child(
            button("detail-copy-link", "Copy link")
                .tooltip("Copy the link to the call")
                .on_click(move |_, window, cx| {
                    let _ = copy.update(cx, |view, cx| view.copy_call_link(&to_copy, window, cx));
                }),
        )
}

/// Yes, Maybe and No for an invitation, the current reply filled in.
fn reply_buttons(current: String, this: &WeakEntity<MainView>) -> Div {
    h_flex().w_full().gap_2().children(
        [
            ("accepted", "detail-reply-accepted", "Yes"),
            ("tentative", "detail-reply-tentative", "Maybe"),
            ("declined", "detail-reply-declined", "No"),
        ]
        .map(|(response, id, label)| {
            let this = this.clone();
            button(id, label)
                .flex_1()
                .when(current == response, |b| b.primary())
                .on_click(move |_, window, cx| {
                    let _ = this.update(cx, |view, cx| {
                        if let Some(event) = view.shown_event(cx) {
                            view.reply(event, response, window, cx);
                        }
                    });
                })
        }),
    )
}

/// An icon with one line of text per value; nothing when there are none.
fn property(name: IconName, lines: Vec<String>, t: &Tokens) -> Option<Div> {
    if lines.is_empty() {
        return None;
    }
    let id = name.path();
    let accent = t.accent_text;
    Some(
        h_flex()
            .w_full()
            .items_start()
            .gap_3()
            .child(
                div()
                    .flex_none()
                    .py(px(2.))
                    .child(icon(name, t.text_tertiary)),
            )
            .child(v_flex().id(id).flex_1().min_w_0().body().children(
                lines.into_iter().enumerate().map(|(ix, line)| {
                    let link = line.starts_with("https://").then(|| line.clone());
                    div()
                        .id(ix)
                        .w_full()
                        .child(line)
                        .when_some(link, |d, link| {
                            d.truncate()
                                .cursor_pointer()
                                .text_color(accent)
                                .hover(|s| s.underline())
                                .on_click(move |_, _, cx| cx.open_url(&link))
                        })
                }),
            )),
    )
}

pub fn render(
    main: &MainView,
    this: &WeakEntity<MainView>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let Some(content) = &main.detail else {
        return Empty.into_any_element();
    };
    let (show_raw, event_actions) = (main.show_raw, &main.detail_actions);
    let t = tokens(cx);
    let title = |title: &str, when: &str| {
        v_flex()
            .gap_1()
            .child(div().title_card().child(title.to_owned()))
            .child(
                div()
                    .body()
                    .text_color(t.text_secondary)
                    .child(when.to_owned()),
            )
    };
    let line = || div().w_full().h(px(1.)).bg(t.border_subtle);
    let body = match content {
        DetailContent::Task {
            title: name,
            when,
            list,
            completed,
        } => v_flex()
            .gap_3()
            .child(head(list.clone(), None, false, this, &t))
            .child(title(name, when))
            .child(line())
            .children(property(
                IconName::ListTodo,
                vec![if *completed {
                    "Completed".into()
                } else {
                    "Not completed".into()
                }],
                &t,
            )),
        DetailContent::Event(d) => {
            let lines = |value: &Option<String>| value.clone().into_iter().collect::<Vec<_>>();
            v_flex()
                .gap_3()
                .child(head(
                    d.calendar.clone(),
                    event_actions.color,
                    event_actions.writable,
                    this,
                    &t,
                ))
                .child(title(&d.title, &d.when))
                .children(
                    event_actions
                        .call
                        .as_ref()
                        .map(|call| call_buttons(call, this)),
                )
                .children(
                    event_actions
                        .response
                        .clone()
                        .map(|current| reply_buttons(current, this)),
                )
                .child(line())
                .children(
                    [
                        property(IconName::Globe, lines(&d.zone_note), &t),
                        property(IconName::Repeat, d.recurrence.clone(), &t),
                        property(IconName::MapPin, lines(&d.location), &t),
                        property(IconName::Video, d.conference.clone(), &t),
                        property(
                            IconName::Users,
                            d.attendees
                                .iter()
                                .map(|(who, reply)| format!("{who} · {reply}"))
                                .collect(),
                            &t,
                        ),
                        property(
                            IconName::User,
                            d.organizer
                                .iter()
                                .map(|who| format!("Organized by {who}"))
                                .collect(),
                            &t,
                        ),
                        property(IconName::Bell, d.reminders.clone(), &t),
                        property(IconName::TextAlignStart, lines(&d.description), &t),
                        property(IconName::Calendar, vec![d.account.clone()], &t),
                    ]
                    .into_iter()
                    .flatten(),
                )
                .child(raw_json(d, show_raw, this, cx))
        }
    };
    // The card is as tall as its content, up to the room it is given.
    let card = floating_card(cx)
        .id("detail-panel")
        .w_full()
        .max_h(max_height(window.viewport_size().height))
        .child(
            div()
                .id("detail-body")
                .w_full()
                .min_h_0()
                .overflow_y_scroll()
                .child(div().w_full().px_4().pt_3().pb_4().child(body)),
        )
        .test_support();
    let opened = match &main.detail_key {
        Some(key) => SharedString::from(format!("detail-{key:?}")),
        None => "detail".into(),
    };
    v_flex()
        .size_full()
        .child(card)
        .with_animation(
            ElementId::from(opened),
            Animation::new(APPEAR).with_easing(ease_out_quint()),
            |card, progress| card.opacity(progress),
        )
        .into_any_element()
}

fn raw_json(d: &EventDetail, shown: bool, this: &WeakEntity<MainView>, cx: &App) -> Div {
    let t = tokens(cx);
    let toggle = this.clone();
    v_flex()
        .gap_2()
        .child(
            h_flex().child(
                ghost_button(
                    "toggle-raw",
                    if shown {
                        "Hide raw JSON"
                    } else {
                        "Show raw JSON"
                    },
                )
                // Lines its text up with the rows above.
                .ml(px(18.))
                .text_color(t.text_tertiary)
                .on_click(move |_, _, cx| {
                    let _ = toggle.update(cx, |view, cx| view.toggle_raw(cx));
                }),
            ),
        )
        .when(shown, |this| {
            this.child(
                div()
                    .p_3()
                    .rounded(px(RADIUS_MD))
                    .border_1()
                    .border_color(t.border)
                    .bg(t.bg_app)
                    .mono(cx)
                    .child(d.raw_json.clone()),
            )
        })
}
