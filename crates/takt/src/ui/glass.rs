//! Frosted glass for what floats over the calendar.
//!
//! GPUI can blur the desktop behind a window, but not what the window itself
//! has drawn. It can draw a blurred rectangle, though, as a shadow, and what
//! lies under a floating card is mostly rectangles: events. So the calendar
//! notes where its events are, and a card paints them once more, blurred,
//! under its own tint. Text and lines are left out: blurred that far they are
//! an even grey.
//!
//! The notes are taken while a pane is laid out. A cached pane that is drawn
//! from its last frame keeps them, since its events have not moved.

use std::cell::RefCell;

use gpui_kit::*;

use crate::ui::theme::{RADIUS_SM, Tokens};

/// The deviation of the blur. CSS would call this `blur(26px)`.
const BLUR: f32 = 26.;
/// How far a blurred event reaches past its edges.
const REACH: f32 = 3. * BLUR;
/// The height of the steps that follow a card's round corners.
const STEP: f32 = 2.;

/// The part of the calendar that drew an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// The hours, or the month.
    Grid,
    /// The all-day events above the hours.
    DayHeads,
}

struct Event {
    part: Part,
    bounds: Bounds<Pixels>,
    color: u32,
}

thread_local! {
    /// The events on screen. There is one calendar, on GPUI's one thread.
    static EVENTS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
}

/// Drops what `part` noted, before it is drawn again or when it is gone.
pub fn forget(part: Part) {
    EVENTS.with_borrow_mut(|events| events.retain(|event| event.part != part));
}

/// A listener for `on_children_prepainted` that notes the events among the
/// children. `colors` has an entry per child, in order: a calendar's colour,
/// or `None` for a child that is not a filled event.
pub fn note(
    part: Part,
    colors: Vec<Option<u32>>,
) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static {
    move |children, window, _| {
        let visible = window.content_mask().bounds;
        EVENTS.with_borrow_mut(|events| {
            events.extend(
                children
                    .into_iter()
                    .zip(&colors)
                    .filter_map(|(bounds, color)| {
                        let bounds = bounds.intersect(&visible);
                        let color = (*color)?;
                        (!bounds.is_empty()).then_some(Event {
                            part,
                            bounds,
                            color,
                        })
                    }),
            );
        });
    }
}

/// The glass itself, filling a card whose inner corners have `radius`. It goes
/// under the card's content, as its first child.
pub fn pane(radius: f32, t: &Tokens) -> impl IntoElement {
    let t = *t;
    canvas(
        |_, _, _| (),
        move |area, _, window, _| {
            // Hides the sharp calendar, then shows it blurred. Between events
            // the card is its own colour, a step above the calendar.
            window.paint_quad(fill(area, t.bg_raised).corner_radii(px(radius)));
            EVENTS.with_borrow(|events| {
                for event in events {
                    paint_glow(event, area, radius, &t, window);
                }
            });
            window.paint_quad(fill(area, t.glass).corner_radii(px(radius)));
            // Light caught by the upper edge.
            window.paint_inset_shadows(
                area,
                Corners::all(px(radius)),
                &[BoxShadow::new(px(0.), px(1.), t.glass_edge).inset()],
            );
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

fn paint_glow(event: &Event, area: Bounds<Pixels>, radius: f32, t: &Tokens, window: &mut Window) {
    let reach = event.bounds.dilate(px(REACH));
    if !reach.intersects(&area) {
        return;
    }
    let glow =
        BoxShadow::new(px(0.), px(0.), rgb(t.event(event.color).glow).into()).blur_radius(px(BLUR));
    for bounds in rounded(area, radius) {
        if reach.intersects(&bounds) {
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                window.paint_drop_shadows(
                    event.bounds,
                    Corners::all(px(RADIUS_SM)),
                    std::slice::from_ref(&glow),
                );
            });
        }
    }
}

/// Rectangles that together stay inside `area` with its corners rounded: GPUI
/// clips to rectangles only. The steps are hidden by the tint over them.
fn rounded(area: Bounds<Pixels>, radius: f32) -> Vec<Bounds<Pixels>> {
    let steps = (radius / STEP).ceil().max(0.) as usize;
    let radius = steps as f32 * STEP;
    let row = |top: Pixels, height: Pixels, inset: f32| Bounds {
        origin: point(area.left() + px(inset), top),
        size: size(area.size.width - px(2. * inset), height),
    };
    let mut rows = vec![row(
        area.top() + px(radius),
        area.size.height - px(2. * radius),
        0.,
    )];
    for step in 0..steps {
        let y = step as f32 * STEP;
        // How far in the arc is where the step is nearest the card's edge.
        let rise = radius - y;
        let inset = (radius - (radius * radius - rise * rise).max(0.).sqrt()).ceil();
        rows.push(row(area.top() + px(y), px(STEP), inset));
        rows.push(row(area.bottom() - px(y + STEP), px(STEP), inset));
    }
    rows.retain(|row| !row.is_empty());
    rows
}

/// The events noted now, for tests.
#[cfg(test)]
pub fn noted(part: Part) -> Vec<Bounds<Pixels>> {
    EVENTS.with_borrow(|events| {
        events
            .iter()
            .filter(|event| event.part == part)
            .map(|event| event.bounds)
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Bounds, point, px, size};

    use super::rounded;

    #[test]
    fn the_glow_stays_inside_the_round_corners() {
        let radius = 10.;
        let area = Bounds {
            origin: point(px(100.), px(50.)),
            size: size(px(300.), px(200.)),
        };
        let rows = rounded(area, radius);
        let covered: f32 = rows
            .iter()
            .map(|row| f32::from(row.size.width) * f32::from(row.size.height))
            .sum();
        assert!(covered > 300. * 200. * 0.99, "{covered}");
        for row in rows {
            assert_eq!(row.intersect(&area), row);
            for (x, y) in [
                (row.left(), row.top()),
                (row.right(), row.top()),
                (row.left(), row.bottom()),
                (row.right(), row.bottom()),
            ] {
                // Distance into the corner's square, from its round centre.
                let past = |low, high, at| {
                    let (low, high, at) = (f32::from(low), f32::from(high), f32::from(at));
                    (low + radius - at).max(at - (high - radius)).max(0.)
                };
                let dx = past(area.left(), area.right(), x);
                let dy = past(area.top(), area.bottom(), y);
                assert!(dx.hypot(dy) <= radius + 0.01, "{row:?}");
            }
        }
    }

    #[test]
    fn a_card_smaller_than_its_corners_has_no_middle() {
        let area = Bounds {
            origin: point(px(0.), px(0.)),
            size: size(px(8.), px(8.)),
        };
        for row in rounded(area, 10.) {
            assert!(row.size.width > px(0.) && row.size.height > px(0.));
        }
    }
}
