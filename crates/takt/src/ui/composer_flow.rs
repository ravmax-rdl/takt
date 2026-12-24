//! What the main view does for the quick-add card: gathers what it needs,
//! draws the ghost of the event on the calendar, sends what is created and
//! follows the answer.

use chrono::Timelike as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::*;
use takt_store::When;
use takt_sync::{Command, TaskOp, TaskWriteRequest, WriteError, WriteOp, WriteOutcome};

use crate::agenda::RowKey;
use crate::ui::composer::{ComposerEvent, Expand, Ghost, ListChoice, Request, Setup};
use crate::ui::controls::BAR_HEIGHT;
use crate::ui::editing::Preview;
use crate::ui::editing::{Composed, Drag, EventRef, Pending, calendar_choices};
use crate::ui::look;
use crate::ui::main_view::MainView;
use crate::view::ViewKind;

impl MainView {
    pub(super) fn composer_setup(&self, cx: &App) -> Setup {
        let model = self.model.read(cx);
        Setup {
            db: model.db().to_path_buf(),
            tz: model.tz,
            use_24h: model.snapshot.use_24h,
            week_start: model.week_start(),
            usual: self.usual_time(cx),
            calendars: calendar_choices(&model.snapshot, None),
            lists: self
                .tasks
                .read(cx)
                .lists
                .iter()
                .map(|list| ListChoice {
                    account_id: list.account_id.clone(),
                    list_id: list.list_id.clone(),
                    title: list.title.clone(),
                })
                .collect(),
        }
    }

