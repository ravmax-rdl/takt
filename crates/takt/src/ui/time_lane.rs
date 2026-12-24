//! Tracked time on the day and week views: a slim lane at the right edge of
//! each day, or, in the compare view, blocks of their own beside the plan.

use std::collections::HashMap;
use std::ops::Range;

use chrono::{NaiveDate, Utc};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use takt_time::{Entry, columns, day_start, pieces_on};

use crate::clock;
use crate::entry::{format_minutes, format_time};
use crate::ui::color::contrast;
use crate::ui::grid_common::GridState;
use crate::ui::main_view::MainView;
use crate::ui::theme::{RADIUS_SM, TextStyles as _, Tokens};
use crate::ui::time_drag::EntryMode;

/// How wide the lane is drawn, and how much room it takes at the day's edge.
const LANE: f32 = 6.;
const LANE_ROOM: f32 = 10.;
/// The share of a day's width the plan has in the compare view.
pub const PLAN_SHARE: f32 = 0.6;
/// Height of the row that names the two halves of a day.
pub const CAPTIONS_HEIGHT: f32 = 16.;
/// A block is drawn at least this tall, so a short one can still be seen.
const MIN_BLOCK: f32 = 6.;
/// The strip at a block's bottom edge that resizes it.
const RESIZE_HANDLE: f32 = 6.;

/// One tracked block on one day.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackedBlock {
    pub id: i64,
    pub title: String,
    pub color: u32,
    /// Wall-clock minutes from midnight.
    pub start: u32,
    pub end: u32,
    pub column: usize,
    pub columns: usize,
    pub running: bool,
    pub selected: bool,
    /// "09:02–10:15", and how long the whole entry is.
    pub times: String,
    pub length: String,
}

impl TrackedBlock {
    fn tip(&self) -> String {
        let title = if self.title.is_empty() {
            "(No title)"
        } else {
            &self.title
        };
        format!("{title} · {} · {}", self.times, self.length)
    }
}

/// The tracked blocks of the days on screen.
#[derive(Debug, Clone, Default)]
pub struct TrackedLayer {
    /// The compare view: two columns to a day.
    pub compare: bool,
    pub days: HashMap<NaiveDate, Vec<TrackedBlock>>,
}

impl TrackedLayer {
    fn of(&self, date: NaiveDate) -> &[TrackedBlock] {
        self.days.get(&date).map_or(&[], Vec::as_slice)
    }

    /// How much of the right of `date`'s column the plan leaves free.
    pub fn plan_inset(&self, date: NaiveDate) -> Length {
        if self.compare {
            relative(1. - PLAN_SHARE).into()
        } else if self.of(date).is_empty() {
            px(0.).into()
        } else {
            px(LANE_ROOM).into()
        }
    }
}

impl MainView {
    /// What the hours draw of tracked time, for the days of the snapshot.
    /// A block being dragged is drawn where it would go.
    pub(super) fn tracked_layer(&mut self, cx: &mut Context<Self>) -> TrackedLayer {
        let model = self.model.read(cx);
        let (tz, use_24h) = (model.tz, model.snapshot.use_24h);
        let Some((from, to)) = model.snapshot.range else {
            return TrackedLayer::default();
        };
        let dates: Vec<NaiveDate> = model.snapshot.grid.days.iter().map(|d| d.date).collect();
        let (from, to) = (day_start(from, tz), day_start(to, tz));
        self.time
            .tracker
            .update(cx, |tracker, _| tracker.show_range(from, to));

        let now = clock::now();
        let mut entries: Vec<Entry> = self.time.tracker.read(cx).entries.clone();
        if let Some(drag) = &self.time.drag {
            match drag.id {
                Some(id) => {
                    if let (Some(entry), Some((start, end))) = (
                        entries.iter_mut().find(|e| e.id == id),
                        drag.preview_instants(tz),
                    ) {
                        entry.start = start;
                        entry.end = Some(end);
                    }
                }
                None => {
                    if let (true, Some((start, end))) = (drag.moved, drag.preview_instants(tz)) {
                        entries.push(Entry {
                            id: -1,
                            title: String::new(),
                            start,
                            end: Some(end),
                            account_id: None,
                            calendar_id: None,
                            color: None,
                            from: takt_time::Origin::Free,
                            added: None,
                            note: String::new(),
                        });
                    }
                }
            }
        }
        let compare = self.time.compare;
        let clock = |t: chrono::DateTime<Utc>| format_time(t.with_timezone(&tz).time(), use_24h);
        let mut days = HashMap::new();
        for date in dates {
            let pieces = pieces_on(&entries, date, tz, now);
            if pieces.is_empty() {
                continue;
            }
            let spans: Vec<(u32, u32)> = pieces
                .iter()
                .map(|p| (p.start, p.end.max(p.start + 1)))
                .collect();
            let slots = if compare {
                columns(&spans)
            } else {
                vec![(0, 1); spans.len()]
            };
            let blocks = pieces
                .iter()
                .zip(slots)
                .filter_map(|(piece, (column, columns))| {
                    let entry = entries.iter().find(|e| e.id == piece.entry)?;
                    let seconds = entry.length(now).num_seconds();
                    Some(TrackedBlock {
                        id: entry.id,
                        title: entry.title.clone(),
                        color: self.entry_color(entry, cx),
                        start: piece.start,
                        end: piece.end,
                        column,
                        columns,
                        running: entry.is_running(),
                        selected: self.time.selected == Some(entry.id),
                        times: format!(
                            "{}–{}",
                            clock(entry.start),
                            entry.end.map_or_else(|| "now".to_owned(), clock)
                        ),
                        length: format_minutes((seconds + 30) / 60),
                    })
                })
                .collect();
            days.insert(date, blocks);
        }
        TrackedLayer { compare, days }
    }
}

