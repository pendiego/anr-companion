//! Windows, focus and monitors on X11. Without a server every function here does nothing.

use std::{
    sync::{
        LazyLock,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

use gpui::{Bounds, DisplayId, Pixels, Point, Window, point, px, size};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use x11rb::{
    CURRENT_TIME, NONE,
    connection::Connection as _,
    protocol::{
        randr::ConnectionExt as _,
        res::{ClientIdMask, ClientIdSpec, ConnectionExt as _},
        shape::{ConnectionExt as _, SK, SO},
        xtest::ConnectionExt as _,
        xproto::{
            AtomEnum, ClientMessageEvent, ClipOrdering, ConfigureWindowAux, ConnectionExt as _, EventMask, InputFocus,
            KEY_PRESS_EVENT, KEY_RELEASE_EVENT, MapState, PropMode, StackMode,
        },
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

use crate::platform::{Area, Rect, covered};

x11rb::atom_manager! {
    pub Atoms: AtomsCookie {
        _NET_ACTIVE_WINDOW,
        _NET_WM_PID,
    }
}

/// Whether there is a server to draw on. `DISPLAY` may also name one that is gone.
pub fn display_works() -> bool {
    x11rb::connect(None).is_ok()
}

pub(super) struct Server {
    pub x: RustConnection,
    pub atoms: Atoms,
    pub screen: usize,
}

impl Server {
    fn connect() -> Option<Server> {
        let (x, screen) = x11rb::connect(None).map_err(|e| log::warn!("X11: {e}")).ok()?;
        let atoms = Atoms::new(&x).ok()?.reply().ok()?;
        Some(Server { x, atoms, screen })
    }

    pub fn root(&self) -> u32 {
        self.x.setup().roots[self.screen].root
    }

    /// The first value of a window's 32-bit property.
    fn value(&self, window: u32, property: u32, kind: AtomEnum) -> Option<u32> {
        let reply = self.x.get_property(false, window, property, kind, 0, 1).ok()?.reply().ok()?;
        reply.value32()?.next()
    }

    fn active(&self) -> Option<u32> {
        self.value(self.root(), self.atoms._NET_ACTIVE_WINDOW, AtomEnum::WINDOW).filter(|&w| w != NONE)
    }

    fn set_active(&self, window: u32) {
        let (root, atom) = (self.root(), self.atoms._NET_ACTIVE_WINDOW);
        let _ = self.x.change_property32(PropMode::REPLACE, root, atom, AtomEnum::WINDOW, &[window]);
    }

    /// The process that owns a window. The server's own answer is the host's pid even for a sandboxed game.
    fn pid(&self, window: u32) -> Option<u32> {
        let spec = ClientIdSpec { client: window, mask: ClientIdMask::LOCAL_CLIENT_PID };
        let asked = self.x.res_query_client_ids(&[spec]).ok().and_then(|cookie| cookie.reply().ok());
        asked
            .and_then(|reply| reply.ids.first()?.value.first().copied())
            .or_else(|| self.value(window, self.atoms._NET_WM_PID, AtomEnum::CARDINAL))
    }
}

pub(super) fn server() -> Option<&'static Server> {
    static SERVER: LazyLock<Option<Server>> = LazyLock::new(Server::connect);
    SERVER.as_ref()
}

/// The window in front and its process.
pub fn foreground() -> Option<(u32, u32)> {
    let server = server()?;
    // A window manager may name none while the menu, which it does not manage, has the keyboard.
    let menu = || {
        let focus = server.x.get_input_focus().ok()?.reply().ok()?.focus;
        Some(focus).filter(|&w| w != NONE && w == MENU.load(Ordering::Relaxed))
    };
    let window = server.active().or_else(menu)?;
    Some((window, server.pid(window)?))
}

/// The server's id of one of the app's windows.
pub fn handle_of(window: &Window) -> Option<u32> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Xcb(handle) => Some(handle.window.get()),
        _ => None,
    }
}

/// Clicks go to whatever is underneath: the window takes input nowhere.
pub fn make_click_through(window: &Window) {
    let (Some(server), Some(window)) = (server(), handle_of(window)) else { return };
    let done = server.x.shape_rectangles(SO::SET, SK::INPUT, ClipOrdering::UNSORTED, window, 0, 0, &[]);
    if let Err(error) = done.map_err(|e| e.to_string()).and_then(|c| c.check().map_err(|e| e.to_string())) {
        log::warn!("click-through: {error}");
    }
}

/// The menu last given the keyboard: it may be gone by the time the game gets it back.
static MENU: AtomicU32 = AtomicU32::new(NONE);

/// Gives the menu the keyboard and the pointer. A window manager ignores the usual request for a window it does
/// not manage, and Wine only lets go of a grabbed pointer when `_NET_ACTIVE_WINDOW` changes.
pub fn take_focus(window: &Window) {
    let (Some(server), Some(menu)) = (server(), handle_of(window)) else { return };
    MENU.store(menu, Ordering::Relaxed);
    std::thread::spawn(move || {
        let asked = Instant::now();
        // Focus only goes to a window that is on the screen.
        while asked.elapsed() < Duration::from_millis(500) {
            let shown = server.x.get_window_attributes(menu).ok().and_then(|c| c.reply().ok());
            if shown.is_some_and(|a| a.map_state == MapState::VIEWABLE) {
                let _ = server.x.set_input_focus(InputFocus::PARENT, menu, CURRENT_TIME);
                server.set_active(menu);
                let _ = server.x.flush();
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    });
}

/// The process of the game last given the keyboard back: a pressed key is only for it. By process, because a game may
/// put another window in the place of its first.
static GAME: AtomicU32 = AtomicU32::new(0);

/// Gives the game the keyboard back, unless the user already moved on to something else.
pub fn restore_foreground(game: u32) {
    let Some(server) = server() else { return };
    GAME.store(server.pid(game).unwrap_or(0), Ordering::Relaxed);
    let ours = |window| window == MENU.load(Ordering::Relaxed) || server.pid(window) == Some(std::process::id());
    // Some window managers name no window while one they do not manage, like the menu, has the keyboard.
    if server.active().is_some_and(|window| !ours(window)) {
        return;
    }
    if server.x.get_window_attributes(game).ok().and_then(|c| c.reply().ok()).is_none() {
        server.set_active(NONE);
    } else {
        server.set_active(game);
        let _ = server.x.set_input_focus(InputFocus::PARENT, game, CURRENT_TIME);
        // Source 2: asked on the user's behalf.
        let ask = ClientMessageEvent::new(32, game, server.atoms._NET_ACTIVE_WINDOW, [2, CURRENT_TIME, 0, 0, 0]);
        let managers = EventMask::SUBSTRUCTURE_NOTIFY | EventMask::SUBSTRUCTURE_REDIRECT;
        let _ = server.x.send_event(false, server.root(), managers, ask);
    }
    let _ = server.x.flush();
}

/// What X calls a key, by its Windows code.
fn keysym(key: u16) -> Option<u32> {
    Some(match key {
        // F1 to F24.
        0x70..=0x87 => 0xFFBE + u32::from(key - 0x70),
        0x30..=0x39 => key.into(),
        0x41..=0x5A => u32::from(key) + 0x20,
        0x08 | 0x09 | 0x0D | 0x13 | 0x1B => 0xFF00 + u32::from(key),
        0x20 => 0x20,
        0x21 => 0xFF55,
        0x22 => 0xFF56,
        0x23 => 0xFF57,
        0x24 => 0xFF50,
        0x25..=0x28 => 0xFF51 + u32::from(key - 0x25),
        0x2C => 0xFF61,
        0x2D => 0xFF63,
        0x2E => 0xFFFF,
        0x91 => 0xFF14,
        _ => return None,
    })
}

/// Presses a key, by its Windows code, for the game that just got the keyboard back, unless something else is in front
/// by then. Held like a finger would: ANR looks at the keyboard once a frame.
pub fn press(key: u16) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        if foreground().is_none_or(|(_, pid)| pid != GAME.load(Ordering::Relaxed)) {
            log::warn!("key not pressed: the game is not in front");
            return None;
        }
        let (server, sym) = (server()?, keysym(key)?);
        let setup = server.x.setup();
        let count = setup.max_keycode - setup.min_keycode + 1;
        let keys = server.x.get_keyboard_mapping(setup.min_keycode, count).ok()?.reply().ok()?;
        let at = keys.keysyms.chunks(keys.keysyms_per_keycode.into()).position(|syms| syms.contains(&sym))?;
        let code = setup.min_keycode + at as u8;
        for kind in [KEY_PRESS_EVENT, KEY_RELEASE_EVENT] {
            server.x.xtest_fake_input(kind, code, CURRENT_TIME, NONE, 0, 0, 0).ok()?;
            server.x.flush().ok()?;
            std::thread::sleep(Duration::from_millis(80));
        }
        Some(())
    });
}

