use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::config::EXAMPLE;
use crate::ui::controls::{SURFACE_MARGIN, button, primary_button};
use crate::ui::theme::{RADIUS_LG, RADIUS_MD, TextStyles as _, tokens};

pub type RetryHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// A single message in the middle of the calendar surface.
pub fn centered(content: impl IntoElement, cx: &App) -> Div {
    let t = tokens(cx);
    div().size_full().p(px(SURFACE_MARGIN)).pt_0().child(
        v_flex()
            .id("message")
            .size_full()
            .items_center()
            .justify_center()
            .rounded(px(RADIUS_LG))
            .border_1()
            .border_color(t.border)
            .bg(t.bg_surface)
            .overflow_y_scroll()
            .child(content),
    )
}

/// Shown until config.toml holds a usable OAuth client.
#[derive(IntoElement)]
pub struct FirstRun {
    pub path: PathBuf,
    pub problem: Option<String>,
    pub on_retry: RetryHandler,
}

impl RenderOnce for FirstRun {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx);
        let folder = self.path.parent().map(PathBuf::from).unwrap_or_default();
        let on_retry = self.on_retry.clone();
        let steps = [
            "Create a Google Cloud project and enable the Google Calendar API and Google Tasks API."
                .to_owned(),
            "Create an OAuth client of type Desktop app.".to_owned(),
            "On the consent screen, set the publishing status to In production. In Testing, \
             Google expires sign-ins after 7 days."
                .to_owned(),
            format!(
                "Save the client ID and secret to {}:",
                self.path.display()
            ),
        ];
        let content =
            v_flex()
                .w(px(520.))
                .max_w_full()
                .p_6()
                .gap_4()
                .child(
                    v_flex()
                        .gap_1()
                        .child(div().title_large().child("Connect takt to Google"))
                        .child(div().body().text_color(t.text_secondary).child(
                            "takt uses your own Google Cloud OAuth client. Set it up once:",
                        )),
                )
                .child(v_flex().gap_3().children(steps.into_iter().enumerate().map(
                    |(ix, step)| {
                        h_flex()
                            .items_start()
                            .gap_3()
                            .child(
                                div()
                                    .flex_none()
                                    .size(px(20.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_full()
                                    .bg(t.bg_selected)
                                    .micro()
                                    .text_color(t.text_secondary)
                                    .child((ix + 1).to_string()),
                            )
                            .child(div().flex_1().min_w_0().body().child(step))
                    },
                )))
                .child(
                    div()
                        .ml_8()
                        .p_3()
                        .rounded(px(RADIUS_MD))
                        .border_1()
                        .border_color(t.border)
                        .bg(t.bg_app)
                        .mono(cx)
                        .child(EXAMPLE),
                )
                .when_some(self.problem, |this, problem| {
                    this.child(
                        div()
                            .ml_8()
                            .px_3()
                            .py_2()
                            .rounded(px(RADIUS_MD))
                            .bg(t.danger_subtle)
                            .body()
                            .text_color(t.danger_text)
                            .child(format!("config.toml is not usable yet: {problem}")),
                    )
                })
                .child(
                    h_flex()
                        .ml_8()
                        .gap_2()
                        .child(
                            primary_button("retry", "Check again")
                                .on_click(move |_, window, cx| on_retry(window, cx)),
                        )
                        .child(button("open-folder", "Open config folder").on_click(
                            move |_, _, _| {
                                let _ = std::fs::create_dir_all(&folder);
                                let _ = open::that(&folder);
                            },
                        )),
                );
        centered(content, cx)
    }
}
