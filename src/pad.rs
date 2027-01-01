//! Controllers as a second keyboard for the menu: what their reports say, which presses that makes, and how a press
//! reaches the window. Reading the devices is in `platform`.

use std::cell::Cell;

use gpui::{App, Entity, KeyUpEvent, Keystroke, PlatformInput, Window};

use crate::state::AppState;

pub const A: u16 = 1;
pub const B: u16 = 1 << 1;
pub const X: u16 = 1 << 2;
pub const Y: u16 = 1 << 3;
pub const LB: u16 = 1 << 4;
pub const RB: u16 = 1 << 5;
pub const LT: u16 = 1 << 6;
pub const RT: u16 = 1 << 7;
pub const VIEW: u16 = 1 << 8;
pub const MENU: u16 = 1 << 9;
pub const LS: u16 = 1 << 10;
pub const RS: u16 = 1 << 11;

pub const UP: u8 = 1;
pub const RIGHT: u8 = 2;
pub const DOWN: u8 = 4;
pub const LEFT: u8 = 8;

/// How long View + Menu are held to open or close the menu, in milliseconds like all of these.
pub const HOLD: u64 = 500;
/// A held direction starts to repeat, then repeats.
pub const REPEAT_AFTER: u64 = 400;
pub const REPEAT_EVERY: u64 = 120;
/// The longest a press waits for the buttons to be let go.
pub const RELEASE_LIMIT: u64 = 2000;

/// Whose symbols the menu shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadKind {
    Xbox,
    PlayStation,
}

/// Whose symbols to show once the controllers add up to `pad`; they showed `last`, with `told` held.
pub fn kind(last: PadKind, told: Pad, pad: Pad, sony: bool) -> PadKind {
    if sony {
        PadKind::PlayStation
    } else if told == Pad::default() && pad != Pad::default() {
        // Only a press from rest: Steam Input's virtual controller lets go after the real PlayStation one.
        PadKind::Xbox
    } else {
        last
    }
}

/// What reading the devices has to tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// All controllers added up changed.
    Pad(Pad, PadKind),
    /// The mouse was used after a controller.
    Mouse,
}

/// One controller, or the sum of several: buttons, d-pad and where the left stick points.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pad {
    pub buttons: u16,
    pub dpad: u8,
    pub stick: u8,
}

impl Pad {
    /// The same press seen on two devices (Steam Input) counts once.
    pub fn or(self, other: Pad) -> Pad {
        Pad {
            buttons: self.buttons | other.buttons,
            dpad: self.dpad | other.dpad,
            stick: self.stick | other.stick,
        }
    }

    pub fn combo(self) -> bool {
        self.buttons & (VIEW | MENU) == VIEW | MENU
    }

    /// Sticks left out: a drifting one would hold the focus forever.
    pub fn released(self) -> bool {
        self.buttons == 0 && self.dpad == 0
    }
}

/// A HID hat: eight steps clockwise from up, starting at `min`. Anything else is centred.
pub fn hat(value: u32, min: i32) -> u8 {
    const STEPS: [u8; 8] = [UP, UP | RIGHT, RIGHT, DOWN | RIGHT, DOWN, DOWN | LEFT, LEFT, UP | LEFT];
    usize::try_from(i64::from(value) - i64::from(min)).ok().and_then(|i| STEPS.get(i)).copied().unwrap_or(0)
}

/// An axis from 0 to `max`, y growing downwards: one way at a time, the one it is pushed furthest in, from half way
/// out. `was`, where it pointed before, holds until well back or clearly overtaken, so that a trembling or slanted
/// stick does not press twice.
pub fn stick(x: u32, y: u32, max: u32, was: u8) -> u8 {
    let max = i64::from(max);
    let (dx, dy) = (2 * i64::from(x) - max, 2 * i64::from(y) - max);
    let furthest = dx.abs().max(dy.abs());
    let out = |way| match way {
        LEFT => -dx,
        RIGHT => dx,
        UP => -dy,
        DOWN => dy,
        _ => 0,
    };
    // Still 40% out keeps it, unless the other axis is over a quarter further.
    if out(was) > max * 2 / 5 && out(was) * 5 >= furthest * 4 {
        return was;
    }
    let way = [LEFT, RIGHT, UP, DOWN].into_iter().find(|&way| out(way) == furthest && furthest > max / 2);
    way.unwrap_or(0)
}

