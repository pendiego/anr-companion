//! The library: every game as a cover, with the one thing to do about it.

use std::{path::PathBuf, rc::Rc, sync::Arc};

use gpui::{
    AnyElement, AppContext as _, Context, Div, FontWeight, InteractiveElement as _, IntoElement, KeyDownEvent,
    ObjectFit, ParentElement, RenderImage, Rgba, ScrollStrategy, StatefulInteractiveElement as _, Styled,
    StyledImage as _, Window, div, linear_color_stop, linear_gradient, prelude::FluentBuilder as _, px, size,
};
use gpui_component::{Disableable as _, Icon, input::Input, v_virtual_list};
use gpui_kit_assets::IconName;
use rust_i18n::t;

use super::{
    Menu, games,
    widgets::{self, Labelled as _},
};
use crate::{
    compat::Compat,
    covers,
    game::{Game, InstallKind},
    state::AppState,
    theme, updater,
};

/// Covers are three wide and four tall, and share out the line: at least this wide each.
const COVER: f32 = 168.;
const GAP: f32 = 15.;
/// The name and the status under a cover.
const CAPTION: f32 = 44.;

/// Which games to show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    With,
    Without,
    Unverified,
    Incompatible,
}

impl Filter {
    const ALL: [(Filter, &str); 5] = [
        (Self::All, "games.all"),
        (Self::With, "games.with_anr"),
        (Self::Without, "games.without"),
        (Self::Unverified, "games.unverified"),
        (Self::Incompatible, "games.incompatible"),
    ];
}

/// Where a game and ANR stand, in the order the library shows them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Standing {
    Running,
    Installed,
    Without,
    Likely,
    Unverified,
    NotAdvised,
    /// Without DLSS there may be nothing for ANR to replace.
    NoDlss,
    Incompatible,
}

impl Standing {
    fn of(state: &AppState, game: &Game) -> Standing {
        if state.running.contains(&game.id) {
            Self::Running
        } else if game.kind != InstallKind::None || game.strays().next().is_some() {
            Self::Installed
        } else {
            match state.compat(&game.id) {
                Compat::Never | Compat::Switch(_) => Self::Incompatible,
                _ if !game.has_dlss() && !game.manual => Self::NoDlss,
                _ if game.needs_confirmation() => Self::NotAdvised,
                Compat::Likely => Self::Likely,
                Compat::Unknown => Self::Unverified,
                Compat::Works => Self::Without,
            }
        }
    }

    fn passes(self, game: &Game, filter: Filter) -> bool {
        match filter {
            Filter::All => true,
            Filter::With => game.kind != InstallKind::None || self == Self::Installed,
            Filter::Without => {
                matches!(self, Self::Without | Self::NotAdvised)
                    || (self == Self::Running && game.kind == InstallKind::None)
            }
            Filter::Unverified => matches!(self, Self::Likely | Self::Unverified),
            Filter::Incompatible => matches!(self, Self::NoDlss | Self::Incompatible),
        }
    }

    /// The top of the cover: the closer to playing with ANR, the lighter.
    fn tone(self) -> Rgba {
        gpui::rgb(match self {
            Self::Running => 0x8A8C92,
            Self::Installed => 0x6A6C72,
            Self::Likely | Self::Unverified | Self::Without => 0x5C5E64,
            _ => 0x3F4147,
        })
    }
}

/// Counts describe the whole library even during a search.
pub fn filtered(state: &AppState, filter: Filter, query: &str) -> ([usize; 5], Vec<(Standing, usize)>) {
    let mut counts = [0; Filter::ALL.len()];
    let mut cards: Vec<(Standing, usize)> = Vec::with_capacity(state.games.len());
    for (index, game) in state.games.iter().enumerate() {
        let standing = Standing::of(state, game);
        for (count, (filter, _)) in counts.iter_mut().zip(Filter::ALL) {
            *count += usize::from(standing.passes(game, filter));
        }
        if standing.passes(game, filter) && (query.is_empty() || game.name.to_lowercase().contains(&query)) {
            cards.push((standing, index));
        }
    }
    // Stable, and the games are in order of name.
    cards.sort_by_key(|(standing, _)| *standing);
    (counts, cards)
}

/// What the button on a cover does.
#[derive(Clone, Copy)]
enum Act {
    Open,
    Play,
    Update,
    Install,
}

