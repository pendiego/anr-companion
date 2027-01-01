//! Controller hints and keyboard navigation shared by the game panel and settings.

use std::sync::Arc;

use gpui::{
    AnyElement, App, Div, ElementId, Image, ImageFormat, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement, RenderOnce, ScrollHandle, Styled, Window, div, img, px,
};
use rust_i18n::t;

use crate::pad::PadKind;

fn symbol(bytes: &[u8]) -> impl IntoElement {
    img(Arc::new(Image::from_bytes(ImageFormat::Svg, bytes.to_vec()))).size(px(18.)).flex_none()
}

pub fn back(pad: PadKind) -> impl IntoElement {
    symbol(match pad {
        PadKind::Xbox => include_bytes!("../../assets/pad/b.svg"),
        PadKind::PlayStation => include_bytes!("../../assets/pad/circle.svg"),
    })
}

pub fn hints(pad: PadKind) -> Div {
    let choose = symbol(match pad {
        PadKind::Xbox => include_bytes!("../../assets/pad/a.svg"),
        PadKind::PlayStation => include_bytes!("../../assets/pad/cross.svg"),
    });
    div().flex_none().flex().items_center().gap(px(6.)).text_size(px(12.))
        .child(symbol(include_bytes!("../../assets/pad/dpad.svg")))
        .child(t!("quick.move").into_owned())
        .child(div().w(px(8.)))
        .child(choose)
        .child(t!("quick.choose").into_owned())
        .child(div().flex_1().min_w_0().pl(px(8.)).text_size(px(11.)).line_height(px(13.))
            .text_color(crate::theme::MUTED).child(t!("quick.pad_warning").into_owned()))
}

pub fn chord(pad: PadKind) -> Div {
    let (name, keys, first) = match pad {
        PadKind::Xbox => ("Xbox", "View + Menu", symbol(include_bytes!("../../assets/pad/view.svg"))),
        PadKind::PlayStation => ("PlayStation", "Create / Share + Options",
            symbol(include_bytes!("../../assets/pad/create.svg"))),
    };
    div().flex().items_center().gap(px(8.)).text_size(px(13.))
        .child(div().w(px(96.)).child(name))
        .child(first).child("+").child(symbol(include_bytes!("../../assets/pad/menu.svg")))
        .child(keys)
}

pub fn navigate(event: &KeyDownEvent, window: &mut Window, cx: &mut App) {
    if event.keystroke.modifiers.modified() {
        return;
    }
    match event.keystroke.key.as_str() {
        "up" | "left" => window.focus_prev(cx),
        "down" | "right" => window.focus_next(cx),
        _ => return,
    }
    cx.stop_propagation();
}

/// Tab order is independent of scrolling. Reveal the enclosing row on entry only,
/// so the mouse can still scroll away from a focused control.
#[derive(IntoElement)]
pub struct Row {
    id: ElementId,
    scroll: ScrollHandle,
    child: AnyElement,
}

impl super::Menu {
    pub(super) fn row(&self, id: impl Into<ElementId>, child: impl IntoElement) -> Row {
        Row { id: id.into(), scroll: self.scroll.clone(), child: child.into_any_element() }
    }
}

impl RenderOnce for Row {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state((self.id, "reveal"), cx, |_, cx| {
            (cx.focus_handle(), std::cell::Cell::new(false))
        });
        let (focus, previous) = state.read(cx);
        let inside = window.last_input_was_keyboard() && focus.contains_focused(window, cx);
        let entered = !previous.replace(inside) && inside;
        let scroll = self.scroll;
        div().flex_none().flex().flex_col().track_focus(focus).child(self.child)
            .on_children_prepainted(move |children, window, cx| {
                if !entered {
                    return;
                }
                let Some(row) = children.first() else { return };
                let bounds = scroll.bounds();
                let dy = (bounds.top() + px(4.) - row.top()).max(px(0.))
                    + (bounds.bottom() - px(4.) - row.bottom()).min(px(0.));
                if dy != px(0.) {
                    let scroll = scroll.clone();
                    window.defer(cx, move |window, _| {
                        let mut offset = scroll.offset();
                        offset.y += dy;
                        scroll.set_offset(offset);
                        window.refresh();
                    });
                }
            })
    }
}
