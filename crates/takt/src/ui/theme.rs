//! takt's design tokens, the same ones as the Figma file "takt", page
//! Foundations. Change a value in both places.
//!
//! Views read [`tokens`]; [`init`] also hands them to gpui-kit's theme so its
//! own controls (inputs, menus, dialogs) match.

use std::borrow::Cow;
use std::rc::Rc;

use gpui_kit::component::{ActiveTheme as _, Theme, ThemeConfig};
use gpui_kit::*;
use serde_json::json;

pub const FONT: &str = "Geist";
pub const MONO_FONT: &str = "Geist Mono";

/// Event blocks and chips.
pub const RADIUS_SM: f32 = 4.;
/// Controls and rows.
pub const RADIUS_MD: f32 = 6.;
/// The surface panel and popovers.
pub const RADIUS_LG: f32 = 10.;

/// Height of buttons, inputs and rows.
pub const CONTROL_HEIGHT: f32 = 28.;

const FONTS: [&[u8]; 5] = [
    include_bytes!("../../assets/fonts/Geist-Regular.otf"),
    include_bytes!("../../assets/fonts/Geist-Medium.otf"),
    include_bytes!("../../assets/fonts/Geist-SemiBold.otf"),
    include_bytes!("../../assets/fonts/GeistMono-Regular.otf"),
    include_bytes!("../../assets/fonts/GeistMono-Medium.otf"),
];

/// Colours as 0xRRGGBBAA.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Palette {
    bg_app: u32,
    bg_surface: u32,
    bg_weekend: u32,
    bg_raised: u32,
    bg_control: u32,
    bg_hover: u32,
    bg_selected: u32,
    scrim: u32,
    border_subtle: u32,
    border: u32,
    border_strong: u32,
    text: u32,
    text_secondary: u32,
    text_tertiary: u32,
    on_accent: u32,
    accent: u32,
    accent_hover: u32,
    accent_subtle: u32,
    accent_text: u32,
    danger: u32,
    danger_text: u32,
    danger_subtle: u32,
    success: u32,
    warning: u32,
    info: u32,
}

const LIGHT: Palette = Palette {
    bg_app: 0xf4f5f6ff,
    bg_surface: 0xffffffff,
    bg_weekend: 0xfafafbff,
    bg_raised: 0xffffffff,
    bg_control: 0xffffffff,
    bg_hover: 0x0000000a,
    bg_selected: 0x00000012,
    scrim: 0x00000066,
    border_subtle: 0xedeef0ff,
    border: 0xe1e3e7ff,
    border_strong: 0xd0d3d9ff,
    text: 0x1a1b1eff,
    text_secondary: 0x4a4d55ff,
    text_tertiary: 0x6e737eff,
    on_accent: 0xffffffff,
    accent: 0x5e6ad2ff,
    accent_hover: 0x4f5abfff,
    accent_subtle: 0xecedfbff,
    accent_text: 0x4f5abfff,
    danger: 0xe5484dff,
    danger_text: 0xc62a2fff,
    danger_subtle: 0xfdececff,
    success: 0x18794eff,
    warning: 0xa35200ff,
    info: 0x006adcff,
};

const DARK: Palette = Palette {
    bg_app: 0x0c0d0eff,
    bg_surface: 0x141517ff,
    bg_weekend: 0x111214ff,
    bg_raised: 0x1c1d21ff,
    bg_control: 0x1f2125ff,
    bg_hover: 0xffffff0d,
    bg_selected: 0xffffff17,
    scrim: 0x00000099,
    border_subtle: 0x1f2125ff,
    border: 0x292b30ff,
    border_strong: 0x3a3d44ff,
    text: 0xf1f2f4ff,
    text_secondary: 0xb4b8c1ff,
    text_tertiary: 0x8a8f98ff,
    on_accent: 0xffffffff,
    accent: 0x5e6ad2ff,
    accent_hover: 0x6f7ae0ff,
    accent_subtle: 0x5e6ad238,
    accent_text: 0xa5acecff,
    danger: 0xff6369ff,
    danger_text: 0xff6369ff,
    danger_subtle: 0xe5484d33,
    success: 0x4cc38aff,
    warning: 0xf1a10dff,
    info: 0x52a9ffff,
};

