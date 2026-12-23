//! The appearance settings in effect: loads them, applies a change to every
//! window at once, and saves it.
//!
//! [`init`] runs once, after `gpui_kit::init`. Windows are opened with
//! [`open_window`], so the desktop can show through their chrome.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;

use crate::appearance::{self, Appearance, Mode, WindowMaterial};
use crate::ui::theme;

const FONTS: [&[u8]; 8] = [
    include_bytes!("../../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../../assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../../assets/fonts/Inter-SemiBold.ttf"),
    include_bytes!("../../assets/fonts/Geist-Regular.otf"),
    include_bytes!("../../assets/fonts/Geist-Medium.otf"),
    include_bytes!("../../assets/fonts/Geist-SemiBold.otf"),
    include_bytes!("../../assets/fonts/GeistMono-Regular.otf"),
    include_bytes!("../../assets/fonts/GeistMono-Medium.otf"),
];

/// The families takt brings along, for the top of a font list.
pub const BUNDLED_FONTS: [&str; 2] = ["Inter", "Geist"];
pub const BUNDLED_MONO_FONTS: [&str; 1] = ["Geist Mono"];

/// How long after the last change the file is written.
const SAVE_DELAY: Duration = Duration::from_millis(300);

struct Look {
    settings: Appearance,
    /// Where the settings are kept; `None` keeps them in memory only.
    path: Option<PathBuf>,
    /// The file's time when it was last read or written.
    stamp: Option<SystemTime>,
    /// The file holds something takt could not read.
    damaged: bool,
    /// The system allows see-through windows.
    system_frost: bool,
    /// The system is in dark mode.
    system_dark: bool,
    /// The write waiting to happen.
    save: Option<Task<()>>,
}

impl Global for Look {}

impl Look {
    fn frosted(&self) -> bool {
        match self.settings.window {
            WindowMaterial::Auto => self.system_frost,
            WindowMaterial::Frosted => true,
            WindowMaterial::Opaque => false,
        }
    }

    fn mode(&self) -> ThemeMode {
        let dark = match self.settings.mode {
            Mode::System => self.system_dark,
            Mode::Light => false,
            Mode::Dark => true,
        };
        if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        }
    }
}

/// Loads the fonts and the settings in `path`, and applies them.
pub fn init(path: Option<PathBuf>, cx: &mut App) {
    let fonts = FONTS.into_iter().map(Cow::Borrowed).collect();
    if let Err(error) = cx.text_system().add_fonts(fonts) {
        tracing::error!(%error, "cannot load the bundled fonts");
    }
    let loaded = path.as_deref().map(appearance::load);
    cx.set_global(Look {
        settings: loaded
            .as_ref()
            .map(|l| l.settings.clone())
            .unwrap_or_default(),
        stamp: path.as_deref().and_then(modified),
        damaged: loaded.is_some_and(|l| l.damaged),
        path,
        system_frost: system_allows_frost(),
        system_dark: is_dark(cx.window_appearance()),
        save: None,
    });
    apply(cx);
    App::on_app_quit(cx, |cx| {
        // A change made just before quitting.
        if cx.global_mut::<Look>().save.take().is_some() {
            write_now(cx);
        }
        async {}
    })
    .detach();
}

/// The settings in effect.
pub fn settings(cx: &App) -> Appearance {
    cx.try_global::<Look>()
        .map(|look| look.settings.clone())
        .unwrap_or_default()
}

pub fn sidebar_shown(cx: &App) -> bool {
    cx.try_global::<Look>()
        .is_none_or(|look| look.settings.sidebar)
}

/// Height of an hour in the day and week views.
pub fn hour_height(cx: &App) -> f32 {
    cx.try_global::<Look>()
        .map_or(appearance::DEFAULT_HOUR_HEIGHT, |look| {
            look.settings.hour_height
        }) as f32
}

/// Where the settings are kept.
pub fn file(cx: &App) -> Option<PathBuf> {
    cx.try_global::<Look>()?.path.clone()
}

/// Opens the settings file in whatever the system opens it with.
pub fn open_file(cx: &mut App) {
    let Some(path) = file(cx) else {
        return;
    };
    // It is only written once something changes.
    if !path.exists() {
        write_now(cx);
    }
    cx.open_with_system(&path);
}

/// Whether the windows' chrome is see-through.
pub fn frosted(cx: &App) -> bool {
    cx.try_global::<Look>().is_some_and(Look::frosted)
}

