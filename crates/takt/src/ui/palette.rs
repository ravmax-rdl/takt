//! The palette (Ctrl+K): finds events, goes to a date, and runs any command.
//! Each command shows its own key, so the palette also teaches the keys.

use std::path::PathBuf;
use std::rc::Rc;

use chrono::NaiveDate;
use chrono_tz::Tz;
use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::{IndexPath, h_flex};
use gpui_kit::*;

use crate::appearance::Mode;
use crate::clock;
use crate::entry::parse_date;
use crate::model::CalendarModel;
use crate::quick::Mode as ComposeMode;
use crate::search::{FoundEvent, find_events, matches_words};
use crate::ui::controls::{floating_card, icon, key_hint};
use crate::ui::look;
use crate::ui::main_view::MainView;
use crate::ui::theme::{TextStyles as _, tokens};
use crate::view::ViewKind;

const WIDTH: f32 = 600.;
/// Events listed at most.
const MAX_EVENTS: usize = 8;
/// Fewer letters than this match too much to be worth a search.
const MIN_LETTERS: usize = 2;

type Run = Rc<dyn Fn(&mut MainView, &mut Window, &mut Context<MainView>)>;

/// One command: what it is called, what else finds it, and what it does.
struct Entry {
    icon: IconName,
    label: SharedString,
    /// More words that find it.
    also: &'static str,
    key: Option<&'static str>,
    run: Run,
}

impl Entry {
    fn new(
        icon: IconName,
        label: impl Into<SharedString>,
        also: &'static str,
        key: impl Into<Option<&'static str>>,
        run: impl Fn(&mut MainView, &mut Window, &mut Context<MainView>) + 'static,
    ) -> Self {
        Self {
            icon,
            label: label.into(),
            also,
            key: key.into(),
            run: Rc::new(run),
        }
    }
}

pub(super) struct Palette {
    main: WeakEntity<MainView>,
    state: Entity<CommandState>,
    db: PathBuf,
    tz: Tz,
    use_24h: bool,
    today: NaiveDate,
    query: String,
    events: Vec<FoundEvent>,
    /// The search under way; a newer one replaces (cancels) it.
    search: Option<Task<()>>,
    took_focus: bool,
}

impl EventEmitter<DismissEvent> for Palette {}

impl Palette {
    pub fn new(
        main: WeakEntity<MainView>,
        model: &Entity<CalendarModel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let state = cx.new(|cx| CommandState::new(window, cx));
        let model = model.read(cx);
        Self {
            main,
            state,
            db: model.db().to_path_buf(),
            tz: model.tz,
            use_24h: model.snapshot.use_24h,
            today: model.today(),
            query: String::new(),
            events: Vec::new(),
            search: None,
            took_focus: false,
        }
    }

    /// What the search holds.
    #[cfg(test)]
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Opens with `query` typed in, as if it had been typed.
    pub fn start_with(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        let typed = query.to_owned();
        self.state
            .update(cx, |state, cx| state.set_query(typed, window, cx));
        self.set_query(query, window, cx);
    }

    fn set_query(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.query = query.trim().to_owned();
        cx.notify();
        if self.query.chars().count() < MIN_LETTERS {
            self.events.clear();
            self.search = None;
            self.state
                .update(cx, |state, cx| state.set_loading(false, window, cx));
            return;
        }
        let (db, text, tz, use_24h) = (self.db.clone(), self.query.clone(), self.tz, self.use_24h);
        let found = cx.background_spawn(async move {
            find_events(&db, &text, clock::now(), tz, use_24h, MAX_EVENTS)
        });
        self.state
            .update(cx, |state, cx| state.set_loading(true, window, cx));
        // The events of the query before stay until the new ones are there,
        // so the list does not jump on every letter.
        self.search = Some(cx.spawn_in(window, async move |this, cx| {
            let found = found.await;
            let _ = this.update_in(cx, |palette, window, cx| {
                palette.search = None;
                palette.events = found.unwrap_or_else(|error| {
                    tracing::error!(%error, "cannot search the cache");
                    Vec::new()
                });
                palette
                    .state
                    .update(cx, |state, cx| state.set_loading(false, window, cx));
                cx.notify();
            });
        }));
    }

