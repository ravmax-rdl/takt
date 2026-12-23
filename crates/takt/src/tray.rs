//! The system tray icon and its menu.
//!
//! Windows and macOS only: there the tray icon runs on the thread that GPUI
//! already pumps (the Win32 message loop, the macOS main thread). On Linux it
//! would need GTK or a StatusNotifier host, so [`create`] gives `None`.

use async_channel::Sender;

/// What the user asked for through the tray.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    /// The menu's "Open takt", or a left click on the icon.
    Open,
    NewEvent,
    /// Start the timer, or stop the one that runs.
    ToggleTimer,
    SyncNow,
    Quit,
}

/// Whether this platform can show a tray icon.
pub const AVAILABLE: bool = cfg!(any(windows, target_os = "macos"));

/// The icon stays in the tray while this is alive.
pub struct Tray {
    #[cfg(any(windows, target_os = "macos"))]
    _icon: tray_icon::TrayIcon,
    #[cfg(any(windows, target_os = "macos"))]
    timer: tray_icon::menu::MenuItem,
}

impl Tray {
    /// Says in the tooltip what the timer is doing, and names the menu item
    /// for what it would do.
    pub fn set_timer(&self, tooltip: &str, running: bool) {
        #[cfg(any(windows, target_os = "macos"))]
        {
            let _ = self._icon.set_tooltip(Some(tooltip));
            self.timer
                .set_text(if running { "Stop timer" } else { "Start timer" });
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        let _ = (tooltip, running);
    }
}

const OPEN: &str = "takt.open";
const NEW_EVENT: &str = "takt.new-event";
const TIMER: &str = "takt.timer";
const SYNC_NOW: &str = "takt.sync-now";
const QUIT: &str = "takt.quit";

/// The action a menu item stands for.
pub fn action_for_menu_id(id: &str) -> Option<TrayAction> {
    match id {
        OPEN => Some(TrayAction::Open),
        NEW_EVENT => Some(TrayAction::NewEvent),
        TIMER => Some(TrayAction::ToggleTimer),
        SYNC_NOW => Some(TrayAction::SyncNow),
        QUIT => Some(TrayAction::Quit),
        _ => None,
    }
}

/// Puts the icon in the tray and sends what the user picks to `actions`.
/// Call it on the main thread, once GPUI is running. `None` where there is no
/// tray, or when the system refuses one (logged).
pub fn create(actions: Sender<TrayAction>) -> Option<Tray> {
    imp::create(actions)
}

#[cfg(any(windows, target_os = "macos"))]
mod imp {
    use async_channel::Sender;
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    use super::{NEW_EVENT, OPEN, QUIT, SYNC_NOW, TIMER, Tray, TrayAction, action_for_menu_id};

    const ICON: &[u8] = include_bytes!("../assets/tray.png");

    pub(super) fn icon() -> Result<Icon, String> {
        let mut reader = png::Decoder::new(std::io::Cursor::new(ICON))
            .read_info()
            .map_err(|e| e.to_string())?;
        let mut pixels = vec![0; reader.output_buffer_size().ok_or("icon too large")?];
        let info = reader.next_frame(&mut pixels).map_err(|e| e.to_string())?;
        if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
            return Err("the tray icon must be 8-bit RGBA".into());
        }
        pixels.truncate(info.buffer_size());
        Icon::from_rgba(pixels, info.width, info.height).map_err(|e| e.to_string())
    }

    pub(super) fn create(actions: Sender<TrayAction>) -> Option<Tray> {
        let built = (|| -> Result<Tray, String> {
            let menu = Menu::new();
            let open = MenuItem::with_id(OPEN, "Open takt", true, None);
            let new_event = MenuItem::with_id(NEW_EVENT, "New event", true, None);
            let timer = MenuItem::with_id(TIMER, "Start timer", true, None);
            let sync_now = MenuItem::with_id(SYNC_NOW, "Sync now", true, None);
            let quit = MenuItem::with_id(QUIT, "Quit", true, None);
            menu.append_items(&[
                &open,
                &new_event,
                &timer,
                &sync_now,
                &PredefinedMenuItem::separator(),
                &quit,
            ])
            .map_err(|e| e.to_string())?;

            // The handlers run on the thread that pumps the tray's window,
            // which is GPUI's. They only send; the app reacts in a GPUI task.
            let menu_actions = actions.clone();
            MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
                if let Some(action) = action_for_menu_id(&event.id.0) {
                    let _ = menu_actions.try_send(action);
                }
            })));
            TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } = event
                {
                    let _ = actions.try_send(TrayAction::Open);
                }
            }));

            let icon = TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_menu_on_left_click(false)
                .with_tooltip("takt")
                .with_icon(icon()?)
                .build()
                .map_err(|e| e.to_string())?;
            Ok(Tray { _icon: icon, timer })
        })();
        match built {
            Ok(tray) => Some(tray),
            Err(error) => {
                tracing::warn!(%error, "cannot create the tray icon");
                None
            }
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    use async_channel::Sender;

    use super::{Tray, TrayAction};

    pub(super) fn create(_: Sender<TrayAction>) -> Option<Tray> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_ids_map_to_actions() {
        assert_eq!(action_for_menu_id(OPEN), Some(TrayAction::Open));
        assert_eq!(action_for_menu_id(NEW_EVENT), Some(TrayAction::NewEvent));
        assert_eq!(action_for_menu_id(TIMER), Some(TrayAction::ToggleTimer));
        assert_eq!(action_for_menu_id(SYNC_NOW), Some(TrayAction::SyncNow));
        assert_eq!(action_for_menu_id(QUIT), Some(TrayAction::Quit));
        assert_eq!(action_for_menu_id("other"), None);
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn the_embedded_icon_decodes() {
        assert!(imp::icon().is_ok());
    }
}
