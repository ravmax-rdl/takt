//! What is on now and what is next: the pill in the title bar, the card under
//! it (today at a glance), and joining a call.
//!
//! The data is read from the cache in the background on the 15-second tick,
//! once a minute, and when the view reads again, so the pill and card work for
//! days the calendar is not showing. They are drawn from it with the clock at
//! the time of drawing, so no timer of their own is needed.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::calls::{Call, find_call};
use crate::clock;
use crate::keys::{
    JoinCall, OpenUpNext, UP_NEXT_CONTEXT, UpNextClose, UpNextNext, UpNextOpen, UpNextPrevious,
};
use crate::next_up::{self, Glance, GlanceRow, Phase, UpNextData, Upcoming};
use crate::ui::controls::{BAR_HEIGHT, button, floating_card, primary_button};
use crate::ui::editing::EventRef;
use crate::ui::main_view::MainView;
use crate::ui::theme::{RADIUS_MD, RADIUS_PILL, TextStyles as _, Tokens, tokens};

const CARD_WIDTH: f32 = 380.;
/// The card's tallest height; longer days scroll.
const CARD_MAX_HEIGHT: f32 = 460.;
/// Hovering the pill this long opens the card, so a pointer passing over the
/// bar does not.
const HOVER_OPEN: Duration = Duration::from_millis(200);
/// A pointer that left the pill and the card this long ago closes the card.
const HOVER_CLOSE: Duration = Duration::from_millis(260);
/// The data is read at least this often, in 15-second ticks.
const READ_EVERY_TICKS: u8 = 4;
/// The pill needs at least this much room in the bar, or it is left out.
const MIN_PILL_ROOM: f32 = 150.;
/// The widest the pill grows.
const MAX_PILL_WIDTH: f32 = 340.;

/// Where the card is and what is picked in it.
struct Card {
    /// Opened by `I`: it holds the keyboard and stays until closed. Opened by
    /// the pointer, it closes when the pointer leaves.
    pinned: bool,
    /// The row picked, an index into the glance's rows.
    selected: Option<usize>,
}

pub(super) struct UpNext {
    data: UpNextData,
    loaded: bool,
    generation: u64,
    ticks: u8,
    reading: Option<Task<()>>,
    /// Where the pill was last drawn: the card opens under it.
    pill_area: Rc<Cell<Option<Bounds<Pixels>>>>,
    card: Option<Card>,
    focus: FocusHandle,
    over_pill: bool,
    over_card: bool,
    /// The wait before the pointer opens or closes the card.
    hover: Option<Task<()>>,
    /// The last thing told in a notification, for tests.
    said: Option<String>,
}

impl UpNext {
    pub fn new(cx: &mut Context<MainView>) -> Self {
        Self {
            data: UpNextData::default(),
            loaded: false,
            generation: 0,
            ticks: 0,
            reading: None,
            pill_area: Rc::default(),
            card: None,
            focus: cx.focus_handle(),
            over_pill: false,
            over_card: false,
            hover: None,
            said: None,
        }
    }
}

/// Opens a link in the browser. Tests record it instead.
fn open_link(url: &str, cx: &mut App) {
    #[cfg(test)]
    OPENED.with_borrow_mut(|opened| opened.push(url.to_owned()));
    cx.open_url(url);
}

