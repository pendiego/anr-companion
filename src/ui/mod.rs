//! The menu: one view, floating over the game or in a desktop window.

mod add;
mod controller;
pub mod detection;
pub mod games;
pub mod hud;
mod install;
pub mod library;
pub mod material;
mod onboarding;
mod overlay;
mod preferences;
mod quick;
mod shortcuts;
pub mod widgets;

pub use overlay::sample as overlay_sample;

use std::{cell::RefCell, collections::HashMap, path::PathBuf, rc::Rc, sync::Arc, time::Duration};

use gpui::{
    App, AppContext as _, Context, Div, Focusable as _, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement, PathBuilder, Pixels, Render, RenderImage, Rgba, StatefulInteractiveElement as _, Styled,
    Subscription, Window, canvas, div, point, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    TitleBar, VirtualListScrollHandle, WindowExt as _,
    input::{InputEvent, InputState},
    slider::SliderState,
};
use gpui_kit_assets::IconName;
use rust_i18n::t;

pub use self::{games::Tab, library::Filter};
use self::{
    material::{Liquid, Motion, Scene},
    onboarding::Onboarding,
    widgets::Labelled as _,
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

/// Space around a page.
const MARGIN: f32 = 24.;
/// The biggest the whole menu gets over a game.
const OVER_GAME: [f32; 2] = [1120., 760.];

pub struct Menu {
    state: Entity<AppState>,
    /// Floating over the game, not in a desktop window.
    pub over_game: bool,
    /// Over the game, only the panel with what one changes while playing.
    quick: bool,
    pub page: Page,
    /// The game whose page is open; none is the library.
    pub selected: Option<String>,
    windows: bool,
    fg_query: Option<(String, PathBuf, gpui::Task<()>)>,
    pub fg_tip: Option<(crate::gpu::FrameGeneration, Option<bool>)>,
    tab: Tab,
    filter: Filter,
    search: Entity<InputState>,
    /// The covers on show, by file. None while it is read, or when it cannot be.
    pictures: HashMap<PathBuf, Option<Arc<RenderImage>>>,
    list_scroll: VirtualListScrollHandle,
    scroll: gpui::ScrollHandle,
    list_focus: FocusHandle,
    /// The card the arrow keys are on.
    cursor: usize,
    /// Current `.ini` values of the selected game, by field id.
    values: HashMap<&'static str, Option<String>>,
    /// Where they are. Finding it can walk folders, so it is not done while drawing.
    layout: Layout,
    sliders: HashMap<&'static str, (Entity<SliderState>, Subscription)>,
    /// Sliders of the overlay page.
    hud_sliders: Option<[(Entity<SliderState>, Subscription); 2]>,
    capturing: Option<Action>,
    /// The selected game's install when `values` was read.
    seen: Option<(InstallKind, Option<String>)>,
    /// The game behind the menu. Empty on the desktop.
    scene: Scene,
    liquids: HashMap<&'static str, Liquid>,
    /// 0 hidden to 1 in place.
    open: Rc<RefCell<Motion>>,
    /// The glass has something to show, so it can appear.
    ready: bool,
    closing: bool,
    /// What just happened, and whether it went wrong. It goes away by itself.
    note: Option<(String, bool)>,
    notes: usize,
    /// The tour, in place of the pages.
    onboarding: Option<Onboarding>,
    announced: Option<(String, bool)>,
    focus: FocusHandle,
    /// What had the keyboard is gone with its page.
    refocus: bool,
    _subscriptions: Vec<Subscription>,
}

impl Menu {
    pub fn new(state: Entity<AppState>, over_game: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::for_platform(state, over_game, window, cx, cfg!(windows))
    }

    pub fn for_platform(
        state: Entity<AppState>, over_game: bool, window: &mut Window, cx: &mut Context<Self>, windows: bool,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t!("games.search").into_owned()));
        let handle = window.window_handle();
        let subscriptions = vec![
            cx.on_focus_lost(window, |menu, window, cx| {
                if !window.has_active_dialog(cx) && window.focused(cx).is_none() {
                    menu.focus.focus(window, cx);
                }
            }),
            // Dialogs live outside Menu. Let inputs handle arrows first, then use Root's trapped tab order.
            gpui::App::observe_keystrokes(cx, move |event, window, cx| {
                if event.action.is_some() || event.keystroke.modifiers.modified()
                    || window.window_handle() != handle || !window.has_active_dialog(cx)
                {
                    return;
                }
                let key = match event.keystroke.key.as_str() {
                    "up" => "shift-tab",
                    "down" => "tab",
                    _ => return,
                };
                window.defer(cx, move |window, cx| crate::pad::send(key, window, cx));
            }),
            cx.subscribe(&search, |menu, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    menu.cursor = 0;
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
        let known = state.read(cx);
        let onboarding = (!over_game && !known.config.onboarded).then(Onboarding::new);
        // Over a game the menu is about that game.
        let playing = known.current.as_ref().map(|current| current.0.clone()).filter(|_| over_game);
        let running = known.games.iter().find(|game| over_game && known.running.contains(&game.id));
        let selected = playing.clone().or_else(|| running.map(|game| game.id.clone()));
        let mut menu = Menu {
            over_game,
            quick: playing.is_some(),
            page: Page::Games,
            selected,
            windows,
            fg_query: None,
            fg_tip: None,
            tab: Tab::default(),
            filter: Filter::default(),
            search,
            pictures: HashMap::new(),
            list_scroll: VirtualListScrollHandle::new(),
            scroll: gpui::ScrollHandle::new(),
            list_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            cursor: 0,
            values: HashMap::new(),
            layout: Layout::default(),
            sliders: HashMap::new(),
            hud_sliders: None,
            capturing: None,
            seen: None,
            scene: Scene::default(),
            liquids: HashMap::new(),
            open: Rc::default(),
            ready: !over_game && onboarding.is_none(),
            closing: false,
            note: None,
            notes: 0,
            onboarding,
            announced: None,
            focus,
            refocus: false,
            _subscriptions: subscriptions,
            state,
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

    /// Keeps up with the state, and shows what it has to say.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Installed, updated or removed: its files are others now.
        if self.install(cx) != self.seen {
            self.reload(cx);
        }
        if self.over_game && self.state.read(cx).dismiss_menu {
            self.dismiss(window, cx);
        }
        let state = self.state.read(cx);
        if !state.notices.is_empty() || state.done.is_some() {
            let (notices, done) =
                self.state.update(cx, |state, _| (std::mem::take(&mut state.notices), state.done.take()));
            // What went wrong matters more.
            if notices.is_empty() {
                self.tell(done.unwrap_or_default(), false, cx);
            } else {
                self.tell(notices.join("\n"), true, cx);
            }
        }
    }

    /// Says something at the bottom of the window for a while.
    fn tell(&mut self, text: String, wrong: bool, cx: &mut Context<Self>) {
        self.note = Some((text, wrong));
        self.notes += 1;
        let (this, time) = (self.notes, Duration::from_secs(if wrong { 12 } else { 4 }));
        cx.spawn(async move |menu, cx| {
            cx.background_executor().timer(time).await;
            let _ = menu.update(cx, |menu, cx| {
                if menu.notes == this {
                    menu.note = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    // Keep the read across focus changes. Dropping the task discards a late answer.
    fn refresh_tip(&mut self, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let eligible = self.selected.as_deref().and_then(|id| state.game(id)).and_then(|game| {
            let card = state.card.as_ref()?.frame_generation();
            detection::tip(game, self.windows, card).map(|kind| (game, kind))
        });
        let Some((game, kind)) = eligible else {
            self.fg_query = None;
            self.fg_tip = None;
            return;
        };
        if let Some((id, path, _)) = &self.fg_query && id == &game.id && path == &game.exe_dir {
            return;
        }
        let id = game.id.clone();
        let dir = game.exe_dir.clone();
        let folder = dir.clone();
        self.fg_tip = Some((kind, None));
        let read = cx.background_spawn(async move {
            crate::platform::driver_frame_generation(crate::game::launch_exe(&folder).as_deref())
        });
        let task = cx.spawn(async move |this, cx| {
            let setting = read.await;
            let _ = this.update(cx, |menu, cx| {
                menu.fg_tip = Some((kind, setting));
                cx.notify();
            });
        });
        self.fg_query = Some((id, dir, task));
    }

    pub fn select(&mut self, id: String, cx: &mut Context<Self>) {
        self.scroll = gpui::ScrollHandle::new();
        self.selected = Some(id);
        self.tab = Tab::default();
        self.refocus = true;
        self.reload(cx);
    }

    /// Back to the library.
    fn leave_game(&mut self, cx: &mut Context<Self>) {
        self.selected = None;
        self.refocus = true;
        self.reload(cx);
    }

    fn install(&self, cx: &App) -> Option<(InstallKind, Option<String>)> {
        let state = self.state.read(cx);
        let game = state.game(self.selected.as_ref()?)?;
        Some((game.kind, state.config.games.get(&game.id).and_then(|g| g.version.clone())))
    }

    /// Reads the selected game's `.ini` values again.
    fn reload(&mut self, cx: &mut Context<Self>) {
        self.refresh_tip(cx);
        self.values.clear();
        self.seen = self.install(cx);
        if let Some(game) = self.selected.as_ref().and_then(|id| self.state.read(cx).game(id)) {
            self.layout = game.layout();
            self.values = crate::game::fields(game.kind).map(|f| (f.id, f.read(&self.layout))).collect();
        }
        self.sliders.clear();
        cx.notify();
    }

    pub fn show_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.scroll = gpui::ScrollHandle::new();
        self.tab = tab;
        cx.notify();
    }

    /// From the panel over the game to the whole menu.
    pub fn show_everything(&mut self, cx: &mut Context<Self>) {
        self.scroll = gpui::ScrollHandle::new();
        (self.quick, self.refocus) = (false, true);
        cx.notify();
    }

    pub fn go(&mut self, page: Page, cx: &mut Context<Self>) {
        // Its own name is the way back to the library.
        if page == Page::Games && self.page == Page::Games {
            self.leave_game(cx);
        }
        self.scroll = gpui::ScrollHandle::new();
        self.page = page;
        self.stop_capture(cx);
        if page == Page::Preferences && matches!(self.state.read(cx).latest, Latest::Unknown | Latest::Offline) {
            updater::check(&self.state, cx);
        }
        cx.notify();
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if window.context_stack().iter().any(|context| context.contains("PopupMenu")) {
            return;
        }
        if self.onboarding.is_some() {
            // An open dialog has the keys: Escape closes it, not the tour.
            if !window.has_active_dialog(cx) {
                self.onboarding_key(event, window, cx);
            }
        } else if self.capturing.is_some() {
            self.capture(&event.keystroke, cx);
            cx.stop_propagation();
        } else if event.keystroke.key == "escape" && !window.has_active_dialog(cx) {
            if !self.over_game && self.page == Page::Games && self.selected.is_some() {
                self.leave_game(cx);
            } else {
                self.dismiss(window, cx);
            }
        } else if matches!(event.keystroke.key.as_str(), "up" | "down" | "left" | "right")
            && !self.quick
            && self.page == Page::Games
            && self.selected.is_none()
        {
            if window.has_active_dialog(cx) || self.search.read(cx).focus_handle(cx).is_focused(window) {
                return;
            }
            self.list_focus.focus(window, cx);
            cx.notify();
        } else if !window.has_active_dialog(cx) {
            controller::navigate(event, window, cx);
        }
    }

    fn nav(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let liquid = self.liquid("nav");
        widgets::surface(24.)
            .bg(gpui::rgba(0x1E1F2299))
            .border_color(theme::BORDER_STRONG)
            .relative()
            .flex_none()
            .flex()
            .p(px(4.))
            .gap(px(4.))
            // The title bar is under it, and would take the clicks.
            .occlude()
            .child(liquid.body(19., false))
            .children(PAGES.into_iter().map(|(page, icon, label)| {
                let selected = self.page == page;
                div().relative().when(selected, |d| d.child(liquid.mark())).child(
                    widgets::ghost(("nav", page as usize), false, cx)
                        .h(px(38.))
                        .min_w(px(106.))
                        .px(px(14.))
                        .rounded(px(19.))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .aria_selected(selected)
                        .icon(icon)
                        .labelled(14., t!(label).into_owned())
                        .on_click(cx.listener(move |menu, _, _, cx| menu.go(page, cx))),
                )
            }))
    }

    /// How wide a page is.
    fn room(&self, window: &Window) -> f32 {
        let frame = gpui_component::window_paddings(window);
        let width = (window.viewport_size().width - frame.left - frame.right).as_f32() - 2. * MARGIN;
        if self.over_game { width.min(OVER_GAME[0]) - 2. * MARGIN } else { width }
    }

    /// What [`Self::tell`] said last.
    fn note(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let (text, wrong) = self.note.clone()?;
        let icon = if wrong { IconName::TriangleAlert } else { IconName::Check };
        let pill = widgets::notice(icon, text)
            .max_w(px(620.))
            .bg(theme::INK)
            .when(wrong, |d| d.bg(theme::TEXT).text_color(theme::INK))
            .shadow(vec![gpui::BoxShadow::new(px(0.), px(4.), gpui::hsla(0., 0., 0., 0.4)).blur_radius(px(14.))]);
        Some(div().absolute().left_0().right_0().bottom(px(20.)).px(px(MARGIN)).flex().justify_center().child(
            pill.id("note").role(gpui::Role::Alert).block_mouse_except_scroll().on_click(cx.listener(|menu, _, _, cx| {
                menu.note = None;
                cx.notify();
            })),
        ))
    }
}

// A portal picker can be the foreground window of a different process.
thread_local! {
    static PICKERS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Menu {
    pub fn picker_open() -> bool {
        PICKERS.get() != 0
    }
}

/// Opens a picker for a file or a folder and hands the choice to `then`: none when the system has no picker.
fn pick<T: 'static>(
    files: bool,
    then: impl FnOnce(&mut T, Option<PathBuf>, &mut Context<T>) + 'static,
    cx: &mut Context<T>,
) {
    PICKERS.set(PICKERS.get() + 1);
    let paths = cx.prompt_for_paths(gpui::PathPromptOptions {
        files,
        directories: !files,
        multiple: false,
        prompt: None,
    });
    cx.spawn(async move |view, cx| {
        let result = paths.await;
        PICKERS.set(PICKERS.get() - 1);
        let path = match result {
            Ok(Ok(Some(paths))) if !paths.is_empty() => paths.into_iter().next(),
            Ok(Err(error)) => {
                log::warn!("picker: {error}");
                None
            }
            // The user changed their mind.
            _ => return,
        };
        let _ = view.update(cx, |view, cx| then(view, path, cx));
    })
    .detach();
}

/// The two pieces of the Impulso mark, as in `assets/impulso.svg`.
const SLASH: &[(f32, f32)] = &[(16., 224.), (112., 32.), (168., 32.), (72., 224.)];
const WEDGE: &[(f32, f32)] = &[(168., 88.), (236., 224.), (108., 224.), (132., 176.), (156., 176.), (144., 152.)];

/// The app's mark.
fn mark(side: Pixels, color: Rgba) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            for points in [SLASH, WEDGE] {
                let place = |&(x, y): &(f32, f32)| bounds.origin + point(side * (x / 256.), side * (y / 256.));
                let mut path = PathBuilder::fill();
                path.add_polygon(&points.iter().map(place).collect::<Vec<_>>(), true);
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            }
        },
    )
    .flex_none()
    .size(side)
}

/// The desktop window's column. Its title bar shares the first line with what comes in it.
fn desktop() -> Div {
    let name = div().flex().items_center().gap(px(8.)).child(mark(px(20.), theme::TEXT)).child(
        div().text_size(px(13.)).font_weight(gpui::FontWeight::MEDIUM).child(t!("app.name").into_owned()),
    );
    div().relative().size_full().flex().flex_col().child(
        div().absolute().top_0().left_0().right_0().child(TitleBar::new().child(name)),
    )
}

impl Render for Menu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.refocus) {
            self.focus.focus(window, cx);
        }
        if self.over_game && self.state.read(cx).pad.is_some() && self.focus.is_focused(window) {
            let root = self.focus.clone();
            window.defer(cx, move |window, cx| {
                if root.is_focused(window) && !window.has_active_dialog(cx) {
                    crate::pad::send("tab", window, cx);
                    if root.is_focused(window) {
                        window.focus_next(cx);
                    }
                }
            });
        }
        let root = div()
            .id("menu")
            .relative()
            .size_full()
            .font_family(theme::FONT)
            .text_color(theme::TEXT)
            .text_size(px(14.))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key));
        if let Some(tour) = self.onboarding.take() {
            let (tour, view) = self.onboarding_view(tour, window, cx);
            self.onboarding = Some(tour);
            return root.child(material::studio()).child(desktop().child(view)).children(self.note(cx));
        }
        if !self.over_game && !self.closing && !window.has_active_dialog(cx) {
            self.show_release_notice(window, cx);
        }
        let open = {
            let mut open = self.open.borrow_mut();
            if self.closing {
                open.to(0., 0.16, 1., window, cx)
            } else {
                open.to(if self.ready { 1. } else { 0. }, 0.42, 0.76, window, cx)
            }
        };
        let content = ((open - 0.35) / 0.55).clamp(0., 1.);
        let page = if self.quick {
            self.quick_panel(window.bounds().size.height < px(710.), cx).into_any_element()
        } else {
            match self.page {
                Page::Games if self.selected.is_some() => self.game_page(window, cx),
                Page::Games => self.library_page(window, cx),
                Page::Overlay => self.overlay_page(window, cx).into_any_element(),
                Page::Shortcuts => self.shortcuts_page(cx).into_any_element(),
                Page::Preferences => self.preferences_page(window, cx).into_any_element(),
            }
        };
        let note = self.note(cx);
        if !self.over_game {
            let nav = div().relative().flex_none().pt(px(20.)).flex().justify_center().child(self.nav(cx));
            let page = div().relative().flex_1().min_h_0().flex().px(px(MARGIN)).pt(px(16.)).pb(px(MARGIN)).child(page);
            let column = desktop().child(nav.opacity(content)).child(page.opacity(content));
            return root.child(material::studio()).child(column).children(note);
        }
        // Glass at the side to go on playing with, or in the middle for everything. The rest is the game.
        let quick = self.quick;
        let pad = self.state.read(cx).pad;
        let dismiss = widgets::plate("dismiss", false, 36., cx, |button| {
            button
                .map(|b| match pad {
                    Some(kind) => b.child(controller::back(kind)).labelled(13., t!("close").into_owned()),
                    None => b.icon(IconName::X).labelled(13., "Esc"),
                })
                .accessibility_label(t!("close").into_owned())
                .on_click(cx.listener(|menu, _, window, cx| menu.dismiss(window, cx)))
        });
        let inside = div().relative().size_full().flex().flex_col().opacity(content);
        let inside = if quick {
            inside.p(px(18.)).child(page)
        } else {
            let top = div()
                .flex_none()
                .flex()
                .items_center()
                .child(div().flex_1())
                .child(self.nav(cx))
                .child(div().flex_1().flex().justify_end().child(dismiss));
            inside.p(px(MARGIN)).gap(px(16.)).child(top).child(div().flex_1().min_h_0().flex().child(page))
        };
        let panel = div()
            .id("main-panel")
            .relative()
            .h_full()
            .on_click(|_, _, cx| cx.stop_propagation())
            .map(|d| match quick {
                true => d.flex_none().w(px(400.)).max_h(px(720.)),
                false => d.flex_1().min_w_0().max_w(px(OVER_GAME[0])).max_h(px(OVER_GAME[1])),
            })
            .child(material::pane("panel", &self.scene, 28., material::PANEL, open))
            .child(inside);
        let scrim = theme::SCRIM.a * if quick { 0.4 } else { 0.8 };
        root.child(div().absolute().inset_0().bg(Rgba { a: scrim, ..theme::SCRIM }).opacity(open.clamp(0., 1.)))
            .child(
                div()
                    .id("scrim")
                    .relative()
                    .size_full()
                    .flex()
                    .p(px(16.))
                    .when(quick, |d| d.justify_end().items_start())
                    .when(!quick, |d| d.px(px(MARGIN)).justify_center().items_center())
                    .on_click(cx.listener(|menu, _, window, cx| menu.dismiss(window, cx)))
                    .child(panel),
            )
            .children(note)
    }
}
