//! The design system: liquid glass in black and white. Shape, icon and text tell a state, never a colour.
//! The five accents exist only for the overlay's line and number, if the user picks one.

use std::{borrow::Cow, sync::Arc};

use gpui::{
    App, Background, FontFeatures, Hsla, Rgba, TextRenderingMode, linear_color_stop, linear_gradient, px,
};
use gpui_component::{Theme, ThemeMode, scroll::ScrollbarMode};

use crate::config::Accent;

pub const FONT: &str = "Inter";

const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Rgba {
    Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a }
}

/// A slab of glass.
pub const SURFACE: Rgba = rgba(255, 255, 255, 0.08);
/// Dialogs and menus: nothing shows through.
pub const SURFACE_STRONG: Rgba = rgba(0x17, 0x18, 0x1D, 0.98);
pub const SCRIM: Rgba = rgba(0x08, 0x09, 0x0C, 0.72);
pub const BORDER: Rgba = rgba(255, 255, 255, 0.25);
pub const BORDER_STRONG: Rgba = rgba(255, 255, 255, 0.45);
/// Between two rows, and under the pointer.
pub const LINE: Rgba = rgba(255, 255, 255, 0.12);
pub const TEXT: Rgba = rgba(255, 255, 255, 1.);
pub const MUTED: Rgba = rgba(255, 255, 255, 0.72);
pub const FAINT: Rgba = rgba(255, 255, 255, 0.60);
/// On white: what is chosen, turned on or the main action.
pub const INK: Rgba = rgba(0x0B, 0x0C, 0x10, 1.);
pub const INK_MUTED: Rgba = rgba(0x0B, 0x0C, 0x10, 0.65);
/// A groove: what holds segments, notices and the buttons over a cover.
pub const WELL: Rgba = rgba(0x0B, 0x0C, 0x10, 0.60);

/// White glass, lit from above.
pub fn bright() -> Background {
    linear_gradient(180., linear_color_stop(TEXT, 0.), linear_color_stop(rgba(0xD6, 0xD7, 0xDB, 1.), 1.))
}

pub fn accent(accent: Accent) -> Rgba {
    match accent {
        Accent::White => TEXT,
        Accent::Yellow => rgba(0xFF, 0xD7, 0x5A, 1.),
        Accent::Orange => rgba(0xFF, 0x9D, 0x5C, 1.),
        Accent::Purple => rgba(0xC7, 0x9B, 0xFF, 1.),
        Accent::Blue => rgba(0x8E, 0xD8, 0xFF, 1.),
        Accent::Green => rgba(0xB5, 0xF5, 0x6B, 1.),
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
        Cow::Borrowed(include_bytes!("../assets/fonts/Inter-Bold.ttf")),
    ];
    if let Err(error) = cx.text_system().add_fonts(fonts) {
        log::warn!("Inter did not load: {error}");
    }
    // ClearType needs dual-source blending, and some GPU drivers draw that text invisible (#7).
    cx.set_text_rendering_mode(TextRenderingMode::Grayscale);
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |theme| {
        theme.font_family = FONT.into();
        theme.font_size = px(14.);
        theme.radius = px(12.);
        theme.radius_lg = px(28.);
        // Hidden until it moves, it made long text look cut.
        theme.scrollbar_mode = ScrollbarMode::Always;
        let hsla = |c: Rgba| Hsla::from(c);
        let clear = gpui::transparent_black();
        let c = &mut theme.colors;
        // Windows are glass: the views paint their own surfaces.
        c.background = clear;
        c.foreground = hsla(TEXT);
        c.muted = hsla(SURFACE);
        c.muted_foreground = hsla(MUTED);
        c.border = hsla(LINE);
        c.input = hsla(BORDER);
        c.ring = hsla(TEXT);
        c.accent = hsla(LINE);
        c.accent_foreground = hsla(TEXT);
        c.popover = hsla(SURFACE_STRONG);
        c.popover_foreground = hsla(TEXT);
        c.primary = hsla(TEXT);
        c.primary_hover = hsla(rgba(255, 255, 255, 0.90));
        c.primary_active = hsla(rgba(255, 255, 255, 0.80));
        c.primary_foreground = hsla(INK);
        c.button_primary = c.primary;
        c.button_primary_hover = c.primary_hover;
        c.button_primary_active = c.primary_active;
        c.button_primary_foreground = c.primary_foreground;
        c.secondary = hsla(SURFACE);
        c.secondary_hover = hsla(LINE);
        c.secondary_active = hsla(BORDER);
        c.secondary_foreground = hsla(TEXT);
        c.button = hsla(SURFACE);
        c.button_hover = hsla(LINE);
        c.button_active = hsla(BORDER);
        c.button_foreground = hsla(TEXT);
        c.title_bar = clear;
        c.title_bar_border = clear;
        c.overlay = hsla(SCRIM);
        // The close button under the pointer.
        c.danger = hsla(TEXT);
        c.danger_foreground = hsla(INK);
    });
}
