//! The editor's Repeats field: the web's presets in a select, and the rows
//! of a custom rule under it.

use chrono::{Datelike as _, NaiveDate, Weekday};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::InputState;
use gpui_kit::component::select::{Select, SelectState};
use gpui_kit::component::{IndexPath, Sizable as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::entry::{format_date, parse_date};
use crate::rule::{End, Freq, On, Repeat, Rule, is_last_in_month, nth_in_month, presets};
use crate::ui::controls::quiet_field;
use crate::ui::editor::{EventEditor, choice, choices, field_row, line, property};
use crate::ui::theme::{CONTROL_HEIGHT, RADIUS_MD, TextStyles as _, tokens};

const NONE: &str = "Does not repeat";
const CUSTOM: &str = "Custom…";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EndTag {
    Never,
    On,
    After,
}

pub(crate) struct RepeatFields {
    /// The rule as chosen. The interval and the end's date or count are in
    /// their inputs until the editor is read.
    pub(crate) repeat: Repeat,
    /// The Custom rows are shown.
    pub(crate) custom: bool,
    pub(crate) select: Entity<SelectState<Vec<SharedString>>>,
    pub(crate) interval: Entity<InputState>,
    pub(crate) end: EndTag,
    pub(crate) until: Entity<InputState>,
    pub(crate) count: Entity<InputState>,
    /// The event's rule in words, for one the form cannot show.
    words: String,
    /// The day the week starts on: custom daily and weekly rules carry it
    /// as `WKST`, as the web writes them (A1).
    week_start: Weekday,
}

fn default_rule() -> Rule {
    Rule {
        freq: Freq::Weekly,
        interval: 1,
        on: On::Start,
        end: End::Never,
        week_start: None,
    }
}

/// The custom form gives daily and weekly rules a `WKST`, and no other (A1).
fn with_week_start(mut rule: Rule, first: Weekday) -> Rule {
    rule.week_start = match rule.freq {
        Freq::Daily | Freq::Weekly => rule.week_start.or(Some(first)),
        Freq::Monthly | Freq::Yearly => None,
    };
    rule
}

impl RepeatFields {
    pub(crate) fn new(
        repeat: Repeat,
        words: String,
        date: NaiveDate,
        week_start: Weekday,
        window: &mut Window,
        cx: &mut Context<EventEditor>,
    ) -> Self {
        let input = |value: &str, window: &mut Window, cx: &mut Context<EventEditor>| {
            cx.new(|cx| InputState::new(window, cx).default_value(value.to_owned()))
        };
        let select = cx.new(|cx| SelectState::new(Vec::new(), None, window, cx));
        let mut fields = Self {
            repeat: Repeat::None,
            custom: false,
            select,
            interval: input("1", window, cx),
            end: EndTag::Never,
            until: input("", window, cx),
            count: input("10", window, cx),
            words,
            week_start,
        };
        // A rule that is not one of the presets opens as Custom.
        let custom = matches!(&repeat, Repeat::Simple(rule)
            if !presets(date).iter().any(|(_, preset)| preset == rule));
        fields.set(repeat, custom, date, window, cx);
        fields
    }

    fn labels(&self, date: NaiveDate) -> Vec<SharedString> {
        if self.repeat == Repeat::Other {
            return vec![SharedString::from(self.words.clone())];
        }
        std::iter::once(NONE.to_owned())
            .chain(presets(date).into_iter().map(|(label, _)| label))
            .chain(std::iter::once(CUSTOM.to_owned()))
            .map(SharedString::from)
            .collect()
    }

    /// What the select shows for the current rule on `date`.
    pub(crate) fn label(&self, date: NaiveDate) -> String {
        match &self.repeat {
            Repeat::None => NONE.to_owned(),
            Repeat::Other => self.words.clone(),
            Repeat::Simple(_) if self.custom => CUSTOM.to_owned(),
            Repeat::Simple(rule) => presets(date)
                .into_iter()
                .find(|(_, preset)| preset == rule)
                .map_or_else(|| CUSTOM.to_owned(), |(label, _)| label),
        }
    }

    /// Rebuilds the select for `date`: the presets are named after it.
    pub(crate) fn refresh(
        &mut self,
        date: NaiveDate,
        window: &mut Window,
        cx: &mut Context<EventEditor>,
    ) {
        let labels = self.labels(date);
        let shown = self.label(date);
        let index = labels.iter().position(|label| label.as_ref() == shown);
        self.select.update(cx, |select, cx| {
            select.set_items(labels, window, cx);
            select.set_selected_index(index.map(IndexPath::new), window, cx);
        });
    }

    /// Sets the rule and fills the Custom rows' inputs from it.
    pub(crate) fn set(
        &mut self,
        repeat: Repeat,
        custom: bool,
        date: NaiveDate,
        window: &mut Window,
        cx: &mut Context<EventEditor>,
    ) {
        if let Repeat::Simple(rule) = &repeat {
            let interval = rule.interval.to_string();
            self.interval
                .update(cx, |input, cx| input.set_value(interval, window, cx));
            match rule.end {
                End::Never => self.end = EndTag::Never,
                End::Until(day) => {
                    self.end = EndTag::On;
                    self.until.update(cx, |input, cx| {
                        input.set_value(format_date(day), window, cx)
                    });
                }
                End::Count(count) => {
                    self.end = EndTag::After;
                    self.count.update(cx, |input, cx| {
                        input.set_value(count.to_string(), window, cx)
                    });
                }
            }
        }
        self.custom = custom && matches!(repeat, Repeat::Simple(_));
        self.repeat = repeat;
        self.refresh(date, window, cx);
    }

    /// The select's choice was made.
    pub(crate) fn choose(
        &mut self,
        label: &str,
        date: NaiveDate,
        window: &mut Window,
        cx: &mut Context<EventEditor>,
    ) {
        if label == NONE {
            self.set(Repeat::None, false, date, window, cx);
        } else if label == CUSTOM {
            let rule = match &self.repeat {
                Repeat::Simple(rule) => rule.clone(),
                _ => default_rule(),
            };
            let rule = with_week_start(rule, self.week_start);
            self.set(Repeat::Simple(rule), true, date, window, cx);
        } else if let Some((_, rule)) = presets(date).into_iter().find(|(l, _)| l == label) {
            self.set(Repeat::Simple(rule), false, date, window, cx);
        }
    }

    fn rule_mut(&mut self) -> Option<&mut Rule> {
        match &mut self.repeat {
            Repeat::Simple(rule) => Some(rule),
            _ => None,
        }
    }

    fn set_freq(&mut self, freq: Freq) {
        let first = self.week_start;
        if let Some(rule) = self.rule_mut() {
            rule.freq = freq;
            rule.on = On::Start;
            *rule = with_week_start(rule.clone(), first);
        }
    }

    /// Adds or removes a weekday of a weekly rule. The last one stays.
    fn toggle_day(&mut self, day: Weekday, date: NaiveDate) {
        let first = self.week_start;
        let Some(rule) = self.rule_mut() else {
            return;
        };
        let mut days = match &rule.on {
            On::Weekdays(days) => days.clone(),
            _ => vec![date.weekday()],
        };
        if days.contains(&day) {
            if days.len() == 1 {
                return;
            }
            days.retain(|d| *d != day);
        } else {
            days.push(day);
            // In week order, as the web's form lists them.
            days.sort_by_key(|d| (7 + d.num_days_from_monday() - first.num_days_from_monday()) % 7);
        }
        rule.on = if days == [date.weekday()] {
            On::Start
        } else {
            On::Weekdays(days)
        };
    }

    /// The repeat as the fields hold it, or why they cannot be read.
    pub(crate) fn current(&self, today: NaiveDate, cx: &App) -> Result<Repeat, String> {
        let Repeat::Simple(rule) = &self.repeat else {
            return Ok(self.repeat.clone());
        };
        if !self.custom {
            return Ok(self.repeat.clone());
        }
        let text = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        let mut rule = rule.clone();
        let interval = text(&self.interval);
        rule.interval = interval
            .parse::<u32>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or_else(|| format!("\"{interval}\" is not a number to repeat every."))?;
        rule.end = match self.end {
            EndTag::Never => End::Never,
            EndTag::On => {
                let until = text(&self.until);
                End::Until(parse_date(&until, today).ok_or_else(|| {
                    format!("\"{until}\" is not a date takt can read (the repeat's end).")
                })?)
            }
            EndTag::After => {
                let count = text(&self.count);
                End::Count(
                    count
                        .parse::<u32>()
                        .ok()
                        .filter(|n| *n > 0)
                        .ok_or_else(|| format!("\"{count}\" is not a number of times."))?,
                )
            }
        };
        Ok(Repeat::Simple(rule))
    }
}

const WEEK: [Weekday; 7] = [
    Weekday::Mon,
    Weekday::Tue,
    Weekday::Wed,
    Weekday::Thu,
    Weekday::Fri,
    Weekday::Sat,
    Weekday::Sun,
];

/// The week's days starting on `first`.
fn week_from(first: Weekday) -> impl Iterator<Item = Weekday> {
    let start = first.num_days_from_monday() as usize;
    (0..7).map(move |n| WEEK[(start + n) % 7])
}

fn ordinal(n: u32) -> &'static str {
    ["first", "second", "third", "fourth", "fifth"]
        .get(n as usize - 1)
        .copied()
        .unwrap_or("last")
}

