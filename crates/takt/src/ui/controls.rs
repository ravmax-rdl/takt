//! The design system's small controls, and the frame every window shares.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::{Icon, Selectable as _, Sizable as _, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::ui::glass;
use crate::ui::theme::{
    CONTROL_HEIGHT, RADIUS_LG, RADIUS_MD, RADIUS_PILL, RADIUS_SM, TextStyles as _, tokens,
};

/// Room between the calendar surface and the window's edges.
pub const SURFACE_MARGIN: f32 = 8.;

/// Height of the title bar, which also holds the toolbar.
pub const BAR_HEIGHT: f32 = 40.;
/// Height of a side panel's header.
pub const PANEL_HEADER_HEIGHT: f32 = 44.;

/// The window's background, which every screen is drawn on. It is the only
/// thing painted in the chrome colour: that may be see-through, and two layers
/// of it would be denser than one.
pub fn window_frame(cx: &App) -> Div {
    let t = tokens(cx);
    v_flex().size_full().bg(t.chrome).text_color(t.text).body()
}

/// The title bar. It must not be part of a cached view: GPUI forgets the
/// window buttons and the drag area of a view it replays.
pub fn title_bar() -> TitleBar {
    TitleBar::new()
        .h(px(BAR_HEIGHT))
        .bg(transparent_black())
        .border_color(transparent_black())
}

/// A screen that is only a message: the app's name over `body`.
pub fn message_frame(body: impl IntoElement, cx: &App) -> Div {
    window_frame(cx)
        .child(title_bar().child(div().body_medium().child("takt")))
        .child(div().flex_1().min_h_0().child(body))
}

/// A card that floats over the window: details, the palette, settings. What
/// is under it gets no clicks, and shows through as frosted glass unless the
/// window is opaque. It must not scroll itself, or the glass scrolls with it.
pub fn floating_card(cx: &App) -> Div {
    let t = tokens(cx);
    let shade = |y: f32, blur: f32, alpha: f32| BoxShadow {
        color: black().opacity(if t.dark { alpha * 2.2 } else { alpha }),
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(0.),
        inset: false,
    };
    v_flex()
        .occlude()
        .rounded(px(RADIUS_LG))
        .border_1()
        .border_color(t.border)
        .map(|card| {
            if t.glass.a < 1. {
                card.child(glass::pane(RADIUS_LG - 1., &t))
            } else {
                card.bg(t.bg_raised)
            }
        })
        .shadow(vec![shade(1., 3., 0.08), shade(12., 32., 0.16)])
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
        .rounded(px(RADIUS_PILL))
}

/// A bordered button, round at both ends.
pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    Button::new(id)
        .small()
        .label(label)
        .h(px(CONTROL_HEIGHT))
        .px(px(12.))
        .rounded(px(RADIUS_PILL))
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
        .bg(t.bg_hover)
        .micro()
        .text_color(t.text_tertiary)
        .child(key)
}

/// A row of a menu: icon, name and key, spaced as in the palette.
pub fn menu_item(
    name: IconName,
    label: impl Into<SharedString>,
    key: Option<&'static str>,
) -> PopupMenuItem {
    let label = label.into();
    PopupMenuItem::element(move |_, cx| {
        let t = tokens(cx);
        h_flex()
            .flex_1()
            .h(px(20.))
            .gap(px(10.))
            .items_center()
            .body()
            .text_color(t.text)
            .child(icon(name, t.text_tertiary))
            .child(div().flex_1().min_w_0().truncate().child(label.clone()))
            .children(key.map(|key| key_hint(key, cx)))
    })
}

/// A row of [`segment`]s.
pub fn segmented() -> Div {
    h_flex().flex_none().gap(px(2.))
}

/// One of a few choices: a small rounded tab, filled when it is the chosen one.
pub fn segment(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    chosen: bool,
    cx: &App,
) -> Button {
    let t = tokens(cx);
    Button::new(id)
        .ghost()
        .xsmall()
        .label(label)
        .h(px(24.))
        .px(px(10.))
        .rounded(px(RADIUS_PILL))
        .text_size(rems(0.8))
        .font_weight(FontWeight::MEDIUM)
        .selected(chosen)
        .map(|button| {
            if chosen {
                button.bg(t.bg_selected).text_color(t.text)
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

/// A text input that looks like plain text until it is pointed at or typed in,
/// the way Linear shows a property.
pub fn quiet_field(state: &Entity<InputState>, window: &Window, cx: &App) -> Div {
    let t = tokens(cx);
    let focused = state.read(cx).focus_handle(cx).is_focused(window);
    h_flex()
        .w_full()
        .h(px(CONTROL_HEIGHT))
        .rounded(px(RADIUS_MD))
        .map(|d| {
            if focused {
                d.bg(t.bg_selected)
            } else {
                d.hover(|s| s.bg(t.bg_hover))
            }
        })
        .child(field(state).appearance(false))
}

/// A property as a pill: filled once it is set, an outline before.
pub fn pill(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    set: bool,
    cx: &App,
) -> Button {
    let t = tokens(cx);
    Button::new(id)
        .ghost()
        .xsmall()
        .label(label)
        .h(px(24.))
        .px(px(9.))
        .rounded(px(RADIUS_PILL))
        .border_1()
        .font_weight(FontWeight::MEDIUM)
        .map(|pill| {
            if set {
                pill.bg(t.bg_selected)
                    .border_color(transparent_black())
                    .text_color(t.text)
            } else {
                pill.border_color(t.border).text_color(t.text_tertiary)
            }
        })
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
