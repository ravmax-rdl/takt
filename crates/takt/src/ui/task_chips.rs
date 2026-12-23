//! Dated tasks on the day, week and month grids: a task chip with a checkbox
//! that completes it, drawn differently from an event's bar.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::tasks::TaskChip;
use crate::ui::controls::task_check;
use crate::ui::grid_common::{BAR_HEIGHT, GridState, date_id};
use crate::ui::main_view::MainView;
use crate::ui::theme::{RADIUS_SM, TextStyles as _, tokens};

pub type TaskDays = BTreeMap<NaiveDate, Vec<TaskChip>>;

/// Chips a day column of the all-day strip shows before "+N more".
const STRIP_CAP: usize = 3;

fn chip_name(prefix: &str, chip: &TaskChip, day: NaiveDate) -> ElementId {
    ElementId::from(SharedString::from(format!(
        "{prefix}-{}-{}-{}-{day}",
        chip.task.account_id, chip.task.list_id, chip.task.task_id
    )))
}

/// One task: a checkbox and the title. Overdue ones are in the warning
/// colour, completed ones struck through. Clicking the title opens its
/// details.
fn chip(chip: &TaskChip, day: NaiveDate, state: &GridState, cx: &App) -> AnyElement {
    let t = tokens(cx);
    let (complete, open, carry) = (state.this.clone(), state.this.clone(), state.this.clone());
    let (task, open_task, carried) = (chip.task.clone(), chip.clone(), chip.task.clone());
    let done = chip.done;
    h_flex()
        .id(chip_name("task", chip, day))
        .w_full()
        .h(px(BAR_HEIGHT - 2.))
        .mb(px(2.))
        .px(px(5.))
        .gap(px(6.))
        .items_center()
        .rounded(px(RADIUS_SM))
        .caption_medium()
        .overflow_hidden()
        .occlude()
        .cursor_pointer()
        .hover(|s| s.bg(t.bg_hover))
        .when(!done, |d| {
            // A press may become a drag to the hours.
            d.on_mouse_down(MouseButton::Left, move |press, _, cx| {
                let _ = carry.update(cx, |view: &mut MainView, cx| {
                    view.begin_carry(carried.clone(), press.position, cx)
                });
            })
        })
        .on_click(move |_, window, cx| {
            let _ = open.update(cx, |view: &mut MainView, cx| {
                view.open_task_chip(&open_task, day, window, cx)
            });
        })
        .child(
            task_check(chip_name("task-check", chip, day), done, chip.overdue, cx)
                .size(px(14.))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    let task = task.clone();
                    let _ = complete.update(cx, |view: &mut MainView, cx| {
                        view.complete_task(task, !done, cx)
                    });
                })
                .test_support(),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .when(chip.done, |d| d.line_through().text_color(t.text_tertiary))
                .when(chip.overdue, |d| d.text_color(t.danger))
                .child(chip.title.clone()),
        )
        .test_support()
        .into_any_element()
}

/// Lines the task row of the all-day strip needs.
pub fn strip_lines(tasks: &TaskDays, days: &[NaiveDate]) -> usize {
    days.iter()
        .filter_map(|d| tasks.get(d))
        .map(|chips| {
            if chips.len() > STRIP_CAP {
                STRIP_CAP + 1
            } else {
                chips.len()
            }
        })
        .max()
        .unwrap_or(0)
}

/// Height of the task row of the all-day strip: nothing without tasks.
pub fn strip_height(tasks: &TaskDays, days: &[NaiveDate]) -> f32 {
    match strip_lines(tasks, days) {
        0 => 0.,
        lines => lines as f32 * BAR_HEIGHT + 2.,
    }
}

/// The tasks of each day, in a row of day columns under the all-day events.
pub fn strip(
    days: &[NaiveDate],
    tasks: &TaskDays,
    state: &GridState,
    cx: &App,
) -> Option<AnyElement> {
    let height = strip_height(tasks, days);
    if height == 0. {
        return None;
    }
    let t = tokens(cx);
    Some(
        h_flex()
            .id("task-strip")
            .w_full()
            .h(px(height))
            .children(days.iter().map(|day| {
                let chips = tasks.get(day).map(Vec::as_slice).unwrap_or_default();
                let more = chips.len().saturating_sub(STRIP_CAP);
                let open = state.this.clone();
                let date = *day;
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .px(px(2.))
                    .children(
                        chips
                            .iter()
                            .take(if more > 0 { STRIP_CAP } else { chips.len() })
                            .map(|c| chip(c, date, state, cx)),
                    )
                    .when(more > 0, |column| {
                        column.child(
                            div()
                                .id(date_id("task-more", date))
                                .h(px(BAR_HEIGHT))
                                .px_1()
                                .caption_medium()
                                .text_color(t.text_tertiary)
                                .cursor_pointer()
                                .on_click(move |_, window, cx| {
                                    let _ = open.update(cx, |view: &mut MainView, cx| {
                                        view.open_day(date, window, cx)
                                    });
                                })
                                .child(format!("+{more} more tasks"))
                                .test_support(),
                        )
                    })
            }))
            .test_support()
            .into_any_element(),
    )
}

/// One day's task line in a month cell: the first open task, and how many
/// more there are.
pub fn month_lane(
    date: NaiveDate,
    tasks: &TaskDays,
    state: &GridState,
    cx: &App,
) -> Option<AnyElement> {
    let chips = tasks.get(&date)?;
    let first = chips.first()?;
    let more = chips.len() - 1;
    let t = tokens(cx);
    let open = state.this.clone();
    Some(
        h_flex()
            .gap_1()
            .items_center()
            .px(px(2.))
            .child(div().flex_1().min_w_0().child(chip(first, date, state, cx)))
            .when(more > 0, |row| {
                row.child(
                    div()
                        .id(date_id("task-more", date))
                        .flex_none()
                        .caption_medium()
                        .text_color(t.text_tertiary)
                        .cursor_pointer()
                        .on_click(move |_, window, cx| {
                            let _ = open.update(cx, |view: &mut MainView, cx| {
                                view.open_day(date, window, cx)
                            });
                        })
                        .child(format!("+{more}"))
                        .test_support(),
                )
            })
            .into_any_element(),
    )
}