#[cfg(test)]
thread_local! {
    pub(super) static OPENED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

impl MainView {
    /// Reads the events again, in the background. A newer read replaces an
    /// older one that is still running.
    pub(super) fn refresh_up_next(&mut self, cx: &mut Context<Self>) {
        let model = self.model.read(cx);
        let (db, tz) = (model.db().to_path_buf(), model.tz);
        self.up_next.generation += 1;
        let generation = self.up_next.generation;
        let read = cx.background_spawn(async move { next_up::read(&db, clock::now(), tz) });
        self.up_next.reading = Some(cx.spawn(async move |this, cx| {
            let result = read.await;
            let _ = this.update(cx, |view, cx| {
                if view.up_next.generation != generation {
                    return;
                }
                view.up_next.reading = None;
                match result {
                    Ok(data) => {
                        view.up_next.loaded = true;
                        if view.up_next.data != data {
                            view.up_next.data = data;
                            cx.notify();
                        }
                        view.tell_the_tray(cx);
                    }
                    Err(error) => tracing::warn!(%error, "cannot read what is next"),
                }
            });
        }));
    }

    /// Called by the 15-second tick.
    pub(super) fn tick_up_next(&mut self, cx: &mut Context<Self>) {
        self.up_next.ticks = (self.up_next.ticks + 1) % READ_EVERY_TICKS;
        if self.up_next.ticks == 0 || !self.up_next.loaded {
            self.refresh_up_next(cx);
        } else {
            self.tell_the_tray(cx);
        }
    }

    /// The tray's tooltip and menu follow what is next.
    fn tell_the_tray(&self, cx: &mut Context<Self>) {
        let tz = self.model.read(cx).tz;
        let next = next_up::tray_next(&self.up_next.data, clock::now(), tz);
        crate::shell::set_next(cx, next);
    }

    pub(super) fn say(
        &mut self,
        message: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let message = message.into();
        window.push_notification(Notification::info(message.clone()), cx);
        self.up_next.said = Some(message);
        cx.notify();
    }

    pub(crate) fn open_call(&mut self, call: &Call, cx: &mut Context<Self>) {
        open_link(&call.url, cx);
    }

    pub(crate) fn copy_call_link(
        &mut self,
        call: &Call,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.write_to_clipboard(ClipboardItem::new_string(call.url.clone()));
        window.push_notification(Notification::success("Copied the link to the call."), cx);
    }

    /// `O`: the call of the selected event; without one, of the event on now
    /// or next.
    pub(super) fn on_join_call(
        &mut self,
        _: &JoinCall,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(event) = self.target_event(cx) else {
            return self.join_next_call(window, cx);
        };
        self.read_then(
            Some(&event.clone()),
            window,
            cx,
            move |view, read, window, cx| match read.raw.as_ref().and_then(find_call) {
                Some(call) => view.open_call(&call, cx),
                None => view.join_next_call_instead_of(&event, window, cx),
            },
        );
    }

    /// The selected event has no call: say so, and join the next one's.
    fn join_next_call_instead_of(
        &mut self,
        event: &EventRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match next_up::call_to_join(&self.up_next.data.events, clock::now()) {
            Some(other) => {
                let call = other.call.clone();
                let message = format!("{} has no call. Joining {}.", event.title, other.title);
                if let Some(call) = call {
                    self.open_call(&call, cx);
                }
                self.say(message, window, cx);
            }
            None => self.say(format!("{} has no call.", event.title), window, cx),
        }
    }

    /// Joins the call of the event on now, else the next one with a call.
    pub(crate) fn join_next_call(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let call = next_up::call_to_join(&self.up_next.data.events, clock::now())
            .and_then(|event| event.call.clone());
        match call {
            Some(call) => self.open_call(&call, cx),
            None => self.say("No call to join.", window, cx),
        }
    }

    /// Opens the event the pill is about, in its day, with its details.
    pub(crate) fn open_up_next_event(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tz = self.model.read(cx).tz;
        let Some(focus) = next_up::focus(&self.up_next.data.events, clock::now()) else {
            return;
        };
        let (key, date) = (focus.event.key(), focus.event.date(tz));
        self.close_glance(window, cx);
        self.reveal_event(key, date, window, cx);
    }

    // ---- The card ----

    fn glance(&self, cx: &App) -> Glance {
        let tz = self.model.read(cx).tz;
        next_up::glance(&self.up_next.data, clock::now(), tz)
    }

    pub(super) fn toggle_up_next(
        &mut self,
        _: &OpenUpNext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.up_next.card.as_ref().is_some_and(|card| card.pinned) {
            self.close_glance(window, cx);
        } else {
            self.show_up_next(window, cx);
        }
    }

    /// `I`: opens the card with the keyboard.
    pub(crate) fn show_up_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let glance = self.glance(cx);
        let first = glance.rows.iter().position(GlanceRow::is_selectable);
        self.up_next.card = Some(Card {
            pinned: true,
            selected: first,
        });
        self.up_next.hover = None;
        self.up_next.focus.focus(window, cx);
        cx.notify();
    }

    /// Closes the card and gives the keyboard back. False when it was closed.
    pub(super) fn close_glance(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let was_open = self.up_next.card.take().is_some();
        if was_open {
            self.up_next.hover = None;
            self.up_next.over_card = false;
            self.focus_view(window, cx);
            cx.notify();
        }
        was_open
    }

    fn hover_pill(&mut self, over: bool, cx: &mut Context<Self>) {
        self.up_next.over_pill = over;
        if over && self.up_next.card.is_none() {
            self.up_next.hover = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(HOVER_OPEN).await;
                let _ = this.update(cx, |view, cx| {
                    if view.up_next.over_pill && view.up_next.card.is_none() {
                        view.up_next.card = Some(Card {
                            pinned: false,
                            selected: None,
                        });
                        cx.notify();
                    }
                });
            }));
        } else if !over {
            self.close_when_left(cx);
        }
    }

    fn hover_card(&mut self, over: bool, cx: &mut Context<Self>) {
        self.up_next.over_card = over;
        if !over {
            self.close_when_left(cx);
        }
    }

    /// Closes a card the pointer opened once the pointer is on neither it nor
    /// the pill.
    fn close_when_left(&mut self, cx: &mut Context<Self>) {
        self.up_next.hover = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HOVER_CLOSE).await;
            let _ = this.update(cx, |view, cx| {
                let up = &mut view.up_next;
                if up.card.as_ref().is_some_and(|card| !card.pinned)
                    && !up.over_pill
                    && !up.over_card
                {
                    up.card = None;
                    cx.notify();
                }
            });
        }));
    }

    fn move_in_card(&mut self, delta: isize, cx: &mut Context<Self>) {
        let glance = self.glance(cx);
        let selectable: Vec<usize> = glance
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.is_selectable())
            .map(|(ix, _)| ix)
            .collect();
        let Some(card) = &mut self.up_next.card else {
            return;
        };
        if selectable.is_empty() {
            return;
        }
        let at = card
            .selected
            .and_then(|row| selectable.iter().position(|ix| *ix == row));
        let next = match at {
            Some(at) => (at as isize + delta).rem_euclid(selectable.len() as isize) as usize,
            None if delta >= 0 => 0,
            None => selectable.len() - 1,
        };
        card.selected = Some(selectable[next]);
        cx.notify();
    }

    fn selected_row(&self, cx: &App) -> Option<GlanceRow> {
        let selected = self.up_next.card.as_ref()?.selected?;
        self.glance(cx).rows.get(selected).cloned()
    }

    /// Enter in the card: the picked event in its day, or the tasks.
    fn open_card_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.selected_row(cx) {
            Some(GlanceRow::Event { event, .. }) => self.open_glance_event(&event, window, cx),
            Some(GlanceRow::Task(_)) => self.open_glance_tasks(window, cx),
            _ => {}
        }
    }

    fn open_glance_event(&mut self, event: &Upcoming, window: &mut Window, cx: &mut Context<Self>) {
        let (key, date) = (event.key(), event.date(self.model.read(cx).tz));
        self.close_glance(window, cx);
        self.reveal_event(key, date, window, cx);
    }

    fn open_glance_tasks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_glance(window, cx);
        if !self.tasks_visible() {
            self.set_tasks_open(true, window, cx);
        }
    }

    /// `O` in the card: the picked event's call, else the one `O` finds.
    fn join_from_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = match self.selected_row(cx) {
            Some(GlanceRow::Event { event, .. }) => event.call,
            _ => None,
        };
        self.close_glance(window, cx);
        match picked {
            Some(call) => self.open_call(&call, cx),
            None => self.join_next_call(window, cx),
        }
    }

    pub(super) fn render_glance(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let card = self.up_next.card.as_ref()?;
        let t = tokens(cx);
        let glance = self.glance(cx);
        let rows: Vec<AnyElement> = glance
            .rows
            .iter()
            .enumerate()
            .map(|(ix, row)| self.glance_row(ix, row, card.selected == Some(ix), &t, cx))
            .collect();
        let width = CARD_WIDTH.min(f32::from(window.viewport_size().width) - 16.);
        let body = floating_card(cx)
            .id("up-next-card")
            .key_context(UP_NEXT_CONTEXT)
            .track_focus(&self.up_next.focus)
            .on_action(cx.listener(|this, _: &UpNextClose, window, cx| {
                this.close_glance(window, cx);
            }))
            .on_action(cx.listener(|this, _: &UpNextNext, _, cx| this.move_in_card(1, cx)))
            .on_action(cx.listener(|this, _: &UpNextPrevious, _, cx| this.move_in_card(-1, cx)))
            .on_action(
                cx.listener(|this, _: &UpNextOpen, window, cx| this.open_card_row(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &JoinCall, window, cx| this.join_from_card(window, cx)),
            )
            .on_hover(cx.listener(|this, over: &bool, _, cx| this.hover_card(*over, cx)))
            .when(card.pinned, |card| {
                card.on_mouse_down_out(cx.listener(|this, _, window, cx| {
                    this.close_glance(window, cx);
                }))
            })
            .w(px(width))
            .max_h(px(CARD_MAX_HEIGHT))
            .child(
                div()
                    .flex_none()
                    .w_full()
                    .px_3()
                    .pt(px(10.))
                    .pb(px(8.))
                    .body()
                    .text_color(t.text_secondary)
                    .child(glance.head.clone()),
            )
            .when(!glance.rows.is_empty(), |card| {
                card.child(div().flex_none().w_full().h(px(1.)).bg(t.border_subtle))
                    .child(
                        div()
                            .id("up-next-rows")
                            .w_full()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(v_flex().w_full().p_1().children(rows)),
                    )
            });
        // Under the pill; with no pill drawn (no room, or nothing that matters),
        // in the middle under the bar.
        let room = window.viewport_size().width - px(width) - px(8.);
        let at = match self.up_next.pill_area.get() {
            Some(area) => point(area.left().min(room), area.bottom() + px(6.)),
            None => point(room / 2., px(BAR_HEIGHT + 6.)),
        };
        Some(
            deferred(
                anchored()
                    .position(at)
                    .snap_to_window_with_margin(px(8.))
                    .anchor(Anchor::TopLeft)
                    .child(body),
            )
            .with_priority(1)
            .into_any_element(),
        )
    }

    fn glance_row(
        &self,
        ix: usize,
        row: &GlanceRow,
        picked: bool,
        t: &Tokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        const TIME_WIDTH: f32 = 44.;
        match row {
            GlanceRow::Heading(name) => div()
                .w_full()
                .px_2()
                .pt(px(8.))
                .pb(px(2.))
                .caption_medium()
                .text_color(t.text_tertiary)
                .child(*name)
                .into_any_element(),
            GlanceRow::Free { minutes } => h_flex()
                .w_full()
                .h(px(22.))
                .px_2()
                .gap_2()
                .items_center()
                .child(div().flex_none().w(px(TIME_WIDTH)))
                .child(
                    div()
                        .flex_none()
                        .size(px(8.))
                        .flex()
                        .justify_center()
                        .child(div().w(px(1.)).h_full().bg(t.border)),
                )
                .child(
                    div()
                        .caption()
                        .text_color(t.text_tertiary)
                        .child(format!("{} free", crate::entry::format_minutes(*minutes))),
                )
                .into_any_element(),
            GlanceRow::Event {
                event,
                time,
                under_way,
            } => {
                let open = event.clone();
                let call = event.call.clone();
                h_flex()
                    .id(("glance-row", ix))
                    .w_full()
                    .h(px(30.))
                    .px_2()
                    .gap_2()
                    .items_center()
                    .rounded(px(RADIUS_MD))
                    .cursor_pointer()
                    .when(picked, |row| row.bg(t.bg_selected))
                    .hover(|style| style.bg(t.bg_hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_glance_event(&open, window, cx)
                    }))
                    .child(
                        div()
                            .flex_none()
                            .w(px(TIME_WIDTH))
                            .caption_medium()
                            .text_color(if *under_way { t.text } else { t.text_secondary })
                            .child(time.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .size(px(8.))
                            .rounded(px(3.))
                            .bg(rgb(t.event(event.color).bar)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .body()
                            .child(event.title.clone()),
                    )
                    .when_some(call, |row, call| {
                        row.child(
                            div().flex_none().occlude().child(
                                button(("glance-join", ix), "Join")
                                    .h(px(22.))
                                    .tooltip(format!("{} (O)", call.join_label()))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.close_glance(window, cx);
                                        this.open_call(&call, cx);
                                    })),
                            ),
                        )
                    })
                    .into_any_element()
            }
            GlanceRow::Task(task) => h_flex()
                .id(("glance-row", ix))
                .w_full()
                .h(px(30.))
                .px_2()
                .gap_2()
                .items_center()
                .rounded(px(RADIUS_MD))
                .cursor_pointer()
                .when(picked, |row| row.bg(t.bg_selected))
                .hover(|style| style.bg(t.bg_hover))
                .on_click(cx.listener(|this, _, window, cx| this.open_glance_tasks(window, cx)))
                .child(
                    div().flex_none().w(px(TIME_WIDTH)).child(
                        div()
                            .size(px(14.))
                            .rounded_full()
                            .border_1()
                            .border_color(t.text_tertiary),
                    ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .body()
                        .child(task.title.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .max_w(px(110.))
                        .truncate()
                        .caption()
                        .text_color(t.text_tertiary)
                        .child(match task.time {
                            Some(time) => {
                                crate::entry::format_time(time, self.up_next.data.use_24h)
                            }
                            None => task.list_title.clone(),
                        }),
                )
                .into_any_element(),
        }
    }
}

