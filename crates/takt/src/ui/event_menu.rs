//! The menu a right click opens on an event or on an empty part of the
//! calendar, and what only it (and its keys) can do: duplicating an event,
//! copying it as text, and opening it in Google Calendar.
//!
//! The main view draws the menu itself, not the element clicked: that sits in
//! a cached pane and can go away while the menu is open.

use chrono::{NaiveDate, NaiveDateTime, TimeDelta};
use gpui_kit::assets::IconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::notification::Notification;
use gpui_kit::*;

use crate::calls::{Call, find_call};
use crate::draft::{DraftTime, EventDraft, Meet};
use crate::entry::format_time;
use crate::keys::{CopyEvent, DeleteEvent, DuplicateEvent, EditEvent};
use crate::rule::Repeat;
use crate::ui::controls::menu_item;
use crate::ui::editing::{EventRef, prepare};
use crate::ui::main_view::{MainView, find_chip};
use crate::view::ViewKind;

/// An open menu and where it was asked for.
pub(super) struct OpenMenu {
    view: Entity<PopupMenu>,
    at: Point<Pixels>,
    _closed: Subscription,
}

/// A copy of an event as a new one: nobody has replied to it yet, and it is
/// one event even when the original repeats. A video call belongs to the
/// original, so the copy asks for its own.
pub(super) fn copy_of(mut draft: EventDraft) -> EventDraft {
    draft.guests.retain(|guest| !guest.is_self);
    for guest in &mut draft.guests {
        guest.response = "needsAction".into();
        guest.organizer = false;
    }
    if matches!(draft.meet, Meet::Existing(_)) {
        draft.meet = Meet::Add;
    }
    draft.repeat = Repeat::None;
    draft
}

