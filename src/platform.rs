//! Everything that depends on the system: Windows below, Linux in `platform/linux/`.

use std::collections::HashSet;

use crate::hotkeys::{Action, Shortcuts};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellEvent {
    ToggleHud,
    OpenMenu,
    /// Tray "open", tray double click or a second instance.
    Open,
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

pub struct TrayLabels {
    pub open: String,
    pub overlay: String,
    pub quit: String,
    pub tooltip: String,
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
#[cfg(any(windows, target_os = "linux"))]
mod nvml;
#[cfg(windows)]
mod radeon;
#[cfg(windows)]
pub use capture::Capture;
#[cfg(windows)]
pub use driver::Driver;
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

    use gpui::{Bounds, DisplayId, Pixels, Window};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::{
        Win32::{
            Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND, GetLastError, HANDLE, HWND, WAIT_OBJECT_0},
            Graphics::{
                Dwm::{
                    DWMNCRP_DISABLED, DWMWA_NCRENDERING_POLICY, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
                    DwmSetWindowAttribute,
                },
                Dxgi::{
                    CreateDXGIFactory1, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, IDXGIAdapter1, IDXGIDevice, IDXGIFactory6,
                },
                Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow},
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
                    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC,
                    MapVirtualKeyW, SendInput, VIRTUAL_KEY,
                },
                WindowsAndMessaging::{
                    GWL_EXSTYLE, GetForegroundWindow, GetWindowLongPtrW, GetWindowThreadProcessId, SWP_FRAMECHANGED,
                    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow, SetWindowLongPtrW,
                    SetWindowPos, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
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

    /// Clicks go to whatever is underneath, and the window never takes focus or shows in Alt+Tab.
    pub fn make_click_through(window: &Window) {
        let Ok(handle) = HasWindowHandle::window_handle(window) else { return };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else { return };
        let hwnd = hwnd(handle.hwnd.get());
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

    /// The part of a display the app may cover: all of it.
    pub fn area(_: Option<WindowHandleRaw>, screen: Bounds<Pixels>) -> Bounds<Pixels> {
        screen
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
            for flags in [KEYBD_EVENT_FLAGS(0), KEYEVENTF_KEYUP] {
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
