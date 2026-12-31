//! Liquid glass as elements, and the springs that move them.

use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui::{
    AnyElement, App, Background, Bounds, BoxShadow, Corners, Div, ElementId, Entity, Hsla,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement, PathBuilder, Pixels, Point, RenderImage, RenderOnce, SharedString, StatefulInteractiveElement as _,
    SpringConfig, SpringState, Styled, Window, canvas, div, linear_color_stop, linear_gradient, point,
    prelude::FluentBuilder as _, px, size,
};
use gpui_base::{Slider as BaseSlider, SliderIndicator, SliderThumb, SliderTrack, Switch as BaseSwitch};
use gpui_component::slider::SliderState;

use crate::{
    glass::{Backdrop, Lens, Look, Pane},
    theme,
};

/// Panels: a curved edge that refracts, dark and almost colourless in the middle where the text is.
pub const PANEL: Look = Look { band: 20., bend: 76., tint: 0.64, rim: 0.40, lift: 0., color: 0.35 };
/// The rail is narrow: a tighter curve leaves the icons on flat glass.
pub const RAIL: Look = Look { band: 13., bend: 40., ..PANEL };
/// The drop behind the selected item.
pub const DROP: Look = Look { band: 10., bend: 24., tint: 0.54, rim: 0.30, lift: 0.07, color: 0.5 };
/// The desktop window itself: flat, only darkened.
pub const WINDOW: Look = Look { band: 0., bend: 0., tint: 0.50, rim: 0.50, lift: 0., color: 0.35 };

fn now(cx: &App) -> Instant {
    cx.background_executor().now()
}

/// Where the light comes from: CSS degrees, so up and a little to the left.
const LIGHT: f32 = 330.;

fn xy(p: Point<Pixels>) -> [f32; 2] {
    [p.x.as_f32(), p.y.as_f32()]
}

fn shadow(y: f32, blur: f32, spread: f32, color: Hsla) -> BoxShadow {
    BoxShadow { color, offset: point(px(0.), px(y)), blur_radius: px(blur), spread_radius: px(spread), inset: false }
}

fn black(alpha: f32) -> Hsla {
    gpui::hsla(0., 0., 0., alpha)
}

fn white(alpha: f32) -> Hsla {
    gpui::hsla(0., 0., 1., alpha)
}

/// A value on a spring. Retargeting keeps its speed, so an interrupted move turns around instead of jumping.
#[derive(Clone, Copy, Default)]
pub struct Motion {
    state: SpringState,
    target: f32,
    at: Option<Instant>,
}

impl Motion {
    pub fn at_rest(value: f32) -> Motion {
        Motion { state: SpringState { position: value, velocity: 0. }, target: value, at: None }
    }

    /// Advances to now and asks for another frame while moving.
    /// `response` is about how long it takes in seconds; damping below 1 overshoots.
    pub fn to(&mut self, target: f32, response: f32, damping: f32, window: &Window, cx: &App) -> f32 {
        let now = now(cx);
        let elapsed = self.at.replace(now).map_or(0., |at| now.saturating_duration_since(at).as_secs_f32());
        if cx.reduce_motion() {
            *self = Motion { at: Some(now), ..Motion::at_rest(target) };
            return target;
        }
        let frequency = std::f32::consts::TAU / response;
        let config = SpringConfig::new(frequency * frequency, 2. * damping * frequency, 1.);
        // The time that passed belongs to the previous target.
        self.state = config.step(self.state, self.target, elapsed);
        self.target = target;
        if config.is_settled(self.state, target, 0.002) {
            self.state = SpringState { position: target, velocity: 0. };
        } else {
            window.request_animation_frame();
        }
        self.state.position
    }
}

struct Piece {
    key: [u32; 9],
    serial: u32,
    lenses: Vec<Lens>,
    images: Vec<Arc<RenderImage>>,
}

#[derive(Default)]
struct SceneData {
    backdrop: Option<Arc<Backdrop>>,
    serial: u32,
    pieces: HashMap<&'static str, Piece>,
}

/// What one window's glass looks through.
#[derive(Clone, Default)]
pub struct Scene(Rc<RefCell<SceneData>>);

fn image(pixels: Vec<u8>, [width, height]: [usize; 2]) -> Arc<RenderImage> {
    let buffer = image::RgbaImage::from_raw(width as u32, height as u32, pixels).expect("sized by the caller");
    Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]))
}

