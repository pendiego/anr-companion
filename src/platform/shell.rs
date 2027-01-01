//! Global hotkeys and the tray icon, the same on both systems.

#[cfg(windows)]
use std::sync::LazyLock;
use std::{str::FromStr, sync::mpsc, time::Instant};

use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState, hotkey::HotKey};
use tray_icon::{
    Icon, MouseButton, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};

use super::{Action, Failed, Instance, ShellEvent, TrayLabels, menu_text, stays};

enum Raw {
    Hotkey(u32),
    Menu(String),
    TrayOpen,
    /// The desktop's own shortcut for the menu.
    #[cfg(target_os = "linux")]
    OpenMenu,
}

/// Global hotkeys and the tray icon. Must live on the UI thread.
pub struct Shell {
    instance: Instance,
    manager: Option<GlobalHotKeyManager>,
    wanted: Vec<(Action, String)>,
    registered: Vec<(Action, HotKey)>,
    failed: Failed,
    tray: Option<Tray>,
    /// What the menu has to say; it waits while the menu is open.
    next: (TrayLabels, bool),
    events: mpsc::Receiver<Raw>,
    #[cfg(target_os = "linux")]
    portal: Option<super::Portal>,
    /// When the menu key last did something.
    menu_pressed: Option<Instant>,
}

struct Tray {
    /// Held so the icon stays.
    _icon: TrayIcon,
    menu: Menu,
    /// The running game's line and the one under it: in the menu only while there is a game.
    game: MenuItem,
    line: PredefinedMenuItem,
    open: MenuItem,
    settings: MenuItem,
    overlay: CheckMenuItem,
    quit: MenuItem,
    /// What the menu says now.
    shown: Option<TrayLabels>,
}

impl Tray {
    fn write(&mut self, labels: &TrayLabels) {
        // The Linux tray has no column for keys.
        let key = |key| if cfg!(windows) { key } else { "" };
        self.open.set_text(menu_text(&labels.open, key(&labels.open_key)));
        self.settings.set_text(menu_text(&labels.settings, ""));
        self.overlay.set_text(menu_text(&labels.overlay, key(&labels.overlay_key)));
        self.quit.set_text(menu_text(&labels.quit, ""));
        let listed = self.shown.as_ref().is_some_and(|shown| shown.game.is_some());
        if let Some(game) = &labels.game {
            self.game.set_text(menu_text(game, ""));
            if !listed && let Err(error) = self.menu.prepend_items(&[&self.game, &self.line]) {
                log::warn!("tray menu: {error}");
            }
        } else if listed && let Err(error) = self.menu.remove(&self.game).and_then(|()| self.menu.remove(&self.line)) {
            log::warn!("tray menu: {error}");
        }
        self.shown = Some(labels.clone());
    }
}

/// The tray menu follows the system's light or dark theme, as the taskbar does. Windows has no public way to ask for
/// that: these are numbered functions of `uxtheme.dll` (see ysc3839/win32-darkmode, which `muda` also follows).
#[cfg(windows)]
fn follow_theme() {
    use windows::core::{PCSTR, w};

    use super::driver::{function, library};

    static FLUSH: LazyLock<Option<unsafe extern "system" fn()>> = LazyLock::new(|| {
        // Before 1809 (build 17763) these numbers are other functions.
        let build: u32 = sysinfo::System::kernel_version().ok()?.parse().ok()?;
        if build < 17763 {
            return None;
        }
        let uxtheme = library(w!("uxtheme.dll"))?;
        // SAFETY: 135 takes one integer, `true` in 1809 and "allow dark" from 1903: 1 both times. 136 takes nothing.
        unsafe {
            let allow: unsafe extern "system" fn(i32) -> i32 = function(uxtheme, PCSTR(135 as _))?;
            allow(1);
            function(uxtheme, PCSTR(136 as _))
        }
    });
    // The theme may have changed since the menu was last open.
    if let Some(flush) = *FLUSH {
        // SAFETY: as above.
        unsafe { flush() }
    }
}

#[cfg(not(windows))]
fn follow_theme() {}

/// Whether a menu of this thread is open. Windows runs it in a loop of its own, where our timers may still run.
#[cfg(windows)]
fn menu_open() -> bool {
    use windows::Win32::{
        System::Threading::GetCurrentThreadId,
        UI::WindowsAndMessaging::{GUI_INMENUMODE, GUITHREADINFO, GetGUIThreadInfo},
    };

    let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    // SAFETY: `info` is sized as the call asks.
    unsafe { GetGUIThreadInfo(GetCurrentThreadId(), &mut info) }.is_ok() && info.flags.contains(GUI_INMENUMODE)
}

/// The Linux tray's menu is drawn by the desktop, which takes changes as they come.
#[cfg(not(windows))]
fn menu_open() -> bool {
    false
}

fn icon() -> Option<Icon> {
    let image = image::load_from_memory(include_bytes!("../../assets/impulso-tray.png")).ok()?.into_rgba8();
    let (width, height) = image.dimensions();
    Icon::from_rgba(image.into_raw(), width, height).ok()
}

