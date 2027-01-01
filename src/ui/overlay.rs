//! The overlay page: a live HUD preview and its controls.

use std::{
    sync::{Arc, LazyLock},
    time::Instant,
};

use gpui::{
    AnyElement, AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement, RenderImage,
    StatefulInteractiveElement as _, Styled, StyledImage as _, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    Icon,
    slider::{SliderEvent, SliderState},
};
use gpui_kit_assets::IconName;
use rust_i18n::t;

use super::{
    Menu, hud,
    material::Knob,
    widgets::{self, Labelled as _},
};
use crate::{
    config::{Accent, Hud, HudStyle, Position},
    gpu::Load,
    telemetry::Metrics,
    theme,
};

fn key<T: serde::Serialize>(prefix: &str, value: T) -> String {
    let name = serde_json::to_value(value).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
    format!("{prefix}.{name}")
}

/// The landscape that stands in for a game.
pub(super) fn horizon() -> Arc<RenderImage> {
    static HORIZON: LazyLock<Arc<RenderImage>> = LazyLock::new(|| {
        let mut pixels = image::load_from_memory(include_bytes!("../../assets/horizon.jpg")).unwrap().into_rgba8();
        for pixel in pixels.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]))
    });
    HORIZON.clone()
}

/// Example numbers for the preview.
pub fn sample() -> Metrics {
    let mut m = Metrics::default();
    let now = Instant::now();
    for line in [
        "SR feature 1: 2560x1440 to 3840x2160, flags 0x2b",
        "SR feature 1: 120 evaluates, ours 1.400 ms GPU",
        "GPU ms (medians): frame in 0.6 pair 1.1, per generated frame phase 0.5 out 0.3, 4X",
        "pacing: 600 real frames in 10.0 s, interval median 16.6 p99 22.0 max 30.0 ms",
    ] {
        m.parse_line(line, now);
    }
    m.history = (0..60).map(|i| 16.6 + ((i * 7) % 11) as f32 * 0.25 - 1.2).collect();
    m.view(now)
}