impl Scene {
    pub fn set(&self, backdrop: Arc<Backdrop>) {
        let mut data = self.0.borrow_mut();
        data.backdrop = Some(backdrop);
        data.serial = data.serial.wrapping_add(1);
    }

    /// Paints one piece of glass shaped like `shape` into `bounds`. They differ only while it inflates: then the
    /// GPU stretches the finished picture. `slot` names the piece; it is only worked out again when it changes.
    pub fn paint(
        &self,
        slot: &'static str,
        bounds: Bounds<Pixels>,
        shape: Bounds<Pixels>,
        radius: f32,
        look: Look,
        window: &mut Window,
    ) {
        let mut data = self.0.borrow_mut();
        let data = &mut *data;
        let Some(backdrop) = &data.backdrop else {
            // Nothing captured: plain translucent glass.
            let fill = if look.lift > 0. { theme::SELECTED } else { theme::PANEL };
            window.paint_quad(gpui::fill(bounds, fill).corner_radii(Corners::all(px(radius))));
            return;
        };
        let [w, h] = [shape.size.width.as_f32(), shape.size.height.as_f32()];
        if w < 2. || h < 2. {
            return;
        }
        let radius = radius.min(w / 2.).min(h / 2.);
        let band = look.band.min(w / 2.).min(h / 2.);
        let viewport = window.viewport_size();
        let pane = Pane {
            origin: xy(shape.origin),
            size: [w, h],
            radius,
            window: [viewport.width.as_f32().max(1.), viewport.height.as_f32().max(1.)],
            look: Look { band, ..look },
        };
        let scale = window.scale_factor();
        let key = [pane.origin[0], pane.origin[1], w, h, radius, look.bend, scale, pane.window[0], pane.window[1]]
            .map(f32::to_bits);

        // Small pieces render whole. In a panel the middle is only ever blurred, so a fraction of the resolution
        // shows the same; the curved edge is four strips, no finer than the picture they bend.
        let regions: Vec<([f32; 4], f32)> = if band > 0. && w * h * scale * scale < 60_000. {
            vec![([0., 0., w, h], scale.min(1.25))]
        } else {
            let mut regions = vec![([band, band, w - 2. * band, h - 2. * band], 0.12)];
            if band > 0. {
                let fine = scale.min(0.8);
                regions.extend([
                    ([0., 0., w, band], fine),
                    ([0., h - band, w, band], fine),
                    ([0., band, band, h - 2. * band], fine),
                    ([w - band, band, band, h - 2. * band], fine),
                ]);
            }
            regions
        };
        // One extra pixel all around: the sampler blends with whatever is next in the atlas.
        let grid = |region: &[f32; 4], scale: f32| {
            let cells = [2, 3].map(|i| (region[i] * scale).ceil().max(1.) as usize);
            let cell = [region[2] / cells[0] as f32, region[3] / cells[1] as f32];
            let padded =
                [region[0] - cell[0], region[1] - cell[1], region[2] + 2. * cell[0], region[3] + 2. * cell[1]];
            (padded, [cells[0] + 2, cells[1] + 2])
        };
        let piece = data.pieces.entry(slot).or_insert_with(|| Piece {
            key: [0; 9],
            serial: 0,
            lenses: Vec::new(),
            images: Vec::new(),
        });
        let bent = piece.key == key && piece.lenses.iter().all(|lens| lens.fits(backdrop));
        if !bent {
            piece.key = key;
            piece.lenses = regions
                .iter()
                .map(|(region, scale)| {
                    let (region, size) = grid(region, *scale);
                    Lens::new(backdrop, &pane, region, size)
                })
                .collect();
        }
        if !bent || piece.serial != data.serial {
            piece.serial = data.serial;
            for stale in piece.images.drain(..) {
                let _ = window.drop_image(stale);
            }
            piece.images.extend(piece.lenses.iter().map(|lens| image(lens.show(backdrop), lens.size())));
        }
        let stretch = [bounds.size.width / shape.size.width, bounds.size.height / shape.size.height];
        let place = |[x, y, w, h]: [f32; 4]| Bounds {
            origin: bounds.origin + point(px(x * stretch[0]), px(y * stretch[1])),
            size: size(px(w * stretch[0]), px(h * stretch[1])),
        };
        for ((region, scale), image) in regions.iter().zip(&piece.images) {
            let (padded, _) = grid(region, *scale);
            let _ = window.paint_image(place(*region), place(padded), Corners::default(), image.clone(), 0, false);
        }
    }
}

