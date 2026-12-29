//! Taking back changes: Ctrl+Z, and the notification that follows every
//! change. What can be undone, and how, is in [`crate::undo`].

use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::notification::Notification;
use gpui_kit::*;
use serde_json::Value;
use takt_store::Store;
use takt_sync::{WriteError, WriteOp, WriteOutcome};

use crate::keys::Undo;
use crate::ui::editing::Pending;
use crate::ui::main_view::MainView;
use crate::undo::{self, Entry, Sent, Step, UndoStack};

/// How long the notification offers to undo.
const OFFER: Duration = Duration::from_secs(8);

/// Marks the notification, so the next change replaces it.
struct UndoNotice;

/// Marks what is said once a change was taken back: several taken back in one
/// go say it once.
struct UndoneNotice;

/// How a change is offered to be undone when its own words do not fit.
pub(super) struct Offer {
    /// "Blocked 14:00–15:00 for Tax return".
    pub label: String,
    /// See [`Entry::group`]. The caller says that the whole group was made.
    pub group: Option<u64>,
}

#[derive(Default)]
pub(super) struct UndoState {
    stack: UndoStack,
    /// Writes sent and not yet answered, by write ID.
    sent: HashMap<u64, Sent>,
    /// The JSON of the single event a delete is about to remove.
    deleted: Option<Value>,
    /// Counts the notifications, so only the last one's timer removes it.
    notices: u64,
}

impl MainView {
    /// A delete of a single event is about to be sent: keep what it was, so it
    /// can be made again.
    pub(super) fn remember_deleted(&mut self, raw: Value) {
        self.undo.deleted = Some(raw);
    }

    /// Called as a write is sent: remembers what it did, to undo it.
    pub(super) fn plan_undo(
        &mut self,
        id: u64,
        account_id: &str,
        calendar_id: &str,
        op: &WriteOp,
        notify_guests: bool,
        pending: &Pending,
    ) {
        let deleted = self.undo.deleted.take();
        // Undoing is not itself undone.
        if matches!(pending, Pending::Undo(_)) {
            return;
        }
        let sent = Sent {
            account_id: account_id.to_owned(),
            calendar_id: calendar_id.to_owned(),
            op: op.clone(),
            notify_guests,
            deleted,
        };
        if undo::undoable(&sent) {
            self.undo.sent.insert(id, sent);
        }
    }

