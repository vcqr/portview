//! Design tokens ported 1:1 from `src/styles/tokens.css` (light and dark).

use gpui::{BoxShadow, Hsla, Pixels, SharedString, px};
use gpui_kit::component::{Theme, ThemeMode};

fn rgba_f(r: u8, g: u8, b: u8, a: f32) -> Hsla {
    gpui::Rgba {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a,
    }
    .into()
}

fn hex(h: u32) -> Hsla {
    rgba_f(
        ((h >> 16) & 0xff) as u8,
        ((h >> 8) & 0xff) as u8,
        (h & 0xff) as u8,
        1.0,
    )
}

pub fn white() -> Hsla {
    hex(0xffffff)
}

pub fn overlay_color() -> Hsla {
    rgba_f(9, 14, 22, 0.45)
}

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub bg_app: Hsla,
    pub bg_panel: Hsla,
    pub bg_subtle: Hsla,
    pub bg_hover: Hsla,
    pub bg_inset: Hsla,
    pub text_1: Hsla,
    pub text_2: Hsla,
    pub text_3: Hsla,
    pub border: Hsla,
    pub border_strong: Hsla,
    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub accent_weak: Hsla,
    pub success: Hsla,
    pub success_weak: Hsla,
    pub warning: Hsla,
    pub warning_weak: Hsla,
    pub danger: Hsla,
    pub danger_weak: Hsla,
    pub chart_blue: Hsla,
    pub chart_orange: Hsla,
    pub chart_green: Hsla,
    pub chart_cyan: Hsla,
    pub chart_yellow: Hsla,
    pub chart_violet: Hsla,
    pub chart_rose: Hsla,
    shadow_lg_color: Hsla,
    #[allow(dead_code)] // tokens.css shadow-sm scale retained for token parity
    shadow_sm_color: Hsla,
}

impl Palette {
    pub fn new(is_dark: bool) -> Self {
        if is_dark {
            Self {
                bg_app: hex(0x0f151d),
                bg_panel: hex(0x161d27),
                bg_subtle: hex(0x1c2530),
                bg_hover: hex(0x232e3c),
                bg_inset: hex(0x10161e),
                text_1: hex(0xe6ebf2),
                text_2: hex(0x9aa7b8),
                text_3: hex(0x64748b),
                border: hex(0x2a3542),
                border_strong: hex(0x384655),
                accent: hex(0x5b8cf5),
                accent_hover: hex(0x6f9bf7),
                accent_weak: rgba_f(91, 140, 245, 0.16),
                success: hex(0x34c07c),
                success_weak: rgba_f(52, 192, 124, 0.14),
                warning: hex(0xe2a336),
                warning_weak: rgba_f(226, 163, 54, 0.15),
                danger: hex(0xef5a4e),
                danger_weak: rgba_f(239, 90, 78, 0.13),
                chart_blue: hex(0x6ea1f7),
                chart_orange: hex(0xf0a94f),
                chart_green: hex(0x4fce8f),
                chart_cyan: hex(0x4cc4cf),
                chart_yellow: hex(0xe3c05a),
                chart_violet: hex(0xa78bfa),
                chart_rose: hex(0xf2748c),
                shadow_lg_color: rgba_f(0, 0, 0, 0.55),
                shadow_sm_color: rgba_f(0, 0, 0, 0.40),
            }
        } else {
            Self {
                bg_app: hex(0xf4f6f8),
                bg_panel: hex(0xffffff),
                bg_subtle: hex(0xf1f4f7),
                bg_hover: hex(0xe9eef3),
                bg_inset: hex(0xfbfcfd),
                text_1: hex(0x182230),
                text_2: hex(0x526071),
                text_3: hex(0x8a97a8),
                border: hex(0xe3e8ee),
                border_strong: hex(0xcdd5de),
                accent: hex(0x2f6fed),
                accent_hover: hex(0x245dd1),
                accent_weak: rgba_f(47, 111, 237, 0.10),
                success: hex(0x189a4a),
                success_weak: rgba_f(24, 154, 74, 0.12),
                warning: hex(0xc47d10),
                warning_weak: rgba_f(196, 125, 16, 0.14),
                danger: hex(0xd92d20),
                danger_weak: rgba_f(217, 45, 32, 0.10),
                chart_blue: hex(0x2f6fed),
                chart_orange: hex(0xd97706),
                chart_green: hex(0x189a4a),
                chart_cyan: hex(0x0e9ba8),
                chart_yellow: hex(0xca9700),
                chart_violet: hex(0x7c5cd6),
                chart_rose: hex(0xd4526e),
                shadow_lg_color: rgba_f(15, 23, 42, 0.18),
                shadow_sm_color: rgba_f(15, 23, 42, 0.06),
            }
        }
    }

    pub fn shadow_lg(&self) -> Vec<BoxShadow> {
        vec![BoxShadow::new(px(0.), px(12.), self.shadow_lg_color).blur_radius(px(32.))]
    }

    #[allow(dead_code)]
    pub fn shadow_sm(&self) -> Vec<BoxShadow> {
        vec![BoxShadow::new(px(0.), px(1.), self.shadow_sm_color).blur_radius(px(2.))]
    }

    /// CSS `box-shadow: 0 0 0 3px var(--accent-weak)`.
    pub fn focus_ring(&self) -> Vec<BoxShadow> {
        vec![BoxShadow::new(px(0.), px(0.), self.accent_weak).spread_radius(px(3.))]
    }

    /// CSS `0 0 0 3px` custom color (used for target dot halo if needed).
    pub fn spread_halo(color: Hsla, spread: f32) -> Vec<BoxShadow> {
        vec![BoxShadow::new(px(0.), px(0.), color).spread_radius(px(spread))]
    }

    pub fn mono_font(&self) -> &'static str {
        #[cfg(target_os = "macos")]
        {
            "Menlo"
        }
        #[cfg(target_os = "windows")]
        {
            "Consolas"
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            "monospace"
        }
    }

    pub fn sans_font(&self) -> &'static str {
        // GPUI's special name for the system UI font on every platform.
        ".SystemUIFont"
    }
}

pub fn radius_sm() -> Pixels {
    px(6.0)
}
pub fn radius_md() -> Pixels {
    px(8.0)
}
pub fn radius_lg() -> Pixels {
    px(10.0)
}

/// Switch gpui-component Theme (for Input/Tooltip/scrollbar internals) and
/// override its colors/fonts to match our CSS token palette.
pub fn apply_component_theme(is_dark: bool, cx: &mut gpui::App) {
    Theme::change(
        if is_dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        None,
        cx,
    );
    let p = Palette::new(is_dark);
    let theme = cx.global_mut::<Theme>();
    theme.font_family = SharedString::from(".SystemUIFont");
    theme.mono_font_family = SharedString::from(p.mono_font());
    theme.radius = radius_sm();
    theme.radius_lg = radius_lg();

    theme.background = p.bg_panel;
    theme.foreground = p.text_1;
    theme.border = p.border;
    theme.caret = p.text_1;
    theme.primary = p.accent;
    theme.primary_foreground = white();
    theme.accent = p.accent;
    theme.accent_foreground = white();
    theme.muted = p.bg_subtle;
    theme.muted_foreground = p.text_3;
    theme.popover = p.bg_panel;
    theme.popover_foreground = p.text_1;
    theme.secondary = p.bg_subtle;
    theme.secondary_foreground = p.text_1;
    theme.success = p.success;
    theme.warning = p.warning;
    theme.danger = p.danger;
    theme.input = p.border_strong;
}
