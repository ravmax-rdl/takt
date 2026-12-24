//! takt: a desktop client for Google Calendar and Google Tasks.

pub mod agenda;
pub mod appearance;
pub mod calls;
pub mod clock;
pub mod config;
pub mod detail;
pub mod draft;
pub mod entry;
pub mod free;
pub mod grid;
pub mod habits;
pub mod idle;
pub mod insights;
pub mod insights_read;
pub mod keys;
pub mod layout;
pub mod logging;
pub mod model;
pub mod next_up;
pub mod plan;
pub mod quick;
pub mod quick_plan;
pub mod reminders;
pub mod rule;
pub mod search;
pub mod series;
pub mod share;
pub mod shell;
pub mod single_instance;
pub mod tasks;
pub mod time_demo;
pub mod tracked;
pub mod tray;
pub mod ui;
pub mod undo;
pub mod view;

use gpui_kit::component::TitleBar;
use gpui_kit::{AppContext as _, WindowOptions};

/// The OS time zone, used for every displayed time. Falls back to UTC.
pub fn display_zone() -> chrono_tz::Tz {
    iana_time_zone::get_timezone()
        .ok()
        .and_then(|name| name.parse().ok())
        .unwrap_or(chrono_tz::UTC)
}

/// Starts takt: logging, config, the database, then the window.
pub fn run() {
    let paths = config::Paths::discover().expect("cannot find the user's app-data directories");
    let _log_guard = logging::init(&paths.log_dir);
    let config = config::load(&paths.config_file);
    let reminder_settings = config::load_reminder_settings(&paths.config_file);
    let time_settings = config::load_time_settings(&paths.config_file);
    // A second takt would start a second sync on the same cache: ask the
    // running one to show its window instead.
    let show_requests = match single_instance::acquire(&single_instance::name_for_user()) {
        single_instance::Instance::Existing => {
            tracing::info!("takt is already running; asked it to show its window");
            return;
        }
        single_instance::Instance::Primary(requests) => Some(requests),
        single_instance::Instance::Unavailable => None,
    };
    // Create and migrate the database before any read-only connection opens it.
    // On failure the window still opens, showing the problem: a GUI launch has no terminal.
    let startup_error = takt_store::Store::open(&paths.db_file).err().map(|error| {
        tracing::error!(%error, "cannot open the database");
        format!(
            "Cannot open the database at {}: {error}",
            paths.db_file.display()
        )
    });
    ui::icons::application().run(move |cx| {
        gpui_kit::init(cx);
        let data_dir = paths.db_file.parent().map(std::path::Path::to_path_buf);
        shell::init(cx, data_dir.as_deref().unwrap_or(std::path::Path::new(".")));
        ui::look::init(
            Some(paths.config_file.with_file_name("appearance.toml")),
            cx,
        );
        ui::planner::init(config::load_plan_settings(&paths.config_file), cx);
        keys::bind(cx);
        cx.set_global(time_settings);
        let options = WindowOptions {
            titlebar: Some(TitleBar::title_bar_options()),
            window_min_size: Some(ui::MIN_WINDOW_SIZE),
            ..Default::default()
        };
        let (window, _) = ui::look::open_window(options, cx, |window, cx| {
            cx.new(|cx| {
                ui::AppView::new(
                    paths.clone(),
                    config.clone(),
                    startup_error.clone(),
                    window,
                    cx,
                )
            })
        })
        .expect("cannot open the main window");
        shell::install(
            cx,
            shell::ShellOptions {
                settings: reminder_settings,
                db_file: paths.db_file.clone(),
                ledger_file: paths.db_file.with_file_name("reminders.json"),
                window,
                tz: config::load_view_settings(&paths.config_file)
                    .time_zone
                    .unwrap_or_else(display_zone),
                show_requests,
                test_notification: false,
            },
        );
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}
