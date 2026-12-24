//! The insights panel as part of the main view: showing and hiding it. One
//! side panel is shown at a time, so opening it closes the tasks.

use gpui_kit::*;

use crate::ui::insights_panel::PANEL_WIDTH;
use crate::ui::main_view::MainView;

impl MainView {
    /// Shows or hides the insights panel. A toolbar button and `Shift+I` call this.
    pub fn toggle_insights(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_insights_open(!self.insights_visible(), window, cx);
    }

    /// Whether the panel is on screen: the editor takes its place while it is
    /// open.
    pub fn insights_visible(&self) -> bool {
        self.insights_open && self.editor.is_none()
    }

    pub(super) fn set_insights_open(
        &mut self,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.insights_visible() == open {
            return;
        }
        self.insights_open = open;
        if open {
            // One panel at a time on this side.
            self.tasks_open = false;
            self.time.sheet_open = false;
        }
        self.insights
            .update(cx, |panel, cx| panel.set_open(open, cx));
        // The panel has nothing to type in: the calendar keeps the keys, so
        // `j` and `k` move the period the panel follows.
        self.focus_view(window, cx);
        cx.notify();
    }

    /// Hides the panel for another one that takes its place.
    pub(super) fn close_insights(&mut self, cx: &mut Context<Self>) {
        if self.insights_open {
            self.insights_open = false;
            self.insights
                .update(cx, |panel, cx| panel.set_open(false, cx));
        }
    }

    /// The panel, drawn from its last frame until something it shows changes.
    pub(super) fn insights_pane(&self) -> AnyElement {
        self.insights
            .clone()
            .cached(
                StyleRefinement::default()
                    .w(px(PANEL_WIDTH))
                    .h_full()
                    .flex_none(),
            )
            .into_any_element()
    }

    pub(super) fn step_insights_year(&mut self, count: i32, cx: &mut Context<Self>) {
        if self.insights_visible() {
            self.insights
                .update(cx, |panel, cx| panel.step_year(count, cx));
        }
    }
}
