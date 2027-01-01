//! The in-game overlay: a number, a pill or a card. The overlay page previews this same element.
//! Every size is worked out before drawing, so the window can be made exactly as big as its content.

use std::time::Instant;

use gpui::{
    AnyElement, App, BoxShadow, Context, Div, Entity, FontWeight, Hsla, IntoElement, ParentElement, Pixels, Render,
    Rgba, Size, Styled, Window, div, linear_color_stop, linear_gradient, prelude::FluentBuilder as _, px, size,
};
use gpui_component::{Icon, chart::AreaChart};
use gpui_kit_assets::IconName;
use rust_i18n::t;

use super::widgets;
use crate::{
    config::{Hud, HudStyle, Position},
    state::AppState,
    telemetry::Metrics,
    theme,
};

/// What a window over the game shows: the overlay, or a tip in its place.
pub struct HudView {
    state: Entity<AppState>,
    tip: Option<Tip>,
}

impl HudView {
    pub fn new(state: Entity<AppState>, tip: Option<Tip>, cx: &mut Context<Self>) -> Self {
        if tip.is_none() {
            cx.observe(&state, |_, _, cx| cx.notify()).detach();
        }
        HudView { state, tip }
    }
}

impl Render for HudView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let margin = div().size_full().p(px(MARGIN));
        if let Some(tip) = &self.tip {
            return margin.child(tip.draw(cx));
        }
        let state = self.state.read(cx);
        // The window lags a frame behind a number that needs more room: stay in its corner.
        corner(margin, state.config.hud.position.anchor()).child(hud(
            &state.metrics,
            &state.config.hud,
            Instant::now(),
            cx,
        ))
    }
}

/// Puts what `around` holds in the place `anchor` says.
pub(super) fn corner(around: Div, (h, v): (u8, u8)) -> Div {
    around
        .flex()
        .flex_col()
        .when(h == 0, |d| d.items_start())
        .when(h == 1, |d| d.items_center())
        .when(h == 2, |d| d.items_end())
        .when(v == 0, |d| d.justify_start())
        .when(v == 1, |d| d.justify_center())
        .when(v == 2, |d| d.justify_end())
}

fn number(value: Option<f32>, decimals: usize) -> String {
    value.map_or_else(|| "—".into(), |v| format!("{v:.decimals$}"))
}

/// `1440→2160p`: the widths do not fit.
fn resolution(m: &Metrics) -> String {
    match (m.render, m.output) {
        (Some((_, from)), Some((_, to))) => format!("{from}→{to}p"),
        _ => "—".into(),
    }
}

/// What ANR takes of each frame.
fn cost(m: &Metrics) -> String {
    m.anr_ms().map_or_else(|| "—".into(), |ms| format!("{ms:.1} ms"))
}

/// The worst moments: a locale key and the FPS.
fn low(m: &Metrics) -> (&'static str, String) {
    match m.low_1 {
        Some(low) => ("metric.low", number(Some(low), 0)),
        None => ("metric.lowest", number(m.lowest(), 0)),
    }
}

fn elapsed(since: Instant, now: Instant) -> String {
    let secs = now.saturating_duration_since(since).as_secs();
    format!("{:02}:{:02}", secs / 60, secs % 60)
}

const PAD: f32 = 14.;
const GAP: f32 = 12.;
const CARD: [f32; 2] = [264., 16.];
const CHART: f32 = 40.;

/// How wide a text is. Digits count as the widest one, so a number that changes keeps its width.
fn width(text: &str, size: f32, weight: FontWeight, cx: &App) -> f32 {
    let fonts = cx.text_system();
    let font = fonts.resolve_font(&gpui::Font { weight, ..gpui::font(theme::FONT) });
    let of = |c: char| {
        if c.is_ascii_digit() {
            0.65 * size
        } else {
            fonts.advance(font, px(size), c).map_or(0.6 * size, |advance| advance.width.as_f32())
        }
    };
    text.chars().map(of).sum::<f32>().ceil()
}

/// A number and its unit.
struct Reading {
    value: String,
    unit: String,
    /// Room for this many characters even when the number is shorter.
    room: usize,
    /// Text sizes of both.
    sizes: [f32; 2],
    weight: FontWeight,
}

