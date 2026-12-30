use gpui::{px, Hsla, Pixels, Rgba};

use crate::backend::settings::{
    EventCornerStyle, INTERFACE_SCALE_MAX, INTERFACE_SCALE_MIN,
};
use crate::backend::theme::{Palette, ThemeStyle};

use super::logic::format::{
    contrast_ratio, foreground_for, linear_to_srgb_byte, parse_hex_rgb, relative_luminance,
    srgb_to_linear, ForegroundInk,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TintSpace {
    Srgb,
    SrgbLinear,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThemeAppearanceConfig {
    pub bg_transparency_active: f64,
    pub bg_transparency_inactive: f64,
    pub event_transparency: f64,
    pub event_corner_style: EventCornerStyle,
    pub interface_scale_percent: u32,
    pub window_active: bool,
    pub transparent_window: bool,
}

impl Default for ThemeAppearanceConfig {
    fn default() -> Self {
        Self {
            bg_transparency_active: 0.0,
            bg_transparency_inactive: 0.0,
            event_transparency: 0.0,
            event_corner_style: EventCornerStyle::Rounded,
            interface_scale_percent: 100,
            window_active: true,
            transparent_window: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EventRadii {
    pub card: Pixels,
    pub chip: Pixels,
    pub pill: Pixels,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScaledPx {
    pub scale_percent: u32,
}

impl ScaledPx {
    pub fn new(scale_percent: u32) -> Self {
        Self {
            scale_percent: scale_percent.clamp(INTERFACE_SCALE_MIN, INTERFACE_SCALE_MAX),
        }
    }

    pub fn factor(self) -> f32 {
        self.scale_percent as f32 / 100.0
    }

    pub fn px(self, base: f32) -> Pixels {
        px(base * self.factor())
    }

    pub fn f32(self, base: f32) -> f32 {
        base * self.factor()
    }

    pub fn rem_size(self) -> Pixels {
        px(16.0 * self.factor())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ThemeTokens {
    pub is_dark: bool,
    pub has_custom_style: bool,

    pub bg: Rgba,
    pub surface: Rgba,
    pub calendar_canvas: Rgba,
    pub text: Rgba,
    pub muted: Rgba,
    pub accent: Rgba,
    pub accent_fill: Rgba,
    pub on_accent: Rgba,

    pub hairline: Rgba,
    pub hour_rule: Rgba,
    pub today_tint: Rgba,
    pub weekend_tint: Rgba,

    pub ink_on_light: Rgba,
    pub ink_on_dark: Rgba,

    pub error: Rgba,
    pub now: Rgba,
    pub demo: Rgba,

    pub prio_high: Rgba,
    pub prio_high_ink: Rgba,
    pub prio_medium: Rgba,
    pub prio_low: Rgba,

    pub sync_ok: Rgba,
    pub sync_idle: Rgba,

    // ThemeStyle knobs (stock defaults when Palette::style is None)
    pub event_tint_pct: f64,
    pub event_tint_hover_pct: f64,
    pub event_tint_space: TintSpace,
    pub event_spine_width: f32,
    pub event_title_weight: u16,
    pub event_chip_weight: u16,
    pub event_ink_pct: f64,
    pub event_sub_opacity: f32,
    pub heading_size: f32,
    pub heading_weight: u16,
    pub title_year_accent: bool,

    pub bg_transparency_active: f64,
    pub bg_transparency_inactive: f64,
    pub event_transparency: f64,
    pub event_corner_style: EventCornerStyle,
    pub scale: ScaledPx,
}

pub fn rgba_from_u8(r: u8, g: u8, b: u8, a: f32) -> Rgba {
    Rgba {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a: a.clamp(0.0, 1.0),
    }
}

pub fn rgba_to_u8(c: Rgba) -> [u8; 3] {
    [
        (c.r * 255.0).round().clamp(0.0, 255.0) as u8,
        (c.g * 255.0).round().clamp(0.0, 255.0) as u8,
        (c.b * 255.0).round().clamp(0.0, 255.0) as u8,
    ]
}

pub fn parse_hex_rgba(hex: &str, fallback: Rgba) -> Rgba {
    parse_hex_rgb(hex)
        .map(|[r, g, b]| rgba_from_u8(r, g, b, 1.0))
        .unwrap_or(fallback)
}

pub fn with_alpha(mut c: Rgba, alpha: f32) -> Rgba {
    c.a = alpha.clamp(0.0, 1.0);
    c
}

pub fn to_hsla(c: Rgba) -> Hsla {
    Hsla::from(c)
}

/// Mixes `a` (at `pct` percent, `0.0..=100.0`) with `b` (at `100 - pct` percent)
/// in sRGB byte space, matching CSS `color-mix(in srgb, a pct%, b)`.
pub fn color_mix_srgb(a: Rgba, b: Rgba, pct_a: f64) -> Rgba {
    let p = (pct_a / 100.0).clamp(0.0, 1.0) as f32;
    let q = 1.0 - p;
    Rgba {
        r: a.r * p + b.r * q,
        g: a.g * p + b.g * q,
        b: a.b * p + b.b * q,
        a: a.a * p + b.a * q,
    }
}

/// Mixes `a` (at `pct` percent, `0.0..=100.0`) with `b` (at `100 - pct` percent)
/// in linear-light sRGB (`srgb-linear`), matching CSS `color-mix(in srgb-linear, a pct%, b)`.
/// Used by Daylight Dark so yellow/orange event blocks stay warm gold/amber over near-black.
pub fn color_mix_linear(a: Rgba, b: Rgba, pct_a: f64) -> Rgba {
    let p = (pct_a / 100.0).clamp(0.0, 1.0);
    let q = 1.0 - p;
    let [ar, ag, ab] = rgba_to_u8(a);
    let [br, bg, bb] = rgba_to_u8(b);
    let mr = linear_to_srgb_byte(srgb_to_linear(ar) * p + srgb_to_linear(br) * q);
    let mg = linear_to_srgb_byte(srgb_to_linear(ag) * p + srgb_to_linear(bg) * q);
    let mb = linear_to_srgb_byte(srgb_to_linear(ab) * p + srgb_to_linear(bb) * q);
    let ma = (f64::from(a.a) * p + f64::from(b.a) * q) as f32;
    rgba_from_u8(mr, mg, mb, ma)
}

pub fn clamp_percent(value: f64, cap: f64) -> f64 {
    if !value.is_finite() {
        return 0.0;
    }
    (value.clamp(0.0, cap) * 10.0).round() / 10.0
}

impl ThemeTokens {
    pub fn from_palette(palette: &Palette, cfg: ThemeAppearanceConfig) -> Self {
        let is_dark = palette.is_dark;
        let bg = parse_hex_rgba(
            &palette.bg,
            if is_dark {
                rgba_from_u8(0x16, 0x17, 0x1a, 1.0)
            } else {
                rgba_from_u8(0xff, 0xff, 0xff, 1.0)
            },
        );
        let surface = parse_hex_rgba(&palette.surface, bg);
        let text = parse_hex_rgba(
            &palette.text,
            if is_dark {
                rgba_from_u8(0xec, 0xee, 0xf1, 1.0)
            } else {
                rgba_from_u8(0x14, 0x16, 0x1a, 1.0)
            },
        );
        let muted = parse_hex_rgba(&palette.muted, text);
        let accent = parse_hex_rgba(&palette.accent, rgba_from_u8(0x5b, 0x8d, 0xef, 1.0));

        let style: Option<&ThemeStyle> = palette.style.as_ref();
        let accent_fill_hex = style
            .and_then(|s| s.accent_fill.as_deref())
            .unwrap_or(&palette.accent);
        let accent_fill = parse_hex_rgba(accent_fill_hex, accent);

        let ink_on_light = rgba_from_u8(0, 0, 0, 0.88);
        let ink_on_dark = rgba_from_u8(255, 255, 255, 0.96);
        let on_accent = match foreground_for(accent_fill_hex) {
            ForegroundInk::OnLight => ink_on_light,
            ForegroundInk::OnDark => ink_on_dark,
            ForegroundInk::OnTheme => text,
        };

        let hairline = if is_dark {
            rgba_from_u8(255, 255, 255, 0.055)
        } else {
            rgba_from_u8(0, 0, 0, 0.07)
        };
        let hour_rule = if is_dark {
            rgba_from_u8(255, 255, 255, 0.035)
        } else {
            rgba_from_u8(0, 0, 0, 0.05)
        };
        let default_today = if is_dark {
            rgba_from_u8(255, 255, 255, 0.028)
        } else {
            rgba_from_u8(0, 0, 0, 0.025)
        };
        let today_tint = style
            .map(|s| parse_hex_rgba(&s.today, default_today))
            .unwrap_or(default_today);

        let bg_active = clamp_percent(cfg.bg_transparency_active, 50.0);
        let bg_inactive = clamp_percent(cfg.bg_transparency_inactive, 50.0);
        let event_tr = clamp_percent(cfg.event_transparency, 25.0);

        let effective_bg_tr = if cfg.transparent_window {
            if cfg.window_active { bg_active } else { bg_inactive }
        } else {
            0.0
        };
        let calendar_canvas = with_alpha(bg, (1.0 - effective_bg_tr / 100.0) as f32);
        let weekend_tint = if is_dark {
            with_alpha(color_mix_srgb(text, bg, 8.0), calendar_canvas.a)
        } else {
            with_alpha(color_mix_srgb(text, bg, 5.0), calendar_canvas.a)
        };

        let (
            event_tint_pct,
            event_tint_hover_pct,
            event_tint_space,
            event_spine_width,
            event_title_weight,
            event_chip_weight,
            event_ink_pct,
            event_sub_opacity,
            heading_size,
            heading_weight,
            title_year_accent,
        ) = match style {
            Some(s) => (
                f64::from(s.tint),
                f64::from(s.tint) + 9.0,
                match s.tint_space.as_deref() {
                    Some("srgb-linear") => TintSpace::SrgbLinear,
                    _ => TintSpace::Srgb,
                },
                f32::from(s.spine),
                s.title_weight,
                s.title_weight.saturating_sub(100),
                f64::from(s.ink),
                f32::from(s.sub) / 100.0,
                f32::from(s.heading_size),
                s.heading_weight,
                true,
            ),
            None => (
                7.0,
                16.0,
                TintSpace::Srgb,
                2.0,
                600,
                500,
                65.0,
                0.62,
                18.0,
                600,
                false,
            ),
        };

        Self {
            is_dark,
            has_custom_style: style.is_some(),
            bg,
            surface,
            calendar_canvas,
            text,
            muted,
            accent,
            accent_fill,
            on_accent,
            hairline,
            hour_rule,
            today_tint,
            weekend_tint,
            ink_on_light,
            ink_on_dark,
            error: rgba_from_u8(0xe2, 0x56, 0x4a, 1.0),
            now: rgba_from_u8(0xe2, 0x56, 0x4a, 1.0),
            demo: rgba_from_u8(0xe2, 0xa0, 0x3f, 1.0),
            prio_high: if is_dark {
                rgba_from_u8(0xff, 0x6b, 0x6b, 1.0)
            } else {
                rgba_from_u8(0xc4, 0x12, 0x2b, 1.0)
            },
            prio_high_ink: if is_dark {
                rgba_from_u8(0x14, 0x16, 0x1a, 1.0)
            } else {
                rgba_from_u8(0xff, 0xff, 0xff, 1.0)
            },
            prio_medium: if is_dark {
                rgba_from_u8(0xf2, 0xb8, 0x4b, 1.0)
            } else {
                rgba_from_u8(0x9a, 0x5a, 0x00, 1.0)
            },
            prio_low: if is_dark {
                rgba_from_u8(0x7f, 0xb0, 0xff, 1.0)
            } else {
                rgba_from_u8(0x1f, 0x5f, 0xc4, 1.0)
            },
            sync_ok: if is_dark {
                rgba_from_u8(0x79, 0xb9, 0x8c, 1.0)
            } else {
                rgba_from_u8(0x35, 0x85, 0x5b, 1.0)
            },
            sync_idle: if is_dark {
                rgba_from_u8(255, 255, 255, 0.14)
            } else {
                rgba_from_u8(0, 0, 0, 0.13)
            },
            event_tint_pct,
            event_tint_hover_pct,
            event_tint_space,
            event_spine_width,
            event_title_weight,
            event_chip_weight,
            event_ink_pct,
            event_sub_opacity,
            heading_size,
            heading_weight,
            title_year_accent,
            bg_transparency_active: bg_active,
            bg_transparency_inactive: bg_inactive,
            event_transparency: event_tr,
            event_corner_style: cfg.event_corner_style,
            scale: ScaledPx::new(cfg.interface_scale_percent),
        }
    }

    pub fn event_fill_color(&self, cal_hex: &str, hovered: bool) -> Rgba {
        let cal = parse_hex_rgba(cal_hex, self.accent);
        let pct = if hovered {
            self.event_tint_hover_pct
        } else {
            self.event_tint_pct
        };
        let mixed = match self.event_tint_space {
            TintSpace::Srgb => color_mix_srgb(cal, self.bg, pct),
            TintSpace::SrgbLinear => color_mix_linear(cal, self.bg, pct),
        };
        let alpha = (1.0 - self.event_transparency / 100.0) as f32;
        with_alpha(mixed, alpha)
    }

    pub fn event_text_color(&self, cal_hex: &str) -> Rgba {
        let cal = parse_hex_rgba(cal_hex, self.accent);
        color_mix_srgb(cal, self.text, self.event_ink_pct)
    }

    pub fn event_sub_color(&self, cal_hex: &str) -> Rgba {
        with_alpha(self.event_text_color(cal_hex), self.event_sub_opacity)
    }

    pub fn pill_ink_color(&self, cal_hex: &str) -> Rgba {
        match foreground_for(cal_hex) {
            ForegroundInk::OnLight => self.ink_on_light,
            ForegroundInk::OnDark => self.ink_on_dark,
            ForegroundInk::OnTheme => self.text,
        }
    }

    pub fn error_wash(&self) -> Rgba {
        with_alpha(self.error, 0.09)
    }

    pub fn event_radii(&self) -> EventRadii {
        match self.event_corner_style {
            EventCornerStyle::Square => EventRadii {
                card: px(0.0),
                chip: px(0.0),
                pill: px(0.0),
            },
            EventCornerStyle::Rounded => EventRadii {
                card: px(4.0),
                chip: px(3.0),
                pill: px(999.0),
            },
        }
    }
}

pub fn wcag_contrast(a: Rgba, b: Rgba) -> f64 {
    contrast_ratio(rgba_to_u8(a), rgba_to_u8(b))
}

pub fn wcag_luminance(c: Rgba) -> f64 {
    relative_luminance(rgba_to_u8(c))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::theme::Appearance;

    fn oklab_hue(rgb: [u8; 3]) -> f64 {
        let [r, g, b] = rgb.map(srgb_to_linear);
        let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
        let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
        let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
        let a = 1.977_998_495_1 * l - 2.428_592_205 * m + 0.450_593_709_9 * s;
        let bb = 0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766 * s;
        bb.atan2(a).to_degrees().rem_euclid(360.0)
    }

    #[test]
    fn color_mix_srgb_and_linear_preserve_daylight_dark_warmth() {
        let a = rgba_from_u8(200, 100, 0, 1.0);
        let b = rgba_from_u8(0, 0, 0, 1.0);
        let mid_srgb = rgba_to_u8(color_mix_srgb(a, b, 50.0));
        assert_eq!(mid_srgb, [100, 50, 0]);

        let dd = Palette::named(Appearance::DaylightDark).unwrap();
        let tokens = ThemeTokens::from_palette(&dd, ThemeAppearanceConfig::default());
        assert_eq!(tokens.event_tint_space, TintSpace::SrgbLinear);

        // Linear mixing keeps warm yellow/orange blocks from drifting olive green
        for hex in ["#e2a03f", "#e07b39", "#f6bf26", "#b58900"] {
            let base_hue = oklab_hue(parse_hex_rgb(hex).unwrap());
            let rest_fill = rgba_to_u8(tokens.event_fill_color(hex, false));
            let hover_fill = rgba_to_u8(tokens.event_fill_color(hex, true));
            assert!(oklab_hue(rest_fill) <= base_hue + 1.0);
            assert!(oklab_hue(hover_fill) <= base_hue + 1.0);
        }
    }

    #[test]
    fn daylight_daylight_dark_and_tokyo_night_token_resolution() {
        let dl = Palette::named(Appearance::Daylight).unwrap();
        let dl_tok = ThemeTokens::from_palette(&dl, ThemeAppearanceConfig::default());
        assert!(!dl_tok.is_dark);
        assert!(dl_tok.has_custom_style);
        assert_eq!(dl_tok.event_spine_width, 3.0);
        assert_eq!(dl_tok.heading_size, 24.0);
        assert!(dl_tok.title_year_accent);
        assert_eq!(dl_tok.on_accent, dl_tok.ink_on_dark);

        let dd = Palette::named(Appearance::DaylightDark).unwrap();
        let dd_tok = ThemeTokens::from_palette(&dd, ThemeAppearanceConfig::default());
        assert!(dd_tok.is_dark);
        assert_eq!(dd_tok.accent_fill, parse_hex_rgba("#d32f3a", dd_tok.accent));
        assert_eq!(dd_tok.on_accent, dd_tok.ink_on_dark);

        let tn = Palette::named(Appearance::TokyoNight).unwrap();
        let tn_tok = ThemeTokens::from_palette(
            &tn,
            ThemeAppearanceConfig {
                bg_transparency_active: 20.0,
                bg_transparency_inactive: 35.0,
                event_transparency: 15.0,
                event_corner_style: EventCornerStyle::Square,
                interface_scale_percent: 125,
                window_active: false,
                transparent_window: true,
            },
        );
        assert!(!tn_tok.has_custom_style);
        assert_eq!(tn_tok.event_spine_width, 2.0);
        assert_eq!(tn_tok.heading_size, 18.0);
        assert!(!tn_tok.title_year_accent);
        assert!((tn_tok.calendar_canvas.a - 0.65).abs() < 1e-4);
        assert!((tn_tok.event_fill_color("#5b8def", false).a - 0.85).abs() < 1e-4);
        assert_eq!(tn_tok.event_radii().card, px(0.0));
        assert_eq!(tn_tok.scale.px(70.0), px(87.5));
        assert_eq!(tn_tok.scale.rem_size(), px(20.0));

        // WCAG contrast of event text on Daylight / Daylight Dark fills
        for tok in [&dl_tok, &dd_tok] {
            for cal in ["#5b8def", "#f6bf26", "#2aa198", "#e2564a"] {
                let fg = tok.event_text_color(cal);
                let bg_rest = tok.event_fill_color(cal, false);
                assert!(
                    wcag_contrast(fg, bg_rest) >= 4.5,
                    "contrast for {cal} below 4.5:1"
                );
            }
        }
    }
}
