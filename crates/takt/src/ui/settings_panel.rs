//! The settings (Ctrl+,): themes, the window's material, and fonts. Every
//! change is applied as it is made; there is nothing to save or cancel.

use gpui_kit::assets::IconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::color_picker::{ColorPickerEvent, ColorPickerState, ColorSelect};
use gpui_kit::component::input::{Enter, Escape, InputEvent, InputState};
use gpui_kit::component::searchable_list::SearchableVec;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::appearance::{
    Appearance, Mode, NAMED_HOUR_HEIGHTS, TextSize, ThemeSpec, WindowMaterial,
};
use crate::keys::{CloseSettings, SETTINGS_CONTEXT};
use crate::ui::controls::{
    button, field, floating_card, ghost_button, icon, segment, segmented, small_icon_button,
};
use crate::ui::look::{self, BUNDLED_FONTS, BUNDLED_MONO_FONTS};
use crate::ui::theme::{self, RADIUS_MD, TextStyles as _, tokens};

const WIDTH: f32 = 640.;
/// Theme cards in a row.
const CARDS: usize = 4;
const CARD_GAP: f32 = 10.;

type FontList = SearchableVec<SharedString>;

/// The controls for one of the user's own themes.
struct ThemeFields {
    /// The theme they change.
    of: String,
    name: Entity<InputState>,
    base: Entity<ColorPickerState>,
    accent: Entity<ColorPickerState>,
    contrast: Entity<SliderState>,
    _events: [Subscription; 4],
}

pub(super) struct SettingsPanel {
    focus: FocusHandle,
    font: Entity<SelectState<FontList>>,
    mono_font: Entity<SelectState<FontList>>,
    fields: Option<ThemeFields>,
    took_focus: bool,
    _events: [Subscription; 2],
    _fonts: Task<()>,
}

impl EventEmitter<DismissEvent> for SettingsPanel {}

/// Font lists have no "is monospaced" to ask for, and measuring every font
/// means loading it, so this goes by the name. Any other font can still be
/// named in appearance.toml.
fn looks_monospaced(name: &str) -> bool {
    const MARKS: [&str; 12] = [
        "mono",
        "code",
        "consol",
        "courier",
        "cascadia",
        "terminal",
        "fixed",
        "hack",
        "iosevka",
        "menlo",
        "monaco",
        "typewriter",
    ];
    let name = name.to_lowercase().replace("monotype", "");
    MARKS.iter().any(|mark| name.contains(mark))
}

/// The fonts to offer: takt's own, then the installed ones by name. The one in
/// use is always among them.
fn font_list(bundled: &[&str], installed: Vec<String>, current: &str) -> Vec<SharedString> {
    let mut rest: Vec<String> = installed
        .into_iter()
        .chain([current.to_owned()])
        // Names starting with a dot or @ are the system's own variants.
        .filter(|name| !name.starts_with(['.', '@']) && !bundled.contains(&name.as_str()))
        .collect();
    rest.sort_by_key(|name| name.to_lowercase());
    rest.dedup();
    bundled
        .iter()
        .map(|name| SharedString::from(name.to_string()))
        .chain(rest.into_iter().map(SharedString::from))
        .collect()
}

fn to_rgb(color: Hsla) -> u32 {
    u32::from(Rgba::from(color)) >> 8
}

