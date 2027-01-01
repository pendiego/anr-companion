//! The panel at the side of a running game: its numbers, and what one changes while playing.

use gpui::{
    AnyElement, Context, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::Icon;
use gpui_kit_assets::IconName;
use rust_i18n::t;

use super::{
    Menu, games, hud,
    widgets::{self, Labelled as _},
};
use crate::{
    game::{self, Control, Field, Group},
    hotkeys::Action,
    theme,
};

fn small(text: String) -> Div {
    div().text_size(px(11.)).line_height(px(14.)).font_weight(FontWeight::MEDIUM).text_color(theme::MUTED).child(text)
}

impl Menu {
    pub(super) fn quick_panel(&mut self, compact: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let Some(game) = self.selected.as_ref().and_then(|id| state.game(id)).cloned() else { return div() };
        let pad = state.pad;
        let version = state.config.games.get(&game.id).and_then(|known| known.version.clone());
        let metrics = state.current.as_ref().filter(|current| current.0 == game.id).map(|_| state.metrics.clone());
        let metrics = metrics.unwrap_or_default();
        let active = metrics.has_data() && metrics.warning.is_none();
        let accent = theme::accent(state.config.hud.accent);
        let here = state.hud_enabled(&game.id);
        let shortcuts = state.config.shortcuts.clone();
        let vendor = state.card.as_ref().map(|card| card.vendor);

        let status = t!(if active { "quick.active" } else { "quick.inactive" }).into_owned();
        let status = version.map_or_else(|| status.clone(), |version| format!("{status} · {version}"));
        let dot = div().flex_none().size(px(6.)).rounded_full().border_1().border_color(theme::TEXT);
        let header = div()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(widgets::title(game.name.clone()).text_size(px(18.)).line_height(px(24.)).truncate())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(dot.when(active, |d| d.bg(theme::TEXT)))
                            .child(small(status)),
                    ),
            )
            .child(widgets::plate("dismiss", false, 36., cx, |button| {
                button
                    .px(px(12.))
                    .map(|b| match pad {
                        Some(kind) => b.child(super::controller::back(kind))
                            .labelled(11., t!("close").into_owned()),
                        None => b.icon(IconName::X).labelled(11., "Esc"),
                    })
                    .accessibility_label(t!("close").into_owned())
                    .on_click(cx.listener(|menu, _, window, cx| menu.dismiss(window, cx)))
            }));

        let mut metrics = metrics;
        if compact {
            metrics.history.clear();
        }
        let performance = if metrics.has_data() {
            hud::live(&metrics, accent, cx).when(compact, |d| d.p(px(7.)).gap(px(4.))).into_any_element()
        } else {
            let reason = metrics.warning.as_ref().map_or_else(
                || t!("hud.waiting").into_owned(),
                |reason| t!("warning.inactive", reason = reason).into_owned(),
            );
            widgets::notice(IconName::PowerOff, reason).into_any_element()
        };

        let fields: Vec<&'static Field> = game::fields(game.kind).filter(|field| field.suits(vendor)).collect();
        let features = div().flex_none().flex().gap(px(8.)).children(
            fields.iter()
                .filter(|field| field.group == Group::Features).map(|field| self.tile(&game.id, field, compact, cx)),
        );
        let press = |action: Action, icon: IconName, label: &str, key: &str, cx: &mut Context<Self>| {
            let chord = key.to_owned();
            let live = action == Action::OptiMenu;
            widgets::plate(action.id(), false, if live { 28. } else { 44. }, cx, |button| {
                button
                    .when(!live, |b| b.w_full())
                    .when(live, |b| b.px(px(10.)))
                    .text_size(px(12.))
                    .icon(icon)
                    .labelled(12., t!(label).into_owned())
                    .child(small(key.to_owned()))
                    .on_click(cx.listener(move |menu, _, window, cx| {
                        // ANR only listens to its keys, and only while the game has the keyboard.
                        menu.state.update(cx, |state, _| state.press = Some(chord.clone()));
                        menu.dismiss(window, cx);
                    }))
            })
        };
        let live = active && game.kind.is_optiscaler() && !shortcuts.opti_menu.is_empty();
        let mut adjust = live.then(|| {
            press(Action::OptiMenu, IconName::SlidersHorizontal, "quick.live", &shortcuts.opti_menu, cx)
        });

        let limit = fields.iter().find(|field| matches!(field.id, "multiplier" | "max_generated")).and_then(|field| {
            let Control::Choice(options) = field.control else { return None };
            let now = self.values.get(field.id).and_then(|value| value.as_deref());
            let options: Vec<(&'static str, SharedString)> = options
                .iter()
                .filter(|option| field.offers(option.0, vendor) || now == Some(option.0))
                // Up to seven share a narrow panel: words have a short form.
                .map(|&(value, name)| match name.strip_prefix('@') {
                    Some(key) => (value, widgets::tr(&format!("{key}.short")).into()),
                    None => (value, name.into()),
                })
                .collect();
            let now = options.iter().map(|option| option.0).find(|value| Some(*value) == now);
            let (menu, id, field) = (cx.entity().downgrade(), game.id.clone(), *field);
            let pick = move |value: &'static str, _: &mut Window, cx: &mut gpui::App| {
                let _ = menu.update(cx, |menu, cx| menu.write(&id, field, value, cx));
            };
            let name = widgets::tr(&format!("field.{}.label", field.id));
            let picker =
                widgets::segmented("limit", name.clone(), &options, now, true, pick, &self.liquid("limit"), cx);
            let label = small(name);
            let row = div().flex().items_center().justify_between().child(label).children(adjust.take());
            Some(div().flex_none().flex().flex_col().gap(px(4.)).child(row).child(picker))
        });
        let style = self.style_picker("quick-style", cx);
        let style = self.choice(t!("quick.overlay").into_owned(), style);

        let (icon, record) = match metrics.recording_since {
            Some(_) => (IconName::Square, "quick.stop"),
            None => (IconName::CircleDot, "action.record"),
        };
        let keys = [
            (Action::Record, icon, record, &shortcuts.record),
            (Action::Capture, IconName::Camera, "quick.capture", &shortcuts.capture),
        ];
        let actions = div().flex_none().flex().gap(px(8.)).children(
            keys.into_iter()
                .filter(|(.., key)| active && !key.is_empty())
                .map(|(action, icon, label, key)| {
                    div().flex_1().min_w_0().flex().flex_col().child(press(action, icon, label, key, cx))
                }),
        );
        let everything = widgets::plate("everything", true, 44., cx, |button| {
            button
                .w_full()
                .labelled(14., t!("quick.everything").into_owned())
                .child(Icon::new(IconName::ChevronRight).size(px(16.)))
                .on_click(cx.listener(|menu, _, _, cx| menu.show_everything(cx)))
        });

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(if compact { 6. } else { 12. }))
            .child(header)
            .child(
                div()
                    .id("quick-body")
                    // Leave room for the focus outline outside the first and last controls.
                    .mx(px(-4.)).px(px(4.))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll().track_scroll(&self.scroll)
                    .flex()
                    .flex_col()
                    .gap(px(if compact { 6. } else { 12. }))
                    .child(performance)
                    .child(self.row("features", features))
                    .children(limit.map(|d| self.row("limit", d)))
                    .children(adjust.map(|d| self.row("live", d)))
                    .child(self.row("style", style))
                    .child(small(t!(if live { "quick.live_help" } else { "quick.restart" }).into_owned()))
                    .when(!here, |d| d.child(small(t!("quick.overlay_off").into_owned()))),
            )
            .child(actions)
            .child(everything)
            .children(pad.map(super::controller::hints))
    }

    fn choice(&self, name: String, picker: AnyElement) -> Div {
        div().flex_none().flex().flex_col().gap(px(6.)).child(small(name)).child(picker)
    }

    /// One thing ANR does, as a button that turns it on and off.
    fn tile(&self, id: &str, field: &'static Field, compact: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let on = self.is_on(field);
        let name = widgets::tr(&format!("field.{}.label", field.id));
        let state = t!(if on { "quick.on" } else { "quick.off" }).into_owned();
        let id = id.to_owned();
        let tile = if on { widgets::bright(18.) } else { widgets::surface(18.) };
        let control = tile.id(field.id)
            .flex_1()
            .min_w_0()
            .h(px(if compact { 66. } else { 84. }))
            .p(px(if compact { 7. } else { 12. }))
            .flex()
            .flex_col()
            .justify_between()
            .role(gpui::Role::Switch)
            .aria_label(name)
            .aria_toggled(if on { gpui::Toggled::True } else { gpui::Toggled::False })
            .on_click(cx.listener(move |menu, _, _, cx| menu.turn_field(&id, field, !on, cx)))
            .child(Icon::new(games::feature_icon(field.id)).size(px(18.)))
            .child(
                div()
                    .child(
                        widgets::label(widgets::tr(&format!("field.{}.short", field.id)))
                            .text_size(px(12.))
                            .line_height(px(15.))
                            .truncate(),
                    )
                    .child(
                        widgets::hint(state)
                            .text_size(px(11.))
                            .line_height(px(14.))
                            .when(on, |d| d.text_color(theme::INK_MUTED)),
                    ),
            );
        super::material::FocusFrame { id: field.id, control, radius: 18., value: None }
    }
}
