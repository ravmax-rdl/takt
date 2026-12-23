//! takt's design tokens. Every colour is worked out from a theme's base,
//! accent and contrast, the way Linear generates its themes, so a theme is
//! three values and any of them stays readable.
//!
//! Views read [`tokens`]; the same colours go to gpui-kit's theme so its own
//! controls (inputs, menus, dialogs) match.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::LazyLock;

use gpui_kit::component::{ActiveTheme as _, Theme, ThemeConfig};
use gpui_kit::*;
use serde_json::json;

use crate::appearance::{Appearance, DEFAULT_MONO_FONT, ThemeSpec};
use crate::ui::color::{Oklch, contrast, luminance, mix, until_contrast};

/// Event blocks and chips.
pub const RADIUS_SM: f32 = 5.;
/// Rows, inputs and list items.
pub const RADIUS_MD: f32 = 7.;
/// The surface panel and popovers.
pub const RADIUS_LG: f32 = 12.;
/// Buttons and property pills: round at both ends.
pub const RADIUS_PILL: f32 = 999.;

/// Height of buttons, inputs and rows.
pub const CONTROL_HEIGHT: f32 = 28.;

/// The rem the design's text sizes are drawn at.
const DESIGN_REM: f32 = 15.;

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

/// A dark base at least this light has a surface darker than itself.
const INSET_FROM: f64 = 0.2;

/// The colour with an alpha of `amount`, as 0xRRGGBBAA.
fn alpha(color: u32, amount: f64) -> u32 {
    (color << 8) | (amount.clamp(0., 1.) * 255.).round() as u32
}

fn solid(color: u32) -> u32 {
    alpha(color, 1.)
}

impl Palette {
    fn generate(spec: &ThemeSpec) -> Self {
        let dark = spec.is_dark();
        // 1 at the default contrast.
        let k = 0.5 + f64::from(spec.contrast.min(100)) / 100.;
        let mut base = Oklch::from_rgb(spec.base);
        // Between these no text colour could stand out.
        base.l = if dark {
            base.l.min(0.34)
        } else {
            base.l.max(0.86)
        };
        let app = base.to_rgb();
        let raise = |step: f64| {
            let raised = Oklch {
                l: (base.l + step * k).min(1.),
                // Light surfaces fade to white, dark ones keep their hue.
                c: if dark { base.c } else { base.c * 0.45 },
                h: base.h,
            };
            raised.to_rgb()
        };
        let (surface, raised, control) = if dark && base.l > INSET_FROM {
            // Room below the chrome: the calendar is set into it, the way
            // Linear sets its canvas, and cards rise back above.
            (raise(-0.042), raise(0.018), raise(0.030))
        } else if dark {
            (raise(0.028), raise(0.062), raise(0.080))
        } else {
            (raise(0.035), raise(0.045), raise(0.045))
        };
        let weekend = mix(surface, app, 0.45);
        // Text has to read on all of these.
        let grounds = [app, surface, weekend, raised];
        let reads = |color: u32, ratio: f64| {
            grounds
                .iter()
                .all(|ground| contrast(color, *ground) >= ratio)
        };
        // The step of `tone` nearest the grounds that reaches `ratio`.
        let readable = |tone: Oklch, from: f64, ratio: f64| {
            let end = if dark { 1. } else { 0. };
            (0..=200)
                .map(|step| {
                    tone.with_l(from + (end - from) * f64::from(step) / 200.)
                        .to_rgb()
                })
                .find(|color| reads(*color, ratio))
                .unwrap_or(if dark { 0xffffff } else { 0x000000 })
        };
        let amount = f64::from(spec.contrast.min(100));
        let neutral = Oklch {
            c: base.c.min(0.012),
            ..base
        };
        let text = readable(neutral, base.l, 11.5 + 0.06 * amount);
        let secondary = readable(neutral, base.l, 6.5 + 0.03 * amount);
        let tertiary = readable(neutral, base.l, 4.5 + 0.01 * amount);
        let line = |dark_amount: f64, light_amount: f64| {
            alpha(text, k * if dark { dark_amount } else { light_amount })
        };
        let signal = |c: f64, h: f64| {
            let from = if dark { 0.62 } else { 0.66 };
            readable(Oklch { l: from, c, h }, from, 4.5)
        };

        let accent = spec.accent & 0xff_ffff;
        let on_accent = if contrast(accent, 0xffffff) >= 4.5 {
            0xffffff
        } else {
            0x000000
        };
        // Away from the label, so it never gets harder to read.
        let hover = Oklch::from_rgb(accent);
        let hover = hover.with_l(hover.l + if on_accent == 0 { 0.045 } else { -0.045 });
        let end = if dark { 0xffffff } else { 0x000000 };
        // The accent, moved toward `end` until it reads as text.
        let accent_text = (0..=20)
            .map(|step| mix(accent, end, f64::from(step) * 0.05))
            .find(|color| reads(*color, 4.5))
            .unwrap_or(end);
        let danger = until_contrast(
            Oklch {
                l: 0.63,
                c: 0.2,
                h: 24.,
            }
            .to_rgb(),
            0x000000,
            0xffffff,
            4.5,
        );
        Self {
            bg_app: solid(app),
            bg_surface: solid(surface),
            bg_weekend: solid(weekend),
            bg_raised: solid(raised),
            bg_control: solid(control),
            bg_hover: alpha(text, if dark { 0.055 } else { 0.045 }),
            bg_selected: alpha(text, if dark { 0.095 } else { 0.08 }),
            scrim: if dark { 0x00000099 } else { 0x00000052 },
            border_subtle: line(0.055, 0.065),
            border: line(0.09, 0.105),
            border_strong: line(0.22, 0.24),
            text: solid(text),
            text_secondary: solid(secondary),
            text_tertiary: solid(tertiary),
            on_accent: solid(on_accent),
            accent: solid(accent),
            accent_hover: solid(hover.to_rgb()),
            accent_subtle: alpha(accent, if dark { 0.22 } else { 0.12 }),
            accent_text: solid(accent_text),
            danger: solid(danger),
            danger_text: solid(signal(0.19, 24.)),
            danger_subtle: alpha(danger, if dark { 0.2 } else { 0.1 }),
            success: solid(signal(0.13, 155.)),
            warning: solid(signal(0.13, 70.)),
            info: solid(signal(0.14, 250.)),
        }
    }

