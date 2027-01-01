#![windows_subsystem = "windows"]
//! Wiring: tray, hotkeys, process and focus detection, and which windows exist.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    io::Write as _,
    path::PathBuf,
    rc::{Rc, Weak},
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

use anr_companion::{
    config::{Config, Position},
    game, hotkeys,
    pad::{self, Mode, Navigator, Pad, PadKind, Press},
    platform::{self, APP_ID, Area, Capture, Driver, PadReader, Shell, ShellEvent, TrayLabels},
    report,
    selfupdate,
    state::AppState,
    theme,
    ui::{
        Menu, Page,
        hud::{self, Tip},
    },
    updater::{self, Latest},
};
use gpui::{
    AnyWindowHandle, App, AppContext as _, Bounds, DisplayId, Entity, Pixels, Point, QuitMode, Size, TitlebarOptions,
    WindowBackgroundAppearance, WindowBounds, WindowDecorations, WindowHandle, WindowKind, WindowOptions, point, px,
    size,
};
use gpui_component::{Root, TitleBar};
use rust_i18n::t;

rust_i18n::i18n!("locales", fallback = "en");

const TICK: Duration = Duration::from_millis(100);
/// How often to act on the controllers while one is held or the menu is over the game.
const PAD_TICK: Duration = Duration::from_millis(16);
/// How long a tip stays.
const TIP: Duration = Duration::from_secs(7);
/// How often to look for a new ANR, in ticks: 6 hours, or 5 minutes while offline.
const CHECK: u64 = 6 * 60 * 60 * 10;
const RETRY: u64 = 5 * 60 * 10;

/// How many looks after the game comes to the front the overlay is put on top again: a borderless game may declare
/// itself on top a moment later.
const RAISES: u8 = 4;

/// Windows open asynchronously: until then the handle is `None` and the generation says which request it is.
struct MenuWindow {
    handle: Option<WindowHandle<Root>>,
    over_game: bool,
    /// Over a game: whether it was itself in front already.
    shown: bool,
    /// The page asked for while the window was still opening.
    go: Option<Page>,
    generation: u64,
}

/// The overlay or a tip.
struct HudWindow {
    handle: Option<AnyWindowHandle>,
    placement: HudPlacement,
    generation: u64,
}

#[derive(Clone, PartialEq)]
struct HudPlacement {
    /// What to show instead of the overlay.
    tip: Option<Tip>,
    display: Option<DisplayId>,
    /// The monitor, and what of it the window goes on.
    area: Option<(Bounds<Pixels>, Bounds<Pixels>)>,
    size: Size<Pixels>,
    position: Position,
}

impl HudPlacement {
    /// Where the window's top left corner goes: never off the monitor, however little of the game is on it.
    fn origin(&self) -> Option<Point<Pixels>> {
        let (monitor, area) = self.area?;
        let (h, v) = self.position.anchor();
        let along = |index: u8, start: Pixels, length: Pixels, own: Pixels| match index {
            // The window carries its own margin.
            0 => start,
            1 => start + (length - own) / 2.,
            _ => start + length - own,
        };
        let on = |at: Pixels, start: Pixels, length: Pixels, own: Pixels| at.min(start + length - own).max(start);
        let x = along(h, area.origin.x, area.size.width, self.size.width);
        let y = along(v, area.origin.y, area.size.height, self.size.height);
        Some(point(
            on(x, monitor.origin.x, monitor.size.width, self.size.width),
            on(y, monitor.origin.y, monitor.size.height, self.size.height),
        ))
    }
}

/// The controllers, while they are read.
struct Pads {
    reader: PadReader,
    navigator: Navigator,
    /// What they hold now, and whose symbols that is.
    held: (Pad, PadKind),
    since: Instant,
}