/// The Repeats section of the editor, for an event starting on `date`.
pub(crate) fn render(
    editor: &EventEditor,
    date: NaiveDate,
    window: &Window,
    cx: &mut Context<EventEditor>,
) -> impl IntoElement {
    let t = tokens(cx);
    let fields = &editor.repeat;
    let week_start = fields.week_start;
    let other = fields.repeat == Repeat::Other;
    let select = Styled::h(
        Select::new(&fields.select).id("editor-repeat").small(),
        px(CONTROL_HEIGHT),
    )
    .appearance(false)
    .disabled(other);
    let select = div()
        .w_full()
        .rounded(px(RADIUS_MD))
        .hover(|s| s.bg(t.bg_hover))
        .child(select);
    let mut column =
        v_flex()
            .w_full()
            .gap(px(2.))
            .child(property("Repeats", IconName::Repeat, select, cx));
    if other {
        let note = div()
            .caption()
            .text_color(t.text_tertiary)
            .child("This rule can only be changed in Google Calendar.");
        return column.child(field_row("", note, cx));
    }
    let Repeat::Simple(rule) = &fields.repeat else {
        return column;
    };
    if !fields.custom {
        return column;
    }

    let units = [
        (Freq::Daily, "days"),
        (Freq::Weekly, "weeks"),
        (Freq::Monthly, "months"),
        (Freq::Yearly, "years"),
    ];
    column = column.child(field_row(
        "Every",
        line()
            .gap(px(2.))
            .child(
                div()
                    .w(px(40.))
                    .flex_none()
                    .child(quiet_field(&fields.interval, window, cx)),
            )
            .children(units.map(|(freq, name)| {
                choice(
                    SharedString::from(format!("editor-repeat-unit-{name}")),
                    name,
                    rule.freq == freq,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.repeat.set_freq(freq);
                    cx.notify();
                }))
            })),
        cx,
    ));
    match rule.freq {
        Freq::Weekly => {
            let chosen: Vec<Weekday> = match &rule.on {
                On::Weekdays(days) => days.clone(),
                _ => vec![date.weekday()],
            };
            column = column.child(field_row(
                "On",
                choices().children(week_from(week_start).map(|day| {
                    choice(
                        SharedString::from(format!("editor-repeat-day-{day}")),
                        day.to_string()[..2].to_owned(),
                        chosen.contains(&day),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.repeat.toggle_day(day, date);
                        cx.notify();
                    }))
                })),
                cx,
            ));
        }
        Freq::Monthly => {
            let day = date.weekday();
            let mut ways = vec![(On::Start, "day", format!("On day {}", date.day()))];
            ways.push((
                On::Nth,
                "nth",
                format!("On the {} {day}", ordinal(nth_in_month(date))),
            ));
            if is_last_in_month(date) {
                ways.push((On::Last, "last", format!("On the last {day}")));
            }
            column = column.child(field_row(
                "",
                choices().children(ways.into_iter().map(|(on, name, text)| {
                    let chosen = rule.on == on;
                    choice(
                        SharedString::from(format!("editor-repeat-monthly-{name}")),
                        text,
                        chosen,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(rule) = this.repeat.rule_mut() {
                            rule.on = on.clone();
                        }
                        cx.notify();
                    }))
                })),
                cx,
            ));
        }
        Freq::Daily | Freq::Yearly => {}
    }
    let ends = [
        (EndTag::Never, "never", "Never"),
        (EndTag::On, "on", "On"),
        (EndTag::After, "after", "After"),
    ];
    column.child(field_row(
        "Ends",
        choices()
            .children(ends.map(|(tag, name, text)| {
                choice(
                    SharedString::from(format!("editor-repeat-end-{name}")),
                    text,
                    fields.end == tag,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.repeat.end = tag;
                    cx.notify();
                }))
            }))
            .when(fields.end == EndTag::On, |row| {
                row.child(
                    div()
                        .w(px(110.))
                        .child(quiet_field(&fields.until, window, cx)),
                )
            })
            .when(fields.end == EndTag::After, |row| {
                row.child(
                    div()
                        .w(px(44.))
                        .child(quiet_field(&fields.count, window, cx)),
                )
                .child(div().px(px(4.)).caption().child("times"))
            }),
        cx,
    ))
}