/// "Plan" and "Tracked" over each day of the compare view, when `named`.
pub fn captions(columns: usize, named: bool, t: &Tokens) -> Div {
    let caption = |text: &'static str, share: f32| {
        div()
            .h_full()
            .w(relative(share))
            .px(px(5.))
            .flex()
            .items_center()
            .micro()
            .text_color(t.text_tertiary)
            .when(named, |d| d.child(text))
    };
    h_flex()
        .w_full()
        .h(px(CAPTIONS_HEIGHT))
        .flex_none()
        .children((0..columns).map(|_| {
            h_flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .child(caption("Plan", PLAN_SHARE))
                .child(caption("Tracked", 1. - PLAN_SHARE))
        }))
}

fn y_of(minutes: u32, hour: f32) -> f32 {
    minutes as f32 / 60. * hour
}

/// A block's id, unique per day it is drawn on.
fn block_id(prefix: &str, block: &TrackedBlock, date: NaiveDate) -> ElementId {
    ElementId::from(SharedString::from(format!("{prefix}-{}-{date}", block.id)))
}

/// What a day column draws besides the plan: the lane, or the compare
/// view's second half.
pub fn column_layers(
    date: NaiveDate,
    seen: &Range<u32>,
    state: &GridState,
    t: &Tokens,
) -> Vec<AnyElement> {
    let Some(layer) = state.tracked else {
        return Vec::new();
    };
    let blocks: Vec<&TrackedBlock> = layer
        .of(date)
        .iter()
        .filter(|b| b.start < seen.end && b.end > seen.start)
        .collect();
    if !layer.compare {
        return blocks
            .into_iter()
            .map(|block| lane(block, date, state, t))
            .collect();
    }
    vec![compare_half(&blocks, date, state, t)]
}

/// The lane: a line in the calendar's colour, as long as the time it holds.
fn lane(block: &TrackedBlock, date: NaiveDate, state: &GridState, t: &Tokens) -> AnyElement {
    let top = y_of(block.start, state.hour);
    let height = (y_of(block.end, state.hour) - top).max(MIN_BLOCK);
    let (this, id) = (state.this.clone(), block.id);
    let (press, open) = (state.this.clone(), id);
    let tip = block.tip();
    div()
        .id(block_id("lane", block, date))
        .absolute()
        .top(px(top))
        .h(px(height))
        .right(px(0.))
        .w(px(LANE_ROOM))
        .cursor_pointer()
        .block_mouse_except_scroll()
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        // The press is this block's: not the start of an event drawn.
        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
            let _ = press.update(cx, |view, _| view.claim_press());
        })
        .on_click(move |_, window, cx| {
            let _ = this.update(cx, |view, cx| view.open_entry_card(open, window, cx));
        })
        .child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .right(px(2.))
                .w(px(LANE))
                .rounded_full()
                .bg(rgb(t.event(block.color).bar)),
        )
        .test_support()
        .into_any_element()
}

