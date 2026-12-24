//! The system tray icon and its menu.
//!
//! Windows and macOS only: there the tray icon runs on the thread that GPUI
//! already pumps (the Win32 message loop, the macOS main thread). On Linux it
//! would need GTK or a StatusNotifier host, so [`create`] gives `None`.

use std::cell::RefCell;

use async_channel::Sender;

use crate::next_up::TrayNext;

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
    /// The menu's first row: show the event that is next.
    OpenNext,
    /// The menu's "Join" row: open the call of the event that is next.
    JoinNext,
}

/// Whether this platform can show a tray icon.
pub const AVAILABLE: bool = cfg!(any(windows, target_os = "macos"));

/// The icon stays in the tray while this is alive.
pub struct Tray {
    #[cfg(any(windows, target_os = "macos"))]
    icon: tray_icon::TrayIcon,
    /// The row that starts or stops the timer, in every menu that is built.
    #[cfg(any(windows, target_os = "macos"))]
    timer: tray_icon::menu::MenuItem,
    /// What the tooltip and menu say now, so that only a change is sent.
    shown: RefCell<Option<TrayNext>>,
    /// What the timer is doing, while it runs.
    running: RefCell<Option<String>>,
}

impl Tray {
    /// Shows the event that is next in the tooltip and at the top of the
    /// menu, with a "Join" row when it has a call. `None` goes back to the
    /// plain menu. Does nothing when what is shown is the same.
    pub fn show_next(&self, next: Option<TrayNext>) {
        if *self.shown.borrow() == next {
            return;
        }
        imp::show_menu(self, next.as_ref());
        *self.shown.borrow_mut() = next;
        imp::show_tooltip(self, &self.tooltip());
    }

    /// Says in the tooltip what the timer is doing, and names the menu item
    /// for what it would do.
    pub fn set_timer(&self, tooltip: &str, running: bool) {
        imp::name_timer(self, if running { "Stop timer" } else { "Start timer" });
        *self.running.borrow_mut() = running.then(|| tooltip.to_owned());
        imp::show_tooltip(self, &self.tooltip());
    }

    /// The running timer, and the event that is next below it.
    fn tooltip(&self) -> String {
        let (running, shown) = (self.running.borrow(), self.shown.borrow());
        let lines: Vec<&str> = (running.as_deref().into_iter())
            .chain(shown.as_ref().map(|next| next.tooltip.as_str()))
            .collect();
        if lines.is_empty() {
            return "takt".into();
        }
        lines.join("\n")
    }
}

const OPEN: &str = "takt.open";
const NEW_EVENT: &str = "takt.new-event";
const TIMER: &str = "takt.timer";
const SYNC_NOW: &str = "takt.sync-now";
const QUIT: &str = "takt.quit";
const OPEN_NEXT: &str = "takt.open-next";
const JOIN_NEXT: &str = "takt.join-next";

/// The action a menu item stands for.
pub fn action_for_menu_id(id: &str) -> Option<TrayAction> {
    match id {
        OPEN => Some(TrayAction::Open),
        NEW_EVENT => Some(TrayAction::NewEvent),
        TIMER => Some(TrayAction::ToggleTimer),
        SYNC_NOW => Some(TrayAction::SyncNow),
        QUIT => Some(TrayAction::Quit),
        OPEN_NEXT => Some(TrayAction::OpenNext),
        JOIN_NEXT => Some(TrayAction::JoinNext),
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
    use std::cell::RefCell;

    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    use super::{
        JOIN_NEXT, NEW_EVENT, OPEN, OPEN_NEXT, QUIT, SYNC_NOW, TIMER, Tray, TrayAction, TrayNext,
        action_for_menu_id,
    };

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

    /// The menu: the event that is next and its call first, when there is one.
    fn build_menu(next: Option<&TrayNext>, timer: &MenuItem) -> Result<Menu, String> {
        let menu = Menu::new();
        if let Some(next) = next {
            menu.append(&MenuItem::with_id(OPEN_NEXT, &next.label, true, None))
                .map_err(|e| e.to_string())?;
            if let Some(join) = &next.join {
                menu.append(&MenuItem::with_id(JOIN_NEXT, join, true, None))
                    .map_err(|e| e.to_string())?;
            }
            menu.append(&PredefinedMenuItem::separator())
                .map_err(|e| e.to_string())?;
        }
        let open = MenuItem::with_id(OPEN, "Open takt", true, None);
        let new_event = MenuItem::with_id(NEW_EVENT, "New event", true, None);
        let sync_now = MenuItem::with_id(SYNC_NOW, "Sync now", true, None);
        let quit = MenuItem::with_id(QUIT, "Quit", true, None);
        menu.append_items(&[
            &open,
            &new_event,
            timer,
            &sync_now,
            &PredefinedMenuItem::separator(),
            &quit,
        ])
        .map_err(|e| e.to_string())?;
        Ok(menu)
    }

    pub(super) fn show_menu(tray: &Tray, next: Option<&TrayNext>) {
        match build_menu(next, &tray.timer) {
            Ok(menu) => tray.icon.set_menu(Some(Box::new(menu))),
            Err(error) => tracing::warn!(%error, "cannot update the tray menu"),
        }
    }

    pub(super) fn name_timer(tray: &Tray, name: &str) {
        tray.timer.set_text(name);
    }

    pub(super) fn show_tooltip(tray: &Tray, tooltip: &str) {
        if let Err(error) = tray.icon.set_tooltip(Some(tooltip)) {
            tracing::warn!(%error, "cannot update the tray tooltip");
        }
    }

    pub(super) fn create(actions: Sender<TrayAction>) -> Option<Tray> {
        let built = (|| -> Result<Tray, String> {
            let timer = MenuItem::with_id(TIMER, "Start timer", true, None);
            let menu = build_menu(None, &timer)?;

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
            Ok(Tray {
                icon,
                timer,
                shown: RefCell::new(None),
                running: RefCell::new(None),
            })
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

    use super::{Tray, TrayAction, TrayNext};

    pub(super) fn show_menu(_: &Tray, _: Option<&TrayNext>) {}

    pub(super) fn name_timer(_: &Tray, _: &str) {}

    pub(super) fn show_tooltip(_: &Tray, _: &str) {}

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
        assert_eq!(action_for_menu_id(OPEN_NEXT), Some(TrayAction::OpenNext));
        assert_eq!(action_for_menu_id(JOIN_NEXT), Some(TrayAction::JoinNext));
        assert_eq!(action_for_menu_id("other"), None);
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn the_embedded_icon_decodes() {
        assert!(imp::icon().is_ok());
    }
}
