//! The overlay page: a live HUD preview and its controls.

use std::{
    sync::{Arc, LazyLock},
    time::Instant,
};

use gpui::{
    AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement, RenderImage,
    StatefulInteractiveElement as _, Styled, StyledImage as _, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    slider::{SliderEvent, SliderState},
};
use gpui_kit_assets::IconName;
use rust_i18n::t;

use super::{
    Menu, hud,
    material::{Knob, Toggle},
    widgets,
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

    pub(super) fn overlay_page(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        let slider_row = |label: &str, state: &gpui::Entity<SliderState>, value: u32| {
            let name = t!(label).into_owned();
            widgets::setting_row(
                name.clone(),
                None,
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(div().w(px(160.)).child(Knob::new(state, name)))
                    .child(div().w(px(48.)).whitespace_nowrap().font_features(theme::tabular()).child(format!("{value}%"))),
            )
        };

        // The preview draws the real HUD at the chosen corner.
        let card = self.state.read(cx).card.is_some();
        let mut metrics = sample();
        if card {
            metrics.load = Load { percent: Some(97), celsius: Some(64), watts: Some(231) };
        }
        let (h, v) = cfg.position.anchor();
        let now = Instant::now();
        let preview = div()
            .relative()
            .flex_none()
            .h(hud::window_size(&metrics, &cfg, now).height.max(px(220.)))
            .rounded(px(18.))
            .overflow_hidden()
            .child(gpui::img(horizon()).absolute().inset_0().size_full().object_fit(gpui::ObjectFit::Cover))
            .p(px(hud::MARGIN))
            .flex()
            .flex_col()
            .when(h == 0, |d| d.items_start())
            .when(h == 1, |d| d.items_center())
            .when(h == 2, |d| d.items_end())
            .when(v == 0, |d| d.justify_start())
            .when(v == 1, |d| d.justify_center())
            .when(v == 2, |d| d.justify_end())
            .child(hud::hud(&metrics, &cfg, now));

        let style = widgets::segmented(
            "style",
            &[
                (HudStyle::Pill, t!("overlay.pill").into_owned().into()),
                (HudStyle::Card, t!("overlay.card").into_owned().into()),
            ],
            cfg.style,
            {
                let menu = cx.entity().downgrade();
                move |style, _, cx| {
                    let _ = menu.update(cx, |menu, cx| menu.edit_hud(|h| h.style = style, cx));
                }
            },
            (&self.liquid("style"), &self.scene),
            cx,
        );

        let grid = div().flex().flex_col().gap(px(4.)).children((0..3).map(|row| {
            div().flex().gap(px(4.)).children((0..3).map(|column| {
                match Position::GRID[row * 3 + column] {
                    None => div().size(px(36.)).into_any_element(),
                    Some(position) => {
                        let chosen = position == cfg.position;
                        widgets::ghost(("position", row * 3 + column), chosen, cx)
                            .size(px(36.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(if chosen { theme::TEXT } else { theme::PANEL_BORDER })
                            .accessibility_label(widgets::tr(&key("position", position)))
                            .tooltip(widgets::tr(&key("position", position)))
                            .when(chosen, |b| b.child(IconName::Check))
                            .on_click(cx.listener(move |menu, _, _, cx| menu.edit_hud(|h| h.position = position, cx)))
                            .into_any_element()
                    }
                }
            }))
        }));

        let accents = div().flex().gap(px(8.)).children(Accent::ALL.into_iter().enumerate().map(|(i, accent)| {
            let chosen = accent == cfg.accent;
            let name = widgets::tr(&key("accent", accent));
            widgets::ghost(("accent", i), false, cx)
                .size(px(36.))
                .rounded_full()
                .accessibility_label(name.clone())
                .tooltip(name)
                .child(
                    div()
                        .size(px(28.))
                        .rounded_full()
                        .bg(theme::accent(accent))
                        .text_color(theme::INK)
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(chosen, |d| d.child(IconName::Check)),
                )
                .on_click(cx.listener(move |menu, _, _, cx| menu.edit_hud(|h| h.accent = accent, cx)))
        }));

        let toggle = |id: &'static str, label: &str, on: bool, apply: fn(&mut Hud, bool), cx: &mut Context<Self>| {
            let name = t!(label).into_owned();
            widgets::setting_row(
                name.clone(),
                None,
                Toggle::new(id, on, name, {
                    let menu = cx.entity().downgrade();
                    move |on, _, cx| {
                        let _ = menu.update(cx, |menu, cx| menu.edit_hud(|h| apply(h, on), cx));
                    }
                }),
            )
        };

        let appearance = widgets::card()
            .flex_1()
            .min_w_0()
            .child(widgets::setting_row(t!("overlay.style").into_owned(), None, style))
            .child(widgets::setting_row(t!("overlay.position").into_owned(), None, grid))
            .child(slider_row("overlay.scale", &scale, cfg.scale))
            .child(slider_row("overlay.opacity", &opacity, cfg.opacity))
            .child(widgets::setting_row(t!("overlay.accent").into_owned(), None, accents));
        let metrics = widgets::card()
            .w(px(240.))
            .flex_none()
            .child(widgets::heading(t!("overlay.metrics").into_owned()))
            .child(toggle("m-fps", "FPS", cfg.fps, |h, on| h.fps = on, cx))
            .child(toggle("m-multiplier", "metric.multiplier", cfg.multiplier, |h, on| h.multiplier = on, cx))
            .child(toggle("m-cost", "metric.cost", cfg.cost, |h, on| h.cost = on, cx))
            .child(toggle("m-resolution", "metric.resolution", cfg.resolution, |h, on| h.resolution = on, cx))
            .child(toggle("m-chart", "overlay.chart", cfg.chart, |h, on| h.chart = on, cx))
            .when(card, |list| list.child(toggle("m-gpu", "GPU", cfg.gpu, |h, on| h.gpu = on, cx)));

        div()
            .id("overlay-page")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(div().flex().flex_none().items_center().justify_between()
                .child(widgets::title(t!("overlay.title").into_owned()))
                .child(widgets::caption(t!("metric.sample").into_owned()).bg(theme::PANEL).rounded_full().px(px(12.)).py(px(4.))))
            .child(preview)
            .child(widgets::caption(t!("overlay.note").into_owned()))
            .child(div().flex().flex_none().items_start().gap(px(16.)).child(appearance).child(metrics))
    }
}
