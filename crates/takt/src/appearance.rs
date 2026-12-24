//! How takt looks: the settings in `appearance.toml` and the themes they
//! choose from. Pure: no GPUI types.
//!
//! takt writes this file itself, so it is separate from `config.toml`, which
//! holds the OAuth secret and the user's own comments.

use std::fmt::Write as _;
use std::path::Path;

use crate::ui::color::{self, Oklch};

/// Everything a theme is made from. The colours in between are worked out in
/// [`crate::ui::theme`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeSpec {
    pub name: String,
    /// The window chrome, 0xRRGGBB. Every other neutral is a step from it.
    pub base: u32,
    /// Buttons, today and links, 0xRRGGBB.
    pub accent: u32,
    /// 0 to 100: how far text, borders and surfaces stand apart.
    pub contrast: u8,
}

pub const DEFAULT_CONTRAST: u8 = 50;

impl ThemeSpec {
    fn new(name: &str, base: u32, accent: u32) -> Self {
        Self {
            name: name.to_owned(),
            base,
            accent,
            contrast: DEFAULT_CONTRAST,
        }
    }

    pub fn is_dark(&self) -> bool {
        Oklch::from_rgb(self.base).l < 0.6
    }
}

/// The themes takt comes with. The first of each kind is the default.
pub fn built_in_themes() -> Vec<ThemeSpec> {
    vec![
        ThemeSpec::new("takt Dark", 0x1b1b1d, 0x5e6ad2),
        ThemeSpec::new("Black", 0x0d0d0f, 0x5e6ad2),
        ThemeSpec::new("Midnight", 0x0b1020, 0x6c8cff),
        ThemeSpec::new("Graphite", 0x1a1a1c, 0xa1a1aa),
        ThemeSpec::new("Nord", 0x2a303c, 0x88c0d0),
        ThemeSpec::new("Rosé", 0x191724, 0xebbcba),
        ThemeSpec::new("Forest", 0x0e1512, 0x4cb782),
        ThemeSpec::new("takt Light", 0xf5f5f4, 0x5e6ad2),
        ThemeSpec::new("Paper", 0xf7f7f7, 0x26262b),
        ThemeSpec::new("Sand", 0xf1ebe0, 0xb4541f),
        ThemeSpec::new("Solarized Light", 0xeee8d5, 0x1f6fa8),
    ]
}

macro_rules! choice {
    ($(#[$meta:meta])* $name:ident { $($variant:ident = $text:literal, $label:literal;)+ }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
        pub enum $name {
            #[default]
            $($variant,)+
        }

        impl $name {
            pub const ALL: &[Self] = &[$(Self::$variant,)+];

            /// As written in the file.
            pub fn key(self) -> &'static str {
                match self { $(Self::$variant => $text,)+ }
            }

            pub fn label(self) -> &'static str {
                match self { $(Self::$variant => $label,)+ }
            }

            fn parse(text: &str) -> Option<Self> {
                let text = text.trim().to_lowercase();
                Self::ALL.iter().copied().find(|choice| choice.key() == text)
            }
        }
    };
}

// `#[default]` lands on the first variant of each list.
choice! {
    /// Which of the two chosen themes is shown.
    Mode {
        System = "system", "System";
        Light = "light", "Light";
        Dark = "dark", "Dark";
    }
}

choice! {
    /// What the title bar and the sidebar are made of.
    WindowMaterial {
        Auto = "auto", "Auto";
        Frosted = "frosted", "Frosted";
        Opaque = "opaque", "Opaque";
    }
}

choice! {
    TextSize {
        Default = "default", "Default";
        Small = "small", "Small";
        Large = "large", "Large";
    }
}

impl TextSize {
    /// The window's rem. The design's sizes are drawn at 15.
    pub fn rem(self) -> f32 {
        match self {
            Self::Small => 14.,
            Self::Default => 15.,
            Self::Large => 16.5,
        }
    }
}

pub const DEFAULT_FONT: &str = "Inter";
pub const DEFAULT_MONO_FONT: &str = "Geist Mono";