impl Reading {
    fn value_width(&self, cx: &App) -> f32 {
        let missing = self.room.saturating_sub(self.value.chars().count());
        width(&format!("{}{}", "0".repeat(missing), self.value), self.sizes[0], self.weight, cx)
    }

    fn width(&self, cx: &App) -> f32 {
        self.value_width(cx) + 4. + width(&self.unit, self.sizes[1], FontWeight::SEMIBOLD, cx)
    }

    fn draw(self, color: Rgba, scale: f32, cx: &App) -> Div {
        let s = |v: f32| px(v * scale);
        let [value, unit] = self.sizes;
        div()
            .flex_none()
            .w(s(self.width(cx)))
            .flex()
            .items_baseline()
            .gap(s(4.))
            .child(
                div()
                    .w(s(self.value_width(cx)))
                    .flex()
                    .justify_end()
                    .text_size(s(value))
                    .line_height(s(value * 1.2))
                    .font_weight(self.weight)
                    .text_color(color)
                    .child(self.value),
            )
            .child(
                div()
                    .text_size(s(unit))
                    .line_height(s(value * 1.2))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme::FAINT)
                    .child(self.unit),
            )
    }
}

/// The number that matters most: the FPS, or what ANR costs when it does not know the FPS.
fn headline(m: &Metrics, cfg: &Hud, sizes: [f32; 2], alone: bool) -> Option<Reading> {
    let show_fps = cfg.style == HudStyle::Minimal || cfg.fps || (alone && !cfg.cost);
    let (value, unit) = match m.fps() {
        Some(fps) if show_fps => (format!("{fps:.0}"), "FPS"),
        _ if cfg.cost || alone => (number(m.anr_ms(), 1), "ms"),
        _ => return None,
    };
    // A card keeps its width whatever the number does.
    let room = if sizes == BIG { 0 } else { 3 };
    Some(Reading { value, unit: unit.into(), room, sizes, weight: FontWeight::BOLD })
}

/// What follows it in the pill.
fn details(m: &Metrics, cfg: &Hud) -> Vec<Reading> {
    let mut out = Vec::new();
    let mut add = |value: String, unit: String, room| {
        out.push(Reading { value, unit, room, sizes: [13., 10.], weight: FontWeight::SEMIBOLD })
    };
    if cfg.multiplier
        && let Some(k) = m.multiplier
    {
        add(format!("{k}X"), "FG".into(), 2);
    }
    let fps = cfg.fps && m.fps_real.is_some();
    if fps {
        let (name, value) = low(m);
        add(value, t!(name).into_owned(), 2);
        if let Some(cost) = m.anr_ms().filter(|_| cfg.cost) {
            add(format!("{cost:.1}"), "ms".into(), 3);
        }
    }
    // Without an FPS the resolution takes its slot.
    if cfg.resolution && !fps && m.render.is_some() {
        add(resolution(m), String::new(), 0);
    }
    out
}

/// Something to say instead of numbers.
pub struct Notice {
    pub icon: IconName,
    pub title: String,
    pub help: String,
}

impl Notice {
    fn new(icon: IconName, title: &str, help: &str) -> Notice {
        Notice { icon, title: t!(title).into_owned(), help: t!(help).into_owned() }
    }

    pub fn size(&self, cx: &App) -> (f32, f32) {
        let text = width(&self.title, 13., FontWeight::SEMIBOLD, cx) + width(&self.help, 12., FontWeight::MEDIUM, cx);
        (12. + 15. + 8. + text + 8. + 1. + 8. + 16., 36.)
    }

    pub fn draw(self, scale: f32) -> Div {
        let s = |v: f32| px(v * scale);
        div()
            .size_full()
            .flex()
            .items_center()
            .gap(s(8.))
            .pl(s(12.))
            .pr(s(16.))
            .child(Icon::new(self.icon).size(s(15.)).flex_none())
            .child(div().text_size(s(13.)).font_weight(FontWeight::SEMIBOLD).child(self.title))
            .child(div().flex_none().w(px(1.)).h(s(12.)).bg(theme::BORDER))
            .child(div().text_size(s(12.)).font_weight(FontWeight::MEDIUM).text_color(theme::MUTED).child(self.help))
    }
}

