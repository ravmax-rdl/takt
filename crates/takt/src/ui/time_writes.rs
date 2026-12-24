//! Tracked time going into a calendar: a new event for an entry, or the end
//! of the event the entry was tracked from. Both are ordinary writes that
//! sync sends to Google; the entry is marked once it has been answered, and
//! stays as it was when it fails.

use chrono_tz::Tz;
use gpui_kit::*;
use serde_json::{Value, json};
use takt_sync::{Command, WriteError, WriteOp, WriteOutcome, WriteRequest};
use takt_time::{Added, Entry, Origin, round_span};

use crate::clock;
use crate::tracked::{create_body, target_for};
use crate::ui::main_view::MainView;
use crate::ui::timing::TimeWrite;

impl MainView {
    /// Whether a write for this entry has been sent and not yet answered.
    pub(crate) fn is_adding(&self, entry: i64) -> bool {
        self.time
            .writes
            .values()
            .any(|write| matches!(write, TimeWrite::Create(id, _) | TimeWrite::SetEnd(id) if *id == entry))
    }

    fn send_time_write(
        &mut self,
        account_id: String,
        calendar_id: String,
        op: WriteOp,
        what: TimeWrite,
        cx: &mut Context<Self>,
    ) {
        self.time.next_write += 1;
        let id = self.time.next_write;
        self.time.writes.insert(id, what);
        let request = WriteRequest {
            id,
            account_id,
            calendar_id,
            op,
            notify_guests: false,
        };
        if self
            .commands
            .try_send(Command::Write(Box::new(request)))
            .is_err()
        {
            tracing::error!("sync is not running; the change was not sent");
        }
        cx.notify();
        // The panels show that it is on its way.
        self.time.tracker.update(cx, |_, cx| cx.notify());
    }

    /// Adds an entry to a calendar as an event: its own calendar if that can
    /// be written to, else the first primary one. An entry tracked from an
    /// event has its event already: that event gets the end instead.
    pub(crate) fn add_entry_to_calendar(
        &mut self,
        id: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.time.tracker.read(cx).get(id) {
            Some(entry) if matches!(entry.from, Origin::Event { .. }) => {
                self.set_event_end(id, window, cx)
            }
            Some(_) => self.create_event_for_entry(id, window, cx),
            None => {}
        }
    }

    fn create_event_for_entry(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.time.tracker.read(cx).get(id) else {
            return;
        };
        if entry.added.is_some() || self.is_adding(id) {
            return;
        }
        if entry.is_running() {
            return self.notice("Stop the timer before adding it to a calendar.", window, cx);
        }
        let targets = self.time_targets(cx);
        let Some(target) = target_for(&entry, &targets).cloned() else {
            return self.notice("There is no calendar you can add events to.", window, cx);
        };
        let tz = self.model.read(cx).tz;
        let round = self.time.tracker.read(cx).settings.round_minutes;
        let (body, _, _) = create_body(&entry, clock::now(), round, tz);
        let account = target.account_id.clone();
        self.send_time_write(
            target.account_id,
            target.calendar_id,
            WriteOp::Create { body },
            TimeWrite::Create(id, account),
            cx,
        );
    }

    /// Adds each of `ids` that has not been, and says how many went.
    pub(crate) fn add_entries_to_calendar(
        &mut self,
        ids: &[i64],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for id in ids {
            self.add_entry_to_calendar(*id, window, cx);
        }
    }

