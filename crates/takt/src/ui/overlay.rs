//! What covers the window for a moment: the palette (Ctrl+K), the settings
//! (Ctrl+,) and the shortcuts (?). One at a time, over everything but the window's own buttons.

use gpui_kit::component::h_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::clock;
use crate::keys::{OpenPalette, OpenSettings, OpenShortcuts, ToggleSidebar};
use crate::quick::Mode;
use crate::ui::composer::Composer;
use crate::ui::controls::BAR_HEIGHT;
use crate::ui::entry_card::EntryCard;
use crate::ui::look;
use crate::ui::main_view::MainView;
use crate::ui::palette::Palette;
use crate::ui::settings_panel::SettingsPanel;
use crate::ui::shortcuts::Shortcuts;
use crate::ui::start_box::{MAX_RECENT, NowEvent, StartBox};
use crate::ui::theme::tokens;

/// Room left for the window's buttons, which must work with an overlay open:
/// three as wide as gpui-kit's title bar is high, or macOS' traffic lights.
const WINDOW_BUTTONS: f32 = if cfg!(target_os = "macos") { 80. } else { 104. };

pub(super) struct Overlay {
    shown: Shown,
    /// What had the keyboard before.
    return_to: Option<FocusHandle>,
    _closed: Subscription,
}

enum Shown {
    Composer(Entity<Composer>),
    Palette(Entity<Palette>),
    Settings(Entity<SettingsPanel>),
    Shortcuts(Entity<Shortcuts>),
    /// What are you working on?
    Start(Entity<StartBox>),
    /// One tracked entry, to change.
    Entry(Entity<EntryCard>),
}

