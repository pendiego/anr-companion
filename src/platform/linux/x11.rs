//! Windows, focus and monitors on X11. Without a server every function here does nothing.

use std::{
    sync::{
        LazyLock,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

use gpui::{Bounds, DisplayId, Pixels, Window, point, px, size};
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
            AtomEnum, ClientMessageEvent, ClipOrdering, ConnectionExt as _, EventMask, InputFocus, KEY_PRESS_EVENT,
            KEY_RELEASE_EVENT, MapState, PropMode,
        },
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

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
    let window = server.active()?;
    Some((window, server.pid(window)?))
}

fn id_of(window: &Window) -> Option<u32> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Xcb(handle) => Some(handle.window.get()),
        _ => None,
    }
}

/// Clicks go to whatever is underneath: the window takes input nowhere.
pub fn make_click_through(window: &Window) {
    let (Some(server), Some(window)) = (server(), id_of(window)) else { return };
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
    let (Some(server), Some(menu)) = (server(), id_of(window)) else { return };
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

/// The monitor a window is on, or the main one, in GPUI's pixels. `screen` is what GPUI says of the whole X screen.
pub fn area(window: Option<u32>, screen: Bounds<Pixels>) -> Bounds<Pixels> {
    let monitor = || {
        let server = server()?;
        let monitors = server.x.randr_get_monitors(server.root(), true).ok()?.reply().ok()?.monitors;
        let centre = window.and_then(|window| {
            let shape = server.x.get_geometry(window).ok()?.reply().ok()?;
            let (x, y) = ((shape.width / 2) as i16, (shape.height / 2) as i16);
            let at = server.x.translate_coordinates(window, server.root(), x, y).ok()?.reply().ok()?;
            Some((i32::from(at.dst_x), i32::from(at.dst_y)))
        });
        let holds = |m: &&x11rb::protocol::randr::MonitorInfo| {
            centre.is_some_and(|(x, y)| {
                (0..i32::from(m.width)).contains(&(x - i32::from(m.x)))
                    && (0..i32::from(m.height)).contains(&(y - i32::from(m.y)))
            })
        };
        let found = monitors.iter().find(holds).or_else(|| monitors.iter().find(|m| m.primary)).or(monitors.first())?;
        let width = server.x.setup().roots[server.screen].width_in_pixels;
        let scale = f32::from(width) / f32::from(screen.size.width);
        let scaled = |v: f32| px(v / scale);
        Some(Bounds {
            origin: point(scaled(found.x.into()), scaled(found.y.into())),
            size: size(scaled(found.width.into()), scaled(found.height.into())),
        })
    };
    monitor().unwrap_or(screen)
}
