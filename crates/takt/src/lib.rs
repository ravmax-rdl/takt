//! takt: a desktop client for Google Calendar and Google Tasks.

pub mod agenda;
pub mod config;
pub mod detail;
pub mod draft;
pub mod entry;
pub mod grid;
pub mod keys;
pub mod layout;
pub mod logging;
pub mod model;
pub mod rule;
pub mod series;
pub mod tasks;
pub mod reminders;
pub mod ui;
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
    // Create and migrate the database before any read-only connection opens it.
    // On failure the window still opens, showing the problem: a GUI launch has no terminal.
    let startup_error = takt_store::Store::open(&paths.db_file).err().map(|error| {
        tracing::error!(%error, "cannot open the database");
        format!(
            "Cannot open the database at {}: {error}",
            paths.db_file.display()
        )
    });
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        keys::bind(cx);
        let options = WindowOptions {
            titlebar: Some(TitleBar::title_bar_options()),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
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
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}
