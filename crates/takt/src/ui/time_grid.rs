//! The day and week views: day headers, an all-day strip, and hour-by-hour
//! columns that scroll.

use std::ops::Range;

use chrono::{Datelike as _, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, Weekday};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::entry::format_time;
use crate::grid::{DAY_MINUTES, GridDay, TimeGrid, TimedBlock, TimedTask};
use crate::ui::editing::{Drag, DragMode, EventRef, Preview};
use crate::ui::event_menu::Slot;
use crate::ui::glass;
use crate::ui::grid_common::{
    BAR_HEIGHT, GridState, bar_element, bar_glow, chip_id, date_id, menu_on_press, record_area,
    select_on_click, title_text,
};
use crate::ui::task_chips::{self, TaskDays};
use crate::ui::theme::{RADIUS_LG, RADIUS_SM, TextStyles as _, Tokens, tokens};
use crate::ui::time_lane;

/// Height of the strip at a block's bottom edge that resizes it.
const RESIZE_HANDLE: f32 = 6.;

/// The hour height the thresholds for an event's lines of text are for.
const USUAL_HOUR: f32 = 52.;
/// An event is drawn at least this tall, so its title can be read.
const MIN_BLOCK: f32 = 13.;
/// Width of one column of hour labels.
const GUTTER_WIDTH: f32 = 56.;
/// Height of the row of weekdays and day numbers.
pub const HEADER_HEIGHT: f32 = 40.;
/// The all-day strip scrolls past this many lanes.
const STRIP_LANES: f32 = 5.;
/// How far an event is moved in for each one it lies on.
const STACK_INDENT: f32 = 12.;
/// Deeper stacks than this stop moving in, so the top one keeps some width.
const MAX_INDENTS: usize = 5;

/// Where a minute of the day is, with hours `hour` pixels tall.
fn y_of(minutes: u32, hour: f32) -> f32 {
    minutes as f32 / 60. * hour
}

/// The days shown, one to a column.
fn dates(grid: &TimeGrid) -> Vec<NaiveDate> {
    grid.days.iter().map(|day| day.date).collect()
}

/// Height of all the lanes of all-day events. There is room for one even when
/// it is empty: the zones are named beside it.
fn lanes_height(grid: &TimeGrid) -> f32 {
    grid.lanes.max(1) as f32 * BAR_HEIGHT + 4.
}

/// Height of [`day_heads`]. It is drawn as a cached view, which cannot be
/// measured.
pub fn day_heads_height(grid: &TimeGrid, tasks: &TaskDays, compare: bool) -> f32 {
    let line = 1.;
    HEADER_HEIGHT
        + if compare {
            time_lane::CAPTIONS_HEIGHT
        } else {
            0.
        }
        + lanes_height(grid).min(STRIP_LANES * BAR_HEIGHT + 4.)
        + task_chips::strip_height(tasks, &dates(grid))
        + line
}