/// Two letters that stand for a name: of its first two words, or the first two of its only one.
pub fn initials(name: &str) -> String {
    let small = |word: &&str| !["the", "a", "an", "of", "o", "os", "as", "de"].contains(&word.to_lowercase().as_str());
    // Not the year in a name.
    let short = |word: &&str| word.len() < 4 || !word.chars().all(|c| c.is_ascii_digit());
    let between = |c: char| !c.is_alphanumeric() && c != '\'' && c != '’';
    let words: Vec<&str> = name.split(between).filter(|w| !w.is_empty()).filter(small).filter(short).collect();
    let letters: String = match words.as_slice() {
        [] => name.chars().take(2).collect(),
        [word] => word.chars().take(2).collect(),
        [first, second, ..] => first.chars().take(1).chain(second.chars().take(1)).collect(),
    };
    letters.to_uppercase()
}

/// A game's picture, filling a cover. Dim when ANR has nothing to do there, as the tones are.
fn picture(image: Arc<RenderImage>, standing: Standing, radius: f32) -> impl IntoElement {
    let out = matches!(standing, Standing::NotAdvised | Standing::NoDlss | Standing::Incompatible);
    let image = gpui::img(image).size_full().min_h_0().rounded(px(radius - 1.)).object_fit(ObjectFit::Cover);
    div().absolute().inset_0().flex().when(out, |d| d.opacity(0.4)).child(image)
}

/// A stand-in for the cover of a game. `text` is the size of its letters.
pub(super) fn cover(name: &str, tone: Rgba, radius: f32, text: f32) -> Div {
    backing(tone, radius).child(
        div()
            .text_size(px(text))
            .line_height(px(text * 1.1))
            .font_weight(FontWeight::BOLD)
            .text_color(gpui::hsla(0., 0., 1., 0.85))
            .child(initials(name)),
    )
}

/// What is behind a cover's picture or letters.
fn backing(tone: Rgba, radius: f32) -> Div {
    let foot = gpui::rgb(0x18191D);
    widgets::surface(radius).relative().flex().items_center().justify_center().bg(linear_gradient(
        142.,
        linear_color_stop(tone, 0.),
        linear_color_stop(foot, 0.92),
    ))
}

impl Menu {
    /// A cover's picture, once it was read. Only this window holds them: they are gone when it closes.
    fn read_cover(&mut self, path: PathBuf, cx: &mut Context<Self>) -> Option<Arc<RenderImage>> {
        if let Some(read) = self.pictures.get(&path) {
            return read.clone();
        }
        self.pictures.insert(path.clone(), None);
        let file = path.clone();
        let read = cx.background_spawn(async move {
            Some(Arc::new(RenderImage::new(vec![image::Frame::new(covers::load(&file)?)])))
        });
        cx.spawn(async move |menu, cx| {
            let Some(read) = read.await else { return };
            let _ = menu.update(cx, |menu, cx| {
                menu.pictures.insert(path, Some(read));
                cx.notify();
            });
        })
        .detach();
        None
    }

    /// A game's cover. Its letters stand in until there is a picture.
    fn cover(&mut self, game: &Game, standing: Standing, radius: f32, text: f32, cx: &mut Context<Self>) -> Div {
        let path = self.state.read(cx).cover(game);
        match path.and_then(|path| self.read_cover(path, cx)) {
            Some(image) => backing(standing.tone(), radius).child(picture(image, standing, radius)),
            None => cover(&game.name, standing.tone(), radius, text),
        }
    }

    /// The cover of a game on its own page, with the way to change it.
    pub(super) fn page_cover(&mut self, game: &Game, cx: &mut Context<Self>) -> Div {
        let state = self.state.read(cx);
        let (standing, own) = (Standing::of(state, game), state.own_cover(&game.id).is_some());
        let cover = self.cover(game, standing, 20., 64., cx);
        // The system's file picker would open behind the game.
        if self.over_game {
            return cover;
        }
        let (id, same) = (game.id.clone(), game.id.clone());
        let change = widgets::plate("change-cover", false, 32., cx, |button| {
            button
                .px(px(12.))
                .icon(IconName::Image)
                .labelled(12., t!("cover.change").into_owned())
                .on_click(cx.listener(move |menu, _, _, cx| menu.change_cover(id.clone(), cx)))
        });
        let back = own.then(|| {
            widgets::plate("reset-cover", false, 32., cx, |button| {
                button
                    .w(px(32.))
                    .px(px(0.))
                    .icon(IconName::Undo2)
                    .accessibility_label(t!("cover.reset").into_owned())
                    .tooltip(t!("cover.reset").into_owned())
                    .on_click(cx.listener(move |menu, _, _, cx| menu.set_cover(&same, None, cx)))
            })
            .well()
        });
        let row = div().absolute().right(px(9.)).bottom(px(9.)).flex().gap(px(6.)).children(back);
        cover.child(row.child(change.well()))
    }

