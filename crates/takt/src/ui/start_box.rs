//! What are you working on? A box over the calendar that starts the timer:
//! the event happening now first, then titles used before, to be picked by
//! arrow keys or by number, or a new title typed.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::{IndexPath, h_flex};
use gpui_kit::*;
use takt_time::{NewEntry, Recent};

use crate::agenda::DEFAULT_COLOR;
use crate::tracked::matching_recent;
use crate::ui::controls::{floating_card, icon, key_hint};
use crate::ui::main_view::MainView;
use crate::ui::theme::{TextStyles as _, tokens};

const WIDTH: f32 = 520.;
/// Titles listed at most, the event happening now not counted.
pub const MAX_RECENT: usize = 8;

/// The event that is on now.
#[derive(Debug, Clone)]
pub(super) struct NowEvent {
    pub new: NewEntry,
    pub color: u32,
    /// "10:00–11:30".
    pub when: String,
}

/// Where a row is, as a number key.
const NUMBERS: [&str; 9] = ["1", "2", "3", "4", "5", "6", "7", "8", "9"];

type Run = Rc<dyn Fn(&mut MainView, &mut Window, &mut Context<MainView>)>;

/// One row: what it shows, and what picking it does.
struct Row {
    title: SharedString,
    /// The calendar's colour, or none for a title typed.
    color: Option<u32>,
    aside: SharedString,
    icon: Option<IconName>,
    run: Run,
}

pub(super) struct StartBox {
    main: WeakEntity<MainView>,
    state: Entity<CommandState>,
    now: Option<NowEvent>,
    recent: Vec<Recent>,
    /// The name and colour of each calendar, for the rows.
    calendars: Vec<(String, String, String, u32)>,
    query: String,
    took_focus: bool,
}

impl EventEmitter<DismissEvent> for StartBox {}

impl StartBox {
    pub fn new(
        main: WeakEntity<MainView>,
        now: Option<NowEvent>,
        recent: Vec<Recent>,
        calendars: Vec<(String, String, String, u32)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let state = cx.new(|cx| CommandState::new(window, cx));
        Self {
            main,
            state,
            now,
            recent,
            calendars,
            query: String::new(),
            took_focus: false,
        }
    }

    /// The name and colour of a calendar.
    fn calendar(
        &self,
        account: &Option<String>,
        calendar: &Option<String>,
    ) -> Option<(String, u32)> {
        let (account, calendar) = (account.as_ref()?, calendar.as_ref()?);
        self.calendars
            .iter()
            .find(|(a, c, _, _)| a == account && c == calendar)
            .map(|(_, _, name, color)| (name.clone(), *color))
    }

    /// The rows in groups, in the order they are listed.
    fn groups(&self) -> Vec<(&'static str, Vec<Row>)> {
        let start = |new: NewEntry| -> Run {
            Rc::new(move |main, window, cx| main.start_timer(new.clone(), window, cx))
        };
        let mut groups = Vec::new();
        let typed = self.query.trim();
        if !typed.is_empty() {
            groups.push((
                "Track",
                vec![Row {
                    title: format!("Track “{typed}”").into(),
                    color: None,
                    aside: "".into(),
                    icon: Some(IconName::Play),
                    run: start(NewEntry::titled(typed)),
                }],
            ));
        }
        if let Some(now) = &self.now
            && crate::search::matches_words(typed, &now.new.title)
        {
            groups.push((
                "Happening now",
                vec![Row {
                    title: now.new.title.clone().into(),
                    color: Some(now.color),
                    aside: now.when.clone().into(),
                    icon: None,
                    run: start(now.new.clone()),
                }],
            ));
        }
        let recent: Vec<Row> = matching_recent(&self.recent, typed)
            .into_iter()
            .take(MAX_RECENT)
            .map(|recent| {
                let calendar = self.calendar(&recent.account_id, &recent.calendar_id);
                Row {
                    title: recent.title.clone().into(),
                    color: recent
                        .color
                        .or_else(|| calendar.as_ref().map(|(_, color)| *color)),
                    aside: calendar.map(|(name, _)| name).unwrap_or_default().into(),
                    icon: None,
                    run: start(recent.to_new()),
                }
            })
            .collect();
        if !recent.is_empty() {
            groups.push(("Recent", recent));
        }
        groups
    }