    /// The groups to list, each with its heading.
    fn groups(&self, cx: &App) -> Vec<(&'static str, Vec<Entry>)> {
        let mut groups = Vec::new();
        if let Some(date) = parse_date(&self.query, self.today) {
            groups.push(("Go to", vec![go_to(date)]));
        }
        let commands: Vec<_> = self
            .main
            .upgrade()
            .map(|main| commands(main.read(cx), cx))
            .unwrap_or_default()
            .into_iter()
            .filter(|entry| matches_words(&self.query, &format!("{} {}", entry.label, entry.also)))
            .collect();
        groups.push(("Commands", commands));
        // Themes only once something is typed: they would bury the rest.
        if !self.query.is_empty() {
            let themes = themes(cx)
                .into_iter()
                .filter(|entry| {
                    matches_words(&self.query, &format!("{} {}", entry.label, entry.also))
                })
                .collect();
            groups.push(("Appearance", themes));
        }
        groups.retain(|(_, entries): &(_, Vec<Entry>)| !entries.is_empty());
        groups
    }

    /// Closes the palette, then does what was picked: some commands move the
    /// focus themselves.
    fn run(&self, run: Run, window: &mut Window, cx: &mut Context<Self>) {
        let main = self.main.clone();
        window.defer(cx, move |window, cx| {
            let _ = main.update(cx, |main, cx| {
                main.close_overlay(window, cx);
                run(main, window, cx);
            });
        });
    }
}

fn go_to(date: NaiveDate) -> Entry {
    Entry::new(
        IconName::CalendarDays,
        date.format("%A, %-d %B %Y").to_string(),
        "",
        None,
        move |main, window, cx| main.go_to(date, window, cx),
    )
}

fn open_event(event: &FoundEvent) -> Run {
    let (key, date) = (event.key.clone(), event.date);
    Rc::new(move |main, window, cx| main.reveal_event(key.clone(), date, window, cx))
}