/// `XINPUT_GAMEPAD`: its button word, triggers and left stick (y grows upwards there). `was`: see [`stick`].
pub fn xinput(word: u16, left_trigger: u8, right_trigger: u8, x: i16, y: i16, was: u8) -> Pad {
    const BUTTONS: [(u16, u16); 10] = [
        (0x1000, A),
        (0x2000, B),
        (0x4000, X),
        (0x8000, Y),
        (0x0100, LB),
        (0x0200, RB),
        (0x0020, VIEW),
        (0x0010, MENU),
        (0x0040, LS),
        (0x0080, RS),
    ];
    let mut buttons = BUTTONS.iter().filter(|(from, _)| word & from != 0).fold(0, |all, (_, to)| all | to);
    if left_trigger > 127 {
        buttons |= LT;
    }
    if right_trigger > 127 {
        buttons |= RT;
    }
    let dpad = [(0x1, UP), (0x2, DOWN), (0x4, LEFT), (0x8, RIGHT)]
        .iter()
        .filter(|(from, _)| word & from != 0)
        .fold(0, |all, (_, to)| all | to);
    let unsigned = |v: i16| (i32::from(v) + 32768) as u32;
    Pad { buttons, dpad, stick: stick(unsigned(x), 65535 - unsigned(y), 65535, was) }
}