    fn set_query(&mut self, query: &str, cx: &mut Context<Self>) {
        self.query = query.to_owned();
        cx.notify();
    }

    /// Closes the box, then starts what was picked.
    fn run(&self, run: Run, window: &mut Window, cx: &mut Context<Self>) {
        let main = self.main.clone();
        window.defer(cx, move |window, cx| {
            let _ = main.update(cx, |main, cx| {
                main.close_overlay(window, cx);
                run(main, window, cx);
            });
        });
    }

    /// A number key picks that row, while nothing is typed.
    fn pick_number(&mut self, number: usize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.query.trim().is_empty() || number == 0 {
            return false;
        }
        let row = self
            .groups()
            .into_iter()
            .flat_map(|(_, rows)| rows)
            .nth(number - 1);
        match row {
            Some(row) => {
                self.run(row.run, window, cx);
                true
            }
            None => false,
        }
    }
}

fn row_item(row: &Row, number: Option<&'static str>) -> CommandItem {
    let (title, color, aside, name) = (row.title.clone(), row.color, row.aside.clone(), row.icon);
    CommandItem::new().child(move |_, cx| {
        let t = tokens(cx);
        h_flex()
            .w_full()
            .h(px(22.))
            .gap(px(10.))
            .items_center()
            .body()
            .text_color(t.text)
            .child(
                div()
                    .flex_none()
                    .w(px(16.))
                    .flex()
                    .justify_center()
                    .child(match (name, color) {
                        (Some(name), _) => icon(name, t.text_tertiary).into_any_element(),
                        (None, color) => div()
                            .size(px(10.))
                            .rounded_full()
                            .bg(rgb(t.event(color.unwrap_or(DEFAULT_COLOR)).bar))
                            .into_any_element(),
                    }),
            )
            .child(div().flex_1().min_w_0().truncate().child(title.clone()))
            .child(
                div()
                    .flex_none()
                    .max_w(px(160.))
                    .truncate()
                    .caption()
                    .text_color(t.text_tertiary)
                    .child(aside.clone()),
            )
            .children(number.map(|number| key_hint(number, cx)))
    })
}

impl Render for StartBox {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.took_focus {
            self.took_focus = true;
            self.state.update(cx, |state, cx| state.focus(window, cx));
        }
        let t = tokens(cx);
        let numbered = self.query.trim().is_empty();
        let mut command = Command::new(&self.state)
            .filterable(false)
            .bordered(false)
            .bg(transparent_black())
            .placeholder("What are you working on?")
            .max_h(px(380.))
            .empty(move |_, _, _| {
                div()
                    .py_6()
                    .w_full()
                    .text_center()
                    .body()
                    .text_color(t.text_tertiary)
                    .child("Type what you are working on")
            });
        let mut runs: Vec<Vec<Run>> = Vec::new();
        let mut number = 0;
        for (heading, rows) in self.groups() {
            let items: Vec<CommandItem> = rows
                .iter()
                .map(|row| {
                    let key = (numbered && number < NUMBERS.len()).then(|| NUMBERS[number]);
                    number += 1;
                    row_item(row, key)
                })
                .collect();
            command = command.group(CommandGroup::new().label(heading).items(items));
            runs.push(rows.into_iter().map(|row| row.run).collect());
        }
        let (querying, confirming, cancelling) = (
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
        );
        let command = command
            .on_query(move |query, _, cx| {
                let _ = querying.update(cx, |start, cx| start.set_query(query, cx));
            })
            .on_confirm(move |ix: IndexPath, window, cx| {
                let run = runs.get(ix.section).and_then(|group| group.get(ix.row));
                if let Some(run) = run.cloned() {
                    let _ = confirming.update(cx, |start, cx| start.run(run, window, cx));
                }
            })
            .on_cancel(move |_, cx| {
                let _ = cancelling.update(cx, |_, cx| cx.emit(DismissEvent));
            });
        floating_card(cx)
            .id("start-box")
            .w(px(WIDTH))
            .max_w_full()
            .overflow_hidden()
            // Before the input hears it: a digit is a pick while nothing is
            // typed, and text once something is.
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let keystroke = &event.keystroke;
                if keystroke.modifiers.modified() {
                    return;
                }
                if let Ok(number) = keystroke.key.parse::<usize>()
                    && this.pick_number(number, window, cx)
                {
                    cx.stop_propagation();
                }
            }))
            .child(command)
            .test_support()
    }
}
