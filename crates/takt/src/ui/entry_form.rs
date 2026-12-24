//! The fields that change one tracked entry: title, day, start, end and
//! calendar. The entry card and the timesheet's inline edit both show it.

use chrono::{DateTime, TimeDelta, Utc};
use chrono_tz::Tz;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::InputState;
use gpui_kit::component::select::{Select, SelectState};
use gpui_kit::component::{IndexPath, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use takt_time::Entry;

use crate::draft::local_instant;
use crate::entry::{format_date, format_time, parse_date, parse_time};
use crate::ui::controls::{icon, quiet_field};
use crate::ui::theme::{TextStyles as _, tokens};
use crate::ui::timing::CalChoice;

pub(super) struct EntryForm {
    pub entry: Entry,
    pub title: Entity<InputState>,
    date: Entity<InputState>,
    start: Entity<InputState>,
    /// Not there while the entry runs: it ends when it is stopped.
    end: Option<Entity<InputState>>,
    pub calendar: Entity<SelectState<Vec<SharedString>>>,
    /// What each row of the calendar select means; `None` is "No calendar".
    choices: Vec<Option<CalChoice>>,
    /// The texts the fields began with, to tell what was touched.
    shown: [String; 3],
    tz: Tz,
}

/// A place for the entry's time to count for, by name.
fn label(choice: &Option<CalChoice>) -> SharedString {
    match choice {
        Some(choice) => choice.label.clone().into(),
        None => "No calendar".into(),
    }
}

impl EntryForm {
    pub fn new<V: 'static>(
        entry: Entry,
        calendars: &[CalChoice],
        tz: Tz,
        use_24h: bool,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Self {
        let local = |t: DateTime<Utc>| t.with_timezone(&tz).naive_local();
        let start = local(entry.start);
        let shown = [
            format_date(start.date()),
            format_time(start.time(), use_24h),
            entry
                .end
                .map(|end| format_time(local(end).time(), use_24h))
                .unwrap_or_default(),
        ];
        let input =
            |value: String, placeholder: &'static str, window: &mut Window, cx: &mut Context<V>| {
                cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(placeholder)
                        .default_value(value)
                })
            };
        let title = input(entry.title.clone(), "What did you work on?", window, cx);
        let date = input(shown[0].clone(), "Day", window, cx);
        let start_input = input(shown[1].clone(), "Start", window, cx);
        let end = entry
            .end
            .map(|_| input(shown[2].clone(), "End", window, cx));
        let mut choices: Vec<Option<CalChoice>> = vec![None];
        choices.extend(calendars.iter().cloned().map(Some));
        let current = entry
            .calendar()
            .and_then(|(account, calendar)| {
                choices.iter().position(|c| {
                    c.as_ref()
                        .is_some_and(|c| c.account_id == account && c.calendar_id == calendar)
                })
            })
            .unwrap_or(0);
        let labels: Vec<SharedString> = choices.iter().map(label).collect();
        let calendar =
            cx.new(|cx| SelectState::new(labels, Some(IndexPath::new(current)), window, cx));
        Self {
            entry,
            title,
            date,
            start: start_input,
            end,
            calendar,
            choices,
            shown,
            tz,
        }
    }

    /// The inputs besides the title.
    pub fn inputs(&self) -> Vec<Entity<InputState>> {
        let mut inputs = vec![self.date.clone(), self.start.clone()];
        inputs.extend(self.end.clone());
        inputs
    }

    pub fn focus_title(&self, window: &mut Window, cx: &mut App) {
        self.title.update(cx, |input, cx| input.focus(window, cx));
    }

    /// The calendar chosen, if one is.
    fn chosen(&self, cx: &App) -> Option<&CalChoice> {
        let row = self.calendar.read(cx).selected_index(cx)?.row;
        self.choices.get(row)?.as_ref()
    }

    /// The entry as the fields describe it, or what is wrong with them.
    /// Fields that were not touched leave their time as it was, so changing
    /// a title never moves an entry that runs over midnight.
    pub fn parse(&self, now: DateTime<Utc>, cx: &App) -> Result<Entry, String> {
        let text = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        let mut entry = self.entry.clone();
        entry.title = text(&self.title);

        let (date_text, start_text) = (text(&self.date), text(&self.start));
        let start_touched = date_text != self.shown[0] || start_text != self.shown[1];
        if start_touched {
            let today = now.with_timezone(&self.tz).date_naive();
            let date = parse_date(&date_text, today).ok_or("The day is not a date takt reads.")?;
            let time = parse_time(&start_text).ok_or("The start is not a time takt reads.")?;
            entry.start = local_instant(date.and_time(time), self.tz).with_timezone(&Utc);
            // A day moved moves the end with it.
            if let Some(end) = self.entry.end {
                let moved = (entry.start - self.entry.start).num_days();
                if date_text != self.shown[0] {
                    entry.end = Some(end + TimeDelta::days(moved));
                }
            }
        }
        if let Some(end_input) = &self.end {
            let end_text = text(end_input);
            if end_text != self.shown[2] {
                let time = parse_time(&end_text).ok_or("The end is not a time takt reads.")?;
                let day = entry.start.with_timezone(&self.tz).date_naive();
                entry.end = Some(local_instant(day.and_time(time), self.tz).with_timezone(&Utc));
            }
            if entry.end.is_some_and(|end| end <= entry.start) {
                return Err("The end is before the start.".into());
            }
        } else if entry.start > now {
            return Err("The start is in the future.".into());
        }

        let (account, calendar) = self
            .chosen(cx)
            .map(|c| (Some(c.account_id.clone()), Some(c.calendar_id.clone())))
            .unwrap_or_default();
        let chosen = account.as_deref().zip(calendar.as_deref());
        if chosen != entry.calendar() {
            // Its colour follows the calendar it counts for now.
            entry.color = None;
        }
        entry.account_id = account;
        entry.calendar_id = calendar;
        Ok(entry)
    }

    /// The fields, in a column as wide as their parent.
    pub fn view(&self, window: &Window, cx: &App) -> Div {
        let t = tokens(cx);
        let running = self.entry.is_running();
        v_flex()
            .w_full()
            .gap(px(4.))
            .child(
                div()
                    .w_full()
                    .heading()
                    .child(quiet_field(&self.title, window, cx)),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap(px(2.))
                    .items_center()
                    .child(div().w(px(124.)).child(quiet_field(&self.date, window, cx)))
                    .child(div().w(px(72.)).child(quiet_field(&self.start, window, cx)))
                    .child(icon(IconName::ArrowRight, t.text_tertiary))
                    .child(match &self.end {
                        Some(end) => div().w(px(72.)).child(quiet_field(end, window, cx)),
                        None => div()
                            .w(px(72.))
                            .px(px(8.))
                            .body()
                            .text_color(t.text_tertiary)
                            .child(if running { "Running" } else { "" }),
                    }),
            )
            .child(
                div()
                    .w_full()
                    .child(Select::new(&self.calendar).small().appearance(false)),
            )
    }
}
