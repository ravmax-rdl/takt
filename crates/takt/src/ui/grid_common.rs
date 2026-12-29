//! Pieces the time grid and the month grid share.

use std::cell::Cell;
use std::rc::Rc;

use chrono::{DateTime, NaiveDate, Utc};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::h_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use takt_store::When;

use crate::agenda::RowKey;
use crate::grid::{Bar, Chip};
use crate::ui::editing::{Drag, DragMode, EventRef, Preview};
use crate::ui::main_view::MainView;
use crate::ui::theme::{EventTint, RADIUS_SM, TextStyles as _, Tokens, tokens};

/// Height of one bar lane, gap included.
pub const BAR_HEIGHT: f32 = 24.;

/// What a grid needs from the main view to draw and to call back.
pub struct GridState<'a> {
    pub this: WeakEntity<MainView>,
    pub selected: Option<&'a RowKey>,
    pub today: NaiveDate,
    /// The selected day.
    pub anchor: NaiveDate,
    pub use_24h: bool,
    pub now: DateTime<Utc>,
    /// Height of an hour.
    pub hour: f32,
    /// The day columns are too narrow for an event's title and its time.
    pub narrow_days: bool,
    /// They are too narrow for a weekday's name beside its number.
    pub tight_days: bool,
    /// The drag in progress or being saved, if any.
    pub drag: Option<&'a Drag>,
    /// Where the grids record the area a drag is measured against.
    pub time_area: &'a Rc<Cell<Option<Bounds<Pixels>>>>,
    pub day_area: &'a Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Tracked time on the hours of the day and week views.
    pub tracked: Option<&'a crate::ui::time_lane::TrackedLayer>,
    /// Proposals and free time of the plan and share modes.
    pub planner: Option<crate::ui::planner_view::Paint>,
}

impl GridState<'_> {
    /// Whether `chip` is the event being dragged to somewhere else.
    pub fn is_dragged(&self, chip: &Chip) -> bool {
        self.drag.is_some_and(|drag| {
            drag.moved && drag.event.as_ref().is_some_and(|e| e.key() == chip.key)
        })
    }

    /// Whether the chip's event is over.
    pub fn is_past(&self, chip: &Chip) -> bool {
        match chip.end {
            When::At(end) => end <= self.now,
            // The day after the last one.
            When::Date(end) => end <= self.today,
        }
    }

    /// The chip's colours: quieter once it is over, unless it is selected.
    pub fn tint(&self, chip: &Chip, t: &Tokens) -> EventTint {
        if self.is_past(chip) && self.selected != Some(&chip.key) {
            t.past_event(chip.color)
        } else {
            t.event(chip.color)
        }
    }

    /// The day a day-to-day drag is over.
    pub fn drop_day(&self) -> Option<NaiveDate> {
        match self.drag {
            Some(Drag {
                preview: Preview::Day(day),
                moved: true,
                ..
            }) => Some(*day),
            _ => self.planner.as_ref().and_then(|paint| paint.drop_day),
        }
    }
}

/// An invisible element that records where its parent was drawn.
pub fn record_area(area: &Rc<Cell<Option<Bounds<Pixels>>>>) -> impl IntoElement {
    let area = area.clone();
    canvas(move |bounds, _, _| area.set(Some(bounds)), |_, _, _, _| {})
        .absolute()
        .top_0()
        .left_0()
        .size_full()
}

/// A mouse-down handler for the chip's event: a press starts a drag, a
/// double click opens the editor.
pub fn drag_on_press(
    this: &WeakEntity<MainView>,
    chip: &Chip,
    mode: DragMode,
) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
    let this = this.clone();
    // A series takt could not expand cannot be changed from here.
    let event = EventRef::of_chip(chip).filter(|_| !chip.warning);
    move |press, window, cx| {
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
}

/// A right click on the chip's event opens its menu.
pub fn menu_on_press(
    this: &WeakEntity<MainView>,
    chip: &Chip,
) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
    let this = this.clone();
    let event = EventRef::of_chip(chip);
    move |press, window, cx| {
        // Not also the menu of the day under it.
        cx.stop_propagation();
        if let Some(event) = event.clone() {
            let _ = this.update(cx, |view, cx| {
                view.open_event_menu(event, press.position, window, cx)
            });
        }
    }
}