/// Why there are no numbers.
fn notice(m: &Metrics) -> Option<Notice> {
    if m.wrong_api {
        Some(Notice::new(IconName::TriangleAlert, "hud.wrong_api", "hud.wrong_api_help"))
    } else if m.warning.is_some() {
        Some(Notice::new(IconName::PowerOff, "hud.inactive", m.advice.unwrap_or("hud.see_menu")))
    } else if !m.has_data() {
        Some(Notice::new(IconName::LoaderCircle, "hud.waiting", "hud.waiting_help"))
    } else {
        None
    }
}

/// The card's cells below the chart: `(label, value)`, two in a row.
fn cells(m: &Metrics, cfg: &Hud, now: Instant) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let fps = cfg.fps && m.fps_real.is_some();
    if fps {
        let (name, value) = low(m);
        out.push((t!(name).into_owned(), value));
        if cfg.cost {
            out.push((t!("metric.cost").into_owned(), cost(m)));
        }
    }
    if cfg.resolution && m.render.is_some() {
        out.push((t!("metric.resolution").into_owned(), resolution(m)));
    }
    if let Some((load, name)) = m.load.text().filter(|_| cfg.gpu) {
        out.push((name, load));
    }
    if let Some(since) = m.recording_since {
        out.push((t!("hud.recording").into_owned(), format!("● {}", elapsed(since, now))));
    }
    out
}

/// The game's own FPS and what frame generation makes of it, beside the headline.
fn origin(m: &Metrics, cfg: &Hud) -> Option<(String, String)> {
    let k = m.multiplier.filter(|_| cfg.multiplier)?;
    let real = m.fps_real.filter(|_| cfg.fps && m.fps_shown.is_some());
    Some(match real {
        Some(real) => {
            (t!("hud.real", fps = format!("{real:.0}")).into_owned(), t!("hud.generated", k = k).into_owned())
        }
        None => (format!("{k}X"), t!("metric.multiplier").into_owned()),
    })
}

fn shows_chart(m: &Metrics, cfg: &Hud) -> bool {
    cfg.chart && m.history.len() > 1
}

fn card_head(m: &Metrics, cfg: &Hud, no_rows: bool) -> Option<Reading> {
    headline(m, cfg, BIG, no_rows && !shows_chart(m, cfg) && origin(m, cfg).is_none())
}

const BIG: [f32; 2] = [44., 11.];

/// The time of a recording, beside the numbers.
fn recording_width(size: f32, cx: &App) -> f32 {
    8. + 6. + width("00:00", size, FontWeight::SEMIBOLD, cx)
}

fn unscaled_size(m: &Metrics, cfg: &Hud, now: Instant, cx: &App) -> (f32, f32) {
    if let Some(notice) = notice(m) {
        return notice.size(cx);
    }
    let recording = m.recording_since.is_some();
    match cfg.style {
        HudStyle::Minimal => {
            let mut width = 20. + headline(m, cfg, [15., 9.], true).map_or(0., |h| h.width(cx));
            if recording {
                width += recording_width(12., cx) + 8.;
            }
            (width, 28.)
        }
        HudStyle::Pill => {
            let details = details(m, cfg);
            let head = headline(m, cfg, [20., 10.], details.is_empty() && m.recording_since.is_none());
            // The line between the two.
            let line = if head.is_some() && !details.is_empty() { 1. + GAP } else { 0. };
            let mut widths: Vec<f32> = head.iter().chain(&details).map(|reading| reading.width(cx)).collect();
            widths.extend(recording.then(|| recording_width(13., cx)));
            let gaps = widths.len().saturating_sub(1) as f32 * GAP;
            (PAD * 2. + line + gaps + widths.iter().sum::<f32>(), 36.)
        }
        HudStyle::Card => {
            let rows = cells(m, cfg, now).len().div_ceil(2);
            let head = card_head(m, cfg, rows == 0).is_some() || origin(m, cfg).is_some();
            let blocks = [(head, 46.), (shows_chart(m, cfg), CHART), (rows > 0, 1.)];
            let mut heights: Vec<f32> = blocks.into_iter().filter(|b| b.0).map(|b| b.1).collect();
            heights.extend((0..rows).map(|_| 36.));
            let gaps = heights.len().saturating_sub(1) as f32 * GAP;
            (CARD[0], 2. * CARD[1] + heights.iter().sum::<f32>() + gaps)
        }
    }
}