impl MainView {
    pub(crate) fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let return_to = self.focus_to_restore(window, cx);
        let main = cx.entity().downgrade();
        let model = self.model.clone();
        let palette = cx.new(|cx| Palette::new(main, &model, window, cx));
        let _closed = cx.subscribe_in(&palette, window, |this, _, _: &DismissEvent, window, cx| {
            this.close_overlay(window, cx)
        });
        self.overlay = Some(Overlay {
            shown: Shown::Palette(palette),
            return_to,
            _closed,
        });
        cx.notify();
    }

    /// The palette with `query` already typed, searching for it.
    pub(crate) fn open_palette_with(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_palette(window, cx);
        if let Some(Shown::Palette(palette)) = self.overlay.as_ref().map(|o| &o.shown) {
            let palette = palette.clone();
            palette.update(cx, |palette, cx| palette.start_with(query, window, cx));
        }
    }

    /// Opens the quick-add card, on an event or on a task.
    pub(crate) fn open_composer(
        &mut self,
        mode: Mode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // One at a time; the card is for what is typed in it.
        if let Some(Shown::Composer(card)) = self.overlay.as_ref().map(|o| &o.shown) {
            let card = card.clone();
            card.update(cx, |card, cx| card.switch_to(mode, window, cx));
            return;
        }
        // Like the editor: a plan or free time being picked has its own Enter.
        self.leave_mode(window, cx);
        let setup = self.composer_setup(cx);
        let return_to = self.focus_to_restore(window, cx);
        let card = cx.new(|cx| Composer::new(setup, mode, window, cx));
        let _closed = cx.subscribe_in(&card, window, |this, _, _: &DismissEvent, window, cx| {
            this.close_overlay(window, cx)
        });
        let _events = cx.subscribe_in(
            &card,
            window,
            |this, _, event: &crate::ui::composer::ComposerEvent, window, cx| {
                this.on_composer_event(event, window, cx)
            },
        );
        self.composer_events = Some(_events);
        self.overlay = Some(Overlay {
            shown: Shown::Composer(card.clone()),
            return_to,
            _closed,
        });
        // The event it would make is drawn from the start.
        card.update(cx, |card, cx| card.announce(cx));
        cx.notify();
    }

    /// The quick-add card, while it is open.
    pub(super) fn composer(&self) -> Option<Entity<Composer>> {
        match self.overlay.as_ref().map(|overlay| &overlay.shown) {
            Some(Shown::Composer(card)) => Some(card.clone()),
            _ => None,
        }
    }

    pub(crate) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let return_to = self.focus_to_restore(window, cx);
        let panel = cx.new(|cx| SettingsPanel::new(window, cx));
        let _closed = cx.subscribe_in(&panel, window, |this, _, _: &DismissEvent, window, cx| {
            this.close_overlay(window, cx)
        });
        self.overlay = Some(Overlay {
            shown: Shown::Settings(panel),
            return_to,
            _closed,
        });
        cx.notify();
    }

    pub(crate) fn open_shortcuts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let return_to = self.focus_to_restore(window, cx);
        let sheet = cx.new(Shortcuts::new);
        let _closed = cx.subscribe_in(&sheet, window, |this, _, _: &DismissEvent, window, cx| {
            this.close_overlay(window, cx)
        });
        self.overlay = Some(Overlay {
            shown: Shown::Shortcuts(sheet),
            return_to,
            _closed,
        });
        cx.notify();
    }

    /// Asks what to track.
    pub(crate) fn open_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let return_to = self.focus_to_restore(window, cx);
        let main = cx.entity().downgrade();
        let model = self.model.read(cx);
        let (tz, use_24h) = (model.tz, model.snapshot.use_24h);
        let db = model.db().to_path_buf();
        let now = clock::now();
        let today = now.with_timezone(&tz).date_naive();
        // The event on now: a small read of today's events.
        let current = takt_store::Store::open_read_only(&db)
            .and_then(|store| {
                store.occurrences(
                    &takt_store::local_days(today, today + chrono::TimeDelta::days(1), tz),
                    tz,
                )
            })
            .map_err(|error| tracing::error!(%error, "cannot read today's events"))
            .unwrap_or_default();
        let calendars = self.time_calendars(cx);
        let now_event = crate::tracked::happening_now(&current, now).map(|o| {
            let color = calendars
                .iter()
                .find(|c| c.account_id == o.account_id && c.calendar_id == o.calendar_id)
                .map(|c| c.color);
            let clock = |when: takt_store::When| match when {
                takt_store::When::At(at) => {
                    crate::entry::format_time(at.with_timezone(&tz).time(), use_24h)
                }
                takt_store::When::Date(_) => String::new(),
            };
            NowEvent {
                new: crate::tracked::entry_for_event(o, color),
                color: color.unwrap_or(crate::agenda::DEFAULT_COLOR),
                when: format!("{}–{}", clock(o.start), clock(o.end)),
            }
        });
        let recent = self.time.tracker.read(cx).recent(MAX_RECENT);
        let names = calendars
            .iter()
            .map(|c| {
                (
                    c.account_id.clone(),
                    c.calendar_id.clone(),
                    c.name.clone(),
                    c.color,
                )
            })
            .collect();
        let start = cx.new(|cx| StartBox::new(main, now_event, recent, names, window, cx));
        let _closed = cx.subscribe_in(&start, window, |this, _, _: &DismissEvent, window, cx| {
            this.close_overlay(window, cx)
        });
        self.overlay = Some(Overlay {
            shown: Shown::Start(start),
            return_to,
            _closed,
        });
        cx.notify();
    }

    /// The card of one tracked entry.
    pub(crate) fn open_entry_card(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.time.tracker.read(cx).get(id) else {
            return;
        };
        let return_to = self.focus_to_restore(window, cx);
        let main = cx.entity().downgrade();
        let tracker = self.time.tracker.clone();
        let model = self.model.read(cx);
        let (tz, use_24h) = (model.tz, model.snapshot.use_24h);
        let calendars = self.time_calendars(cx);
        let color = self.entry_color(&entry, cx);
        let card = cx.new(|cx| {
            EntryCard::new(
                main, tracker, entry, color, &calendars, tz, use_24h, window, cx,
            )
        });
        let _closed = cx.subscribe_in(&card, window, |this, _, _: &DismissEvent, window, cx| {
            this.close_overlay(window, cx)
        });
        self.overlay = Some(Overlay {
            shown: Shown::Entry(card),
            return_to,
            _closed,
        });
        cx.notify();
    }

    /// The card of a tracked entry, while it is open.
    #[cfg(test)]
    pub(super) fn entry_card(&self) -> Option<Entity<EntryCard>> {
        match &self.overlay.as_ref()?.shown {
            Shown::Entry(card) => Some(card.clone()),
            _ => None,
        }
    }

    /// Puts the caret in the title of the card that is open.
    pub(crate) fn focus_card_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Overlay {
            shown: Shown::Entry(card),
            ..
        }) = &self.overlay
        {
            card.update(cx, |card, cx| card.focus_title(window, cx));
        }
    }

    pub(super) fn toggle_shortcuts(
        &mut self,
        _: &OpenShortcuts,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match &self.overlay {
            Some(overlay) if matches!(overlay.shown, Shown::Shortcuts(_)) => {
                self.close_overlay(window, cx)
            }
            _ => self.open_shortcuts(window, cx),
        }
    }

    /// One overlay opened from the other returns to what was before both.
    fn focus_to_restore(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<FocusHandle> {
        match self.overlay.take() {
            Some(overlay) => {
                if matches!(overlay.shown, Shown::Composer(_)) {
                    self.leave_composer(cx);
                }
                overlay.return_to
            }
            None => window.focused(cx),
        }
    }

    /// Closes the palette or the settings and gives the keyboard back.
    pub(crate) fn close_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(overlay) = self.overlay.take() else {
            return;
        };
        if matches!(overlay.shown, Shown::Composer(_)) {
            self.leave_composer(cx);
        }
        match overlay.return_to {
            Some(focus) => focus.focus(window, cx),
            None => self.focus_view(window, cx),
        }
        cx.notify();
    }

    /// The palette's search text, when the palette is open.
    #[cfg(test)]
    pub(super) fn palette_query(&self, cx: &App) -> Option<String> {
        match &self.overlay.as_ref()?.shown {
            Shown::Palette(palette) => Some(palette.read(cx).query().to_owned()),
            _ => None,
        }
    }

    pub(super) fn toggle_palette(
        &mut self,
        _: &OpenPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match &self.overlay {
            Some(overlay) if matches!(overlay.shown, Shown::Palette(_)) => {
                self.close_overlay(window, cx)
            }
            _ => self.open_palette(window, cx),
        }
    }

    pub(super) fn toggle_settings(
        &mut self,
        _: &OpenSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match &self.overlay {
            Some(overlay) if matches!(overlay.shown, Shown::Settings(_)) => {
                self.close_overlay(window, cx)
            }
            _ => self.open_settings(window, cx),
        }
    }

    pub(super) fn toggle_sidebar(
        &mut self,
        _: &ToggleSidebar,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        look::update(cx, |look| look.sidebar = !look.sidebar);
    }

    pub(super) fn render_overlay(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let overlay = self.overlay.as_ref()?;
        let height = f32::from(window.viewport_size().height);
        let (card, top): (AnyView, f32) = match &overlay.shown {
            Shown::Composer(card) => {
                // Under the days' names; for a whole-day event, which is
                // drawn up there, lower down.
                let low = card.read(cx).is_all_day();
                // A short window has no room to spare above the hours.
                let top = if low {
                    height * 0.4
                } else if height < 640. {
                    BAR_HEIGHT + 8.
                } else {
                    BAR_HEIGHT + 36.
                };
                (card.clone().into(), top.max(BAR_HEIGHT + 8.))
            }
            Shown::Palette(palette) => (palette.clone().into(), (height * 0.14).max(BAR_HEIGHT)),
            Shown::Settings(panel) => (panel.clone().into(), BAR_HEIGHT + 8.),
            Shown::Shortcuts(sheet) => (sheet.clone().into(), BAR_HEIGHT + 8.),
            Shown::Start(start) => (start.clone().into(), (height * 0.14).max(BAR_HEIGHT)),
            Shown::Entry(card) => (card.clone().into(), BAR_HEIGHT + 8.),
        };
        // The card for a new event is over the calendar it draws on, so what
        // is behind it is only dimmed a little.
        let dim = matches!(overlay.shown, Shown::Composer(_));
        let scrim = if tokens(cx).dark { 0.28 } else { 0.12 };
        // The card of an entry hangs under the pill, at the right.
        let at_right = matches!(overlay.shown, Shown::Entry(_));
        // Takes every click beside the card, and closes on one.
        let backdrop = || {
            div()
                .absolute()
                .occlude()
                .when(dim, |d| d.bg(black().opacity(scrim)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        this.close_overlay(window, cx);
                    }),
                )
        };
        let bar = backdrop().top_0().h(px(BAR_HEIGHT));
        let bar = if cfg!(target_os = "macos") {
            bar.left(px(WINDOW_BUTTONS)).right_0()
        } else {
            bar.left_0().right(px(WINDOW_BUTTONS))
        };
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(bar)
                .child(backdrop().top(px(BAR_HEIGHT)).bottom_0().left_0().right_0())
                .child(
                    h_flex()
                        .absolute()
                        .top(px(top))
                        .bottom(px(24.))
                        .left_0()
                        .right_0()
                        .px_4()
                        .items_start()
                        .when(at_right, |row| row.justify_end())
                        .when(!at_right, |row| row.justify_center())
                        .child(card),
                )
                .into_any_element(),
        )
    }
}
