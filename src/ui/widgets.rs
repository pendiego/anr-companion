//! The components of the design system that gpui-component does not have.

use gpui::{
    AnyElement, App, BoxShadow, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    Icon,
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
};
use gpui_kit_assets::IconName;
use rust_i18n::t;

use super::material::{Liquid, Plate};
use crate::theme;

/// An owned translation of a key built at run time.
pub fn tr(key: &str) -> String {
    t!(key).into_owned()
}

/// A slab of glass: a bright edge, and light along the inside of it.
pub fn surface(radius: f32) -> Div {
    let light = |alpha| gpui::hsla(0., 0., 1., alpha);
    div().bg(theme::SURFACE).border_1().border_color(theme::BORDER).rounded(px(radius)).shadow(vec![
        BoxShadow::new(px(0.), px(1.), light(0.20)).blur_radius(px(1.)).inset(),
        BoxShadow::new(px(0.), px(0.), light(0.07)).blur_radius(px(20.)).inset(),
    ])
}

/// White glass, for what is on.
pub fn bright(radius: f32) -> Div {
    div().bg(theme::bright()).text_color(theme::INK).rounded(px(radius))
}

/// A slab with a title. What goes in it is one [`setting_row`] after another, each under a [`line`].
pub fn card(title: impl Into<SharedString>) -> Div {
    surface(20.).flex_none().p(px(18.)).flex().flex_col().gap(px(12.)).child(section(title))
}

pub fn line() -> Div {
    div().flex_none().w_full().h(px(1.)).bg(theme::LINE)
}

/// The name of a page and what there is to know about it.
pub fn page_title(text: impl Into<SharedString>, help: impl Into<SharedString>) -> Div {
    div()
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(div().text_size(px(26.)).line_height(px(31.)).font_weight(FontWeight::BOLD).child(text.into()))
        .child(caption(help))
}

pub fn title(text: impl Into<SharedString>) -> Div {
    div().text_size(px(20.)).line_height(px(26.)).font_weight(FontWeight::BOLD).child(text.into())
}

pub fn section(text: impl Into<SharedString>) -> Div {
    div().text_size(px(16.)).line_height(px(20.)).font_weight(FontWeight::SEMIBOLD).child(text.into())
}

pub fn label(text: impl Into<SharedString>) -> Div {
    div().text_size(px(14.)).line_height(px(17.)).font_weight(FontWeight::SEMIBOLD).child(text.into())
}

pub fn caption(text: impl Into<SharedString>) -> Div {
    div().text_size(px(13.)).line_height(px(18.)).text_color(theme::MUTED).child(text.into())
}

/// The smallest text: help under a label.
pub fn hint(text: impl Into<SharedString>) -> Div {
    div().text_size(px(12.)).line_height(px(15.)).text_color(theme::FAINT).child(text.into())
}

/// Label and explanation on the left, control on the right.
pub fn setting_row(name: impl Into<SharedString>, help: Option<SharedString>, control: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .min_h(px(34.))
        .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.)).child(label(name)).children(help.map(hint)))
        .child(div().flex_none().flex().items_center().gap(px(8.)).child(control))
}

