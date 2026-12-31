//! Everything that only Windows can do. Elsewhere these are inert, so the app builds and tests on Linux.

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

#[cfg(windows)]
mod capture;
#[cfg(windows)]
mod driver;
#[cfg(windows)]
mod intel;
#[cfg(windows)]
mod nvidia;
#[cfg(windows)]
mod radeon;
#[cfg(windows)]
pub use capture::Capture;
#[cfg(windows)]
pub use driver::Driver;
#[cfg(windows)]
pub use windows_impl::*;

#[cfg(not(windows))]
pub use inert::*;

#[cfg(not(windows))]
mod inert {
    use gpui::{DisplayId, Window};

    use super::{Action, Failed, ShellEvent, TrayLabels};
    use crate::gpu::{Card, Reading};

    pub type WindowHandleRaw = isize;

    pub struct Instance;

    pub fn single_instance(_: bool) -> Option<Instance> {
        Some(Instance)
    }

    pub struct Shell;

    impl Shell {
        pub fn new(_: Instance, _: &TrayLabels) -> Shell {
            Shell
        }
        pub fn register(&mut self, _: Vec<(Action, String)>) -> Failed {
            Failed::new()
        }
        pub fn set_tray(&mut self, _: &TrayLabels, _: bool) {}
        pub fn events(&mut self) -> Vec<ShellEvent> {
            Vec::new()
        }
    }

    pub fn make_click_through(_: &Window) {}
    pub fn foreground() -> Option<(WindowHandleRaw, u32)> {
        None
    }
    pub fn restore_foreground(_: WindowHandleRaw) {}
    pub fn exe_of(_: u32) -> Option<std::path::PathBuf> {
        None
    }
    pub fn modules(_: u32) -> Vec<String> {
        Vec::new()
    }
    pub fn display_of(_: WindowHandleRaw) -> Option<DisplayId> {
        None
    }
    pub fn set_autostart(_: bool) -> std::io::Result<()> {
        Ok(())
    }
    pub fn card() -> Option<Card> {
        None
    }

    pub struct Driver;

    impl Driver {
        pub fn start(_: Card) -> Driver {
            Driver
        }
        pub fn poll(&self, _: Option<&std::path::Path>) -> Reading {
            Reading::default()
        }
    }

    pub struct Capture;

    impl Capture {
        pub fn start(_: WindowHandleRaw) -> Capture {
            Capture
        }
        pub fn take(&self) -> Option<std::sync::Arc<crate::glass::Backdrop>> {
            None
        }
    }
}

#[cfg(windows)]
mod windows_impl {
    use std::{
        ffi::{OsString, c_void},
        os::windows::ffi::OsStringExt as _,
        path::PathBuf,
        str::FromStr,
        sync::mpsc,
    };

