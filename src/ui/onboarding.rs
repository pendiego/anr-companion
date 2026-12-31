//! The first-run tour of the desktop window: four animated steps, then the menu.
//! Each scene is a function of the seconds since its step appeared, so it always ends at rest.

use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Bounds, Context, Corners, Div, FontWeight, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement, PathBuilder, Pixels, Point, SpringConfig, SpringState, StatefulInteractiveElement as _, Styled,
    StyledImage as _, Window, canvas, div, linear_color_stop, linear_gradient, point, prelude::FluentBuilder as _, px,
    size,
};
use gpui_component::Icon;
use gpui_kit_assets::IconName;
use rust_i18n::t;

use super::{
    Menu, Page, hud,
    material::{self, Motion, Toggle},
    overlay, widgets,
};
use crate::{config::Hud, hotkeys, telemetry::Metrics, theme};

const STEPS: usize = 4;
const LAST: usize = STEPS - 1;
/// How long the old step takes to fade before the next one comes in.
const LEAVE: f32 = 0.11;
/// By then every scene is at rest.
const REST: f32 = 5.;

/// Frames in the strip. The game draws the first, the middle and the last; the others are generated.
const FRAMES: usize = 9;
/// Seconds from a new multiplier to the playback, and how long the playback takes.
const SPREAD: f32 = 0.7;
const PLAYBACK: f32 = 1.5;
/// When the strip goes from the game's own frames to 4X by itself.
const GENERATE: f32 = 2.2;
/// When the overlay's key is pressed by itself, and for how long.
const PRESS: f32 = 0.9;
const HELD: f32 = 0.16;

/// What the user did in the current step, and what is still moving because of it.
struct Play {
    /// Frames shown for each one the game draws, once picked by the user.
    multiplier: Option<(usize, Instant)>,
    frames: [Motion; FRAMES],
    lit: [Motion; FRAMES],
    fps: Motion,
    /// The overlay, once the user pressed its key.
    hud_on: Option<(bool, Instant)>,
    hud: Motion,
    key: Motion,
}

impl Default for Play {
    fn default() -> Self {
        Play {
            multiplier: None,
            frames: Default::default(),
            lit: Default::default(),
            fps: Motion::at_rest(60.),
            hud_on: None,
            hud: Motion::default(),
            key: Motion::default(),
        }
    }
}

pub(super) struct Onboarding {
    step: usize,
    /// When `step` appeared; `None` until its first frame.
    since: Option<Instant>,
    /// The step to show once the current one has faded.
    next: Option<(usize, Instant)>,
    back: bool,
    closing: bool,
    open: Motion,
    dots: [Motion; STEPS],
    play: Play,
    metrics: Metrics,
}

impl Onboarding {
    pub fn new() -> Onboarding {
        Onboarding {
            step: 0,
            since: None,
            next: None,
            back: false,
            closing: false,
            open: Motion::default(),
            dots: Default::default(),
            play: Play::default(),
            metrics: overlay::sample(),
        }
    }

    /// Whether the overlay shows in the last step, `t` seconds in.
    fn hud_on(&self, t: f32) -> bool {
        self.play.hud_on.map_or(t > PRESS + HELD / 2., |(on, _)| on)
    }
}

fn now(cx: &App) -> Instant {
    cx.background_executor().now()
}

/// Seconds since `since`; long past everything when motion is off.
fn seconds(since: Instant, cx: &App) -> f32 {
    if cx.reduce_motion() { 100. } else { now(cx).saturating_duration_since(since).as_secs_f32() }
}

/// Where a spring is `t` seconds after leaving 0 for 1.
fn pop(t: f32, response: f32, damping: f32) -> f32 {
    let frequency = std::f32::consts::TAU / response;
    let config = SpringConfig::new(frequency * frequency, 2. * damping * frequency, 1.);
    config.step(SpringState::default(), 1., t.max(0.)).position
}

/// From 0 to 1 between `from` and `from + length` seconds, slowing down at both ends.
fn ramp(t: f32, from: f32, length: f32) -> f32 {
    let x = ((t - from) / length).clamp(0., 1.);
    x * x * (3. - 2. * x)
}

/// Comes up into its place `delay` seconds into the step.
fn rise(t: f32, delay: f32) -> Div {
    let at = pop(t - delay, 0.42, 0.86);
    div().relative().top(px(18. * (1. - at))).opacity(at.clamp(0., 1.))
}

