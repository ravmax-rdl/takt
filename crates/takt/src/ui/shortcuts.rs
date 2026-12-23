//! The shortcuts sheet (`?`): every key, in groups, from [`keys::SHEET`].

use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

use crate::keys::{self, CloseSettings, OpenShortcuts, SETTINGS_CONTEXT};
use crate::ui::controls::{floating_card, key_hint, small_icon_button};
use crate::ui::theme::{TextStyles as _, tokens};

const WIDTH: f32 = 760.;

pub(super) struct Shortcuts {
    focus: FocusHandle,
    took_focus: bool,
}

impl EventEmitter<DismissEvent> for Shortcuts {}

impl Shortcuts {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            took_focus: false,
        }
    }
}

fn group(title: &'static str, rows: &[(&'static str, &'static str)], cx: &App) -> Div {
    let t = tokens(cx);
    v_flex()
        .w_full()
        .pb(px(18.))
        .child(
            div()
                .pb(px(4.))
                .caption_medium()
                .text_color(t.text_tertiary)
                .child(title),
        )
        .children(rows.iter().map(|(chords, what)| {
            h_flex()
                .w_full()
                .min_h(px(28.))
                .gap_3()
                .items_center()
                .child(div().flex_1().min_w_0().body().child(*what))
                .child(
                    h_flex().flex_none().gap(px(4.)).children(
                        chords
                            .split(' ')
                            .map(|chord| key_hint(chord, cx).into_any_element()),
                    ),
                )
        }))
}

impl Render for Shortcuts {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.took_focus {
            self.took_focus = true;
            self.focus.focus(window, cx);
        }
        let t = tokens(cx);
        // Two columns of about the same height, in reading order.
        let total: usize = keys::SHEET.iter().map(|(_, rows)| rows.len() + 1).sum();
        let mut columns = [Vec::new(), Vec::new()];
        let mut filled = 0;
        for (title, rows) in keys::SHEET {
            // Into the column that has the middle of the group.
            columns[usize::from(filled * 2 + rows.len() > total)].push(group(title, rows, cx));
            filled += rows.len() + 1;
        }
        floating_card(cx)
            .id("shortcuts")
            .key_context(SETTINGS_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &CloseSettings, _, cx| cx.emit(DismissEvent)))
            .on_action(cx.listener(|_, _: &OpenShortcuts, _, cx| cx.emit(DismissEvent)))
            .w(px(WIDTH))
            .max_w_full()
            .max_h_full()
            .child(
                h_flex()
                    .flex_none()
                    .w_full()
                    .h(px(48.))
                    .pl_5()
                    .pr_3()
                    .items_center()
                    .border_b_1()
                    .border_color(t.border_subtle)
                    .child(div().flex_1().heading().child("Keyboard shortcuts"))
                    .child(
                        small_icon_button("close-shortcuts", IconName::X, "Close (Esc)")
                            .text_color(t.text_tertiary)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                    ),
            )
            .child(
                div()
                    .id("shortcuts-body")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .child(
                        h_flex()
                            .w_full()
                            .items_start()
                            .gap(px(40.))
                            .px_5()
                            .pt_4()
                            .children(
                                columns.map(|groups| v_flex().flex_1().min_w_0().children(groups)),
                            ),
                    ),
            )
            .test_support()
    }
}
