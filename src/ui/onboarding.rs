//! The first-run tour of the desktop window: four animated steps, then the menu.
//! Each scene is a function of the seconds since its step appeared, so it always ends at rest.

use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Bounds, Context, Corners, Div, FontWeight, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement, PathBuilder, Pixels, Point, SpringConfig, SpringState, StatefulInteractiveElement as _, Styled,
    StyledImage as _, Window, canvas, div, point, prelude::FluentBuilder as _, px, size,
};
use gpui_component::Icon;
use gpui_kit_assets::IconName;
use rust_i18n::t;

use super::{
    Menu, Page, SLASH, WEDGE, hud, library,
    material::{self, Motion, Plate},
    overlay,
    widgets::{self, Labelled as _},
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
/// When the generated ones come out, when the playback starts, and how long it takes.
const GENERATE: f32 = 0.9;
const PLAY: f32 = 1.9;
const PLAYBACK: f32 = 1.5;
/// When the overlay's key is pressed by itself, and for how long.
const PRESS: f32 = 0.9;
const HELD: f32 = 0.16;

/// What the user did in the last step, and what is still moving because of it.
#[derive(Default)]
struct Play {
    /// The overlay, once the user pressed its key.
    hud_on: Option<(bool, Instant)>,
    hud: Motion,
    key: Motion,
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

    /// The library's covers: one comes forward, the others from behind it.
    fn welcome_scene(&self, t: f32, fit: f32) -> AnyElement {
        const SIDE: [f32; 2] = [150., 200.];
        let picture = |name: &str, [w, h]: [f32; 2], tone: u32, radius: f32| {
            library::cover(name, gpui::rgb(tone), radius * fit, w * 0.25 * fit).w(px(w * fit)).h(px(h * fit))
        };
        let out = pop(t - 0.62, 0.60, 0.80);
        let side = |name: &str, way: f32| {
            div()
                .relative()
                .left(px(way * (1. - out) * 170. * fit))
                .opacity(0.6 * out.clamp(0., 1.))
                .child(picture(name, SIDE, 0x55575D, 16.))
        };
        let covers = div()
            .flex()
            .items_center()
            .gap(px(16. * fit))
            .child(side("Hogwarts Legacy", 1.))
            .child(rise(t, 0.45).child(picture("Alan Wake 2", [210., 280.], 0x8A8C92, 20.)))
            .child(side("Cyberpunk 2077", -1.));
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(48. * fit))
            .child(div().flex_none().size(px(44.)).child(mark(t, 44.)))
            .child(covers)
            .into_any_element()
    }

    /// Three frames of the game, and the ones that come out between them.
    fn frames_scene(&self, t: f32, fit: f32) -> AnyElement {
        const WIDTH: f32 = 84.;
        const STRIDE: f32 = 96.;
        const HEIGHT: f32 = 260.;
        // The frame on screen during the playback.
        let head = (t - PLAY) / PLAYBACK * FRAMES as f32;
        let playing = (0. ..FRAMES as f32).contains(&head);
        let mut strip: Vec<(bool, Div)> = (0..FRAMES)
            .map(|i| {
                let real = i % 4 == 0;
                let from = i / 4 * 4;
                // Real frames come in with the step, generated ones slide out from behind the one before them.
                let at = if real {
                    pop(t - 0.10 - 0.02 * i as f32, 0.50, 0.80)
                } else {
                    pop(t - GENERATE - 0.05 * (i - from) as f32, 0.46, 0.78)
                };
                let x = if real { i as f32 } else { from as f32 + (i - from) as f32 * at };
                let lit = if playing { (1.6 - (head - 0.5 - i as f32).abs()).clamp(0., 1.) } else { 1. };
                let height = if real { HEIGHT } else { HEIGHT - 40. };
                let frame = if real {
                    widgets::bright(16. * fit)
                } else {
                    widgets::surface(16. * fit).shadow(Vec::new()).border_dashed().text_color(theme::MUTED)
                };
                let frame = frame
                    .absolute()
                    .left(px(x * STRIDE * fit))
                    .top(px(((HEIGHT - height) / 2. + if real { 26. * (1. - at) } else { 0. }) * fit))
                    .w(px(WIDTH * fit))
                    .h(px(height * fit))
                    .pb(px(10.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_end()
                    .text_size(px(11.))
                    .font_weight(FontWeight::BOLD)
                    .opacity((at * 1.6).clamp(0., 1.) * (0.45 + 0.55 * lit))
                    .child(t!(if real { "onboarding.real" } else { "onboarding.generated" }).into_owned());
                (real, frame)
            })
            .collect();
        // The game's frames cover the ones that come out from behind them.
        strip.sort_by_key(|(real, _)| *real);
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .relative()
                    .flex_none()
                    .w(px((STRIDE * (FRAMES - 1) as f32 + WIDTH) * fit))
                    .h(px(HEIGHT * fit))
                    .children(strip.into_iter().map(|(_, frame)| frame)),
            )
            .into_any_element()
    }

    /// The three things to do. White goes from one to the next and stays on the last.
    fn games_scene(&self, t: f32, fit: f32, cx: &App) -> AnyElement {
        let found = match self.state.read(cx).games.len() {
            0 if cfg!(target_os = "linux") => t!("onboarding.pick_help_linux"),
            0 => t!("onboarding.pick_help"),
            1 => t!("onboarding.found_one"),
            count => t!("onboarding.found", count = count),
        };
        let steps = [
            (IconName::Gamepad2, "onboarding.pick", found.into_owned()),
            (IconName::Download, "onboarding.install", t!("onboarding.install_help").into_owned()),
            (IconName::Play, "onboarding.play", t!("onboarding.play_help").into_owned()),
        ];
        let tiles = steps.into_iter().enumerate().map(|(i, (icon, name, help))| {
            let from = 0.35 + 0.65 * i as f32;
            let light = ramp(t, from, 0.25) * if i == 2 { 1. } else { 1. - ramp(t, from + 0.65, 0.25) };
            let ink = light > 0.5;
            rise(t, 0.08 * (i + 1) as f32).child(
                widgets::surface(24.)
                    .relative()
                    .w(px(220. * fit.max(0.85)))
                    .h(px(290. * fit))
                    .child(widgets::bright(23.).absolute().inset_0().opacity(light))
                    .child(
                        div()
                            .relative()
                            .size_full()
                            .p(px(20. * fit))
                            .flex()
                            .flex_col()
                            .justify_between()
                            .when(ink, |d| d.text_color(theme::INK))
                            .child(Icon::new(icon).size(px(36. * fit)))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.))
                                    .child(widgets::title(t!(name).into_owned()).text_size(px(18.)))
                                    .child(widgets::caption(help).text_color(if ink {
                                        theme::INK_MUTED
                                    } else {
                                        theme::FAINT
                                    })),
                            ),
                    ),
            )
        });
        div().size_full().flex().items_center().justify_center().gap(px(20.)).children(tiles).into_any_element()
    }

    fn overlay_scene(
        &mut self,
        tour: &mut Onboarding,
        t: f32,
        fit: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
        let button = widgets::ghost("onboarding-key", true, cx)
            .h(px(44.))
            .min_w(px(64.))
            .px(px(16.))
            .rounded(px(12.))
            .font_weight(FontWeight::BOLD)
            .labelled(16., key.clone())
            .accessibility_label(format!("{label}: {key}"))
            .on_click(cx.listener(|menu, _, _, cx| menu.try_hud(cx)));
        let cap = Plate::new("onboarding-key", 12., true, button);
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(
                rise(t, 0.05)
                    .flex_none()
                    .w(px(660. * fit.max(0.8)))
                    .h(px(420. * fit))
                    // The overlay slides in from beyond the picture.
                    .overflow_hidden()
                    .rounded(px(24.))
                    .child(
                        gpui::img(overlay::horizon())
                            .absolute()
                            .inset_0()
                            .size_full()
                            .rounded(px(24.))
                            .object_fit(gpui::ObjectFit::Cover),
                    )
                    .child(div().absolute().inset_0().rounded(px(24.)).border_1().border_color(theme::BORDER))
                    .child(
                        div()
                            .absolute()
                            .right(px(hud::MARGIN))
                            .top(px(hud::MARGIN - 64. * (1. - visible)))
                            .opacity(visible.clamp(0., 1.))
                            .child(hud::hud(&tour.metrics, &look, now(cx), cx)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom(px(20. - 5. * down))
                            .flex()
                            .justify_center()
                            .child(cap),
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
        // The pictures are drawn for a window of 1200 × 800.
        let room = window.viewport_size();
        let fit = ((room.height.as_f32() - 340.) / 460.).min((room.width.as_f32() - 60.) / 900.).clamp(0.55, 1.);
        let scene = match step {
            0 => self.welcome_scene(t, fit),
            1 => self.frames_scene(t, fit),
            2 => self.games_scene(t, fit, cx),
            _ => self.overlay_scene(&mut tour, t, fit, window, cx),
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
        let way = if tour.back { -1. } else { 1. };
        let arriving = 1. - pop(t, 0.40, 0.90);
        let content = div()
            .relative()
            .left(px(way * (30. * arriving * f32::from(u8::from(step > 0 || tour.back)) - 22. * leaving)))
            .opacity(1. - leaving)
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .child(div().flex_1().min_h_0().w_full().child(scene))
            .child(
                rise(t, words)
                    .mt(px(12.))
                    .text_size(px(32.))
                    .line_height(px(40.))
                    .font_weight(FontWeight::BOLD)
                    .text_center()
                    .child(title.into_owned()),
            )
            .child(
                rise(t, words + 0.07)
                    .mt(px(8.))
                    .max_w(px(720.))
                    .text_center()
                    .text_size(px(15.))
                    .line_height(px(22.))
                    .text_color(theme::MUTED)
                    .child(body.into_owned()),
            )
            // Where nothing else follows, the words stay clear of the buttons.
            .when(step == 1 || step == 2, |d| d.pb(px(80. * fit - 36.)))
            .when(step == 0, |d| d.child(rise(t, words + 0.16).mt(px(16.)).w(px(320.)).child(self.language_picker(cx))))
            // Asked once, off until the user says otherwise.
            .when(step == LAST, |d| {
                let what = widgets::plate("tour-explain-reports", false, 32., cx, |button| {
                    button
                        .labelled(13., t!("preferences.reports_what").into_owned())
                        .on_click(|_, window, cx| Self::explain_reports(window, cx))
                });
                let choice = widgets::surface(18.).max_w(px(660.)).px(px(16.)).py(px(8.)).flex().items_center();
                d.child(
                    rise(t, words + 0.16).mt(px(12.)).child(
                        choice
                            .gap(px(14.))
                            .child(Self::reports_toggle(&self.state, cx))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(widgets::label(t!("preferences.send_errors").into_owned()))
                                    .child(widgets::hint(t!("preferences.send_errors_help").into_owned())),
                            )
                            .child(what),
                    ),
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
                div().h(px(8.)).w(px(8. + 20. * at)).rounded_full().bg(gpui::hsla(
                    0.,
                    0.,
                    1.,
                    0.30 + 0.70 * at.clamp(0., 1.),
                ))
            }));
        let next = if target == LAST { "onboarding.start" } else { "onboarding.next" };
        let turn = |id: &'static str, bright: bool, label: &str, on: bool, cx: &mut Context<Self>| {
            widgets::plate(id, bright, 44., cx, |button| {
                button
                    .w(px(140.))
                    .font_weight(FontWeight::BOLD)
                    .labelled(14., t!(label).into_owned())
                    .on_click(cx.listener(move |menu, _, window, cx| menu.turn(on, window, cx)))
            })
        };
        let back = (target > 0).then(|| turn("onboarding-back", false, "onboarding.back", false, cx));
        let next = turn("onboarding-next", true, next, true, cx);
        let footer = div()
            .flex_none()
            .w_full()
            .mt(px(20.))
            .h(px(44.))
            .flex()
            .items_center()
            // Equal sides keep the dots in the middle.
            .child(div().flex_1().flex().children(back))
            .child(dots)
            .child(div().flex_1().flex().justify_end().child(next));
        // Below the buttons of the window.
        let skip = div().absolute().top(px(44.)).right(px(24.)).when(target != LAST, |d| {
            d.child(widgets::plate("onboarding-skip", false, 40., cx, |button| {
                button
                    .min_w(px(110.))
                    .labelled(13., t!("onboarding.skip").into_owned())
                    .on_click(cx.listener(|menu, _, window, cx| menu.finish_onboarding(window, cx)))
            }))
        });
        let view = div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .pt(px(44.))
            .px(px(if room.width < px(1000.) { 24. } else { 48. }))
            .pb(px(if room.height < px(700.) { 24. } else { 40. }))
            .opacity(open.clamp(0., 1.))
            .child(content)
            .child(footer);
        let view = div().flex_1().min_h_0().flex().flex_col().child(view).child(skip);
        (tour, view.into_any_element())
    }
}

/// A shortcut as text, `Ctrl + F11`.
fn shown(chord: &str) -> String {
    if chord.is_empty() { t!("shortcuts.none").into_owned() } else { chord.replace('+', " + ") }
}