/// The event in one line, to paste somewhere: "Lunch with Sam, Tue 22 Dec,
/// 12:30–13:30, Café Nero".
fn as_text(title: &str, when: &str, location: Option<&str>) -> String {
    [Some(title), Some(when), location]
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

impl MainView {
    fn show_menu(
        &mut self,
        view: Entity<PopupMenu>,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _closed = cx.subscribe_in(&view, window, |this, _, _: &DismissEvent, _, cx| {
            this.menu = None;
            cx.notify();
        });
        view.read(cx).focus_handle(cx).focus(window, cx);
        self.menu = Some(OpenMenu { view, at, _closed });
        cx.notify();
    }

    /// Selects the event and opens its menu at the pointer. Whether it has a
    /// call is in its JSON, so the menu opens once that is read.
    pub(crate) fn open_event_menu(
        &mut self,
        event: EventRef,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.in_mode() {
            return;
        }
        // The actions act on the selected event.
        self.selected = Some(event.key());
        self.focus_view(window, cx);
        let db = self.model.read(cx).db().to_path_buf();
        let ids = (
            event.account_id.clone(),
            event.calendar_id.clone(),
            event.event_id.clone(),
        );
        let read = cx.background_spawn(async move { call_of(&db, &ids) });
        cx.spawn_in(window, async move |this, cx| {
            let call = read.await;
            let _ = this.update_in(cx, |view, window, cx| {
                view.show_event_menu(event, at, call, window, cx)
            });
        })
        .detach();
    }

    fn show_event_menu(
        &mut self,
        event: EventRef,
        at: Point<Pixels>,
        call: Option<Call>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let writable = self.can_change(&event, cx);
        let unanswered = find_chip(&self.model.read(cx).snapshot, &event.key())
            .is_some_and(|chip| chip.unanswered || chip.declined);
        let focus = window.focused(cx);
        let this = cx.entity().downgrade();
        let menu = PopupMenu::build(window, cx, move |mut menu, _, _| {
            if let Some(focus) = focus {
                menu = menu.action_context(focus);
            }
            menu = menu.min_w(px(210.));
            if let Some(call) = &call {
                let (this_join, this_copy) = (this.clone(), this.clone());
                let (to_join, to_copy) = (call.clone(), call.clone());
                menu = menu
                    .item(
                        menu_item(IconName::Video, call.join_label(), Some("O")).on_click(
                            move |_, _, cx| {
                                let _ =
                                    this_join.update(cx, |view, cx| view.open_call(&to_join, cx));
                            },
                        ),
                    )
                    .item(
                        menu_item(IconName::Link, "Copy link to call", None).on_click(
                            move |_, window, cx| {
                                let _ = this_copy.update(cx, |view, cx| {
                                    view.copy_call_link(&to_copy, window, cx)
                                });
                            },
                        ),
                    )
                    .separator();
            }
            if unanswered {
                for (response, mark, label) in [
                    ("accepted", IconName::Check, "Going"),
                    ("tentative", IconName::Ellipsis, "Maybe going"),
                    ("declined", IconName::X, "Not going"),
                ] {
                    let (this, event) = (this.clone(), event.clone());
                    menu =
                        menu.item(menu_item(mark, label, None).on_click(move |_, window, cx| {
                            let event = event.clone();
                            let _ =
                                this.update(cx, |view, cx| view.reply(event, response, window, cx));
                        }));
                }
                menu = menu.separator();
            }
            if writable {
                menu = menu.item(
                    menu_item(IconName::Pencil, "Edit", Some("E")).action(Box::new(EditEvent)),
                );
            }
            menu = menu
                .item(
                    menu_item(IconName::Copy, "Duplicate", Some("Ctrl D"))
                        .action(Box::new(DuplicateEvent)),
                )
                .item(
                    menu_item(IconName::TextAlignStart, "Copy as text", Some("Ctrl C"))
                        .action(Box::new(CopyEvent)),
                );
            let (view, tracked) = (this.clone(), event.clone());
            menu = menu.item(
                menu_item(IconName::Play, "Start timer", Some("S")).on_click(
                    move |_, window, cx| {
                        let _ = view.update(cx, |view, cx| {
                            view.start_timer_for_event(&tracked, window, cx)
                        });
                    },
                ),
            );
            let (view, of) = (this.clone(), event.clone());
            menu = menu.item(
                menu_item(IconName::ExternalLink, "Open in Google Calendar", None).on_click(
                    move |_, window, cx| {
                        let of = of.clone();
                        let _ = view.update(cx, |view, cx| view.open_in_google(of, window, cx));
                    },
                ),
            );
            if writable {
                menu = menu.separator().item(
                    menu_item(IconName::Trash, "Delete", Some("Del")).action(Box::new(DeleteEvent)),
                );
            }
            menu
        });
        self.show_menu(menu, at, window, cx);
    }

    /// The menu of an empty part of the hours, or of a day of the month.
    pub(crate) fn open_slot_menu(
        &mut self,
        slot: Slot,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.in_mode() {
            return;
        }
        let slot = match slot {
            Slot::Pointer => match self.half_hour_at(at, cx) {
                Some(start) => Slot::At(start),
                None => return,
            },
            slot => slot,
        };
        let model = self.model.read(cx);
        let (zone, use_24h) = (model.tz, model.snapshot.use_24h);
        let in_day_view = model.view() == ViewKind::Day;
        let this = cx.entity().downgrade();
        let menu = PopupMenu::build(window, cx, move |mut menu, _, _| {
            menu = menu.min_w(px(210.));
            let day = match slot {
                Slot::At(start) => {
                    let this = this.clone();
                    let time = DraftTime::Timed {
                        start,
                        end: start + TimeDelta::hours(1),
                        zone,
                    };
                    menu = menu.item(
                        menu_item(
                            IconName::Plus,
                            format!("New event at {}", format_time(start.time(), use_24h)),
                            None,
                        )
                        .on_click(move |_, window, cx| {
                            let _ =
                                this.update(cx, |view, cx| view.new_event(Some(time), window, cx));
                        }),
                    );
                    start.date()
                }
                Slot::Day(day) => day,
                Slot::Pointer => return menu,
            };
            let all_day = this.clone();
            menu = menu.item(
                menu_item(IconName::Calendar, "New all-day event", None).on_click(
                    move |_, window, cx| {
                        let time = DraftTime::AllDay {
                            first: day,
                            last: day,
                        };
                        let _ =
                            all_day.update(cx, |view, cx| view.new_event(Some(time), window, cx));
                    },
                ),
            );
            if !in_day_view {
                menu = menu.separator().item(
                    menu_item(
                        IconName::CalendarDays,
                        format!("Open {}", day.format("%A, %-d %B")),
                        None,
                    )
                    .on_click(move |_, window, cx| {
                        let _ = this.update(cx, |view, cx| view.open_day(day, window, cx));
                    }),
                );
            }
            menu
        });
        self.show_menu(menu, at, window, cx);
    }

    pub(super) fn render_menu(&self) -> Option<AnyElement> {
        let menu = self.menu.as_ref()?;
        Some(
            deferred(
                anchored()
                    .position(menu.at)
                    .snap_to_window_with_margin(px(8.))
                    .anchor(Anchor::TopLeft)
                    .child(menu.view.clone()),
            )
            .with_priority(1)
            .into_any_element(),
        )
    }

    pub(super) fn on_duplicate_event(
        &mut self,
        _: &DuplicateEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(event) = self.target_event(cx) {
            self.duplicate_event(event, window, cx);
        }
    }

    /// Opens the editor on a copy of an event, to be given its own time.
    pub(crate) fn duplicate_event(
        &mut self,
        event: EventRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.read_then(
            Some(&event.clone()),
            window,
            cx,
            move |view, read, window, cx| {
                let tz = view.model.read(cx).tz;
                let copy =
                    prepare(read.raw, read.series, read.exceptions, &event).and_then(|existing| {
                        EventDraft::from_raw(&existing.original, tz)
                            .map(copy_of)
                            .ok_or("This event has no time takt can read.".into())
                    });
                match copy {
                    Ok(draft) => {
                        let calendar = (event.account_id.clone(), event.calendar_id.clone());
                        view.new_event_from(draft, Some(calendar), window, cx)
                    }
                    Err(message) => view.notice(message, window, cx),
                }
            },
        );
    }

    pub(super) fn on_copy_event(
        &mut self,
        _: &CopyEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(event) = self.target_event(cx) else {
            return;
        };
        let snapshot = &self.model.read(cx).snapshot;
        let key = event.key();
        let text = match find_chip(snapshot, &key) {
            Some(chip) => as_text(&chip.title, &chip.when, chip.location.as_deref()),
            None => {
                let row = snapshot.sections.iter().find_map(|section| {
                    let row = section.rows.iter().find(|row| row.key == key)?;
                    Some((section, row))
                });
                let Some((section, row)) = row else { return };
                let when = format!("{}, {}", section.header, row.time_label);
                as_text(&row.title, &when, row.location.as_deref())
            }
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        window.push_notification(Notification::success("Copied the event as text."), cx);
    }

    fn open_in_google(&mut self, event: EventRef, window: &mut Window, cx: &mut Context<Self>) {
        self.read_then(Some(&event), window, cx, |view, read, window, cx| {
            let link = read
                .raw
                .as_ref()
                .and_then(|raw| raw["htmlLink"].as_str())
                .filter(|link| link.starts_with("https://"));
            match link {
                Some(link) => cx.open_url(link),
                None => view.notice("Google gave no link for this event.", window, cx),
            }
        });
    }
}

/// The call of the event with these account, calendar and event IDs.
fn call_of(db: &std::path::Path, ids: &(String, String, String)) -> Option<Call> {
    let store = takt_store::Store::open_read_only(db).ok()?;
    let raw = store.event_raw(&ids.0, &ids.1, &ids.2).ok()??;
    find_call(&raw)
}

/// What part of the calendar was clicked, outside any event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Slot {
    /// The hours: which one depends on where the pointer is.
    Pointer,
    At(NaiveDateTime),
    Day(NaiveDate),
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::{as_text, copy_of};
    use crate::draft::{DraftTime, EventDraft, Guest, Meet};
    use crate::rule::Repeat;

    #[test]
    fn a_copy_starts_without_replies_or_the_originals_call() {
        let day = NaiveDate::from_ymd_opt(2026, 12, 24).unwrap();
        let mut draft = EventDraft::new(DraftTime::AllDay {
            first: day,
            last: day,
        });
        draft.summary = "Lunch".into();
        draft.meet = Meet::Existing("https://meet.google.com/abc".into());
        let mut me = Guest::new("me@example.com");
        me.is_self = true;
        me.organizer = true;
        let mut sam = Guest::new("sam@example.com");
        sam.response = "accepted".into();
        draft.guests = vec![me, sam];

        let copy = copy_of(draft.clone());
        assert_eq!(copy.summary, "Lunch");
        assert_eq!(copy.time, draft.time);
        assert_eq!(copy.meet, Meet::Add);
        assert_eq!(copy.repeat, Repeat::None);
        assert_eq!(copy.guests, vec![Guest::new("sam@example.com")]);
    }

    #[test]
    fn an_event_as_text_leaves_out_what_it_does_not_have() {
        assert_eq!(
            as_text("Lunch", "Tue 22 Dec, 12:30–13:30", Some("Café Nero")),
            "Lunch, Tue 22 Dec, 12:30–13:30, Café Nero"
        );
        assert_eq!(as_text("Lunch", "Tue 22 Dec", None), "Lunch, Tue 22 Dec");
    }
}