struct Controller {
    state: Entity<AppState>,
    shell: Shell,
    menu: Option<MenuWindow>,
    driver: Option<Driver>,
    /// The overlay, then the tip.
    huds: [Option<HudWindow>; 2],
    tip: Option<(Tip, Instant)>,
    /// The game that was told which keys there are.
    greeted: Option<u32>,
    recording: bool,
    me: Weak<RefCell<Controller>>,
    generation: u64,
    /// The game's window, for placing the HUD and giving focus back.
    game_window: Option<platform::WindowHandleRaw>,
    /// Where that window was at the last look.
    seen: Option<(DisplayId, Area)>,
    /// Looks left at which to put the overlay on top again.
    raises: u8,
    autostart: Option<bool>,
    /// Live processes that belong to a known game.
    processes: HashMap<u32, PathBuf>,
    /// How many times each process was asked for its libraries.
    module_checks: HashMap<u32, u32>,
    /// The process in front, last time we looked.
    front: u32,
    /// How many games the last full process list knew about.
    scanned: Option<usize>,
    /// Something changed, so hotkeys, tray and HUD may have to follow.
    stale: Rc<Cell<bool>>,
    /// The user asked to quit while a game's files were being replaced.
    quitting: bool,
    pads: Option<Pads>,
}

fn tray_labels(state: &AppState) -> TrayLabels {
    let game = state.current.as_ref().and_then(|current| state.game(&current.0)).map(|game| {
        // The same test as in the panel over the game (ui/quick.rs).
        let active = state.metrics.has_data() && state.metrics.warning.is_none();
        format!("{} · {}", game.name, t!(if active { "quick.active" } else { "quick.inactive" }))
    });
    TrayLabels {
        game,
        open: t!("tray.open").into_owned(),
        settings: t!("nav.preferences").into_owned(),
        overlay: t!("tray.overlay").into_owned(),
        quit: t!("tray.quit").into_owned(),
        tooltip: t!("app.name").into_owned(),
        open_key: state.config.shortcuts.open_menu.clone(),
        overlay_key: state.config.shortcuts.toggle_hud.clone(),
    }
}

impl Controller {
    /// `back` gives a game under the menu the keyboard again.
    fn close_menu(&mut self, back: bool, cx: &mut App) {
        let Some(menu) = self.menu.take() else { return };
        if let Some(handle) = menu.handle {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        }
        self.menu_closed(back && menu.over_game, cx);
    }

    /// `to_game`: the game gets the keyboard back, and the key asked for with it. Otherwise that key is dropped.
    fn menu_closed(&mut self, to_game: bool, cx: &mut App) {
        self.state.update(cx, |state, cx| {
            state.capturing = false;
            state.dismiss_menu = false;
            cx.notify();
        });
        let state = self.state.read(cx);
        let changed = state.current.as_ref().is_some_and(|current| state.restart_needed.contains(&current.0));
        let key = self.state.update(cx, |state, _| state.press.take());
        if to_game && let Some(game) = self.game_window {
            platform::restore_foreground(game);
            if let Some(key) = key.and_then(|chord| hotkeys::vk(&chord)) {
                platform::press(key);
            }
            if changed {
                self.tip = Some((Tip::Saved, Instant::now()));
            }
        }
    }

    /// The first time the window closes, a word about where the app went.
    fn farewell(&mut self, cx: &mut App) {
        if self.quitting || self.state.read(cx).config.tray_notice_shown {
            return;
        }
        let me = self.me.clone();
        cx.spawn(async move |cx| {
            // Asks the desktop: not on the UI thread.
            let tray = cx.background_spawn(async { platform::has_tray() }).await;
            let Some(me) = me.upgrade() else { return };
            let mut me = me.borrow_mut();
            // Unless the window is back already.
            if me.menu.is_none() {
                me.tip = Some((Tip::Closed { tray }, Instant::now()));
                me.stale.set(true);
            }
        })
        .detach();
        self.state.update(cx, |state, cx| {
            state.config.tray_notice_shown = true;
            state.save_config();
            cx.notify();
        });
    }

