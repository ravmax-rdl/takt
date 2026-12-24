//! The insights panel's charts. Each is painted in one pass by a `canvas`, not
//! built from elements, and only has what it needs to draw: the panel hands a
//! chart its numbers already turned into colours and fractions.
//!
//! No grid lines, no axes: the hover line under a chart says the numbers.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::*;

use crate::insights::YearGrid;

/// Where a chart was last drawn, for finding what the pointer is over.
pub type Area = Rc<Cell<Option<Bounds<Pixels>>>>;

/// Height of the day bars, labels not included.
pub const BARS_HEIGHT: f32 = 76.;
/// Height of the bar that splits the working hours.
pub const SPLIT_HEIGHT: f32 = 8.;
/// Between squares of the year.
const YEAR_GAP: f32 = 1.5;

/// One day of the bars: minutes by calendar index.
#[derive(Clone)]
pub struct BarDay {
    pub by_calendar: Vec<f64>,
    pub total: f64,
}

#[derive(Clone)]
pub struct Bars {
    pub days: Vec<BarDay>,
    /// Minutes of a full-height bar.
    pub scale: f64,
    /// By calendar index.
    pub colors: Vec<Hsla>,
    /// The slot to give a fill: the day shown, when the period is a day.
    pub selected: Option<usize>,
    pub hovered: Option<usize>,
    /// What an empty day is drawn as, and the fills behind a slot.
    pub stub: Hsla,
    pub hover_fill: Hsla,
    pub selected_fill: Hsla,
}

/// The slot (a day's column) a pointer at `x` is in.
pub fn slot_at(area: Bounds<Pixels>, x: Pixels, slots: usize) -> Option<usize> {
    if slots == 0 || x < area.left() || x >= area.right() {
        return None;
    }
    let slot = f32::from(area.size.width) / slots as f32;
    Some((f32::from(x - area.left()) / slot) as usize).filter(|ix| *ix < slots)
}

fn square(corner: Pixels) -> Corners<Pixels> {
    Corners::all(corner)
}

/// The days of a week or month as thin stacked bars, one colour per calendar.
pub fn bars(data: Bars, area: &Area) -> impl IntoElement {
    let area = area.clone();
    canvas(
        move |bounds, _, _| area.set(Some(bounds)),
        move |bounds, _, window, _| paint_bars(&data, bounds, window),
    )
    .w_full()
    .h(px(BARS_HEIGHT))
}

fn paint_bars(data: &Bars, bounds: Bounds<Pixels>, window: &mut Window) {
    let count = data.days.len();
    if count == 0 {
        return;
    }
    let slot = f32::from(bounds.size.width) / count as f32;
    let width = (slot * 0.42).clamp(3., 14.);
    let height = f32::from(bounds.size.height);
    for (ix, day) in data.days.iter().enumerate() {
        let left = bounds.left() + px(slot * ix as f32);
        let fill_for = if data.selected == Some(ix) {
            Some(data.selected_fill)
        } else if data.hovered == Some(ix) {
            Some(data.hover_fill)
        } else {
            None
        };
        if let Some(color) = fill_for {
            let slot_bounds = Bounds::new(
                point(left + px(slot * 0.08), bounds.top()),
                size(px(slot * 0.84), bounds.size.height),
            );
            window.paint_quad(fill(slot_bounds, color).corner_radii(px(5.)));
        }
        let x = left + px((slot - width) / 2.);
        if day.total <= 0. {
            let stub = Bounds::new(point(x, bounds.bottom() - px(3.)), size(px(width), px(2.)));
            window.paint_quad(fill(stub, data.stub).corner_radii(px(1.)));
            continue;
        }
        // The tallest bar leaves a little room at the top for the fill.
        let full = (height - 6.) as f64;
        let total_height = ((day.total / data.scale).min(1.) * full).max(3.) as f32;
        let mut bottom = bounds.bottom() - px(3.);
        let segments: Vec<(usize, f64)> = day
            .by_calendar
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, minutes)| *minutes > 0.)
            .collect();
        let last = segments.len().saturating_sub(1);
        for (n, (calendar, minutes)) in segments.iter().enumerate() {
            let part = (total_height * (*minutes / day.total) as f32).max(1.);
            let top = bottom - px(part);
            let mut corners = Corners::default();
            if n == 0 {
                corners.bottom_left = px(2.);
                corners.bottom_right = px(2.);
            }
            if n == last {
                corners.top_left = px(2.);
                corners.top_right = px(2.);
            }
            let segment = Bounds::from_corners(point(x, top), point(x + px(width), bottom));
            let color = data.colors.get(*calendar).copied().unwrap_or(data.stub);
            window.paint_quad(fill(segment, color).corner_radii(corners));
            bottom = top;
        }
    }
}

/// A bar cut in parts of the given widths (fractions of the whole) and colours.
/// A part that exists is at least as wide as its height.
pub fn split(parts: Vec<(f64, Hsla)>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let present: Vec<&(f64, Hsla)> =
                parts.iter().filter(|(share, _)| *share > 0.).collect();
            let gap = 2.;
            let room = f32::from(bounds.size.width) - gap * present.len().saturating_sub(1) as f32;
            let minimum = f32::from(bounds.size.height);
            // Room for the minimum widths is taken from the wide parts.
            let narrow = present
                .iter()
                .filter(|(share, _)| (*share as f32) * room < minimum)
                .count() as f32;
            let wide: f64 = present
                .iter()
                .filter(|(share, _)| (*share as f32) * room >= minimum)
                .map(|(share, _)| *share)
                .sum();
            let left_over = (room - narrow * minimum).max(0.);
            let mut x = bounds.left();
            for (share, color) in present {
                let narrow = (*share as f32) * room < minimum;
                let width = if narrow {
                    minimum
                } else {
                    left_over * (*share / wide) as f32
                };
                let part = Bounds::new(point(x, bounds.top()), size(px(width), bounds.size.height));
                window.paint_quad(fill(part, *color).corner_radii(square(px(minimum / 2.))));
                x += px(width + gap);
            }
        },
    )
    .w_full()
    .h(px(SPLIT_HEIGHT))
}