/// The colours of the current mode.
#[derive(Debug, Clone, Copy)]
pub struct Tokens {
    pub dark: bool,
    /// Window chrome: title bar and sidebar.
    pub bg_app: Hsla,
    /// The calendar panel.
    pub bg_surface: Hsla,
    /// Weekend columns and days outside the month.
    pub bg_weekend: Hsla,
    /// Popovers and dialogs.
    pub bg_raised: Hsla,
    /// Outline buttons and inputs.
    pub bg_control: Hsla,
    pub bg_hover: Hsla,
    pub bg_selected: Hsla,
    /// Hour and day lines.
    pub border_subtle: Hsla,
    /// Panel and control edges.
    pub border: Hsla,
    /// Checkboxes.
    pub border_strong: Hsla,
    pub text: Hsla,
    pub text_secondary: Hsla,
    pub text_tertiary: Hsla,
    pub on_accent: Hsla,
    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub accent_subtle: Hsla,
    pub accent_text: Hsla,
    pub danger: Hsla,
    pub danger_text: Hsla,
    pub danger_subtle: Hsla,
    pub success: Hsla,
    pub warning: Hsla,
    pub info: Hsla,
}

impl Tokens {
    fn new(dark: bool) -> Self {
        let p = if dark { DARK } else { LIGHT };
        let c = |value: u32| Hsla::from(rgba(value));
        Self {
            dark,
            bg_app: c(p.bg_app),
            bg_surface: c(p.bg_surface),
            bg_weekend: c(p.bg_weekend),
            bg_raised: c(p.bg_raised),
            bg_control: c(p.bg_control),
            bg_hover: c(p.bg_hover),
            bg_selected: c(p.bg_selected),
            border_subtle: c(p.border_subtle),
            border: c(p.border),
            border_strong: c(p.border_strong),
            text: c(p.text),
            text_secondary: c(p.text_secondary),
            text_tertiary: c(p.text_tertiary),
            on_accent: c(p.on_accent),
            accent: c(p.accent),
            accent_hover: c(p.accent_hover),
            accent_subtle: c(p.accent_subtle),
            accent_text: c(p.accent_text),
            danger: c(p.danger),
            danger_text: c(p.danger_text),
            danger_subtle: c(p.danger_subtle),
            success: c(p.success),
            warning: c(p.warning),
            info: c(p.info),
        }
    }
}

pub fn tokens(cx: &App) -> Tokens {
    Tokens::new(cx.theme().is_dark())
}

/// Loads the bundled fonts and gives gpui-kit takt's light and dark themes.
/// Call once, after `gpui_kit::init`.
pub fn init(cx: &mut App) {
    let fonts = FONTS.into_iter().map(Cow::Borrowed).collect();
    if let Err(error) = cx.text_system().add_fonts(fonts) {
        tracing::error!(%error, "cannot load the bundled fonts");
    }
    let mode = cx.theme().mode;
    Theme::update(cx, |theme| {
        theme.light_theme = Rc::new(theme_config(false));
        theme.dark_theme = Rc::new(theme_config(true));
    });
    // Applies the new themes even though the mode stays the same.
    Theme::change(mode, None, cx);
}