/// Light caught by the edge: bright towards the light, fainter on the opposite side.
pub fn rim(bounds: Bounds<Pixels>, radius: f32, strength: f32, window: &mut Window) {
    let line = 1.;
    let (x0, y0) = (bounds.left() + px(line / 2.), bounds.top() + px(line / 2.));
    let (x1, y1) = (bounds.right() - px(line / 2.), bounds.bottom() - px(line / 2.));
    let r = px((radius - line / 2.).max(0.)).min((x1 - x0) / 2.).min((y1 - y0) / 2.);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let stroke = |angle: f32, alpha: f32, from: f32| -> Option<(gpui::Path, Background)> {
        let radii = point(r, r);
        let mut path = PathBuilder::stroke(px(line));
        path.move_to(point(x0 + r, y0));
        path.line_to(point(x1 - r, y0));
        path.arc_to(radii, px(0.), false, true, point(x1, y0 + r));
        path.line_to(point(x1, y1 - r));
        path.arc_to(radii, px(0.), false, true, point(x1 - r, y1));
        path.line_to(point(x0 + r, y1));
        path.arc_to(radii, px(0.), false, true, point(x0, y1 - r));
        path.line_to(point(x0, y0 + r));
        path.arc_to(radii, px(0.), false, true, point(x0 + r, y0));
        path.close();
        let fill = linear_gradient(
            angle,
            linear_color_stop(white(alpha * 0.16), from),
            linear_color_stop(white(alpha), 1.),
        );
        Some((path.build().ok()?, fill))
    };
    for (path, fill) in [
        stroke(LIGHT, 0.85 * strength, 0.45),
        stroke((LIGHT + 180.) % 360., 0.40 * strength, 0.6),
    ]
    .into_iter()
    .flatten()
    {
        window.paint_path(path, fill);
    }
}

/// A rim for small things that do not refract.
pub fn static_rim(radius: f32, strength: f32) -> impl IntoElement {
    canvas(|_, _, _| (), move |bounds, _, window, _| rim(bounds, radius, strength, window)).absolute().inset_0()
}

/// A glass panel's body, painted behind its content. `open` runs from 0 to 1 and may overshoot: it inflates.
pub fn pane(slot: &'static str, scene: &Scene, radius: f32, look: Look, open: f32) -> impl IntoElement + use<> {
    let scene = scene.clone();
    div().absolute().inset_0().opacity((open * 1.6).clamp(0., 1.)).child(
        canvas(
            |_, _, _| (),
            move |shape, _, window, _| {
                let shrink = 0.05 * (1. - open) * shape.size.width.min(shape.size.height).as_f32();
                let bounds = shape.inset(px(shrink.round()));
                window.paint_drop_shadows(
                    bounds,
                    Corners::all(px(radius)),
                    &[shadow(24., 64., -8., black(0.42)), shadow(3., 10., 0., black(0.28))],
                );
                scene.paint(slot, bounds, shape, radius, look, window);
                rim(bounds, radius, 1., window);
            },
        )
        .size_full(),
    )
}

/// The desktop window's own background.
pub fn window_glass(scene: &Scene) -> impl IntoElement + use<> {
    let scene = scene.clone();
    canvas(|_, _, _| (), move |bounds, _, window, _| scene.paint("window", bounds, bounds, 0., WINDOW, window))
        .absolute()
        .inset_0()
}

#[derive(Default)]
struct LiquidState {
    /// The selected item this frame, in window coordinates.
    target: Option<Bounds<Pixels>>,
    /// Left, top, right, bottom, relative to the container.
    edges: Option<[Motion; 4]>,
}

/// A drop of glass that flows to the selected item. Its front edge runs ahead of its back edge, so it stretches.
#[derive(Clone, Default)]
pub struct Liquid(Rc<RefCell<LiquidState>>);

impl Liquid {
    /// Goes inside the selected item, filling it.
    pub fn mark(&self) -> impl IntoElement + use<> {
        let state = self.0.clone();
        canvas(move |bounds, _, _| state.borrow_mut().target = Some(bounds), |_, _, _, _| ()).absolute().inset_0()
    }

