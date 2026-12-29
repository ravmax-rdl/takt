//! What the planner draws: proposals and free time on the hours, the bar
//! that sits under the calendar while a plan is shown, the card that shows
//! the text to share, the badge in the title bar, and the label that follows
//! a task on its way to the hours.

use chrono::{NaiveDate, NaiveDateTime, NaiveTime, TimeDelta};
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{Disableable as _, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::entry::{format_minutes, format_time};
use crate::grid::{DAY_MINUTES, MIN_BLOCK_MINUTES};
use crate::plan::{self, Reach};
use crate::share::{Style, zone_name};
use crate::ui::controls::{
    floating_card, ghost_button, icon, key_hint, pill, primary_button, segment, segmented,
    small_icon_button,
};
use crate::ui::grid_common::{BAR_HEIGHT, GridState};
use crate::ui::main_view::MainView;
use crate::ui::planner::{Mode, Preset, Target, drawn_range};
use crate::ui::theme::{RADIUS_LG, RADIUS_PILL, RADIUS_SM, TextStyles as _, Tokens, tokens};

/// Width of the share card.
const CARD_WIDTH: f32 = 380.;
/// The most the plan bar grows to.
const BAR_WIDTH: f32 = 1000.;
/// Below this width of the calendar the bar's buttons go on a line of their own.
const WIDE_SURFACE: f32 = 1100.;
/// The least a block is drawn tall, so its title can be read.
const MIN_GHOST: f32 = 16.;
/// Room between the bar or card and the calendar's edge.
const EDGE: f32 = 16.;

// ---- What the hours draw ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GhostKind {
    /// A proposal of the plan: it can be moved and dropped.
    Proposal,
    /// A task being carried from the panel.
    Carried,
}

/// A block that is not an event yet.
#[derive(Debug, Clone, PartialEq)]
pub struct Ghost {
    /// Which placement of the plan, for a proposal.
    pub index: usize,
    pub title: String,
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
    pub kind: GhostKind,
    pub part: Option<(u32, u32)>,
    pub pinned: bool,
    /// The keys are on it.
    pub focused: bool,
}

/// Free time the share mode shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Light {
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
    pub picked: bool,
    pub custom: bool,
    /// The keys are on it.
    pub focused: bool,
}

/// What the day columns draw on top of the events, besides the events.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Paint {
    pub ghosts: Vec<Ghost>,
    pub lights: Vec<Light>,
    /// A stretch being drawn.
    pub drawing: Option<(NaiveDateTime, NaiveDateTime)>,
    /// The day a carried task would go on, without a time.
    pub drop_day: Option<NaiveDate>,
}

/// The part of `start..end` that lies on `date`, as minutes of that day.
pub fn piece(start: NaiveDateTime, end: NaiveDateTime, date: NaiveDate) -> Option<(u32, u32)> {
    let day_start = date.and_time(NaiveTime::MIN);
    let day_end = day_start + TimeDelta::days(1);
    if end <= day_start || start >= day_end {
        return None;
    }
    let minute = |t: NaiveDateTime| (t.clamp(day_start, day_end) - day_start).num_minutes() as u32;
    let top = minute(start).min(DAY_MINUTES - 15);
    Some((top, minute(end).max(top + 15)))
}