    fn open_menu(&mut self, over_game: bool, cx: &mut App) {
        if let Some(menu) = &self.menu {
            // Still opening, or already there.
            if menu.over_game == over_game
                && menu.handle.is_none_or(|h| h.update(cx, |_, window, _| window.activate_window()).is_ok())
            {
                return;
            }
            // The whole window takes the keyboard next: the game does not get it back on the way.
            self.close_menu(over_game, cx);
        }
        // The list says what is running, even in the background.
        self.scanned = None;
        let seen = on_screen(self.game_window, cx);
        // On Linux a display is every monitor: the windows go on the game's.
        let monitor = seen.map(|(_, area)| area.monitor);
        let over = seen.filter(|_| over_game).map(|(display, area)| {
            let (bounds, on_game) = platform::menu_area(area.game.unwrap_or(area.monitor), area.monitor);
            (display, bounds, on_game)
        });
        let on_game = over.is_some_and(|over| over.2);
        let options = if let Some((display, bounds, _)) = over {
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                app_id: Some(APP_ID.into()),
                titlebar: None,
                kind: WindowKind::PopUp,
                is_movable: false,
                is_resizable: false,
                is_minimizable: false,
                display_id: Some(display),
                // The panels are our own glass; around them the game shows through.
                window_background: WindowBackgroundAppearance::Transparent,
                ..Default::default()
            }
        } else {
            let wanted = size(px(1200.), px(800.));
            let bounds = monitor.map_or_else(
                || Bounds::centered(None, wanted, cx),
                |area| Bounds::centered_at(area.center(), wanted),
            );
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                app_id: Some(APP_ID.into()),
                // The title bar we draw hides its buttons when the window manager draws one too.
                window_decorations: cfg!(target_os = "linux").then_some(WindowDecorations::Client),
                titlebar: Some(TitlebarOptions {
                    title: Some(t!("app.name").into_owned().into()),
                    ..TitleBar::title_bar_options()
                }),
                window_min_size: Some(size(px(880.), px(600.))),
                ..Default::default()
            }
        };
        let state = self.state.clone();
        // Off the game's picture, glass showing it would not line up.
        let capture = self.game_window.filter(|_| on_game).map(Capture::start);
        let opened = cx.open_window(options, move |window, cx| {
            let menu = cx.new(|cx| {
                let mut menu = Menu::new(state.clone(), over_game, window, cx);
                if let Some(capture) = capture {
                    menu.watch(capture, cx);
                }
                menu
            });
            cx.new(|cx| Root::new(menu, window, cx))
        });
        self.generation += 1;
        let (me, generation) = (self.me.clone(), self.generation);
        self.menu = Some(MenuWindow { handle: None, over_game, shown: false, go: None, generation });
        cx.spawn(async move |cx| {
            let opened = opened.await;
            cx.update(|cx| {
                let Some(me) = me.upgrade() else { return };
                let mut me = me.borrow_mut();
                let current = me.menu.as_mut().filter(|m| m.generation == generation);
                match (opened, current) {
                    (Ok(handle), Some(menu)) => {
                        menu.handle = Some(handle);
                        cx.activate(true);
                        let _ = handle.update(cx, |_, window, _| {
                            window.activate_window();
                            if over_game {
                                platform::take_focus(window);
                            }
                        });
                        me.turn_page(cx);
                    }
                    // Closed before it appeared.
                    (Ok(handle), None) => {
                        let _ = handle.update(cx, |_, window, _| window.remove_window());
                    }
                    (Err(error), current) => {
                        log::error!("menu window: {error:#}");
                        if current.is_some() {
                            me.menu = None;
                        }
                    }
                }
            });
        })
        .detach();
    }

    /// Takes the menu window to the page asked for, once there is a window.
    fn turn_page(&mut self, cx: &mut App) {
        let Some(menu) = &mut self.menu else { return };
        let Some(handle) = menu.handle else { return };
        let Some(page) = menu.go.take() else { return };
        let _ = handle.update(cx, |root, _, cx| {
            if let Ok(view) = root.view().clone().downcast::<Menu>() {
                view.update(cx, |menu, cx| menu.go(page, cx));
            }
        });
    }

    /// Where something of this size goes on the game's screen.
    fn placement(&self, tip: Option<Tip>, cx: &App) -> HudPlacement {
        let state = self.state.read(cx);
        let hud = &state.config.hud;
        let size = match &tip {
            Some(tip) => tip.window_size(cx),
            None => hud::window_size(&state.metrics, hud, Instant::now(), cx),
        };
        let position = tip.as_ref().map_or(hud.position, |tip| tip.position(hud.position));
        // The game may move to another monitor. The tray is on the main one.
        let game = self.game_window.filter(|_| !matches!(tip, Some(Tip::Closed { .. })));
        let seen = on_screen(game, cx);
        let area = seen.map(|(_, area)| (area.monitor, area.game.unwrap_or(area.monitor)));
        HudPlacement { tip, display: seen.map(|seen| seen.0), area, size, position }
    }

    /// Puts the overlay and the tip back on top, without taking the keyboard from the game.
    fn raise_huds(&self, cx: &mut App) {
        for window in self.huds.iter().flatten().filter_map(|hud| hud.handle) {
            if let Ok(Some(own)) = window.update(cx, |_, window, _| platform::handle_of(window)) {
                cx.spawn(async move |_| platform::raise(own)).detach();
            }
        }
    }

    /// Says what there is to say now and then: which keys there are, that a recording began.
    fn sync_tip(&mut self, cx: &App) {
        let state = self.state.read(cx);
        let keys = &state.config.shortcuts;
        let playing = state.current.as_ref().filter(|_| state.hud_visible()).map(|current| current.1);
        let recording = state.metrics.recording_since.is_some();
        if std::mem::replace(&mut self.recording, recording) != recording && recording && !keys.record.is_empty() {
            self.tip = Some((Tip::Recording(keys.record.clone()), Instant::now()));
        } else if playing.is_some() && self.greeted != playing {
            self.greeted = playing;
            let tip = Tip::Keys { menu: keys.open_menu.clone(), overlay: keys.toggle_hud.clone() };
            self.tip = Some((tip, Instant::now()));
        }
    }

    /// Creates, moves or destroys the windows of the overlay and the tip so they match the state.
    fn sync_huds(&mut self, cx: &mut App) {
        self.sync_tip(cx);
        let visible = self.state.read(cx).hud_visible();
        let overlay = visible.then(|| self.placement(None, cx));
        let tip = self.tip.as_ref().map(|tip| &tip.0);
        let tip = tip.filter(|tip| visible || matches!(tip, Tip::Closed { .. })).cloned();
        let tip = tip.map(|tip| self.placement(Some(tip), cx));
        self.sync_hud(0, overlay, cx);
        self.sync_hud(1, tip, cx);
    }

    fn sync_hud(&mut self, slot: usize, wanted: Option<HudPlacement>, cx: &mut App) {
        if self.huds[slot].as_ref().map(|h| &h.placement) == wanted.as_ref() {
            return;
        }
        // Only somewhere else on the same monitor: move the window, as making another one would blink.
        if let (Some(hud), Some(next)) = (&mut self.huds[slot], &wanted)
            && (&hud.placement.tip, hud.placement.size, hud.placement.display) == (&next.tip, next.size, next.display)
            && let Some(window) = hud.handle
            && let Some(origin) = next.origin()
            && let Ok((Some(own), scale)) =
                window.update(cx, |_, window, _| (platform::handle_of(window), window.scale_factor()))
        {
            hud.placement = next.clone();
            cx.spawn(async move |_| platform::place(own, origin, scale)).detach();
            return;
        }
        if let Some(window) = self.huds[slot].take().and_then(|h| h.handle) {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
        let Some(placement) = wanted else { return };
        let (Some(display), Some(origin)) = (placement.display, placement.origin()) else { return };
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds { origin, size: placement.size })),
            titlebar: None,
            focus: false,
            kind: WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            display_id: Some(display),
            app_id: Some(APP_ID.into()),
            // No blur: it would cost GPU for the whole game.
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        };
        let (state, tip) = (self.state.clone(), placement.tip.clone());
        let opened = cx.open_window(options, move |window, cx| {
            platform::make_click_through(window);
            cx.new(|cx| hud::HudView::new(state, tip, cx))
        });
        self.generation += 1;
        let (me, generation) = (self.me.clone(), self.generation);
        self.huds[slot] = Some(HudWindow { handle: None, placement, generation });
        cx.spawn(async move |cx| {
            let opened = opened.await;
            cx.update(|cx| {
                let Some(me) = me.upgrade() else { return };
                let mut me = me.borrow_mut();
                match (opened, me.huds[slot].as_mut().filter(|h| h.generation == generation)) {
                    (Ok(window), Some(hud)) => hud.handle = Some(window.into()),
                    (Ok(window), None) => {
                        let _ = window.update(cx, |_, window, _| window.remove_window());
                    }
                    // Stays recorded, so a failing placement is not retried every tick.
                    (Err(error), _) => log::error!("HUD window: {error:#}"),
                }
            });
        })
        .detach();
    }

    fn handle(&mut self, event: ShellEvent, cx: &mut App) {
        match event {
            ShellEvent::ToggleHud => self.state.update(cx, |state, cx| {
                state.config.hud.hidden ^= true;
                state.save_config();
                cx.notify();
            }),
            ShellEvent::OpenMenu => {
                // Ctrl+F11 closes an open menu.
                if self.menu.as_ref().is_some_and(|m| m.over_game) {
                    self.state.update(cx, |state, cx| {
                        state.dismiss_menu = true;
                        cx.notify();
                    });
                } else {
                    self.check_focus(cx);
                    let over_game = self.game_in_front(cx);
                    self.open_menu(over_game, cx);
                }
            }
            ShellEvent::Open => self.open_menu(false, cx),
            ShellEvent::Settings => {
                self.open_menu(false, cx);
                if let Some(menu) = &mut self.menu {
                    menu.go = Some(Page::Preferences);
                }
                self.turn_page(cx);
            }
            ShellEvent::Quit => self.quitting = true,
        }
    }

    /// A game shows up by coming to the front: far cheaper than listing every process now and then.
    fn check_focus(&mut self, cx: &mut App) {
        let front = platform::foreground();
        let pid = front.map_or(0, |f| f.1);
        if std::mem::replace(&mut self.front, pid) != pid
            && !self.processes.contains_key(&pid)
            && let Some(exe) = platform::exe_of(pid)
            && self.state.read(cx).is_game(&exe)
        {
            self.processes.insert(pid, exe);
            self.processes_changed(cx);
        }
        let state = self.state.read(cx);
        let focused = matches!(&state.current, Some((_, game)) if *game == pid);
        let (was_focused, mut another) = (state.focused, false);
        // By who is in front now: what the state says is from the last look, and the window may be someone else's.
        let playing = focused || self.processes.get(&pid).is_some_and(|exe| !game::is_helper(exe));
        if playing && self.game_window != front.map(|f| f.0) {
            self.game_window = front.map(|f| f.0);
            self.stale.set(true);
            another = true;
        }
        // The game may move, change size or leave fullscreen without anything else changing.
        if playing {
            let seen = on_screen(self.game_window, cx);
            if self.seen != seen {
                self.seen = seen;
                self.stale.set(true);
            }
        }
        if focused && (another || !was_focused) {
            self.raises = RAISES;
        }
        if focused && self.raises > 0 {
            self.raises -= 1;
            if self.game_window.is_some_and(platform::may_cover) {
                self.raise_huds(cx);
            }
        }
        if focused != was_focused {
            self.state.update(cx, |state, cx| {
                state.focused = focused;
                cx.notify();
            });
        }
        // Another program came to the front: the menu goes, and the keyboard stays there.
        let (front, own) = (front.map(|f| f.1), std::process::id());
        let left = self.menu.as_mut().filter(|menu| menu.over_game && !Menu::picker_open());
        if left.is_some_and(|menu| platform::left_behind(front, own, playing, &mut menu.shown)) {
            self.close_menu(false, cx);
        }
    }

    /// Whether a known game is in front, with or without ANR.
    fn game_in_front(&self, cx: &App) -> bool {
        self.state.read(cx).focused || self.processes.get(&self.front).is_some_and(|exe| !game::is_helper(exe))
    }

    /// Reads the controllers while a known game is open. Returns the keys that makes for the menu over the game,
    /// that menu's window, and when to look again.
    fn follow_pads(&mut self, cx: &mut App) -> (Option<AnyWindowHandle>, Vec<&'static str>, Duration) {
        let over = self.menu.as_ref().filter(|menu| menu.over_game);
        let (open, window) = (over.is_some(), over.and_then(|menu| menu.handle));
        let state = self.state.read(cx);
        let playing = self.processes.values().any(|exe| !game::is_helper(exe));
        // Turned off from the menu itself, the controller still works until that menu goes.
        if !(playing && state.config.controller || open && self.pads.is_some()) {
            if self.pads.take().is_some() {
                self.set_pad(None, cx);
            }
            return (None, Vec::new(), TICK);
        }
        let mode = match window {
            None => Mode::Closed,
            Some(_) if state.capturing => Mode::Capturing,
            Some(_) => Mode::Open,
        };
        if self.pads.is_none() {
            let held = (Pad::default(), PadKind::Xbox);
            let new = |reader| Pads { reader, navigator: Navigator::default(), held, since: Instant::now() };
            self.pads = PadReader::start().map(new);
        }
        let Some(pads) = &mut self.pads else { return (None, Vec::new(), TICK) };
        let now = pads.since.elapsed().as_millis() as u64;
        // Which the person used last: a controller, or with `None` the mouse.
        let (mut used, mut presses) = (None, Vec::new());
        // One at a time: a tap may be over before this looks.
        for event in pads.reader.events() {
            match event {
                pad::Event::Pad(held, kind) => {
                    pads.held = (held, kind);
                    if held != Pad::default() {
                        used = Some(Some(kind));
                    }
                    presses.extend(pads.navigator.update(held, mode, now));
                }
                pad::Event::Mouse => used = Some(None),
            }
        }
        // Time alone makes presses too: the hold, and the repeat.
        let (held, kind) = pads.held;
        presses.extend(pads.navigator.update(held, mode, now));
        let wait = if open || held != Pad::default() { PAD_TICK } else { TICK };
        if let Some(used) = used {
            self.set_pad(used, cx);
        }
        let mut keys = Vec::new();
        for press in presses {
            match press {
                Press::Key(key) => keys.push(key),
                Press::Shortcut => {
                    self.check_focus(cx);
                    if open || self.game_in_front(cx) {
                        self.handle(ShellEvent::OpenMenu, cx);
                        self.set_pad(Some(kind), cx);
                    }
                }
            }
        }
        // Keys only for our menu, and only while it is the one in front.
        let front = platform::foreground().is_some_and(|front| front.1 == std::process::id());
        let window = window.filter(|_| front && !Menu::picker_open());
        (window.map(Into::into), keys, wait)
    }

    fn set_pad(&mut self, kind: Option<PadKind>, cx: &mut App) {
        self.state.update(cx, |state, cx| {
            if std::mem::replace(&mut state.pad, kind) != kind {
                cx.notify();
            }
        });
    }

    /// Forgets games that closed.
    fn check_alive(&mut self, cx: &mut App) {
        let before = self.processes.len();
        let state = self.state.read(cx);
        self.processes.retain(|pid, _| platform::exe_of(*pid).is_some_and(|exe| state.is_game(&exe)));
        if self.processes.len() != before {
            self.processes_changed(cx);
        }
    }

    /// Learns from the libraries each running game loaded.
    fn check_modules(&mut self, cx: &mut App) {
        /// Checks are 3 s apart. The old APIs often load first, so only after 30 s is DirectX 12 not coming;
        /// after 2 minutes nothing changes any more.
        const SETTLED: u32 = 10;
        const LAST: u32 = 40;
        self.module_checks.retain(|pid, _| self.processes.contains_key(pid));
        let mut news = false;
        for (&pid, exe) in &self.processes {
            let checks = self.module_checks.entry(pid).or_default();
            if *checks >= LAST || self.state.read(cx).inspectable(exe).is_none() {
                continue;
            }
            *checks += 1;
            let (modules, settled, front) = (platform::modules(pid), *checks >= SETTLED, self.front == pid);
            news |= self.state.update(cx, |state, _| state.inspect(pid, exe, &modules, settled, front));
        }
        if news {
            self.processes_changed(cx);
        }
    }

    fn processes_changed(&mut self, cx: &mut App) {
        let processes = &self.processes;
        self.state.update(cx, |state, cx| {
            state.set_processes(processes.iter().map(|(pid, exe)| (*pid, exe.as_path())));
            cx.notify();
        });
    }

    /// Brings hotkeys, tray, autostart and the HUD window up to date.
    fn sync(&mut self, cx: &mut App) {
        let state = self.state.read(cx);
        let failed = self.shell.register(platform::wanted(&state.config.shortcuts, state.focused, state.capturing));
        self.shell.set_tray(&tray_labels(state), !state.config.hud.hidden);
        let autostart = state.config.start_with_windows;
        if failed != state.hotkey_failed {
            self.state.update(cx, |state, cx| {
                state.hotkey_failed = failed;
                cx.notify();
            });
        }
        if self.autostart != Some(autostart) {
            // Also repairs the entry after the .exe moves.
            if let Err(error) = platform::set_autostart(autostart) {
                log::warn!("start with Windows: {error}");
            }
            self.autostart = Some(autostart);
        }
        self.sync_huds(cx);
    }
}