impl SettingsPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = look::settings(cx);
        let mut select = |bundled: &[&str], current: &str| {
            let fonts = SearchableVec::new(font_list(bundled, Vec::new(), current));
            let current = SharedString::from(current.to_owned());
            cx.new(|cx| {
                let mut state = SelectState::new(fonts, None, window, cx).searchable(true);
                state.set_selected_value(&current, window, cx);
                state
            })
        };
        let font = select(&BUNDLED_FONTS, &settings.font);
        let mono_font = select(&BUNDLED_MONO_FONTS, &settings.mono_font);
        let events = [
            cx.subscribe(&font, |_, _, event: &SelectEvent<FontList>, cx| {
                if let SelectEvent::Confirm(Some(name)) = event {
                    look::update(cx, |look| look.font = name.to_string());
                }
            }),
            cx.subscribe(&mono_font, |_, _, event: &SelectEvent<FontList>, cx| {
                if let SelectEvent::Confirm(Some(name)) = event {
                    look::update(cx, |look| look.mono_font = name.to_string());
                }
            }),
        ];
        // Listing the installed fonts can take a moment.
        let text_system = cx.text_system().clone();
        let installed = cx.background_spawn(async move { text_system.all_font_names() });
        let fonts = cx.spawn_in(window, async move |this, cx| {
            let installed = installed.await;
            let _ = this.update_in(cx, |panel, window, cx| {
                let settings = look::settings(cx);
                let mono = installed
                    .iter()
                    .filter(|name| looks_monospaced(name))
                    .cloned()
                    .collect();
                for (state, list, current) in [
                    (
                        &panel.font,
                        font_list(&BUNDLED_FONTS, installed, &settings.font),
                        settings.font,
                    ),
                    (
                        &panel.mono_font,
                        font_list(&BUNDLED_MONO_FONTS, mono, &settings.mono_font),
                        settings.mono_font,
                    ),
                ] {
                    state.update(cx, |state, cx| {
                        state.set_items(SearchableVec::new(list), window, cx);
                        state.set_selected_value(&current.into(), window, cx);
                        cx.notify();
                    });
                }
            });
        });
        Self {
            focus: cx.focus_handle(),
            font,
            mono_font,
            fields: None,
            took_focus: false,
            _events: events,
            _fonts: fonts,
        }
    }

    /// Gives the theme in effect its controls, when it is one of the user's.
    fn sync_fields(
        &mut self,
        shown: &ThemeSpec,
        settings: &Appearance,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !settings.themes.iter().any(|own| own.name == shown.name) {
            self.fields = None;
            return;
        }
        if self.fields.as_ref().is_some_and(|f| f.of == shown.name) {
            return;
        }
        let name = cx.new(|cx| InputState::new(window, cx).default_value(shown.name.clone()));
        let mut picker = |color: u32| {
            cx.new(|cx| ColorPickerState::new(window, cx).default_value(Hsla::from(rgb(color))))
        };
        let (base, accent) = (picker(shown.base), picker(shown.accent));
        let contrast = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(100.)
                .step(1.)
                .default_value(f32::from(shown.contrast))
        });
        let events = [
            cx.subscribe(&name, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Blur) {
                    this.rename(cx);
                }
            }),
            cx.subscribe(&base, |this, _, event: &ColorPickerEvent, cx| {
                if let (ColorPickerEvent::Change(Some(color)), Some(fields)) = (event, &this.fields)
                {
                    let (name, base) = (fields.of.clone(), to_rgb(*color));
                    look::update(cx, |look| look.set_base(&name, base));
                    cx.notify();
                }
            }),
            cx.subscribe(&accent, |this, _, event: &ColorPickerEvent, cx| {
                if let (ColorPickerEvent::Change(Some(color)), Some(fields)) = (event, &this.fields)
                {
                    let (name, accent) = (fields.of.clone(), to_rgb(*color));
                    look::update(cx, |look| {
                        if let Some(theme) = look.own_theme_mut(&name) {
                            theme.accent = accent;
                        }
                    });
                    cx.notify();
                }
            }),
            cx.subscribe(&contrast, |this, _, event: &SliderEvent, cx| {
                if let (SliderEvent::Change(value), Some(fields)) = (event, &this.fields) {
                    let (name, contrast) = (fields.of.clone(), value.start().round() as u8);
                    look::update(cx, |look| {
                        if let Some(theme) = look.own_theme_mut(&name) {
                            theme.contrast = contrast;
                        }
                    });
                    cx.notify();
                }
            }),
        ];
        self.fields = Some(ThemeFields {
            of: shown.name.clone(),
            name,
            base,
            accent,
            contrast,
            _events: events,
        });
    }

    /// Takes the typed name, unless it is empty or another theme has it.
    fn rename(&mut self, cx: &mut Context<Self>) {
        let Some(fields) = &mut self.fields else {
            return;
        };
        let typed = fields.name.read(cx).value().trim().to_owned();
        let of = fields.of.clone();
        let mut renamed = false;
        look::update(cx, |look| renamed = look.rename_theme(&of, &typed));
        if renamed && let Some(fields) = &mut self.fields {
            fields.of = typed;
        }
        cx.notify();
    }

    /// Copies the theme in effect into one of the user's own, and uses it.
    fn customize(&mut self, dark: bool, cx: &mut Context<Self>) {
        look::update(cx, |look| {
            let mut copy = look.theme(dark);
            copy.name = look.free_name(&copy.name);
            look.set_theme(dark, &copy.name);
            look.themes.push(copy);
        });
        cx.notify();
    }

    fn theme_card(
        &self,
        spec: &ThemeSpec,
        dark: bool,
        chosen: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = tokens(cx);
        let p = theme::preview(spec);
        let line = |width: f32, color: Hsla| div().w(px(width)).h(px(3.)).rounded_full().bg(color);
        let (name, shows_dark) = (spec.name.clone(), t.dark);
        // A small window in the theme's own colours.
        let picture = h_flex()
            .h(px(58.))
            .w_full()
            .items_stretch()
            .overflow_hidden()
            .rounded(px(RADIUS_MD))
            .border_1()
            .border_color(if chosen { t.accent } else { t.border })
            .bg(p.bg_app)
            .child(
                v_flex()
                    .flex_none()
                    .w(px(34.))
                    .p(px(7.))
                    .gap(px(5.))
                    .child(line(18., p.text_secondary))
                    .child(line(14., p.text_tertiary))
                    .child(line(16., p.text_tertiary)),
            )
            .child(
                v_flex()
                    .flex_1()
                    .mt(px(7.))
                    .p(px(7.))
                    .gap(px(5.))
                    .rounded_tl(px(5.))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.bg_surface)
                    .child(line(34., p.text))
                    .child(
                        div()
                            .w(px(44.))
                            .h(px(12.))
                            .rounded(px(3.))
                            .bg(p.accent_subtle)
                            .border_l_2()
                            .border_color(p.accent),
                    )
                    .child(line(26., p.border_strong)),
            );
        v_flex()
            .id(SharedString::from(format!("theme-{}", spec.name)))
            .w(relative(1. / CARDS as f32))
            .flex_none()
            .px(px(CARD_GAP / 2.))
            .pb(px(CARD_GAP))
            .gap(px(5.))
            .cursor_pointer()
            .on_click(cx.listener(move |_, _, _, cx| {
                look::update(cx, |look| {
                    look.set_theme(dark, &name);
                    // A theme of the other mode is picked to be seen.
                    if dark != shows_dark {
                        look.mode = if dark { Mode::Dark } else { Mode::Light };
                    }
                });
                cx.notify();
            }))
            .child(picture)
            .child(
                h_flex()
                    .px(px(2.))
                    .gap_1()
                    .items_center()
                    .caption()
                    .text_color(if chosen { t.text } else { t.text_secondary })
                    .child(div().flex_1().min_w_0().truncate().child(spec.name.clone()))
                    .when(chosen, |row| {
                        row.child(icon(IconName::Check, t.accent_text).with_size(px(12.)))
                    }),
            )
            .test_support()
            .into_any_element()
    }

    fn theme_cards(
        &self,
        settings: &Appearance,
        dark: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let current = settings.theme(dark).name;
        let cards: Vec<_> = settings
            .choices(dark)
            .iter()
            .map(|spec| self.theme_card(spec, dark, spec.name == current, cx))
            .collect();
        h_flex()
            .w_full()
            .flex_wrap()
            .items_start()
            .mx(px(-CARD_GAP / 2.))
            .children(cards)
    }

    /// Below the cards: the controls of the user's own theme, or the way to
    /// get one.
    fn theme_editor(&self, shown: &ThemeSpec, cx: &mut Context<Self>) -> AnyElement {
        let t = tokens(cx);
        let dark = shown.is_dark();
        let Some(fields) = &self.fields else {
            return h_flex()
                .child(
                    button("customize-theme", format!("Customize {}", shown.name))
                        .icon(IconName::Palette)
                        .on_click(cx.listener(move |this, _, _, cx| this.customize(dark, cx))),
                )
                .into_any_element();
        };
        let labelled = |label: &'static str, control: AnyElement| {
            v_flex()
                .gap_1()
                .child(
                    div()
                        .caption()
                        .text_color(t.text_tertiary)
                        .child(label.to_owned()),
                )
                .child(control)
        };
        let of = fields.of.clone();
        v_flex()
            .w_full()
            .p_3()
            .gap_3()
            .rounded(px(RADIUS_MD))
            .border_1()
            .border_color(t.border_subtle)
            .bg(t.bg_surface)
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .items_start()
                    .child(
                        labelled("Name", field(&fields.name).into_any_element())
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(labelled(
                        "Base",
                        ColorSelect::new(&fields.base).small().into_any_element(),
                    ))
                    .child(labelled(
                        "Accent",
                        ColorSelect::new(&fields.accent).small().into_any_element(),
                    )),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .items_center()
                    .child(
                        div()
                            .flex_none()
                            .caption()
                            .text_color(t.text_tertiary)
                            .child("Contrast"),
                    )
                    .child(div().flex_1().child(Slider::new(&fields.contrast)))
                    .child(
                        div()
                            .flex_none()
                            .w(px(28.))
                            .caption()
                            .text_color(t.text_secondary)
                            .child(shown.contrast.to_string()),
                    )
                    .child(
                        ghost_button("delete-theme", "Delete theme")
                            .text_color(t.danger_text)
                            .on_click(cx.listener(move |_, _, _, cx| {
                                look::update(cx, |look| look.remove_theme(&of));
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
    }
}

fn section(title: &'static str) -> Div {
    v_flex()
        .w_full()
        .gap_3()
        .child(div().body_strong().child(title))
}

/// A setting's name, with a line about it, and its control at the right.
fn row(name: &'static str, note: Option<&'static str>, control: impl IntoElement, cx: &App) -> Div {
    let t = tokens(cx);
    h_flex()
        .w_full()
        .gap_4()
        .items_center()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(div().body().child(name))
                .children(note.map(|note| div().caption().text_color(t.text_tertiary).child(note))),
        )
        .child(div().flex_none().child(control))
}

impl Render for SettingsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.took_focus {
            self.took_focus = true;
            self.focus.focus(window, cx);
        }
        let t = tokens(cx);
        let settings = look::settings(cx);
        let shown = settings.theme(t.dark);
        self.sync_fields(&shown, &settings, window, cx);

        let modes = segmented().children(Mode::ALL.iter().copied().map(|mode| {
            segment(
                SharedString::from(format!("mode-{}", mode.key())),
                mode.label(),
                mode == settings.mode,
                cx,
            )
            .on_click(cx.listener(move |_, _, _, cx| {
                look::update(cx, |look| look.mode = mode);
                cx.notify();
            }))
        }));
        let materials = segmented().children(WindowMaterial::ALL.iter().copied().map(|material| {
            segment(
                SharedString::from(format!("window-{}", material.key())),
                material.label(),
                material == settings.window,
                cx,
            )
            .on_click(cx.listener(move |_, _, _, cx| {
                look::update(cx, |look| look.window = material);
                cx.notify();
            }))
        }));
        let sizes = segmented().children(
            [TextSize::Small, TextSize::Default, TextSize::Large].map(|size| {
                segment(
                    SharedString::from(format!("text-{}", size.key())),
                    size.label(),
                    size == settings.text_size,
                    cx,
                )
                .on_click(cx.listener(move |_, _, _, cx| {
                    look::update(cx, |look| look.text_size = size);
                    cx.notify();
                }))
            }),
        );
        let hours = segmented().children(NAMED_HOUR_HEIGHTS.map(|(name, height)| {
            segment(
                SharedString::from(format!("hours-{height}")),
                name,
                height == settings.hour_height,
                cx,
            )
            .on_click(cx.listener(move |_, _, _, cx| {
                look::update(cx, |look| look.hour_height = height);
                cx.notify();
            }))
        }));
        let calendar = section("Calendar").child(row(
            "Hour height",
            Some("In the day and week views. Ctrl with plus, minus or the wheel sets it finer."),
            hours,
            cx,
        ));
        let heading = |text: &'static str| div().caption().text_color(t.text_tertiary).child(text);
        let light_cards = self.theme_cards(&settings, false, cx).into_any_element();
        let dark_cards = self.theme_cards(&settings, true, cx).into_any_element();
        let (first, second) = if t.dark {
            (("Dark", dark_cards), ("Light", light_cards))
        } else {
            (("Light", light_cards), ("Dark", dark_cards))
        };
        let themes = section("Theme")
            .child(row("Mode", None, modes, cx))
            .child(heading(first.0))
            .child(first.1)
            .child(self.theme_editor(&shown, cx))
            .child(heading(second.0))
            .child(second.1);
        let window_section = section("Window").child(row(
            "Material",
            Some(if cfg!(windows) {
                "For the title bar, sidebar, cards and menus. Auto is frosted on Windows 11, \
                 unless Transparency effects are off in Windows."
            } else {
                "For the title bar, sidebar, cards and menus. Auto is frosted on macOS and \
                 opaque on Linux."
            }),
            materials,
            cx,
        ));
        let text = section("Text")
            .child(row(
                "Font",
                None,
                Select::new(&self.font)
                    .id("select-font")
                    .small()
                    .w(px(230.))
                    .search_placeholder("Search fonts"),
                cx,
            ))
            .child(row(
                "Monospaced font",
                Some("Used for an event's raw data."),
                Select::new(&self.mono_font)
                    .id("select-mono-font")
                    .small()
                    .w(px(230.))
                    .search_placeholder("Search fonts"),
                cx,
            ))
            .child(row("Size", None, sizes, cx));
        let file = look::file(cx).map(|path| {
            h_flex()
                .w_full()
                .gap_2()
                .items_center()
                .caption()
                .text_color(t.text_tertiary)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(format!("Kept in {}", path.display())),
                )
                .child(
                    ghost_button("open-appearance-file", "Open file")
                        .on_click(|_, _, cx| look::open_file(cx)),
                )
        });
        floating_card(cx)
            .id("settings")
            .key_context(SETTINGS_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &CloseSettings, _, cx| cx.emit(DismissEvent)))
            // A focused input handles these keys itself first.
            .on_action(cx.listener(|_, _: &Escape, _, cx| cx.emit(DismissEvent)))
            .on_action(cx.listener(|this, _: &Enter, _, cx| this.rename(cx)))
            .w(px(WIDTH))
            .max_w_full()
            .max_h_full()
            .child(
                h_flex()
                    .flex_none()
                    .w_full()
                    .h(px(48.))
                    .pl_5()
                    .pr_3()
                    .items_center()
                    .border_b_1()
                    .border_color(t.border_subtle)
                    .child(div().flex_1().heading().child("Settings"))
                    .child(
                        small_icon_button("close-settings", IconName::X, "Close (Esc)")
                            .text_color(t.text_tertiary)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                    ),
            )
            .child(
                v_flex()
                    .id("settings-body")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .child(
                        v_flex()
                            .w_full()
                            .flex_none()
                            .px_5()
                            .py_4()
                            .gap_6()
                            .child(themes)
                            .child(calendar)
                            .child(window_section)
                            .child(text)
                            .children(file),
                    ),
            )
            .test_support()
    }
}

