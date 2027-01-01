//! Liquid glass as elements, and the springs that move them.

use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};

use gpui::{
    AnyElement, App, Background, Bounds, BoxShadow, Corners, ElementId, Entity, Hsla, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement, PathBuilder, Pixels, Point, RenderImage, RenderOnce, SharedString,
    SpringConfig, SpringState, StatefulInteractiveElement as _, Styled, StyledImage as _, Window, canvas, div,
    linear_color_stop, linear_gradient, point, prelude::FluentBuilder as _, px, size,
};
use gpui_base::{Slider as BaseSlider, SliderIndicator, SliderThumb, SliderTrack, Switch as BaseSwitch};
use gpui_component::slider::SliderState;

use crate::{
    glass::{Backdrop, Lens, Look, Pane},
    theme,
};

/// Panels: a curved edge that refracts, dark and almost colourless in the middle where the text is.
pub const PANEL: Look = Look { band: 20., bend: 76., tint: 0.64, rim: 0.40, color: 0.35 };
fn now(cx: &App) -> Instant {
    cx.background_executor().now()
}

/// Where the light comes from: CSS degrees, so up and a little to the left.
const LIGHT: f32 = 330.;

fn xy(p: Point<Pixels>) -> [f32; 2] {
    [p.x.as_f32(), p.y.as_f32()]
}

pub(super) fn shadow(y: f32, blur: f32, spread: f32, color: Hsla) -> BoxShadow {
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
            // Nothing captured: plain dark glass.
            window.paint_quad(gpui::fill(bounds, theme::SURFACE_STRONG).corner_radii(Corners::all(px(radius))));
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
            let padded = [region[0] - cell[0], region[1] - cell[1], region[2] + 2. * cell[0], region[3] + 2. * cell[1]];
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
        let fill =
            linear_gradient(angle, linear_color_stop(white(alpha * 0.16), from), linear_color_stop(white(alpha), 1.));
        Some((path.build().ok()?, fill))
    };
    for (path, fill) in [stroke(LIGHT, 0.85 * strength, 0.45), stroke((LIGHT + 180.) % 360., 0.40 * strength, 0.6)]
        .into_iter()
        .flatten()
    {
        window.paint_path(path, fill);
    }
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
                // Lit from above.
                let sheen =
                    linear_gradient(180., linear_color_stop(white(0.10), 0.), linear_color_stop(white(0.), 0.35));
                window.paint_quad(gpui::fill(bounds, sheen).corner_radii(Corners::all(px(radius))));
                rim(bounds, radius, 1., window);
            },
        )
        .size_full(),
    )
}