    /// The first child of the container that holds the items.
    pub fn body(&self, slot: &'static str, scene: &Scene, radius: f32) -> impl IntoElement + use<> {
        let (state, scene) = (self.0.clone(), scene.clone());
        let reset = self.0.clone();
        canvas(
            // The marks run after this one and before any painting.
            move |_, _, _| reset.borrow_mut().target = None,
            move |container, _, window, cx| {
                let mut state = state.borrow_mut();
                let Some(target) = state.target else {
                    state.edges = None;
                    return;
                };
                let target = target - container.origin;
                let goal = [target.left(), target.top(), target.right(), target.bottom()].map(|v| v.as_f32());
                let edges = state.edges.get_or_insert_with(|| goal.map(Motion::at_rest));
                let middle = |a: f32, b: f32| (a + b) / 2.;
                let ahead = [
                    middle(goal[0], goal[2]) - middle(edges[0].state.position, edges[2].state.position),
                    middle(goal[1], goal[3]) - middle(edges[1].state.position, edges[3].state.position),
                ];
                let mut at = [0.; 4];
                for i in 0..4 {
                    let leads = if i < 2 { ahead[i % 2] < 0. } else { ahead[i % 2] > 0. };
                    let response = if leads { 0.26 } else { 0.42 };
                    at[i] = edges[i].to(goal[i], response, 0.82, window, cx);
                }
                let bounds = Bounds::from_corners(
                    container.origin + point(px(at[0]), px(at[1])),
                    container.origin + point(px(at[2]), px(at[3])),
                );
                window.paint_drop_shadows(bounds, Corners::all(px(radius)), &[shadow(3., 10., -1., black(0.35))]);
                scene.paint(slot, bounds, bounds, radius, DROP, window);
                rim(bounds, radius, 0.7, window);
            },
        )
        .absolute()
        .inset_0()
    }
}

#[derive(Default)]
struct PlateState {
    swell: Motion,
    hovered: bool,
    pressed: bool,
}

/// Glass to press, under a transparent `child`. It swells and brightens under the pointer, and gives when pressed.
/// It lies on a panel that already refracts, so it only adds light: nothing to compute.
#[derive(IntoElement)]
pub struct Plate {
    id: ElementId,
    radius: f32,
    /// The one main action: milky glass with dark text.
    bright: bool,
    dim: bool,
    child: AnyElement,
}

impl Plate {
    pub fn new(id: impl Into<ElementId>, radius: f32, bright: bool, child: impl IntoElement) -> Plate {
        Plate { id: id.into(), radius, bright, dim: false, child: child.into_any_element() }
    }

    /// Not available right now.
    pub fn dim(mut self, dim: bool) -> Plate {
        self.dim = dim;
        self
    }
}

impl RenderOnce for Plate {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Plate { id, radius, bright, dim, child } = self;
        let state = window.use_keyed_state((id.clone(), "state"), cx, |_, _| Rc::<RefCell<PlateState>>::default());
        let state = state.read(cx).clone();
        let change = |change: fn(&mut PlateState, bool)| {
            let state = state.clone();
            move |value: bool, window: &mut Window| {
                change(&mut state.borrow_mut(), value);
                window.refresh();
            }
        };
        let hover = change(|state, hovered| state.hovered = hovered);
        let (down, up, up_out) =
            (change(|s, v| s.pressed = v), change(|s, v| s.pressed = v), change(|s, v| s.pressed = v));
        div()
            .id((id, "plate"))
            .relative()
            .flex_none()
            .when(dim, |d| d.opacity(0.45))
            .on_hover(move |hovered, window, _| hover(*hovered, window))
            .capture_any_mouse_down(move |_, window, _| down(true, window))
            .capture_any_mouse_up(move |_, window, _| up(false, window))
            .on_mouse_up_out(MouseButton::Left, move |_, window, _| up_out(false, window))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        let mut state = state.borrow_mut();
                        let hovered = state.hovered && !dim;
                        let pressed = hovered && state.pressed;
                        let goal = if pressed {
                            -0.8
                        } else if hovered {
                            1.
                        } else {
                            0.
                        };
                        let swell = state.swell.to(goal, 0.30, 0.55, window, cx);
                        let bounds = bounds.dilate(px(1.6 * swell));
                        let radius = radius + 1.6 * swell;
                        let corners = Corners::all(px(radius));
                        let lit = swell.clamp(0., 1.);
                        window.paint_drop_shadows(bounds, corners, &[shadow(3. + 2. * lit, 10., -3., black(0.36))]);
                        let (top, bottom) = if bright { (0.94, 0.76) } else { (0.17 + 0.07 * lit, 0.06 + 0.06 * lit) };
                        let sheen = linear_gradient(
                            180.,
                            linear_color_stop(white(top), 0.),
                            linear_color_stop(white(bottom), 1.),
                        );
                        window.paint_quad(gpui::fill(bounds, sheen).corner_radii(corners));
                        // Light gathers along the bottom, as in a thick lens.
                        let mut inner = vec![shadow(-4., 8., 0., white(0.10 + 0.08 * lit)).inset()];
                        if pressed {
                            inner = vec![shadow(2., 6., 0., black(0.45)).inset()];
                        }
                        window.paint_inset_shadows(bounds, corners, &inner);
                        rim(bounds, radius, 0.6 + 0.3 * lit, window);
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(child)
    }
}

