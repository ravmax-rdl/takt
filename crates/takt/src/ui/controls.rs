//! The design system's small controls, and the frame every window shares.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Icon, Selectable as _, Sizable as _, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::ui::theme::{CONTROL_HEIGHT, RADIUS_MD, RADIUS_SM, TextStyles as _, tokens};

/// Room between the calendar surface and the window's edges.
pub const SURFACE_MARGIN: f32 = 8.;

/// The window: a title bar in the chrome colour with `body` under it.
pub fn window_frame(title: impl IntoElement, body: impl IntoElement, cx: &App) -> Div {
    let t = tokens(cx);
    v_flex()
        .size_full()
        .bg(t.bg_app)
        .text_color(t.text)
        .body()
        .child(
            TitleBar::new()
                .bg(t.bg_app)
                .border_color(t.bg_app)
                .child(div().body_strong().child(title)),
        )
        .child(div().flex_1().min_h_0().child(body))
}

pub fn icon(name: IconName, color: Hsla) -> Icon {
    Icon::new(name).with_size(px(16.)).text_color(color)
}

/// A square button that is only an icon, so it needs a tooltip.
pub fn icon_button(
    id: impl Into<ElementId>,
    name: IconName,
    tooltip: impl Into<SharedString>,
) -> Button {
    square_button(id, name, CONTROL_HEIGHT).tooltip(tooltip)
}

/// [`icon_button`] for tight rows.
pub fn small_icon_button(
    id: impl Into<ElementId>,
    name: IconName,
    tooltip: impl Into<SharedString>,
) -> Button {
    square_button(id, name, 24.).tooltip(tooltip)
}

fn square_button(id: impl Into<ElementId>, name: IconName, side: f32) -> Button {
    Button::new(id)
        .ghost()
        .icon(name)
        // gpui-kit draws the icon at three quarters of the button's size.
        .with_size(px(16. / 0.75))
        .size(px(side))
}

/// A bordered button.
pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    Button::new(id)
        .small()
        .label(label)
        .h(px(CONTROL_HEIGHT))
        .px(px(10.))
        .font_weight(FontWeight::MEDIUM)
}

/// The one accented button of a view.
pub fn primary_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    button(id, label).primary()
}

pub fn ghost_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    button(id, label).ghost()
}

/// The key that does the same as the row or button it is on.
pub fn key_hint(key: &'static str, cx: &App) -> Div {
    let t = tokens(cx);
    div()
        .flex_none()
        .min_w(px(20.))
        .h(px(20.))
        .px(px(5.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(RADIUS_SM))
        .border_1()
        .border_color(t.border)
        .micro()
        .text_color(t.text_tertiary)
        .child(key)
}

/// The track a row of [`segment`]s sits in.
pub fn segmented(cx: &App) -> Div {
    h_flex()
        .flex_none()
        .h(px(CONTROL_HEIGHT))
        .p(px(2.))
        .gap(px(2.))
        .rounded(px(RADIUS_MD))
        .bg(tokens(cx).bg_hover)
}

pub fn segment(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    chosen: bool,
    cx: &App,
) -> Button {
    let t = tokens(cx);
    Button::new(id)
        .ghost()
        .small()
        .label(label)
        .h(px(24.))
        .px(px(9.))
        .rounded(px(5.))
        .border_1()
        .font_weight(FontWeight::MEDIUM)
        .selected(chosen)
        .map(|button| {
            if chosen {
                button
                    .bg(t.bg_control)
                    .border_color(t.border)
                    .text_color(t.text)
            } else {
                button.text_color(t.text_tertiary)
            }
        })
}

/// A one-line text input as tall as a [`button`].
pub fn field(state: &Entity<InputState>) -> Input {
    // `Input::h` is only for text areas; the style's height is what counts here.
    Styled::h(Input::new(state).small(), px(CONTROL_HEIGHT))
}

/// The round checkbox of a task.
pub fn task_check(id: impl Into<ElementId>, done: bool, overdue: bool, cx: &App) -> Stateful<Div> {
    let t = tokens(cx);
    div()
        .id(id)
        .flex_none()
        .size(px(16.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_1()
        .cursor_pointer()
        .occlude()
        .map(|d| {
            if done {
                d.bg(t.accent).border_color(t.accent).child(
                    Icon::new(IconName::Check)
                        .with_size(px(10.))
                        .text_color(t.on_accent),
                )
            } else {
                let color = if overdue { t.danger } else { t.text_tertiary };
                d.border_color(color).hover(|s| s.bg(t.accent_subtle))
            }
        })
}