/// The tokens as a gpui-kit theme.
fn theme_config(dark: bool) -> ThemeConfig {
    let p = if dark { DARK } else { LIGHT };
    let colors: serde_json::Map<_, _> = [
        ("background", p.bg_surface),
        ("foreground", p.text),
        ("border", p.border),
        ("input.border", p.border),
        ("ring", p.accent),
        ("caret", p.accent),
        ("selection.background", (p.accent & 0xffff_ff00) | 0x4d),
        ("overlay", p.scrim),
        ("accent.background", p.bg_hover),
        ("accent.foreground", p.text),
        ("muted.background", p.bg_app),
        ("muted.foreground", p.text_tertiary),
        ("popover.background", p.bg_raised),
        ("popover.foreground", p.text),
        ("primary.background", p.accent),
        ("primary.hover.background", p.accent_hover),
        ("primary.active.background", p.accent_hover),
        ("primary.foreground", p.on_accent),
        ("secondary.background", p.bg_control),
        ("secondary.hover.background", p.bg_hover),
        ("secondary.active.background", p.bg_selected),
        ("secondary.foreground", p.text_secondary),
        ("button.background", p.bg_control),
        ("button.hover.background", p.bg_hover),
        ("button.active.background", p.bg_selected),
        ("button.foreground", p.text),
        ("button.primary.background", p.accent),
        ("button.primary.hover.background", p.accent_hover),
        ("button.primary.active.background", p.accent_hover),
        ("button.primary.foreground", p.on_accent),
        ("button.danger.background", p.danger_subtle),
        ("button.danger.hover.background", p.danger_subtle),
        ("button.danger.active.background", p.danger_subtle),
        ("button.danger.foreground", p.danger_text),
        ("danger.background", p.danger),
        ("danger.foreground", p.on_accent),
        ("success.background", p.success),
        ("warning.background", p.warning),
        ("info.background", p.info),
        ("link", p.accent_text),
        ("link.hover", p.accent_text),
        ("link.active", p.accent_text),
        ("list.background", 0),
        ("list.hover.background", p.bg_hover),
        ("list.active.background", p.bg_selected),
        ("list.active.border", 0),
        ("scrollbar.background", 0),
        ("scrollbar.thumb.background", p.border_strong),
        ("scrollbar.thumb.hover.background", p.text_tertiary),
        ("sidebar.background", p.bg_app),
        ("sidebar.foreground", p.text),
        ("sidebar.border", 0),
        ("title_bar.background", p.bg_app),
        ("title_bar.border", 0),
    ]
    .into_iter()
    .map(|(name, value): (&str, u32)| (name.to_owned(), format!("#{value:08x}").into()))
    .collect();
    serde_json::from_value(json!({
        "name": if dark { "takt dark" } else { "takt light" },
        "mode": if dark { "dark" } else { "light" },
        // gpui-kit sizes its text in rems: at 15, its small text is 13 px.
        "font.size": 15.,
        "font.family": FONT,
        "mono_font.family": MONO_FONT,
        "mono_font.size": 12.,
        "radius": RADIUS_MD as usize,
        "radius.lg": RADIUS_LG as usize,
        "shadow": false,
        "colors": colors,
    }))
    .expect("the theme is valid")
}

/// How an event in some calendar colour is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventTint {
    /// Behind the text, 0xRRGGBB.
    pub fill: u32,
    /// The bar at the left edge, and outlines.
    pub bar: u32,
    pub text: u32,
}

fn channels(color: u32) -> [f64; 3] {
    [16, 8, 0].map(|shift| f64::from((color >> shift) & 0xff))
}

/// `amount` of `b` over `a`.
fn mix(a: u32, b: u32, amount: f64) -> u32 {
    let (a, b) = (channels(a), channels(b));
    (0..3).fold(0, |color, i| {
        let value = (a[i] + (b[i] - a[i]) * amount).round() as u32;
        (color << 8) | value.min(0xff)
    })
}