/// Light falling across a dark wall: the desktop window's own background.
pub fn studio() -> impl IntoElement {
    /// (where, red, green, blue)
    const STOPS: [(f32, [f32; 3]); 4] =
        [(0., [76., 77., 81.]), (0.3, [45., 46., 50.]), (0.7, [29., 30., 33.]), (1., [42., 43., 47.])];
    static WALL: LazyLock<Arc<RenderImage>> = LazyLock::new(|| {
        const SIZE: [usize; 2] = [240, 160];
        let mut pixels = Vec::with_capacity(SIZE[0] * SIZE[1] * 4);
        for y in 0..SIZE[1] {
            for x in 0..SIZE[0] {
                let at = 0.6 * x as f32 / SIZE[0] as f32 + 0.8 * y as f32 / SIZE[1] as f32 - 0.15;
                let next = STOPS.iter().position(|stop| stop.0 > at).unwrap_or(STOPS.len() - 1).max(1);
                let ((from, a), (to, b)) = (STOPS[next - 1], STOPS[next]);
                let part = ((at - from) / (to - from)).clamp(0., 1.);
                let [r, g, b] = [0, 1, 2].map(|i| (a[i] + (b[i] - a[i]) * part).round() as u8);
                pixels.extend([b, g, r, 255]);
            }
        }
        image(pixels, SIZE)
    });
    // The outermost pixels blend with nothing: they stay out of sight.
    let wall = gpui::img(WALL.clone()).size_full().object_fit(gpui::ObjectFit::Fill);
    div().absolute().inset_0().overflow_hidden().child(div().absolute().inset(px(-16.)).child(wall))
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

    /// The first child of the container that holds the items. `bright` is white, for dark text on it.
    pub fn body(&self, radius: f32, bright: bool) -> impl IntoElement + use<> {
        let state = self.0.clone();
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
                let corners = Corners::all(px(radius));
                if bright {
                    window.paint_drop_shadows(bounds, corners, &[shadow(2., 6., -1., black(0.35))]);
                    window.paint_quad(gpui::fill(bounds, theme::bright()).corner_radii(corners));
                } else {
                    window.paint_quad(gpui::fill(bounds, theme::LINE).corner_radii(corners));
                }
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
    /// The one main action: white glass with dark text.
    bright: bool,
    /// Dark under the glass, to read on a picture.
    well: bool,
    dim: bool,
    child: AnyElement,
}

impl Plate {
    pub fn new(id: impl Into<ElementId>, radius: f32, bright: bool, child: impl IntoElement) -> Plate {
        Plate { id: id.into(), radius, bright, well: false, dim: false, child: child.into_any_element() }
    }

    pub fn well(mut self) -> Plate {
        self.well = true;
        self
    }

    /// Not available right now.
    pub fn dim(mut self, dim: bool) -> Plate {
        self.dim = dim;
        self
    }
}

impl RenderOnce for Plate {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Plate { id, radius, bright, well, dim, child } = self;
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
                        if bright {
                            window.paint_drop_shadows(bounds, corners, &[shadow(2. + 2. * lit, 10., -3., black(0.40))]);
                            window.paint_quad(gpui::fill(bounds, theme::bright()).corner_radii(corners));
                        } else {
                            if well {
                                window.paint_quad(gpui::fill(bounds, theme::WELL).corner_radii(corners));
                            }
                            let glass = gpui::fill(bounds, white(if well { 0.02 } else { 0.09 } + 0.08 * lit))
                                .border_widths(px(1.))
                                .border_color(white(0.30 + 0.20 * lit));
                            window.paint_quad(glass.corner_radii(corners));
                        }
                        if pressed {
                            window.paint_inset_shadows(bounds, corners, &[shadow(2., 6., 0., black(0.45)).inset()]);
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(child)
    }
}

/// A round drop that swells and turns clear (`lens` 0 to 1) while it moves.
fn paint_knob(center: Point<Pixels>, diameter: f32, color: Hsla, lens: f32, window: &mut Window) {
    let lens = lens.clamp(0., 1.);
    let bounds = Bounds::centered_at(center, size(px(diameter + 10. * lens), px(diameter + 3. * lens)));
    let corners = Corners::all(bounds.size.height / 2.);
    window.paint_drop_shadows(bounds, corners, &[shadow(1., 4., 0., black(0.35))]);
    window.paint_quad(gpui::fill(bounds, color.opacity(1. - 0.35 * lens)).corner_radii(corners));
}

type OnToggle = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// An on/off switch: a drop in a groove that turns white, or black where the glass around it is white.
#[derive(IntoElement)]
pub struct Toggle {
    id: ElementId,
    on: bool,
    name: SharedString,
    on_white: bool,
    on_change: OnToggle,
}

impl Toggle {
    pub fn new(
        id: impl Into<ElementId>,
        on: bool,
        name: impl Into<SharedString>,
        on_change: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Toggle {
        Toggle { id: id.into(), on, name: name.into(), on_white: false, on_change: Rc::new(on_change) }
    }

    /// Lies on something bright while it is on.
    pub fn on_white(mut self) -> Toggle {
        self.on_white = true;
        self
    }
}

// A shadow would also fill the transparent parts of the control.
fn ring(radius: f32) -> gpui::Div {
    div().absolute().inset(px(-3.)).rounded(px(radius + 3.)).border_2().border_color(theme::TEXT)
        .child(div().absolute().inset_0().rounded(px(radius + 1.)).border_1().border_color(theme::INK))
}

#[derive(IntoElement)]
pub(super) struct FocusFrame {
    pub id: &'static str,
    pub control: gpui::Stateful<gpui::Div>,
    pub radius: f32,
    pub value: Option<SharedString>,
}

impl RenderOnce for FocusFrame {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = (ElementId::from(self.id), "frame");
        let focus = window.use_keyed_state(key, cx, |_, cx| cx.focus_handle()).read(cx).clone();
        let focused = focus.is_focused(window);
        self.control.track_focus(&focus.tab_index(0).tab_stop(true))
            .when(focused && window.last_input_was_keyboard(), |d| d.child(ring(self.radius)))
            .when(focused && window.is_a11y_active(), |d| d.when_some(self.value, |d, value| {
                d.child(gpui_component::live_region::LiveRegion::new("choice", value)
                    .absolute().size_0().overflow_hidden())
            }))
    }
}

const TRACK: [f32; 2] = [46., 26.];
const KNOB: f32 = 20.;
const THUMB: f32 = 18.;

impl RenderOnce for Toggle {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let on = self.on;
        let motion = window.use_keyed_state((self.id.clone(), "motion"), cx, |_, _| {
            Rc::new(RefCell::new(Motion::at_rest(if on { 1. } else { 0. })))
        });
        let motion = motion.read(cx).clone();
        let (on_change, on_white) = (self.on_change, self.on_white);
        let key = (self.id.clone(), "switch-focus");
        let focus = window.use_keyed_state(key, cx, |_, cx| cx.focus_handle()).read(cx).clone();
        BaseSwitch::new(self.id)
            .track_focus(&focus)
            .checked(on)
            .accessibility_label(self.name.clone())
            .on_change(move |next, _, window, cx| on_change(next, window, cx))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(13.))
            .when(focus.is_focused(window) && window.last_input_was_keyboard(), |s| s.child(ring(13.)))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        let at = motion.borrow_mut().to(if on { 1. } else { 0. }, 0.34, 0.80, window, cx);
                        let lit = at.clamp(0., 1.);
                        let corners = Corners::all(bounds.size.height / 2.);
                        let (track, knob) =
                            if on_white { (theme::INK, theme::TEXT) } else { (theme::TEXT, theme::INK) };
                        window.paint_quad(gpui::fill(bounds, white(0.15 * (1. - lit))).corner_radii(corners));
                        window.paint_quad(gpui::fill(bounds, Hsla::from(track).opacity(lit)).corner_radii(corners));
                        let margin = TRACK[1] / 2.;
                        let center =
                            bounds.origin + point(px(margin + at * (TRACK[0] - 2. * margin)), bounds.size.height / 2.);
                        // White while off, and whatever shows on the lit track after that.
                        let knob = Hsla::from(if lit > 0.5 { knob } else { theme::TEXT });
                        paint_knob(center, KNOB, knob, 4. * lit * (1. - lit), window);
                    },
                )
                .flex_none()
                .w(px(TRACK[0]))
                .h(px(TRACK[1])),
            )
    }
}