pub const DEFAULT_HOUR_HEIGHT: u32 = 52;
/// The heights offered in the settings, by name.
pub const NAMED_HOUR_HEIGHTS: [(&str, u32); 3] = [
    ("Compact", 36),
    ("Default", DEFAULT_HOUR_HEIGHT),
    ("Tall", 80),
];
/// The heights zooming steps through. At the lowest a whole day fits a small
/// window; at the highest five minutes can be told apart.
const HOUR_HEIGHTS: [u32; 8] = [28, 36, 44, DEFAULT_HOUR_HEIGHT, 64, 80, 104, 140];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Appearance {
    pub mode: Mode,
    /// The theme used in light mode, by name.
    pub light: String,
    /// The theme used in dark mode, by name.
    pub dark: String,
    pub window: WindowMaterial,
    pub font: String,
    pub mono_font: String,
    pub text_size: TextSize,
    /// The sidebar is shown.
    pub sidebar: bool,
    /// Height of an hour in the day and week views, in pixels.
    pub hour_height: u32,
    /// The user's own themes.
    pub themes: Vec<ThemeSpec>,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            mode: Mode::System,
            light: "takt Light".into(),
            dark: "takt Dark".into(),
            window: WindowMaterial::Auto,
            font: DEFAULT_FONT.into(),
            mono_font: DEFAULT_MONO_FONT.into(),
            text_size: TextSize::Default,
            sidebar: true,
            hour_height: DEFAULT_HOUR_HEIGHT,
            themes: Vec::new(),
        }
    }
}

impl Appearance {
    /// The user's themes, then the built-in ones they do not replace, of one
    /// kind only.
    pub fn choices(&self, dark: bool) -> Vec<ThemeSpec> {
        let built_in = built_in_themes();
        let own = self.themes.iter().cloned();
        let rest = built_in
            .into_iter()
            .filter(|theme| !self.themes.iter().any(|own| own.name == theme.name));
        own.chain(rest).filter(|t| t.is_dark() == dark).collect()
    }

    /// The theme for a mode. A name that is unknown, or of a theme of the
    /// other kind, gives takt's own.
    pub fn theme(&self, dark: bool) -> ThemeSpec {
        let name = if dark { &self.dark } else { &self.light };
        self.choices(dark)
            .into_iter()
            .find(|theme| theme.name == *name)
            .unwrap_or_else(|| {
                built_in_themes()
                    .into_iter()
                    .find(|theme| theme.is_dark() == dark)
                    .expect("there is a built-in theme of each kind")
            })
    }

    /// Makes the hours one step taller or shorter.
    pub fn zoom(&mut self, taller: bool) {
        let next = if taller {
            HOUR_HEIGHTS.into_iter().find(|h| *h > self.hour_height)
        } else {
            HOUR_HEIGHTS.into_iter().rfind(|h| *h < self.hour_height)
        };
        self.hour_height = next.unwrap_or(self.hour_height);
    }

    pub fn set_theme(&mut self, dark: bool, name: &str) {
        let slot = if dark {
            &mut self.dark
        } else {
            &mut self.light
        };
        *slot = name.to_owned();
    }

    /// The user's own theme with this name.
    pub fn own_theme_mut(&mut self, name: &str) -> Option<&mut ThemeSpec> {
        self.themes.iter_mut().find(|theme| theme.name == name)
    }

    /// Whether a theme has this name.
    fn taken(&self, name: &str) -> bool {
        self.themes.iter().any(|theme| theme.name == name)
            || built_in_themes().iter().any(|theme| theme.name == name)
    }

    /// Gives one of the user's themes another base. When that turns a dark
    /// theme into a light one, or the reverse, it becomes the theme of the
    /// other mode and that mode is switched to: it must not vanish while it
    /// is being changed.
    pub fn set_base(&mut self, name: &str, base: u32) {
        let Some(theme) = self.own_theme_mut(name) else {
            return;
        };
        let was_dark = theme.is_dark();
        theme.base = base;
        let dark = theme.is_dark();
        if dark != was_dark {
            self.set_theme(dark, name);
            self.mode = if dark { Mode::Dark } else { Mode::Light };
        }
    }

