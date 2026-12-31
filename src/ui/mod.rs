//! The menu: one view, floating over the game or in a desktop window.

pub mod games;
pub mod hud;
mod install;
pub mod material;
mod onboarding;
mod overlay;
mod preferences;
mod shortcuts;
pub mod widgets;

pub use overlay::sample as overlay_sample;

use std::{cell::RefCell, collections::HashMap, path::PathBuf, rc::Rc, sync::Arc, time::Duration};

use gpui::{
    App, AppContext as _, Context, Div, Entity, FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement,
    Render, StatefulInteractiveElement as _, Styled, Subscription, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    Icon, TitleBar, WindowExt as _,
    input::{InputEvent, InputState},
    notification::Notification,
    slider::SliderState,
};
use gpui_kit_assets::IconName;
use rust_i18n::t;

use self::{
    material::{Liquid, Motion, Scene},
    onboarding::Onboarding,
};
use crate::{
    game::{InstallKind, Layout},
    glass::Backdrop,
    hotkeys::Action,
    platform::Capture,
    state::AppState,
    theme,
    updater::{self, Latest},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Games,
    Overlay,
    Shortcuts,
    Preferences,
}

const PAGES: [(Page, IconName, &str); 4] = [
    (Page::Games, IconName::Gamepad2, "nav.games"),
    (Page::Overlay, IconName::Layers, "nav.overlay"),
    (Page::Shortcuts, IconName::Keyboard, "nav.shortcuts"),
    (Page::Preferences, IconName::Settings, "nav.preferences"),
];

