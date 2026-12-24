use chrono::NaiveDate;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::list::{ListDelegate, ListItem, ListState};
use gpui_kit::component::{IndexPath, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use takt_store::When;

use crate::agenda::{AgendaRow, DaySection, RowKey};
use crate::clock;
use crate::model::CalendarModel;
use crate::ui::controls::{ghost_button, icon};
use crate::ui::editing::EventRef;
use crate::ui::main_view::MainView;
use crate::ui::theme::{TextStyles as _, tokens};

pub struct AgendaDelegate {
    pub main: WeakEntity<MainView>,
    pub model: Entity<CalendarModel>,
    pub sections: Vec<DaySection>,
    pub selected: Option<IndexPath>,
}

impl AgendaDelegate {
    pub fn row(&self, ix: IndexPath) -> Option<&AgendaRow> {
        self.sections.get(ix.section)?.rows.get(ix.row)
    }

    /// The day a row sits under. A multi-day event has one row per day, all
    /// with the same key, so the day is part of a row's identity.
    pub fn date_of(&self, ix: IndexPath) -> Option<NaiveDate> {
        self.sections.get(ix.section).map(|s| s.date)
    }

    pub fn index_of(&self, date: NaiveDate, key: &RowKey) -> Option<IndexPath> {
        find_row(&self.sections, date, key)
    }

    pub fn is_first(&self, ix: IndexPath) -> bool {
        ix.section == 0 && ix.row == 0
    }
}

/// Finds `key` under `date`. When that day no longer shows the row (the event
/// moved or shrank), picks the nearest day that does.
pub fn find_row(sections: &[DaySection], date: NaiveDate, key: &RowKey) -> Option<IndexPath> {
    sections
        .iter()
        .enumerate()
        .filter_map(|(s, section)| {
            let r = section.rows.iter().position(|r| r.key == *key)?;
            Some((
                (section.date - date).num_days().abs(),
                IndexPath::new(r).section(s),
            ))
        })
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, ix)| ix)
}

fn load_earlier_button(model: Entity<CalendarModel>) -> Button {
    ghost_button("load-earlier", "Load earlier")
        .h(px(24.))
        .on_click(move |_, _, cx| model.update(cx, |m, cx| m.load_earlier(cx)))
}

fn load_later_button(model: Entity<CalendarModel>) -> Button {
    ghost_button("load-later", "Load later")
        .h(px(24.))
        .on_click(move |_, _, cx| model.update(cx, |m, cx| m.load_later(cx)))
}

/// gpui-kit's list gives every footer the height it measures for section 0,
/// so all footers share one fixed height; it doubles as the gap between days.
const FOOTER_HEIGHT: f32 = 24.;

impl ListDelegate for AgendaDelegate {
    type Item = ListItem;

    fn sections_count(&self, _: &App) -> usize {
        self.sections.len().max(1)
    }

    fn items_count(&self, section: usize, _: &App) -> usize {
        self.sections.get(section).map_or(0, |s| s.rows.len())
    }

    fn render_section_header(
        &mut self,
        section: usize,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<impl IntoElement> {
        let header = self.sections.get(section)?.header.clone();
        let model = self.model.clone();
        Some(
            h_flex()
                .w_full()
                .h(px(32.))
                .px_4()
                .items_center()
                .justify_between()
                .body_strong()
                .text_color(tokens(cx).text)
                .child(header)
                .when(section == 0, |this| this.child(load_earlier_button(model))),
        )
    }

    /// Only the last day shows "Load later": scrolling stops loading on its
    /// own at a horizon or once a page brings no new day.
    fn render_section_footer(
        &mut self,
        section: usize,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> Option<impl IntoElement> {
        let last = section + 1 == self.sections.len();
        Some(
            h_flex()
                .w_full()
                .h(px(FOOTER_HEIGHT))
                .px_3()
                .justify_center()
                .when(last, |this| {
                    this.child(load_later_button(self.model.clone()))
                }),
        )
    }

    /// With no rows the list shows neither headers nor scroll-triggered
    /// loading, so both directions get a button here.
    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        let model = self.model.clone();
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_2()
            .body()
            .text_color(tokens(cx).text_tertiary)
            .child("Nothing scheduled in this range.")
            .child(
                h_flex()
                    .gap_2()
                    .child(load_earlier_button(model.clone()))
                    .child(load_later_button(model)),
            )
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let row = self.row(ix)?.clone();
        let (main, event) = (self.main.clone(), EventRef::of_row(&row));
        Some(
            ListItem::new(("agenda-row", ix.section * 100_000 + ix.row))
                .selected(self.selected == Some(ix))
                .mx_2()
                .px_2()
                .py(px(6.))
                .child(render_row(&row, cx).on_mouse_down(
                    MouseButton::Right,
                    move |press, window, cx| {
                        // The list would take the focus from the menu.
                        cx.stop_propagation();
                        if let Some(event) = event.clone() {
                            let _ = main.update(cx, |view, cx| {
                                // The menu's commands act on the selected row.
                                view.select_row(ix, window, cx);
                                view.open_event_menu(event, press.position, window, cx)
                            });
                        }
                    },
                )),
        )
    }

    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) {
        self.selected = ix;
        cx.notify();
    }

