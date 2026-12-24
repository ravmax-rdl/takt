//! Moving, resizing and drawing tracked blocks in the compare view.
//!
//! This follows how events are dragged (`editing.rs`): a press on a block or
//! on the empty part beside the plan begins a drag, and nothing shows until
//! the pointer moves. The change is stored when the button comes up.

use chrono::{DateTime, NaiveDateTime, NaiveTime, TimeDelta, Timelike as _, Utc};
use chrono_tz::Tz;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::*;
use takt_time::NewEntry;

use crate::draft::local_instant;
use crate::ui::main_view::MainView;

/// Tracked blocks snap to this many minutes while dragged.
const SNAP_MINUTES: i64 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryMode {
    Move,
    Resize,
    /// A new block drawn on an empty part.
    Create,
}

#[derive(Debug, Clone, Copy)]
pub struct EntryDrag {
    /// `None` while a new block is drawn.
    pub id: Option<i64>,
    pub mode: EntryMode,
    /// The time under the pointer when the button went down.
    anchor: NaiveDateTime,
    initial: (NaiveDateTime, NaiveDateTime),
    /// Where the block would go, in the display zone's wall-clock time.
    pub preview: (NaiveDateTime, NaiveDateTime),
    pub moved: bool,
}

impl EntryDrag {
    pub fn preview_instants(&self, tz: Tz) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
        let instant = |t| local_instant(t, tz).with_timezone(&Utc);
        let (start, end) = self.preview;
        (end > start).then(|| (instant(start), instant(end)))
    }
}

fn snap(time: NaiveDateTime) -> NaiveDateTime {
    let minutes = i64::from(time.time().num_seconds_from_midnight()) / 60;
    let snapped = (minutes + SNAP_MINUTES / 2) / SNAP_MINUTES * SNAP_MINUTES;
    time.date().and_time(NaiveTime::MIN) + TimeDelta::minutes(snapped)
}

impl MainView {
    /// Whether a tracked block is being dragged. The panes besides the
    /// calendar need not draw again for each step of it.
    pub(super) fn dragging_entry(&self) -> bool {
        self.time.drag.as_ref().is_some_and(|drag| drag.moved)
    }

    /// An element took the press now being delivered.
    pub(crate) fn claim_press(&mut self) {
        self.press_claimed = true;
    }

    /// The wall-clock time under `position` in the hours.
    fn entry_time_at(&self, position: Point<Pixels>, cx: &App) -> Option<NaiveDateTime> {
        let bounds = self.time_area.get()?;
        let days = &self.model.read(cx).snapshot.grid.days;
        let width = f32::from(bounds.size.width);
        if days.is_empty() || width <= 0. {
            return None;
        }
        let across = f32::from(position.x - bounds.origin.x) / width * days.len() as f32;
        let column = (across.floor() as isize).clamp(0, days.len() as isize - 1) as usize;
        let down = f32::from(position.y - bounds.origin.y) / crate::ui::look::hour_height(cx) * 60.;
        let minutes = down.clamp(0., 24. * 60.) as i64;
        Some(days[column].date.and_time(NaiveTime::MIN) + TimeDelta::minutes(minutes))
    }

    pub(crate) fn select_entry(&mut self, id: i64, cx: &mut Context<Self>) {
        self.time.selected = Some(id);
        self.selected = None;
        cx.notify();
    }

    /// The button went down on a tracked block (`id`), or with `None` on the
    /// empty part beside the plan.
    pub(crate) fn press_entry(
        &mut self,
        id: Option<i64>,
        mode: EntryMode,
        position: Point<Pixels>,
        clicks: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if std::mem::replace(&mut self.press_claimed, true) {
            return;
        }
        self.time.confirm_delete = None;
        match id {
            Some(id) => {
                self.time.selected = Some(id);
                self.selected = None;
                // The keys of the calendar stay at hand.
                self.focus_view(window, cx);
                if clicks == 2 {
                    self.open_entry_card(id, window, cx);
                    return;
                }
            }
            None => self.time.selected = None,
        }
        let tz = self.model.read(cx).tz;
        let local = |t: DateTime<Utc>| t.with_timezone(&tz).naive_local();
        let Some(at) = self.entry_time_at(position, cx) else {
            cx.notify();
            return;
        };
        let entry = id.and_then(|id| self.time.tracker.read(cx).get(id));
        let initial = match (mode, &entry) {
            (EntryMode::Move | EntryMode::Resize, Some(entry)) => {
                // A timer that runs has no end to move.
                let Some(end) = entry.end else {
                    cx.notify();
                    return;
                };
                (local(entry.start), local(end))
            }
            (EntryMode::Create, _) => {
                let start = snap(at);
                (start, start + TimeDelta::minutes(SNAP_MINUTES))
            }
            _ => return,
        };
        self.time.drag = Some(EntryDrag {
            id,
            mode,
            anchor: at,
            initial,
            preview: initial,
            moved: false,
        });
        cx.notify();
    }

