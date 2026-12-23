//! The day and week views: day headers, an all-day strip, and hour-by-hour
//! columns that scroll.

use chrono::{Datelike as _, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta, Weekday};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::entry::format_time;
use crate::grid::{DAY_MINUTES, GridDay, TimeGrid, TimedBlock};
use crate::ui::editing::{Drag, DragMode, EventRef, Preview};
use crate::ui::grid_common::{
    BAR_HEIGHT, GridState, bar_element, chip_id, date_id, record_area, select_on_click, title_text,
};
use crate::ui::task_chips::{self, TaskDays};
use crate::ui::theme::{RADIUS_SM, TextStyles as _, Tokens, event_tint, tokens};

/// Height of the strip at a block's bottom edge that resizes it.
const RESIZE_HANDLE: f32 = 6.;

/// Height of one hour.
pub const HOUR_HEIGHT: f32 = 52.;
/// Width of one column of hour labels.
const GUTTER_WIDTH: f32 = 56.;
/// Height of the row of weekdays and day numbers.
const HEADER_HEIGHT: f32 = 44.;
/// The all-day strip scrolls past this many lanes.
const STRIP_LANES: f32 = 5.;

fn y_of(minutes: u32) -> f32 {
    minutes as f32 / 60. * HOUR_HEIGHT
}

/// `now` is today's column and the minute of the day, when today is shown.
pub fn render(
    grid: &TimeGrid,
    tasks: &TaskDays,
    scroll: &ScrollHandle,
    now: Option<(NaiveDate, u32)>,
    state: &GridState,
    cx: &App,
) -> AnyElement {
    let t = tokens(cx);
    let columns = grid.days.len();
    let gutters = 1 + usize::from(grid.secondary.is_some());
    let gutter_width = px(GUTTER_WIDTH * gutters as f32);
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

    // Tasks sit under the all-day events, in a row of their own.
    let dates: Vec<NaiveDate> = grid.days.iter().map(|day| day.date).collect();
    let task_row = task_chips::strip(&dates, tasks, state, cx);
    // Room for one lane even when it is empty: the zones are named beside it.
    let strip_height = grid.lanes.max(1) as f32 * BAR_HEIGHT + 4.;
    let strip = div()
        .relative()
        .w_full()
        .flex_none()
        .child(
            h_flex()
                .absolute()
                .size_full()
                .children(grid.days.iter().map(|day| column(day.date, &t))),
        )
        .child(
            div()
                .id("all-day")
                .w_full()
                .max_h(px(STRIP_LANES * BAR_HEIGHT + 4.))
                .overflow_y_scroll()
                .child(div().relative().w_full().h(px(strip_height)).children(
                    grid.bars.iter().map(|bar| {
                        let row_day = grid.days.first().map_or(state.anchor, |d| d.date);
                        bar_element(
                            bar,
                            columns,
                            bar.lane as f32 * BAR_HEIGHT + 2.,
                            row_day,
                            state,
                            cx,
                        )
                    }),
                )),
        )
        // Outside the scrolled lanes, so it is the strip as drawn.
        .child(record_area(state.day_area));

    let top = h_flex()
        .w_full()
        .flex_none()
        .items_stretch()
        .border_b_1()
        .border_color(t.border)
        .child(zone_labels)
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(header)
                .child(strip)
                .children(task_row.map(|row| {
                    div()
                        .relative()
                        .w_full()
                        .child(
                            h_flex()
                                .absolute()
                                .size_full()
                                .children(grid.days.iter().map(|day| column(day.date, &t))),
                        )
                        .child(row)
                })),
        );

    let hours = |labels: &[String]| {
        div()
            .relative()
            .w(px(GUTTER_WIDTH))
            .h_full()
            .flex_none()
            .children(labels.iter().enumerate().skip(1).map(|(hour, label)| {
                div()
                    .absolute()
                    .top(px(hour as f32 * HOUR_HEIGHT - 7.))
                    .right(px(8.))
                    .micro()
                    .font_weight(FontWeight::NORMAL)
                    .text_color(t.text_tertiary)
                    .child(label.clone())
            }))
    };

    let body = div()
        .id("time-grid")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .track_scroll(scroll)
        .child(
            h_flex()
                .w_full()
                .h(px(24. * HOUR_HEIGHT))
                .items_start()
                .when_some(grid.secondary.as_ref(), |row, zone| {
                    row.child(hours(&zone.hours))
                })
                .child(hours(&grid.hours))
                .child(
                    h_flex()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .items_start()
                        .children(grid.days.iter().map(|day| {
                            let minute = now.filter(|(date, _)| *date == day.date).map(|(_, m)| m);
                            day_column(day, minute, state, &t)
                        }))
                        .child(record_area(state.time_area)),
                ),
        );

    v_flex()
        .size_full()
        .child(top)
        .child(body)
        .into_any_element()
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