/// Squares for the days of a year in columns of weeks.
#[derive(Clone)]
pub struct Year {
    pub columns: usize,
    /// Column, row and strength 0 to 4 of every day.
    pub cells: Vec<(usize, usize, u8)>,
    /// A column to outline: the week on screen.
    pub week: Option<usize>,
    /// A square to outline: the one under the pointer.
    pub hovered: Option<(usize, usize)>,
    /// Fill by strength.
    pub shades: [Hsla; 5],
    pub outline: Hsla,
    pub hover_outline: Hsla,
}

/// The squares of a year, with `strength` of the day at each index.
pub fn year_cells(grid: &YearGrid, strength: impl Fn(usize) -> u8) -> Vec<(usize, usize, u8)> {
    grid.cells
        .iter()
        .enumerate()
        .map(|(ix, cell)| (cell.column, cell.row, strength(ix)))
        .collect()
}

/// The distance between the squares' left edges, and so their top edges, for
/// `columns` across `width`.
pub fn pitch(width: Pixels, columns: usize) -> f32 {
    f32::from(width) / columns.max(1) as f32
}

/// The height the year needs at this width: seven rows of squares.
pub fn year_height(width: f32, columns: usize) -> f32 {
    7. * width / columns.max(1) as f32
}

/// The column and row under a pointer.
pub fn cell_at(
    area: Bounds<Pixels>,
    position: Point<Pixels>,
    columns: usize,
) -> Option<(usize, usize)> {
    if !area.contains(&position) {
        return None;
    }
    let pitch = pitch(area.size.width, columns);
    let column = (f32::from(position.x - area.left()) / pitch) as usize;
    let row = (f32::from(position.y - area.top()) / pitch) as usize;
    (column < columns && row < 7).then_some((column, row))
}

pub fn year(data: Year, area: &Area) -> impl IntoElement {
    let area = area.clone();
    canvas(
        move |bounds, _, _| area.set(Some(bounds)),
        move |bounds, _, window, _| {
            let pitch = pitch(bounds.size.width, data.columns);
            let side = (pitch - YEAR_GAP).max(2.);
            let corner = px((side * 0.22).max(1.));
            let at = |column: usize, row: usize| {
                point(
                    bounds.left() + px(pitch * column as f32),
                    bounds.top() + px(pitch * row as f32),
                )
            };
            for (column, row, strength) in &data.cells {
                let square = Bounds::new(at(*column, *row), size(px(side), px(side)));
                window.paint_quad(
                    fill(square, data.shades[usize::from(*strength).min(4)]).corner_radii(corner),
                );
            }
            if let Some(column) = data.week {
                let top_left = at(column, 0) - point(px(1.5), px(1.5));
                let outline =
                    Bounds::new(top_left, size(px(side + 3.), px(pitch * 6. + side + 3.)));
                window.paint_quad(outline_quad(outline, data.outline).corner_radii(px(3.)));
            }
            if let Some((column, row)) = data.hovered {
                let outline = Bounds::new(
                    at(column, row) - point(px(1.), px(1.)),
                    size(px(side + 2.), px(side + 2.)),
                );
                window.paint_quad(outline_quad(outline, data.hover_outline).corner_radii(px(2.)));
            }
        },
    )
    .w_full()
    .h_full()
}

fn outline_quad(bounds: Bounds<Pixels>, color: Hsla) -> PaintQuad {
    outline(bounds, color, BorderStyle::Solid)
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Bounds, point, px, size};

    use super::{cell_at, slot_at, year_height};

    fn area() -> Bounds<gpui_kit::Pixels> {
        Bounds::new(point(px(100.), px(50.)), size(px(350.), px(70.)))
    }

    #[test]
    fn a_pointer_finds_its_day() {
        let area = area();
        assert_eq!(slot_at(area, px(100.), 7), Some(0));
        assert_eq!(slot_at(area, px(149.9), 7), Some(0));
        assert_eq!(slot_at(area, px(150.), 7), Some(1));
        assert_eq!(slot_at(area, px(449.9), 7), Some(6));
        assert_eq!(slot_at(area, px(450.), 7), None);
        assert_eq!(slot_at(area, px(99.), 7), None);
        assert_eq!(slot_at(area, px(120.), 0), None);
    }

    #[test]
    fn a_pointer_finds_its_square() {
        // 35 columns of 10px: seven rows of 10px.
        let area = Bounds::new(point(px(0.), px(0.)), size(px(350.), px(70.)));
        assert_eq!(cell_at(area, point(px(5.), px(5.)), 35), Some((0, 0)));
        assert_eq!(cell_at(area, point(px(345.), px(65.)), 35), Some((34, 6)));
        assert_eq!(cell_at(area, point(px(355.), px(5.)), 35), None);
        assert_eq!(cell_at(area, point(px(5.), px(75.)), 35), None);
        assert_eq!(year_height(350., 35), 70.);
    }
}
