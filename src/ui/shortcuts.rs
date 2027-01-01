//! The shortcuts page: click a field, press the key.

use gpui::{
    Context, Div, FontWeight, InteractiveElement as _, IntoElement, Keystroke, ParentElement,
    StatefulInteractiveElement as _, Styled, div, prelude::FluentBuilder as _, px,
};
use gpui_component::Icon;
use gpui_kit_assets::IconName;
use rust_i18n::t;

use super::{
    Menu,
    material::Plate,
    widgets::{self, Labelled as _},
};
use crate::{
    hotkeys::{self, Action},
    theme,
};

fn icon(action: Action) -> IconName {
    match action {
        Action::ToggleHud => IconName::Eye,
        Action::OpenMenu => IconName::PanelRightOpen,
        Action::Record => IconName::CircleDot,
        Action::Capture => IconName::Camera,
        Action::Compare => IconName::Columns2,
        Action::OptiMenu => IconName::SlidersHorizontal,
    }
}

fn name(action: Action) -> String {
    widgets::tr(&format!("action.{}", action.id()))
}

impl Menu {
    fn start_capture(&mut self, action: Action, cx: &mut Context<Self>) {
        self.capturing = Some(action);
        // Global hotkeys would swallow the very keys being captured.
        self.state.update(cx, |state, cx| {
            state.capturing = true;
            cx.notify();
        });
        cx.notify();
    }

    pub(super) fn stop_capture(&mut self, cx: &mut Context<Self>) {
        if self.capturing.take().is_some() {
            self.state.update(cx, |state, cx| {
                state.capturing = false;
                cx.notify();
            });
        }
        cx.notify();
    }

    /// Esc cancels, Backspace clears, anything else is the new shortcut.
    pub(super) fn capture(&mut self, stroke: &Keystroke, cx: &mut Context<Self>) {
        let Some(action) = self.capturing else { return };
        let modifiers = stroke.modifiers;
        let value = match stroke.key.as_str() {
            "escape" if !modifiers.modified() => return self.stop_capture(cx),
            "backspace" if !modifiers.modified() => String::new(),
            key => match hotkeys::chord(modifiers.control, modifiers.alt, modifiers.shift, key) {
                Some(value) => value,
                // A modifier alone: keep waiting.
                None => return,
            },
        };
        let result = self.state.update(cx, |state, cx| {
            cx.notify();
            state.set_shortcut(action, &value)
        });
        if let Err(other) = result {
            let key = value.rsplit('+').next().unwrap_or_default();
            self.tell(t!("shortcuts.conflict", key = key, action = name(other)).into_owned(), true, cx);
        }
        self.stop_capture(cx);
    }

    /// What an action is, and the key that does it, to click and change.
    fn shortcut(&self, action: Action, cx: &mut Context<Self>) -> Div {
        let state = self.state.read(cx);
        let waiting = self.capturing == Some(action);
        let taken = state.hotkey_failed.contains(&action);
        let value = state.config.shortcuts.get(action);
        let text = if waiting {
            t!("shortcuts.press").into_owned()
        } else if value.is_empty() {
            t!("shortcuts.none").into_owned()
        } else {
            value.replace('+', " + ")
        };
        let button = widgets::ghost(action.id(), !waiting, cx)
            .w_full()
            .h(px(48.))
            .rounded(px(14.))
            .font_weight(FontWeight::BOLD)
            .labelled(if waiting { 14. } else { 17. }, text.clone())
            .accessibility_label(format!("{}: {text}", name(action)))
            .on_click(cx.listener(move |menu, _, _, cx| menu.start_capture(action, cx)));
        let key = Plate::new(action.id(), 14., !waiting, button);
        widgets::surface(20.)
            .relative()
            .flex_1()
            .min_w_0()
            .h(px(180.))
            .p(px(17.))
            .flex()
            .flex_col()
            .justify_between()
            .child(Icon::new(icon(action)).size(px(22.)))
            .child(
                div()
                    .child(widgets::label(name(action)).text_size(px(15.)))
                    .when(taken, |d| d.child(widgets::hint(t!("shortcuts.taken").into_owned()))),
            )
            .child(if waiting { key.well() } else { key })
            .when(waiting, |d| {
                d.child(div().absolute().inset(px(-1.)).rounded(px(20.)).border_2().border_color(theme::TEXT))
            })
    }

    pub(super) fn shortcuts_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let controller = self.windows.then(|| {
            let state = self.state.clone();
            let enabled = state.read(cx).config.controller;
            let name = t!("shortcuts.controller").into_owned();
            let toggle = super::material::Toggle::new("controller", enabled, name.clone(), move |on, _, cx| {
                state.update(cx, |s, cx| {
                    s.config.controller = on;
                    s.save_config();
                    cx.notify();
                });
            });
            widgets::surface(20.).flex_none().p(px(16.)).flex().flex_col().gap(px(6.))
                .child(widgets::setting_row(name, Some(t!("shortcuts.hold").into_owned().into()), toggle))
                .child(super::controller::chord(crate::pad::PadKind::Xbox))
                .child(super::controller::chord(crate::pad::PadKind::PlayStation))
                .child(widgets::caption(t!("shortcuts.pad_warning").into_owned()))
        });
        let rows = Action::ALL.chunks(3).enumerate().map(|(i, row)| {
            let keys = div().flex().gap(px(16.)).children(row.iter().map(|&action| self.shortcut(action, cx)));
            self.row(("keys", i), keys)
        });
        let rows: Vec<_> = rows.collect();
        div()
            .id("shortcuts-page")
            .size_full()
            .min_w_0()
            .overflow_y_scroll().track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(widgets::page_title(t!("shortcuts.title").into_owned(), t!("shortcuts.help").into_owned()))
            .children(controller.map(|d| self.row("pad", d)))
            .children(rows)
    }
}