/// A drop of milky glass that swells and turns clear (`lens` 0 to 1) while it moves.
fn paint_knob(center: Point<Pixels>, diameter: f32, lit: f32, lens: f32, window: &mut Window) {
    let lens = lens.clamp(0., 1.);
    let bounds = Bounds::centered_at(center, size(px(diameter + 13. * lens), px(diameter + 5. * lens)));
    let radius = bounds.size.height.as_f32() / 2.;
    let corners = Corners::all(px(radius));
    window.paint_drop_shadows(bounds, corners, &[shadow(2., 6., 0., black(0.42))]);
    let milk = (0.70 + 0.28 * lit) * (1. - 0.72 * lens);
    let body = linear_gradient(180., linear_color_stop(white(milk), 0.), linear_color_stop(white(milk * 0.84), 1.));
    window.paint_quad(gpui::fill(bounds, body).corner_radii(corners));
    window.paint_inset_shadows(bounds, corners, &[shadow(-3., 6., 0., white(0.35 * lens)).inset()]);
    rim(bounds, radius, 0.6 + 0.6 * lens, window);
}

/// A groove cut into the surface.
fn groove(alpha: f32) -> Vec<BoxShadow> {
    vec![
        shadow(1.5, 3., 0., black(alpha)).inset(),
        BoxShadow { offset: point(px(0.), px(-1.)), ..shadow(0., 0., 0., white(0.10)) }.inset(),
    ]
}

/// A recessed screen, for the chart.
pub fn well() -> Div {
    div().bg(black(0.30)).rounded(px(12.)).shadow(groove(0.55))
}

type OnToggle = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// An on/off switch: a drop of glass in a groove that lights up.
#[derive(IntoElement)]
pub struct Toggle {
    id: ElementId,
    on: bool,
    name: SharedString,
    show_name: bool,
    on_change: OnToggle,
}

impl Toggle {
    pub fn new(
        id: impl Into<ElementId>,
        on: bool,
        name: impl Into<SharedString>,
        on_change: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Toggle {
        Toggle { id: id.into(), on, name: name.into(), show_name: false, on_change: Rc::new(on_change) }
    }

    /// Also writes the name beside the switch.
    pub fn labelled(mut self) -> Toggle {
        self.show_name = true;
        self
    }
}

const TRACK: [f32; 2] = [50., 28.];
const KNOB: f32 = 22.;

impl RenderOnce for Toggle {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let on = self.on;
        let motion = window.use_keyed_state((self.id.clone(), "motion"), cx, |_, _| {
            Rc::new(RefCell::new(Motion::at_rest(if on { 1. } else { 0. })))
        });
        let motion = motion.read(cx).clone();
        let on_change = self.on_change;
        BaseSwitch::new(self.id)
            .checked(on)
            .accessibility_label(self.name.clone())
            .on_change(move |next, _, window, cx| on_change(next, window, cx))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(14.))
            .focus_visible(|s| s.shadow(vec![shadow(0., 0., 2., white(0.95))]))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        let at = motion.borrow_mut().to(if on { 1. } else { 0. }, 0.34, 0.80, window, cx);
                        let lit = at.clamp(0., 1.);
                        let corners = Corners::all(bounds.size.height / 2.);
                        window.paint_quad(gpui::fill(bounds, black(0.34)).corner_radii(corners));
                        window.paint_quad(gpui::fill(bounds, white(0.46 * lit)).corner_radii(corners));
                        window.paint_inset_shadows(bounds, corners, &groove(0.5 - 0.2 * lit));
                        let margin = (TRACK[1] - KNOB) / 2. + KNOB / 2.;
                        let center = bounds.origin
                            + point(px(margin + at * (TRACK[0] - 2. * margin)), bounds.size.height / 2.);
                        paint_knob(center, KNOB, lit, 4. * lit * (1. - lit), window);
                    },
                )
                .flex_none()
                .w(px(TRACK[0]))
                .h(px(TRACK[1])),
            )
            .when(self.show_name, |this| this.child(self.name))
    }
}