/// Room around the overlay for its shadow. It is also how far the overlay stays from the screen's edge.
pub const MARGIN: f32 = 16.;

/// The overlay window: [`hud`] plus its margin.
pub fn window_size(m: &Metrics, cfg: &Hud, now: Instant, cx: &App) -> Size<Pixels> {
    hud_size(m, cfg, now, cx) + size(px(2. * MARGIN), px(2. * MARGIN))
}

/// The exact size of [`hud`] for the same arguments.
pub fn hud_size(m: &Metrics, cfg: &Hud, now: Instant, cx: &App) -> Size<Pixels> {
    let (w, h) = unscaled_size(m, cfg, now, cx);
    let scale = cfg.scale as f32 / 100.;
    size(px((w * scale).ceil()), px((h * scale).ceil()))
}

/// Dark glass to read over any game. Nothing refracts, so it never repaints by itself.
fn glass(size: Size<Pixels>, radius: f32, opacity: f32) -> Div {
    let top = Rgba { r: 0.165, g: 0.173, b: 0.2, a: opacity };
    let bottom = Rgba { a: opacity, ..theme::INK };
    div()
        .flex_none()
        .w(size.width)
        .h(size.height)
        .relative()
        .rounded(px(radius))
        .bg(linear_gradient(180., linear_color_stop(top, 0.), linear_color_stop(bottom, 1.)))
        .shadow(vec![BoxShadow::new(px(0.), px(3.), gpui::hsla(0., 0., 0., 0.40)).blur_radius(px(10.))])
        // On top, so it takes no room from the content.
        .child(div().absolute().inset_0().rounded(px(radius)).border_1().border_color(theme::BORDER))
        .font_family(theme::FONT)
        .font_features(theme::tabular())
        .text_color(theme::TEXT)
        .whitespace_nowrap()
}

fn recording(since: Instant, now: Instant, size: f32, scale: f32) -> Div {
    let s = |v: f32| px(v * scale);
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(s(6.))
        .text_size(s(size))
        .font_weight(FontWeight::SEMIBOLD)
        .child(div().flex_none().size(s(8.)).rounded_full().bg(theme::TEXT))
        .child(elapsed(since, now))
}

pub fn hud(m: &Metrics, cfg: &Hud, now: Instant, cx: &App) -> Div {
    let scale = cfg.scale as f32 / 100.;
    let s = |v: f32| px(v * scale);
    let size = hud_size(m, cfg, now, cx);
    let opacity = cfg.opacity as f32 / 100.;
    let accent = theme::accent(cfg.accent);
    let half = size.height.as_f32() / 2.;
    if let Some(notice) = notice(m) {
        return glass(size, half, opacity).child(notice.draw(scale));
    }
    match cfg.style {
        HudStyle::Minimal => glass(size, half, opacity).child(
            div()
                .size_full()
                .flex()
                .items_center()
                .gap(s(8.))
                .px(s(10.))
                .children(headline(m, cfg, [15., 9.], true).map(|reading| reading.draw(accent, scale, cx)))
                .children(m.recording_since.map(|since| recording(since, now, 12., scale))),
        ),
        HudStyle::Pill => {
            let details = details(m, cfg);
            let head = headline(m, cfg, [20., 10.], details.is_empty() && m.recording_since.is_none());
            let line = head.is_some() && !details.is_empty();
            glass(size, half, opacity).child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .gap(s(GAP))
                    .px(s(PAD))
                    .children(head.map(|reading| reading.draw(accent, scale, cx)))
                    .when(line, |d| d.child(div().flex_none().w(s(1.)).h(s(16.)).bg(theme::BORDER)))
                    .children(details.into_iter().map(|reading| reading.draw(theme::TEXT, scale, cx)))
                    .children(m.recording_since.map(|since| recording(since, now, 13., scale))),
            )
        }
        HudStyle::Card => {
            let mut cells = cells(m, cfg, now).into_iter();
            let mut rows: Vec<AnyElement> = Vec::new();
            while let Some(first) = cells.next() {
                let cell = |(label, value)| figure(label, value, scale).flex_1().min_w_0();
                let second = cells.next().map_or_else(|| div().flex_1(), cell);
                rows.push(div().flex().gap(s(GAP)).child(cell(first)).child(second).into_any_element());
            }
            let head = card_head(m, cfg, rows.is_empty());
            let head = performance(head, origin(m, cfg), accent, scale, cx);
            glass(size, 24. * scale, opacity).child(
                div()
                    .size_full()
                    .p(s(CARD[1]))
                    .flex()
                    .flex_col()
                    .gap(s(GAP))
                    .children(head)
                    .when(shows_chart(m, cfg), |d| d.child(div().flex_none().h(s(CHART)).child(chart(m, accent))))
                    .when(!rows.is_empty(), |d| d.child(div().flex_none().h(s(1.)).bg(theme::LINE)))
                    .children(rows),
            )
        }
    }
}