#[cfg(test)]
mod tests {
    // Explicit imports: `gpui_kit::*` would shadow `#[test]` with GPUI's macro.
    use gpui_kit::{Hsla, rgb};

    use super::{font_list, looks_monospaced, to_rgb};

    #[test]
    fn bundled_fonts_come_first_and_the_current_one_is_listed() {
        let installed = ["Verdana", "arial", "Geist", ".System", "@Batang", "arial"]
            .map(String::from)
            .to_vec();
        assert_eq!(
            font_list(&["Inter", "Geist"], installed, "Missing Sans"),
            ["Inter", "Geist", "arial", "Missing Sans", "Verdana"]
        );
    }

    #[test]
    fn monospaced_names() {
        for name in ["Consolas", "JetBrains Mono", "Cascadia Code", "Courier New"] {
            assert!(looks_monospaced(name), "{name}");
        }
        for name in ["Inter", "Segoe UI", "Monotype Corsiva"] {
            assert!(!looks_monospaced(name), "{name}");
        }
    }

    #[test]
    fn colours_survive_the_picker() {
        for color in [0x0d0d0f, 0xf5f5f4, 0x5e6ad2, 0xffffff, 0x000000] {
            let back = to_rgb(Hsla::from(rgb(color)));
            for shift in [0, 8, 16] {
                let (a, b) = ((color >> shift) & 0xff, (back >> shift) & 0xff);
                assert!(a.abs_diff(b) <= 1, "{color:06x} became {back:06x}");
            }
        }
    }
}
