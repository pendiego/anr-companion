//! Everything that depends on the system: Windows below, Linux in `platform/linux/`.

use std::collections::HashSet;

use gpui::{Bounds, Pixels, point, px, size};

use crate::hotkeys::{Action, Shortcuts};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellEvent {
    ToggleHud,
    OpenMenu,
    /// Tray "open", tray double click or a second instance.
    Open,
    /// Tray "settings".
    Settings,
    Quit,
}

/// Which global hotkeys should be registered right now.
pub fn wanted(shortcuts: &Shortcuts, game_focused: bool, capturing: bool) -> Vec<(Action, String)> {
    if capturing {
        return Vec::new();
    }
    // The HUD key is only ours while a game is in front: F11 is the browser's full screen.
    [(Action::ToggleHud, &shortcuts.toggle_hud, game_focused), (Action::OpenMenu, &shortcuts.open_menu, true)]
        .into_iter()
        .filter(|(_, key, on)| *on && !key.is_empty())
        .map(|(action, key, _)| (action, key.clone()))
        .collect()
}

/// Whether a hotkey stays registered as it is. Released and taken again, a press under way may be lost.
pub fn stays(action: Action, before: &[(Action, String)], after: &[(Action, String)]) -> bool {
    before.iter().any(|old| old.0 == action && after.contains(old))
}

/// Whether the menu over a game closes, because a program that is neither ours nor a game is in front. Only once the
/// menu was there itself (`shown`): opening it may minimise the game and bring up something else for a moment.
pub fn left_behind(front: Option<u32>, own: u32, game: bool, shown: &mut bool) -> bool {
    *shown |= front == Some(own);
    *shown && !game && front.is_some_and(|pid| pid != own)
}

/// A rectangle as the system counts pixels: left, top, right and bottom.
pub type Rect = [i32; 4];

/// What two rectangles share, if anything.
pub fn overlap(a: Rect, b: Rect) -> Option<Rect> {
    let shared = [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])];
    (shared[0] < shared[2] && shared[1] < shared[3]).then_some(shared)
}

/// What of a window's picture, `size` big and starting at `origin`, lies on `shown`, in the picture's own pixels.
pub fn crop(shown: Rect, origin: [i32; 2], size: [i32; 2]) -> Option<Rect> {
    let [x, y] = origin;
    overlap([shown[0] - x, shown[1] - y, shown[2] - x, shown[3] - y], [0, 0, size[0], size[1]])
}

/// Where the app's windows go, in GPUI's pixels.
#[derive(Clone, Copy, PartialEq)]
pub struct Area {
    /// The whole monitor.
    pub monitor: Bounds<Pixels>,
    /// What of the game to draw over; none while there is nothing of it to see.
    pub game: Option<Bounds<Pixels>>,
    /// How many of the system's pixels one of GPUI's takes there.
    pub scale: f32,
}

/// The `inside` of a game's window as far as its monitor shows it, in GPUI's pixels. `whole` is the monitor in those,
/// for a game that covers it. None when minimised, or with no size or nothing on the monitor.
pub fn covered(inside: Option<Rect>, monitor: Rect, scale: f32, whole: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
    let seen = overlap(inside?, monitor)?;
    if seen == monitor {
        return Some(whole);
    }
    let [left, top, right, bottom] = seen.map(|v| px(v as f32 / scale));
    Some(Bounds { origin: point(left, top), size: size(right - left, bottom - top) })
}

/// Where the menu goes over a game, and whether that is on the game's picture. Not in a window smaller than the
/// app's own can be: then it takes the monitor. A game that covers the monitor keeps it, however small it is.
pub fn menu_area(game: Bounds<Pixels>, monitor: Bounds<Pixels>) -> (Bounds<Pixels>, bool) {
    let fits = game.size.width >= px(880.) && game.size.height >= px(600.);
    if fits || game == monitor { (game, true) } else { (monitor, false) }
}

/// What the tray icon and its menu say.
#[derive(Clone, PartialEq)]
pub struct TrayLabels {
    /// The running game and whether ANR works in it; none without one.
    pub game: Option<String>,
    pub open: String,
    pub settings: String,
    pub overlay: String,
    pub quit: String,
    pub tooltip: String,
    /// The keys written beside "open" and "overlay".
    pub open_key: String,
    pub overlay_key: String,
}

/// One line of a menu. `&` would underline the next letter; what comes after a tab goes to the right on Windows, as
/// words only: nothing listens to that key.
pub fn menu_text(text: &str, key: &str) -> String {
    let text = text.replace('&', "&&");
    if key.is_empty() { text } else { format!("{text}\t{key}") }
}

pub type Failed = HashSet<Action>;

mod shell;
pub use shell::Shell;

/// Names the windows; on Linux also the desktop entry, the shortcuts and the Flatpak.
pub const APP_ID: &str = "io.github.pendiego.anr-companion";