/// Changes the settings, everywhere at once, and saves them.
pub fn update(cx: &mut App, change: impl FnOnce(&mut Appearance)) {
    if !cx.has_global::<Look>() {
        return;
    }
    let look = cx.global_mut::<Look>();
    let before = look.settings.clone();
    change(&mut look.settings);
    if look.settings == before {
        return;
    }
    apply(cx);
    if cx.global::<Look>().path.is_some() {
        let save = cx.spawn(async move |cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            cx.update(write_now);
        });
        cx.global_mut::<Look>().save = Some(save);
    }
}

fn write_now(cx: &mut App) {
    let look = cx.global_mut::<Look>();
    let Some(path) = look.path.clone() else {
        return;
    };
    match appearance::save(&path, &look.settings, look.damaged) {
        Ok(()) => {
            look.damaged = false;
            look.stamp = modified(&path);
        }
        Err(error) => tracing::error!(%error, "cannot save appearance.toml"),
    }
}

/// Follows what may have changed while another window was in front: the
/// system's transparency switch, its light or dark mode, and the file, which
/// the user may have edited.
pub fn window_activated(window: &Window, cx: &mut App) {
    if !cx.has_global::<Look>() {
        return;
    }
    let system_frost = system_allows_frost();
    let system_dark = is_dark(window.appearance());
    let look = cx.global_mut::<Look>();
    let mut changed = look.system_frost != system_frost || look.system_dark != system_dark;
    (look.system_frost, look.system_dark) = (system_frost, system_dark);
    // A change made here and not written yet wins over the file.
    if look.save.is_none()
        && let Some(path) = &look.path
        && let stamp @ Some(_) = modified(path)
        && stamp != look.stamp
    {
        let loaded = appearance::load(path);
        look.stamp = stamp;
        look.damaged = loaded.damaged;
        changed |= look.settings != loaded.settings;
        look.settings = loaded.settings;
    }
    if changed {
        apply(cx);
    }
}

/// Follows a change of the window's light or dark appearance.
pub fn appearance_changed(window: &mut Window, cx: &mut App) {
    if !cx.has_global::<Look>() {
        Theme::sync_system_appearance(Some(window), cx);
        return;
    }
    cx.global_mut::<Look>().system_dark = is_dark(window.appearance());
    let mode = cx.global::<Look>().mode();
    Theme::change(mode, Some(window), cx);
}

/// Opens a window like `gpui_kit::open_window`, with a root that lets the
/// chrome's own colour decide how much of the desktop shows.
pub fn open_window<V: Render>(
    mut options: WindowOptions,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> Result<(AnyWindowHandle, Entity<V>)> {
    options.window_background = background(cx);
    let mut built = None;
    let window = cx.open_window(options, |window, cx| {
        let view = build(window, cx);
        built = Some(view.clone());
        native::show_caption_buttons(window, !frosted(cx));
        cx.new(|cx| gpui_kit::base::Root::new(view, window, cx).bg(transparent_black()))
    })?;
    Ok((
        window.into(),
        built.expect("open_window ran its build closure"),
    ))
}

fn background(cx: &App) -> WindowBackgroundAppearance {
    if frosted(cx) {
        WindowBackgroundAppearance::Blurred
    } else {
        WindowBackgroundAppearance::Opaque
    }
}

fn apply(cx: &mut App) {
    let look = cx.global::<Look>();
    let (settings, frosted, mode) = (look.settings.clone(), look.frosted(), look.mode());
    theme::apply(&settings, frosted, cx);
    Theme::change(mode, None, cx);
    let background = background(cx);
    for window in cx.windows() {
        // The window being drawn or updated right now is not reachable here,
        // so this waits until it is.
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, _| {
                window.set_background_appearance(background);
                native::show_caption_buttons(window, !frosted);
                window.refresh();
            });
        });
    }
}