fn ring(center: Point<Pixels>, radius: f32, width: f32, alpha: f32, window: &mut Window) {
    let bounds = Bounds::centered_at(center, size(px(2. * radius), px(2. * radius)));
    let line = gpui::fill(bounds, gpui::transparent_black())
        .corner_radii(Corners::all(px(radius)))
        .border_widths(px(width))
        .border_color(gpui::hsla(0., 0., 1., alpha));
    window.paint_quad(line);
}

/// The two pieces of the Impulso mark, as in `assets/impulso.svg`.
const SLASH: &[(f32, f32)] = &[(16., 224.), (112., 32.), (168., 32.), (72., 224.)];
const WEDGE: &[(f32, f32)] = &[(168., 88.), (236., 224.), (108., 224.), (132., 176.), (156., 176.), (144., 152.)];

/// The mark assembles: each piece slides in along its own slope, with trailing copies like generated frames
/// between two real ones. The impact sends out two rings.
fn mark(t: f32, side: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let scale = side / 256.;
            let center = bounds.center();
            for delay in [0.42, 0.60] {
                let x = ((t - delay) / 1.1).clamp(0., 1.);
                let spread = 1. - (1. - x).powi(3);
                let alpha = 0.30 * (1. - x) * (x * 12.).min(1.);
                if alpha > 0. {
                    ring(center, side * (0.42 + 0.52 * spread), 1.5, alpha, window);
                }
            }
            for (points, slope) in [(SLASH, (-0.447, 0.894)), (WEDGE, (0.447, 0.894))] {
                for copy in (0..6).rev() {
                    let at = pop(t - 0.22 - copy as f32 * 0.035, 0.60, 0.74);
                    let away = side * 0.95 * (1. - at);
                    let alpha = if copy == 0 {
                        ((t - 0.22) * 9.).clamp(0., 1.)
                    } else {
                        // They fade into the real piece as they reach it.
                        0.34 * (1. - copy as f32 / 6.) * (away.abs() / 24.).min(1.) * (at * 6.).clamp(0., 1.)
                    };
                    if alpha <= 0. {
                        continue;
                    }
                    let mut path = PathBuilder::fill();
                    let place = |(x, y): (f32, f32)| {
                        center + point(px((x - 126.) * scale + slope.0 * away), px((y - 128.) * scale + slope.1 * away))
                    };
                    path.add_polygon(&points.iter().map(|&p| place(p)).collect::<Vec<_>>(), true);
                    if let Ok(path) = path.build() {
                        window.paint_path(path, gpui::hsla(0., 0., 1., alpha));
                    }
                }
            }
        },
    )
    .size_full()
}

/// One frame of the strip: the camera pans, so the sun is a little further in each.
fn shot(index: usize) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            // The picture is 1600 × 540 and its sun is at 34% of the width.
            let height = 200.;
            let picture = size(px(height * 1600. / 540.), px(height));
            let sun = 72. - 9. * index as f32;
            let origin = bounds.origin + point(px(sun) - picture.width * 0.338, (bounds.size.height - picture.height) / 2.);
            let corners = Corners::all(px(10.));
            let _ = window.paint_image(bounds, Bounds { origin, size: picture }, corners, overlay::horizon(), 0, false);
            material::rim(bounds, 10., 0.8, window);
        },
    )
    .size_full()
}

/// A ring that fills up clockwise from the top.
fn progress(amount: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            const PARTS: usize = 72;
            let radius = bounds.size.width.as_f32() / 2. - 2.;
            ring(bounds.center(), radius + 1.5, 3., 0.16, window);
            let parts = (PARTS as f32 * amount).round() as usize;
            if parts == 0 {
                return;
            }
            let at = |part: usize| {
                let angle = std::f32::consts::TAU * part as f32 / PARTS as f32;
                bounds.center() + point(px(radius * angle.sin()), px(-radius * angle.cos()))
            };
            let mut path = PathBuilder::stroke(px(3.));
            path.move_to(at(0));
            (1..=parts).for_each(|part| path.line_to(at(part)));
            if let Ok(path) = path.build() {
                window.paint_path(path, theme::TEXT);
            }
        },
    )
    .absolute()
    .inset_0()
}