/// One thing to know, in a dark pill. Long text makes it a taller slab.
pub fn notice(icon: IconName, text: impl Into<SharedString>) -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(10.))
        .min_h(px(42.))
        .px(px(14.))
        .py(px(5.))
        .rounded(px(21.))
        .bg(theme::WELL)
        .border_1()
        .border_color(theme::BORDER)
        .text_size(px(13.))
        .line_height(px(18.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(Icon::new(icon).size(px(16.)).flex_none())
        .child(div().flex_1().min_w_0().py(px(6.)).child(text.into()))
}

/// What went wrong, in a dialog.
pub fn alert(text: impl Into<SharedString>) -> Div {
    notice(IconName::TriangleAlert, text).rounded(px(14.)).bg(theme::TEXT).text_color(theme::INK)
}

/// The body of a dialog.
pub fn dialog(text: impl Into<SharedString>) -> Div {
    div()
        .relative()
        .flex()
        .flex_col()
        .gap(px(12.))
        .p(px(24.))
        .rounded(px(28.))
        .bg(theme::SURFACE_STRONG)
        .border_1()
        .border_color(theme::BORDER_STRONG)
        .font_family(theme::FONT)
        .text_size(px(13.))
        .line_height(px(18.))
        .child(title(text))
}

/// The buttons at the end of a dialog.
pub fn buttons() -> Div {
    div().flex_none().flex().flex_wrap().justify_end().gap(px(10.))
}

/// A glass button. `build` adds the label, icon and action. `bright` marks the main action.
pub fn plate<E: IntoElement>(
    id: impl Into<gpui::ElementId>,
    bright: bool,
    height: f32,
    cx: &App,
    build: impl FnOnce(Button) -> E,
) -> Plate {
    let id = id.into();
    // The glass underneath shows hover and press.
    let radius = height / 2.;
    let button = ghost(id.clone(), bright, cx).h(px(height)).px(px(16.)).rounded(px(radius));
    Plate::new(id, radius, bright, build(button))
}

/// gpui-component picks the size of a button's text on its own, too small for this design.
pub trait Labelled {
    fn labelled(self, size: f32, label: impl Into<SharedString>) -> Self;
}

impl Labelled for Button {
    fn labelled(self, size: f32, label: impl Into<SharedString>) -> Button {
        let label = label.into();
        self.accessibility_label(label.clone())
            .child(div().min_w_0().text_size(px(size)).whitespace_nowrap().text_ellipsis().child(label))
    }
}

/// A transparent button. `ink` is for what lies on white.
pub fn ghost(id: impl Into<gpui::ElementId>, ink: bool, cx: &App) -> Button {
    let color = if ink { theme::INK } else { theme::TEXT };
    let variant = ButtonCustomVariant::new(cx).foreground(color.into()).hover_foreground(color.into());
    Button::new(id).custom(variant).font_weight(FontWeight::SEMIBOLD)
}

/// A line of a menu: it lights up under the pointer.
pub fn item(id: impl Into<gpui::ElementId>, icon: IconName, name: impl Into<SharedString>, cx: &App) -> Button {
    let variant = ButtonCustomVariant::new(cx).foreground(theme::TEXT.into()).hover(theme::LINE.into());
    let name = name.into();
    let text = div().min_w_0().text_size(px(13.)).truncate().child(name.clone());
    let line = div().w_full().flex().items_center().gap(px(10.)).child(Icon::new(icon).size(px(15.))).child(text);
    let button = Button::new(id).custom(variant).h(px(36.)).w_full().px(px(10.)).rounded(px(12.));
    button.accessibility_label(name).child(line)
}

/// A pill to turn something on, or to pick one of many. White is on; `check` also says it with a mark.
pub fn chip(id: impl Into<gpui::ElementId>, on: bool, check: bool, cx: &App) -> Button {
    let (fill, hover, text) =
        if on { (theme::TEXT, theme::TEXT, theme::INK) } else { (theme::SURFACE, theme::BORDER, theme::TEXT) };
    let variant = ButtonCustomVariant::new(cx)
        .foreground(text.into())
        .hover_foreground(text.into())
        .hover(hover.into())
        .active(hover.into());
    Button::new(id)
        .custom(variant)
        .font_weight(FontWeight::SEMIBOLD)
        .h(px(32.))
        .px(px(14.))
        .rounded(px(16.))
        // Only the resting colour is diluted by the variant.
        .bg(fill)
        .aria_selected(on)
        .when(on && check, |chip| chip.icon(IconName::Check))
}

/// A groove of mutually exclusive choices. A white drop flows to the chosen one. `fill` shares out all the width.
pub fn segmented<T: Copy + PartialEq + 'static>(
    id: &'static str,
    name: String,
    options: &[(T, SharedString)],
    selected: Option<T>,
    fill: bool,
    on_select: impl Fn(T, &mut Window, &mut App) + Clone + 'static,
    liquid: &Liquid,
    cx: &App,
) -> AnyElement {
    let values: Vec<_> = options.iter().map(|o| o.0).collect();
    let pick = on_select.clone();
    let value = options.iter().find(|o| Some(o.0) == selected).map(|o| o.1.clone());
    let control = div()
        .id(format!("choices-{id}"))
        .role(gpui::Role::RadioGroup)
        .aria_label(name)
        .aria_orientation(gpui::Orientation::Horizontal)
        .when_some(value.clone(), |d, text| d.aria_value(text))
        .on_key_down(move |event, window, cx| {
            let key = event.keystroke.key.as_str();
            if event.keystroke.modifiers.modified() {
                return;
            }
            // Enter must not submit the dialog while choosing a version.
            if key == "enter" {
                cx.stop_propagation();
            }
            if !matches!(key, "left" | "right") {
                return;
            }
            let at = values.iter().position(|v| Some(*v) == selected);
            let next = if key == "left" { at.and_then(|i| i.checked_sub(1)) } else { Some(at.map_or(0, |i| i + 1)) };
            if let Some(&value) = next.and_then(|i| values.get(i)) {
                pick(value, window, cx);
            }
            cx.stop_propagation();
        })
        .relative()
        .flex_none()
        .flex()
        .gap(px(4.))
        .p(px(4.))
        .rounded(px(20.))
        .bg(theme::WELL)
        .when(fill, |d| d.w_full())
        .child(liquid.body(16., true))
        .children(options.iter().enumerate().map(|(i, (value, label))| {
            let (value, on_select) = (*value, on_select.clone());
            let chosen = Some(value) == selected;
            div().relative().when(fill, |d| d.flex_1().min_w_0()).when(chosen, |d| d.child(liquid.mark())).child(
                ghost((id, i), chosen, cx).tab_stop(false)
                    .h(px(32.))
                    .px(px(if fill { 4. } else { 16. }))
                    .when(fill, |b| b.w_full())
                    .rounded(px(16.))
                    .role(gpui::Role::RadioButton)
                    .toggled(chosen)
                    .labelled(13., label.clone())
                    .on_click(move |_, window, cx| on_select(value, window, cx)),
            )
        }));
    super::material::FocusFrame { id, control, radius: 20., value }.into_any_element()
}

/// Nothing to show: a cover without a game, why, and the way out.
pub fn empty(icon: IconName, name: String, help: String, way_out: impl IntoElement) -> Div {
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(12.))
        .child(
            div()
                .w(px(96.))
                .h(px(128.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(18.))
                .bg(theme::SURFACE)
                .border_1()
                .border_dashed()
                .border_color(theme::BORDER_STRONG)
                .child(Icon::new(icon).size(px(32.))),
        )
        .child(title(name))
        .child(caption(help))
        .child(way_out)
}

/// A key as it looks on a keyboard.
pub fn key_cap(text: impl Into<SharedString>) -> Div {
    bright(9.)
        .flex_none()
        .h(px(18.))
        .px(px(6.))
        .flex()
        .items_center()
        .text_size(px(10.))
        .font_weight(FontWeight::BOLD)
        .child(text.into())
}

/// A bar that fills up, `amount` from 0 to 1.
pub fn progress(amount: f32) -> Div {
    div()
        .flex_none()
        .w_full()
        .h(px(6.))
        .rounded_full()
        .bg(theme::BORDER)
        .child(div().h_full().w(gpui::relative(amount.clamp(0., 1.))).rounded_full().bg(theme::TEXT))
}
