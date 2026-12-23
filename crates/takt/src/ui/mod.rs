mod agenda_list;
mod app_view;
pub mod controls;
mod detail_panel;
pub mod editing;
#[cfg(test)]
mod editing_tests;
pub mod editor;
/// Public for the demo example.
pub mod first_run;
mod grid_common;
pub mod icons;
mod main_view;
mod mini_calendar;
mod month_grid;
mod repeat_fields;
mod scope_prompt;
#[cfg(test)]
mod series_tests;
mod shell_hooks;
mod sidebar;
pub mod status;
mod task_chips;
pub mod tasks_panel;
#[cfg(test)]
mod tasks_tests;
mod tasks_view;
pub mod theme;
mod time_grid;
mod toolbar;

pub use app_view::AppView;
pub use main_view::MainView;
pub use shell_hooks::{ActiveMainView, active_main_view};