impl MainView {
    /// What the hours should draw for the mode or the drag that is on.
    pub(super) fn paint_planner(&self, cx: &App) -> Option<Paint> {
        let model = self.model.read(cx);
        let (tz, use_24h) = (model.tz, model.snapshot.use_24h);
        let mut paint = Paint::default();
        let carrying = self.planner.carrying.as_ref().filter(|c| c.moved);
        if let Some(Target::Day(day)) = carrying.and_then(|c| c.target) {
            paint.drop_day = Some(day);
        }
        let carried = carrying.and_then(|c| match c.target {
            Some(Target::Time(start)) => Some((&c.title, start)),
            _ => None,
        });
        // What was just dropped stays in sight until the calendar has it.
        let dropped = self.planner.dropped.as_ref().map(|d| (&d.title, d.start));
        for (title, start) in carried.into_iter().chain(dropped) {
            paint.ghosts.push(Ghost {
                index: 0,
                title: format!("{title}, {}", format_time(start.time(), use_24h)),
                start,
                end: start + TimeDelta::minutes(MIN_BLOCK_MINUTES.into()),
                kind: GhostKind::Carried,
                part: None,
                pinned: false,
                focused: false,
            });
        }
        match &self.planner.mode {
            Mode::Off => {}
            Mode::Plan(mode) => {
                for (index, placement) in mode.plan.placements.iter().enumerate() {
                    let (mut start, mut end) = placement.span.local(tz);
                    if let Some(moving) = mode.moving.as_ref().filter(|m| m.index == index) {
                        let length = end - start;
                        (start, end) = (moving.start, moving.start + length);
                    }
                    paint.ghosts.push(Ghost {
                        index,
                        title: placement.title.clone(),
                        start,
                        end,
                        kind: GhostKind::Proposal,
                        part: placement.part,
                        pinned: placement.pinned,
                        focused: mode.cursor == Some(index),
                    });
                }
            }
            Mode::Share(mode) => {
                for slot in &mode.slots {
                    if slot.custom || slot.span.minutes() >= i64::from(mode.min_minutes) {
                        let (start, end) = slot.span.local(tz);
                        paint.lights.push(Light {
                            start,
                            end,
                            picked: slot.picked,
                            custom: slot.custom,
                            focused: mode.cursor == Some(slot.span),
                        });
                    }
                }
                paint.drawing = mode
                    .drawing
                    .map(|(anchor, current)| drawn_range(anchor, current));
            }
        }
        (paint != Paint::default()).then_some(paint)
    }
}

fn y_of(minutes: u32, hour: f32) -> f32 {
    minutes as f32 / 60. * hour
}

fn eid(name: String) -> ElementId {
    ElementId::from(SharedString::from(name))
}

/// Free time and the stretch being drawn, under the events.
pub(super) fn lights(
    paint: &Paint,
    date: NaiveDate,
    state: &GridState,
    t: &Tokens,
) -> Vec<AnyElement> {
    let block = |start, end| {
        let (top, bottom) = piece(start, end, date)?;
        Some((
            top,
            bottom,
            div()
                .absolute()
                .top(px(y_of(top, state.hour)))
                .h(px(y_of(bottom - top, state.hour)))
                .left(px(2.))
                .right(px(4.))
                .rounded(px(RADIUS_SM))
                .border_1(),
        ))
    };
    let mut elements = Vec::new();
    for light in &paint.lights {
        let Some((top, bottom, base)) = block(light.start, light.end) else {
            continue;
        };
        let height = y_of(bottom - top, state.hour);
        let label = format!(
            "{}–{}",
            format_time(light.start.time(), state.use_24h),
            format_time(light.end.time(), state.use_24h)
        );
        let base = if light.focused {
            // Where the keys are: a solid edge, whether taken or not.
            base.bg(if light.picked {
                t.accent_subtle
            } else {
                t.bg_hover
            })
            .border_color(t.accent)
            .text_color(t.accent_text)
            .shadow_sm()
        } else if light.picked {
            base.bg(t.accent_subtle)
                .border_color(t.accent.opacity(0.55))
                .text_color(t.accent_text)
        } else {
            base.border_dashed()
                .border_color(t.text_tertiary.opacity(0.5))
                .text_color(t.text_tertiary)
        };
        elements.push(
            base.px(px(6.))
                .py(px(2.))
                .micro()
                .overflow_hidden()
                .when(height >= 24., |d| d.child(label))
                .into_any_element(),
        );
    }
    if let Some((start, end)) = paint.drawing
        && let Some((_, _, base)) = block(start, end)
    {
        elements.push(
            base.bg(t.accent_subtle)
                .border_color(t.accent)
                .into_any_element(),
        );
    }
    elements
}

/// Proposals, and a task being carried, over the events.
pub(super) fn ghosts(
    paint: &Paint,
    date: NaiveDate,
    state: &GridState,
    t: &Tokens,
) -> Vec<AnyElement> {
    paint
        .ghosts
        .iter()
        .filter_map(|ghost| {
            let (top, bottom) = piece(ghost.start, ghost.end, date)?;
            Some(ghost_element(ghost, date, top, bottom, state, t))
        })
        .collect()
}