    /// How dense the chrome has to be over a blurred desktop: secondary text
    /// must read at 4.5:1, and the quietest at 3:1, whether the desktop behind
    /// the window is white or black. A light chrome starts denser: over a dark
    /// desktop it would turn grey long before its text stopped reading.
    fn frost(&self) -> f64 {
        let app = self.bg_app >> 8;
        let thinnest = if luminance(app) > 0.5 { 88 } else { 55 };
        (thinnest..100)
            .map(|percent| f64::from(percent) / 100.)
            .find(|density| {
                [0x000000, 0xffffff].into_iter().all(|desktop| {
                    let seen = mix(desktop, app, *density);
                    contrast(self.text_secondary >> 8, seen) >= 4.5
                        && contrast(self.text_tertiary >> 8, seen) >= 3.
                })
            })
            .unwrap_or(1.)
    }

    /// How dense a floating card's tint has to be over the blurred events
    /// below it: the thinnest its text reads on wherever the glow is
    /// strongest, whatever the calendars' colours.
    fn glass(&self) -> f64 {
        let (raised, surface) = (self.bg_raised >> 8, self.bg_surface >> 8);
        let dark = luminance(surface) < 0.5;
        (45..100)
            .map(|percent| f64::from(percent) / 100.)
            .find(|density| {
                strongest_glows(surface, dark).all(|glow| {
                    let seen = mix(glow, raised, *density);
                    contrast(self.text_secondary >> 8, seen) >= 4.5
                        && contrast(self.text_tertiary >> 8, seen) >= 3.8
                })
            })
            .unwrap_or(1.)
    }

    fn popover(&self, frosted: bool) -> u32 {
        alpha(self.bg_raised >> 8, if frosted { self.sheer() } else { 1. })
    }

    /// The same for menus, dialogs and messages. The component library draws
    /// those, so nothing under them can be blurred: letters below must stay
    /// too faint to read.
    fn sheer(&self) -> f64 {
        let (raised, surface) = (self.bg_raised >> 8, self.bg_surface >> 8);
        (80..100)
            .map(|percent| f64::from(percent) / 100.)
            .find(|density| {
                let over = |below: u32| mix(below, raised, *density);
                contrast(over(self.text >> 8), over(surface)) <= 1.08
            })
            .unwrap_or(1.)
    }
}