/// GPUI knows one display: the X screen, over every monitor.
pub fn display_of(_: u32) -> Option<DisplayId> {
    Some(DisplayId::new(server()?.screen as u64))
}

/// The inside of a window, unless it is not on show, and the monitor holding its centre or else the main one.
pub(crate) fn window_rects(x: &RustConnection, root: u32, window: Option<u32>) -> Option<(Option<Rect>, Rect)> {
    let monitors = x.randr_get_monitors(root, true).ok()?.reply().ok()?.monitors;
    let shape = window.and_then(|window| {
        let shown = x.get_window_attributes(window).ok()?.reply().ok()?.map_state == MapState::VIEWABLE;
        let size = x.get_geometry(window).ok()?.reply().ok()?;
        let at = x.translate_coordinates(window, root, 0, 0).ok()?.reply().ok()?;
        let [left, top] = [at.dst_x, at.dst_y].map(i32::from);
        Some(([left, top, left + i32::from(size.width), top + i32::from(size.height)], shown))
    });
    let rect = |m: &x11rb::protocol::randr::MonitorInfo| {
        let [left, top] = [m.x, m.y].map(i32::from);
        [left, top, left + i32::from(m.width), top + i32::from(m.height)]
    };
    let holds = |m: &&x11rb::protocol::randr::MonitorInfo| {
        shape.is_some_and(|([left, top, right, bottom], _)| {
            let ((x, y), m) = (((left + right) / 2, (top + bottom) / 2), rect(m));
            (m[0]..m[2]).contains(&x) && (m[1]..m[3]).contains(&y)
        })
    };
    let found = monitors.iter().find(holds).or_else(|| monitors.iter().find(|m| m.primary)).or(monitors.first())?;
    Some((shape.filter(|shape| shape.1).map(|shape| shape.0), rect(found)))
}