    pub(super) fn on_composer_event(
        &mut self,
        event: &ComposerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ComposerEvent::Ghost(ghost) => self.show_ghost(ghost.clone(), window, cx),
            ComposerEvent::Create(request) => {
                self.create_from_composer(request.clone(), window, cx)
            }
            ComposerEvent::Expand(expand) => self.expand_composer(expand.clone(), window, cx),
        }
    }

    /// Draws where the card's event would be, and shows its day.
    fn show_ghost(&mut self, ghost: Option<Ghost>, window: &Window, cx: &mut Context<Self>) {
        let view = self.model.read(cx).view();
        let Some(ghost) = ghost.filter(|_| view != ViewKind::Agenda) else {
            self.ghost = None;
            cx.notify();
            return;
        };
        let (preview, day) = match (ghost.preview, view) {
            (Preview::Timed { start, .. }, ViewKind::Month) => {
                (Preview::Day(start.date()), start.date())
            }
            (preview @ Preview::Timed { start, .. }, _) => (preview, start.date()),
            (preview @ Preview::Day(day), _) => (preview, day),
        };
        let model = self.model.read(cx);
        let shown = model
            .snapshot
            .range
            .is_some_and(|(from, to)| day >= from && day < to);
        if !shown {
            let origin = model.anchor();
            self.composer_origin.get_or_insert(origin);
            self.model.update(cx, |model, cx| model.go_to(day, cx));
            self.after_move(cx);
        }
        // An hour out of sight is brought into it.
        if let Preview::Timed { start, .. } = preview
            && view.has_time_grid()
        {
            let hour = look::hour_height(cx);
            let top = (start.time().hour() * 60 + start.time().minute()) as f32 / 60. * hour;
            // What the hours can show of the window: the bar, the days and
            // the margins take the rest, and the card covers the top.
            let height = f32::from(window.viewport_size().height) - BAR_HEIGHT - 150.;
            let covered = if self
                .composer()
                .is_some_and(|card| card.read(cx).is_all_day())
            {
                4.
            } else {
                110.
            };
            let seen = -f32::from(self.grid_scroll.offset().y);
            if height > covered + hour && (top < seen + covered || top + hour > seen + height) {
                let to = (top - covered - (height - covered) * 0.3).max(0.);
                self.grid_scroll.set_offset(point(px(0.), px(-to)));
            }
        }
        let event = EventRef {
            account_id: String::new(),
            calendar_id: String::new(),
            event_id: "quick-add".into(),
            instance_id: "quick-add".into(),
            start: When::Date(day),
            end: When::Date(day),
            title: ghost.title,
            color: ghost.color,
        };
        self.ghost = Some(Drag::ghost(preview, event));
        cx.notify();
    }

    /// The card is gone: its ghost goes with it, and the view returns to
    /// where it was unless an event was made.
    pub(super) fn leave_composer(&mut self, cx: &mut Context<Self>) {
        self.ghost = None;
        self.composer_events = None;
        if let Some(origin) = self.composer_origin.take() {
            self.model.update(cx, |model, cx| model.go_to(origin, cx));
            self.after_move(cx);
        }
        cx.notify();
    }

    fn create_from_composer(
        &mut self,
        request: Request,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let card = self.composer().map(|card| card.entity_id());
        match request {
            Request::Event {
                account_id,
                calendar_id,
                body,
                notify_guests,
                day,
            } => {
                self.send_write(
                    account_id.clone(),
                    calendar_id,
                    WriteOp::Create { body },
                    notify_guests,
                    Pending::Compose(Composed {
                        account_id,
                        day: Some(day),
                        task: false,
                        card,
                    }),
                );
            }
            Request::Task {
                account_id,
                list_id,
                body,
                due,
            } => {
                self.next_write += 1;
                let id = self.next_write;
                self.pending.insert(
                    id,
                    Pending::Compose(Composed {
                        account_id: account_id.clone(),
                        day: due,
                        task: true,
                        card,
                    }),
                );
                let write = TaskWriteRequest {
                    id,
                    account_id,
                    list_id,
                    op: TaskOp::Create {
                        body,
                        parent: None,
                        previous: None,
                    },
                };
                if self
                    .commands
                    .try_send(Command::WriteTask(Box::new(write)))
                    .is_err()
                {
                    tracing::error!("sync is not running; the task was not sent");
                    self.pending.remove(&id);
                    if let Some(card) = self.composer() {
                        card.update(cx, |card, cx| {
                            card.answered(
                                Some("Sync is not running; nothing was created.".into()),
                                cx,
                            )
                        });
                    }
                }
            }
        }
        let _ = window;
    }

    /// Google answered the card's write.
    pub(super) fn composer_write_done(
        &mut self,
        made: Composed,
        result: &Result<WriteOutcome, WriteError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Composed {
            account_id,
            day,
            task,
            card,
        } = made;
        let what = if task { "task" } else { "event" };
        // Only the card that sent it takes the answer; a newer one is not its.
        let asker = self
            .composer()
            .filter(|open| Some(open.entity_id()) == card);
        match result {
            Ok(outcome) => {
                // Made: the view stays where the event is.
                if asker.is_some() || self.composer().is_none() {
                    self.composer_origin = None;
                }
                if asker.is_some() {
                    self.close_overlay(window, cx);
                }
                if task {
                    let task_ref = crate::tasks::TaskRef {
                        account_id,
                        list_id: outcome.calendar_id.clone(),
                        task_id: outcome.event_id.clone(),
                    };
                    self.tasks.update(cx, |panel, cx| {
                        panel.selected = Some(task_ref);
                        cx.notify();
                    });
                    window.push_notification(Notification::success("Task added."), cx);
                } else {
                    let key = RowKey::Event {
                        account_id,
                        calendar_id: outcome.calendar_id.clone(),
                        event_id: outcome.event_id.clone(),
                        instance_id: outcome.event_id.clone(),
                    };
                    match day {
                        Some(day) => self.reveal_event(key, day, window, cx),
                        None => self.selected = Some(key),
                    }
                }
            }
            Err(error) => match asker {
                Some(card) => {
                    let why = error.to_string();
                    card.update(cx, |card, cx| card.answered(Some(why), cx));
                }
                None => self.notice(format!("The {what} was not created: {error}."), window, cx),
            },
        }
    }

    fn expand_composer(&mut self, expand: Expand, window: &mut Window, cx: &mut Context<Self>) {
        match expand {
            Expand::Event { draft, calendar } => {
                if !self.editor_is_free(window, cx) {
                    return;
                }
                self.composer_origin = None;
                self.close_overlay(window, cx);
                self.new_event_from(*draft, calendar, window, cx);
            }
            Expand::Task { title, due } => {
                self.composer_origin = None;
                self.close_overlay(window, cx);
                self.set_tasks_open(true, window, cx);
                self.tasks.update(cx, |panel, cx| {
                    panel
                        .add_title
                        .update(cx, |input, cx| input.set_value(title, window, cx));
                    panel.add_due.update(cx, |input, cx| {
                        input.set_value(
                            due.map(crate::entry::format_date).unwrap_or_default(),
                            window,
                            cx,
                        )
                    });
                    panel
                        .add_title
                        .update(cx, |input, cx| input.focus(window, cx));
                });
            }
        }
    }
}