    /// Renames one of the user's themes. False when the name is empty or in
    /// use, and nothing changed.
    pub fn rename_theme(&mut self, from: &str, to: &str) -> bool {
        if to.is_empty() || self.taken(to) {
            return false;
        }
        let Some(theme) = self.own_theme_mut(from) else {
            return false;
        };
        theme.name = to.to_owned();
        for slot in [&mut self.light, &mut self.dark] {
            if slot == from {
                *slot = to.to_owned();
            }
        }
        true
    }

    /// Deletes one of the user's themes. A mode that used it goes back to
    /// takt's own theme.
    pub fn remove_theme(&mut self, name: &str) {
        self.themes.retain(|theme| theme.name != name);
        let defaults = Self::default();
        for (slot, default) in [
            (&mut self.light, defaults.light),
            (&mut self.dark, defaults.dark),
        ] {
            if slot == name {
                *slot = default;
            }
        }
    }

    /// A name for a copy of `name` that no theme has yet.
    pub fn free_name(&self, name: &str) -> String {
        let first = format!("My {name}");
        if !self.taken(&first) {
            return first;
        }
        (2..)
            .map(|n| format!("{first} {n}"))
            .find(|name| !self.taken(name))
            .expect("some number is free")
    }

    /// The file's text.
    pub fn to_toml(&self) -> String {
        let quoted = |text: &str| toml::Value::String(text.to_owned()).to_string();
        let mut out = String::from(
            "# How takt looks. takt rewrites this file when you change something in\n\
             # Settings (Ctrl+,). Your own [[theme]] tables are kept; comments are not.\n\n",
        );
        for (key, value) in [
            ("mode", quoted(self.mode.key())),
            ("light", quoted(&self.light)),
            ("dark", quoted(&self.dark)),
            ("window", quoted(self.window.key())),
            ("font", quoted(&self.font)),
            ("mono_font", quoted(&self.mono_font)),
            ("text_size", quoted(self.text_size.key())),
            ("sidebar", self.sidebar.to_string()),
            ("hour_height", self.hour_height.to_string()),
        ] {
            let _ = writeln!(out, "{key} = {value}");
        }
        for theme in &self.themes {
            let _ = write!(
                out,
                "\n[[theme]]\nname = {}\nbase = {}\naccent = {}\ncontrast = {}\n",
                quoted(&theme.name),
                quoted(&color::format(theme.base)),
                quoted(&color::format(theme.accent)),
                theme.contrast
            );
        }
        out
    }
}

/// What a file held.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    pub settings: Appearance,
    /// Something in the file could not be read, so writing the settings back
    /// would lose it.
    pub damaged: bool,
}

/// Reads the settings. A missing file gives the defaults. A value takt cannot
/// read is logged and replaced by its default, so a typo never blocks startup.
pub fn load(path: &Path) -> Loaded {
    match std::fs::read_to_string(path) {
        Ok(text) => parse(&text),
        Err(error) => {
            let missing = error.kind() == std::io::ErrorKind::NotFound;
            if !missing {
                tracing::warn!(%error, "cannot read appearance.toml");
            }
            Loaded {
                settings: Appearance::default(),
                damaged: !missing,
            }
        }
    }
}

pub fn parse(text: &str) -> Loaded {
    let table = match text.parse::<toml::Table>() {
        Ok(table) => table,
        Err(error) => {
            tracing::warn!(%error, "cannot read appearance.toml");
            return Loaded {
                settings: Appearance::default(),
                damaged: true,
            };
        }
    };
    let mut damaged = false;
    let mut settings = Appearance::default();
    for (key, value) in &table {
        let read = match key.as_str() {
            "mode" => read_choice(value, Mode::parse, &mut settings.mode),
            "window" => read_choice(value, WindowMaterial::parse, &mut settings.window),
            "text_size" => read_choice(value, TextSize::parse, &mut settings.text_size),
            "light" => read_text(value, &mut settings.light),
            "dark" => read_text(value, &mut settings.dark),
            "font" => read_text(value, &mut settings.font),
            "mono_font" => read_text(value, &mut settings.mono_font),
            "sidebar" => value
                .as_bool()
                .map(|shown| settings.sidebar = shown)
                .is_some(),
            "hour_height" => value
                .as_integer()
                .map(|height| {
                    let (low, high) = (HOUR_HEIGHTS[0], HOUR_HEIGHTS[HOUR_HEIGHTS.len() - 1]);
                    settings.hour_height = height.clamp(low.into(), high.into()) as u32;
                })
                .is_some(),
            "theme" => value.as_array().is_some_and(|themes| {
                settings.themes = themes.iter().filter_map(read_theme).collect();
                settings.themes.len() == themes.len()
            }),
            _ => false,
        };
        if !read {
            tracing::warn!(key, %value, "ignoring something in appearance.toml");
            damaged = true;
        }
    }
    Loaded { settings, damaged }
}

