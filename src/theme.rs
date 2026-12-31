//! Dark liquid glass, almost colourless: the colour comes from the game behind it.
//! The five accents exist only for the overlay's line and number, if the user picks one.

use std::{borrow::Cow, sync::Arc};

use gpui::{App, FontFeatures, Hsla, Rgba, TextRenderingMode, px};
use gpui_component::{Theme, ThemeMode, scroll::ScrollbarMode};

use crate::config::Accent;

pub const FONT: &str = "Inter";

const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Rgba {
    Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a }
}

pub const SCRIM: Rgba = rgba(6, 8, 12, 0.45);
pub const PANEL: Rgba = rgba(16, 18, 24, 0.72);
pub const PANEL_BORDER: Rgba = rgba(255, 255, 255, 0.14);
pub const CARD: Rgba = rgba(255, 255, 255, 0.055);
pub const CARD_TOP: Rgba = rgba(255, 255, 255, 0.11);
pub const HOVER: Rgba = rgba(255, 255, 255, 0.10);
pub const SELECTED: Rgba = rgba(255, 255, 255, 0.18);
pub const TEXT: Rgba = rgba(255, 255, 255, 1.);
pub const MUTED: Rgba = rgba(255, 255, 255, 0.72);
pub const INK: Rgba = rgba(16, 18, 24, 1.);
pub const FPS: Rgba = rgba(0xFF, 0xDB, 0x5C, 1.);
pub const COST: Rgba = rgba(0xFF, 0x9A, 0x5C, 1.);
pub const MULTIPLIER: Rgba = rgba(0xC7, 0x9B, 0xFF, 1.);
pub const RESOLUTION: Rgba = rgba(0x8F, 0xDB, 0xFF, 1.);
pub const ACTIVE: Rgba = rgba(0xB4, 0xF4, 0x61, 1.);
pub const ERROR: Rgba = rgba(0xFF, 0x5C, 0x5C, 1.);

pub fn accent(accent: Accent) -> Rgba {
    match accent {
        Accent::White => TEXT,
        Accent::Yellow => FPS,
        Accent::Orange => COST,
        Accent::Purple => MULTIPLIER,
        Accent::Blue => RESOLUTION,
        Accent::Green => ACTIVE,
    }
}

/// Numbers that do not jiggle when they change.
pub fn tabular() -> FontFeatures {
    FontFeatures(Arc::new(vec![("tnum".into(), 1)]))
}

/// Call after `gpui_component::init`.
pub fn init(cx: &mut App) {
    let fonts: Vec<Cow<'static, [u8]>> = vec![
        Cow::Borrowed(include_bytes!("../assets/fonts/Inter-Regular.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/Inter-Medium.ttf")),
        Cow::Borrowed(include_bytes!("../assets/fonts/Inter-SemiBold.ttf")),
    ];
    if let Err(error) = cx.text_system().add_fonts(fonts) {
        log::warn!("Inter did not load: {error}");
    }
    // ClearType needs dual-source blending, and some GPU drivers draw that text invisible (#7).
    cx.set_text_rendering_mode(TextRenderingMode::Grayscale);
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |theme| {
        theme.font_family = FONT.into();
        theme.font_size = px(15.);
        theme.radius = px(12.);
        theme.radius_lg = px(18.);
        // Hidden until it moves, it made long text look cut.
        theme.scrollbar_mode = ScrollbarMode::Always;
        let hsla = |c: Rgba| Hsla::from(c);
        let c = &mut theme.colors;
        // Windows are glass: the views paint their own surfaces.
        c.background = hsla(rgba(16, 18, 24, 0.));
        c.foreground = hsla(TEXT);
        c.muted = hsla(CARD);
        c.muted_foreground = hsla(MUTED);
        c.border = hsla(PANEL_BORDER);
        c.input = hsla(PANEL_BORDER);
        c.ring = hsla(TEXT);
        c.accent = hsla(HOVER);
        c.accent_foreground = hsla(TEXT);
        c.popover = hsla(rgba(30, 33, 42, 0.98));
        c.popover_foreground = hsla(TEXT);
        c.primary = hsla(TEXT);
        c.primary_hover = hsla(rgba(255, 255, 255, 0.90));
        c.primary_active = hsla(rgba(255, 255, 255, 0.80));
        c.primary_foreground = hsla(INK);
        c.button_primary = c.primary;
        c.button_primary_hover = c.primary_hover;
        c.button_primary_active = c.primary_active;
        c.button_primary_foreground = c.primary_foreground;
        c.secondary = hsla(CARD);
        c.secondary_hover = hsla(HOVER);
        c.secondary_active = hsla(SELECTED);
        c.secondary_foreground = hsla(TEXT);
        c.button = hsla(HOVER);
        c.button_hover = hsla(SELECTED);
        c.button_active = hsla(SELECTED);
        c.button_foreground = hsla(TEXT);
        c.switch = hsla(SELECTED);
        c.slider_bar = hsla(TEXT);
        c.slider_thumb = hsla(INK);
        c.title_bar = hsla(rgba(16, 18, 24, 0.));
        c.title_bar_border = hsla(rgba(16, 18, 24, 0.));
        c.overlay = hsla(SCRIM);
        c.danger = hsla(ERROR);
        c.danger_foreground = hsla(INK);
    });
}
