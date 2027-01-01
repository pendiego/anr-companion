//! Global hotkeys and the tray icon, the same on both systems.

use std::{str::FromStr, sync::mpsc, time::Instant};

use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState, hotkey::HotKey};
use tray_icon::{
    Icon, MouseButton, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};

use super::{Action, Failed, Instance, ShellEvent, TrayLabels, stays};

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
    tray: Option<(TrayIcon, MenuItem, CheckMenuItem, MenuItem)>,
    events: mpsc::Receiver<Raw>,
    #[cfg(target_os = "linux")]
    portal: Option<super::Portal>,
    /// When the menu key last did something.
    menu_pressed: Option<Instant>,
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
            if opens(&e) {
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
        let mut out = Vec::new();
        for raw in self.events.try_iter() {
            let event = match raw {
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
