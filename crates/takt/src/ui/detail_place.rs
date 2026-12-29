//! Where the details card goes: right beside what it is about, so the eye does
//! not have to travel. It stays there while the calendar scrolls under it.

use chrono::NaiveDate;
use gpui_kit::*;

use crate::agenda::RowKey;
use crate::ui::controls::{BAR_HEIGHT as TITLE_BAR, SURFACE_MARGIN};
use crate::ui::detail_panel::CARD_WIDTH;
use crate::ui::grid_common::BAR_HEIGHT;
use crate::ui::look;
use crate::ui::main_view::MainView;
use crate::ui::sidebar::SIDEBAR_WIDTH;
use crate::view::ViewKind;

/// Room between the card and the event.
const GAP: f32 = 6.;
/// Room between the card and the calendar's edges.
const MARGIN: f32 = 12.;

/// The tallest the card gets in a window `height` tall.
pub(super) fn max_height(height: Pixels) -> Pixels {
    height - px(TITLE_BAR + SURFACE_MARGIN + 2. * MARGIN)
}

/// Columns `first..first + len` of `columns` in `area`, from `top` down.
fn cells(
    area: Bounds<Pixels>,
    columns: usize,
    (first, len): (usize, usize),
    top: Pixels,
    height: Pixels,
) -> Bounds<Pixels> {
    let width = area.size.width / columns.max(1) as f32;
    Bounds::new(
        point(area.left() + width * first as f32, top),
        size(width * len as f32, height),
    )
}

/// The card's corner and which one it is: at the right of `event` if there is
/// room before `right`, else at its left, else nowhere.
fn beside(event: Bounds<Pixels>, left: Pixels, right: Pixels) -> Option<(Point<Pixels>, Anchor)> {
    let needed = px(CARD_WIDTH + GAP + MARGIN);
    if right - event.right() >= needed {
        Some((point(event.right() + px(GAP), event.top()), Anchor::TopLeft))
    } else if event.left() - left >= needed {
        Some((point(event.left() - px(GAP), event.top()), Anchor::TopRight))
    } else {
        None
    }
}

impl MainView {
    /// Where the event or task `key` is drawn in the grid on screen.
    pub(super) fn drawn_at(&self, key: &RowKey, cx: &App) -> Option<Bounds<Pixels>> {
        let snapshot = &self.model().read(cx).snapshot;
        let lane = px(BAR_HEIGHT);
        match snapshot.view {
            ViewKind::Agenda => None,
            ViewKind::Day | ViewKind::Week => {
                let grid = &snapshot.grid;
                let columns = grid.days.len();
                let hour = look::hour_height(cx);
                let y = |minutes: u32| px(minutes as f32 / 60. * hour);
                let block = grid.days.iter().enumerate().find_map(|(column, day)| {
                    let block = day.blocks.iter().find(|block| block.chip.key == *key);
                    let task = day.tasks.iter().find(|task| task.chip.task.key() == *key);
                    let (from, to) = block
                        .map(|block| (block.top, block.bottom))
                        .or(task.map(|task| (task.top, task.bottom)))?;
                    let area = self.time_area.get()?;
                    let (top, height) = (area.top() + y(from), y(to - from));
                    Some(cells(area, columns, (column, 1), top, height))
                });
                if let Some(block) = block {
                    // An event scrolled half away is as good as its rest.
                    let top = block.top().max(self.grid_scroll.bounds().top());
                    return Some(Bounds::from_corners(
                        point(block.left(), top),
                        block.bottom_right(),
                    ));
                }
                let strip = self.day_area.get()?;
                if let Some(bar) = grid.bars.iter().find(|bar| bar.chip.key == *key) {
                    let top = strip.top() + lane * bar.lane as f32;
                    return Some(cells(strip, columns, (bar.first, bar.len), top, lane));
                }
                let day = self.task_day(key, cx)?;
                let column = grid.days.iter().position(|shown| shown.date == day)?;
                Some(cells(strip, columns, (column, 1), strip.bottom(), lane))
            }
            ViewKind::Month => {
                let area = self.day_area.get()?;
                let weeks = &snapshot.month.weeks;
                let height = area.size.height / weeks.len().max(1) as f32;
                let task_day = self.task_day(key, cx);
                weeks.iter().enumerate().find_map(|(row, week)| {
                    let span = match task_day {
                        Some(day) => (week.days.iter().position(|shown| *shown == day)?, 1),
                        None => {
                            let bar = week.bars.iter().find(|bar| bar.chip.key == *key)?;
                            (bar.first, bar.len)
                        }
                    };
                    let top = area.top() + height * row as f32;
                    Some(cells(area, week.days.len(), span, top, height))
                })
            }
        }
    }

    /// The day a dated task is drawn on.
    pub(super) fn task_day(&self, key: &RowKey, cx: &App) -> Option<NaiveDate> {
        let RowKey::Task {
            account_id,
            list_id,
            task_id,
        } = key
        else {
            return None;
        };
        let snapshot = &self.model().read(cx).snapshot;
        snapshot
            .tasks
            .iter()
            .find(|(_, chips)| {
                chips.iter().any(|chip| {
                    chip.task.task_id == *task_id
                        && chip.task.list_id == *list_id
                        && chip.task.account_id == *account_id
                })
            })
            .map(|(day, _)| *day)
    }

    /// The details beside their event, or `None` when there is no room beside
    /// it: it is as wide as the calendar, or not in a grid.
    pub(super) fn details_beside(&self, window: &Window, cx: &App) -> Option<AnyElement> {
        let sidebar = if self.sidebar_visible(window, cx) {
            SIDEBAR_WIDTH
        } else {
            SURFACE_MARGIN
        };
        let width = window.viewport_size().width;
        let right = width - px(self.side_width() + SURFACE_MARGIN);
        let (at, corner) = beside(self.detail_at?, px(sidebar), right)?;
        Some(
            anchored()
                .position(at)
                .anchor(corner)
                .snap_to_window_with_margin(Edges {
                    top: px(TITLE_BAR + MARGIN),
                    bottom: px(SURFACE_MARGIN + MARGIN),
                    left: px(sidebar + MARGIN),
                    right: width - right + px(MARGIN),
                })
                .child(div().w(px(CARD_WIDTH)).child(self.detail_card.clone()))
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Anchor, Bounds, point, px, size};

    use super::{beside, cells};

    #[test]
    fn the_card_goes_right_then_left_then_nowhere() {
        let event =
            |x: f32, width: f32| Bounds::new(point(px(x), px(100.)), size(px(width), px(50.)));
        let place = |event| beside(event, px(240.), px(1240.));
        let (at, corner) = place(event(300., 100.)).unwrap();
        assert_eq!((at, corner), (point(px(406.), px(100.)), Anchor::TopLeft));
        let (at, corner) = place(event(1000., 100.)).unwrap();
        assert_eq!((at, corner), (point(px(994.), px(100.)), Anchor::TopRight));
        assert_eq!(place(event(300., 900.)), None);
    }

    #[test]
    fn cells_split_the_area_evenly() {
        let area = Bounds::new(point(px(10.), px(20.)), size(px(700.), px(90.)));
        let two = cells(area, 7, (2, 2), px(40.), px(24.));
        assert_eq!(
            two,
            Bounds::new(point(px(210.), px(40.)), size(px(200.), px(24.)))
        );
    }
}
