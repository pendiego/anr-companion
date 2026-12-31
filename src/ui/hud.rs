//! The in-game overlay: a pill or a card. The overlay page previews this same element.
//! Every size is fixed, so the window can be made exactly as big as its content.

use std::time::Instant;

use gpui::{
    BoxShadow, Context, Div, Entity, FontWeight, Hsla, IntoElement, ParentElement, Pixels, Render, Rgba,
    SharedString, Size, Styled, Window, div, linear_color_stop, linear_gradient, prelude::FluentBuilder as _, px, size,
};
use gpui_component::{Icon, chart::AreaChart};
use gpui_kit_assets::IconName;
use rust_i18n::t;

use super::material::static_rim;
use crate::{
    config::{Hud, HudStyle},
    state::AppState,
    telemetry::Metrics,
    theme,
};

pub struct HudView {
    state: Entity<AppState>,
}

impl HudView {
    pub fn new(state: Entity<AppState>, cx: &mut Context<Self>) -> Self {
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        HudView { state }
    }
}

impl Render for HudView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        div().p(px(MARGIN)).child(hud(&state.metrics, &state.config.hud, Instant::now()))
    }
}

fn number(value: Option<f32>, decimals: usize) -> String {
    value.map_or_else(|| "—".into(), |v| format!("{v:.decimals$}"))
}

fn ms(value: Option<f32>) -> String {
    format!("{} ms", number(value, 1))
}

/// `2160p`: the width does not fit a card row.
pub(super) fn height(size: Option<(u32, u32)>) -> String {
    size.map_or_else(|| "—".into(), |(_, h)| format!("{h}p"))
}

fn elapsed(since: Instant, now: Instant) -> String {
    let secs = now.saturating_duration_since(since).as_secs();
    format!("{:02}:{:02}", secs / 60, secs % 60)
}