fn ghost_element(
    ghost: &Ghost,
    date: NaiveDate,
    top: u32,
    bottom: u32,
    state: &GridState,
    t: &Tokens,
) -> AnyElement {
    let proposal = ghost.kind == GhostKind::Proposal;
    let height = y_of(bottom - top, state.hour);
    // A carried task has no length, like the task it will be drawn as.
    let height = if proposal {
        height
    } else {
        height.min(BAR_HEIGHT - 2.)
    };
    let title = match ghost.part {
        Some((n, of)) => format!("{} ({n}/{of})", ghost.title),
        None => ghost.title.clone(),
    };
    let minutes = (ghost.end - ghost.start).num_minutes();
    let times = format!(
        "{}–{} · {}",
        format_time(ghost.start.time(), state.use_24h),
        format_time(ghost.end.time(), state.use_24h),
        format_minutes(minutes)
    );
    let index = ghost.index;
    let (press, drop) = (state.this.clone(), state.this.clone());
    let drop_button = proposal.then(|| {
        div()
            .id(eid(format!("plan-drop-{index}")))
            .flex_none()
            .size(px(16.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .text_color(t.accent_text)
            .hover(|s| s.bg(t.accent.opacity(0.2)))
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                // Not the start of a move, and not a press on the grid.
                cx.stop_propagation();
                let _ = drop.update(cx, |view, cx| view.plan_drop(index, cx));
            })
            .child(icon(IconName::X, t.accent_text).with_size(px(10.)))
            .test_support()
    });
    // A short block keeps its title on one line, like the events do.
    let tight = height < 24.;
    let body = v_flex()
        .size_full()
        .pl(px(11.))
        .pr(px(4.))
        .py(px(if tight { 0. } else { 2. }))
        .rounded(px(RADIUS_SM))
        .border_1()
        .text_color(t.accent_text)
        .caption_medium()
        .overflow_hidden()
        .map(|d| {
            // Over the surface, so what is under the block does not show.
            let fill = t.bg_surface.blend(t.accent_subtle);
            if proposal && ghost.focused {
                d.border_color(t.accent).bg(fill).shadow_md()
            } else if proposal {
                d.border_dashed().border_color(t.accent).bg(fill)
            } else {
                d.border_color(t.accent).bg(fill).shadow_md()
            }
        })
        .child(
            h_flex()
                .gap(px(4.))
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .when(tight, |d| {
                            d.micro().line_height(px(height.max(MIN_GHOST) - 3.))
                        })
                        .child(title),
                )
                .children(drop_button),
        )
        .when(height >= 34., |d| {
            d.child(
                div()
                    .micro()
                    .font_weight(FontWeight::NORMAL)
                    .truncate()
                    .child(times),
            )
        });
    let element = div()
        .id(eid(format!(
            "{}-{index}-{date}",
            if proposal { "plan-ghost" } else { "carried" }
        )))
        .absolute()
        .top(px(y_of(top, state.hour)))
        .h(px(height.max(MIN_GHOST)))
        .left_0()
        .w_full()
        .pl(px(1.))
        .pr(px(3.))
        .child(
            div()
                .absolute()
                .left(px(5.))
                .top(px(3.))
                .bottom(px(3.))
                .w(px(3.))
                .rounded_full()
                .bg(t.accent),
        )
        .child(body);
    if proposal {
        element
            .cursor_grab()
            .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                let _ = press.update(cx, |view, cx| view.plan_press(index, event.position, cx));
            })
            .test_support()
            .into_any_element()
    } else {
        element.into_any_element()
    }
}

// ---- The title bar's badge ----

