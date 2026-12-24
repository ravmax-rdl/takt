//! takt as a background app: the tray icon, close-to-tray, showing the window
//! on request, and OS notifications for reminders.
//!
//! [`init`] runs first, before any window. [`install`] runs once the main
//! window exists. Both are used by `run()` and by the demo example.

use std::path::PathBuf;

use async_channel::Receiver;
use gpui_kit::*;

use crate::agenda::RowKey;
use crate::clock;
use crate::config::ReminderSettings;
use crate::next_up::TrayNext;
use crate::reminders::service::{self, ServiceOptions};
use crate::tray::{self, Tray, TrayAction};
use crate::ui::active_main_view;

/// The identity notifications are shown under. On Windows it is the
/// AppUserModelID, which an unpackaged exe needs for its toasts to appear.
pub const APP_ID: &str = "dev.takt.takt";

/// Sets the app identity. Call once, early, before windows and notifications.
pub fn init(cx: &mut App, data_dir: &std::path::Path) {
    #[cfg(windows)]
    windows_identity::register(data_dir);
    #[cfg(not(windows))]
    let _ = data_dir;
    cx.set_app_identity(APP_ID, "takt");
}

pub struct ShellOptions {
    pub settings: ReminderSettings,
    /// Where the cache is, for the reminder scheduler.
    pub db_file: PathBuf,
    /// Where the list of shown reminders is kept.
    pub ledger_file: PathBuf,
    pub window: AnyWindowHandle,
    /// The zone reminders are worked out in: the one the views display.
    pub tz: chrono_tz::Tz,
    /// A request from a second launch to show the window.
    pub show_requests: Option<Receiver<()>>,
    /// Shows a notification a moment after start, to check the setup by hand.
    pub test_notification: bool,
}

/// Held for the life of the app.
struct Shell {
    _tray: Option<Tray>,
    _tasks: Vec<Task<()>>,
}

impl Global for Shell {}

/// Shows the event that is next in the tray's tooltip and menu. Does nothing
/// without a tray.
pub fn set_next(cx: &App, next: Option<TrayNext>) {
    if let Some(tray) = cx
        .try_global::<Shell>()
        .and_then(|shell| shell._tray.as_ref())
    {
        tray.show_next(next);
    }
}

/// Whether closing the window keeps takt running: the user wants it, and a
/// tray icon exists to bring the window back.
pub fn closes_to_tray(settings: &ReminderSettings, tray_exists: bool) -> bool {
    settings.close_to_tray && settings.tray && tray_exists
}

/// Creates the tray, hooks window closing, and starts the reminder loop.
pub fn install(cx: &mut App, options: ShellOptions) {
    let ShellOptions {
        settings,
        db_file,
        ledger_file,
        window,
        tz,
        show_requests,
        test_notification,
    } = options;
    let mut tasks = Vec::new();

    let (action_tx, action_rx) = async_channel::unbounded();
    let tray = if settings.tray {
        tray::create(action_tx)
    } else {
        None
    };
    if tray.is_some() {
        tasks.push(cx.spawn(async move |cx| {
            while let Ok(action) = action_rx.recv().await {
                cx.update(|cx| do_action(action, window, cx));
            }
        }));
    }
    if closes_to_tray(&settings, tray.is_some()) {
        let hooked = window.update(cx, |_, window, cx| {
            window.on_window_should_close(cx, |window, cx| {
                platform::hide(window, cx);
                false
            });
        });
        if hooked.is_err() {
            tracing::warn!("cannot keep takt in the tray: the window is gone");
        }
    }
    if let Some(requests) = show_requests {
        tasks.push(cx.spawn(async move |cx| {
            while requests.recv().await.is_ok() {
                cx.update(|cx| do_action(TrayAction::Open, window, cx));
            }
        }));
    }
    if settings.enabled {
        tasks.push(service::start(
            cx,
            ServiceOptions {
                db_file,
                ledger_file,
                tz,
                grace: chrono::TimeDelta::minutes(i64::from(settings.late_minutes)),
                on_click: Box::new(move |reveal, cx| {
                    do_action(TrayAction::Open, window, cx);
                    let Some(view) = active_main_view(cx) else {
                        return;
                    };
                    let key = RowKey::Event {
                        account_id: reveal.event.account_id,
                        calendar_id: reveal.event.calendar_id,
                        event_id: reveal.event.event_id,
                        instance_id: reveal.event.instance_id,
                    };
                    let _ = window.update(cx, |_, window, cx| {
                        view.update(cx, |view, cx| {
                            view.reveal_event(key, reveal.date, window, cx);
                        });
                    });
                }),
            },
        ));
    }
    if test_notification {
        tasks.push(cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(2))
                .await;
            cx.update(|cx| service::show_test_notification(clock::now(), cx));
        }));
    }
    cx.set_global(Shell {
        _tray: tray,
        _tasks: tasks,
    });
    // The window was there first: tell the tray about a timer that runs.
    if let Some(view) = active_main_view(cx) {
        view.update(cx, |view, cx| view.update_tray_timer(cx));
    }
}

