//! Colour arithmetic for themes and event tints. Colours are 0xRRGGBB. Pure:
//! no GPUI types.

/// A colour in OKLCH, where equal steps of `l` look like equal steps of
/// brightness whatever the hue.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Oklch {
    /// 0 (black) to 1 (white).
    pub l: f64,
    /// 0 is grey; the strongest screen colours reach about 0.3.
    pub c: f64,
    /// Degrees.
    pub h: f64,
}

fn channels(color: u32) -> [f64; 3] {
    [16, 8, 0].map(|shift| f64::from((color >> shift) & 0xff))
}

fn to_linear(value: f64) -> f64 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn from_linear(value: f64) -> f64 {
    if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1. / 2.4) - 0.055
    }
}

impl Oklch {
    pub fn from_rgb(color: u32) -> Self {
        let [r, g, b] = channels(color).map(|value| to_linear(value / 255.));
        let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_994_9 * b).cbrt();
        let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
        let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
        let lightness = 0.210_454_255_3 * l + 0.793_617_785 * m - 0.004_072_046_8 * s;
        let a = 1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s;
        let b = 0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s;
        Self {
            l: lightness,
            c: a.hypot(b),
            h: b.atan2(a).to_degrees().rem_euclid(360.),
        }
    }

    fn linear_rgb(self) -> [f64; 3] {
        let (sin, cos) = self.h.to_radians().sin_cos();
        let (a, b) = (self.c * cos, self.c * sin);
        let l = (self.l + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
        let m = (self.l - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
        let s = (self.l - 0.089_484_177_5 * a - 1.291_485_548 * b).powi(3);
        [
            4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s,
            -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s,
            -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701 * s,
        ]
    }

    /// The nearest colour a screen can show: chroma is given up, not hue or
    /// lightness.
    pub fn to_rgb(self) -> u32 {
        let mut color = Self {
            l: self.l.clamp(0., 1.),
            c: self.c.max(0.),
            h: self.h,
        };
        let fits = |rgb: [f64; 3]| rgb.iter().all(|v| (-0.0005..=1.0005).contains(v));
        while color.c > 0. && !fits(color.linear_rgb()) {
            color.c = (color.c - 0.004).max(0.);
        }
        color.linear_rgb().into_iter().fold(0, |rgb, value| {
            let value = (from_linear(value.clamp(0., 1.)) * 255.).round() as u32;
            (rgb << 8) | value.min(0xff)
        })
    }

    pub fn with_l(self, l: f64) -> Self {
        Self { l, ..self }
    }
}

/// `amount` of `b` over `a`, as the screen blends them.
pub fn mix(a: u32, b: u32, amount: f64) -> u32 {
    let (a, b) = (channels(a), channels(b));
    (0..3).fold(0, |color, i| {
        let value = (a[i] + (b[i] - a[i]) * amount).round() as u32;
        (color << 8) | value.min(0xff)
    })
}

/// WCAG relative luminance.
pub fn luminance(color: u32) -> f64 {
    let [r, g, b] = channels(color).map(|value| to_linear(value / 255.));
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// WCAG contrast ratio, 1 to 21.
pub fn contrast(a: u32, b: u32) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Mixes `color` toward `end` in steps of 5% until it stands out from `behind`.
pub fn until_contrast(color: u32, end: u32, behind: u32, wanted: f64) -> u32 {
    (0..=20)
        .map(|step| mix(color, end, f64::from(step) * 0.05))
        .find(|mixed| contrast(*mixed, behind) >= wanted)
        .unwrap_or(end)
}

/// Reads "#1c1d21", "1c1d21" or "#123".
pub fn parse(text: &str) -> Option<u32> {
    let text = text.trim();
    let hex = text.strip_prefix('#').unwrap_or(text);
    // `from_str_radix` would accept a sign.
    if !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(hex, 16).ok()?;
    match hex.len() {
        6 => Some(value),
        3 => Some([8, 4, 0].into_iter().fold(0, |rgb, shift| {
            (rgb << 8) | (((value >> shift) & 0xf) * 0x11)
        })),
        _ => None,
    }
}

pub fn format(color: u32) -> String {
    format!("#{:06x}", color & 0xff_ffff)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oklch_round_trips() {
        for color in [
            0x000000, 0xffffff, 0x5e6ad2, 0x0c0d0e, 0xf4f5f6, 0xff0000, 0x00ff00, 0x0000ff,
            0xb07cff, 0x808080,
        ] {
            let back = Oklch::from_rgb(color).to_rgb();
            for shift in [16, 8, 0] {
                let (a, b) = ((color >> shift) & 0xff, (back >> shift) & 0xff);
                assert!(a.abs_diff(b) <= 1, "{color:06x} came back as {back:06x}");
            }
        }
    }

    #[test]
    fn known_values() {
        // From the OKLab reference: pure red.
        let red = Oklch::from_rgb(0xff0000);
        assert!((red.l - 0.628).abs() < 0.001, "{red:?}");
        assert!((red.c - 0.2577).abs() < 0.001, "{red:?}");
        assert!((red.h - 29.23).abs() < 0.1, "{red:?}");
        assert!((contrast(0x000000, 0xffffff) - 21.).abs() < 0.001);
    }

    #[test]
    fn a_colour_off_the_screen_keeps_its_lightness() {
        let vivid = Oklch {
            l: 0.7,
            c: 0.5,
            h: 150.,
        };
        let shown = Oklch::from_rgb(vivid.to_rgb());
        assert!((shown.l - 0.7).abs() < 0.02, "{shown:?}");
        assert!((shown.h - 150.).abs() < 3., "{shown:?}");
        assert!(shown.c < 0.3);
    }

    #[test]
    fn hex_is_read_and_written() {
        assert_eq!(parse("#1c1D21"), Some(0x1c1d21));
        assert_eq!(parse(" 1c1d21 "), Some(0x1c1d21));
        assert_eq!(parse("#f0a"), Some(0xff00aa));
        for bad in ["", "#", "#12", "#12345", "#gggggg", "+12345", "red", "#ééé"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
        assert_eq!(format(0x0c0d0e), "#0c0d0e");
    }
}