#[cfg(windows)]
mod capture;
#[cfg(windows)]
mod driver;
#[cfg(windows)]
mod intel;
#[cfg(windows)]
mod nvidia;
#[cfg(windows)]
mod pad;
#[cfg(any(windows, target_os = "linux"))]
mod nvml;
#[cfg(windows)]
mod radeon;
#[cfg(windows)]
pub use capture::Capture;
#[cfg(windows)]
pub use driver::Driver;
#[cfg(windows)]
pub use nvidia::driver_frame_generation;
#[cfg(windows)]
pub use pad::PadReader;
#[cfg(windows)]
pub use windows_impl::*;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;

#[cfg(windows)]
mod windows_impl {
    use std::{
        ffi::{OsString, c_void},
        os::windows::ffi::OsStringExt as _,
        path::PathBuf,
        sync::atomic::{AtomicU32, Ordering},
        time::Duration,
    };

    use gpui::{Bounds, DisplayId, Pixels, Point, Window};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::{
        Win32::{
            Foundation::{
                CloseHandle, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, GetLastError, HANDLE, HWND, POINT, RECT,
                WAIT_OBJECT_0,
            },
            Graphics::{
                Dwm::{
                    DWMNCRP_DISABLED, DWMWA_NCRENDERING_POLICY, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
                    DwmSetWindowAttribute,
                },
                Dxgi::{
                    CreateDXGIFactory1, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, IDXGIAdapter1, IDXGIDevice, IDXGIFactory6,
                },
                Gdi::{ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
            },
            System::{
                Diagnostics::ToolHelp::{
                    CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, TH32CS_SNAPMODULE,
                    TH32CS_SNAPMODULE32,
                },
                Registry::{HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW},
                Threading::{
                    CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, OpenEventW, OpenProcess, PROCESS_NAME_WIN32,
                    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW, SetEvent, WaitForSingleObject,
                },
            },
            UI::{
                Input::KeyboardAndMouse::{
                    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP,
                    MAPVK_VK_TO_VSC, MapVirtualKeyW, SendInput, VIRTUAL_KEY,
                },
                WindowsAndMessaging::{
                    GWL_EXSTYLE, GetClientRect, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect,
                    GetWindowThreadProcessId, HWND_TOPMOST, IsIconic, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
                    SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, WS_EX_LAYERED,
                    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
                },
            },
        },
        core::{HSTRING, Interface as _, PWSTR, w},
    };

    use crate::gpu::Card;

    pub type WindowHandleRaw = isize;

    /// Held for the life of the process.
    pub struct Instance {
        show: HANDLE,
    }

    impl Instance {
        /// Whether another copy asked this one to show itself.
        pub fn asked(&self) -> bool {
            // SAFETY: the event handle lives as long as `self`.
            unsafe { WaitForSingleObject(self.show, 0) == WAIT_OBJECT_0 }
        }
    }

    /// `None` when another instance runs; it is asked to show itself.
    /// After a restart, the old instance gets a few seconds to leave first.
    pub fn single_instance(restarted: bool) -> Option<Instance> {
        let show_name = w!("Local\\AnrCompanion.Show");
        let mut tries = if restarted { 100 } else { 0 };
        // SAFETY: constant, NUL-terminated names; the handles kept are intentionally never closed.
        unsafe {
            loop {
                let mutex = CreateMutexW(None, false, w!("Local\\AnrCompanion.Instance"));
                let Ok(mutex) = mutex else { break };
                if GetLastError() != ERROR_ALREADY_EXISTS {
                    break;
                }
                // An open handle would keep the mutex alive after the other instance is gone.
                let _ = CloseHandle(mutex);
                if tries == 0 {
                    if let Ok(event) = OpenEventW(EVENT_MODIFY_STATE, false, show_name) {
                        let _ = SetEvent(event);
                    }
                    return None;
                }
                tries -= 1;
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            let show = CreateEventW(None, false, false, show_name).ok()?;
            Some(Instance { show })
        }
    }

    /// The card games run on: the fast one, where there are two.
    pub fn card() -> Option<Card> {
        // SAFETY: plain calls on objects that live to the end of the function.
        unsafe {
            let factory: IDXGIFactory6 = CreateDXGIFactory1().ok()?;
            let adapter: IDXGIAdapter1 =
                factory.EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE).ok()?;
            let about = adapter.GetDesc1().ok()?;
            let version = adapter.CheckInterfaceSupport(&IDXGIDevice::IID).unwrap_or_default();
            Some(Card {
                vendor: about.VendorId,
                device: about.DeviceId,
                name: String::from_utf16_lossy(about.Description.split(|c| *c == 0).next()?).trim().to_owned(),
                driver: [48, 32, 16, 0].map(|shift| (version >> shift & 0xFFFF).to_string()).join("."),
            })
        }
    }

    fn hwnd(handle: WindowHandleRaw) -> HWND {
        HWND(handle as *mut c_void)
    }

    /// The system's handle of one of the app's windows.
    pub fn handle_of(window: &Window) -> Option<WindowHandleRaw> {
        match HasWindowHandle::window_handle(window).ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
            _ => None,
        }
    }

