//! The month view: one row per week, events as bars and lines of text.

use chrono::{Datelike as _, NaiveDate, Weekday};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::grid::{MonthGrid, MonthWeek};
use crate::layout::{BarSpan, fit_lanes};
use crate::ui::event_menu::Slot;
use crate::ui::glass;
use crate::ui::grid_common::{BAR_HEIGHT, GridState, bar_element, bar_glow, date_id, record_area};
use crate::ui::task_chips::{self, TaskDays};
use crate::ui::theme::{TextStyles as _, tokens};

/// Height of the weekday names above the grid.
const WEEKDAYS_HEIGHT: f32 = 28.;
/// Height of the day number at the top of a cell.
const DAY_LABEL_HEIGHT: f32 = 32.;

/// How many bar lanes fit in each week row of a month drawn `height` tall.
pub fn lanes_that_fit(height: f32, weeks: usize) -> usize {
    let row = (height - WEEKDAYS_HEIGHT) / weeks.max(1) as f32;
    ((row - DAY_LABEL_HEIGHT) / BAR_HEIGHT).floor().max(0.) as usize
}

/// `height` is the room the whole view has, used to decide how many events
/// a cell shows before "+N more".
pub fn render(
    month: &MonthGrid,
    tasks: &TaskDays,
    height: f32,
    state: &GridState,
    cx: &App,
) -> AnyElement {
    let t = tokens(cx);
    let cap = lanes_that_fit(height, month.weeks.len());
    let weekdays = h_flex()
        .w_full()
        .h(px(WEEKDAYS_HEIGHT))
        .flex_none()
        .children(
            month
                .weeks
                .first()
                .into_iter()
                .flat_map(|week| &week.days)
                .map(|date| {
                    div()
                        .flex_1()
                        .pl(px(11.))
                        .caption()
                        .line_height(px(WEEKDAYS_HEIGHT))
                        .text_color(t.text_tertiary)
                        .child(date.format("%a").to_string())
                }),
        );
    v_flex()
        .size_full()
        .child(weekdays)
        .child(
            v_flex()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .children(
                    month
                        .weeks
                        .iter()
                        .map(|week| week_row(week, tasks, cap, state, cx)),
                )
                .child(record_area(state.day_area)),
        )
        .into_any_element()
}

fn week_row(
    week: &MonthWeek,
    tasks: &TaskDays,
    cap: usize,
    state: &GridState,
    cx: &App,
) -> AnyElement {
    let t = tokens(cx);
    let row_day = week.days.first().copied().unwrap_or(state.anchor);
    let columns = week.days.len().max(1);
    let spans: Vec<(BarSpan, usize)> = week
        .bars
        .iter()
        .map(|bar| {
            (
                BarSpan {
                    first: bar.first,
                    len: bar.len,
                },
                bar.lane,
            )
        })
        .collect();
    // A row with tasks gives its last lane to them.
    let has_tasks = week.days.iter().any(|d| tasks.contains_key(d));
    let cap = if has_tasks {
        cap.saturating_sub(1)
    } else {
        cap
    };
    let (shown, more) = fit_lanes(&spans, columns, cap);
    let glows: Vec<_> = week
        .bars
        .iter()
        .zip(&shown)
        .filter(|(_, shown)| **shown)
        .map(|(bar, _)| bar_glow(bar))
        .collect();
    let more_top = DAY_LABEL_HEIGHT + cap.saturating_sub(1) as f32 * BAR_HEIGHT;

    div()
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .border_t_1()
        .border_color(t.border_subtle)
        .overflow_hidden()
        .child(
            h_flex()
                .size_full()
                .children(week.days.iter().map(|date| day_cell(*date, state, cx))),
        )
        // The cells come before the bars.
        .on_children_prepainted(glass::note(
            glass::Part::Grid,
            std::iter::once(None).chain(glows).collect(),
        ))
        .children(
            week.bars
                .iter()
                .zip(shown)
                .filter(|(_, shown)| *shown)
                .map(|(bar, _)| {
                    let top = DAY_LABEL_HEIGHT + bar.lane as f32 * BAR_HEIGHT;
                    bar_element(bar, columns, top, row_day, state, cx)
                }),
        )
        .children(week.days.iter().enumerate().filter_map(|(column, date)| {
            let lane = task_chips::month_lane(*date, tasks, state, cx)?;
            Some(
                div()
                    .absolute()
                    .bottom_0()
                    .left(relative(column as f32 / columns as f32))
                    .w(relative(1. / columns as f32))
                    .child(lane),
            )
        }))
        .children(
            week.days
                .iter()
                .zip(more)
                .enumerate()
                .filter(|(_, (_, more))| *more > 0)
                .map(|(column, (date, more))| {
                    let this = state.this.clone();
                    let date = *date;
                    div()
                        .id(date_id("more", date))
                        .absolute()
                        .top(px(more_top))
                        .left(relative(column as f32 / columns as f32))
                        .w(relative(1. / columns as f32))
                        .h(px(BAR_HEIGHT))
                        .px_2()
                        .occlude()
                        .cursor_pointer()
                        .caption_medium()
                        .line_height(px(BAR_HEIGHT))
                        .text_color(t.text_tertiary)
                        .hover(|s| s.text_color(t.text))
                        .on_click(move |_, window, cx| {
                            let _ = this.update(cx, |view, cx| view.open_day(date, window, cx));
                        })
                        .child(format!("+{more} more"))
                        .test_support()
                }),
        )
        .into_any_element()
}