    /// For an entry tracked from an event: the event now ends when the
    /// timer was stopped.
    pub(crate) fn set_event_end(&mut self, id: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.time.tracker.read(cx).get(id) else {
            return;
        };
        let Origin::Event {
            account_id,
            calendar_id,
            instance_id,
            ..
        } = entry.from.clone()
        else {
            return self.create_event_for_entry(id, window, cx);
        };
        if entry.end.is_none() {
            return self.notice("Stop the timer first.", window, cx);
        }
        if self.is_adding(id) {
            return;
        }
        let writable = self
            .time_calendars(cx)
            .iter()
            .any(|c| c.account_id == account_id && c.calendar_id == calendar_id && c.writable);
        if !writable {
            return self.notice("This calendar is read-only.", window, cx);
        }
        let db = self.model.read(cx).db().to_path_buf();
        let read = {
            let (account, calendar, instance) =
                (account_id.clone(), calendar_id.clone(), instance_id.clone());
            cx.background_spawn(async move {
                takt_store::Store::open_read_only(&db)?.event_raw(&account, &calendar, &instance)
            })
        };
        cx.spawn_in(window, async move |this, cx| {
            let raw = read.await;
            let _ = this.update_in(cx, |view, window, cx| match raw {
                Ok(raw) => view.send_event_end(&entry, raw, window, cx),
                Err(error) => view.notice(
                    format!("The event was not changed: cannot read the cache ({error})."),
                    window,
                    cx,
                ),
            });
        })
        .detach();
    }

    fn send_event_end(
        &mut self,
        entry: &Entry,
        raw: Option<Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Origin::Event {
            account_id,
            calendar_id,
            instance_id,
            ..
        } = &entry.from
        else {
            return;
        };
        let Some(end) = entry.end else {
            return;
        };
        let tz = self.model.read(cx).tz;
        let round = self.time.tracker.read(cx).settings.round_minutes;
        let (_, end) = round_span(entry.start, end, round, tz);
        // In the zone the event's end is already in, else the one takt shows.
        let zone = raw
            .as_ref()
            .and_then(|raw| raw["end"]["timeZone"].as_str())
            .and_then(|name| name.parse::<Tz>().ok())
            .unwrap_or(tz);
        if let Some(start) = raw
            .as_ref()
            .and_then(|raw| crate::series::when_of(&raw["start"]))
            && end <= start.as_utc()
        {
            return self.notice(
                "The event was not changed: that would end it before it starts.",
                window,
                cx,
            );
        }
        let patch = json!({"end": {
            "dateTime": end.with_timezone(&zone).to_rfc3339(),
            "timeZone": zone.name(),
        }});
        let base = json!({"end": raw.as_ref().map_or(Value::Null, |raw| raw["end"].clone())});
        let etag = raw
            .as_ref()
            .and_then(|raw| raw["etag"].as_str())
            .map(str::to_owned);
        self.send_time_write(
            account_id.clone(),
            calendar_id.clone(),
            WriteOp::Update {
                event_id: instance_id.clone(),
                etag,
                patch,
                base,
                move_to: None,
            },
            TimeWrite::SetEnd(entry.id),
            cx,
        );
    }

    /// Sync answered a write. False when it was not one of these.
    pub(super) fn on_time_write_done(
        &mut self,
        id: u64,
        result: &Result<WriteOutcome, WriteError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(what) = self.time.writes.remove(&id) else {
            return false;
        };
        let (failed, entry_id) = match what {
            TimeWrite::Create(entry, _) => ("The entry was not added", entry),
            TimeWrite::SetEnd(entry) => ("The event's end was not changed", entry),
        };
        match result {
            Ok(outcome) => {
                let added =
                    match what {
                        TimeWrite::Create(_, account_id) => Some(Added {
                            account_id,
                            calendar_id: outcome.calendar_id.clone(),
                            event_id: outcome.event_id.clone(),
                        }),
                        TimeWrite::SetEnd(entry) => {
                            self.time.tracker.read(cx).get(entry).and_then(|entry| {
                                match entry.from {
                                    Origin::Event {
                                        account_id,
                                        calendar_id,
                                        event_id,
                                        ..
                                    } => Some(Added {
                                        account_id,
                                        calendar_id,
                                        event_id,
                                    }),
                                    _ => None,
                                }
                            })
                        }
                    };
                if let Some(added) = added
                    && let Err(message) = self.time.tracker.update(cx, |tracker, cx| {
                        tracker.set_added(entry_id, Some(&added), cx)
                    })
                {
                    self.notice(format!("{failed}: {message}"), window, cx);
                }
            }
            Err(error) => self.notice(format!("{failed}: {error}."), window, cx),
        }
        cx.notify();
        self.time.tracker.update(cx, |_, cx| cx.notify());
        true
    }
}