/// A label over its value.
fn figure(label: String, value: String, scale: f32) -> Div {
    let s = |v: f32| px(v * scale);
    div()
        .flex()
        .flex_col()
        .gap(s(2.))
        .whitespace_nowrap()
        .child(small(label, scale))
        .child(div().text_size(s(16.)).line_height(s(20.)).font_weight(FontWeight::SEMIBOLD).child(value))
}

fn small(text: String, scale: f32) -> Div {
    let s = |v: f32| px(v * scale);
    div().text_size(s(11.)).line_height(s(14.)).font_weight(FontWeight::MEDIUM).text_color(theme::MUTED).child(text)
}

/// The headline of a card, big, with `beside` at the other end.
fn performance(
    headline: Option<Reading>,
    beside: Option<(String, String)>,
    accent: Rgba,
    scale: f32,
    cx: &App,
) -> Option<Div> {
    let s = |v: f32| px(v * scale);
    if headline.is_none() && beside.is_none() {
        return None;
    }
    let beside = beside.map(|(top, bottom)| {
        div()
            .flex_none()
            .pb(s(6.))
            .flex()
            .flex_col()
            .items_end()
            .child(div().text_size(s(13.)).line_height(s(16.)).font_weight(FontWeight::SEMIBOLD).child(top))
            .child(small(bottom, scale))
    });
    let headline = headline.map_or_else(div, |reading| reading.draw(accent, scale, cx));
    Some(div().flex_none().h(s(46.)).flex().items_end().justify_between().child(headline).children(beside))
}

/// The same numbers inside the menu, whatever the overlay shows: headline, chart and the three that explain it.
pub(super) fn live(m: &Metrics, accent: Rgba, cx: &App) -> Div {
    let all = Hud::default();
    let (low_name, low_value) = low(m);
    let figures = [
        (t!(low_name).into_owned(), low_value),
        (t!("metric.cost").into_owned(), cost(m)),
        (t!("metric.resolution").into_owned(), resolution(m)),
    ];
    let unit = match m.fps_real.zip(m.multiplier).filter(|_| m.fps_shown.is_some()) {
        Some((real, k)) => format!("FPS · {real:.0} × {k}X"),
        None if m.fps().is_some() => "FPS".into(),
        None => "ms".into(),
    };
    let headline = headline(m, &all, BIG, false).map(|reading| Reading { unit, ..reading });
    widgets::surface(20.)
        .flex_none()
        .p(px(14.))
        .flex()
        .flex_col()
        .gap(px(10.))
        .font_features(theme::tabular())
        .children(performance(headline, m.load.text(), accent, 1., cx))
        .when(m.history.len() > 1, |d| d.child(div().flex_none().h(px(44.)).child(chart(m, accent))))
        .child(
            div()
                .flex()
                .gap(px(10.))
                .children(figures.into_iter().map(|(label, value)| figure(label, value, 1.).flex_1().min_w_0())),
        )
}