/// A slider: a dark groove, a white fill and a drop that swells while held.
#[derive(IntoElement)]
pub struct Knob {
    field: &'static str,
    state: Entity<SliderState>,
    name: SharedString,
}

impl Knob {
    pub fn new(field: &'static str, state: &Entity<SliderState>, name: impl Into<SharedString>) -> Knob {
        Knob { field, state: state.clone(), name: name.into() }
    }
}

impl RenderOnce for Knob {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.state.entity_id();
        let at = self.state.read(cx).percentage().end;
        // Saving a step reloads the file and replaces the slider entity.
        let key = (gpui::ElementId::from(self.field), "knob-focus");
        let focus = window.use_keyed_state(key, cx, |_, cx| cx.focus_handle()).read(cx).clone();
        let focused = focus.is_focused(window) && window.last_input_was_keyboard();
        let held = window.use_keyed_state(("knob-held", id), cx, |_, _| false);
        let motion = window.use_keyed_state(("knob-motion", id), cx, |_, _| Rc::new(RefCell::new(Motion::default())));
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
        // The slider owns left and right. Up and down leave the row.
        div().flex_1().capture_key_down(|event, window, cx| {
            if matches!(event.keystroke.key.as_str(), "up" | "down") {
                super::controller::navigate(event, window, cx);
            }
        }).child(BaseSlider::new(&self.state)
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
                        .h(px(4.))
                        .rounded_full()
                        .bg(theme::INK)
                        .child(div().absolute().left_0().h_full().w(gpui::relative(at)).rounded_full().bg(theme::TEXT))
                        .child(
                            SliderThumb::new(&self.state)
                                .absolute()
                                .top(px(2. - THUMB / 2.))
                                .left(gpui::relative(at))
                                .ml(px(-THUMB / 2.))
                                .size(px(THUMB))
                                .rounded_full()
                                .when(focused, |this| this.child(ring(THUMB / 2.)))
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
                                            paint_knob(bounds.center(), THUMB, white(1.), lens, window);
                                        },
                                    )
                                    .size_full(),
                                ),
                        ),
                ),
            ))
    }
}

/// How long the closing animation runs before the window goes.
pub const CLOSE: Duration = Duration::from_millis(150);
