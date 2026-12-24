mod agenda_list;
mod app_view;
pub mod color;
mod composer;
mod composer_flow;
#[cfg(test)]
mod composer_tests;
pub mod controls;
mod detail_panel;
mod detail_place;
pub mod editing;
#[cfg(test)]
mod editing_tests;
pub mod editor;
mod entry_card;
mod entry_form;
mod event_menu;
/// Public for the demo example.
pub mod first_run;
mod glass;
mod grid_common;
pub mod icons;
mod insights_charts;
mod insights_panel;
mod insights_view;
pub mod look;
mod main_view;
#[cfg(test)]
mod menu_tests;
mod mini_calendar;
mod month_grid;
#[cfg(test)]
mod next_up_tests;
mod overlay;
mod palette;
mod panes;
pub mod planner;
#[cfg(test)]
mod planner_tests;
mod planner_view;
mod repeat_fields;
mod scope_prompt;
#[cfg(test)]
mod series_tests;
mod settings_panel;
mod shell_hooks;
mod shortcuts;
mod sidebar;
mod start_box;
pub mod status;
mod task_chips;
pub mod tasks_panel;
#[cfg(test)]
mod tasks_tests;
mod tasks_view;
pub mod theme;
mod time_drag;
mod time_grid;
mod time_lane;
#[cfg(test)]
mod time_tests;
mod time_writes;
mod timer_pill;
mod timesheet;
mod timing;
mod toolbar;
pub mod tracker;
#[cfg(test)]
mod undo_tests;
mod undo_ui;
mod up_next;

pub use app_view::AppView;
pub use main_view::MainView;
pub use shell_hooks::{ActiveMainView, active_main_view};

/// Below this the title bar's controls would run into each other.
pub const MIN_WINDOW_SIZE: gpui_kit::Size<gpui_kit::Pixels> =
    gpui_kit::size(gpui_kit::px(820.), gpui_kit::px(480.));