/// The last frame times, filled down to zero.
fn chart(m: &Metrics, color: Rgba) -> impl IntoElement {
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

/// Something said for a few seconds, away from the numbers.
#[derive(Clone, Debug, PartialEq)]
pub enum Tip {
    /// Which keys there are: the menu's and the overlay's.
    Keys { menu: String, overlay: String },
    /// A recording began, and the key that ends it.
    Recording(String),
    /// Options changed that the game only reads when it starts.
    Saved,
    /// The window closed, the app did not. Without a tray there is another way back.
    Closed { tray: bool },
}

impl Tip {
    fn notice(&self) -> Option<Notice> {
        Some(match self {
            Tip::Recording(key) => Notice {
                icon: IconName::CircleDot,
                title: t!("hud.recording").into_owned(),
                help: t!("hud.stop", key = key).into_owned(),
            },
            Tip::Saved => Notice::new(IconName::Check, "hud.saved", "hud.saved_help"),
            Tip::Keys { .. } | Tip::Closed { .. } => return None,
        })
    }

    /// The keys and what each does.
    fn keys(&self) -> Vec<(String, String)> {
        let Tip::Keys { menu, overlay } = self else { return Vec::new() };
        [(menu, "hud.menu"), (overlay, "hud.hide")]
            .into_iter()
            .filter(|(key, _)| !key.is_empty())
            .map(|(key, what)| (key.replace('+', " "), t!(what).into_owned()))
            .collect()
    }

    /// Its window, with the margin.
    pub fn window_size(&self, cx: &App) -> Size<Pixels> {
        let (w, h) = match self {
            Tip::Closed { tray } => (372., if *tray { 64. } else { 82. }),
            Tip::Keys { .. } => {
                let one = |(key, what): &(String, String)| {
                    let cap = 12. + width(key, 10., FontWeight::BOLD, cx);
                    cap + 5. + width(what, 11., FontWeight::MEDIUM, cx) + 4.
                };
                let keys = self.keys();
                (12. + keys.iter().map(one).sum::<f32>() + keys.len().saturating_sub(1) as f32 * 6., 28.)
            }
            _ => self.notice().map_or((0., 0.), |notice| notice.size(cx)),
        };
        size(px(w + 2. * MARGIN), px(h + 2. * MARGIN))
    }

    /// Where it goes: out of the overlay's way.
    pub fn position(&self, overlay: Position) -> Position {
        match self {
            Tip::Closed { .. } => Position::BottomRight,
            _ if overlay == Position::BottomLeft => Position::BottomRight,
            _ => Position::BottomLeft,
        }
    }

    pub fn draw(&self, cx: &App) -> Div {
        let window = self.window_size(cx);
        let size = size(window.width - px(2. * MARGIN), window.height - px(2. * MARGIN));
        if let Some(notice) = self.notice() {
            return glass(size, 18., 0.85).child(notice.draw(1.));
        }
        if let Tip::Closed { tray } = self {
            let notice = t!(if *tray { "tray.notice" } else { "tray.none" }).into_owned();
            let mark = widgets::bright(10.).flex_none().size(px(36.)).flex().items_center().justify_center();
            return glass(size, 18., 0.94).child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .p(px(14.))
                    .child(mark.child(super::mark(px(22.), theme::INK)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(widgets::label(t!("app.name").into_owned()).text_size(px(13.)))
                            .child(widgets::caption(notice).text_size(px(12.)).whitespace_normal()),
                    ),
            );
        }
        glass(size, 14., 0.85).child(div().size_full().flex().items_center().gap(px(6.)).px(px(6.)).children(
            self.keys().into_iter().map(|(key, what)| {
                div().flex_none().flex().items_center().gap(px(5.)).pr(px(4.)).child(widgets::key_cap(key)).child(
                    div().text_size(px(11.)).font_weight(FontWeight::MEDIUM).text_color(theme::MUTED).child(what),
                )
            }),
        ))
    }
}