impl Menu {
    fn edit_hud(&mut self, edit: impl FnOnce(&mut Hud), cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            edit(&mut state.config.hud);
            state.save_config();
            cx.notify();
        });
    }

    /// The overlay's looks, and none at all.
    pub(super) fn style_picker(&mut self, id: &'static str, cx: &mut Context<Self>) -> AnyElement {
        let cfg = self.state.read(cx).config.hud;
        let options = [
            (Some(HudStyle::Minimal), "overlay.minimal"),
            (Some(HudStyle::Pill), "overlay.pill"),
            (Some(HudStyle::Card), "overlay.card"),
            (None, "overlay.hidden"),
        ]
        .map(|(style, name)| (style, t!(name).into_owned().into()));
        let menu = cx.entity().downgrade();
        let pick = move |style: Option<HudStyle>, _: &mut Window, cx: &mut gpui::App| {
            let _ = menu.update(cx, |menu, cx| {
                menu.edit_hud(
                    |hud| {
                        hud.hidden = style.is_none();
                        hud.style = style.unwrap_or(hud.style);
                    },
                    cx,
                )
            });
        };
        let chosen = Some(cfg.style).filter(|_| !cfg.hidden);
        let name = widgets::tr(if id == "style" { "overlay.appearance" } else { "quick.overlay" });
        widgets::segmented(id, name, &options, Some(chosen), true, pick, &self.liquid(id), cx)
    }

    pub(super) fn overlay_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cfg = self.state.read(cx).config.hud;
        let sliders = self.hud_sliders.get_or_insert_with(|| {
            let mut slider = |min: f32, max: f32, step: f32, value: u32, apply: fn(&mut Hud, u32)| {
                let state = cx.new(|_| SliderState::new().min(min).max(max).step(step).default_value(value as f32));
                let subscription = cx.subscribe(&state, move |menu, _, event: &SliderEvent, cx| {
                    // Live while dragging, so the preview follows.
                    let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
                    let value = value.start().round() as u32;
                    menu.edit_hud(|hud| apply(hud, value), cx);
                });
                (state, subscription)
            };
            [
                slider(80., 160., 5., cfg.scale, |h, v| h.scale = v),
                slider(60., 95., 1., cfg.opacity, |h, v| h.opacity = v),
            ]
        });
        let [scale, opacity] = [sliders[0].0.clone(), sliders[1].0.clone()];
        let slider_row = |label: &'static str, state: &gpui::Entity<SliderState>, value: u32| {
            let name = t!(label).into_owned();
            let number = div().w(px(40.)).text_size(px(13.)).font_features(theme::tabular()).child(format!("{value}%"));
            let slider = div().w(px(140.)).child(Knob::new(label, state, name.clone()));
            widgets::setting_row(name, None, div().flex().items_center().gap(px(10.)).child(slider).child(number))
        };

        // The preview draws the real HUD at the chosen corner.
        let card = self.state.read(cx).card.is_some();
        let mut metrics = sample();
        if card {
            metrics.load = Load { percent: Some(97), celsius: Some(64), watts: Some(231) };
        }
        let sample_tag = div()
            .absolute()
            .left(px(hud::MARGIN))
            .when(cfg.position.anchor() == (0, 2), |d| d.top(px(hud::MARGIN)))
            .when(cfg.position.anchor() != (0, 2), |d| d.bottom(px(hud::MARGIN)))
            .h(px(28.))
            .px(px(10.))
            .flex()
            .items_center()
            .rounded(px(14.))
            .bg(gpui::Rgba { a: 0.8, ..theme::INK })
            .text_size(px(11.))
            .child(t!("metric.sample").into_owned());
        let room = self.room(window);
        // Beside the controls, or above them where there is no room.
        let wide = room > 1000.;
        let shown = hud::window_size(&metrics, &cfg, Instant::now(), cx);
        let preview = div()
            .relative()
            .flex_none()
            .when(wide, |d| d.flex_1().h_full())
            .when(!wide, |d| d.w_full().h(shown.height.max(px(200.))))
            .rounded(px(24.))
            .overflow_hidden()
            .child(
                gpui::img(horizon())
                    .absolute()
                    .inset_0()
                    .size_full()
                    .rounded(px(24.))
                    .object_fit(gpui::ObjectFit::Cover),
            )
            .child(div().absolute().inset_0().rounded(px(24.)).border_1().border_color(theme::BORDER))
            .child(sample_tag)
            .child(
                hud::corner(div().relative().size_full().p(px(hud::MARGIN)), cfg.position.anchor())
                    .when(!cfg.hidden, |d| d.child(hud::hud(&metrics, &cfg, Instant::now(), cx))),
            );

        let grid = div().flex().flex_col().gap(px(4.)).children((0..3).map(|row| {
            div().flex().gap(px(4.)).children((0..3).map(|column| {
                match Position::GRID[row * 3 + column] {
                    None => div().w(px(32.)).h(px(22.)).into_any_element(),
                    Some(position) => {
                        let chosen = position == cfg.position;
                        let name = widgets::tr(&key("position", position));
                        widgets::chip(("position", row * 3 + column), chosen, false, cx)
                            .w(px(32.))
                            .h(px(22.))
                            .px(px(0.))
                            .rounded(px(6.))
                            .accessibility_label(name.clone())
                            .tooltip(name)
                            // Empty, a button would take the size of an icon.
                            .child(div())
                            .on_click(cx.listener(move |menu, _, _, cx| menu.edit_hud(|h| h.position = position, cx)))
                            .into_any_element()
                    }
                }
            }))
        }));

        let accents = div().flex().gap(px(4.)).children(Accent::ALL.into_iter().enumerate().map(|(i, accent)| {
            let chosen = accent == cfg.accent;
            let name = widgets::tr(&key("accent", accent));
            widgets::ghost(("accent", i), true, cx)
                .size(px(26.))
                .px(px(0.))
                .rounded(px(13.))
                .accessibility_label(name.clone())
                .aria_selected(chosen)
                .tooltip(name)
                .child(
                    div()
                        .size(px(22.))
                        .rounded_full()
                        .bg(theme::accent(accent))
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(chosen, |d| d.child(Icon::new(IconName::Check).size(px(14.)))),
                )
                .on_click(cx.listener(move |menu, _, _, cx| menu.edit_hud(|h| h.accent = accent, cx)))
        }));

        let picker = self.style_picker("style", cx);
        let appearance = widgets::card(t!("overlay.appearance").into_owned())
            .child(widgets::line())
            .child(self.row("style", picker))
            .child(widgets::line())
            .child(self.row("position", widgets::setting_row(
                t!("overlay.position").into_owned(),
                Some(t!("overlay.position_help").into_owned().into()),
                grid,
            )))
            .child(widgets::line())
            .child(self.row("scale", slider_row("overlay.scale", &scale, cfg.scale)))
            .child(widgets::line())
            .child(self.row("opacity", slider_row("overlay.opacity", &opacity, cfg.opacity)))
            .child(widgets::line())
            .child(self.row("accent", widgets::setting_row(t!("overlay.accent").into_owned(), None, accents)));

        type Metric = (&'static str, &'static str, bool, fn(&mut Hud));
        let metrics: [Metric; 6] = [
            ("m-fps", "metric.fps", cfg.fps, |h| h.fps ^= true),
            ("m-multiplier", "metric.multiplier", cfg.multiplier, |h| h.multiplier ^= true),
            ("m-cost", "metric.cost", cfg.cost, |h| h.cost ^= true),
            ("m-resolution", "metric.resolution", cfg.resolution, |h| h.resolution ^= true),
            ("m-chart", "overlay.chart", cfg.chart, |h| h.chart ^= true),
            ("m-gpu", "metric.gpu", cfg.gpu, |h| h.gpu ^= true),
        ];
        let metrics = metrics.into_iter().filter(|metric| card || metric.0 != "m-gpu").map(|(id, name, on, flip)| {
            widgets::chip(id, on, true, cx)
                .labelled(13., t!(name).into_owned())
                .on_click(cx.listener(move |menu, _, _, cx| menu.edit_hud(flip, cx)))
        });
        let metrics = widgets::card(t!("overlay.metrics").into_owned())
            .child(div().flex().flex_wrap().gap(px(8.)).children(metrics))
            // The resolution, the chart and the card's load only fit there.
            .when(cfg.style != HudStyle::Card, |d| d.child(widgets::hint(t!("overlay.metrics_help").into_owned())));

        let controls = div().flex().flex_col().gap(px(12.)).child(appearance)
            .when(cfg.style != HudStyle::Minimal, |d| d.child(self.row("metrics", metrics)));
        let body = div().id("overlay-body").flex_1().min_h_0().flex().gap(px(16.));
        let body = if wide {
            body.child(preview)
                .child(controls.id("overlay-controls").flex_none().w(px(432.)).h_full()
                    .overflow_y_scroll().track_scroll(&self.scroll))
        } else {
            body.flex_col().overflow_y_scroll().track_scroll(&self.scroll).child(preview).child(controls.flex_none())
        };
        div()
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(13.))
            .child(widgets::page_title(t!("overlay.title").into_owned(), t!("overlay.note").into_owned()))
            .child(body)
    }
}