/// A click opens the app: a double one on Windows. Linux trays only ever report single ones.
fn opens(event: &TrayIconEvent) -> bool {
    #[cfg(windows)]
    return matches!(event, TrayIconEvent::DoubleClick { button: MouseButton::Left, .. });
    #[cfg(not(windows))]
    matches!(event, TrayIconEvent::Click { button: MouseButton::Left, button_state: tray_icon::MouseButtonState::Up, .. })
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
        #[cfg(target_os = "linux")]
        let portal = {
            let send = send.clone();
            super::Portal::start(move || {
                let _ = send.send(Raw::OpenMenu);
            })
        };
        TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
            // A click arrives before its menu opens.
            if matches!(e, TrayIconEvent::Click { .. }) {
                follow_theme();
            }
            if opens(&e) {
                let _ = send.send(Raw::TrayOpen);
            }
        }));

        follow_theme();
        // Their words come from `write`.
        let game = MenuItem::with_id("game", "", false, None);
        let line = PredefinedMenuItem::separator();
        let open = MenuItem::with_id("open", "", true, None);
        let settings = MenuItem::with_id("settings", "", true, None);
        let overlay = CheckMenuItem::with_id("overlay", "", true, true, None);
        let quit = MenuItem::with_id("quit", "", true, None);
        let menu = Menu::new();
        let tray = menu
            .append_items(&[&open, &settings, &overlay, &PredefinedMenuItem::separator(), &quit])
            .map_err(|e| e.to_string())
            .and_then(|()| {
                let builder = TrayIconBuilder::new().with_menu(Box::new(menu.clone()));
                let mut builder = builder.with_tooltip(&labels.tooltip);
                if let Some(icon) = icon() {
                    builder = builder.with_icon(icon);
                }
                builder.build().map_err(|e| e.to_string())
            })
            .map_err(|e| log::warn!("tray icon: {e}"))
            .ok()
            .map(|_icon| {
                let mut tray = Tray { _icon, menu, game, line, open, settings, overlay, quit, shown: None };
                tray.write(labels);
                tray
            });
        Shell {
            instance,
            manager: GlobalHotKeyManager::new().map_err(|e| log::warn!("hotkeys: {e}")).ok(),
            wanted: Vec::new(),
            registered: Vec::new(),
            failed: Failed::new(),
            tray,
            next: (labels.clone(), true),
            events,
            #[cfg(target_os = "linux")]
            portal,
            menu_pressed: None,
        }
    }

    /// Makes the registered hotkeys match `wanted`; returns the ones another program holds.
    pub fn register(&mut self, wanted: Vec<(Action, String)>) -> Failed {
        if wanted == self.wanted {
            return self.failed.clone();
        }
        // The overlay key stays free outside the game, so it never becomes a desktop shortcut.
        #[cfg(target_os = "linux")]
        if let Some(portal) = &self.portal
            && let Some((_, chord)) = wanted.iter().find(|(action, _)| *action == Action::OpenMenu)
        {
            portal.bind(chord);
        }
        let Some(manager) = &self.manager else { return Failed::new() };
        // Only what changed: the menu's key may still be held when the focus moves.
        self.registered.retain(|(action, key)| {
            let kept = stays(*action, &self.wanted, &wanted);
            if !kept {
                let _ = manager.unregister(*key);
            }
            kept
        });
        // A key that failed stays reported while it is not wanted (F11 comes and goes).
        self.failed.retain(|action| !wanted.iter().any(|w| w.0 == *action));
        for (action, name) in &wanted {
            if self.registered.iter().any(|(held, _)| held == action) {
                continue;
            }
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
        self.next = (labels.clone(), overlay_on);
        self.draw_menu();
    }

    /// Never while the menu is open: its lines would move under the pointer.
    fn draw_menu(&mut self) {
        let Some(tray) = &mut self.tray else { return };
        if menu_open() {
            return;
        }
        let (labels, overlay_on) = &self.next;
        if tray.shown.as_ref() != Some(labels) {
            tray.write(labels);
        }
        // The system toggles the mark on click; keep it showing the truth.
        if tray.overlay.is_checked() != *overlay_on {
            tray.overlay.set_checked(*overlay_on);
        }
    }

    pub fn events(&mut self) -> Vec<ShellEvent> {
        // What waited for the menu to close.
        self.draw_menu();
        let mut out = Vec::new();
        for raw in self.events.try_iter() {
            let event = match raw {
                Raw::Hotkey(id) => self.registered.iter().find(|r| r.1.id() == id).map(|r| match r.0 {
                    Action::ToggleHud => ShellEvent::ToggleHud,
                    _ => ShellEvent::OpenMenu,
                }),
                Raw::Menu(id) => match id.as_str() {
                    "open" => Some(ShellEvent::Open),
                    "settings" => Some(ShellEvent::Settings),
                    "overlay" => Some(ShellEvent::ToggleHud),
                    "quit" => Some(ShellEvent::Quit),
                    _ => None,
                },
                Raw::TrayOpen => Some(ShellEvent::Open),
                // Ignored while no key is wanted: the desktop keeps the old one bound.
                #[cfg(target_os = "linux")]
                Raw::OpenMenu => {
                    self.wanted.iter().any(|w| w.0 == Action::OpenMenu).then_some(ShellEvent::OpenMenu)
                }
            };
            // The desktop's shortcut and ours may both hear one press.
            if cfg!(target_os = "linux") && event == Some(ShellEvent::OpenMenu) {
                let recent = self.menu_pressed.is_some_and(|at| at.elapsed().as_millis() < 300);
                if recent {
                    continue;
                }
                self.menu_pressed = Some(Instant::now());
            }
            out.extend(event);
        }
        if self.instance.asked() {
            out.push(ShellEvent::Open);
        }
        out
    }
}