/// Whether the window is on screen: not hidden in the tray and not
/// minimised. What only matters while it can be seen waits while it cannot.
pub fn window_showing(window: &Window) -> bool {
    platform::showing(window)
}

/// Tells the tray what the timer is doing: its tooltip, and what its menu
/// item offers. Nothing happens without a tray.
pub fn set_tray_timer(cx: &App, tooltip: &str, running: bool) {
    if let Some(tray) = cx
        .try_global::<Shell>()
        .and_then(|shell| shell._tray.as_ref())
    {
        tray.set_timer(tooltip, running);
    }
}

/// Does what the tray menu, a second launch or a notification click asked.
fn do_action(action: TrayAction, window: AnyWindowHandle, cx: &mut App) {
    match action {
        TrayAction::Quit => cx.quit(),
        TrayAction::Open => {
            let _ = window.update(cx, |_, window, cx| platform::show(window, cx));
        }
        TrayAction::NewEvent => {
            let _ = window.update(cx, |_, window, cx| platform::show(window, cx));
            if let Some(view) = active_main_view(cx) {
                let _ = window.update(cx, |_, window, cx| {
                    view.update(cx, |view, cx| view.start_new_event(window, cx));
                });
            }
        }
        TrayAction::ToggleTimer => {
            let _ = window.update(cx, |_, window, cx| platform::show(window, cx));
            if let Some(view) = active_main_view(cx) {
                let _ = window.update(cx, |_, window, cx| {
                    view.update(cx, |view, cx| view.tray_toggle_timer(window, cx));
                });
            }
        }
        TrayAction::SyncNow => {
            if let Some(view) = active_main_view(cx) {
                view.read(cx).request_sync();
            }
        }
        TrayAction::OpenNext => {
            let _ = window.update(cx, |_, window, cx| platform::show(window, cx));
            if let Some(view) = active_main_view(cx) {
                let _ = window.update(cx, |_, window, cx| {
                    view.update(cx, |view, cx| view.open_up_next_event(window, cx));
                });
            }
        }
        TrayAction::JoinNext => {
            if let Some(view) = active_main_view(cx) {
                let _ = window.update(cx, |_, window, cx| {
                    view.update(cx, |view, cx| view.join_next_call(window, cx));
                });
            }
        }
    }
}

/// Hiding and showing the window. GPUI has no call for either.
mod platform {
    use gpui_kit::*;

    #[cfg(windows)]
    mod win {
        use std::ffi::c_void;

        use raw_window_handle::{HasWindowHandle, RawWindowHandle};

        const SW_HIDE: i32 = 0;
        const SW_SHOW: i32 = 5;
        const SW_RESTORE: i32 = 9;

        #[link(name = "user32")]
        unsafe extern "system" {
            fn ShowWindow(hwnd: *mut c_void, command: i32) -> i32;
            fn IsIconic(hwnd: *mut c_void) -> i32;
            fn IsWindowVisible(hwnd: *mut c_void) -> i32;
        }

