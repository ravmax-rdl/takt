//! The quick-add card (`C`): one line of plain language becomes an event or
//! a task. What takt understands of the line fills the pills below it as it
//! is typed; what it does not understand is the title.
//!
//! Everything lives in the line. A pill is a view of the words that made it,
//! and choosing from a pill's menu writes new words in their place, so the
//! line always says what will be created. Clearing a pill puts its words back
//! into the title and stops reading them.

use std::path::{Path, PathBuf};

use chrono::{NaiveDate, TimeDelta, Utc, Weekday};
use chrono_tz::Tz;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable as _, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::Value;
use takt_store::{Store, StoreError};

use crate::clock;
use crate::draft::{DraftTime, EventDraft};
use crate::entry::{format_date, format_minutes, format_time};
use crate::habits::{self, Choice, History, Suggestion, Trigger, Words};
use crate::keys::{
    COMPOSER_CONTEXT, ComposerAccept, ComposerCalendar, ComposerDate, ComposerExpand,
    ComposerLength, ComposerNext, ComposerPrevious, ComposerReminder, ComposerRepeat,
    ComposerSwitch, ComposerTime,
};
use crate::quick::{self, Clock, Day, Kind, Mode, Off, Person, Quick};
use crate::quick_plan::{self, Defaults, Pick, PickWords};
use crate::rule::{End, start_date};
use crate::ui::controls::{
    floating_card, icon, key_hint, primary_button, segment, segmented, small_icon_button,
};
use crate::ui::editing::Preview;
use crate::ui::editor::CalendarChoice;
use crate::ui::theme::{RADIUS_MD, TextStyles as _, tokens};

pub(super) const WIDTH: f32 = 700.;
/// How many suggestions are offered.
const SUGGESTIONS: usize = 3;
/// How far back the past is read, in days.
const PAST_DAYS: i64 = 450;

/// A task list tasks can be added to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ListChoice {
    pub account_id: String,
    pub list_id: String,
    pub title: String,
}

/// What the card needs from the main view when it opens.
pub(super) struct Setup {
    pub db: PathBuf,
    pub tz: Tz,
    pub use_24h: bool,
    pub week_start: Weekday,
    /// What a new event is when nothing is said (see `MainView::usual_time`).
    pub usual: DraftTime,
    pub calendars: Vec<CalendarChoice>,
    pub lists: Vec<ListChoice>,
}

/// Where the line would put the event, for the calendar to draw.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Ghost {
    pub preview: Preview,
    pub title: String,
    pub color: u32,
}

/// What the main view is asked to send.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Request {
    Event {
        account_id: String,
        calendar_id: String,
        body: Value,
        notify_guests: bool,
        /// The day it is on, to show it there afterwards.
        day: NaiveDate,
    },
    Task {
        account_id: String,
        list_id: String,
        body: Value,
        due: Option<NaiveDate>,
    },
}

/// What the main view is asked to open instead.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Expand {
    Event {
        draft: Box<EventDraft>,
        calendar: Option<(String, String)>,
    },
    Task {
        title: String,
        due: Option<NaiveDate>,
    },
}

pub(super) enum ComposerEvent {
    /// Where the event would be. `None` shows nothing.
    Ghost(Option<Ghost>),
    Create(Request),
    Expand(Expand),
}