/// What the bar says while a mode is on; in a `narrow` window, only an icon.
pub(super) fn mode_badge(main: &MainView, narrow: bool, cx: &App) -> Option<AnyElement> {
    let (name, image) = match main.planner.mode {
        Mode::Off => return None,
        Mode::Plan(_) => ("Planning", IconName::Sparkles),
        Mode::Share(_) => ("Sharing", IconName::Share),
    };
    let t = tokens(cx);
    Some(
        h_flex()
            .id("mode-badge")
            .flex_none()
            .h(px(24.))
            .pl(px(if narrow { 5. } else { 8. }))
            .pr(px(if narrow { 5. } else { 4. }))
            .gap(px(6.))
            .items_center()
            .rounded(px(RADIUS_PILL))
            .bg(t.accent_subtle)
            .text_color(t.accent_text)
            .caption_medium()
            .child(icon(image, t.accent_text).with_size(px(14.)))
            // In a narrow window the dates need the room: the icon says it.
            .when(!narrow, |badge| {
                badge.child(name).child(key_hint("Esc", cx))
            })
            .test_support()
            .into_any_element(),
    )
}

// ---- A task on its way ----

impl MainView {
    /// The label that follows the pointer while a task is carried, when it is
    /// not over the hours, which show a block instead.
    pub(super) fn render_carried(&self, cx: &App) -> Option<AnyElement> {
        let carrying = self.planner.carrying.as_ref()?;
        if !carrying.moved || matches!(carrying.target, Some(Target::Time(_))) {
            return None;
        }
        let t = tokens(cx);
        Some(
            h_flex()
                .id("carried-task")
                .absolute()
                .left(carrying.pointer.x + px(14.))
                .top(carrying.pointer.y + px(10.))
                .max_w(px(260.))
                .h(px(26.))
                .px(px(10.))
                .gap(px(8.))
                .items_center()
                .rounded(px(RADIUS_PILL))
                .bg(t.bg_surface.blend(t.accent_subtle))
                .border_1()
                .border_color(t.accent)
                .text_color(t.accent_text)
                .caption_medium()
                .shadow_md()
                .child(div().min_w_0().truncate().child(carrying.title.clone()))
                .when(carrying.target.is_some(), |d| {
                    d.child(div().flex_none().micro().child("All day"))
                })
                .into_any_element(),
        )
    }

    // ---- The plan bar and the share card ----

    /// What floats over the bottom of the calendar while a mode is on.
    pub(super) fn render_mode(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        match &self.planner.mode {
            Mode::Off => None,
            Mode::Plan(_) => Some(self.plan_bar(window, cx)),
            Mode::Share(_) => Some(self.share_card(cx)),
        }
    }

    /// How wide the calendar is, with the sidebar and a side panel taken off.
    fn surface_width(&self, window: &Window, cx: &App) -> f32 {
        let sidebar = if self.sidebar_visible(window, cx) {
            crate::ui::sidebar::SIDEBAR_WIDTH
        } else {
            0.
        };
        f32::from(window.viewport_size().width) - sidebar - self.side_width()
    }