pub struct Menu {
    state: Entity<AppState>,
    /// Floating over the game, not in a desktop window.
    pub over_game: bool,
    pub page: Page,
    pub selected: Option<String>,
    search: Entity<InputState>,
    show_others: bool,
    open_advanced: bool,
    open_opti: bool,
    /// Current `.ini` values of the selected game, by field id.
    values: HashMap<&'static str, Option<String>>,
    /// Where they are. Finding it can walk folders, so it is not done while drawing.
    layout: Layout,
    sliders: HashMap<&'static str, (Entity<SliderState>, Subscription)>,
    /// Sliders of the overlay page.
    hud_sliders: Option<[(Entity<SliderState>, Subscription); 2]>,
    capturing: Option<Action>,
    shortcut_error: Option<(Action, String)>,
    /// The selected game's install when `values` was read.
    seen: Option<(InstallKind, Option<String>)>,
    /// What the glass looks through: the game, or its artwork on the desktop.
    scene: Scene,
    liquids: HashMap<&'static str, Liquid>,
    /// Rail and panel, 0 hidden to 1 in place.
    open: Rc<RefCell<[Motion; 2]>>,
    /// The glass has something to show, so it can appear.
    ready: bool,
    closing: bool,
    /// The tour, in place of the pages.
    onboarding: Option<Onboarding>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl Menu {
    pub fn new(state: Entity<AppState>, over_game: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t!("games.search").into_owned()));
        let subscriptions = vec![
            cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.observe_in(&state, window, |menu, _, window, cx| {
                menu.follow(window, cx);
                cx.notify();
            }),
            // OptiScaler and the user edit the same files: read them again on return.
            cx.observe_window_activation(window, |menu, window, cx| {
                if window.is_window_active() {
                    menu.reload(cx);
                }
            }),
        ];
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let onboarding = (!over_game && !state.read(cx).config.onboarded).then(Onboarding::new);
        let mut menu = Menu {
            state,
            over_game,
            page: Page::Games,
            selected: None,
            search,
            show_others: false,
            open_advanced: false,
            open_opti: false,
            values: HashMap::new(),
            layout: Layout::default(),
            sliders: HashMap::new(),
            hud_sliders: None,
            capturing: None,
            shortcut_error: None,
            seen: None,
            scene: Scene::default(),
            liquids: HashMap::new(),
            open: Rc::default(),
            ready: !over_game && onboarding.is_none(),
            closing: false,
            onboarding,
            focus,
            _subscriptions: subscriptions,
        };
        if over_game {
            // The game's first frame takes a moment. Without one, open anyway.
            cx.spawn(async move |menu, cx| {
                cx.background_executor().timer(Duration::from_millis(180)).await;
                let _ = menu.update(cx, |menu, cx| {
                    menu.ready = true;
                    cx.notify();
                });
            })
            .detach();
        } else {
            menu.scene.set(Arc::new(Backdrop::studio()));
        }
        menu.follow(window, cx);
        menu
    }

    /// Shows `backdrop` behind the glass at once.
    pub fn set_backdrop(&mut self, backdrop: Arc<Backdrop>, cx: &mut Context<Self>) {
        self.scene.set(backdrop);
        self.ready = true;
        cx.notify();
    }

    /// Refracts the running game, live, while the menu is open.
    pub fn watch(&mut self, capture: Capture, cx: &mut Context<Self>) {
        cx.spawn(async move |menu, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(30)).await;
                let frame = capture.take();
                let alive = menu.update(cx, |menu, cx| {
                    if let Some(frame) = frame {
                        menu.set_backdrop(frame, cx);
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Puts the selected game's artwork behind the desktop window.
    fn load_art(&mut self, cx: &mut Context<Self>) {
        if self.over_game {
            return;
        }
        let Some(id) = self.selected.clone() else { return };
        let art = self.state.read(cx).game(&id).and_then(|g| g.art.clone());
        let task = cx.background_spawn(async move {
            Arc::new(art.and_then(|path| Backdrop::load(&path)).unwrap_or_else(Backdrop::studio))
        });
        cx.spawn(async move |menu, cx| {
            let backdrop = task.await;
            let _ = menu.update(cx, |menu, cx| {
                // Another game may have been picked meanwhile.
                if menu.selected.as_ref() == Some(&id) {
                    menu.scene.set(backdrop);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn liquid(&mut self, id: &'static str) -> Liquid {
        self.liquids.entry(id).or_default().clone()
    }

    /// Closes the menu: over the game, the glass deflates first.
    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.over_game || cx.reduce_motion() {
            window.remove_window();
        } else if !self.closing {
            self.closing = true;
            cx.spawn_in(window, async move |_, cx| {
                cx.background_executor().timer(material::CLOSE).await;
                let _ = cx.update(|window, _| window.remove_window());
            })
            .detach();
            cx.notify();
        }
    }

    /// Picks a game when none is selected and shows queued errors.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_none() {
            let state = self.state.read(cx);
            let first = state
                .current
                .as_ref()
                .map(|c| c.0.clone())
                .or_else(|| state.games.iter().find(|g| g.kind != InstallKind::None).map(|g| g.id.clone()))
                .or_else(|| state.games.iter().find(|g| g.has_dlss).map(|g| g.id.clone()));
            if let Some(id) = first {
                self.select(id, cx);
            }
        }
        // Installed, updated or removed: its files are others now.
        if self.install(cx) != self.seen {
            self.reload(cx);
        }
        if self.over_game && self.state.read(cx).dismiss_menu {
            self.dismiss(window, cx);
        }
        if !self.state.read(cx).notices.is_empty() {
            let notices = self.state.update(cx, |state, _| std::mem::take(&mut state.notices));
            // Pushed after this update: the window's root may still be under construction.
            window.defer(cx, move |window, cx| {
                for notice in notices {
                    window.push_notification(Notification::error(notice), cx);
                }
            });
        }
    }

    pub fn select(&mut self, id: String, cx: &mut Context<Self>) {
        self.selected = Some(id);
        self.load_art(cx);
        self.sliders.clear();
        self.reload(cx);
    }

    fn install(&self, cx: &App) -> Option<(InstallKind, Option<String>)> {
        let state = self.state.read(cx);
        let game = state.game(self.selected.as_ref()?)?;
        Some((game.kind, state.config.games.get(&game.id).and_then(|g| g.version.clone())))
    }

    /// Reads the selected game's `.ini` values again.
    fn reload(&mut self, cx: &mut Context<Self>) {
        self.values.clear();
        self.seen = self.install(cx);
        if let Some(game) = self.selected.as_ref().and_then(|id| self.state.read(cx).game(id)) {
            self.layout = game.layout();
            self.values = crate::game::fields(game.kind).map(|f| (f.id, f.read(&self.layout))).collect();
        }
        self.sliders.clear();
        cx.notify();
    }

    pub fn expand_all(&mut self, cx: &mut Context<Self>) {
        (self.open_advanced, self.open_opti) = (true, true);
        cx.notify();
    }

    pub fn go(&mut self, page: Page, cx: &mut Context<Self>) {
        self.page = page;
        self.stop_capture(cx);
        if page == Page::Preferences && matches!(self.state.read(cx).latest, Latest::Unknown | Latest::Offline) {
            updater::check(&self.state, cx);
        }
        cx.notify();
    }

    fn add_game(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |menu, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(root) = paths.into_iter().next() else { return };
            let _ = menu.update(cx, |menu, cx| {
                let id = menu.state.update(cx, |state, cx| {
                    cx.notify();
                    state.add_game(root)
                });
                if let Some(id) = id {
                    menu.select(id, cx);
                }
            });
        })
        .detach();
    }

    /// Opens a folder picker and hands the choice to `then`.
    fn pick_folder(
        &mut self,
        then: impl FnOnce(&mut Self, PathBuf, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let paths = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |menu, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = menu.update(cx, |menu, cx| then(menu, path, cx));
        })
        .detach();
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.onboarding.is_some() {
            self.onboarding_key(event, window, cx);
        } else if self.capturing.is_some() {
            self.capture(&event.keystroke, cx);
            cx.stop_propagation();
        } else if event.keystroke.key == "escape" && !window.has_active_dialog(cx) {
            self.dismiss(window, cx);
        }
    }

    fn rail(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let liquid = self.liquid("rail");
        let desktop = !self.over_game;
        div()
            .relative()
            .flex_none()
            .when(desktop, |d| d.flex().p(px(4.)).gap(px(4.)))
            .when(!desktop, |d| {
                d.w(px(64.)).flex().flex_col().items_center().gap(px(8.)).py(px(12.))
            })
            .child(liquid.body("rail", &self.scene, 24.))
            .children(PAGES.into_iter().map(|(page, icon, label)| {
                let selected = self.page == page;
                div().relative().when(selected, |d| d.child(liquid.mark())).child(
                    widgets::ghost(("rail", page as usize), false, cx)
                        .when(desktop, |b| b.h(px(40.)).px(px(18.)).rounded(px(20.)))
                        .when(!desktop, |b| b.size(px(48.)).rounded(px(24.)))
                        .aria_selected(selected)
                        .when(desktop, |b| b.icon(icon).label(t!(label).into_owned()))
                        .when(!desktop, |b| {
                            b.child(Icon::new(icon).size(px(if selected { 22. } else { 20. })))
                                .tooltip(t!(label).into_owned())
                        })
                        .accessibility_label(t!(label).into_owned())
                        .on_click(cx.listener(move |menu, _, _, cx| menu.go(page, cx))),
                )
            }))
    }
}

/// The desktop window's column, starting with its title bar.
fn desktop() -> Div {
    static IMPULSO: std::sync::LazyLock<Arc<gpui::Image>> = std::sync::LazyLock::new(|| {
        Arc::new(gpui::Image::from_bytes(
            gpui::ImageFormat::Png,
            include_bytes!("../../assets/impulso.png").to_vec(),
        ))
    });
    div().relative().size_full().flex().flex_col().child(TitleBar::new().child(
        div().flex().items_center().gap(px(8.))
            .child(gpui::img(IMPULSO.clone()).size(px(24.)))
            .child(div().font_weight(gpui::FontWeight::MEDIUM).child(t!("app.name").into_owned())),
    ))
}

impl Render for Menu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = div()
            .id("menu")
            .relative()
            .size_full()
            .font_family(theme::FONT)
            .text_color(theme::TEXT)
            .text_size(px(15.))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key));
        if let Some(tour) = self.onboarding.take() {
            let (tour, view) = self.onboarding_view(tour, window, cx);
            self.onboarding = Some(tour);
            return root.child(material::window_glass(&self.scene)).child(desktop().child(view));
        }
        let page = match self.page {
            Page::Games => self.games_page(cx).into_any_element(),
            Page::Overlay => self.overlay_page(window, cx).into_any_element(),
            Page::Shortcuts => self.shortcuts_page(cx).into_any_element(),
            Page::Preferences => self.preferences_page(cx).into_any_element(),
        };
        // The rail comes first and the panel follows it.
        let [rail_open, panel_open] = {
            let mut open = self.open.borrow_mut();
            let [rail, panel] = &mut *open;
            if self.closing {
                [rail, panel].map(|m| m.to(0., 0.16, 1., window, cx))
            } else {
                let goal = if self.ready { 1. } else { 0. };
                [rail.to(goal, 0.34, 0.72, window, cx), panel.to(goal, 0.48, 0.74, window, cx)]
            }
        };
        let content = |open: f32| ((open - 0.35) / 0.55).clamp(0., 1.);
        let rail = div()
            .relative()
            .flex_none()
            .child(material::pane("rail-pane", &self.scene, if self.over_game { 32. } else { 24. }, material::RAIL, rail_open))
            .child(div().relative().opacity(content(rail_open)).child(self.rail(cx)));
        let panel = div()
            .relative()
            .flex_1()
            .min_w_0()
            .when(!self.over_game && matches!(self.page, Page::Shortcuts | Page::Preferences), |d| {
                d.max_w(px(760.))
            })
            .child(material::pane("panel", &self.scene, 28., material::PANEL, panel_open))
            .child(
                div()
                    .relative()
                    .size_full()
                    .p(px(24.))
                    .flex()
                    .opacity(content(panel_open))
                    .child(page),
            );
        if self.over_game {
            // Floating rail on the left, panel in the middle, everything else is the game.
            root.child(div().absolute().inset_0().bg(theme::SCRIM).opacity(rail_open.clamp(0., 1.))).child(
                div()
                    .id("scrim")
                    .relative()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(16.))
                    .p(px(24.))
                    .on_click(cx.listener(|menu, _, window, cx| menu.dismiss(window, cx)))
                    .child(rail.id("rail-panel").on_click(|_, _, cx| cx.stop_propagation()))
                    .child(
                        panel
                            .id("main-panel")
                            .on_click(|_, _, cx| cx.stop_propagation())
                            .max_w(px(1120.))
                            .h_full()
                            .max_h(px(720.)),
                    ),
            )
        } else {
            root.child(material::window_glass(&self.scene)).child(
                desktop()
                    .child(div().flex_none().flex().justify_center().pb(px(16.)).child(rail))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .justify_center()
                            .gap(px(20.))
                            .px(px(20.))
                            .pb(px(16.))
                            .when(self.page == Page::Games, |d| {
                                let list = div().flex_none().flex().opacity(content(panel_open));
                                d.child(list.child(self.game_list(cx)))
                            })
                            .child(panel),
                    ),
            )
        }
    }
}