enum Segment {
    Waiting,
    Inactive(&'static str, f32),
    Text(String, f32),
    Recording(String),
}

/// Why there are no numbers, and the room it takes in the pill.
fn inactive(m: &Metrics) -> (&'static str, f32) {
    if m.wrong_api { ("hud.wrong_api", 164.) } else { ("hud.inactive", 112.) }
}

/// The pill's segments and their fixed widths.
fn segments(m: &Metrics, cfg: &Hud, now: Instant) -> Vec<Segment> {
    let mut out = Vec::new();
    if m.warning.is_some() || m.wrong_api {
        let (text, width) = inactive(m);
        out.push(Segment::Inactive(text, width));
    } else if !m.has_data() {
        out.push(Segment::Waiting);
    } else {
        if cfg.fps && let Some((value, _)) = m.fps() {
            out.push(Segment::Text(format!("{value:.0} FPS"), 64.));
        }
        if cfg.multiplier && let Some(k) = m.multiplier {
            out.push(Segment::Text(format!("{k}X"), 24.));
        }
        if cfg.cost {
            out.push(Segment::Text(ms(m.anr_ms()), 52.));
        }
        // Without an FPS the resolution takes its slot.
        if cfg.resolution && m.fps_real.is_none() && m.render.is_some() {
            out.push(Segment::Text(format!("{} → {}", height(m.render), height(m.output)), 112.));
        }
    }
    if let Some(since) = m.recording_since {
        out.push(Segment::Recording(format!("{} {}", t!("hud.rec"), elapsed(since, now))));
    }
    out
}

fn segment_width(segment: &Segment) -> f32 {
    match segment {
        Segment::Waiting => 196.,
        Segment::Inactive(_, width) | Segment::Text(_, width) => *width,
        Segment::Recording(_) => 88.,
    }
}

const PAD: f32 = 16.;
const GAP: f32 = 12.;
const DOT: f32 = 8.;
const CARD_WIDTH: f32 = 240.;
const ROW: f32 = 20.;
const BIG: f32 = 40.;
const CHART: f32 = 48.;

/// Card rows below the headline: `(label, value)`.
fn rows(m: &Metrics, cfg: &Hud) -> Vec<(SharedString, String)> {
    let mut out: Vec<(SharedString, String)> = Vec::new();
    let mut row = |key: &str, value: String| out.push((t!(key).into_owned().into(), value));
    if m.has_data() {
        if cfg.multiplier && let Some(k) = m.multiplier {
            row("metric.multiplier", format!("{k}X"));
        }
        if cfg.fps && m.fps_real.is_some() {
            // The headline has the one with frame generation.
            if m.fps_shown.is_some() {
                row("metric.fps_real", number(m.fps_real, 0));
            }
            match m.low_1 {
                Some(low) => row("metric.low", number(Some(low), 0)),
                None => row("metric.lowest", number(m.lowest(), 0)),
            }
        }
        if cfg.cost {
            row("metric.cost", ms(m.anr_ms()));
        }
        if cfg.resolution && m.render.is_some() {
            row("metric.resolution", format!("{} → {}", height(m.render), height(m.output)));
        }
        if cfg.gpu && let Some(load) = m.load.text() {
            row("GPU", load);
        }
    }
    out
}

fn shows_chart(m: &Metrics, cfg: &Hud) -> bool {
    cfg.chart && m.history.len() > 1 && m.warning.is_none() && !m.wrong_api
}

fn has_headline(m: &Metrics, cfg: &Hud) -> bool {
    m.warning.is_some()
        || m.wrong_api
        || !m.has_data()
        || (cfg.fps && m.fps_real.is_some())
        || (cfg.cost && m.fps_real.is_none())
}

fn unscaled_size(m: &Metrics, cfg: &Hud, now: Instant) -> (f32, f32) {
    match cfg.style {
        HudStyle::Pill => {
            let segments = segments(m, cfg, now);
            let width: f32 = segments.iter().map(|s| segment_width(s) + GAP).sum();
            (PAD * 2. + DOT + width, 36.)
        }
        HudStyle::Card => {
            let rows = rows(m, cfg).len() as f32 + f32::from(u8::from(m.recording_since.is_some()));
            let mut height = PAD * 2. + rows * ROW;
            if has_headline(m, cfg) {
                height += BIG;
            }
            if shows_chart(m, cfg) {
                height += CHART + 8.;
            }
            (CARD_WIDTH, height)
        }
    }
}

/// Room around the overlay for its shadow. It is also how far the overlay stays from the screen's edge.
pub const MARGIN: f32 = 16.;

/// The overlay window: [`hud`] plus its margin.
pub fn window_size(m: &Metrics, cfg: &Hud, now: Instant) -> Size<Pixels> {
    hud_size(m, cfg, now) + size(px(2. * MARGIN), px(2. * MARGIN))
}

/// The exact size of [`hud`] for the same arguments.
pub fn hud_size(m: &Metrics, cfg: &Hud, now: Instant) -> Size<Pixels> {
    let (w, h) = unscaled_size(m, cfg, now);
    let scale = cfg.scale as f32 / 100.;
    size(px((w * scale).ceil()), px((h * scale).ceil()))
}

fn state_dot(m: &Metrics, cfg: &Hud, scale: f32) -> Div {
    let color: Rgba = if m.recording_since.is_some() { theme::ERROR } else { theme::accent(cfg.accent) };
    // Waiting is a ring, data a filled dot: state is not colour alone.
    div()
        .flex_none()
        .size(px(DOT * scale))
        .rounded_full()
        .when(m.has_data(), |d| d.bg(color))
        .when(!m.has_data(), |d| d.border_1().border_color(color))
}

pub fn hud(m: &Metrics, cfg: &Hud, now: Instant) -> Div {
    let scale = cfg.scale as f32 / 100.;
    let s = |v: f32| px(v * scale);
    let size = hud_size(m, cfg, now);
    // Glass without anything to refract: a lit top, a shaded bottom and a bright rim. It never repaints by itself.
    let mut background = theme::PANEL;
    background.a = cfg.opacity as f32 / 100.;
    let top = Rgba { r: 0.17, g: 0.19, b: 0.24, a: background.a };
    let corner = match cfg.style {
        HudStyle::Pill => size.height.as_f32() / 2.,
        HudStyle::Card => 18. * scale,
    };
    let accent = theme::accent(cfg.accent);
    let root = div()
        .w(size.width)
        .h(size.height)
        .relative()
        .bg(linear_gradient(180., linear_color_stop(top, 0.), linear_color_stop(background, 0.7)))
        .shadow(vec![BoxShadow::new(px(0.), px(2.), gpui::hsla(0., 0., 0., 0.36)).blur_radius(px(7.))])
        .font_family(theme::FONT)
        .font_features(theme::tabular())
        .text_color(theme::TEXT)
        .text_size(s(13.))
        .line_height(s(ROW))
        .whitespace_nowrap();
    let warning = || Icon::new(IconName::TriangleAlert).size(s(16.));
    let root = root.child(static_rim(corner, 0.9));
    match cfg.style {
        HudStyle::Pill => root
            .rounded_full()
            .flex()
            .items_center()
            .px(s(PAD))
            .gap(s(GAP))
            .child(state_dot(m, cfg, scale))
            .children(segments(m, cfg, now).into_iter().map(|segment| {
                let width = s(segment_width(&segment));
                let cell = div().flex_none().w(width).flex().items_center().gap(s(4.)).font_weight(FontWeight::MEDIUM);
                match segment {
                    Segment::Waiting => cell.child(t!("hud.waiting").into_owned()),
                    Segment::Inactive(text, _) => cell.child(warning()).child(t!(text).into_owned()),
                    Segment::Text(text, _) => cell.child(text),
                    Segment::Recording(text) => cell.text_color(theme::ERROR).child(text),
                }
            })),
        HudStyle::Card => {
            let headline = div().flex().items_center().gap(s(8.)).h(s(BIG)).child(state_dot(m, cfg, scale));
            let headline = if m.warning.is_some() || m.wrong_api {
                headline.child(warning()).child(t!(inactive(m).0).into_owned())
            } else if !m.has_data() {
                headline.child(t!("hud.waiting").into_owned())
            } else {
                let (value, unit) = match m.fps() {
                    Some((value, name)) => (format!("{value:.0}"), t!(name).into_owned()),
                    None => (number(m.anr_ms(), 1), "ms".into()),
                };
                headline
                    .child(
                        div()
                            .text_size(s(34.))
                            .line_height(s(BIG))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(accent)
                            .child(value),
                    )
                    .child(div().text_color(theme::MUTED).child(unit))
            };
            root.rounded(s(18.))
                .flex()
                .flex_col()
                .p(s(PAD))
                .when(has_headline(m, cfg), |d| d.child(headline))
                .children(rows(m, cfg).into_iter().map(|(label, value)| {
                    div()
                        .flex()
                        .justify_between()
                        .h(s(ROW))
                        .child(div().text_color(theme::MUTED).child(label))
                        .child(div().font_weight(FontWeight::MEDIUM).child(value))
                }))
                .when_some(m.recording_since, |d, since| {
                    let text = format!("● {} {}", t!("hud.rec"), elapsed(since, now));
                    d.child(div().h(s(ROW)).text_color(theme::ERROR).font_weight(FontWeight::SEMIBOLD).child(text))
                })
                .when(shows_chart(m, cfg), |d| {
                    d.child(div().mt(s(8.)).h(s(CHART)).w_full().child(chart(m, accent)))
                })
        }
    }
}

/// The last frame times, filled down to zero.
pub fn chart(m: &Metrics, color: Rgba) -> impl IntoElement {
    let data: Vec<(usize, f64)> = m.history.iter().map(|&v| f64::from(v)).enumerate().collect();
    let color = Hsla::from(color);
    AreaChart::new(data)
        .x(|d| d.0.to_string())
        .y(|d| d.1)
        .stroke(color)
        .fill(linear_gradient(
            180.,
            linear_color_stop(color.opacity(0.30), 0.),
            linear_color_stop(color.opacity(0.03), 1.),
        ))
        .x_axis(false)
        .grid(false)
        .appear(false)
        .interactive(false)
}