    use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState, hotkey::HotKey};
    use gpui::{DisplayId, Window};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use tray_icon::{
        Icon, MouseButton, TrayIcon, TrayIconBuilder, TrayIconEvent,
        menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem},
    };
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
            UI::WindowsAndMessaging::{
                GWL_EXSTYLE, GetForegroundWindow, GetWindowLongPtrW, GetWindowThreadProcessId, SWP_FRAMECHANGED,
                SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow, SetWindowLongPtrW,
                SetWindowPos, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
            },
        },
        core::{HSTRING, Interface as _, PWSTR, w},
    };

    use super::{Action, Failed, ShellEvent, TrayLabels};
    use crate::gpu::Card;

    pub type WindowHandleRaw = isize;

    /// Held for the life of the process.
    pub struct Instance {
        show: HANDLE,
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

    enum Raw {
        Hotkey(u32),
        Menu(String),
        TrayOpen,
    }

    /// Global hotkeys and the tray icon. Must live on the UI thread.
    pub struct Shell {
        instance: Instance,
        manager: Option<GlobalHotKeyManager>,
        wanted: Vec<(Action, String)>,
        registered: Vec<(Action, HotKey)>,
        failed: Failed,
        tray: Option<(TrayIcon, MenuItem, CheckMenuItem, MenuItem)>,
        events: mpsc::Receiver<Raw>,
    }

    fn icon() -> Option<Icon> {
        let image = image::load_from_memory(include_bytes!("../assets/impulso-tray.png")).ok()?.into_rgba8();
        let (width, height) = image.dimensions();
        Icon::from_rgba(image.into_raw(), width, height).ok()
    }

    impl Shell {
        pub fn new(instance: Instance, labels: &TrayLabels) -> Shell {
            let (send, events) = mpsc::channel();
            let hotkeys = send.clone();
            GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
                if e.state == HotKeyState::Pressed {
                    let _ = hotkeys.send(Raw::Hotkey(e.id));
                }
            }));
            let menu_send = send.clone();
            MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
                let _ = menu_send.send(Raw::Menu(e.id.0));
            })));
            TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
                if let TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } = e {
                    let _ = send.send(Raw::TrayOpen);
                }
            }));

            let open = MenuItem::with_id("open", &labels.open, true, None);
            let overlay = CheckMenuItem::with_id("overlay", &labels.overlay, true, true, None);
            let quit = MenuItem::with_id("quit", &labels.quit, true, None);
            let menu = Menu::new();
            let tray = menu
                .append_items(&[&open, &overlay, &PredefinedMenuItem::separator(), &quit])
                .map_err(|e| e.to_string())
                .and_then(|()| {
                    let mut builder = TrayIconBuilder::new().with_menu(Box::new(menu)).with_tooltip(&labels.tooltip);
                    if let Some(icon) = icon() {
                        builder = builder.with_icon(icon);
                    }
                    builder.build().map_err(|e| e.to_string())
                })
                .map_err(|e| log::warn!("tray icon: {e}"))
                .ok()
                .map(|tray| (tray, open, overlay, quit));
            Shell {
                instance,
                manager: GlobalHotKeyManager::new().map_err(|e| log::warn!("hotkeys: {e}")).ok(),
                wanted: Vec::new(),
                registered: Vec::new(),
                failed: Failed::new(),
                tray,
                events,
            }
        }

        /// Makes the registered hotkeys match `wanted`; returns the ones another program holds.
        pub fn register(&mut self, wanted: Vec<(Action, String)>) -> Failed {
            if wanted == self.wanted {
                return self.failed.clone();
            }
            let Some(manager) = &self.manager else { return Failed::new() };
            for (_, key) in self.registered.drain(..) {
                let _ = manager.unregister(key);
            }
            // A key that failed stays reported while it is not wanted (F11 comes and goes).
            self.failed.retain(|action| !wanted.iter().any(|w| w.0 == *action));
            for (action, name) in &wanted {
                match HotKey::from_str(name).map_err(|e| e.to_string()).and_then(|key| {
                    manager.register(key).map_err(|e| e.to_string())?;
                    Ok(key)
                }) {
                    Ok(key) => self.registered.push((*action, key)),
                    Err(error) => {
                        log::warn!("{name}: {error}");
                        self.failed.insert(*action);
                    }
                }
            }
            self.wanted = wanted;
            self.failed.clone()
        }

        pub fn set_tray(&mut self, labels: &TrayLabels, overlay_on: bool) {
            if let Some((_, open, overlay, quit)) = &self.tray {
                if open.text() != labels.open {
                    open.set_text(&labels.open);
                    overlay.set_text(&labels.overlay);
                    quit.set_text(&labels.quit);
                }
                // The system toggles the mark on click; keep it showing the truth.
                if overlay.is_checked() != overlay_on {
                    overlay.set_checked(overlay_on);
                }
            }
        }

        pub fn events(&mut self) -> Vec<ShellEvent> {
            let mut out: Vec<ShellEvent> = self
                .events
                .try_iter()
                .filter_map(|raw| match raw {
                    Raw::Hotkey(id) => self.registered.iter().find(|r| r.1.id() == id).map(|r| match r.0 {
                        Action::ToggleHud => ShellEvent::ToggleHud,
                        _ => ShellEvent::OpenMenu,
                    }),
                    Raw::Menu(id) => match id.as_str() {
                        "open" => Some(ShellEvent::Open),
                        "overlay" => Some(ShellEvent::ToggleHud),
                        _ => Some(ShellEvent::Quit),
                    },
                    Raw::TrayOpen => Some(ShellEvent::Open),
                })
                .collect();
            // SAFETY: the event handle lives as long as `self.instance`.
            if unsafe { WaitForSingleObject(self.instance.show, 0) } == WAIT_OBJECT_0 {
                out.push(ShellEvent::Open);
            }
            out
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

    pub fn restore_foreground(window: WindowHandleRaw) {
        // SAFETY: an invalid handle is rejected by the call.
        let _ = unsafe { SetForegroundWindow(hwnd(window)) };
    }

    /// The same id GPUI gives this monitor.
    pub fn display_of(window: WindowHandleRaw) -> Option<DisplayId> {
        // SAFETY: `MONITOR_DEFAULTTONEAREST` always yields a monitor.
        let monitor = unsafe { MonitorFromWindow(hwnd(window), MONITOR_DEFAULTTONEAREST) };
        Some(DisplayId::new(monitor.0 as u64))
    }

    pub fn set_autostart(on: bool) -> std::io::Result<()> {
        let run = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
        let value = w!("ANR Companion");
        let result = if on {
            let command = HSTRING::from(format!("\"{}\" --background", std::env::current_exe()?.display()));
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