    fn plan_bar(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let Some(mode) = self.plan_mode() else {
            return Empty.into_any_element();
        };
        let busy = mode.adding.is_some();
        let (summary, left_out) = (plan::summary(&mode.plan), plan::left_out_text(&mode.plan));
        let count = mode.plan.placements.len();
        let sentence = if !mode.ready() {
            "Looking for free time".to_owned()
        } else if count == 0 {
            format!("Nothing to plan. {left_out}").trim_end().to_owned()
        } else if left_out.is_empty() {
            summary
        } else {
            format!("{summary}. {left_out}")
        };
        let status = v_flex()
            .id("plan-status")
            .flex_1()
            .min_w_0()
            .body()
            .child(
                div()
                    .min_w_0()
                    .when(!mode.ready(), |d| d.text_color(t.text_tertiary))
                    .child(sentence),
            )
            .when_some(mode.error.clone(), |column, error| {
                column.child(div().text_color(t.danger_text).caption().child(error))
            })
            .test_support();

        let next = {
            let label = match next_day_label(mode.first, cx) {
                Some(name) => format!("Again {name}"),
                None => "Again tomorrow".to_owned(),
            };
            ghost_button("plan-next-day", label)
                .disabled(busy)
                .selected(mode.reach == Reach::NextDay)
                .on_click(
                    cx.listener(|this, _, window, cx| this.plan_reach(Reach::NextDay, window, cx)),
                )
        };
        let week = ghost_button("plan-week", "This week")
            .disabled(busy)
            .selected(mode.reach == Reach::Week)
            .on_click(cx.listener(|this, _, window, cx| this.plan_reach(Reach::Week, window, cx)));
        let undated = pill("plan-undated", "Undated", mode.include_undated, cx)
            .tooltip("Also plan tasks with no date")
            .disabled(busy)
            .on_click(cx.listener(|this, _, _, cx| this.plan_toggle_undated(cx)));
        let cancel = ghost_button("plan-cancel", "Cancel")
            .tooltip("Cancel (Esc)")
            .on_click(cx.listener(|this, _, window, cx| this.leave_mode(window, cx)));
        let add = primary_button(
            "plan-add",
            match count {
                0 => "Add".to_owned(),
                1 => "Add 1 event".to_owned(),
                n => format!("Add {n} events"),
            },
        )
        .disabled(busy || count == 0)
        .tooltip("Add the events (Enter)")
        .on_click(cx.listener(|this, _, window, cx| this.add_plan(window, cx)));

        let choices = h_flex()
            .flex_none()
            .gap(px(4.))
            .items_center()
            .child(undated)
            .child(next)
            .child(week);
        let wide = self.surface_width(window, cx) >= WIDE_SURFACE;
        let actions = h_flex()
            .flex_none()
            .gap(px(4.))
            .items_center()
            .child(cancel)
            .when(wide, |row| row.child(key_hint("Esc", cx)))
            .child(div().w(px(4.)))
            .child(add)
            .when(wide, |row| row.child(key_hint("Enter", cx)));
        let card = floating_card(cx)
            .id("plan-bar")
            .w_full()
            .max_w(px(BAR_WIDTH))
            .px(px(14.))
            .py(px(10.))
            .gap(px(8.))
            .map(|card| {
                if wide {
                    card.child(
                        h_flex()
                            .w_full()
                            .gap(px(12.))
                            .items_center()
                            .child(status)
                            .child(choices)
                            .child(actions),
                    )
                } else {
                    card.child(status).child(
                        h_flex()
                            .w_full()
                            .gap(px(8.))
                            .items_center()
                            .justify_between()
                            .flex_wrap()
                            .child(choices)
                            .child(actions),
                    )
                }
            })
            .test_support();
        h_flex()
            .absolute()
            .left(px(EDGE))
            .right(px(EDGE))
            .bottom(px(EDGE))
            .justify_center()
            .child(card)
            .into_any_element()
    }

