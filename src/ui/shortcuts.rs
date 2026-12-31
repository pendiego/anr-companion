//! The shortcuts page: click a field, press the key.

use gpui::{
    Context, InteractiveElement as _, IntoElement, Keystroke, ParentElement, StatefulInteractiveElement as _, Styled,
    div, prelude::FluentBuilder as _, px,
};
use rust_i18n::t;

use super::{Menu, widgets};
use crate::{
    hotkeys::{self, Action},
    theme,
};

fn name(action: Action) -> String {
    widgets::tr(&format!("action.{}", action.id()))
}

impl Menu {
    fn start_capture(&mut self, action: Action, cx: &mut Context<Self>) {
        self.capturing = Some(action);
        self.shortcut_error = None;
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
            self.shortcut_error = Some((action, t!("shortcuts.conflict", key = key, action = name(other)).into_owned()));
        }
        self.stop_capture(cx);
    }

    fn shortcut_field(&self, action: Action, value: String, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let waiting = self.capturing == Some(action);
        let text = if waiting {
            t!("shortcuts.press").into_owned()
        } else if value.is_empty() {
            t!("shortcuts.none").into_owned()
        } else {
            value.replace('+', " + ")
        };
        widgets::plate(action.id(), waiting, 36., cx, |button| {
            button
                .min_w(px(176.))
                .accessibility_label(format!("{}: {text}", name(action)))
                .label(text)
                .on_click(cx.listener(move |menu, _, _, cx| menu.start_capture(action, cx)))
        })
    }

    pub(super) fn shortcuts_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let rows: Vec<_> = Action::ALL
            .into_iter()
            .map(|action| {
                let error = match &self.shortcut_error {
                    Some((a, error)) if *a == action => Some(error.clone()),
                    _ => state.hotkey_failed.contains(&action).then(|| t!("shortcuts.taken").into_owned()),
                };
                (action, state.config.shortcuts.get(action).to_owned(), error)
            })
            .collect();
        let mut card = widgets::card().flex_none();
        for (action, value, error) in rows {
            let field = self.shortcut_field(action, value, cx);
            card = card.child(
                widgets::setting_row(name(action), None, field)
                    .flex_wrap()
                    .when(!self.over_game, |row| {
                        row.px(px(8.)).when(action != Action::ALL[0], |row| {
                            row.border_t_1().border_color(theme::CARD_TOP)
                        })
                    })
                    .when_some(error, |row, error| {
                        row.child(div().w_full().text_size(px(13.)).text_color(theme::ERROR).child(error))
                    }),
            );
        }
        div()
            .id("shortcuts-page")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(widgets::title(t!("shortcuts.title").into_owned()))
            .child(widgets::caption(t!("shortcuts.help").into_owned()))
            .child(card)
    }
}