/// A slider: a groove, a lit fill and a drop that turns into a clear lens while held.
#[derive(IntoElement)]
pub struct Knob {
    state: Entity<SliderState>,
    name: SharedString,
}

impl Knob {
    pub fn new(state: &Entity<SliderState>, name: impl Into<SharedString>) -> Knob {
        Knob { state: state.clone(), name: name.into() }
    }
}

impl RenderOnce for Knob {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.state.entity_id();
        let at = self.state.read(cx).percentage().end;
        let focus = window.use_keyed_state(("knob-focus", id), cx, |_, cx| cx.focus_handle()).read(cx).clone();
        let focused = focus.is_focused(window) && window.last_input_was_keyboard();
        let held = window.use_keyed_state(("knob-held", id), cx, |_, _| false);
        let motion =
            window.use_keyed_state(("knob-motion", id), cx, |_, _| Rc::new(RefCell::new(Motion::default())));
        let motion = motion.read(cx).clone();
        let is_held = *held.read(cx);
        let hold = |value: bool| {
            let held = held.clone();
            move |_: &mut Window, cx: &mut App| {
                held.update(cx, |held, cx| {
                    if *held != value {
                        *held = value;
                        cx.notify();
                    }
                })
            }
        };
        let (press, release, release_out) = (hold(true), hold(false), hold(false));
        BaseSlider::new(&self.state)
            .track_focus(&focus.tab_index(0).tab_stop(true))
            .accessibility_label(self.name)
            .flex()
            .w_full()
            .items_center()
            .child(
                SliderTrack::new(&self.state).flex().items_center().w_full().h(px(28.)).child(
                    SliderIndicator::new(&self.state)
                        .relative()
                        .w_full()
                        .h(px(6.))
                        .rounded_full()
                        .bg(black(0.42))
                        .shadow(groove(0.6))
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .h_full()
                                .w(gpui::relative(at))
                                .rounded_full()
                                .bg(linear_gradient(
                                    180.,
                                    linear_color_stop(white(1.), 0.),
                                    linear_color_stop(white(0.72), 1.),
                                )),
                        )
                        .child(
                            SliderThumb::new(&self.state)
                                .absolute()
                                .top(px(3. - KNOB / 2.))
                                .left(gpui::relative(at))
                                .ml(px(-KNOB / 2.))
                                .size(px(KNOB))
                                .rounded_full()
                                .when(focused, |this| this.shadow(vec![shadow(0., 0., 3., white(0.95))]))
                                // The base thumb keeps the press to itself for the drag: listen before it.
                                .capture_any_mouse_down(move |_, window, cx| press(window, cx))
                                .capture_any_mouse_up(move |_, window, cx| release(window, cx))
                                .on_mouse_up_out(MouseButton::Left, move |_, window, cx| release_out(window, cx))
                                .child(
                                    canvas(
                                        |_, _, _| (),
                                        move |bounds, _, window, cx| {
                                            let goal = if is_held { 1. } else { 0. };
                                            let lens = motion.borrow_mut().to(goal, 0.28, 0.75, window, cx);
                                            paint_knob(bounds.center(), KNOB, 1., lens, window);
                                        },
                                    )
                                    .size_full(),
                                ),
                        ),
                ),
            )
    }
}

/// How long the closing animation runs before the window goes.
pub const CLOSE: Duration = Duration::from_millis(150);