    /// Clicks go to whatever is underneath, and the window never takes focus or shows in Alt+Tab.
    pub fn make_click_through(window: &Window) {
        let Some(handle) = handle_of(window) else { return };
        let hwnd = hwnd(handle);
        let extra = WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
        // SAFETY: `hwnd` belongs to the live window borrowed above.
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | extra.0 as isize);
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;
            if let Err(error) = SetWindowPos(hwnd, None, 0, 0, 0, 0, flags) {
                log::warn!("click-through: {error}");
            }
        }
        // Windows gives pop-ups a shadow, rounded corners and a top edge: they show around the pill.
        // Both attributes are unknown to older Windows, which draws neither.
        for (attribute, value) in
            [(DWMWA_NCRENDERING_POLICY, DWMNCRP_DISABLED.0), (DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND.0)]
        {
            // SAFETY: both attributes are 4-byte values.
            let _ = unsafe { DwmSetWindowAttribute(hwnd, attribute, (&raw const value).cast(), 4) };
        }
    }

    /// The window in front and its process.
    pub fn foreground() -> Option<(WindowHandleRaw, u32)> {
        // SAFETY: plain queries; a stale handle yields pid 0.
        unsafe {
            let window = GetForegroundWindow();
            let mut pid = 0;
            GetWindowThreadProcessId(window, Some(&mut pid));
            (!window.is_invalid() && pid != 0).then_some((window.0 as isize, pid))
        }
    }

    /// A live process's executable. Microseconds, unlike listing every process.
    pub fn exe_of(pid: u32) -> Option<PathBuf> {
        let mut path = [0u16; 1024];
        let mut length = path.len() as u32;
        // SAFETY: `length` is the buffer's size; the handle is closed before returning.
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let found =
                QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut length);
            let _ = CloseHandle(process);
            found.ok()?;
        }
        Some(OsString::from_wide(&path[..length as usize]).into())
    }

    /// Windows gives the menu the focus it asks for.
    pub fn take_focus(_: &Window) {}

    /// The inside of a window, unless it is minimised, and the monitor it is mostly on.
    pub(super) fn window_rects(window: WindowHandleRaw) -> Option<(Option<super::Rect>, super::Rect)> {
        let window = hwnd(window);
        let mut monitor = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let (mut client, mut corner) = (RECT::default(), POINT::default());
        // SAFETY: plain queries that fail on a window that is gone; `monitor` carries its own size.
        unsafe {
            if !GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut monitor).as_bool() {
                return None;
            }
            let seen = !IsIconic(window).as_bool()
                && GetClientRect(window, &mut client).is_ok()
                && ClientToScreen(window, &mut corner).as_bool();
            let inside = seen.then(|| [corner.x, corner.y, corner.x + client.right, corner.y + client.bottom]);
            let RECT { left, top, right, bottom } = monitor.rcMonitor;
            Some((inside, [left, top, right, bottom]))
        }
    }

    /// Where to draw for a game's window. `screen` is what GPUI says of its monitor.
    pub fn area(window: Option<WindowHandleRaw>, screen: Bounds<Pixels>) -> super::Area {
        let Some((inside, monitor)) = window.and_then(window_rects) else {
            return super::Area { monitor: screen, game: Some(screen), scale: 1. };
        };
        let scale = (monitor[2] - monitor[0]) as f32 / f32::from(screen.size.width);
        super::Area { monitor: screen, game: super::covered(inside, monitor, scale, screen), scale }
    }

    /// Moves one of the app's windows, on top of the others that stay on top and without giving it the keyboard. The
    /// window answers with messages: call it while GPUI is not busy.
    pub fn place(window: WindowHandleRaw, origin: Point<Pixels>, scale: f32) {
        let window = hwnd(window);
        let device = |v: Pixels| (f32::from(v) * scale).round() as i32;
        let (mut outer, mut corner) = (RECT::default(), POINT::default());
        // SAFETY: plain calls that fail on a window that is gone.
        unsafe {
            if GetWindowRect(window, &mut outer).is_err() || !ClientToScreen(window, &mut corner).as_bool() {
                return;
            }
            // The origin is of the inside; the window may have a frame around it.
            let x = device(origin.x) - (corner.x - outer.left);
            let y = device(origin.y) - (corner.y - outer.top);
            let flags = SWP_NOACTIVATE | SWP_NOSIZE;
            if let Err(error) = SetWindowPos(window, Some(HWND_TOPMOST), x, y, 0, 0, flags) {
                log::warn!("place window: {error}");
            }
        }
    }

    /// Whether a game's window can be over the overlay: only one that stays on top as well.
    pub fn may_cover(window: WindowHandleRaw) -> bool {
        // SAFETY: a plain query; a window that is gone has no style.
        unsafe { GetWindowLongPtrW(hwnd(window), GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0 }
    }

    /// Puts a window back above the others that stay on top, as a borderless game may.
    pub fn raise(window: WindowHandleRaw) {
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        // SAFETY: fails on a window that is gone.
        if let Err(error) = unsafe { SetWindowPos(hwnd(window), Some(HWND_TOPMOST), 0, 0, 0, 0, flags) } {
            log::warn!("raise window: {error}");
        }
    }

    /// Full paths of the libraries a process has loaded. Empty when Windows denies access.
    pub fn modules(pid: u32) -> Vec<String> {
        let mut paths = Vec::new();
        let mut entry = MODULEENTRY32W { dwSize: size_of::<MODULEENTRY32W>() as u32, ..Default::default() };
        // SAFETY: `entry` carries its own size; the snapshot is closed before returning.
        unsafe {
            let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid) else {
                return paths;
            };
            let mut found = Module32FirstW(snapshot, &mut entry);
            while found.is_ok() {
                let path = entry.szExePath.split(|&c| c == 0).next().unwrap_or_default();
                paths.push(String::from_utf16_lossy(path));
                found = Module32NextW(snapshot, &mut entry);
            }
            let _ = CloseHandle(snapshot);
        }
        paths
    }

    /// The process of the game last given the keyboard back: a pressed key is only for it. By process, because a game
    /// may put another window in the place of its first.
    static GAME: AtomicU32 = AtomicU32::new(0);

    pub fn restore_foreground(window: WindowHandleRaw) {
        let mut pid = 0;
        // SAFETY: an invalid handle is rejected by both calls, and leaves `pid` at 0.
        unsafe {
            GetWindowThreadProcessId(hwnd(window), Some(&mut pid));
            let _ = SetForegroundWindow(hwnd(window));
        }
        GAME.store(pid, Ordering::Relaxed);
    }

    /// Presses a key for the game that just got the keyboard back, unless something else is in front by then. Held like
    /// a finger would: ANR looks at the keyboard once a frame.
    pub fn press(key: u16) {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            if foreground().is_none_or(|(_, pid)| pid != GAME.load(Ordering::Relaxed)) {
                log::warn!("key not pressed: the game is not in front");
                return;
            }
            let own = if crate::hotkeys::extended(key) { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
            for flags in [own, own | KEYEVENTF_KEYUP] {
                // SAFETY: the structure is the keyboard's, as its type says, and its size is given.
                unsafe {
                    let code = MapVirtualKeyW(key.into(), MAPVK_VK_TO_VSC) as u16;
                    let ki = KEYBDINPUT { wVk: VIRTUAL_KEY(key), wScan: code, dwFlags: flags, ..Default::default() };
                    let input = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } };
                    SendInput(&[input], size_of::<INPUT>() as i32);
                }
                std::thread::sleep(Duration::from_millis(80));
            }
        });
    }

    /// The same id GPUI gives this monitor.
    pub fn display_of(window: WindowHandleRaw) -> Option<DisplayId> {
        // SAFETY: `MONITOR_DEFAULTTONEAREST` always yields a monitor.
        let monitor = unsafe { MonitorFromWindow(hwnd(window), MONITOR_DEFAULTTONEAREST) };
        Some(DisplayId::new(monitor.0 as u64))
    }

    /// Where the app's own file is, to replace and restart it.
    pub fn app_file() -> std::io::Result<PathBuf> {
        std::env::current_exe()
    }

    /// The release asset that replaces it.
    pub fn asset() -> Option<&'static str> {
        Some("anr-companion.exe")
    }

    /// Whether there is somewhere to show the tray icon.
    pub fn has_tray() -> bool {
        true
    }

    pub fn set_autostart(on: bool) -> std::io::Result<()> {
        let run = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
        let value = w!("ANR Companion");
        let result = if on {
            let command = HSTRING::from(format!("\"{}\" --background", app_file()?.display()));
            // Size in bytes, including the terminating NUL.
            let size = (command.len() as u32 + 1) * 2;
            // SAFETY: `command` outlives the call and `size` matches it.
            unsafe {
                RegSetKeyValueW(HKEY_CURRENT_USER, run, value, REG_SZ.0, Some(command.as_ptr().cast()), size)
            }
        } else {
            // SAFETY: constant names.
            unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, run, value) }
        };
        if result == ERROR_FILE_NOT_FOUND && !on { Ok(()) } else { result.ok().map_err(std::io::Error::other) }
    }
}
