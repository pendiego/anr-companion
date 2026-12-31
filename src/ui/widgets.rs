//! The few pieces gpui-component does not have.

use gpui::{
    AnyElement, App, BoxShadow, Div, FontWeight, IntoElement, ParentElement, SharedString, Styled,
    Window, div, linear_color_stop, linear_gradient, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    Icon, Selectable as _,
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
};

use gpui_kit_assets::IconName;
use rust_i18n::t;

use super::material::{self, Liquid, Plate, Scene};
use crate::theme;

/// An owned translation of a key built at run time.
pub fn tr(key: &str) -> String {
    t!(key).into_owned()
}

/// Content on the glass: a faint slab whose top edge catches the light.
pub fn card() -> Div {
    div()
        .bg(linear_gradient(180., linear_color_stop(theme::CARD_TOP, 0.), linear_color_stop(theme::CARD, 1.)))
        .shadow(vec![BoxShadow::new(px(0.), px(1.), theme::PANEL_BORDER.into()).inset()])
        .rounded(px(18.))
        .p(px(16.))
        .flex()
        .flex_col()
}

pub fn title(text: impl Into<SharedString>) -> Div {
    div().text_size(px(28.)).line_height(px(36.)).font_weight(FontWeight::SEMIBOLD).child(text.into())
}

pub fn caption(text: impl Into<SharedString>) -> Div {
    div().text_size(px(13.)).line_height(px(20.)).text_color(theme::MUTED).child(text.into())
}

pub fn heading(text: impl Into<SharedString>) -> Div {
    div().text_size(px(13.)).line_height(px(20.)).font_weight(FontWeight::SEMIBOLD).text_color(theme::MUTED).child(text.into())
}

/// A 52 px row: label and explanation on the left, control on the right.
pub fn setting_row(label: impl Into<SharedString>, help: Option<SharedString>, control: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .min_h(px(52.))
        .py(px(4.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().line_height(px(20.)).font_weight(FontWeight::MEDIUM).child(label.into()))
                .when_some(help, |this, help| this.child(caption(help))),
        )
        .child(div().flex_none().flex().items_center().gap(px(8.)).child(control))
}

/// One big number on its own pane of glass.
pub fn metric_card(label: impl Into<SharedString>, value: impl Into<SharedString>, icon: IconName) -> Div {
    div()
        .flex_1()
        // Narrow windows wrap the cards 2×2 instead of clipping them.
        .min_w(px(140.))
        .relative()
        .bg(linear_gradient(180., linear_color_stop(theme::SELECTED, 0.), linear_color_stop(theme::CARD, 1.)))
        .shadow(vec![BoxShadow::new(px(0.), px(-12.), gpui::hsla(0., 0., 1., 0.07)).blur_radius(px(20.)).inset()])
        .rounded(px(18.))
        .p(px(16.))
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(px(13.))
                .line_height(px(20.))
                .text_color(theme::MUTED)
                .child(Icon::new(icon).size(px(16.)))
                .child(label.into()),
        )
        .child(
            div()
                .text_size(px(28.))
                .line_height(px(40.))
                .font_weight(FontWeight::SEMIBOLD)
                .font_features(theme::tabular())
                .whitespace_nowrap()
                .child(value.into()),
        )
        .child(material::static_rim(18., 0.6))
}

/// A glass button. `build` adds the label, icon and action. `bright` marks the main action.
pub fn plate<E: IntoElement>(
    id: &'static str,
    bright: bool,
    height: f32,
    cx: &App,
    build: impl FnOnce(Button) -> E,
) -> Plate {
    // The glass underneath shows hover and press.
    let variant = ButtonCustomVariant::new(cx).foreground(if bright { theme::INK } else { theme::TEXT }.into());
    let radius = height / 2.;
    let button = Button::new(id).custom(variant).h(px(height)).px(px(height * 0.4)).rounded(px(radius));
    Plate::new(id, radius, bright, build(button))
}

/// A transparent button that looks selected with a lighter glass, never by colour alone.
pub fn ghost(id: impl Into<gpui::ElementId>, selected: bool, cx: &App) -> Button {
    let variant = ButtonCustomVariant::new(cx)
        .color(if selected { theme::SELECTED.into() } else { gpui::transparent_black() })
        .foreground(theme::TEXT.into())
        .hover(if selected { theme::SELECTED.into() } else { theme::HOVER.into() })
        .active(theme::SELECTED.into());
    Button::new(id).custom(variant).selected(selected)
}

/// A pill of mutually exclusive choices. A drop of glass flows to the chosen one, which is also checked.
pub fn segmented<T: Copy + PartialEq + 'static>(
    id: &'static str,
    options: &[(T, SharedString)],
    selected: T,
    on_select: impl Fn(T, &mut Window, &mut App) + Clone + 'static,
    (liquid, scene): (&Liquid, &Scene),
    cx: &App,
) -> AnyElement {
    div()
        .relative()
        .flex()
        .gap(px(4.))
        .p(px(4.))
        .rounded(px(22.))
        .bg(gpui::hsla(0., 0., 0., 0.28))
        .child(liquid.body(id, scene, 18.))
        .children(options.iter().enumerate().map(|(i, (value, label))| {
            let (value, on_select) = (*value, on_select.clone());
            let chosen = value == selected;
            div().relative().when(chosen, |d| d.child(liquid.mark())).child(
                ghost((id, i), false, cx)
                    .h(px(36.))
                    .px(px(16.))
                    .rounded(px(18.))
                    .when(chosen, |b| b.icon(IconName::Check))
                    .label(label.clone())
                    .on_click(move |_, window, cx| on_select(value, window, cx)),
            )
        }))
        .into_any_element()
}