/// Every command that makes sense right now.
fn commands(main: &MainView, cx: &App) -> Vec<Entry> {
    let shown = main.model().read(cx).view();
    let mut entries = vec![
        Entry::new(
            IconName::Plus,
            "New event",
            "create add quick",
            "C",
            |main, window, cx| main.open_composer(ComposeMode::Event, window, cx),
        ),
        Entry::new(
            IconName::ListTodo,
            "New task",
            "create add todo quick",
            None,
            |main, window, cx| main.open_composer(ComposeMode::Task, window, cx),
        ),
        Entry::new(
            IconName::Pencil,
            "New event in the editor",
            "create add full form",
            "Shift C",
            |main, window, cx| main.new_event(None, window, cx),
        ),
    ];
    entries.push(Entry::new(
        IconName::Video,
        "Join next call",
        "meeting video zoom meet teams",
        "O",
        |main, window, cx| main.join_next_call(window, cx),
    ));
    entries.push(Entry::new(
        IconName::Clock,
        "Up next: today at a glance",
        "agenda remaining schedule free time",
        "I",
        |main, window, cx| main.show_up_next(window, cx),
    ));
    if let Some(label) = main.undo_label() {
        entries.push(Entry::new(
            IconName::Undo2,
            format!("Undo: {label}"),
            "take back revert",
            "Ctrl Z",
            |main, window, cx| main.undo_last(window, cx),
        ));
    }
    if let Some(event) = main.target_event(cx) {
        let (edit, copy, delete) = (event.clone(), event.clone(), event);
        entries.push(Entry::new(
            IconName::Pencil,
            "Edit event",
            "change",
            "E",
            move |main, window, cx| main.edit_event(edit.clone(), window, cx),
        ));
        entries.push(Entry::new(
            IconName::Copy,
            "Duplicate event",
            "copy again",
            "Ctrl D",
            move |main, window, cx| main.duplicate_event(copy.clone(), window, cx),
        ));
        entries.push(Entry::new(
            IconName::Trash,
            "Delete event",
            "remove",
            "Del",
            move |main, window, cx| main.delete_event(delete.clone(), window, cx),
        ));
    }
    // Tracked time.
    let running = main.running_entry(cx).is_some();
    if let Some(event) = main.target_event(cx) {
        let title = event.title.clone();
        entries.push(Entry::new(
            IconName::Play,
            format!("Start timer for {title}"),
            "track time start working",
            if running { None } else { Some("S") },
            move |main, window, cx| main.start_timer_for_event(&event, window, cx),
        ));
    }
    entries.push(if running {
        Entry::new(
            IconName::CircleStop,
            "Stop timer",
            "track time stop working",
            "S",
            |main, window, cx| main.stop_timer(window, cx),
        )
    } else {
        Entry::new(
            IconName::Play,
            "Start timer",
            "track time start working",
            "S",
            |main, window, cx| main.open_start_box(window, cx),
        )
    });
    entries.push(Entry::new(
        IconName::Timer,
        if main.timesheet_visible() {
            "Hide timesheet"
        } else {
            "Show timesheet"
        },
        "tracked time hours report",
        "Shift T",
        |main, window, cx| main.toggle_timesheet(window, cx),
    ));
    entries.push(Entry::new(
        IconName::Columns2,
        if main.compare_shown() {
            "Show only the plan"
        } else {
            "Compare plan and tracked time"
        },
        "tracked time side by side",
        "Y",
        |main, window, cx| {
            let on = !main.compare_shown();
            main.set_compare(on, window, cx)
        },
    ));
    entries.extend([
        Entry::new(
            IconName::Sparkles,
            "Plan my day",
            "tasks time block schedule fill",
            "Shift P",
            |main, window, cx| main.start_plan(crate::plan::Reach::Day, window, cx),
        ),
        Entry::new(
            IconName::Share,
            "Share free time",
            "availability copy text slots send",
            "F",
            |main, window, cx| main.start_share(crate::ui::planner::Preset::Shown, window, cx),
        ),
    ]);
    let period = match shown {
        ViewKind::Day => "day",
        ViewKind::Week => "week",
        ViewKind::Month => "month",
        ViewKind::Agenda => "30 days",
    };
    entries.extend([
        Entry::new(
            IconName::CalendarDays,
            "Go to today",
            "now",
            "T",
            |main, window, cx| main.go_today(window, cx),
        ),
        Entry::new(
            IconName::ChevronRight,
            format!("Next {period}"),
            "forward",
            "N",
            |main, window, cx| main.step(1, window, cx),
        ),
        Entry::new(
            IconName::ChevronLeft,
            format!("Previous {period}"),
            "back",
            "P",
            |main, window, cx| main.step(-1, window, cx),
        ),
    ]);
    entries.extend(
        ViewKind::ALL
            .into_iter()
            .filter(|kind| *kind != shown)
            .map(|kind| {
                let key = match kind {
                    ViewKind::Day => "D",
                    ViewKind::Week => "W",
                    ViewKind::Month => "M",
                    ViewKind::Agenda => "A",
                };
                Entry::new(
                    IconName::CalendarDays,
                    format!("Show {}", kind.label().to_lowercase()),
                    "view switch",
                    key,
                    move |main, window, cx| main.show_view(kind, window, cx),
                )
            }),
    );
    let sidebar = look::sidebar_shown(cx);
    entries.extend([
        Entry::new(
            IconName::ListTodo,
            if main.tasks_visible() {
                "Hide tasks"
            } else {
                "Show tasks"
            },
            "todo panel",
            "G",
            |main, window, cx| main.toggle_tasks(window, cx),
        ),
        Entry::new(
            IconName::ChartNoAxesColumn,
            if main.insights_visible() {
                "Hide insights"
            } else {
                "Insights"
            },
            "time hours report where the time goes meetings focus busy year",
            "Shift I",
            |main, window, cx| main.toggle_insights(window, cx),
        ),
        Entry::new(
            IconName::PanelLeft,
            if sidebar {
                "Hide the sidebar"
            } else {
                "Show the sidebar"
            },
            "toggle",
            "Ctrl B",
            move |_, _, cx| look::update(cx, |look| look.sidebar = !sidebar),
        ),
        Entry::new(
            IconName::Keyboard,
            "Keyboard shortcuts",
            "keys help",
            "?",
            |main, window, cx| main.open_shortcuts(window, cx),
        ),
        Entry::new(
            IconName::RefreshCw,
            "Sync now",
            "refresh reload google",
            "Ctrl R",
            |main, _, _| main.request_sync(),
        ),
        Entry::new(
            IconName::UserPlus,
            "Add account",
            "sign in google login",
            None,
            |main, _, _| {
                let _ = main.commands.try_send(takt_sync::Command::AddAccount);
            },
        ),
        Entry::new(
            IconName::Settings,
            "Settings",
            "preferences appearance theme font dark light transparency",
            "Ctrl ,",
            |main, window, cx| main.open_settings(window, cx),
        ),
    ]);
    entries
}