    /// The pointer moved. `pressed` is false when the button was let go
    /// somewhere the release did not reach takt.
    pub(super) fn entry_drag_to(
        &mut self,
        position: Point<Pixels>,
        pressed: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.time.drag else {
            return;
        };
        if !pressed {
            self.time.drag = None;
            cx.notify();
            return;
        }
        let Some(at) = self.entry_time_at(position, cx) else {
            return;
        };
        let step = TimeDelta::minutes(SNAP_MINUTES);
        let (start, end) = drag.initial;
        let preview = match drag.mode {
            EntryMode::Move => {
                let moved = snap(start + (at - drag.anchor));
                (moved, moved + (end - start))
            }
            EntryMode::Resize => (start, snap(at).max(start + step)),
            EntryMode::Create => {
                let at = snap(at);
                let (first, last) = if at >= drag.anchor {
                    (snap(drag.anchor), at)
                } else {
                    (at, snap(drag.anchor))
                };
                (first, last.max(first + step))
            }
        };
        if let Some(drag) = self.time.drag.as_mut()
            && drag.preview != preview
        {
            drag.preview = preview;
            drag.moved = preview != drag.initial;
            cx.notify();
        }
    }

    /// The button came up: a drag that went somewhere is stored.
    pub(super) fn entry_drag_end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.time.drag.take() else {
            return;
        };
        cx.notify();
        let tz = self.model.read(cx).tz;
        let (true, Some((start, end))) = (drag.moved, drag.preview_instants(tz)) else {
            return;
        };
        let stored = match drag.id {
            Some(id) => {
                let Some(mut entry) = self.time.tracker.read(cx).get(id) else {
                    return;
                };
                (entry.start, entry.end) = (start, Some(end));
                self.time
                    .tracker
                    .update(cx, |tracker, cx| tracker.update(&entry, cx))
                    .map(|_| None)
            }
            None => {
                let mut new = NewEntry::titled("");
                if let Some((account, calendar)) = self.default_calendar(cx) {
                    new.account_id = Some(account);
                    new.calendar_id = Some(calendar);
                }
                self.time
                    .tracker
                    .update(cx, |tracker, cx| {
                        tracker.insert_finished(new, start, end, cx)
                    })
                    .map(|entry| Some(entry.id))
            }
        };
        match stored {
            // A block just drawn wants a name.
            Ok(Some(id)) => {
                self.time.selected = Some(id);
                self.open_entry_card(id, window, cx);
                self.focus_card_title(window, cx);
            }
            Ok(None) => {}
            Err(message) => self.notice(format!("The block was not saved: {message}"), window, cx),
        }
    }

    /// Delete, with a block of tracked time selected in the compare view: the
    /// first press asks, the second deletes. False when this is not for it.
    pub(super) fn delete_selected_entry(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(id) = self.time.selected else {
            return false;
        };
        // A block that is not on screen is not what Delete is about.
        if !self.model.read(cx).view().has_time_grid() {
            self.time.selected = None;
            self.time.confirm_delete = None;
            return false;
        }
        if !self.time.compare || self.selected.is_some() {
            return false;
        }
        let Some(entry) = self.time.tracker.read(cx).get(id) else {
            self.time.selected = None;
            return false;
        };
        if self.time.confirm_delete != Some(id) {
            self.time.confirm_delete = Some(id);
            let title = if entry.title.is_empty() {
                "this block".to_owned()
            } else {
                format!("“{}”", entry.title)
            };
            window.push_notification(
                Notification::info(format!("Press Delete again to remove {title}.")),
                cx,
            );
            return true;
        }
        self.time.confirm_delete = None;
        self.time.selected = None;
        if let Err(message) = self
            .time
            .tracker
            .update(cx, |tracker, cx| tracker.delete(id, cx))
        {
            self.notice(format!("The block was not deleted: {message}"), window, cx);
        }
        true
    }

    /// Follows the pointer for blocks being dragged, over the whole window.
    pub(super) fn time_pointer_events(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let pointer = cx.entity().downgrade();
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let (moving, released) = (pointer.clone(), pointer.clone());
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        let pressed = event.pressed_button == Some(MouseButton::Left);
                        let _ = moving.update(cx, |view, cx| {
                            view.entry_drag_to(event.position, pressed, cx)
                        });
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                        let _ = released.update(cx, |view, cx| view.entry_drag_end(window, cx));
                    }
                });
            },
        )
        .absolute()
        .size_0()
    }
}