/// WCAG relative luminance.
fn luminance(color: u32) -> f64 {
    let [r, g, b] = channels(color).map(|value| {
        let value = value / 255.;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// WCAG contrast ratio.
fn contrast(a: u32, b: u32) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Mixes `color` toward `end` in steps of 5% until it stands out from `behind`.
fn until_contrast(color: u32, end: u32, behind: u32, wanted: f64) -> u32 {
    (0..=20)
        .map(|step| mix(color, end, f64::from(step) * 0.05))
        .find(|mixed| contrast(*mixed, behind) >= wanted)
        .unwrap_or(end)
}

/// Google's calendar colours are picked for solid blocks. This turns one into
/// a quiet fill, a bar in the colour itself, and text that reads on the fill.
pub fn event_tint(color: u32, dark: bool) -> EventTint {
    let surface = if dark { DARK } else { LIGHT }.bg_surface >> 8;
    if dark {
        let fill = mix(surface, color, 0.26);
        EventTint {
            fill,
            bar: until_contrast(color, 0xffffff, surface, 3.),
            text: until_contrast(color, 0xffffff, fill, 5.5),
        }
    } else {
        let fill = mix(surface, color, 0.14);
        EventTint {
            fill,
            bar: color,
            text: until_contrast(color, 0x000000, fill, 5.5),
        }
    }
}

/// The design system's text styles.
pub trait TextStyles: Styled + Sized {
    fn title_large(self) -> Self {
        text(self, 20., 28., FontWeight::SEMIBOLD)
    }
    fn title_medium(self) -> Self {
        text(self, 15., 22., FontWeight::SEMIBOLD)
    }
    fn body(self) -> Self {
        text(self, 13., 20., FontWeight::NORMAL)
    }
    fn body_medium(self) -> Self {
        text(self, 13., 20., FontWeight::MEDIUM)
    }
    fn body_strong(self) -> Self {
        text(self, 13., 20., FontWeight::SEMIBOLD)
    }
    fn caption(self) -> Self {
        text(self, 12., 16., FontWeight::NORMAL)
    }
    fn caption_medium(self) -> Self {
        text(self, 12., 16., FontWeight::MEDIUM)
    }
    fn micro(self) -> Self {
        text(self, 11., 14., FontWeight::MEDIUM)
    }
    fn mono(self) -> Self {
        text(self, 12., 18., FontWeight::NORMAL).font_family(MONO_FONT)
    }
}

impl<T: Styled + Sized> TextStyles for T {}

fn text<T: Styled>(element: T, size: f32, line: f32, weight: FontWeight) -> T {
    element
        .text_size(px(size))
        .line_height(px(line))
        .font_weight(weight)
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that brings in GPUI's `test` macro, which shadows `#[test]`.
    use super::{DARK, EventTint, LIGHT, contrast, event_tint, theme_config};

    /// Google's eleven event colours, and colours at the edges.
    const COLORS: [u32; 15] = [
        0xd50000, 0xe67c73, 0xf4511e, 0xf6bf26, 0x33b679, 0x0b8043, 0x039be5, 0x3f51b5, 0x7986cb,
        0x8e24aa, 0x616161, 0x000000, 0xffffff, 0xffff00, 0x9fe1e7,
    ];

    #[test]
    fn event_text_reads_on_its_fill() {
        for color in COLORS {
            for dark in [false, true] {
                let tint = event_tint(color, dark);
                assert!(
                    contrast(tint.text, tint.fill) >= 4.5,
                    "{color:06x} dark={dark}: {tint:x?}"
                );
            }
        }
    }

    #[test]
    fn dark_bars_stand_out_from_the_surface() {
        for color in COLORS {
            let bar = event_tint(color, true).bar;
            assert!(contrast(bar, DARK.bg_surface >> 8) >= 3., "{color:06x}");
        }
    }

    #[test]
    fn a_readable_colour_is_kept_as_the_bar() {
        assert_eq!(event_tint(0x039be5, false).bar, 0x039be5);
        assert_eq!(
            event_tint(0x000000, false),
            EventTint {
                fill: 0xdbdbdb,
                bar: 0x000000,
                text: 0x000000
            }
        );
    }

    #[test]
    fn text_tokens_read_on_every_background() {
        for p in [LIGHT, DARK] {
            for text in [p.text, p.text_secondary, p.text_tertiary, p.danger_text] {
                for behind in [p.bg_app, p.bg_surface, p.bg_raised] {
                    let ratio = contrast(text >> 8, behind >> 8);
                    assert!(ratio >= 4.3, "{text:08x} on {behind:08x}: {ratio}");
                }
            }
            assert!(contrast(p.on_accent >> 8, p.accent >> 8) >= 4.5);
        }
    }

    #[test]
    fn both_themes_parse() {
        assert_eq!(theme_config(false).name, "takt light");
        assert_eq!(theme_config(true).name, "takt dark");
    }
}