    fn has_more(&self, cx: &App) -> bool {
        self.model.read(cx).can_auto_load_later()
    }

    fn load_more(&mut self, _: &mut Window, cx: &mut Context<ListState<Self>>) {
        self.model.update(cx, |m, cx| m.auto_load_later(cx));
    }
}

/// One line per row: gpui-kit's list needs every item the same height.
fn render_row(row: &AgendaRow, cx: &App) -> Div {
    let t = tokens(cx);
    let over = match row.times {
        Some((_, When::At(end))) => end <= clock::now(),
        _ => false,
    };
    let tint = if over {
        t.past_event(row.color)
    } else {
        t.event(row.color)
    };
    let color = rgb(tint.bar);
    let muted = row.declined || row.completed;
    h_flex()
        .w_full()
        .gap_3()
        .items_center()
        .body()
        .child(
            div()
                .w(px(112.))
                .flex_none()
                .text_color(t.text_tertiary)
                .child(row.time_label.clone()),
        )
        // Events get a bar, tasks a round check box, in the same width.
        .child(div().flex_none().w(px(14.)).child(if row.is_task {
            div()
                .size(px(14.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .border_1()
                .border_color(t.border_strong)
                .when(row.completed, |d| {
                    d.border_color(t.accent)
                        .bg(t.accent)
                        .child(icon(IconName::Check, t.on_accent).size(px(10.)))
                })
        } else {
            div()
                .ml(px(5.))
                .w(px(3.))
                .h(px(16.))
                .rounded_full()
                .bg(color)
        }))
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .body_medium()
                        .when(muted, |d| d.line_through())
                        .when(muted || over, |d| d.text_color(t.text_tertiary))
                        .child(row.title.clone()),
                )
                .when_some(row.location.clone(), |this, location| {
                    this.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(t.text_tertiary)
                            .child(crate::calls::place(&location).to_owned()),
                    )
                }),
        )
        .when(row.warning, |this| {
            this.child(
                div()
                    .flex_none()
                    .caption()
                    .text_color(t.danger_text)
                    .child("rule not understood"),
            )
        })
        .when_some(row.account_badge.clone(), |this, badge| {
            this.child(
                div()
                    .flex_none()
                    .caption()
                    .text_color(t.text_tertiary)
                    .child(badge),
            )
        })
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that brings in GPUI's `test` macro, which shadows `#[test]`.
    use chrono::NaiveDate;

    use super::find_row;
    use crate::agenda::{AgendaRow, DaySection, RowKey};

    fn key(id: &str) -> RowKey {
        RowKey::Event {
            account_id: "a".into(),
            calendar_id: "c".into(),
            event_id: id.into(),
            instance_id: id.into(),
        }
    }

    fn row(id: &str) -> AgendaRow {
        AgendaRow {
            key: key(id),
            time_label: String::new(),
            title: id.into(),
            location: None,
            color: 0,
            account_badge: None,
            declined: false,
            is_task: false,
            completed: false,
            warning: false,
            times: None,
        }
    }

    fn day(d: u32, rows: &[&str]) -> DaySection {
        DaySection {
            date: NaiveDate::from_ymd_opt(2026, 10, d).unwrap(),
            header: String::new(),
            rows: rows.iter().map(|id| row(id)).collect(),
        }
    }

    #[test]
    fn multi_day_event_keeps_the_selected_day() {
        let sections = vec![
            day(1, &["x", "trip"]),
            day(2, &["trip"]),
            day(3, &["y", "trip"]),
        ];
        let ix = find_row(&sections, sections[2].date, &key("trip")).unwrap();
        assert_eq!((ix.section, ix.row), (2, 1));
    }

    #[test]
    fn row_gone_from_its_day_falls_back_to_nearest_day() {
        let sections = vec![
            day(1, &["trip"]),
            day(2, &["y"]),
            day(4, &["trip"]),
            day(5, &["y"]),
        ];
        let ix = find_row(&sections, sections[3].date, &key("trip")).unwrap();
        assert_eq!((ix.section, ix.row), (2, 0));
        assert!(find_row(&sections, sections[0].date, &key("gone")).is_none());
    }
}