/// The text colour that reads on a solid block.
fn ink(fill: u32) -> Hsla {
    if contrast(fill, 0xffffff) >= contrast(fill, 0x000000) {
        white()
    } else {
        black()
    }
}

/// The right part of a day in the compare view: its blocks, over a part that
/// takes a press to draw a new one.
fn compare_half(
    blocks: &[&TrackedBlock],
    date: NaiveDate,
    state: &GridState,
    t: &Tokens,
) -> AnyElement {
    let draw = state.this.clone();
    div()
        .id(ElementId::from(SharedString::from(format!(
            "tracked-area-{date}"
        ))))
        .absolute()
        .top_0()
        .bottom_0()
        .left(relative(PLAN_SHARE))
        .right_0()
        // The line between plan and reality.
        .border_l_1()
        .border_color(t.border)
        .on_mouse_down(MouseButton::Left, move |press, window, cx| {
            let _ = draw.update(cx, |view, cx| {
                view.press_entry(
                    None,
                    EntryMode::Create,
                    press.position,
                    press.click_count,
                    window,
                    cx,
                )
            });
        })
        .on_mouse_down(MouseButton::Right, |_, _, cx| {
            // The plan's menu is about events, and this is not one.
            cx.stop_propagation();
        })
        .children(
            blocks
                .iter()
                .map(|block| compare_block(block, date, state, t)),
        )
        .test_support()
        .into_any_element()
}

fn compare_block(
    block: &TrackedBlock,
    date: NaiveDate,
    state: &GridState,
    t: &Tokens,
) -> AnyElement {
    let top = y_of(block.start, state.hour);
    let height = (y_of(block.end, state.hour) - top).max(MIN_BLOCK * 2.);
    let columns = block.columns.max(1) as f32;
    let bar = t.event(block.color).bar;
    let ink = ink(bar);
    let title = if block.title.is_empty() {
        "(No title)".to_owned()
    } else {
        block.title.clone()
    };
    let (this, select, menu) = (state.this.clone(), state.this.clone(), state.this.clone());
    let (id, running, tip) = (block.id, block.running, block.tip());
    let inner = v_flex()
        .size_full()
        .px(px(5.))
        .py(px(1.))
        .rounded(px(RADIUS_SM))
        .border_1()
        .border_color(if block.selected {
            t.text
        } else {
            rgb(bar).into()
        })
        .bg(rgb(bar))
        .text_color(ink)
        .overflow_hidden()
        .caption_medium()
        // A block too short for a line is only a mark; its tooltip says more.
        .when(height >= 18., |inner| {
            inner.child(div().truncate().child(if height < 30. {
                format!("{title}, {}", block.length)
            } else {
                title
            }))
        })
        .when(height >= 30., |inner| {
            inner.child(
                div()
                    .micro()
                    .font_weight(FontWeight::NORMAL)
                    .truncate()
                    .child(format!("{} · {}", block.length, block.times)),
            )
        });
    let press = move |mode: EntryMode| {
        let this = this.clone();
        move |press: &MouseDownEvent, window: &mut Window, cx: &mut App| {
            let _ = this.update(cx, |view, cx| {
                view.press_entry(
                    Some(id),
                    mode,
                    press.position,
                    press.click_count,
                    window,
                    cx,
                )
            });
        }
    };
    div()
        .id(block_id("tracked", block, date))
        .absolute()
        .top(px(top))
        .h(px(height))
        .left(relative(block.column as f32 / columns))
        .w(relative(1. / columns))
        .px(px(2.))
        .cursor_pointer()
        .block_mouse_except_scroll()
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .on_mouse_down(MouseButton::Left, press(EntryMode::Move))
        .on_mouse_down(MouseButton::Right, move |_, window, cx| {
            cx.stop_propagation();
            let _ = menu.update(cx, |view, cx| view.open_entry_card(id, window, cx));
        })
        .on_click(move |_, _, cx| {
            let _ = select.update(cx, |view, cx| view.select_entry(id, cx));
        })
        .child(inner)
        // A timer that runs has no end to pull.
        .when(!running, |block| {
            block.child(
                div()
                    .id(SharedString::from(format!("tracked-resize-{id}-{date}")))
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .w_full()
                    .h(px(RESIZE_HANDLE))
                    .cursor_row_resize()
                    .on_mouse_down(MouseButton::Left, press(EntryMode::Resize))
                    .test_support(),
            )
        })
        .test_support()
        .into_any_element()
}