    fn set_cover(&mut self, id: &str, picture: Option<&[u8]>, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            state.set_cover(id, picture);
            cx.notify();
        });
    }

    fn change_cover(&mut self, id: String, cx: &mut Context<Self>) {
        let chosen = move |menu: &mut Menu, path: Option<PathBuf>, cx: &mut Context<Menu>| {
            let Some(path) = path else { return menu.tell(t!("error.no_picker").into_owned(), true, cx) };
            menu.take_cover(id, path, cx);
        };
        super::pick(true, chosen, cx);
    }

    /// Makes the picture in a file a game's cover.
    pub fn take_cover(&mut self, id: String, path: PathBuf, cx: &mut Context<Self>) {
        let copy = cx.background_spawn(async move { covers::copy(&path) });
        cx.spawn(async move |menu, cx| {
            let copy = copy.await;
            let _ = menu.update(cx, |menu, cx| match copy {
                Some(picture) => {
                    // What was said of a file before this one is over.
                    menu.note = None;
                    menu.set_cover(&id, Some(&picture), cx);
                }
                None => menu.tell(t!("cover.unreadable").into_owned(), true, cx),
            });
        })
        .detach();
    }

    pub(super) fn library_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let query = self.search.read(cx).value().trim().to_lowercase();
        let state = self.state.read(cx);
        let (counts, cards) = filtered(state, self.filter, &query);
        let (known, looking) = (!state.games.is_empty(), !state.searched);

        let search = widgets::surface(20.)
            .w(px(280.))
            .h(px(40.))
            .pl(px(13.))
            .pr(px(6.))
            .flex()
            .items_center()
            .child(Icon::new(IconName::Search).size(px(16.)).flex_none().text_color(theme::MUTED))
            .child(Input::new(&self.search).appearance(false).cleanable(true).text_size(px(14.)));
        let title = div().text_size(px(26.)).line_height(px(40.)).font_weight(FontWeight::SEMIBOLD);
        let header = div()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .child(title.child(t!("games.library").into_owned()))
            .child(search);
        let page = div().size_full().min_w_0().flex().flex_col().gap(px(12.)).child(header);

        if !known {
            if looking {
                return page.into_any_element();
            }
            let add = self.add_button(cx);
            return page
                .child(widgets::empty(
                    IconName::Gamepad2,
                    t!("games.none").into_owned(),
                    t!("games.none_help").into_owned(),
                    add,
                ))
                .into_any_element();
        }
        if cards.is_empty() && !query.is_empty() {
            let clear = widgets::plate("clear-search", true, 44., cx, |button| {
                button.icon(IconName::X).labelled(14., t!("games.clear").into_owned()).on_click(cx.listener(
                    |menu, _, window, cx| {
                        menu.show(Filter::All, cx);
                        menu.look_for("", window, cx);
                    },
                ))
            });
            return page
                .child(widgets::empty(
                    IconName::SearchX,
                    t!("games.nothing_for", query = self.search.read(cx).value().trim()).into_owned(),
                    t!("games.no_match").into_owned(),
                    clear,
                ))
                .into_any_element();
        }

        let filters = div().flex_none().flex().gap(px(8.)).children(
            Filter::ALL
                .into_iter()
                .zip(counts)
                .filter(|((filter, _), count)| *filter == Filter::All || *count > 0)
                .map(|((filter, name), count)| {
                    let on = self.filter == filter;
                    widgets::chip(("filter", filter as usize), on, false, cx)
                        .labelled(13., t!(name).into_owned())
                        .child(
                            div()
                                .font_weight(FontWeight::NORMAL)
                                .text_size(px(13.))
                                .text_color(if on { theme::INK_MUTED } else { theme::FAINT })
                                .child(count.to_string()),
                        )
                        .on_click(cx.listener(move |menu, _, _, cx| menu.show(filter, cx)))
                }),
        );

        let room = self.room(window);
        let columns = (((room + GAP) / (COVER + GAP)) as usize).max(1);
        let width = (room - GAP * (columns - 1) as f32) / columns as f32;
        // The last place is for a new game.
        let adds = query.is_empty() && self.filter == Filter::All;
        let places = cards.len() + usize::from(adds);
        self.cursor = self.cursor.min(places.saturating_sub(1));
        let line = size(px(0.), px(width / 3. * 4. + CAPTION));
        let sizes = Rc::new(vec![line; places.div_ceil(columns)]);
        let cards = Rc::new(cards);
        let list = div()
            .id("games")
            .flex_1()
            .min_h_0()
            .mt(px(4.))
            // Lines out of view do not exist, so Tab stops at the list and the arrows move through it.
            .track_focus(&self.list_focus)
            .on_key_down({
                let cards = cards.clone();
                cx.listener(move |menu, event: &KeyDownEvent, window, cx| {
                    menu.walk_library(&cards, places, columns, event, window, cx)
                })
            })
            .child(
                v_virtual_list(cx.entity(), "game-list", sizes, move |menu, visible, window, cx| {
                    visible
                        .map(|line| {
                            div().flex().gap(px(GAP)).children(
                                (line * columns..((line + 1) * columns).min(places))
                                    .map(|place| menu.card(place, cards.get(place).copied(), width, window, cx)),
                            )
                        })
                        .collect()
                })
                .track_scroll(&self.list_scroll)
                .gap(px(20.)),
            );
        page.child(filters).child(list).into_any_element()
    }

    pub fn show(&mut self, filter: Filter, cx: &mut Context<Self>) {
        self.filter = filter;
        self.cursor = 0;
        cx.notify();
    }

    pub fn look_for(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |search, cx| search.set_value(name, window, cx));
        cx.notify();
    }

    fn add_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        widgets::plate("add-game", true, 44., cx, |button| {
            button
                .icon(IconName::Plus)
                .labelled(14., t!("games.add").into_owned())
                .on_click(cx.listener(|menu, _, window, cx| drop(menu.open_add(window, cx))))
        })
    }

    /// The game in a place of the grid, or the way to add one.
    fn card(
        &mut self,
        place: usize,
        game: Option<(Standing, usize)>,
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let height = width / 3. * 4.;
        let focused = self.cursor == place && self.list_focus.is_focused(window) && window.last_input_was_keyboard();
        let state = self.state.read(cx);
        let found = game.and_then(|(standing, index)| Some((standing, state.games.get(index)?)));
        let Some((standing, game)) = found else {
            return div()
                .id("add-card")
                .flex_none()
                .w(px(width))
                .h(px(height))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.))
                .rounded(px(18.))
                .bg(gpui::hsla(0., 0., 1., 0.04))
                .border_1()
                .border_dashed()
                .border_color(if focused { theme::TEXT } else { theme::BORDER_STRONG })
                .hover(|d| d.bg(theme::SURFACE))
                .role(gpui::Role::Button)
                .aria_label(t!("games.add").into_owned())
                .on_click(cx.listener(|menu, _, window, cx| drop(menu.open_add(window, cx))))
                .child(Icon::new(IconName::Plus).size(px(28.)))
                .child(widgets::label(t!("games.add").into_owned()).text_size(px(13.)))
                .into_any_element();
        };

        let known = state.config.games.get(&game.id);
        let version = known.and_then(|known| known.version.as_deref());
        let updating = state.updating.as_ref().filter(|updating| updating.game == game.id);
        let broken =
            game.strays().next().is_some() || known.is_some_and(|known| !known.loads && !known.refused.is_empty());
        let installed = || match version {
            Some(version) => format!("ANR {version}"),
            None => t!(games::kind_key(game.kind)).into_owned(),
        };
        // A cover's button, white when ANR is there, and the line under the name.
        let (icon, act, label, mark, status) = match standing {
            Standing::Running => {
                let metrics = state.current.as_ref().filter(|current| current.0 == game.id).map(|_| &state.metrics);
                let fps = metrics.and_then(|m| Some((m.fps()?, m.multiplier)));
                let status = match fps {
                    Some((fps, Some(k))) => format!("{fps:.0} FPS · {k}X"),
                    Some((fps, None)) => format!("{fps:.0} FPS"),
                    None => installed(),
                };
                (IconName::SlidersHorizontal, Act::Open, "games.settings", IconName::Activity, status)
            }
            Standing::Installed if broken => {
                (IconName::Wrench, Act::Open, "repair.go", IconName::TriangleAlert, t!("games.broken").into_owned())
            }
            Standing::Installed if updating.is_some() => {
                (IconName::Download, Act::Update, "update.go", IconName::Download, t!("games.updating").into_owned())
            }
            Standing::Installed if state.outdated(&game.id).is_some() => {
                (IconName::Download, Act::Update, "update.go", IconName::ArrowUp, t!("games.outdated").into_owned())
            }
            Standing::Installed => (IconName::Play, Act::Play, "game.play", IconName::Check, installed()),
            _ => {
                let compat = state.compat(&game.id);
                let card = state.card.as_ref().and_then(|card| card.frame_generation());
                let tip = super::detection::tip(game, cfg!(windows), card);
                let old = state.card.as_ref().is_some_and(|card| card.least().is_some());
                let label = super::detection::action(game, compat, old || tip.is_some());
                let (mark, key) = super::detection::verdict(game, compat);
                let (icon, act) = match label {
                    "game.install" => (IconName::Plus, Act::Install),
                    "games.risks" => (IconName::TriangleAlert, Act::Open),
                    "games.verify" => (IconName::ScanSearch, Act::Open),
                    _ => (IconName::Info, Act::Open),
                };
                (icon, act, label, mark, t!(key).into_owned())
            }
        };
        let bright = matches!(standing, Standing::Running | Standing::Installed);
        let busy = matches!(act, Act::Update) && state.updating.is_some();
        let running = standing == Standing::Running;
        let (id, name) = (game.id.clone(), game.name.clone());
        let game = game.clone();
        let picture = self.cover(&game, standing, 18., 44., cx);

        let button = widgets::plate(("act", place), bright, 36., cx, |button| {
            let id = id.clone();
            button.w_full().tab_stop(false).disabled(busy).icon(icon).labelled(13., t!(label).into_owned()).on_click(
                cx.listener(move |menu, _, window, cx| match act {
                    Act::Open => menu.select(id.clone(), cx),
                    Act::Play => menu.play(&id, cx),
                    Act::Update => updater::start(&menu.state, id.clone(), cx),
                    Act::Install => {
                        menu.select(id.clone(), cx);
                        menu.open_install(id.clone(), window, cx);
                    }
                }),
            )
        })
        .dim(busy);
        let button = if bright { button } else { button.well() };
        div()
            .flex_none()
            .w(px(width))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                picture
                    .w_full()
                    .h(px(height))
                    .child(
                        div()
                            .id(("open", place))
                            .absolute()
                            .inset_0()
                            .rounded(px(18.))
                            .hover(|d| d.bg(gpui::hsla(0., 0., 1., 0.05)))
                            .role(gpui::Role::Button)
                            .aria_label(format!("{name}, {status}"))
                            .on_click(cx.listener(move |menu, _, _, cx| menu.select(id.clone(), cx))),
                    )
                    .when(running || focused, |d| {
                        d.child(div().absolute().inset(px(-1.)).rounded(px(18.)).border_2().border_color(theme::TEXT))
                    })
                    .when(running, |d| {
                        d.child(
                            widgets::bright(12.)
                                .absolute()
                                .top(px(9.))
                                .left(px(9.))
                                .h(px(24.))
                                .px(px(10.))
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .text_size(px(11.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(div().size(px(6.)).rounded_full().bg(theme::INK))
                                .child(t!("game.running").into_owned()),
                        )
                    })
                    // Its clicks are its own, not the cover's.
                    .child(
                        div()
                            .absolute()
                            .left(px(9.))
                            .right(px(9.))
                            .bottom(px(9.))
                            .flex()
                            .flex_col()
                            .block_mouse_except_scroll()
                            .child(button),
                    ),
            )
            .child(
                div().px(px(4.)).flex().flex_col().gap(px(2.)).child(widgets::label(name).truncate()).child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .text_color(theme::MUTED)
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(Icon::new(mark).size(px(12.)).flex_none())
                        .child(div().min_w_0().truncate().child(status)),
                ),
            )
            .into_any_element()
    }

    /// The arrows move through the grid, Enter opens.
    fn walk_library(
        &mut self,
        cards: &[(Standing, usize)],
        places: usize,
        columns: usize,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let last = places.saturating_sub(1);
        self.cursor = match event.keystroke.key.as_str() {
            "left" => self.cursor.saturating_sub(1),
            "right" => (self.cursor + 1).min(last),
            "up" => self.cursor.checked_sub(columns).unwrap_or(self.cursor),
            "down" => (self.cursor + columns).min(last),
            "home" => 0,
            "end" => last,
            "enter" => {
                let game = cards.get(self.cursor).and_then(|card| self.state.read(cx).games.get(card.1));
                match game.map(|game| game.id.clone()) {
                    Some(id) => self.select(id, cx),
                    None => drop(self.open_add(window, cx)),
                }
                return cx.stop_propagation();
            }
            _ => return,
        };
        cx.stop_propagation();
        self.list_scroll.scroll_to_item(self.cursor / columns, ScrollStrategy::Nearest);
        cx.notify();
    }
}