        fn hwnd(window: &gpui_kit::Window) -> Option<*mut c_void> {
            match HasWindowHandle::window_handle(window).ok()?.as_raw() {
                RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as *mut c_void),
                _ => None,
            }
        }

        pub fn hide(window: &gpui_kit::Window) -> bool {
            let Some(hwnd) = hwnd(window) else {
                return false;
            };
            // SAFETY: `hwnd` is this process's live window; ShowWindow only changes its visibility.
            unsafe { ShowWindow(hwnd, SW_HIDE) };
            true
        }

        pub fn showing(window: &gpui_kit::Window) -> bool {
            let Some(hwnd) = hwnd(window) else {
                return true;
            };
            // SAFETY: `hwnd` is this process's live window; both calls only read.
            unsafe { IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 }
        }

        pub fn show(window: &gpui_kit::Window) {
            let Some(hwnd) = hwnd(window) else { return };
            // SAFETY: as above. A minimized window is restored, a hidden one shown as it was.
            unsafe {
                let command = if IsIconic(hwnd) != 0 {
                    SW_RESTORE
                } else {
                    SW_SHOW
                };
                ShowWindow(hwnd, command);
            }
        }
    }

    /// Whether the window can be seen.
    pub fn showing(window: &Window) -> bool {
        #[cfg(windows)]
        return win::showing(window);
        #[cfg(not(windows))]
        {
            let _ = window;
            true
        }
    }

    /// Hides the window so that only the tray icon is left.
    pub fn hide(window: &mut Window, cx: &mut App) {
        #[cfg(windows)]
        let _ = &cx;
        #[cfg(windows)]
        if !win::hide(window) {
            window.minimize_window();
        }
        #[cfg(target_os = "macos")]
        {
            let _ = window;
            cx.hide();
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            let _ = cx;
            window.minimize_window();
        }
    }

    /// Brings the window back, restored and in front.
    pub fn show(window: &mut Window, cx: &mut App) {
        #[cfg(windows)]
        win::show(window);
        window.activate_window();
        cx.activate(true);
    }
}

#[cfg(windows)]
mod windows_identity {
    use std::path::Path;

    use windows_registry::CURRENT_USER;

    const ICON: &[u8] = include_bytes!("../assets/icon.png");

    /// Registers what Windows needs to show toasts for an unpackaged exe:
    /// `HKCU\Software\Classes\AppUserModelId\<APP_ID>` with a display name and
    /// an icon file. GPUI writes the display name itself on the first toast;
    /// the icon is what this adds. Failures only cost the icon.
    pub fn register(data_dir: &Path) {
        let icon = data_dir.join("icon.png");
        let written = std::fs::create_dir_all(data_dir).and_then(|()| {
            if std::fs::read(&icon).is_ok_and(|current| current == ICON) {
                Ok(())
            } else {
                std::fs::write(&icon, ICON)
            }
        });
        let key = format!(r"Software\Classes\AppUserModelId\{}", super::APP_ID);
        let result = CURRENT_USER.create(key).and_then(|key| {
            key.set_string("DisplayName", "takt")?;
            key.set_string("IconBackgroundColor", "FF5E6AD2")?;
            if written.is_ok() {
                key.set_string("IconUri", icon.to_string_lossy())?;
            }
            Ok(())
        });
        if let Err(error) = result {
            tracing::warn!(%error, "cannot register takt's notification identity");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ReminderSettings, closes_to_tray};

    #[test]
    fn closing_keeps_takt_running_only_with_a_tray_and_the_option() {
        let on = ReminderSettings::default();
        assert!(closes_to_tray(&on, true));
        assert!(!closes_to_tray(&on, false), "no tray, so quit instead");
        let off = ReminderSettings {
            close_to_tray: false,
            ..on
        };
        assert!(!closes_to_tray(&off, true));
        let no_tray = ReminderSettings { tray: false, ..on };
        assert!(!closes_to_tray(&no_tray, true));
    }
}