/// A stable ID for one drawn piece of an event: `<prefix>-<instance>-<day>`,
/// with the account and calendar in front, since the same event can sit in
/// several of them.
pub fn chip_id(prefix: &str, chip: &Chip, day: NaiveDate) -> ElementId {
    let name = match &chip.key {
        RowKey::Event {
            account_id,
            calendar_id,
            instance_id,
            ..
        } => format!("{prefix}-{account_id}-{calendar_id}-{instance_id}-{day}"),
        RowKey::Task {
            account_id,
            list_id,
            task_id,
        } => format!("{prefix}-{account_id}-{list_id}-{task_id}-{day}"),
    };
    ElementId::from(SharedString::from(name))
}

pub fn date_id(prefix: &str, date: NaiveDate) -> ElementId {
    ElementId::from(SharedString::from(format!("{prefix}-{date}")))
}

/// A click handler that selects the chip's event and opens its details.
pub fn select_on_click(
    this: &WeakEntity<MainView>,
    chip: &Chip,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let this = this.clone();
    let (key, when) = (chip.key.clone(), chip.when.clone());
    move |_, window, cx| {
        let _ = this.update(cx, |view, cx| {
            view.select_event(key.clone(), when.clone(), window, cx)
        });
    }
}

/// An event's title as drawn in a grid.
pub fn title_text(chip: &Chip) -> String {
    if chip.warning {
        format!("{} (rule not understood)", chip.title)
    } else {
        chip.title.clone()
    }
}

/// A bar in a row of `columns` day columns, `top` below the row's top edge.
/// `row_day` is the row's first day, which makes the ID unique per row.
/// The colour a bar gives to glass over it: its calendar's, when it is filled.
pub fn bar_glow(bar: &Bar) -> Option<u32> {
    let filled = !(bar.timed || bar.chip.declined || bar.chip.unanswered);
    filled.then_some(bar.chip.color)
}

pub fn bar_element(
    bar: &Bar,
    columns: usize,
    top: f32,
    row_day: NaiveDate,
    state: &GridState,
    cx: &App,
) -> AnyElement {
    let t = tokens(cx);
    let chip = &bar.chip;
    let selected = state.selected == Some(&chip.key);
    let tint = state.tint(chip, &t);
    let past = state.is_past(chip);
    let columns = columns.max(1) as f32;
    let title = title_text(chip);
    let name = div()
        .flex_1()
        .min_w_0()
        .truncate()
        .when(chip.declined, |d| d.line_through())
        .child(title);
    let inner = h_flex()
        .size_full()
        .gap(px(6.))
        .px(px(5.))
        .items_center()
        .rounded(px(RADIUS_SM))
        .border_1()
        .border_color(if selected {
            rgb(tint.bar).into()
        } else {
            transparent_black()
        })
        .caption_medium()
        .overflow_hidden();
    let inner = if bar.timed {
        // One line of text: a dot in the event's colour, its title, its start.
        inner
            .hover(|s| s.bg(t.bg_hover))
            .child(
                div()
                    .flex_none()
                    .size(px(6.))
                    .rounded_full()
                    .bg(rgb(tint.bar)),
            )
            .child(name.when(chip.declined || past, |d| d.text_color(t.text_tertiary)))
            .when(!state.narrow_days, |d| {
                d.child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::NORMAL)
                        .text_color(t.text_tertiary)
                        .child(chip.start_label.clone()),
                )
            })
    } else {
        inner
            .map(|d| {
                if chip.declined || chip.unanswered {
                    d.bg(t.bg_surface).border_color(rgb(tint.bar))
                } else {
                    d.bg(rgb(tint.fill))
                }
            })
            .text_color(if chip.declined {
                t.text_tertiary
            } else {
                rgb(tint.text).into()
            })
            .when(bar.starts_before, |d| d.rounded_l_none())
            .when(bar.ends_after, |d| d.rounded_r_none())
            .child(name)
    };
    div()
        .id(chip_id("bar", chip, row_day))
        .absolute()
        .top(px(top))
        .left(relative(bar.first as f32 / columns))
        .w(relative(bar.len as f32 / columns))
        .h(px(BAR_HEIGHT))
        .px(px(2.))
        .pb(px(2.))
        .occlude()
        .cursor_pointer()
        .when(state.is_dragged(chip), |d| d.opacity(0.4))
        .on_mouse_down(
            MouseButton::Left,
            drag_on_press(&state.this, chip, DragMode::Days),
        )
        .on_mouse_down(MouseButton::Right, menu_on_press(&state.this, chip))
        .on_click(select_on_click(&state.this, chip))
        .child(inner)
        .test_support()
        .into_any_element()
}