/// An event's colour as it shines through glass: kept strong, but no darker
/// than a light theme's text can bear, and no brighter than a dark one's.
fn glow(color: Oklch, surface: u32, dark: bool) -> u32 {
    let (low, high) = GLOW_LIGHTNESS[usize::from(dark)];
    let shining = color.with_l(color.l.clamp(low, high));
    mix(surface, shining.to_rgb(), if dark { 0.75 } else { 0.5 })
}

/// How dark and how bright a glow gets, in light and in dark themes.
const GLOW_LIGHTNESS: [(f64, f64); 2] = [(0.78, 0.9), (0.4, 0.55)];

/// The glows hardest to read on: every hue, vivid to grey, at both ends of the
/// lightness a glow can have.
fn strongest_glows(surface: u32, dark: bool) -> impl Iterator<Item = u32> {
    let (low, high) = GLOW_LIGHTNESS[usize::from(dark)];
    (0..36)
        .flat_map(|step| [0., 0.1, 0.2, 0.3].map(|c| (f64::from(step) * 10., c)))
        .flat_map(move |(h, c)| [low, high].map(|l| Oklch { l, c, h }))
        .map(move |color| glow(color, surface, dark))
}

/// The colours of the current mode.
#[derive(Debug, Clone, Copy)]
pub struct Tokens {
    pub dark: bool,
    /// The calendar panel as 0xRRGGBB, for [`Tokens::event`].
    surface: u32,
    /// Window chrome: title bar and sidebar. See-through when the window is
    /// frosted.
    pub chrome: Hsla,
    /// The chrome's colour, always solid.
    pub bg_app: Hsla,
    /// The calendar panel.
    pub bg_surface: Hsla,
    /// Weekend columns and days outside the month.
    pub bg_weekend: Hsla,
    /// Cards, when they are not glass.
    pub bg_raised: Hsla,
    /// The tint of a floating card, over the blurred events below it. Solid
    /// when nothing is frosted.
    pub glass: Hsla,
    /// The light on the upper edge of that card.
    pub glass_edge: Hsla,
    /// Menus, dialogs and messages.
    pub popover: Hsla,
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
    fn new(spec: &ThemeSpec, frosted: bool) -> Self {
        let p = Palette::generate(spec);
        let c = |value: u32| Hsla::from(rgba(value));
        let density = if frosted { p.frost() } else { 1. };
        let glass = if frosted { p.glass() } else { 1. };
        let dark = spec.is_dark();
        Self {
            dark,
            surface: p.bg_surface >> 8,
            chrome: c(alpha(p.bg_app >> 8, density)),
            bg_app: c(p.bg_app),
            bg_surface: c(p.bg_surface),
            bg_weekend: c(p.bg_weekend),
            bg_raised: c(p.bg_raised),
            glass: c(alpha(p.bg_raised >> 8, glass)),
            glass_edge: white().opacity(if dark { 0.09 } else { 0.8 }),
            popover: c(p.popover(frosted)),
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

    /// How an event in a calendar colour is drawn on the calendar panel.
    pub fn event(&self, color: u32) -> EventTint {
        self.tint(color, false)
    }

    /// The same for an event that is over: as readable, but quieter, so what
    /// is still to come stands out.
    pub fn past_event(&self, color: u32) -> EventTint {
        self.tint(color, true)
    }

    fn tint(&self, color: u32, past: bool) -> EventTint {
        thread_local! {
            // Finding a readable colour takes dozens of luminance sums, and a
            // frame asks for the same few colours over and over.
            static TINTS: RefCell<HashMap<(u32, u32, bool), EventTint>> = RefCell::default();
        }
        TINTS.with_borrow_mut(|tints| {
            if tints.len() > 512 {
                tints.clear();
            }
            *tints.entry((color, self.surface, past)).or_insert_with(|| {
                if past {
                    past_tint(color, self.surface, self.dark)
                } else {
                    event_tint(color, self.surface, self.dark)
                }
            })
        })
    }
}

/// The tokens of both chosen themes, worked out once per change.
struct Themes {
    light: Tokens,
    dark: Tokens,
    mono_font: SharedString,
}

impl Global for Themes {}

impl Themes {
    fn new(settings: &Appearance, frosted: bool) -> Self {
        Self {
            light: Tokens::new(&settings.theme(false), frosted),
            dark: Tokens::new(&settings.theme(true), frosted),
            mono_font: settings.mono_font.clone().into(),
        }
    }

    fn of(&self, dark: bool) -> Tokens {
        if dark { self.dark } else { self.light }
    }
}

/// The colours of the theme on screen.
pub fn tokens(cx: &App) -> Tokens {
    let dark = cx.theme().is_dark();
    match cx.try_global::<Themes>() {
        Some(themes) => themes.of(dark),
        None => {
            // Before [`apply`]: takt's own themes.
            static DEFAULT: LazyLock<(Tokens, Tokens)> = LazyLock::new(|| {
                let themes = Themes::new(&Appearance::default(), false);
                (themes.light, themes.dark)
            });
            if dark { DEFAULT.1 } else { DEFAULT.0 }
        }
    }
}

/// The font for code and raw data.
pub fn mono_font(cx: &App) -> SharedString {
    cx.try_global::<Themes>()
        .map_or_else(|| DEFAULT_MONO_FONT.into(), |t| t.mono_font.clone())
}

/// A theme's colours, whether or not it is in use.
pub fn preview(spec: &ThemeSpec) -> Tokens {
    Tokens::new(spec, false)
}

/// Works out the colours of the chosen themes and gives them, with the fonts,
/// to gpui-kit. Keeps the light or dark mode that is on.
pub fn apply(settings: &Appearance, frosted: bool, cx: &mut App) {
    cx.set_global(Themes::new(settings, frosted));
    let mode = cx.theme().mode;
    let (light, dark) = (
        theme_config(settings, false, frosted),
        theme_config(settings, true, frosted),
    );
    Theme::update(cx, |theme| {
        theme.light_theme = Rc::new(light);
        theme.dark_theme = Rc::new(dark);
    });
    // Applies the new themes even though the mode stays the same.
    Theme::change(mode, None, cx);
}

/// The tokens as a gpui-kit theme.
fn theme_config(settings: &Appearance, dark: bool, frosted: bool) -> ThemeConfig {
    let spec = settings.theme(dark);
    let p = Palette::generate(&spec);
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
        ("popover.background", p.popover(frosted)),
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
        ("danger.foreground", 0xffffffff),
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
        "name": spec.name,
        "mode": if dark { "dark" } else { "light" },
        // gpui-kit sizes its text in rems: at 15, its small text is 13 px.
        "font.size": settings.text_size.rem(),
        "font.family": settings.font,
        "mono_font.family": settings.mono_font,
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
    /// What it looks like blurred, under a floating card.
    pub glow: u32,
}

/// Google's calendar colours are picked for solid blocks. This turns one into
/// a quiet fill, a bar in the colour itself, and text that reads on the fill.
fn event_tint(color: u32, surface: u32, dark: bool) -> EventTint {
    if dark {
        let fill = mix(surface, color, 0.26);
        EventTint {
            fill,
            bar: until_contrast(color, 0xffffff, surface, 3.),
            text: until_contrast(color, 0xffffff, fill, 5.5),
            glow: glow(Oklch::from_rgb(color), surface, dark),
        }
    } else {
        let fill = mix(surface, color, 0.14);
        EventTint {
            fill,
            bar: until_contrast(color, 0x000000, surface, 1.6),
            text: until_contrast(color, 0x000000, fill, 5.5),
            glow: glow(Oklch::from_rgb(color), surface, dark),
        }
    }
}

/// [`event_tint`] with most of the colour taken out. Its text still reaches
/// 4.5:1 on its fill.
fn past_tint(color: u32, surface: u32, dark: bool) -> EventTint {
    let strong = event_tint(color, surface, dark);
    let fill = mix(surface, color, if dark { 0.12 } else { 0.07 });
    let away = if dark { 0xffffff } else { 0x000000 };
    EventTint {
        fill,
        bar: mix(surface, strong.bar, 0.5),
        text: until_contrast(mix(surface, strong.text, 0.55), away, fill, 4.5),
        glow: strong.glow,
    }
}

/// The design system's text styles. Sizes are pixels at the default text size
/// and follow the window's rem.
pub trait TextStyles: Styled + Sized {
    fn title_large(self) -> Self {
        text(self, 20., 28., FontWeight::SEMIBOLD)
    }
    /// The name at the top of a floating card.
    fn title_card(self) -> Self {
        text(self, 16., 22., FontWeight::SEMIBOLD)
    }
    fn title_medium(self) -> Self {
        text(self, 15., 22., FontWeight::SEMIBOLD)
    }
    /// The dates in the title bar, and headers of side panels.
    fn heading(self) -> Self {
        text(self, 14., 20., FontWeight::SEMIBOLD)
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
    fn mono(self, cx: &App) -> Self {
        text(self, 12., 18., FontWeight::NORMAL).font_family(mono_font(cx))
    }
}

impl<T: Styled + Sized> TextStyles for T {}

fn text<T: Styled>(element: T, size: f32, line: f32, weight: FontWeight) -> T {
    element
        .text_size(rems(size / DESIGN_REM))
        .line_height(rems(line / DESIGN_REM))
        .font_weight(weight)
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that brings in GPUI's `test` macro, which shadows `#[test]`.
    use super::{EventTint, Palette, event_tint, theme_config};
    use crate::appearance::{Appearance, ThemeSpec, built_in_themes};
    use crate::ui::color::{contrast, mix};

    /// Google's eleven event colours, and colours at the edges.
    const COLORS: [u32; 15] = [
        0xd50000, 0xe67c73, 0xf4511e, 0xf6bf26, 0x33b679, 0x0b8043, 0x039be5, 0x3f51b5, 0x7986cb,
        0x8e24aa, 0x616161, 0x000000, 0xffffff, 0xffff00, 0x9fe1e7,
    ];

    /// The built-in themes at every contrast, and bases nobody should pick.
    fn themes() -> Vec<ThemeSpec> {
        let odd = COLORS
            .iter()
            .chain(&[0x808080, 0x7f0000, 0x00ff00, 0x5a5a8a]);
        let odd = odd.enumerate().map(|(i, base)| ThemeSpec {
            name: format!("odd {base:06x}"),
            base: *base,
            accent: COLORS[(i * 7) % COLORS.len()],
            contrast: 50,
        });
        built_in_themes()
            .into_iter()
            .chain(odd)
            .flat_map(|theme| {
                [0, 50, 100].map(|contrast| ThemeSpec {
                    contrast,
                    ..theme.clone()
                })
            })
            .collect()
    }

    #[test]
    fn text_reads_on_every_background_of_every_theme() {
        for theme in themes() {
            let p = Palette::generate(&theme);
            for text in [
                p.text,
                p.text_secondary,
                p.text_tertiary,
                p.danger_text,
                p.accent_text,
            ] {
                for behind in [p.bg_app, p.bg_surface, p.bg_weekend, p.bg_raised] {
                    let ratio = contrast(text >> 8, behind >> 8);
                    assert!(
                        ratio >= 4.5,
                        "{theme:?}: {text:08x} on {behind:08x}: {ratio}"
                    );
                }
            }
            for accent in [p.accent, p.accent_hover] {
                let ratio = contrast(p.on_accent >> 8, accent >> 8);
                assert!(ratio >= 4.5, "{theme:?}: on {accent:08x}: {ratio}");
            }
            assert!(contrast(p.danger >> 8, 0xffffff) >= 4.5);
        }
    }

    #[test]
    fn frosted_chrome_reads_over_any_desktop() {
        for theme in themes() {
            let p = Palette::generate(&theme);
            let density = p.frost();
            for desktop in [0x000000, 0xffffff, 0x808080, 0xff0000, 0x0000ff, 0x00ff00] {
                let seen = mix(desktop, p.bg_app >> 8, density);
                for (text, wanted) in [
                    (p.text, 4.5),
                    (p.text_secondary, 4.5),
                    (p.text_tertiary, 3.),
                ] {
                    let ratio = contrast(text >> 8, seen);
                    assert!(
                        ratio >= wanted - 0.01,
                        "{theme:?} over {desktop:06x}: {ratio}"
                    );
                }
            }
        }
        // The default themes let some of the desktop through.
        for theme in [&built_in_themes()[0], &built_in_themes()[6]] {
            let density = Palette::generate(theme).frost();
            assert!(density < 0.9, "{}: {density}", theme.name);
        }
    }

    #[test]
    fn cards_read_over_events_of_any_colour() {
        for theme in themes() {
            let p = Palette::generate(&theme);
            let (dark, surface) = (theme.is_dark(), p.bg_surface >> 8);
            let density = p.glass();
            for color in COLORS {
                let below = event_tint(color, surface, dark).glow;
                let seen = mix(below, p.bg_raised >> 8, density);
                for (text, wanted) in [
                    (p.text, 4.5),
                    (p.text_secondary, 4.5),
                    (p.text_tertiary, 3.8),
                ] {
                    let ratio = contrast(text >> 8, seen);
                    assert!(
                        ratio >= wanted - 0.05,
                        "{theme:?} over {color:06x}: {ratio}"
                    );
                }
            }
        }
        // And the default themes let the events show.
        for theme in [&built_in_themes()[0], &built_in_themes()[6]] {
            let density = Palette::generate(theme).glass();
            assert!(density < 0.8, "{}: {density}", theme.name);
        }
    }

    #[test]
    fn letters_under_a_menu_stay_faint() {
        for theme in themes() {
            let p = Palette::generate(&theme);
            let over = |below: u32| mix(below >> 8, p.bg_raised >> 8, p.sheer());
            let ratio = contrast(over(p.text), over(p.bg_surface));
            assert!(ratio <= 1.09, "{theme:?}: {ratio}");
            assert!(p.sheer() < 1., "{theme:?}");
            for below in [p.text, p.bg_surface, p.bg_app] {
                assert!(contrast(p.text_secondary >> 8, over(below)) >= 4.5);
                assert!(contrast(p.text_tertiary >> 8, over(below)) >= 3.8);
            }
        }
    }

    #[test]
    fn surfaces_step_away_from_the_chrome() {
        for theme in built_in_themes() {
            let p = Palette::generate(&theme);
            assert_ne!(p.bg_app, p.bg_surface, "{}", theme.name);
            assert_eq!(p.bg_app & 0xff, 0xff);
        }
    }

    #[test]
    fn contrast_moves_text_and_borders_apart() {
        let at = |contrast| {
            Palette::generate(&ThemeSpec {
                contrast,
                ..built_in_themes()[0].clone()
            })
        };
        let (low, high) = (at(10), at(90));
        let ratio = |p: &Palette| contrast(p.text_secondary >> 8, p.bg_surface >> 8);
        assert!(ratio(&high) > ratio(&low) + 1.);
        assert!(high.border & 0xff > low.border & 0xff);
    }

    #[test]
    fn event_text_reads_on_its_fill() {
        for theme in themes() {
            let surface = Palette::generate(&theme).bg_surface >> 8;
            for color in COLORS {
                let tint = event_tint(color, surface, theme.is_dark());
                assert!(
                    contrast(tint.text, tint.fill) >= 4.5,
                    "{color:06x} in {theme:?}: {tint:x?}"
                );
            }
        }
    }

    #[test]
    fn dark_bars_stand_out_from_the_surface() {
        for theme in built_in_themes().iter().filter(|t| t.is_dark()) {
            let surface = Palette::generate(theme).bg_surface >> 8;
            for color in COLORS {
                let bar = event_tint(color, surface, true).bar;
                assert!(
                    contrast(bar, surface) >= 3.,
                    "{color:06x} in {}",
                    theme.name
                );
            }
        }
    }

    #[test]
    fn a_readable_colour_is_kept_as_the_bar() {
        assert_eq!(event_tint(0x039be5, 0xffffff, false).bar, 0x039be5);
        assert_eq!(
            event_tint(0x000000, 0xffffff, false),
            EventTint {
                fill: 0xdbdbdb,
                bar: 0x000000,
                text: 0x000000,
                // The darkest a light card can bear below it.
                glow: 0xdbdbdb,
            }
        );
    }

    #[test]
    fn every_theme_becomes_a_gpui_kit_theme() {
        let mut settings = Appearance::default();
        for theme in built_in_themes() {
            settings.set_theme(theme.is_dark(), &theme.name);
            assert_eq!(
                theme_config(&settings, theme.is_dark(), false).name,
                theme.name
            );
        }
    }
}