/// The game's display, and where to draw on it.
fn on_screen(window: Option<platform::WindowHandleRaw>, cx: &App) -> Option<(DisplayId, Area)> {
    let display = window.and_then(platform::display_of);
    let screen = display.and_then(|id| cx.find_display(id)).or_else(|| cx.primary_display())?;
    Some((screen.id(), platform::area(window, screen.bounds())))
}

fn run_pads(controller: Rc<RefCell<Controller>>, cx: &mut App) {
    cx.spawn(async move |cx| {
        loop {
            let (window, keys, wait) = cx.update(|cx| controller.borrow_mut().follow_pads(cx));
            // Not while the controller is borrowed: a key may close the window, and that has to be heard.
            if let Some(window) = window {
                for key in keys {
                    let _ = window.update(cx, |_, window, cx| pad::send(key, window, cx));
                }
            }
            cx.background_executor().timer(wait).await;
        }
    })
    .detach();
}

fn run(controller: Rc<RefCell<Controller>>, cx: &mut App) {
    cx.spawn(async move |cx| {
        for tick in 0u64.. {
            // The full list, only when the games change or the menu opens. On Linux also every few seconds: a game
            // on Wayland or inside gamescope never comes to the front of our X server.
            let games = cx.update(|cx| controller.borrow().state.read(cx).games.len());
            let look = cfg!(target_os = "linux") && tick % 50 == 0;
            if look || controller.borrow().scanned != Some(games) {
                let all = cx.background_spawn(async { game::processes() }).await;
                cx.update(|cx| {
                    let mut controller = controller.borrow_mut();
                    let state = controller.state.read(cx);
                    let processes = all.into_iter().filter(|(_, exe)| state.is_game(exe)).collect();
                    if controller.scanned.replace(games) != Some(games) || controller.processes != processes {
                        controller.processes = processes;
                        controller.processes_changed(cx);
                    }
                });
            }
            cx.update(|cx| {
                let mut controller = controller.borrow_mut();
                for event in controller.shell.events() {
                    // The keyboard or the mouse asked.
                    controller.set_pad(None, cx);
                    controller.handle(event, cx);
                }
                let state = controller.state.clone();
                controller.quitting |= state.read(cx).restart || state.read(cx).quit;
                if controller.quitting {
                    let updating = &state.read(cx).updating;
                    if updating.as_ref().is_none_or(|u| u.progress.load(Ordering::Relaxed) < 1000) {
                        if state.read(cx).restart
                            && let Err(error) = platform::app_file()
                                .and_then(|exe| std::process::Command::new(exe).arg("--restarted").spawn())
                        {
                            log::warn!("restart: {error}");
                        }
                        cx.quit();
                    }
                }
                // Windows may start us before the network.
                let wait = if matches!(state.read(cx).latest, Latest::Offline) { RETRY } else { CHECK };
                if tick % wait == 0 {
                    updater::check(&state, cx);
                    selfupdate::check(&state, cx);
                }
                let mut news = false;
                if tick % 5 == 0 {
                    controller.check_focus(cx);
                    let current = state.read(cx).current.as_ref().map(|current| current.1);
                    let wanted = controller.menu.is_some() || current.is_some();
                    let game = current.and_then(|pid| Some((pid, controller.processes.get(&pid)?.as_path())));
                    let reading = controller.driver.as_ref().filter(|_| wanted).map(|driver| driver.poll(game));
                    news = reading.is_some_and(|reading| state.update(cx, |state, _| state.set_driver(reading)));
                }
                state.update(cx, |state, cx| {
                    if state.poll_metrics() || news {
                        cx.notify();
                    }
                });
                if tick % 30 == 0 {
                    controller.check_alive(cx);
                    controller.check_modules(cx);
                    if cfg!(target_os = "linux") && state.read(cx).current.is_none() {
                        state.update(cx, |state, cx| {
                            if state.allow_libraries() {
                                cx.notify();
                            }
                        });
                    }
                    if !controller.quitting {
                        updater::next(&state, cx);
                        selfupdate::next(&state, cx);
                    }
                }
                if controller.tip.as_ref().is_some_and(|tip| tip.1.elapsed() > TIP) {
                    controller.tip = None;
                    controller.stale.set(true);
                }
                if controller.stale.replace(false) {
                    controller.sync(cx);
                }
            });
            cx.background_executor().timer(TICK).await;
        }
    })
    .detach();
}