/// The empty column of one day: its left edge, and a tint at the weekend.
fn column(date: NaiveDate, t: &Tokens) -> Div {
    let weekend = matches!(date.weekday(), Weekday::Sat | Weekday::Sun);
    v_flex()
        .relative()
        .flex_1()
        .min_w_0()
        .h_full()
        .border_l_1()
        .border_color(t.border_subtle)
        .when(weekend, |d| d.bg(t.bg_weekend))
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
        .gap(px(6.))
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
                .child(date.format("%a").to_string()),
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
            let tint = event_tint(event.color, t.dark);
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
            .top(px(y_of(top)))
            .h(px(y_of(bottom - top)))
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

/// One day's hour lines, events and, on today, the current-time line. A drag
/// on its empty part draws a new event; a double click makes an hour-long one.
fn day_column(day: &GridDay, now: Option<u32>, state: &GridState, t: &Tokens) -> AnyElement {
    let this = state.this.clone();
    let date = day.date;
    column(date, t)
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
        .children((0..24).map(|hour| {
            div()
                .id(SharedString::from(format!("slot-{date}-{hour:02}")))
                .h(px(HOUR_HEIGHT))
                .flex_none()
                .border_b_1()
                .border_color(t.border_subtle)
                .test_support()
        }))
        .children(
            day.blocks
                .iter()
                .map(|block| block_element(block, day.date, state, t)),
        )
        .children(state.drag.and_then(|drag| ghost(drag, date, state, t)))
        .when_some(now, |column, minute| {
            column.child(
                div()
                    .absolute()
                    .top(px(y_of(minute.min(DAY_MINUTES)) - 1.))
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
        .into_any_element()
}

fn block_element(block: &TimedBlock, day: NaiveDate, state: &GridState, t: &Tokens) -> AnyElement {
    let chip = &block.chip;
    let selected = state.selected == Some(&chip.key);
    let tint = event_tint(chip.color, t.dark);
    let bar: Hsla = rgb(tint.bar).into();
    let outlined = chip.declined || chip.unanswered;
    let columns = block.slot.columns.max(1) as f32;
    let minutes = block.bottom - block.top;
    let title = title_text(chip);
    let inner = v_flex()
        .relative()
        .size_full()
        .pl(px(11.))
        .pr_1()
        .rounded(px(RADIUS_SM))
        .border_1()
        .border_color(if selected || outlined {
            bar
        } else {
            transparent_black()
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
        .when(selected, |d| d.shadow_sm())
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
    let inner = if minutes < 45 {
        // Room for one line: the title, then the start.
        inner.justify_center().child(
            div()
                .truncate()
                .child(format!("{title}, {}", chip.start_label)),
        )
    } else {
        inner.pt(px(2.)).child(div().truncate().child(title)).child(
            v_flex()
                .micro()
                .font_weight(FontWeight::NORMAL)
                .child(div().truncate().child(chip.time_label.clone()))
                .when(minutes >= 75, |d| {
                    d.when_some(chip.location.clone(), |d, location| {
                        d.child(div().truncate().child(location))
                    })
                    .when_some(chip.account_badge.clone(), |d, badge| {
                        d.child(div().truncate().child(badge))
                    })
                }),
        )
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
        .top(px(y_of(block.top)))
        .h(px(y_of(minutes)))
        .left(relative(block.slot.column as f32 / columns))
        .w(relative(block.slot.span as f32 / columns))
        .pl(px(1.))
        .pr(px(3.))
        .pb(px(1.))
        .cursor_pointer()
        .when(state.is_dragged(chip), |d| d.opacity(0.4))
        .on_mouse_down(MouseButton::Left, press(DragMode::Move))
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