/// A day's cell: click to select the day, click its number to open it.
fn day_cell(date: NaiveDate, state: &GridState, cx: &App) -> AnyElement {
    let t = tokens(cx);
    let today = date == state.today;
    let in_month = date.month() == state.anchor.month() && date.year() == state.anchor.year();
    let weekend = matches!(date.weekday(), Weekday::Sat | Weekday::Sun);
    let hover = if today { t.accent_hover } else { t.bg_selected };
    let (select, open, press) = (state.this.clone(), state.this.clone(), state.this.clone());
    let menu = state.this.clone();
    let label = if date.day() == 1 {
        date.format("%-d %b").to_string()
    } else {
        date.day().to_string()
    };
    div()
        .id(date_id("day", date))
        .flex_1()
        .min_w_0()
        .h_full()
        .border_l_1()
        .border_color(t.border_subtle)
        .when(weekend || !in_month, |d| d.bg(t.bg_weekend))
        .when(date == state.anchor, |d| d.bg(t.bg_hover))
        .when(state.drop_day() == Some(date), |d| d.bg(t.accent_subtle))
        // A double click on the empty part of a day starts an all-day event.
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            let _ = press.update(cx, |view, cx| {
                view.press_day(date, event.click_count, window, cx)
            });
        })
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            // The grid would take the focus from the menu.
            cx.stop_propagation();
            let _ = menu.update(cx, |view, cx| {
                view.open_slot_menu(Slot::Day(date), event.position, window, cx)
            });
        })
        .on_click(move |_, window, cx| {
            let _ = select.update(cx, |view, cx| view.go_to(date, window, cx));
        })
        .child(
            h_flex()
                .h(px(DAY_LABEL_HEIGHT))
                .w_full()
                .px(px(5.))
                .items_center()
                .child(
                    div()
                        .id(date_id("num", date))
                        .h(px(24.))
                        .min_w(px(24.))
                        .px(px(6.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .occlude()
                        .cursor_pointer()
                        .caption_medium()
                        .text_color(if in_month {
                            t.text_secondary
                        } else {
                            t.text_tertiary.opacity(0.7)
                        })
                        .when(today, |d| d.bg(t.accent).text_color(t.on_accent))
                        .hover(move |s| s.bg(hover))
                        .on_click(move |_, window, cx| {
                            let _ = open.update(cx, |view, cx| view.open_day(date, window, cx));
                        })
                        .child(label)
                        .test_support(),
                ),
        )
        .test_support()
        .into_any_element()
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that brings in GPUI's `test` macro, which shadows `#[test]`.
    use super::lanes_that_fit;

    #[test]
    fn taller_months_show_more_lanes() {
        // 28 for the weekday names, then per row 32 for the day number and 24 a lane.
        assert_eq!(lanes_that_fit(28. + 5. * (32. + 3. * 24.), 5), 3);
        assert_eq!(lanes_that_fit(28. + 6. * (32. + 3. * 24.) - 6., 6), 2);
        assert_eq!(lanes_that_fit(100., 6), 0);
        assert_eq!(lanes_that_fit(600., 0), 22);
    }
}
