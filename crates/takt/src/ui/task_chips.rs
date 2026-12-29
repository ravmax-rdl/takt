//! Dated tasks on the day, week and month grids: a task chip with a checkbox
//! that completes it, drawn differently from an event's bar. One with a time
//! of day is on the hours; the others are in a row above them.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::entry::format_time;
use crate::grid::TimedTask;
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
/// details. On the hours it is `height` tall, and has an edge and a ground of
/// its own. A `tight` one has room for its title only.
fn chip(
    chip: &TaskChip,
    day: NaiveDate,
    height: Option<f32>,
    tight: bool,
    state: &GridState,
    cx: &App,
) -> AnyElement {
    let t = tokens(cx);
    let title = match chip.time {
        Some(time) if !tight => format!("{}, {}", chip.title, format_time(time, state.use_24h)),
        _ => chip.title.clone(),
    };
    let (complete, open, carry) = (state.this.clone(), state.this.clone(), state.this.clone());
    let (task, open_task, carried) = (chip.task.clone(), chip.clone(), chip.task.clone());
    let done = chip.done;
    h_flex()
        .id(chip_name("task", chip, day))
        .w_full()
        .px(px(if tight { 3. } else { 5. }))
        .gap(px(6.))
        .items_center()
        .rounded(px(RADIUS_SM))
        .caption_medium()
        .overflow_hidden()
        .cursor_pointer()
        .map(|d| match height {
            None => d
                .h(px(BAR_HEIGHT - 2.))
                .mb(px(2.))
                .occlude()
                .hover(|s| s.bg(t.bg_hover)),
            // The hours still scroll under the pointer.
            Some(height) => d
                .h(px(height))
                .block_mouse_except_scroll()
                .when(height < 16., |d| d.micro().line_height(px(height - 2.)))
                .border_1()
                .border_color(t.border_strong)
                .bg(t.bg_surface)
                .hover(|s| s.border_color(t.accent)),
        })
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
        .when(!tight, |d| {
            d.child(
                task_check(chip_name("task-check", chip, day), done, chip.overdue, cx)
                    .size(px(height.map_or(14., |height| (height - 4.).min(14.))))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let task = task.clone();
                        let _ = complete.update(cx, |view: &mut MainView, cx| {
                            view.complete_task(task, !done, cx)
                        });
                    })
                    .test_support(),
            )
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                // An ellipsis would take the room of two letters.
                .map(|d| match tight {
                    true => d.overflow_hidden().whitespace_nowrap(),
                    false => d.truncate(),
                })
                .when(chip.done, |d| d.line_through().text_color(t.text_tertiary))
                .when(chip.overdue, |d| d.text_color(t.danger))
                .child(title),
        )
        .test_support()
        .into_any_element()
}

/// A task on the hours, `height` tall.
pub fn timed(
    task: &TimedTask,
    day: NaiveDate,
    height: f32,
    state: &GridState,
    cx: &App,
) -> AnyElement {
    // Beside an event in a narrow day the checkbox would be all there is.
    let tight = state.narrow_days && task.slot.span < task.slot.columns;
    chip(&task.chip, day, Some(height), tight, state, cx)
}

/// The tasks of `day` that go above the hours.
fn all_day(tasks: &TaskDays, day: NaiveDate) -> Vec<&TaskChip> {
    let chips = tasks.get(&day).into_iter().flatten();
    chips.filter(|chip| chip.time.is_none()).collect()
}

/// Lines the task row of the all-day strip needs.
pub fn strip_lines(tasks: &TaskDays, days: &[NaiveDate]) -> usize {
    days.iter()
        .map(|day| all_day(tasks, *day).len().min(STRIP_CAP + 1))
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
                let chips = all_day(tasks, *day);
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
                            .map(|c| chip(c, date, None, false, state, cx)),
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
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(chip(first, date, None, false, state, cx)),
            )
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