impl Menu {
    /// Shows the tour again.
    pub fn start_onboarding(&mut self, cx: &mut Context<Self>) {
        self.onboarding = Some(Onboarding::new());
        self.ready = false;
        self.open.take();
        cx.notify();
    }

    /// Goes one step on or back. On from the last one is the menu.
    fn turn(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let now = now(cx);
        let Some(tour) = self.onboarding.as_mut().filter(|tour| !tour.closing) else { return };
        let from = tour.next.map_or(tour.step, |(step, _)| step);
        if on && from == LAST {
            return self.finish_onboarding(window, cx);
        }
        let to = if on { from + 1 } else { from.saturating_sub(1) };
        if to == from {
            return;
        }
        tour.back = !on;
        tour.next = Some((to, tour.next.map_or(now, |(_, since)| since)));
        if to == 0 || to == LAST {
            // The button that had the focus may be gone in that step.
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    /// Never shows it by itself again. The glass deflates, then the menu opens in its place.
    pub fn finish_onboarding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tour) = self.onboarding.as_mut().filter(|tour| !tour.closing) else { return };
        tour.closing = true;
        self.focus.focus(window, cx);
        self.state.update(cx, |state, cx| {
            state.config.onboarded = true;
            state.save_config();
            cx.notify();
        });
        let wait = if cx.reduce_motion() { Duration::ZERO } else { material::CLOSE };
        cx.spawn(async move |menu, cx| {
            cx.background_executor().timer(wait).await;
            let _ = menu.update(cx, |menu, cx| {
                menu.onboarding = None;
                menu.ready = true;
                menu.go(Page::Games, cx);
            });
        })
        .detach();
        cx.notify();
    }

    /// Presses the overlay's key in the last step.
    fn try_hud(&mut self, cx: &mut Context<Self>) {
        let now = now(cx);
        let Some(tour) = &mut self.onboarding else { return };
        let on = tour.since.is_some_and(|since| tour.hud_on(seconds(since, cx)));
        tour.play.hud_on = Some((!on, now));
        cx.notify();
    }

