//! What the tray and the notifications ask of the main view: start a new
//! event, sync, and show one event (the one a reminder was about).

use chrono::NaiveDate;
use gpui_kit::*;
use takt_sync::Command;

use crate::agenda::RowKey;
use crate::ui::main_view::{MainView, find_chip};
use crate::view::ViewKind;

/// The open main view, for code outside the window (tray, notifications).
/// Set when a [`MainView`] is created; stale once its window is gone.
pub struct ActiveMainView(pub WeakEntity<MainView>);

impl Global for ActiveMainView {}

/// An event to select once the view has loaded the day it is on.
#[derive(Default)]
struct PendingReveal(Option<(RowKey, u8)>);

impl Global for PendingReveal {}

/// How many reloads to wait for the event to appear before giving up.
const REVEAL_ATTEMPTS: u8 = 3;

/// The main view, if one is open.
pub fn active_main_view(cx: &App) -> Option<Entity<MainView>> {
    cx.try_global::<ActiveMainView>()?.0.upgrade()
}

impl MainView {
    /// Registers this view as the one the tray and notifications talk to.
    pub(super) fn register_as_active(cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        cx.set_global(ActiveMainView(weak));
    }

    /// Opens the quick-add card on a new event.
    pub fn start_new_event(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_composer(crate::quick::Mode::Event, window, cx);
    }

    /// Asks sync to run now.
    pub fn request_sync(&self) {
        let _ = self.commands.try_send(Command::SyncNow);
    }

    /// Goes to `date` and selects the event with `key` there, opening its
    /// details. If the day has to load first, the selection follows the next
    /// reloads; an event that never shows up (deleted, hidden) is dropped.
    pub fn reveal_event(
        &mut self,
        key: RowKey,
        date: NaiveDate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.go_to(date, window, cx);
        cx.set_global(PendingReveal(Some((key, REVEAL_ATTEMPTS))));
        self.finish_reveal(window, cx);
    }

    /// Called after every reload: completes a pending [`Self::reveal_event`].
    pub(super) fn finish_reveal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((key, attempts)) = cx.default_global::<PendingReveal>().0.take() else {
            return;
        };
        let snapshot = &self.model.read(cx).snapshot;
        let when = if snapshot.view == ViewKind::Agenda {
            snapshot.sections.iter().find_map(|section| {
                section
                    .rows
                    .iter()
                    .find(|row| row.key == key)
                    .map(|row| format!("{}, {}", section.header, row.time_label))
            })
        } else {
            find_chip(snapshot, &key).map(|chip| chip.when.clone())
        };
        match when {
            Some(when) => {
                self.selected = Some(key.clone());
                // The agenda keeps its own selection, and the keys act on it.
                let row = {
                    let list = self.list.read(cx).delegate();
                    list.sections
                        .iter()
                        .find_map(|section| list.index_of(section.date, &key))
                };
                if let Some(row) = row {
                    self.select_row(row, window, cx);
                }
                if self.editor.is_none() {
                    self.open_event_detail(key, when, cx);
                }
                self.focus_view(window, cx);
                cx.notify();
            }
            None if attempts > 1 => {
                cx.set_global(PendingReveal(Some((key, attempts - 1))));
            }
            None => {}
        }
    }
}