/// Button usages of the HID face of an XInput controller, numbered from 1. Its triggers share one axis: left out.
pub fn xbox_hid_buttons(usages: &[u16]) -> u16 {
    const ORDER: [u16; 10] = [A, B, X, Y, LB, RB, VIEW, MENU, LS, RS];
    usages
        .iter()
        .filter_map(|&u| ORDER.get(usize::from(u).checked_sub(1)?))
        .fold(0, |all, bit| all | bit)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sony {
    DualShock4,
    DualSense,
}

pub fn sony_model(vendor: u32, product: u32) -> Option<Sony> {
    if vendor != 0x054C {
        return None;
    }
    match product {
        // 0x0BA0 is Sony's USB wireless adaptor, 0x0DF2 the DualSense Edge.
        0x05C4 | 0x09CC | 0x0BA0 => Some(Sony::DualShock4),
        0x0CE6 | 0x0DF2 => Some(Sony::DualSense),
        _ => None,
    }
}

/// One input report, byte 0 being its number. `None` for a cut or unknown one, which changes nothing.
/// The connection decides, not the size: Windows may pad a short report. `was`: see [`stick`].
pub fn sony_report(model: Sony, bluetooth: bool, report: &[u8], was: u8) -> Option<Pad> {
    // (size, first stick byte, first button byte)
    let (size, sticks, first) = match (model, bluetooth, *report.first()?) {
        (Sony::DualShock4, false, 0x01) => (64, 1, 5),
        (Sony::DualShock4, true, 0x01) => (10, 1, 5),
        (Sony::DualShock4, true, 0x11) => (78, 3, 7),
        (Sony::DualSense, false, 0x01) => (64, 1, 8),
        (Sony::DualSense, true, 0x01) => (10, 1, 5),
        (Sony::DualSense, true, 0x31) => (78, 2, 9),
        _ => return None,
    };
    if report.len() < size {
        return None;
    }
    let (low, high) = (report[first], report[first + 1]);
    const FACE: [u16; 4] = [X, A, B, Y]; // square, cross, circle, triangle
    const REST: [u16; 8] = [LB, RB, LT, RT, VIEW, MENU, LS, RS];
    let face = (0..4).filter(|i| low & (0x10 << i) != 0).fold(0, |all, i| all | FACE[i]);
    let buttons = (0..8).filter(|i| high & (1 << i) != 0).fold(face, |all, i| all | REST[i]);
    Some(Pad {
        buttons,
        dpad: hat(u32::from(low & 0x0F), 0),
        stick: stick(report[sticks].into(), report[sticks + 1].into(), 255, was),
    })
}

/// Where the menu is, as far as the controller goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Not over the game: only the shortcut means anything.
    Closed,
    Open,
    /// Waiting for a new keyboard shortcut: only B, which cancels. Enter or an arrow would become the shortcut.
    Capturing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    /// View + Menu: open or close the menu.
    Shortcut,
    /// A key for the menu, as GPUI names it.
    Key(&'static str),
}

/// Turns what is held into presses. Closing ones (the shortcut, A, B) come once everything is let go, so that the
/// game does not get the button when the focus goes back to it.
#[derive(Default)]
pub struct Navigator {
    last: Pad,
    /// Since when View + Menu are both held.
    held: Option<u64>,
    /// The shortcut fired: not again until both are let go.
    fired: bool,
    /// The direction being held, and when it repeats.
    arrow: Option<(u8, u64)>,
    /// A press waiting for the release, and since when.
    waiting: Option<(Press, u64)>,
}

impl Navigator {
    pub fn update(&mut self, pad: Pad, mode: Mode, now: u64) -> Vec<Press> {
        let last = std::mem::replace(&mut self.last, pad);
        let mut presses = Vec::new();
        let mut shortcut = false;
        if pad.combo() && mode != Mode::Capturing {
            let since = *self.held.get_or_insert(now);
            shortcut = !self.fired && now - since >= HOLD;
            self.fired |= shortcut;
        } else {
            self.held = None;
            self.fired &= pad.buttons & (VIEW | MENU) != 0;
        }
        let new = pad.buttons & !last.buttons;
        let directions = pad.dpad | pad.stick;
        if mode == Mode::Closed {
            (self.waiting, self.arrow) = (None, None);
            if shortcut {
                presses.push(Press::Shortcut);
            }
            return presses;
        }
        if let Some((press, since)) = self.waiting {
            // Nothing else moves meanwhile: the press is for what was selected.
            if pad.released() || now - since >= RELEASE_LIMIT {
                self.waiting = None;
                presses.push(press);
            }
            return presses;
        }
        if mode == Mode::Open {
            let again = self.arrow.filter(|(way, _)| directions & way != 0);
            let fresh = directions & !(last.dpad | last.stick);
            // While a way is held only the d-pad takes over from it. Once it is let go, so does wherever the stick
            // points by then.
            let stick = match (again, self.arrow) {
                (Some(_), _) => 0,
                (None, Some(_)) => pad.stick,
                (None, None) => pad.stick & fresh,
            };
            let pushed = (pad.dpad & fresh) | stick;
            let first = [UP, DOWN, LEFT, RIGHT].into_iter().find(|way| pushed & way != 0);
            self.arrow = match (first, again) {
                (Some(way), _) => {
                    presses.push(Press::Key(arrow(way)));
                    Some((way, now + REPEAT_AFTER))
                }
                (None, Some((way, next))) if now >= next => {
                    presses.push(Press::Key(arrow(way)));
                    Some((way, now + REPEAT_EVERY))
                }
                (None, again) => again,
            };
            if new & LB != 0 {
                presses.push(Press::Key("shift-tab"));
            }
            if new & RB != 0 {
                presses.push(Press::Key("tab"));
            }
        } else {
            self.arrow = None;
        }
        self.waiting = if shortcut {
            Some((Press::Shortcut, now))
        } else if new & B != 0 {
            Some((Press::Key("escape"), now))
        } else if new & A != 0 && mode == Mode::Open {
            Some((Press::Key("enter"), now))
        } else {
            None
        };
        presses
    }
}

fn arrow(way: u8) -> &'static str {
    match way {
        UP => "up",
        DOWN => "down",
        LEFT => "left",
        _ => "right",
    }
}

thread_local! {
    /// Whether the key being dispatched is ours.
    static SENDING: Cell<bool> = const { Cell::new(false) };
}

/// Presses a key of the keyboard in one of the app's windows, on behalf of the controller.
pub fn send(key: &'static str, window: &mut Window, cx: &mut App) {
    let Ok(keystroke) = Keystroke::parse(key) else { return };
    SENDING.set(true);
    window.dispatch_keystroke(keystroke.clone(), cx);
    // That is only the key going down. A button acts when Enter comes up again.
    if key == "enter" {
        window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
    }
    SENDING.set(false);
}

/// A key of the real keyboard: the menu goes back to showing the keyboard's ways.
pub fn watch_keyboard(state: &Entity<AppState>, cx: &mut App) {
    let state = state.downgrade();
    cx.intercept_keystrokes(move |_, _, cx| {
        if !SENDING.get() {
            let _ = state.update(cx, |state, cx| {
                if state.pad.take().is_some() {
                    cx.notify();
                }
            });
        }
    })
    .detach();
}