/// Where to draw for a game's window. `screen` is what GPUI says of the whole X screen.
pub fn area(window: Option<u32>, screen: Bounds<Pixels>) -> Area {
    let found = || {
        let server = server()?;
        let width = server.x.setup().roots[server.screen].width_in_pixels;
        let scale = f32::from(width) / f32::from(screen.size.width);
        Some((window_rects(&server.x, server.root(), window)?, scale))
    };
    let Some(((inside, monitor), scale)) = found() else {
        return Area { monitor: screen, game: Some(screen), scale: 1. };
    };
    let [left, top, right, bottom] = monitor.map(|v| px(v as f32 / scale));
    let whole = Bounds { origin: point(left, top), size: size(right - left, bottom - top) };
    let game = if window.is_some() { covered(inside, monitor, scale, whole) } else { Some(whole) };
    Area { monitor: whole, game, scale }
}

/// Moves one of the app's windows, on top of the others.
pub fn place(window: u32, origin: Point<Pixels>, scale: f32) {
    let Some(server) = server() else { return };
    let device = |v: Pixels| (f32::from(v) * scale).round() as i32;
    let to = ConfigureWindowAux::new().x(device(origin.x)).y(device(origin.y)).stack_mode(StackMode::ABOVE);
    let _ = server.x.configure_window(window, &to);
    let _ = server.x.flush();
}

/// X has no windows that always stay on top: any game may have gone over the overlay.
pub fn may_cover(_: u32) -> bool {
    true
}

/// Puts a window back above the others, as a game may have gone over it.
pub fn raise(window: u32) {
    let Some(server) = server() else { return };
    let _ = server.x.configure_window(window, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
    let _ = server.x.flush();
}
