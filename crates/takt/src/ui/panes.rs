//! The main view's parts as views of their own, so each redraws alone.
//!
//! GPUI redraws whole views, and scrolling redraws the view it happens in.
//! With one view for the window, every wheel step rebuilt the sidebar, the bar
//! and the grid. The bar, sidebar and calendar are cached: GPUI replays their
//! last frame until they are notified.
//!
//! All state stays in [`MainView`]; a pane only draws it. A cached view is not
//! told when something it read changes, so a pane watches the main view and
//! the model itself.

use gpui_kit::*;

use crate::model::CalendarModel;
use crate::ui::main_view::MainView;
use crate::ui::{detail_panel, glass, sidebar, toolbar};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PaneKind {
    /// What the title bar holds.
    Bar,
    Sidebar,
    Calendar,
    /// What stays in place above the hours of the day and week views, so
    /// scrolling them does not build it again.
    DayHeads,
    /// The floating details. Not cached: its height comes from its content.
    Detail,
}

pub(super) struct Pane {
    kind: PaneKind,
    main: WeakEntity<MainView>,
    _watches: [Subscription; 2],
}

impl Pane {
    pub fn new(
        kind: PaneKind,
        main: &Entity<MainView>,
        model: &Entity<CalendarModel>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            kind,
            main: main.downgrade(),
            _watches: [
                cx.observe(main, |pane, main, cx| {
                    // A drag moves on every pointer event and shows only in
                    // the calendar. Its end notifies again.
                    let drag = main.read(cx).drag.as_ref();
                    let dragging = drag.is_some_and(|drag| drag.moved && !drag.settling)
                        || main.read(cx).dragging_entry()
                        || main.read(cx).pointer_is_dragging();
                    let follows = matches!(pane.kind, PaneKind::Calendar | PaneKind::DayHeads);
                    if follows || !dragging {
                        cx.notify();
                    }
                }),
                cx.observe(model, |_, _, cx| cx.notify()),
            ],
        }
    }

    /// The pane drawn from its last frame while nothing it shows has changed.
    /// It fills its parent: a cached view cannot be measured.
    pub fn cached(pane: &Entity<Self>) -> impl IntoElement {
        pane.clone().cached(StyleRefinement::default().size_full())
    }
}

impl Render for Pane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(main) = self.main.upgrade() else {
            return Empty.into_any_element();
        };
        // Drawing them notes their events again.
        match self.kind {
            PaneKind::Calendar => glass::forget(glass::Part::Grid),
            PaneKind::DayHeads => glass::forget(glass::Part::DayHeads),
            _ => {}
        }
        match self.kind {
            PaneKind::Bar => toolbar::render(main.read(cx), &self.main, window, cx),
            PaneKind::Sidebar => sidebar::render(main.read(cx), &self.main, cx),
            PaneKind::Calendar => main.update(cx, |main, cx| main.render_calendar(window, cx)),
            PaneKind::DayHeads => main.read(cx).render_day_heads(&self.main, window, cx),
            PaneKind::Detail => detail_panel::render(main.read(cx), &self.main, window, cx),
        }
    }
}