    fn share_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let Some(mode) = self.share_mode() else {
            return Empty.into_any_element();
        };
        let text = self.share_text(cx);
        let empty = text.is_empty();
        let preview = v_flex()
            .id("share-text")
            .w_full()
            .gap(px(2.))
            .px(px(12.))
            .py(px(8.))
            .rounded(px(RADIUS_LG - 4.))
            .bg(t.bg_hover)
            .body()
            .when(empty, |d| {
                d.text_color(t.text_tertiary)
                    .child(if mode.slots.is_empty() {
                        "Looking for free time".to_owned()
                    } else {
                        "Click free time to take it, or drag on the calendar to add your own."
                            .to_owned()
                    })
            })
            .children(text.lines().enumerate().map(|(ix, line)| {
                let last = ix + 1 == text.lines().count();
                div()
                    .when(last, |d| d.caption().text_color(t.text_tertiary))
                    .child(line.to_owned())
            }))
            .test_support();
        let minimum = segmented().children([(30, "30m"), (60, "1h")].map(|(minutes, label)| {
            segment(
                eid(format!("share-min-{minutes}")),
                label,
                mode.min_minutes == minutes,
                cx,
            )
            .tooltip(format!("At least {label} long"))
            .on_click(cx.listener(move |this, _, _, cx| this.share_min(minutes, cx)))
        }));
        let styles = segmented().children(
            [(Style::Plain, "Plain"), (Style::Bullets, "Bullets")].map(|(style, label)| {
                segment(
                    eid(format!("share-style-{label}")),
                    label,
                    mode.style == style,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.share_style(style, cx)))
            }),
        );
        let zone = pill(
            "share-zone",
            mode.second.map_or_else(
                || "One zone".to_owned(),
                |zone| format!("+ {}", zone_name(zone)),
            ),
            mode.second.is_some(),
            cx,
        )
        .icon(IconName::Globe)
        .tooltip("Also write the times in another zone")
        .disabled(mode.zones.is_empty())
        .on_click(cx.listener(|this, _, _, cx| this.share_cycle_zone(cx)));
        let presets = h_flex()
            .gap(px(4.))
            .child(
                ghost_button("share-week", "All free time this week").on_click(
                    cx.listener(|this, _, window, cx| this.share_preset(Preset::Week, window, cx)),
                ),
            )
            .child(ghost_button("share-five", "Next 5 working days").on_click(
                cx.listener(|this, _, window, cx| this.share_preset(Preset::NextFive, window, cx)),
            ));
        let card = floating_card(cx)
            .id("share-card")
            .w(px(CARD_WIDTH))
            .max_w_full()
            .p(px(12.))
            .gap(px(10.))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .child(div().flex_1().body_medium().child("Share free time"))
                    .child(
                        small_icon_button("share-close", IconName::X, "Leave (Esc)")
                            .text_color(t.text_tertiary)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.leave_mode(window, cx)),
                            ),
                    ),
            )
            .child(preview)
            .child(
                h_flex()
                    .w_full()
                    .gap(px(8.))
                    .items_center()
                    .flex_wrap()
                    .child(minimum)
                    .child(styles)
                    .child(zone),
            )
            .child(presets)
            .child(
                h_flex()
                    .w_full()
                    .gap(px(4.))
                    .items_center()
                    .justify_end()
                    .child(
                        ghost_button("share-cancel", "Cancel")
                            .tooltip("Leave (Esc)")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.leave_mode(window, cx)),
                            ),
                    )
                    .child(div().w(px(4.)))
                    .child(
                        primary_button("share-copy", "Copy")
                            .disabled(empty)
                            .tooltip("Copy the text (Enter)")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.copy_share(window, cx)),
                            ),
                    )
                    .child(key_hint("Enter", cx)),
            )
            .test_support();
        div()
            .absolute()
            .right(px(EDGE))
            .bottom(px(EDGE))
            .child(card)
            .into_any_element()
    }
}

/// The name of the day "Again" goes to: "tomorrow" or a weekday.
fn next_day_label(first: NaiveDate, cx: &App) -> Option<String> {
    let settings = crate::ui::planner::settings(cx);
    let next = settings.hours.next_working_day(first)?;
    if (next - first).num_days() == 1 {
        None
    } else {
        Some(next.format("%A").to_string())
    }
}

#[cfg(test)]
mod tests {
    // Explicit imports: `gpui_kit::*` would shadow `#[test]` with GPUI's macro.
    use chrono::{NaiveDate, NaiveDateTime};

    use super::piece;

    fn at(day: u32, hour: u32, minute: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, day)
            .unwrap()
            .and_hms_opt(hour, minute, 0)
            .unwrap()
    }

    fn day(day: u32) -> NaiveDate {
        at(day, 0, 0).date()
    }

    #[test]
    fn a_block_is_drawn_on_the_days_it_touches() {
        assert_eq!(
            piece(at(24, 9, 0), at(24, 10, 0), day(24)),
            Some((540, 600))
        );
        assert_eq!(piece(at(24, 9, 0), at(24, 10, 0), day(25)), None);
        // Over midnight: each day gets its part.
        assert_eq!(
            piece(at(24, 23, 0), at(25, 1, 0), day(24)),
            Some((1380, 1440))
        );
        assert_eq!(piece(at(24, 23, 0), at(25, 1, 0), day(25)), Some((0, 60)));
        // Ending at midnight is not on the next day.
        assert_eq!(piece(at(24, 22, 0), at(25, 0, 0), day(25)), None);
    }

    #[test]
    fn a_very_short_block_is_at_least_a_quarter_hour_tall() {
        assert_eq!(piece(at(24, 9, 0), at(24, 9, 5), day(24)), Some((540, 555)));
        // And stays inside the day.
        assert_eq!(
            piece(at(24, 23, 55), at(25, 0, 0), day(24)),
            Some((1425, 1440))
        );
    }
}