/// A release build has no console: warnings and errors go to a file, rewritten each run.
struct FileLog(std::sync::Mutex<std::fs::File>);

impl log::Log for FileLog {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Warn
    }
    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata())
            && let Ok(mut file) = self.0.lock()
        {
            let _ = writeln!(file, "{} {}: {}", record.level(), record.target(), record.args());
        }
        // Only the app's own errors: libraries complain about things that are not failures.
        if record.level() == log::Level::Error && record.target().starts_with("anr_companion") {
            report::send("error", &record.args().to_string(), "");
        }
    }
    fn flush(&self) {}
}

fn log_to_file() {
    let dir = dirs::data_local_dir().unwrap_or_default().join("ANR Companion");
    let file = std::fs::create_dir_all(&dir).and_then(|()| std::fs::File::create(dir.join("companion.log")));
    if let Ok(file) = file
        && log::set_boxed_logger(Box::new(FileLog(file.into()))).is_ok()
    {
        log::set_max_level(log::LevelFilter::Warn);
    }
}

fn main() {
    // GPUI would run without any window, and without saying so.
    #[cfg(target_os = "linux")]
    if !platform::display_works() {
        rust_i18n::set_locale(Config::load(&Config::default_path()).0.language.locale());
        let why = t!("error.no_display");
        eprintln!("{why}");
        // Most people start it from a menu, where nobody sees that line.
        platform::notify(&t!("app.name"), &why);
        std::process::exit(1);
    }
    // Before an update can rename the file.
    let _ = platform::app_file();
    let restarted = std::env::args().any(|a| a == "--restarted");
    let Some(instance) = platform::single_instance(restarted) else { return };
    log_to_file();
    report::watch_panics();
    selfupdate::clean();
    #[cfg(target_os = "linux")]
    platform::install_menu_entry();
    let background = std::env::args().any(|a| a == "--background");
    // Proton games are X11 windows: the overlay has to be one too, also on Wayland.
    #[cfg(target_os = "linux")]
    let app = gpui_platform::linux(gpui::WindowingModes::X11);
    #[cfg(not(target_os = "linux"))]
    let app = gpui_platform::application();
    app.with_quit_mode(QuitMode::Explicit)
        .with_assets(gpui_kit_assets::AllAssets)
        .run(move |cx| {
            gpui_component::init(cx);
            theme::init(cx);
            let card = platform::card();
            if let Some(card) = &card {
                report::set_card(card);
            }
            let driver = card.clone().map(Driver::start);
            let state = cx.new(|_| {
                let mut state = AppState::new(Config::default_path());
                state.card = card;
                state
            });
            let shell = Shell::new(instance, &tray_labels(state.read(cx)));
            let controller = Rc::new(RefCell::new(Controller {
                state: state.clone(),
                shell,
                menu: None,
                driver,
                huds: [None, None],
                tip: None,
                greeted: None,
                recording: false,
                me: Weak::new(),
                generation: 0,
                game_window: None,
                seen: None,
                raises: 0,
                autostart: None,
                processes: HashMap::new(),
                module_checks: HashMap::new(),
                front: 0,
                scanned: None,
                stale: Rc::new(Cell::new(true)),
                quitting: false,
                pads: None,
            }));
            pad::watch_keyboard(&state, cx);
            let stale = controller.borrow().stale.clone();
            cx.observe(&state, move |_, _| stale.set(true)).detach();

            controller.borrow_mut().me = Rc::downgrade(&controller);

            let closed = controller.clone();
            cx.on_window_closed(move |cx, id| {
                // Already borrowed when the controller closed it itself.
                let Ok(mut controller) = closed.try_borrow_mut() else { return };
                let closed = controller.menu.as_ref().filter(|m| m.handle.is_some_and(|h| h.window_id() == id));
                if let Some(over_game) = closed.map(|m| m.over_game) {
                    controller.menu = None;
                    controller.menu_closed(over_game, cx);
                    if !over_game {
                        controller.farewell(cx);
                    }
                }
            })
            .detach();

            // Discovery walks every library: keep it off the UI thread.
            let manual = state.read(cx).manual_games();
            let games = cx.background_spawn(async move { game::discover(&manual) });
            cx.spawn(async move |cx| {
                let games = games.await;
                state.update(cx, |state, cx| {
                    state.set_games(games);
                    cx.notify();
                });
            })
            .detach();

            if !background {
                controller.borrow_mut().open_menu(false, cx);
            }
            run_pads(controller.clone(), cx);
            run(controller, cx);
        });
}