    /// Called when a write was answered. A change Google accepted goes on the
    /// stack once the event's etag is known, and is offered to be undone.
    pub(super) fn offer_undo(
        &mut self,
        id: u64,
        result: &Result<WriteOutcome, WriteError>,
        offer: Option<Offer>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(sent) = self.undo.sent.remove(&id) else {
            return;
        };
        let Ok(outcome) = result else {
            return;
        };
        let model = self.model.read(cx);
        let (db, tz, use_24h) = (model.db().to_path_buf(), model.tz, model.snapshot.use_24h);
        // The event the change left behind: the one the write named, in the
        // calendar it ended in.
        let event_id = match &sent.op {
            WriteOp::Update { event_id, .. } => event_id.clone(),
            _ => outcome.event_id.clone(),
        };
        let wanted = (
            sent.account_id.clone(),
            outcome.calendar_id.clone(),
            event_id,
        );
        let outcome = outcome.clone();
        let read = cx.background_spawn(async move { etag_of(&db, &wanted) });
        cx.spawn_in(window, async move |this, cx| {
            let etag = read.await;
            let _ = this.update_in(cx, |view, window, cx| {
                let Some(mut entry) = undo::entry_for(&sent, &outcome, etag, tz, use_24h) else {
                    return;
                };
                if let Some(offer) = offer {
                    entry.label = offer.label;
                    entry.group = offer.group;
                }
                let (label, grouped) = (entry.label.clone(), entry.group.is_some());
                view.undo.stack.push(entry);
                if !grouped {
                    view.show_undo_notice(label, window, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn show_undo_notice(
        &mut self,
        label: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.undo.notices += 1;
        let token = self.undo.notices;
        let this = cx.entity().downgrade();
        window.push_notification(
            Notification::new()
                .message(label)
                .id::<UndoNotice>()
                .action(move |_, _, _| {
                    let this = this.clone();
                    Button::new("undo-last")
                        .label("Undo")
                        .tooltip("Undo (Ctrl+Z)")
                        .on_click(move |_, window, cx| {
                            let _ = this.update(cx, |view, cx| view.undo_last(window, cx));
                        })
                }),
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(OFFER).await;
            let _ = this.update_in(cx, |view, window, cx| {
                if view.undo.notices == token {
                    window.remove_notification::<UndoNotice>(cx);
                }
            });
        })
        .detach();
    }

    /// What Ctrl+Z would take back, for the palette.
    pub(super) fn undo_label(&self) -> Option<&str> {
        self.undo.stack.last().map(|entry| entry.label.as_str())
    }

    pub(super) fn on_undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        self.undo_last(window, cx);
    }

    /// Takes back the last change.
    pub(crate) fn undo_last(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.remove_notification::<UndoNotice>(cx);
        let taken = self.undo.stack.pop();
        if taken.is_empty() {
            return self.say("Nothing to undo.", window, cx);
        }
        for entry in taken {
            self.take_back(entry, window, cx);
        }
    }

    fn take_back(&mut self, entry: Entry, window: &mut Window, cx: &mut Context<Self>) {
        match entry.step.clone() {
            Step::Restore {
                event_id,
                patch,
                base,
                move_back_to,
                notify_guests,
            } => {
                let op = WriteOp::Update {
                    event_id,
                    etag: entry.etag.clone(),
                    patch,
                    base,
                    move_to: move_back_to,
                };
                self.send_undo(entry, op, notify_guests);
            }
            Step::Recreate {
                body,
                notify_guests,
            } => {
                let op = WriteOp::Create { body };
                self.send_undo(entry, op, notify_guests);
            }
            Step::Reschedule { before, after } => self.unschedule(entry, before, after, window, cx),
            Step::Remove { notify_guests } => {
                // A delete is not guarded by Google: look for changes here.
                let db = self.model.read(cx).db().to_path_buf();
                let wanted = (
                    entry.account_id.clone(),
                    entry.calendar_id.clone(),
                    entry.event_id.clone(),
                );
                let read = cx.background_spawn(async move { etag_of(&db, &wanted) });
                cx.spawn_in(window, async move |this, cx| {
                    let now = read.await;
                    let _ = this.update_in(cx, |view, window, cx| {
                        if entry.etag.is_some() && now != entry.etag {
                            view.notice(
                                "Could not undo: the event changed since it was made.",
                                window,
                                cx,
                            );
                            return;
                        }
                        let op = WriteOp::Delete {
                            event_id: entry.event_id.clone(),
                            instance: None,
                        };
                        view.send_undo(entry, op, notify_guests);
                    });
                })
                .detach();
            }
        }
    }

    /// Adds a change that was made without [`MainView::plan_undo`], and
    /// offers to undo it.
    pub(super) fn made(&mut self, entry: Entry, window: &mut Window, cx: &mut Context<Self>) {
        let label = entry.label.clone();
        self.undo.stack.push(entry);
        self.show_undo_notice(label, window, cx);
    }

    fn send_undo(&mut self, entry: Entry, op: WriteOp, notify_guests: bool) {
        let (account_id, calendar_id) = (entry.account_id.clone(), entry.calendar_id.clone());
        self.send_write(
            account_id,
            calendar_id,
            op,
            notify_guests,
            Pending::Undo(Box::new(entry)),
        );
    }

    /// The answer to a write that took a change back.
    pub(super) fn on_undone(
        &mut self,
        entry: &Entry,
        result: &Result<WriteOutcome, WriteError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(outcome) => {
                window.push_notification(
                    Notification::info(undo::undone_text(entry)).id::<UndoneNotice>(),
                    cx,
                );
                self.refresh_etags(entry, outcome, cx);
            }
            Err(WriteError::Conflict) => self.notice(
                "Could not undo: the event changed in Google since.",
                window,
                cx,
            ),
            Err(WriteError::Gone) => {
                let what = match entry.step {
                    Step::Reschedule { .. } => "task",
                    _ => "event",
                };
                self.notice(
                    format!("Could not undo: the {what} no longer exists in Google."),
                    window,
                    cx,
                )
            }
            Err(error) => self.notice(format!("Could not undo: {error}."), window, cx),
        }
    }
}

impl MainView {
    /// Undoing a change gave the event a new etag: tell the older entries
    /// about the same event, which would otherwise find it "changed since".
    fn refresh_etags(&mut self, entry: &Entry, outcome: &WriteOutcome, cx: &mut Context<Self>) {
        // A recreated event is another event; a removed one is gone.
        if !matches!(entry.step, Step::Restore { .. }) {
            return;
        }
        let db = self.model.read(cx).db().to_path_buf();
        let wanted = (
            entry.account_id.clone(),
            outcome.calendar_id.clone(),
            entry.event_id.clone(),
        );
        let read = {
            let wanted = wanted.clone();
            cx.background_spawn(async move { etag_of(&db, &wanted) })
        };
        cx.spawn(async move |this, cx| {
            if let Some(etag) = read.await {
                let _ = this.update(cx, |view, _| {
                    let (account, calendar, event) = &wanted;
                    view.undo.stack.refresh(account, event, calendar, &etag);
                });
            }
        })
        .detach();
    }
}

/// The etag of an event in the cache.
fn etag_of(
    db: &std::path::Path,
    (account, calendar, event): &(String, String, String),
) -> Option<String> {
    let raw = Store::open_read_only(db)
        .ok()?
        .event_raw(account, calendar, event)
        .ok()??;
    raw["etag"].as_str().map(str::to_owned)
}

#[cfg(test)]
impl MainView {
    pub(super) fn undo_depth(&self) -> usize {
        self.undo.stack.len()
    }
}