    pub(super) fn onboarding_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let step = self.onboarding.as_ref().map_or(0, |tour| tour.step);
        if event.is_held {
            return;
        }
        let stroke = &event.keystroke;
        let modifiers = stroke.modifiers;
        let chord = hotkeys::chord(modifiers.control, modifiers.alt, modifiers.shift, &stroke.key);
        if step == LAST && chord.is_some_and(|chord| chord == self.state.read(cx).config.shortcuts.toggle_hud) {
            self.try_hud(cx);
        } else if !modifiers.modified() {
            match stroke.key.as_str() {
                "escape" => self.finish_onboarding(window, cx),
                // Holding on to the last step: leaving takes the button or Enter.
                "right" if step < LAST => self.turn(true, window, cx),
                "left" => self.turn(false, window, cx),
                // A focused button handles its own Enter.
                "enter" if self.focus.is_focused(window) => self.turn(true, window, cx),
                _ => return,
            }
        } else {
            return;
        }
        cx.stop_propagation();
    }

    fn welcome_scene(&self, t: f32) -> AnyElement {
        div().size_full().flex().items_center().justify_center().child(div().size(px(176.)).child(mark(t, 176.)))
            .into_any_element()
    }

    fn frames_scene(&mut self, tour: &mut Onboarding, t: f32, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        const WIDTH: f32 = 74.;
        const STRIDE: f32 = 82.;
        const HEIGHT: f32 = 142.;
        let play = &mut tour.play;
        let (multiplier, since) = match play.multiplier {
            Some((multiplier, at)) => (multiplier, seconds(at, cx)),
            // By itself: the game's frames alone, then with the generated ones.
            None if t < GENERATE => (1, t),
            None => (4, t - GENERATE),
        };
        if since < SPREAD + PLAYBACK + 0.2 {
            window.request_animation_frame();
        }
        let step = 4 / multiplier;
        // The frame on screen during the playback: with fewer of them, each stays longer.
        let playing = (since - SPREAD) / PLAYBACK;
        let current = (0. ..1.).contains(&playing).then(|| (playing * FRAMES as f32) as usize / step * step);
        let mut strip: Vec<(bool, AnyElement)> = (0..FRAMES)
            .map(|i| {
                let real = i % 4 == 0;
                let from = i / 4 * 4;
                let shown = i % step == 0 && (real || since > 0.05 * (i - from) as f32);
                // Real frames come in with the step, generated ones slide out from behind the one before them.
                let at = if real {
                    pop(t - 0.10 - 0.02 * i as f32, 0.50, 0.80)
                } else {
                    play.frames[i].to(if shown { 1. } else { 0. }, 0.46, 0.78, window, cx)
                };
                let lit = play.lit[i].to(if current == Some(i) { 1. } else { 0. }, 0.12, 0.9, window, cx);
                let x = if real { i as f32 } else { from as f32 + (i - from) as f32 * at };
                let inset = if real { 0. } else { 7. };
                let rest = if current.is_some() { 0.45 } else { 1. };
                let opacity = (at * 1.6).clamp(0., 1.) * (rest + (1. - rest) * lit.clamp(0., 1.));
                let top = 12. - 8. * lit + if real { 26. * (1. - at) } else { 0. };
                let card = div()
                    .absolute()
                    .left(px(x * STRIDE))
                    .top(px(top))
                    .w(px(WIDTH))
                    .flex()
                    .flex_col()
                    .items_center()
                    .opacity(opacity)
                    .child(div().w_full().h(px(HEIGHT)).py(px(inset)).child(shot(i)))
                    .child(dot(real).mt(px(10.)));
                (real, card.into_any_element())
            })
            .collect();
        // The game's frames cover the ones that come out from behind them.
        strip.sort_by_key(|(real, _)| *real);
        let fps = play.fps.to(60. * multiplier as f32, 0.60, 1., window, cx);

        let menu = cx.entity().downgrade();
        let picker = widgets::segmented(
            "onboarding-frames",
            &[(1, t!("onboarding.without").into_owned().into()), (2, "2X".into()), (4, "4X".into())],
            multiplier,
            move |multiplier, _, cx| {
                let _ = menu.update(cx, |menu, cx| {
                    let now = now(cx);
                    if let Some(tour) = &mut menu.onboarding {
                        tour.play.multiplier = Some((multiplier, now));
                    }
                    cx.notify();
                });
            },
            (&self.liquid("onboarding-frames"), &self.scene),
            cx,
        );
        let legend = |real: bool, label: &str| {
            div().flex().items_center().gap(px(8.)).child(dot(real)).child(widgets::caption(t!(label).into_owned()))
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(20.))
            .child(
                div()
                    .relative()
                    .flex_none()
                    .w(px(STRIDE * (FRAMES - 1) as f32 + WIDTH))
                    .h(px(HEIGHT + 34.))
                    .children(strip.into_iter().map(|(_, card)| card)),
            )
            .child(
                rise(t, 0.30)
                    .w(px(STRIDE * (FRAMES - 1) as f32 + WIDTH))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .w(px(180.))
                            .flex()
                            .items_baseline()
                            .gap(px(8.))
                            .child(
                                div()
                                    .text_size(px(34.))
                                    .line_height(px(40.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .font_features(theme::tabular())
                                    .child(format!("{fps:.0}")),
                            )
                            .child(widgets::caption(t!("onboarding.sample").into_owned())),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(20.))
                            .child(legend(true, "onboarding.real"))
                            .child(legend(false, "onboarding.generated")),
                    )
                    .child(picker),
            )
            .into_any_element()
    }

    fn games_scene(&mut self, t: f32, cx: &mut Context<Self>) -> AnyElement {
        let games = &self.state.read(cx).games;
        let found = games.len();
        let names: Vec<String> = games.iter().take(3).map(|game| game.name.clone()).collect();
        let liquid = self.liquid("onboarding-game");
        // The drop starts at the last game and flows up to the first.
        let chosen = if t < 0.75 { names.len().saturating_sub(1) } else { 0 };
        let rows = (0..3).map(|i| {
            let row = div().relative().h(px(36.)).px(px(12.)).flex().items_center();
            match names.get(i) {
                Some(name) => row
                    .when(i == chosen, |row| row.child(liquid.mark()))
                    .child(div().relative().min_w_0().truncate().text_size(px(13.)).child(name.clone())),
                // Still looking, or nothing there: a placeholder.
                None => row.child(div().h(px(8.)).w(px([132., 96., 116.][i])).rounded_full().bg(theme::HOVER)),
            }
        });
        let list = div()
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(liquid.body("onboarding-game", &self.scene, 12.))
            .children(rows);

        let filled = ramp(t, 1.35, 0.95);
        let installed = pop(t - 2.30, 0.36, 0.62);
        let icon = |name: IconName, side: f32, opacity: f32| {
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .opacity(opacity.clamp(0., 1.))
                .child(Icon::new(name).size(px(side)))
        };
        let install = div()
            .relative()
            .size(px(84.))
            .child(progress(filled))
            .child(icon(IconName::Download, 28., 1. - (t - 2.25) * 8.))
            .child(icon(IconName::Check, 34. * installed.max(0.1), (t - 2.30) * 8.));

        let ready = pop(t - 2.95, 0.38, 0.60);
        let play = div()
            .relative()
            .size(px(84.))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let center = bounds.center();
                        ring(center, 41., 1., 0.20, window);
                        let x = ((t - 3.05) / 0.9).clamp(0., 1.);
                        if x > 0. && x < 1. {
                            ring(center, 42. + 26. * (1. - (1. - x).powi(3)), 1.5, 0.35 * (1. - x), window);
                        }
                        let side = px(84. * (0.6 + 0.4 * ready));
                        let bounds = Bounds::centered_at(center, size(side, side));
                        let milk = |alpha: f32| gpui::hsla(0., 0., 1., alpha * ready.clamp(0., 1.));
                        let sheen =
                            linear_gradient(180., linear_color_stop(milk(0.94), 0.), linear_color_stop(milk(0.76), 1.));
                        window.paint_quad(gpui::fill(bounds, sheen).corner_radii(Corners::all(side / 2.)));
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(icon(IconName::Play, 30., 1. - ready))
            .child(icon(IconName::Play, 30., ready).text_color(theme::INK));

        let tile = |delay: f32, scene: AnyElement, title: &str, help: String| {
            rise(t, delay).flex_1().min_w_0().child(
                widgets::card()
                    .h(px(224.))
                    .child(div().flex_1().w_full().flex().items_center().justify_center().child(scene))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(t!(title).into_owned()))
                    .child(widgets::caption(help).truncate()),
            )
        };
        let line = |from: f32| {
            // Level with the circles, above the tiles' text.
            div().flex_none().w(px(28.)).pb(px(42.)).child(div().h(px(2.)).w(px(28. * ramp(t, from, 0.3))).bg(theme::MUTED))
        };
        let help = match found {
            0 => t!("onboarding.pick_help").into_owned(),
            1 => t!("onboarding.found_one").into_owned(),
            count => t!("onboarding.found", count = count).into_owned(),
        };
        div()
            .size_full()
            .flex()
            .items_center()
            .child(tile(0.08, list.into_any_element(), "onboarding.pick", help))
            .child(line(1.05))
            .child(tile(
                0.16,
                install.into_any_element(),
                "onboarding.install",
                t!("onboarding.install_help").into_owned(),
            ))
            .child(line(2.60))
            .child(tile(0.24, play.into_any_element(), "onboarding.play", t!("onboarding.play_help").into_owned()))
            .into_any_element()
    }

    fn overlay_scene(&mut self, tour: &mut Onboarding, t: f32, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let config = &self.state.read(cx).config;
        // Always the pill in its usual corner: a big card would cover the key.
        let look = Hud { accent: config.hud.accent, opacity: config.hud.opacity, ..Hud::default() };
        let key = shown(&config.shortcuts.toggle_hud);
        let on = tour.hud_on(t);
        let since = tour.play.hud_on.map_or(t - PRESS, |(_, at)| seconds(at, cx));
        let held = (0. ..HELD).contains(&since);
        if held {
            window.request_animation_frame();
        }
        let visible = tour.play.hud.to(if on { 1. } else { 0. }, 0.42, 0.70, window, cx);
        let down = tour.play.key.to(if held { 1. } else { 0. }, 0.16, 0.80, window, cx);
        let label = t!("action.toggle_hud").into_owned();
        let cap = div()
            .relative()
            .h(px(70.))
            // The key's body stays while its top goes down.
            .child(div().absolute().left_0().right_0().bottom_0().h(px(60.)).rounded(px(16.)).bg(theme::INK))
            .child(
                div()
                    .relative()
                    .top(px(6. * down))
                    .rounded(px(16.))
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(gpui::rgb(0x4a5060), 0.),
                        linear_color_stop(gpui::rgb(0x2a2e3a), 1.),
                    ))
                    .child(material::static_rim(16., 0.9))
                    .child(
                        widgets::ghost("onboarding-key", false, cx)
                            .h(px(62.))
                            .min_w(px(84.))
                            .px(px(22.))
                            .rounded(px(16.))
                            .accessibility_label(format!("{label}: {key}"))
                            .child(div().text_size(px(22.)).font_weight(FontWeight::SEMIBOLD).child(key))
                            .on_click(cx.listener(|menu, _, _, cx| menu.try_hud(cx))),
                    ),
            );
        rise(t, 0.05)
            .size_full()
            // The overlay slides in from beyond the picture.
            .overflow_hidden()
            .child(
                gpui::img(overlay::horizon())
                    .absolute()
                    .inset_0()
                    .size_full()
                    .rounded(px(18.))
                    .object_fit(gpui::ObjectFit::Cover),
            )
            .child(material::static_rim(18., 0.6))
            .child(
                div()
                    .absolute()
                    .right(px(hud::MARGIN))
                    .top(px(hud::MARGIN - 64. * (1. - visible)))
                    .opacity(visible.clamp(0., 1.))
                    .child(hud::hud(&tour.metrics, &look, now(cx))),
            )
            .child(
                div().absolute().inset_0().flex().flex_col().items_center().justify_center().gap(px(14.)).child(cap).child(
                    widgets::caption(label)
                        .text_color(theme::TEXT)
                        .bg(theme::PANEL)
                        .rounded_full()
                        .px(px(12.))
                        .py(px(4.)),
                ),
            )
            .into_any_element()
    }

    pub(super) fn onboarding_view(
        &mut self,
        mut tour: Onboarding,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Onboarding, AnyElement) {
        let open = match tour.closing {
            true => tour.open.to(0., 0.16, 1., window, cx),
            false => tour.open.to(1., 0.48, 0.74, window, cx),
        };
        let mut leaving = 0.;
        if let Some((step, since)) = tour.next {
            leaving = (seconds(since, cx) / LEAVE).min(1.);
            if leaving == 1. {
                leaving = 0.;
                (tour.step, tour.next, tour.since) = (step, None, None);
                tour.play = Play::default();
            }
            window.request_animation_frame();
        }
        let t = seconds(*tour.since.get_or_insert_with(|| now(cx)), cx);
        if t < REST {
            window.request_animation_frame();
        }

        let step = tour.step;
        let scene = match step {
            0 => self.welcome_scene(t),
            1 => self.frames_scene(&mut tour, t, window, cx),
            2 => self.games_scene(t, cx),
            _ => self.overlay_scene(&mut tour, t, window, cx),
        };
        let shortcuts = &self.state.read(cx).config.shortcuts;
        let (title, body) = match step {
            0 => (t!("onboarding.welcome"), t!("onboarding.welcome_body")),
            1 => (t!("onboarding.frames"), t!("onboarding.frames_body")),
            2 => (t!("onboarding.games"), t!("onboarding.games_body")),
            _ => {
                let (toggle, menu) = (shown(&shortcuts.toggle_hud), shown(&shortcuts.open_menu));
                (t!("onboarding.overlay"), t!("onboarding.overlay_body", toggle = toggle, menu = menu))
            }
        };
        // The mark assembles first; the words follow it.
        let words = if step == 0 { 0.55 } else { 0.04 };
        let side = if tour.back { -1. } else { 1. };
        let arriving = 1. - pop(t, 0.40, 0.90);
        let content = div()
            .relative()
            .left(px(side * (30. * arriving * f32::from(u8::from(step > 0 || tour.back)) - 22. * leaving)))
            .opacity(1. - leaving)
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .child(div().flex_1().min_h_0().w_full().child(scene))
            .child(rise(t, words).mt(px(20.)).child(widgets::title(title.into_owned()).text_center()))
            .child(
                rise(t, words + 0.07)
                    .mt(px(6.))
                    .max_w(px(620.))
                    .text_center()
                    .line_height(px(22.))
                    .text_color(theme::MUTED)
                    .child(body.into_owned()),
            )
            .when(step == 0, |d| d.child(rise(t, words + 0.16).mt(px(20.)).child(self.language_picker(cx))))
            // Asked once, off until the user says otherwise.
            .when(step == LAST, |d| {
                let state = self.state.clone();
                let on = state.read(cx).config.send_errors;
                let toggle = Toggle::new("tour-send-errors", on, t!("preferences.send_errors").into_owned(), {
                    move |on, _, cx| {
                        state.update(cx, |state, cx| {
                            state.set_send_errors(on);
                            cx.notify();
                        })
                    }
                });
                let what = widgets::plate("tour-explain-reports", false, 36., cx, |button| {
                    button
                        .label(t!("preferences.reports_what").into_owned())
                        .on_click(|_, window, cx| Self::explain_reports(window, cx))
                });
                let choice = rise(t, words + 0.16).mt(px(12.)).flex().items_center().gap(px(12.));
                d.child(choice.child(toggle.labelled()).child(what)).child(
                    rise(t, words + 0.2)
                        .mt(px(4.))
                        .max_w(px(620.))
                        .text_center()
                        .text_size(px(13.))
                        .text_color(theme::MUTED)
                        .child(t!("preferences.send_errors_help").into_owned()),
                )
            });

        let target = tour.next.map_or(step, |(step, _)| step);
        let dots = div()
            .id("onboarding-steps")
            .role(gpui::Role::ProgressIndicator)
            .aria_label(t!("onboarding.step", step = target + 1, steps = STEPS).into_owned())
            .flex()
            .items_center()
            .gap(px(8.))
            .children((0..STEPS).map(|i| {
                let at = tour.dots[i].to(if i == target { 1. } else { 0. }, 0.36, 0.72, window, cx);
                div()
                    .h(px(8.))
                    .w(px(8. + 18. * at))
                    .rounded_full()
                    .bg(gpui::hsla(0., 0., 1., 0.24 + 0.76 * at.clamp(0., 1.)))
            }));
        let next = if target == LAST { "onboarding.start" } else { "onboarding.next" };
        let footer = div()
            .flex_none()
            .mt(px(24.))
            .flex()
            .items_center()
            // Equal sides keep the dots in the middle.
            .child(div().flex_1().flex().when(target != LAST, |d| {
                d.child(
                    widgets::ghost("onboarding-skip", false, cx)
                        .h(px(40.))
                        .px(px(16.))
                        .rounded(px(20.))
                        .label(t!("onboarding.skip").into_owned())
                        .on_click(cx.listener(|menu, _, window, cx| menu.finish_onboarding(window, cx))),
                )
            }))
            .child(dots)
            .child(
                div()
                    .flex_1()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .when(target > 0, |d| {
                        d.child(
                            widgets::ghost("onboarding-back", false, cx)
                                .h(px(40.))
                                .px(px(16.))
                                .rounded(px(20.))
                                .label(t!("onboarding.back").into_owned())
                                .on_click(cx.listener(|menu, _, window, cx| menu.turn(false, window, cx))),
                        )
                    })
                    .child(widgets::plate("onboarding-next", true, 40., cx, |button| {
                        button
                            .min_w(px(112.))
                            .label(t!(next).into_owned())
                            .on_click(cx.listener(|menu, _, window, cx| menu.turn(true, window, cx)))
                    })),
            );

        let view = div()
            .flex_1()
            .min_h_0()
            .flex()
            .items_center()
            .justify_center()
            .px(px(20.))
            .pb(px(20.))
            .child(
                div()
                    .relative()
                    .w_full()
                    .max_w(px(840.))
                    .h_full()
                    .max_h(px(580.))
                    .child(material::pane("onboarding", &self.scene, 28., material::PANEL, open))
                    .child(
                        div()
                            .relative()
                            .size_full()
                            .p(px(28.))
                            .flex()
                            .flex_col()
                            .opacity(((open - 0.35) / 0.55).clamp(0., 1.))
                            .child(content)
                            .child(footer),
                    ),
            );
        (tour, view.into_any_element())
    }
}

/// Filled for the game's own frames, a ring for generated ones: not told apart by colour alone.
fn dot(real: bool) -> Div {
    div()
        .flex_none()
        .size(px(7.))
        .rounded_full()
        .when(real, |d| d.bg(theme::TEXT))
        .when(!real, |d| d.border_1().border_color(theme::TEXT))
}

/// A shortcut as text, `Ctrl + F11`.
fn shown(chord: &str) -> String {
    if chord.is_empty() { t!("shortcuts.none").into_owned() } else { chord.replace('+', " + ") }
}