/// What stays in place above the hours: the days, their all-day events and
/// their tasks.
pub fn day_heads(grid: &TimeGrid, tasks: &TaskDays, state: &GridState, cx: &App) -> AnyElement {
    let t = tokens(cx);
    let columns = grid.days.len();
    let gutter_width = px(gutter_width(grid));
    let week = columns > 1;

    let zone_labels = h_flex()
        .w(gutter_width)
        .flex_none()
        .items_end()
        .pb(px(6.))
        .micro()
        .text_color(t.text_tertiary)
        .when_some(grid.secondary.as_ref(), |row, zone| {
            row.child(gutter_cell().child(short_zone(&zone.label)))
        })
        .child(gutter_cell().child(short_zone(&grid.zone_label)));

    let header = h_flex().w_full().flex_none().children(
        grid.days
            .iter()
            .map(|day| day_header(day.date, week, state, &t)),
    );
    // In the compare view, which half of a day is which. Days too narrow for
    // the words go without: the filled blocks are the tracked ones.
    let named = columns == 1 || !state.narrow_days;
    let captions = state
        .tracked
        .filter(|tracked| tracked.compare)
        .map(|_| time_lane::captions(columns, named, &t));

    // Tasks sit under the all-day events, in a row of their own.
    let dates = dates(grid);
    let task_row = task_chips::strip(&dates, tasks, state, cx);
    let lanes_height = lanes_height(grid);
    let strip = div()
        .relative()
        .w_full()
        .flex_none()
        .child(
            h_flex()
                .absolute()
                .size_full()
                .child(weekend_tint(grid, px(0.), &t))
                .child(grid_lines(columns, 0..0, 0., &t)),
        )
        .child(
            div()
                .id("all-day")
                .w_full()
                .max_h(px(STRIP_LANES * BAR_HEIGHT + 4.))
                .overflow_y_scroll()
                .child(
                    div()
                        .relative()
                        .w_full()
                        .h(px(lanes_height))
                        .on_children_prepainted(glass::note(
                            glass::Part::DayHeads,
                            grid.bars.iter().map(bar_glow).collect(),
                        ))
                        .children(grid.bars.iter().map(|bar| {
                            let row_day = grid.days.first().map_or(state.anchor, |d| d.date);
                            bar_element(
                                bar,
                                columns,
                                bar.lane as f32 * BAR_HEIGHT + 2.,
                                row_day,
                                state,
                                cx,
                            )
                        })),
                )
                .test_support(),
        )
        // Outside the scrolled lanes, so it is the strip as drawn.
        .child(record_area(state.day_area));

    h_flex()
        .size_full()
        .items_stretch()
        .border_b_1()
        .border_color(t.border)
        .child(zone_labels)
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(header)
                .children(captions)
                .child(strip)
                .children(task_row.map(|row| {
                    div()
                        .relative()
                        .w_full()
                        .child(
                            h_flex()
                                .absolute()
                                .size_full()
                                .child(weekend_tint(grid, px(0.), &t))
                                .child(grid_lines(columns, 0..0, 0., &t)),
                        )
                        .child(row)
                })),
        )
        .into_any_element()
}

/// The hours, which scroll. `now` is today's column and the minute of the day,
/// when today is shown. `height` is the most that can be on screen: the scroll
/// handle only knows the last frame, which a window that just grew has outdone.
pub fn render(
    grid: &TimeGrid,
    scroll: &ScrollHandle,
    height: f32,
    now: Option<(NaiveDate, u32)>,
    state: &GridState,
    cx: &App,
) -> AnyElement {
    let t = tokens(cx);
    let columns = grid.days.len();
    let gutter_width = px(gutter_width(grid));
    let dates = dates(grid);
    let hour_height = state.hour;
    let y_of = |minutes| y_of(minutes, hour_height);

    let seen = minutes_in_view(-f32::from(scroll.offset().y), height, hour_height);
    // The current time is named in the gutter, in place of an hour too near.
    let now = now.filter(|(date, _)| dates.contains(date));
    let now_y = now.map(|(_, minute)| y_of(minute.min(DAY_MINUTES)));
    let hours = |labels: &[String]| -> Vec<GutterLabel> {
        labels
            .iter()
            .enumerate()
            .skip(1)
            .map(|(hour, label)| (hour as f32 * hour_height, label))
            .filter(|(y, _)| now_y.is_none_or(|now| (now - y).abs() > 14.))
            .filter(|(y, _)| (y_of(seen.start)..y_of(seen.end)).contains(y))
            .map(|(y, label)| GutterLabel {
                y,
                text: SharedString::from(label),
                color: t.text_tertiary,
                weight: FontWeight::NORMAL,
            })
            .collect()
    };
    let now_label = now.zip(now_y).and_then(|((_, minute), y)| {
        let time = NaiveTime::from_num_seconds_from_midnight_opt(minute * 60, 0)?;
        Some(GutterLabel {
            y,
            text: format_time(time, state.use_24h).into(),
            color: t.danger_text,
            weight: FontWeight::MEDIUM,
        })
    });
    let mut own_hours = hours(&grid.hours);
    own_hours.extend(now_label);

    let body = div()
        .id("time-grid")
        .relative()
        .size_full()
        .overflow_y_scroll()
        .track_scroll(scroll)
        .child(
            h_flex()
                .w_full()
                .h(px(24. * hour_height))
                .items_start()
                // Inside what scrolls, so it hears the wheel first.
                .on_scroll_wheel({
                    let this = state.this.clone();
                    move |event, window, cx| {
                        if !event.modifiers.secondary() {
                            return;
                        }
                        cx.stop_propagation();
                        let up = f32::from(event.delta.pixel_delta(window.line_height()).y);
                        if up != 0. {
                            let _ = this.update(cx, |view, cx| {
                                view.zoom(Some(up > 0.), Some(event.position), cx)
                            });
                        }
                    }
                })
                .when_some(grid.secondary.as_ref(), |row, zone| {
                    row.child(gutter(hours(&zone.hours)))
                })
                .child(gutter(own_hours))
                .child(
                    h_flex()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .items_start()
                        .child(grid_lines(columns, 1..24, hour_height, &t))
                        .children(grid.days.iter().map(|day| {
                            let minute = now.filter(|(date, _)| *date == day.date).map(|(_, m)| m);
                            day_column(day, minute, &seen, state, cx)
                        }))
                        .child(record_area(state.time_area)),
                ),
        )
        .test_support();

    div()
        .relative()
        .size_full()
        // The tint stays put while the hours scroll over it.
        .child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(gutter_width)
                .right_0()
                .child(weekend_tint(grid, px(RADIUS_LG - 1.), &t)),
        )
        .child(body)
        .into_any_element()
}