fn read_choice<T>(value: &toml::Value, parse: fn(&str) -> Option<T>, slot: &mut T) -> bool {
    match value.as_str().and_then(parse) {
        Some(choice) => {
            *slot = choice;
            true
        }
        None => false,
    }
}

fn read_text(value: &toml::Value, slot: &mut String) -> bool {
    match value.as_str().map(str::trim) {
        Some(text) if !text.is_empty() => {
            *slot = text.to_owned();
            true
        }
        _ => false,
    }
}

fn read_theme(value: &toml::Value) -> Option<ThemeSpec> {
    let text = |key: &str| value.get(key)?.as_str().map(str::trim);
    let contrast = match value.get("contrast") {
        None => DEFAULT_CONTRAST,
        Some(contrast) => contrast.as_integer()?.clamp(0, 100) as u8,
    };
    Some(ThemeSpec {
        name: text("name")
            .filter(|name| !name.is_empty())
            .map(str::to_owned)?,
        base: color::parse(text("base")?)?,
        accent: color::parse(text("accent")?)?,
        contrast,
    })
}

/// Writes the settings through a temporary file, so a crash never leaves half
/// of one. With `keep_old`, what the file held stays beside it as
/// `appearance.toml.bak`.
pub fn save(path: &Path, settings: &Appearance, keep_old: bool) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if keep_old && path.is_file() {
        std::fs::copy(path, path.with_extension("toml.bak"))?;
    }
    let temporary = path.with_extension("toml.tmp");
    std::fs::write(&temporary, settings.to_toml())?;
    std::fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own(name: &str, base: u32) -> ThemeSpec {
        ThemeSpec {
            name: name.into(),
            base,
            accent: 0xb07cff,
            contrast: 70,
        }
    }

    #[test]
    fn zooming_steps_and_stops_at_the_ends() {
        let mut settings = Appearance::default();
        settings.zoom(true);
        assert_eq!(settings.hour_height, 64);
        for _ in 0..20 {
            settings.zoom(true);
        }
        assert_eq!(settings.hour_height, 140);
        for _ in 0..20 {
            settings.zoom(false);
        }
        assert_eq!(settings.hour_height, 28);
        // A height typed into the file is kept, within reason.
        assert_eq!(parse("hour_height = 50").settings.hour_height, 50);
        assert_eq!(parse("hour_height = 9000").settings.hour_height, 140);
        assert_eq!(parse("hour_height = -3").settings.hour_height, 28);
    }

    #[test]
    fn settings_round_trip() {
        let settings = Appearance {
            mode: Mode::Dark,
            light: "Sand".into(),
            dark: "Say \"Plum\"".into(),
            window: WindowMaterial::Opaque,
            font: "Geist".into(),
            mono_font: "Consolas".into(),
            text_size: TextSize::Large,
            sidebar: false,
            hour_height: 80,
            themes: vec![own("Say \"Plum\"", 0x17131c), own("Snow", 0xffffff)],
        };
        let loaded = parse(&settings.to_toml());
        assert_eq!(loaded.settings, settings);
        assert!(!loaded.damaged);
        assert_eq!(settings.theme(true), settings.themes[0]);
    }

    #[test]
    fn own_themes_are_renamed_recoloured_and_removed() {
        let mut settings = Appearance {
            dark: "Plum".into(),
            themes: vec![own("Plum", 0x17131c)],
            ..Appearance::default()
        };
        assert!(!settings.rename_theme("Plum", ""));
        assert!(!settings.rename_theme("Plum", "Nord"), "taken");
        assert!(!settings.rename_theme("Nord", "Mine"), "not the user's");
        assert!(settings.rename_theme("Plum", "Prune"));
        assert_eq!(settings.theme(true).name, "Prune");

        settings.set_base("Prune", 0x201a28);
        assert_eq!(settings.theme(true).base, 0x201a28);
        assert_eq!(settings.mode, Mode::System);
        // Made light, it is the light theme and still the one shown.
        settings.set_base("Prune", 0xf4eefa);
        assert_eq!(settings.theme(false).name, "Prune");
        assert_eq!(settings.mode, Mode::Light);
        assert_eq!(settings.theme(true).name, "takt Dark");

        settings.remove_theme("Prune");
        assert!(settings.themes.is_empty());
        assert_eq!(settings.light, "takt Light");
    }

    #[test]
    fn an_empty_file_gives_the_defaults() {
        let loaded = parse("");
        assert_eq!(loaded.settings, Appearance::default());
        assert!(!loaded.damaged);
        assert_eq!(Appearance::default().mode, Mode::System);
        assert_eq!(Appearance::default().text_size.rem(), 15.);
    }

    #[test]
    fn unreadable_values_are_skipped_one_by_one() {
        let loaded = parse(
            "mode = \"dusk\"\nfont = 3\nsidebar = false\nwindow = \"Frosted\"\ncolour = 1\n\
             [[theme]]\nname = \"Bad\"\nbase = \"blue\"\naccent = \"#fff\"\n\
             [[theme]]\nname = \"Good\"\nbase = \"#111\"\naccent = \"#ff0\"\ncontrast = 900\n",
        );
        assert!(loaded.damaged);
        let settings = loaded.settings;
        assert_eq!(settings.mode, Mode::System);
        assert_eq!(settings.font, DEFAULT_FONT);
        assert!(!settings.sidebar);
        assert_eq!(settings.window, WindowMaterial::Frosted);
        assert_eq!(
            settings.themes,
            [ThemeSpec {
                name: "Good".into(),
                base: 0x111111,
                accent: 0xffff00,
                contrast: 100
            }]
        );
        assert!(parse("mode = ").damaged);
    }

    #[test]
    fn a_theme_of_the_wrong_kind_or_name_falls_back() {
        let mut settings = Appearance::default();
        settings.set_theme(true, "Sand");
        settings.set_theme(false, "Nowhere");
        assert_eq!(settings.theme(true).name, "takt Dark");
        assert_eq!(settings.theme(false).name, "takt Light");
        settings.set_theme(false, "Sand");
        assert_eq!(settings.theme(false).name, "Sand");
    }

    #[test]
    fn own_themes_come_first_and_replace_built_in_ones() {
        let settings = Appearance {
            themes: vec![own("Nord", 0x101010)],
            ..Appearance::default()
        };
        let dark = settings.choices(true);
        assert_eq!(dark[0], settings.themes[0]);
        assert_eq!(dark.iter().filter(|t| t.name == "Nord").count(), 1);
        assert!(dark.iter().all(ThemeSpec::is_dark));
        assert!(settings.choices(false).iter().all(|t| !t.is_dark()));
        assert_eq!(settings.free_name("Nord"), "My Nord");
        let settings = Appearance {
            themes: vec![own("My Nord", 0), own("My Nord 2", 0)],
            ..Appearance::default()
        };
        assert_eq!(settings.free_name("Nord"), "My Nord 3");
    }

    #[test]
    fn saving_keeps_a_damaged_file_beside_the_new_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config").join("appearance.toml");
        assert_eq!(load(&path).settings, Appearance::default());
        save(&path, &Appearance::default(), true).unwrap();
        assert!(!path.with_extension("toml.bak").exists());

        std::fs::write(&path, "mode = oops").unwrap();
        let loaded = load(&path);
        assert!(loaded.damaged);
        save(&path, &loaded.settings, loaded.damaged).unwrap();
        assert_eq!(
            std::fs::read_to_string(path.with_extension("toml.bak")).unwrap(),
            "mode = oops"
        );
        assert!(!load(&path).damaged);
        assert!(!path.with_extension("toml.tmp").exists());
    }
}