/// Whether there is an event for the pill to name.
pub(super) fn has_pill(main: &MainView) -> bool {
    next_up::focus(&main.up_next.data.events, clock::now()).is_some()
}

/// The pill and its Join button for the title bar, when something matters and
/// the bar has `room` for it.
pub(super) fn pill(
    main: &MainView,
    this: &WeakEntity<MainView>,
    room: f32,
    cx: &App,
) -> Option<AnyElement> {
    let up = &main.up_next;
    let now = clock::now();
    let focus = next_up::focus(&up.data.events, now).filter(|_| room >= MIN_PILL_ROOM);
    let Some(focus) = focus else {
        up.pill_area.set(None);
        return None;
    };
    let t = tokens(cx);
    let text = focus.text(now);
    let call = focus.joinable(now).cloned();
    let under_way = focus.phase == Phase::Now;
    let join = call.as_ref().map(|call| join_button(call, this));
    let area = up.pill_area.clone();
    let (click, hover) = (this.clone(), this.clone());
    let dot = rgb(t.event(focus.event.color).bar);
    let pill = h_flex()
        .id("up-next-pill")
        .relative()
        .min_w_0()
        .max_w(px(MAX_PILL_WIDTH))
        .h(px(24.))
        .pl(px(9.))
        .pr(px(10.))
        .gap(px(7.))
        .items_center()
        .rounded(px(RADIUS_PILL))
        .border_1()
        .cursor_pointer()
        .when(under_way, |pill| {
            pill.bg(t.bg_selected)
                .border_color(transparent_black())
                .text_color(t.text)
        })
        .when(!under_way, |pill| {
            pill.border_color(t.border).text_color(t.text_secondary)
        })
        .hover(|style| style.bg(t.bg_hover))
        .on_click(move |_, window, cx| {
            let _ = click.update(cx, |view, cx| view.open_up_next_event(window, cx));
        })
        .on_hover(move |over, _, cx| {
            let _ = hover.update(cx, |view, cx| view.hover_pill(*over, cx));
        })
        .child(
            canvas(move |bounds, _, _| area.set(Some(bounds)), |_, _, _, _| ())
                .absolute()
                .size_full(),
        )
        .child(div().flex_none().size(px(8.)).rounded(px(3.)).bg(dot))
        .child(div().min_w_0().truncate().caption_medium().child(text))
        .test_support();
    // The spare room of the bar, so what follows stays at the right edge.
    Some(
        div()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .child(
                h_flex()
                    .max_w(px(room))
                    .gap(px(6.))
                    .items_center()
                    .child(div().min_w_0().occlude().child(pill))
                    .children(join),
            )
            .into_any_element(),
    )
}

fn join_button(call: &Call, this: &WeakEntity<MainView>) -> AnyElement {
    let (this, call) = (this.clone(), call.clone());
    div()
        .flex_none()
        .occlude()
        .child(
            primary_button("join-next", "Join")
                .h(px(24.))
                .tooltip(format!("{} (O)", call.join_label()))
                .on_click(move |_, _, cx| {
                    let call = call.clone();
                    let _ = this.update(cx, |view, cx| view.open_call(&call, cx));
                }),
        )
        .into_any_element()
}

#[cfg(test)]
impl MainView {
    pub(super) fn glance_is_open(&self) -> bool {
        self.up_next.card.is_some()
    }

    pub(super) fn hover_pill_for_test(&mut self, over: bool, cx: &mut Context<Self>) {
        self.hover_pill(over, cx);
    }

    pub(super) fn hover_card_for_test(&mut self, over: bool, cx: &mut Context<Self>) {
        self.hover_card(over, cx);
    }

    pub(super) fn up_next_data(&self) -> &UpNextData {
        &self.up_next.data
    }

    pub(super) fn up_next_said(&self) -> Option<&str> {
        self.up_next.said.as_deref()
    }
}