/// The minutes of the day on screen when the grid is scrolled down by `top`,
/// and an hour around them. Scrolling draws the grid again, so what is out of
/// view does not have to be there. The grid may have been told to scroll past
/// its end, where it stops by itself when it is laid out.
fn minutes_in_view(top: f32, height: f32, hour: f32) -> Range<u32> {
    let top = top.clamp(0., (24. * hour - height).max(0.));
    let minute = |y: f32| (y / hour * 60.).clamp(0., DAY_MINUTES as f32) as u32;
    minute(top - hour)..minute(top + height + hour)
}

/// A small label at the right of the gutter, centred on `y`.
struct GutterLabel {
    y: f32,
    text: SharedString,
    color: Hsla,
    weight: FontWeight,
}

/// One zone's hours, painted like the lines instead of an element each.
fn gutter(labels: Vec<GutterLabel>) -> impl IntoElement {
    div()
        .micro()
        .w(px(GUTTER_WIDTH))
        .h_full()
        .flex_none()
        .child(
            canvas(
                |_, _, _| (),
                move |area, _, window, cx| {
                    let style = window.text_style();
                    let size = style.font_size.to_pixels(window.rem_size());
                    let line_height = window.line_height();
                    for label in labels {
                        let run = TextRun {
                            color: label.color,
                            font: Font {
                                weight: label.weight,
                                ..style.font()
                            },
                            ..style.to_run(label.text.len())
                        };
                        let line = window
                            .text_system()
                            .shape_line(label.text, size, &[run], None);
                        let origin = point(
                            area.right() - px(8.) - line.width(),
                            area.top() + px(label.y) - line_height / 2.,
                        );
                        // A label that cannot be painted is only missing.
                        let _ = line.paint(origin, line_height, TextAlign::Left, None, window, cx);
                    }
                },
            )
            .size_full(),
        )
}

/// Width of the hour labels, of one zone or two.
pub fn gutter_width(grid: &TimeGrid) -> f32 {
    GUTTER_WIDTH * if grid.secondary.is_some() { 2. } else { 1. }
}

fn gutter_cell() -> Div {
    div()
        .w(px(GUTTER_WIDTH))
        .flex_none()
        .pr(px(8.))
        .text_right()
}

/// "GMT+5:30" does not fit the gutter; "+5:30" does.
fn short_zone(label: &str) -> String {
    match label.strip_prefix("GMT") {
        Some(offset) if !offset.is_empty() => offset.to_owned(),
        _ => label.to_owned(),
    }
}

/// Where column `column` of `columns` starts in `area`, on a whole pixel.
fn column_edge(area: Bounds<Pixels>, column: usize, columns: usize) -> Pixels {
    let part = column as f32 / columns.max(1) as f32;
    (area.left() + area.size.width * part).round()
}