/// Windows draws its own caption buttons under the client area. An opaque title
/// bar hides them; a see-through one lets them show beside takt's.
mod native {
    #[cfg(windows)]
    pub fn show_caption_buttons(window: &gpui_kit::Window, show: bool) {
        use std::ffi::c_void;
        use std::ptr::null_mut;

        use raw_window_handle::{HasWindowHandle, RawWindowHandle};

        const GWL_STYLE: i32 = -16;
        // The buttons come with the window menu (Alt+Space), so that is
        // missing from a frosted window.
        const WS_SYSMENU: i32 = 0x0008_0000;
        // No size, move, z-order or activation: only read the style again.
        const SWP_FRAME_ONLY: u32 = 0x0001 | 0x0002 | 0x0004 | 0x0010 | 0x0020;

        #[link(name = "user32")]
        unsafe extern "system" {
            fn GetWindowLongW(hwnd: *mut c_void, index: i32) -> i32;
            fn SetWindowLongW(hwnd: *mut c_void, index: i32, value: i32) -> i32;
            fn SetWindowPos(
                hwnd: *mut c_void,
                after: *mut c_void,
                x: i32,
                y: i32,
                width: i32,
                height: i32,
                flags: u32,
            ) -> i32;
        }

        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return;
        };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return;
        };
        let hwnd = handle.hwnd.get() as *mut c_void;
        // SAFETY: `hwnd` is this process's live window, on its own thread. The
        // calls read and change one style bit and redraw the frame.
        unsafe {
            let style = GetWindowLongW(hwnd, GWL_STYLE);
            let wanted = if show {
                style | WS_SYSMENU
            } else {
                style & !WS_SYSMENU
            };
            if wanted != style {
                SetWindowLongW(hwnd, GWL_STYLE, wanted);
                SetWindowPos(hwnd, null_mut(), 0, 0, 0, 0, SWP_FRAME_ONLY);
            }
        }
    }

    #[cfg(not(windows))]
    pub fn show_caption_buttons(_: &gpui_kit::Window, _: bool) {}
}

fn is_dark(appearance: WindowAppearance) -> bool {
    matches!(
        appearance,
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

/// Whether "Auto" frosts here. Windows 10 can blur too, but drags such windows
/// with a lag, and on Linux it depends on the compositor.
fn system_allows_frost() -> bool {
    if cfg!(test) {
        // The machine's own setting must not decide what tests see.
        return false;
    }
    #[cfg(windows)]
    {
        use windows_registry::{CURRENT_USER, LOCAL_MACHINE};
        let build = LOCAL_MACHINE
            .open(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
            .and_then(|key| key.get_string("CurrentBuildNumber"))
            .ok()
            .and_then(|build| build.parse::<u32>().ok())
            .unwrap_or(0);
        // "Transparency effects" in Settings > Personalization > Colors.
        let allowed = CURRENT_USER
            .open(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
            .and_then(|key| key.get_u32("EnableTransparency"))
            .is_ok_and(|on| on != 0);
        build >= 22000 && allowed
    }
    #[cfg(not(windows))]
    {
        cfg!(target_os = "macos")
    }
}

#[cfg(test)]
mod tests {
    // Explicit imports: `gpui_kit::*` would shadow `#[test]` with GPUI's macro.
    use gpui_kit::component::ActiveTheme as _;
    use gpui_kit::{App, TestAppContext};

    use super::{SAVE_DELAY, init, settings, update};
    use crate::appearance::{Mode, TextSize, WindowMaterial, load};
    use crate::ui::theme::tokens;

    fn start(path: Option<std::path::PathBuf>, cx: &mut App) {
        gpui_kit::init(cx);
        init(path, cx);
    }

    #[gpui_kit::test]
    fn a_change_shows_at_once_and_is_saved(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("appearance.toml");
        cx.update(|cx| start(Some(path.clone()), cx));
        cx.update(|cx| {
            let before = tokens(cx);
            assert!(!before.dark);
            update(cx, |look| {
                look.mode = Mode::Dark;
                look.set_theme(true, "Nord");
                look.text_size = TextSize::Large;
                look.font = "Geist".into();
            });
            let after = tokens(cx);
            assert!(after.dark && cx.theme().is_dark());
            assert_ne!(after.bg_app, before.bg_app);
            assert_eq!(cx.theme().font_family, "Geist");
            assert_eq!(cx.theme().font_size, gpui_kit::px(16.5));
        });
        assert!(!path.exists(), "written a moment later");
        cx.executor().advance_clock(SAVE_DELAY * 2);
        cx.run_until_parked();
        assert_eq!(load(&path).settings, cx.read(settings));
        assert_eq!(load(&path).settings.dark, "Nord");
    }

    #[gpui_kit::test]
    fn frost_thins_the_chrome_and_what_floats(cx: &mut TestAppContext) {
        cx.update(|cx| start(None, cx));
        cx.update(|cx| {
            let t = tokens(cx);
            assert_eq!(t.chrome, t.bg_app);
            assert_eq!((t.glass, t.popover), (t.bg_raised, t.bg_raised));
            assert_eq!(cx.theme().popover.a, 1.);
            update(cx, |look| look.window = WindowMaterial::Frosted);
            let t = tokens(cx);
            for see_through in [t.chrome, t.glass, t.popover, cx.theme().popover] {
                assert!(see_through.a < 1.);
            }
            assert_eq!(t.bg_app.a, 1.);
            assert_eq!(t.bg_surface.a, 1.);
        });
    }
}