/// Switching between light and dark, and to any theme of the mode shown.
fn themes(cx: &App) -> Vec<Entry> {
    let settings = look::settings(cx);
    let dark = tokens(cx).dark;
    let modes = Mode::ALL
        .iter()
        .copied()
        .filter(|mode| *mode != settings.mode)
        .map(|mode| {
            let (icon, label) = match mode {
                Mode::System => (IconName::Monitor, "Follow the system's light or dark mode"),
                Mode::Light => (IconName::Sun, "Use light mode"),
                Mode::Dark => (IconName::Moon, "Use dark mode"),
            };
            Entry::new(icon, label, "theme appearance", None, move |_, _, cx| {
                look::update(cx, |look| look.mode = mode)
            })
        });
    let current = settings.theme(dark).name;
    let themes = settings
        .choices(dark)
        .into_iter()
        .filter(|theme| theme.name != current)
        .map(|theme| {
            Entry::new(
                IconName::Palette,
                format!("Theme: {}", theme.name),
                "appearance colour color",
                None,
                move |_, _, cx| look::update(cx, |look| look.set_theme(dark, &theme.name)),
            )
        });
    modes.chain(themes).collect()
}

fn command_row(entry: &Entry) -> CommandItem {
    let (name, label, key) = (entry.icon, entry.label.clone(), entry.key);
    CommandItem::new().child(move |_, cx| {
        let t = tokens(cx);
        h_flex()
            .w_full()
            .h(px(22.))
            .gap(px(10.))
            .items_center()
            .body()
            .text_color(t.text)
            .child(icon(name, t.text_tertiary))
            .child(div().flex_1().min_w_0().truncate().child(label.clone()))
            .children(key.map(|key| key_hint(key, cx)))
    })
}

fn event_row(event: &FoundEvent) -> CommandItem {
    let event = event.clone();
    CommandItem::new().child(move |_, cx| {
        let t = tokens(cx);
        h_flex()
            .w_full()
            .h(px(22.))
            .gap(px(10.))
            .items_center()
            .body()
            .text_color(if event.past { t.text_tertiary } else { t.text })
            .child(
                div().flex_none().w(px(16.)).flex().justify_center().child(
                    div()
                        .size(px(10.))
                        .rounded(px(3.))
                        .bg(rgb(t.event(event.color).bar)),
                ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(event.title.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .caption()
                    .text_color(t.text_tertiary)
                    .child(event.when.clone()),
            )
    })
}

impl Render for Palette {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.took_focus {
            self.took_focus = true;
            self.state.update(cx, |state, cx| state.focus(window, cx));
        }
        let t = tokens(cx);
        let mut runs: Vec<Vec<Run>> = Vec::new();
        let mut command = Command::new(&self.state)
            .filterable(false)
            .bordered(false)
            .bg(transparent_black())
            .placeholder("Search events, type a date or a command")
            .max_h(px(380.))
            .empty(move |_, _, _| {
                div()
                    .py_6()
                    .w_full()
                    .text_center()
                    .body()
                    .text_color(t.text_tertiary)
                    .child("Nothing found")
            });
        let mut groups = self.groups(cx).into_iter().peekable();
        // A date typed out comes first, then events, then commands.
        if let Some((heading, entries)) = groups.next_if(|(heading, _)| *heading == "Go to") {
            command = command.group(
                CommandGroup::new()
                    .label(heading)
                    .items(entries.iter().map(command_row)),
            );
            runs.push(entries.into_iter().map(|entry| entry.run).collect());
        }
        if !self.events.is_empty() {
            command = command.group(
                CommandGroup::new()
                    .label("Events")
                    .items(self.events.iter().map(event_row)),
            );
            runs.push(self.events.iter().map(open_event).collect());
        }
        for (heading, entries) in groups {
            command = command.group(
                CommandGroup::new()
                    .label(heading)
                    .items(entries.iter().map(command_row)),
            );
            runs.push(entries.into_iter().map(|entry| entry.run).collect());
        }
        let (querying, confirming, cancelling) = (
            cx.entity().downgrade(),
            cx.entity().downgrade(),
            cx.entity().downgrade(),
        );
        let command = command
            .on_query(move |query, window, cx| {
                let _ = querying.update(cx, |palette, cx| palette.set_query(query, window, cx));
            })
            .on_confirm(move |ix: IndexPath, window, cx| {
                let run = runs.get(ix.section).and_then(|group| group.get(ix.row));
                if let Some(run) = run.cloned() {
                    let _ = confirming.update(cx, |palette, cx| palette.run(run, window, cx));
                }
            })
            .on_cancel(move |_, cx| {
                let _ = cancelling.update(cx, |_, cx| cx.emit(DismissEvent));
            });
        floating_card(cx)
            .id("palette")
            .w(px(WIDTH))
            .max_w_full()
            .overflow_hidden()
            .child(command)
            .test_support()
            .with_animation(
                "palette-appears",
                Animation::new(std::time::Duration::from_millis(100)).with_easing(ease_out_quint()),
                |card, progress| card.opacity(progress),
            )
    }
}