impl EventEmitter<ComposerEvent> for Composer {}
impl EventEmitter<DismissEvent> for Composer {}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Phase {
    Typing,
    Saving,
    /// Why the last attempt did not work. The line is kept.
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PickKind {
    Date,
    Time,
    Length,
    Repeat,
    Calendar,
    Reminder,
}

impl PickKind {
    fn kind(self) -> Kind {
        match self {
            PickKind::Date => Kind::Date,
            PickKind::Time => Kind::Time,
            PickKind::Length => Kind::Length,
            PickKind::Repeat => Kind::Repeat,
            PickKind::Calendar => Kind::Calendar,
            PickKind::Reminder => Kind::Reminder,
        }
    }
}

struct Picker {
    kind: PickKind,
    items: Vec<PickItem>,
    selected: usize,
}

struct PickItem {
    pick: Pick,
    /// A calendar's colour.
    color: Option<u32>,
    chosen: bool,
}

struct Completion {
    trigger: Trigger,
    choices: Vec<Choice>,
    selected: usize,
}

/// A suggestion as it is shown, and the line taking it makes.
struct Offer {
    label: String,
    line: String,
}

pub(super) struct Composer {
    setup: Setup,
    mode: Mode,
    input: Entity<InputState>,
    /// Holds the keyboard while a menu is open.
    focus: FocusHandle,
    history: History,
    people: Vec<Person>,
    places: Vec<String>,
    /// Words that were cleared with their pill, not to be read again while
    /// they stay in the line.
    cleared: Vec<(Mode, Kind, String)>,
    quick: Quick,
    offers: Vec<Offer>,
    completion: Option<Completion>,
    /// The line a completion was closed for.
    completion_closed_for: Option<String>,
    picker: Option<Picker>,
    phase: Phase,
    last_ghost: Option<Option<Ghost>>,
    _subscriptions: Vec<Subscription>,
    _history: Task<()>,
}

fn read_history(db: &Path, tz: Tz) -> Result<History, StoreError> {
    let store = Store::open_read_only(db)?;
    let since = clock::now() - TimeDelta::days(PAST_DAYS);
    Ok(History::new(
        &store.past_events(since, 4000)?,
        &store.tasks_all()?,
        tz,
    ))
}

fn placeholder(mode: Mode) -> &'static str {
    match mode {
        Mode::Event => "Lunch with Sam tomorrow at 1pm for 1h",
        Mode::Task => "Buy milk tomorrow",
    }
}

/// The calendar's own name: the label also names the account when there are
/// several.
fn short_name(label: &str) -> String {
    label.split(" · ").next().unwrap_or(label).to_owned()
}

fn weekday_name(day: Weekday) -> String {
    format!("{day}").to_lowercase()
}

fn day_label(first: NaiveDate, last: NaiveDate, today: NaiveDate) -> String {
    use chrono::Datelike as _;
    if first != last {
        let from = if first.month() == last.month() {
            first.format("%-d").to_string()
        } else {
            first.format("%-d %b").to_string()
        };
        return format!("{from}–{}", last.format("%-d %b"));
    }
    match (first - today).num_days() {
        0 => "Today".into(),
        1 => "Tomorrow".into(),
        2..=6 => first.format("%A").to_string(),
        _ if first.year() == today.year() => first.format("%a %-d %b").to_string(),
        _ => format_date(first),
    }
}

fn replace_range(text: &str, range: &std::ops::Range<usize>, with: &str) -> String {
    format!("{}{}{}", &text[..range.start], with, &text[range.end..])
}