/// The weekend's tint behind the day columns. `corner` rounds the bottom right
/// of the last column, for a tint that ends where the calendar's surface does:
/// GPUI clips to rectangles only.
fn weekend_tint(grid: &TimeGrid, corner: Pixels, t: &Tokens) -> impl IntoElement {
    let weekend: Vec<bool> = grid
        .days
        .iter()
        .map(|day| matches!(day.date.weekday(), Weekday::Sat | Weekday::Sun))
        .collect();
    let tint = t.bg_weekend;
    canvas(
        |_, _, _| (),
        move |area, _, window, _| {
            for (column, _) in weekend.iter().enumerate().filter(|(_, weekend)| **weekend) {
                let bounds = Bounds::from_corners(
                    point(column_edge(area, column, weekend.len()), area.top()),
                    point(column_edge(area, column + 1, weekend.len()), area.bottom()),
                );
                let last = column + 1 == weekend.len();
                window.paint_quad(fill(bounds, tint).corner_radii(Corners {
                    bottom_right: if last { corner } else { px(0.) },
                    ..Default::default()
                }));
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// The lines between days, and between `hours` when they are given. Painted,
/// not elements: 24 hours in 7 days would be 168 of them on every scroll step.
fn grid_lines(columns: usize, hours: Range<u32>, hour_height: f32, t: &Tokens) -> impl IntoElement {
    let line = t.border_subtle;
    canvas(
        |_, _, _| (),
        move |area, _, window, _| {
            let mut paint = |left: Pixels, top: Pixels, right: Pixels, bottom: Pixels| {
                let bounds = Bounds::from_corners(point(left, top), point(right, bottom));
                window.paint_quad(fill(bounds, line));
            };
            for hour in hours {
                let y = area.top() + px(hour as f32 * hour_height);
                paint(area.left(), y - px(1.), area.right(), y);
            }
            for column in 0..columns {
                let x = column_edge(area, column, columns);
                paint(x, area.top(), x + px(1.), area.bottom());
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// The weekday and day number over a column. In a week it opens that day.
fn day_header(date: NaiveDate, week: bool, state: &GridState, t: &Tokens) -> AnyElement {
    let today = date == state.today;
    let hover = t.bg_hover;
    let number = div()
        .size(px(24.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .body_strong()
        .text_color(t.text)
        .when(week && date == state.anchor, |d| d.bg(t.bg_selected))
        .when(week, |d| d.hover(move |s| s.bg(hover)))
        .when(state.drop_day() == Some(date), |d| d.bg(t.accent_subtle))
        .when(today, |d| d.bg(t.accent).text_color(t.on_accent))
        .child(date.day().to_string());
    let this = state.this.clone();
    h_flex()
        .id(date_id("head", date))
        .flex_1()
        .min_w_0()
        .h(px(HEADER_HEIGHT))
        .gap(px(if week && state.tight_days { 2. } else { 6. }))
        .items_center()
        .justify_center()
        .when(week, |d| d.cursor_pointer())
        .on_click(move |_, window, cx| {
            let _ = this.update(cx, |view, cx| {
                if week {
                    view.open_day(date, window, cx)
                }
            });
        })
        .child(
            div()
                .body()
                .text_color(if today {
                    t.accent_text
                } else {
                    t.text_tertiary
                })
                .child(if week && state.tight_days {
                    date.format("%a").to_string()[..1].to_owned()
                } else {
                    date.format("%a").to_string()
                }),
        )
        .child(number)
        .test_support()
        .into_any_element()
}

/// Where a drag would put the event, drawn on the part of it that is on `date`.
fn ghost(drag: &Drag, date: NaiveDate, state: &GridState, t: &Tokens) -> Option<AnyElement> {
    let Preview::Timed { start, end } = drag.preview else {
        return None;
    };
    let day_start = date.and_time(NaiveTime::MIN);
    let day_end = day_start + TimeDelta::days(1);
    if !drag.moved || end <= day_start || start >= day_end {
        return None;
    }
    let minute = |t: NaiveDateTime| (t.clamp(day_start, day_end) - day_start).num_minutes() as u32;
    let top = minute(start).min(DAY_MINUTES - 15);
    let bottom = minute(end).max(top + 15);
    let (fill, edge, ink): (Hsla, Hsla, Hsla) = match &drag.event {
        Some(event) => {
            let tint = t.event(event.color);
            (
                rgb(tint.fill).into(),
                rgb(tint.bar).into(),
                rgb(tint.text).into(),
            )
        }
        None => (t.accent_subtle, t.accent, t.accent_text),
    };
    let title = drag
        .event
        .as_ref()
        .map_or_else(|| "New event".to_owned(), |event| event.title.clone());
    Some(
        div()
            .absolute()
            .top(px(y_of(top, state.hour)))
            .h(px(y_of(bottom - top, state.hour)))
            .left_0()
            .w_full()
            .pr(px(3.))
            .child(
                v_flex()
                    .size_full()
                    .pl(px(12.))
                    .pr_1()
                    .py(px(2.))
                    .rounded(px(RADIUS_SM))
                    .border_1()
                    .border_color(edge)
                    .bg(fill)
                    .shadow_md()
                    .text_color(ink)
                    .caption_medium()
                    .overflow_hidden()
                    .child(div().truncate().child(title))
                    .child(div().micro().truncate().child(format!(
                        "{}–{}",
                        format_time(start.time(), state.use_24h),
                        format_time(end.time(), state.use_24h)
                    ))),
            )
            .into_any_element(),
    )
}

/// One day's events and, on today, the current-time line under them. A drag
/// on its empty part draws a new event; a double click makes an hour-long one.
fn day_column(
    day: &GridDay,
    now: Option<u32>,
    seen: &Range<u32>,
    state: &GridState,
    cx: &App,
) -> AnyElement {
    let t = &tokens(cx);
    let (this, menu) = (state.this.clone(), state.this.clone());
    let date = day.date;
    let is_selected = |block: &&TimedBlock| state.selected == Some(&block.chip.key);
    // One layer per level, the lowest first, so what lies on top is drawn on
    // top. The selected event comes last, in front of whatever covered it.
    // Tracked time leaves room at the right for itself.
    let inset = state
        .tracked
        .map_or_else(|| px(0.).into(), |tracked| tracked.plan_inset(date));
    let layer = |level: usize| {
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(level.min(MAX_INDENTS) as f32 * STACK_INDENT))
            .right(inset)
    };
    let in_view = |block: &&TimedBlock| block.top < seen.end && block.bottom > seen.start;
    let blocks = day.blocks.iter().map(|b| b.slot.level);
    let levels = blocks.chain(day.tasks.iter().map(|task| task.slot.level));
    let levels = levels.max().map_or(0, |level| level + 1);
    div()
        .relative()
        .flex_1()
        .min_w_0()
        .h_full()
        .on_mouse_down(MouseButton::Left, move |press, window, cx| {
            let _ = this.update(cx, |view, cx| {
                view.press(
                    None,
                    DragMode::Create,
                    press.position,
                    press.click_count,
                    window,
                    cx,
                )
            });
        })
        .on_mouse_down(MouseButton::Right, move |press, window, cx| {
            // The grid would take the focus from the menu.
            cx.stop_propagation();
            let _ = menu.update(cx, |view, cx| {
                view.open_slot_menu(Slot::Pointer, press.position, window, cx)
            });
        })
        .children(named_hours(date, state.hour))
        .children(
            state
                .planner
                .as_ref()
                .map(|paint| crate::ui::planner_view::lights(paint, date, state, t))
                .into_iter()
                .flatten(),
        )
        .when_some(now, |column, minute| {
            column.child(
                div()
                    .absolute()
                    .top(px(y_of(minute.min(DAY_MINUTES), state.hour) - 1.))
                    .left_0()
                    .w_full()
                    .h(px(2.))
                    .bg(t.danger)
                    .child(
                        div()
                            .absolute()
                            .left(px(-4.))
                            .top(px(-3.))
                            .size(px(8.))
                            .rounded_full()
                            .bg(t.danger),
                    ),
            )
        })
        .children((0..levels).map(|level| {
            let blocks: Vec<&TimedBlock> = day
                .blocks
                .iter()
                .filter(|block| block.slot.level == level && !is_selected(block))
                .filter(in_view)
                .collect();
            layer(level)
                .on_children_prepainted(glass::note(
                    glass::Part::Grid,
                    blocks.iter().map(|block| block_glow(block)).collect(),
                ))
                .children(
                    blocks
                        .into_iter()
                        .map(|block| block_element(block, date, state, t)),
                )
                // After the events, whose glow is noted by their order.
                .children(
                    day.tasks
                        .iter()
                        .filter(|task| task.slot.level == level)
                        .filter(|task| task.top < seen.end && task.bottom > seen.start)
                        .map(|task| task_element(task, date, state, cx)),
                )
        }))
        .children(day.blocks.iter().filter(is_selected).map(|block| {
            layer(block.slot.level)
                .on_children_prepainted(glass::note(glass::Part::Grid, vec![block_glow(block)]))
                .child(block_element(block, date, state, t))
        }))
        .children(state.drag.and_then(|drag| ghost(drag, date, state, t)))
        .children(time_lane::column_layers(date, seen, state, t))
        .children(
            state
                .planner
                .as_ref()
                .map(|paint| crate::ui::planner_view::ghosts(paint, date, state, t))
                .into_iter()
                .flatten(),
        )
        .into_any_element()
}

/// Tests press and drag on hours by name. The app only paints them.
#[cfg(test)]
fn named_hours(date: NaiveDate, hour_height: f32) -> Vec<AnyElement> {
    (0..24)
        .map(|hour| {
            div()
                .id(SharedString::from(format!("slot-{date}-{hour:02}")))
                .absolute()
                .top(px(y_of(hour * 60, hour_height)))
                .left_0()
                .w_full()
                .h(px(hour_height))
                .test_support()
                .into_any_element()
        })
        .collect()
}

#[cfg(not(test))]
fn named_hours(_: NaiveDate, _: f32) -> Option<AnyElement> {
    None
}

/// The colour an event gives to glass over it: its calendar's, when it is
/// filled.
fn block_glow(block: &TimedBlock) -> Option<u32> {
    let filled = !(block.chip.declined || block.chip.unanswered);
    filled.then_some(block.chip.color)
}

/// A task on the hours. It has no end to drag, and is no taller than a task
/// above them however far the hours are zoomed in.
fn task_element(task: &TimedTask, day: NaiveDate, state: &GridState, cx: &App) -> AnyElement {
    let columns = task.slot.columns.max(1) as f32;
    let height = y_of(task.bottom - task.top, state.hour).clamp(MIN_BLOCK, BAR_HEIGHT - 2.);
    div()
        .absolute()
        .top(px(y_of(task.top, state.hour)))
        .h(px(height))
        .left(relative(task.slot.column as f32 / columns))
        .w(relative(task.slot.span as f32 / columns))
        .pl(px(1.))
        .pr(px(3.))
        .child(task_chips::timed(task, day, height, state, cx))
        .into_any_element()
}

fn block_element(block: &TimedBlock, day: NaiveDate, state: &GridState, t: &Tokens) -> AnyElement {
    let chip = &block.chip;
    let selected = state.selected == Some(&chip.key);
    let tint = state.tint(chip, t);
    let bar: Hsla = rgb(tint.bar).into();
    let outlined = chip.declined || chip.unanswered;
    let columns = block.slot.columns.max(1) as f32;
    let minutes = block.bottom - block.top;
    let title = title_text(chip);
    let height = y_of(minutes, state.hour).max(MIN_BLOCK);
    let inner = v_flex()
        .relative()
        .size_full()
        .pl(px(11.))
        .pr_1()
        .rounded(px(RADIUS_SM))
        .border_1()
        // The surface's colour, so stacked events have an edge between them.
        .border_color(if selected || outlined {
            bar
        } else {
            t.bg_surface
        })
        .bg(if outlined {
            t.bg_surface
        } else {
            rgb(tint.fill).into()
        })
        .text_color(if chip.declined {
            t.text_tertiary
        } else {
            rgb(tint.text).into()
        })
        .when(chip.declined, |d| d.line_through())
        .when(selected, |d| d.shadow_md())
        .overflow_hidden()
        .caption_medium()
        .child(
            div()
                .absolute()
                .left(px(2.))
                .top(px(2.))
                .bottom(px(2.))
                .w(px(3.))
                .rounded_full()
                .bg(bar),
        );
    // Lines of text by the room there is, measured in the usual hours.
    let as_usual = |minutes: u32| (minutes as f32 * state.hour / USUAL_HOUR) as u32;
    let inner = if as_usual(minutes) < 45 {
        // Room for one line: the title, then the start.
        inner.justify_center().child(
            div()
                .truncate()
                .when(height < 16., |d| d.micro().line_height(px(height - 2.)))
                .child(format!("{title}, {}", chip.start_label)),
        )
    } else {
        // Only lines that are not half under the next event.
        let room = as_usual(if selected { minutes } else { block.clear });
        inner
            .pt(px(2.))
            .child(div().truncate().child(title))
            .when(room >= 45, |inner| {
                inner.child(
                    v_flex()
                        .micro()
                        .font_weight(FontWeight::NORMAL)
                        .child(div().truncate().child(chip.time_label.clone()))
                        .when(room >= 75, |d| {
                            d.when_some(chip.location.clone(), |d, location| {
                                let place = crate::calls::place(&location).to_owned();
                                d.child(div().truncate().child(place))
                            })
                            .when_some(chip.account_badge.clone(), |d, badge| {
                                d.child(div().truncate().child(badge))
                            })
                        }),
                )
            })
    };
    // A series takt could not expand cannot be changed from here.
    let event = EventRef::of_chip(chip).filter(|_| !chip.warning);
    let press = |mode: DragMode| {
        let (this, event) = (state.this.clone(), event.clone());
        move |press: &MouseDownEvent, window: &mut Window, cx: &mut App| {
            if let Some(event) = event.clone() {
                let _ = this.update(cx, |view, cx| {
                    view.press(
                        Some(event),
                        mode,
                        press.position,
                        press.click_count,
                        window,
                        cx,
                    )
                });
            }
        }
    };
    div()
        .id(chip_id("block", chip, day))
        .absolute()
        .top(px(y_of(block.top, state.hour)))
        .h(px(height))
        .left(relative(block.slot.column as f32 / columns))
        .w(relative(block.slot.span as f32 / columns))
        .pl(px(1.))
        .pr(px(3.))
        .cursor_pointer()
        // A click belongs to the event in front only.
        .block_mouse_except_scroll()
        .when(state.is_dragged(chip), |d| d.opacity(0.4))
        .on_mouse_down(MouseButton::Left, press(DragMode::Move))
        .on_mouse_down(MouseButton::Right, menu_on_press(&state.this, chip))
        .on_click(select_on_click(&state.this, chip))
        .child(inner)
        .child(
            div()
                .id(chip_id("resize", chip, day))
                .absolute()
                .bottom_0()
                .left_0()
                .w_full()
                .h(px(RESIZE_HANDLE))
                .cursor_row_resize()
                .on_mouse_down(MouseButton::Left, press(DragMode::Resize))
                .test_support(),
        )
        .test_support()
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{DAY_MINUTES, minutes_in_view};

    const HOUR_HEIGHT: f32 = 52.;

    #[test]
    fn only_the_hours_near_the_screen_are_drawn() {
        // Ten hours tall, from 08:00, and an hour on both sides.
        let (top, height) = (8. * HOUR_HEIGHT, 10. * HOUR_HEIGHT);
        assert_eq!(minutes_in_view(top, height, HOUR_HEIGHT), 7 * 60..19 * 60);
        // At the ends of the day there is nothing further to draw.
        assert_eq!(minutes_in_view(0., height, HOUR_HEIGHT), 0..11 * 60);
        assert_eq!(
            minutes_in_view(14. * HOUR_HEIGHT, height, HOUR_HEIGHT),
            13 * 60..DAY_MINUTES
        );
        // Told to begin at 22:00, the grid stops at the end of the day.
        assert_eq!(
            minutes_in_view(22. * HOUR_HEIGHT, height, HOUR_HEIGHT),
            13 * 60..DAY_MINUTES
        );
        // A window taller than the day shows all of it.
        assert_eq!(
            minutes_in_view(5. * HOUR_HEIGHT, 30. * HOUR_HEIGHT, HOUR_HEIGHT),
            0..DAY_MINUTES
        );
    }
}