impl Composer {
    pub fn new(setup: Setup, mode: Mode, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder(mode)));
        let subscriptions =
            vec![
                cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
                    match event {
                        InputEvent::Change => this.on_change(window, cx),
                        InputEvent::PressEnter { .. } => this.enter(window, cx),
                        _ => {}
                    }
                }),
            ];
        let (db, tz) = (setup.db.clone(), setup.tz);
        let job = cx.background_spawn(async move { read_history(&db, tz) });
        let history = cx.spawn(async move |this, cx| {
            let loaded = job.await;
            let _ = this.update(cx, |this, cx| match loaded {
                Ok(history) => this.learned(history, cx),
                Err(error) => tracing::error!(%error, "cannot read the past for suggestions"),
            });
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        let mut card = Composer {
            quick: Quick {
                mode,
                title: String::new(),
                parts: Vec::new(),
                day: None,
                clock: None,
                length: None,
                repeat: None,
                place: None,
                guests: Vec::new(),
                calendar: None,
                reminder: None,
                meet: false,
                all_day: false,
            },
            setup,
            mode,
            input,
            focus: cx.focus_handle(),
            history: History::default(),
            people: Vec::new(),
            places: Vec::new(),
            cleared: Vec::new(),
            offers: Vec::new(),
            completion: None,
            completion_closed_for: None,
            picker: None,
            phase: Phase::Typing,
            last_ghost: None,
            _subscriptions: subscriptions,
            _history: history,
        };
        card.reread(cx);
        card
    }

    /// Whether the event is on whole days, which the card would hide if it
    /// were over the strip they are drawn in.
    pub fn is_all_day(&self) -> bool {
        matches!(
            self.last_ghost,
            Some(Some(Ghost {
                preview: Preview::Day(_),
                ..
            }))
        )
    }

    /// Says where the event is again, to a main view that has just begun to
    /// listen.
    pub fn announce(&mut self, cx: &mut Context<Self>) {
        self.last_ghost = None;
        self.emit_ghost(cx);
    }

    /// The past has been read.
    fn learned(&mut self, history: History, cx: &mut Context<Self>) {
        self.people = history.people();
        self.places = history.places();
        self.history = history;
        self.reread(cx);
    }

    // ---- the line ----

    fn text(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    fn names(&self) -> Vec<String> {
        match self.mode {
            Mode::Event => {
                let shorts: Vec<String> = self
                    .setup
                    .calendars
                    .iter()
                    .map(|c| short_name(&c.label))
                    .collect();
                let normal = |name: &str| -> String {
                    name.to_lowercase()
                        .chars()
                        .filter(|c| c.is_alphanumeric())
                        .collect()
                };
                // The account tells two of one name apart.
                self.setup
                    .calendars
                    .iter()
                    .zip(&shorts)
                    .map(|(c, short)| {
                        let twins = shorts
                            .iter()
                            .filter(|other| normal(other) == normal(short))
                            .count();
                        if twins > 1 {
                            c.label.clone()
                        } else {
                            short.clone()
                        }
                    })
                    .collect()
            }
            Mode::Task => self.setup.lists.iter().map(|l| l.title.clone()).collect(),
        }
    }

    fn today(&self) -> NaiveDate {
        clock::now().with_timezone(&self.setup.tz).date_naive()
    }

    fn defaults(&self) -> Defaults {
        Defaults {
            tz: self.setup.tz,
            today: self.today(),
            now: clock::now().with_timezone(&self.setup.tz).time(),
            usual: self.setup.usual,
        }
    }

    fn off(&self) -> Off {
        self.cleared
            .iter()
            .filter(|(mode, _, _)| *mode == self.mode)
            .fold(Off::default(), |off, (_, kind, _)| off.with(*kind))
    }

    /// The calendar or list the line picks, else the usual one.
    fn target(&self) -> Option<usize> {
        self.quick.calendar.or(match self.mode {
            Mode::Event => self.setup.calendars.iter().position(|c| c.primary).or(
                if self.setup.calendars.is_empty() {
                    None
                } else {
                    Some(0)
                },
            ),
            Mode::Task => (!self.setup.lists.is_empty()).then_some(0),
        })
    }

    fn color(&self) -> u32 {
        match self.mode {
            Mode::Event => self
                .target()
                .and_then(|ix| self.setup.calendars.get(ix))
                .map_or(crate::agenda::DEFAULT_COLOR, |c| c.color),
            Mode::Task => crate::agenda::DEFAULT_COLOR,
        }
    }

    /// Reads the line again and what hangs on it: the pills, the
    /// suggestions, the word being finished and the ghost on the calendar.
    fn reread(&mut self, cx: &mut Context<Self>) {
        let text = self.text(cx);
        // Words that are gone are read again if they come back.
        self.cleared.retain(|(mode, _, words)| {
            *mode != self.mode || text.to_lowercase().contains(&words.to_lowercase())
        });
        let names = self.names();
        let defaults = self.defaults();
        let context = quick::Context {
            mode: self.mode,
            today: defaults.today,
            now: defaults.now,
            week_start: self.setup.week_start,
            calendars: &names,
            people: &self.people,
            places: &self.places,
            off: self.off(),
        };
        self.quick = quick::read(&text, &context);
        self.offers = self.offers_for(&text, &names);
        let caret = self.input.read(cx).cursor();
        self.completion = (self.completion_closed_for.as_deref() != Some(text.as_str()))
            .then(|| habits::trigger(&text, caret, self.mode))
            .flatten()
            .and_then(|trigger| {
                let calendars: Vec<(String, String)> = names
                    .iter()
                    .enumerate()
                    .filter_map(|(ix, name)| {
                        Some((name.clone(), quick::calendar_word(&names, ix)?))
                    })
                    .collect();
                let choices = self.history.choices(&trigger, &calendars);
                (!choices.is_empty()).then_some(Completion {
                    trigger,
                    choices,
                    selected: 0,
                })
            });
        self.emit_ghost(cx);
        cx.notify();
    }

    fn offers_for(&self, text: &str, names: &[String]) -> Vec<Offer> {
        let off = self.off();
        self.history
            .suggest(&self.quick.title, self.mode, SUGGESTIONS + 2)
            .iter()
            .filter_map(|suggestion| {
                let (label, words) = self.describe(suggestion, names);
                let line = habits::take(text, &self.quick, off, &suggestion.title, &words);
                (line.trim() != text.trim()).then_some(Offer { label, line })
            })
            .take(SUGGESTIONS)
            .collect()
    }

    /// A suggestion in a few words, and the words it adds to a line.
    fn describe(&self, suggestion: &Suggestion, names: &[String]) -> (String, Words) {
        let said = |kind| self.quick.has(kind) || self.off().has(kind);
        let mut label = vec![suggestion.title.clone()];
        let mut words = Words::default();
        if !said(Kind::Date)
            && let Some(day) = suggestion.weekday
        {
            words.weekday = Some(weekday_name(day));
            label.push(day.to_string());
        }
        if !said(Kind::Time)
            && !self.quick.all_day
            && let Some(start) = suggestion.start
        {
            words.time = Some(quick::time_words(start));
            label.push(format_time(start, self.setup.use_24h));
        }
        if !said(Kind::Length)
            && !said(Kind::Time)
            && let Some(minutes) = suggestion.length
        {
            words.length = Some(quick::length_words(minutes));
            label.push(format_minutes(minutes));
        }
        if !said(Kind::Calendar)
            && let Some((account, id)) = &suggestion.calendar
        {
            let ix = match self.mode {
                Mode::Event => self
                    .setup
                    .calendars
                    .iter()
                    .position(|c| c.account_id == *account && c.calendar_id == *id),
                Mode::Task => self
                    .setup
                    .lists
                    .iter()
                    .position(|l| l.account_id == *account && l.list_id == *id),
            };
            if let Some(ix) = ix
                && Some(ix) != self.target()
                && let Some(word) = quick::calendar_word(names, ix)
            {
                words.calendar = Some(word);
                label.push(names[ix].clone());
            }
        }
        if !said(Kind::Place)
            && let Some(place) = &suggestion.place
        {
            words.place = Some(format!("at {place}"));
            label.push(place.clone());
        }
        if !said(Kind::Guests) && !suggestion.guests.is_empty() {
            let emails: Vec<&str> = suggestion.guests.iter().map(|g| g.email.as_str()).collect();
            words.guests = Some(format!("with {}", emails.join(" and ")));
            let first = &suggestion.guests[0];
            let who = first.name.split_whitespace().next().unwrap_or(&first.email);
            label.push(match suggestion.guests.len() {
                1 => who.to_owned(),
                n => format!("{who} +{}", n - 1),
            });
        }
        (label.join(" · "), words)
    }

    fn on_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.text(cx);
        // A line that starts with "task " is a task.
        if self.mode == Mode::Event && self.phase != Phase::Saving {
            let lower = text.to_lowercase();
            if let Some(rest) = ["task ", "todo "]
                .iter()
                .find_map(|word| lower.starts_with(word).then(|| &text[word.len()..]))
            {
                let rest = rest.to_owned();
                self.switch_to(Mode::Task, window, cx);
                self.input
                    .update(cx, |input, cx| input.replace_all(rest, window, cx));
            }
        }
        if matches!(self.phase, Phase::Failed(_)) {
            self.phase = Phase::Typing;
        }
        self.reread(cx);
    }

    /// Event or task, keeping the line.
    pub fn switch_to(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        // A create on its way is for this kind; changing it would let the
        // same line go out again.
        if self.mode == mode || self.phase == Phase::Saving {
            return;
        }
        self.mode = mode;
        self.picker = None;
        self.completion = None;
        self.phase = Phase::Typing;
        self.input.update(cx, |input, cx| {
            input.set_placeholder(placeholder(mode), window, cx)
        });
        self.reread(cx);
    }

    /// Puts `text` in the line, the caret at `caret` (a byte offset).
    fn set_text(
        &mut self,
        text: String,
        caret: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.input.update(cx, |input, cx| {
            input.replace_all(text, window, cx);
            input.set_selected_range(caret..caret, cx);
        });
        self.reread(cx);
    }

    // ---- the ghost ----

    fn emit_ghost(&mut self, cx: &mut Context<Self>) {
        let ghost = (self.mode == Mode::Event).then(|| {
            let draft = quick_plan::plan_event(&self.quick, &self.defaults());
            let preview = match draft.time {
                DraftTime::Timed { start, end, .. } => Preview::Timed { start, end },
                DraftTime::AllDay { first, .. } => Preview::Day(first),
            };
            Ghost {
                preview,
                title: if self.quick.title.is_empty() {
                    "New event".to_owned()
                } else {
                    self.quick.title.clone()
                },
                color: self.color(),
            }
        });
        if self.last_ghost.as_ref() != Some(&ghost) {
            self.last_ghost = Some(ghost.clone());
            cx.emit(ComposerEvent::Ghost(ghost));
        }
    }

    // ---- keys ----

    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.completion.is_some() {
            return self.accept_completion(window, cx);
        }
        self.create(window, cx);
    }

    fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.completion.is_some() {
            return self.accept_completion(window, cx);
        }
        if !self.offers.is_empty() {
            self.take_offer(0, window, cx);
        }
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        if let Some(completion) = &mut self.completion {
            let last = completion.choices.len() as isize - 1;
            completion.selected = (completion.selected as isize + by).clamp(0, last) as usize;
            cx.notify();
        }
    }

    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.picker.is_some() {
            return self.close_picker(window, cx);
        }
        if self.completion.is_some() {
            self.completion = None;
            self.completion_closed_for = Some(self.text(cx));
            cx.notify();
            return;
        }
        cx.emit(DismissEvent);
    }

    fn accept_completion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(completion) = self.completion.take() else {
            return;
        };
        let Some(choice) = completion.choices.get(completion.selected) else {
            return;
        };
        let text = self.text(cx);
        let range = completion.trigger.range;
        // A space after, so that the next word starts a new one.
        let line = replace_range(&text, &range, &format!("{} ", choice.insert));
        let caret = range.start + choice.insert.len() + 1;
        self.set_text(line, caret, window, cx);
    }

    fn take_offer(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(offer) = self.offers.get(ix) else {
            return;
        };
        let line = offer.line.clone();
        let caret = line.len();
        self.set_text(line, caret, window, cx);
    }

    fn toggle_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mode = match self.mode {
            Mode::Event => Mode::Task,
            Mode::Task => Mode::Event,
        };
        self.switch_to(mode, window, cx);
    }

    // ---- the menus of the pills ----

    fn open_picker(&mut self, kind: PickKind, window: &mut Window, cx: &mut Context<Self>) {
        let today = self.today();
        let names = self.names();
        let target = self.target();
        let mut origins: Vec<usize> = Vec::new();
        let (picks, colors): (Vec<Pick>, Vec<Option<u32>>) = match kind {
            PickKind::Date => (quick_plan::day_picks(today), Vec::new()),
            PickKind::Time => (quick_plan::time_picks(self.setup.use_24h), Vec::new()),
            PickKind::Length => (quick_plan::length_picks(), Vec::new()),
            PickKind::Repeat => (quick_plan::repeat_picks(), Vec::new()),
            PickKind::Reminder => (quick_plan::reminder_picks(), Vec::new()),
            PickKind::Calendar => {
                // A row is left out when it has no word; the colours and the
                // chosen one follow the rows that are left.
                let (kept, picks): (Vec<usize>, Vec<Pick>) = names
                    .iter()
                    .enumerate()
                    .filter_map(|(ix, name)| {
                        Some((
                            ix,
                            Pick {
                                label: name.clone(),
                                hint: String::new(),
                                words: PickWords::Say(quick::calendar_word(&names, ix)?),
                            },
                        ))
                    })
                    .unzip();
                let colors = match self.mode {
                    Mode::Event => kept
                        .iter()
                        .map(|ix| self.setup.calendars.get(*ix).map(|c| c.color))
                        .collect(),
                    Mode::Task => Vec::new(),
                };
                origins = kept;
                (picks, colors)
            }
        };
        if picks.is_empty() {
            return;
        }
        let draft = quick_plan::plan_event(&self.quick, &self.defaults());
        let defaults = self.defaults();
        let reading = quick::Context {
            week_start: self.setup.week_start,
            ..quick::Context::new(self.mode, defaults.today, defaults.now)
        };
        let items: Vec<PickItem> = picks
            .into_iter()
            .enumerate()
            .map(|(ix, pick)| {
                let chosen = match (kind, &pick.words) {
                    (PickKind::Calendar, _) => target == origins.get(ix).copied(),
                    (PickKind::Time, PickWords::AllDay) => draft.time.is_all_day(),
                    (_, PickWords::Clear) => !self.quick.has(kind.kind()),
                    (_, PickWords::Say(words)) => {
                        let said = quick::read(&format!("x {words}"), &reading);
                        match (kind, &draft.time) {
                            (PickKind::Date, time) => {
                                said.day.map(|d| d.first()) == Some(start_date(time))
                            }
                            (PickKind::Time, DraftTime::Timed { start, .. }) => {
                                matches!(said.clock, Some(Clock::At(t)) if t == start.time())
                            }
                            (PickKind::Length, DraftTime::Timed { start, end, .. }) => {
                                said.length == Some((*end - *start).num_minutes())
                            }
                            (PickKind::Repeat, _) => {
                                said.repeat.is_some() && said.repeat == self.quick.repeat
                            }
                            (PickKind::Reminder, _) => {
                                said.reminder.is_some() && said.reminder == self.quick.reminder
                            }
                            _ => false,
                        }
                    }
                    _ => false,
                };
                PickItem {
                    color: colors.get(ix).copied().flatten(),
                    chosen,
                    pick,
                }
            })
            .collect();
        let selected = items.iter().position(|i| i.chosen).unwrap_or(0);
        self.picker = Some(Picker {
            kind,
            items,
            selected,
        });
        self.completion = None;
        // The line must not get the digits and arrows.
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn close_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.picker.take().is_some() {
            self.input.update(cx, |input, cx| input.focus(window, cx));
            cx.notify();
        }
    }

    fn choose(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = self.picker.take() else {
            return;
        };
        let Some(item) = picker.items.get(ix) else {
            self.picker = Some(picker);
            return;
        };
        let (kind, words) = (picker.kind.kind(), item.pick.words.clone());
        self.input.update(cx, |input, cx| input.focus(window, cx));
        self.write_words(kind, words, window, cx);
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(picker) = &mut self.picker else {
            return;
        };
        let last = picker.items.len().saturating_sub(1);
        let key = event.keystroke.key.as_str();
        let digit = match key {
            "0" => Some(9),
            k if k.len() == 1 => k.parse::<usize>().ok().and_then(|n| n.checked_sub(1)),
            _ => None,
        };
        match key {
            "down" => picker.selected = (picker.selected + 1).min(last),
            "up" => picker.selected = picker.selected.saturating_sub(1),
            "enter" => {
                let ix = picker.selected;
                return self.choose(ix, window, cx);
            }
            "escape" => return self.close_picker(window, cx),
            "backspace" | "delete" => {
                // Leaves out what the pill has read, from the keyboard.
                let kind = picker.kind.kind();
                if self.quick.has(kind) || (kind == Kind::Time && self.quick.has(Kind::AllDay)) {
                    self.close_picker(window, cx);
                    return self.clear(kind, window, cx);
                }
                return;
            }
            _ => match digit.filter(|ix| *ix <= last) {
                Some(ix) => return self.choose(ix, window, cx),
                None => return,
            },
        }
        cx.notify();
    }

    /// Writes `words` in the place of what the line said of `kind`, or at its
    /// end when it said nothing; with `Clear`, stops reading it.
    fn write_words(
        &mut self,
        kind: Kind,
        words: PickWords,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = self.text(cx);
        match words {
            PickWords::Clear => self.clear(kind, window, cx),
            PickWords::Say(words) => {
                self.forget(kind);
                let mut edits: Vec<(Kind, String)> = vec![(kind, words)];
                // A time or a length is for a timed event: what says the
                // line is not one has to go, or the pick does nothing.
                if matches!(kind, Kind::Time | Kind::Length) {
                    if self.quick.has(Kind::AllDay) {
                        self.forget(Kind::AllDay);
                        edits.push((Kind::AllDay, String::new()));
                    }
                    if let Some(Day::Span(first, _)) = self.quick.day {
                        self.forget(Kind::Date);
                        edits.push((Kind::Date, quick::day_words(first, self.today())));
                    }
                }
                // A length of its own is not a range's: the range keeps
                // its start.
                if kind == Kind::Length
                    && let Some(Clock::Between(start, _)) = self.quick.clock
                {
                    self.forget(Kind::Time);
                    edits.push((Kind::Time, quick::time_words(start)));
                }
                let line = self.rewritten(&text, &edits);
                let caret = line.len();
                self.set_text(line, caret, window, cx);
            }
            PickWords::AllDay => {
                self.forget(Kind::Time);
                self.forget(Kind::AllDay);
                // The time goes, and "all day" says so.
                let without = self.replaced(&text, Kind::Time, "");
                let line = if self.quick.all_day {
                    without
                } else {
                    format!("{} all day", without.trim_end())
                };
                let caret = line.len();
                self.set_text(line, caret, window, cx);
            }
        }
    }

    /// `text` with `words` where the line said `kind`, or after it.
    fn replaced(&self, text: &str, kind: Kind, words: &str) -> String {
        self.rewritten(text, &[(kind, words.to_owned())])
    }

    /// `text` with each of `edits` made: the words put where the line said
    /// that kind, or after it when it said nothing.
    fn rewritten(&self, text: &str, edits: &[(Kind, String)]) -> String {
        let mut changes: Vec<(std::ops::Range<usize>, &str)> = Vec::new();
        let mut added: Vec<&str> = Vec::new();
        for (kind, words) in edits {
            let mut ranges = self
                .quick
                .parts
                .iter()
                .filter(|part| part.kind == *kind)
                .map(|part| part.range.clone());
            match ranges.next() {
                // The first is replaced; later words of the kind go.
                Some(first) => {
                    changes.push((first, words));
                    changes.extend(ranges.map(|range| (range, "")));
                }
                None if !words.is_empty() => added.push(words),
                None => {}
            }
        }
        // From the end, so that the ranges stay right.
        changes.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
        let mut line = text.to_owned();
        for (range, words) in &changes {
            line = replace_range(&line, range, words);
        }
        if !changes.is_empty() {
            line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        }
        for words in added {
            line = format!("{} {words}", line.trim_end());
        }
        line.trim_start().to_owned()
    }

    fn forget(&mut self, kind: Kind) {
        let mode = self.mode;
        self.cleared.retain(|(m, k, _)| *m != mode || *k != kind);
    }

    /// Puts the words of `kind` back in the title and stops reading them.
    fn clear(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.text(cx);
        let mode = self.mode;
        let kinds: &[Kind] = match kind {
            // The time of the day and "all day" are one pill.
            Kind::Time => &[Kind::Time, Kind::AllDay],
            Kind::Date => &[Kind::Date],
            other => &[other],
        };
        for part in &self.quick.parts {
            if kinds.contains(&part.kind) {
                self.cleared
                    .push((mode, part.kind, text[part.range.clone()].to_owned()));
            }
        }
        self.input.update(cx, |input, cx| input.focus(window, cx));
        self.reread(cx);
    }

    // ---- creating ----

    fn can_create(&self) -> bool {
        self.phase != Phase::Saving
            && !self.quick.title.trim().is_empty()
            && match self.mode {
                Mode::Event => !self.setup.calendars.is_empty(),
                Mode::Task => !self.setup.lists.is_empty(),
            }
    }

    fn create(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.phase == Phase::Saving {
            return;
        }
        let fail = |this: &mut Self, why: &str, cx: &mut Context<Self>| {
            this.phase = Phase::Failed(why.to_owned());
            cx.notify();
        };
        if self.quick.title.trim().is_empty() {
            return fail(self, "Add a title first.", cx);
        }
        let Some(target) = self.target() else {
            let what = match self.mode {
                Mode::Event => "There is no calendar you can add events to.",
                Mode::Task => "There is no task list to add to yet.",
            };
            return fail(self, what, cx);
        };
        let request = match self.mode {
            Mode::Event => {
                let draft = quick_plan::plan_event(&self.quick, &self.defaults());
                if let Some(problem) = draft.problem() {
                    return fail(self, &problem, cx);
                }
                let Some(calendar) = self.setup.calendars.get(target) else {
                    return fail(self, "That calendar is not there any more.", cx);
                };
                // Names a Meet link request; Google ignores a repeat of one.
                let request_id = format!("takt-{:x}", Utc::now().timestamp_micros());
                Request::Event {
                    account_id: calendar.account_id.clone(),
                    calendar_id: calendar.calendar_id.clone(),
                    notify_guests: draft.guests.iter().any(|g| !g.is_self),
                    body: draft.insert_body(&request_id),
                    day: start_date(&draft.time),
                }
            }
            Mode::Task => {
                let plan = quick_plan::plan_task(&self.quick);
                let Some(list) = self.setup.lists.get(target) else {
                    return fail(self, "That list is not there any more.", cx);
                };
                Request::Task {
                    account_id: list.account_id.clone(),
                    list_id: list.list_id.clone(),
                    body: crate::tasks::create_body(&plan.title, "", plan.due),
                    due: plan.due,
                }
            }
        };
        self.phase = Phase::Saving;
        cx.emit(ComposerEvent::Create(request));
        cx.notify();
    }

    /// Google's answer: what went wrong, or nothing. The line is kept.
    pub fn answered(&mut self, failure: Option<String>, cx: &mut Context<Self>) {
        self.phase = match failure {
            Some(why) => Phase::Failed(why),
            None => Phase::Typing,
        };
        cx.notify();
    }

    fn expand(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        // The create on its way would make a second copy.
        if self.phase == Phase::Saving {
            return;
        }
        let expand = match self.mode {
            Mode::Event => {
                let draft = quick_plan::plan_event(&self.quick, &self.defaults());
                let calendar = self
                    .target()
                    .and_then(|ix| self.setup.calendars.get(ix))
                    .map(|c| (c.account_id.clone(), c.calendar_id.clone()));
                Expand::Event {
                    draft: Box::new(draft),
                    calendar,
                }
            }
            Mode::Task => {
                let plan = quick_plan::plan_task(&self.quick);
                Expand::Task {
                    title: plan.title,
                    due: plan.due,
                }
            }
        };
        cx.emit(ComposerEvent::Expand(expand));
    }

    /// The line, for the tests.
    #[cfg(test)]
    pub fn reading(&self) -> &Quick {
        &self.quick
    }

    #[cfg(test)]
    pub fn input_state(&self) -> &Entity<InputState> {
        &self.input
    }

    /// Why the last attempt failed.
    #[cfg(test)]
    pub fn failure(&self) -> Option<&str> {
        match &self.phase {
            Phase::Failed(why) => Some(why),
            _ => None,
        }
    }

    /// The suggestions, as shown.
    #[cfg(test)]
    pub fn offered(&self) -> Vec<String> {
        self.offers
            .iter()
            .map(|offer| offer.label.clone())
            .collect()
    }

    /// The words offered to finish the one being typed.
    #[cfg(test)]
    pub fn completions(&self) -> Vec<String> {
        self.completion
            .as_ref()
            .map(|c| {
                c.choices
                    .iter()
                    .map(|choice| choice.insert.clone())
                    .collect()
            })
            .unwrap_or_default()
    }
}

mod view;
