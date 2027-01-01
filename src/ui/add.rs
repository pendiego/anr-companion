//! The dialog that adds a game: how the app searches a folder, then what it found in the one picked.

use std::path::{Path, PathBuf};

use gpui::{
    AppContext as _, Context, Div, Entity, InteractiveElement as _, IntoElement, ParentElement, Render, Styled,
    WeakEntity, Window, div, px,
};
use gpui_component::{Disableable as _, Icon, WindowExt as _};
use gpui_kit_assets::IconName;
use rust_i18n::t;

use super::{
    Menu,
    install::show,
    pick,
    widgets::{self, Labelled as _},
};
use crate::{
    game::{self, Game, MAX_DEPTH},
    state::AppState,
};

enum Search {
    /// No folder yet: the dialog tells what will happen.
    Idle,
    Working,
    /// This folder has no game.
    Nothing(PathBuf),
    /// A game and its `.exe`.
    Found(Box<Game>, PathBuf),
}

pub struct Form {
    menu: WeakEntity<Menu>,
    state: Entity<AppState>,
    search: Search,
    /// The folder picker did not open.
    no_picker: bool,
}

/// One thing the app looks for, or what came of it.
fn step(icon: IconName, title: String, details: impl IntoIterator<Item = String>) -> Div {
    div().flex().gap(px(12.)).child(Icon::new(icon).size(px(20.)).flex_none()).child(
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(widgets::label(title))
            .children(details.into_iter().map(widgets::hint)),
    )
}

/// The three parts of the search, in the order it needs them.
fn guide() -> Vec<Div> {
    vec![
        step(
            IconName::FolderOpen,
            t!("add.folder").into_owned(),
            [t!("add.folder_help", levels = MAX_DEPTH - 1).into_owned()],
        ),
        step(IconName::AppWindow, t!("add.exe").into_owned(), [t!("add.exe_help").into_owned()]),
        step(IconName::FileCog, t!("add.dlss").into_owned(), [t!("add.dlss_help").into_owned()]),
    ]
}

fn folder(name: String, path: &Path) -> Div {
    step(IconName::FolderOpen, name, [path.display().to_string()])
}

/// What the search found, in the same order.
fn found(game: &Game, exe: &Path) -> Vec<Div> {
    let inside = |path: &Path| path.strip_prefix(&game.root).unwrap_or(path).display().to_string();
    let dlss = if game.has_dlss() {
        // The names, then the folder they are in. More than three folders is not one game.
        let (mut lines, mut left) = (Vec::new(), game.dlss.len());
        for dlls in game.dlss.chunk_by(|a, b| a.parent() == b.parent()).take(3) {
            let names: Vec<_> = dlls.iter().filter_map(|dll| dll.file_name()?.to_str()).collect();
            lines.push(names.join(", "));
            lines.extend(dlls[0].parent().map(inside).filter(|folder| !folder.is_empty()));
            left -= dlls.len();
        }
        lines.extend((left > 0).then(|| t!("add.more", count = left).into_owned()));
        step(IconName::Check, t!("add.dlss_found").into_owned(), lines)
    } else {
        step(IconName::TriangleAlert, t!("add.no_dlss").into_owned(), [t!("add.no_dlss_help").into_owned()])
    };
    vec![
        folder(game.name.clone(), &game.root),
        step(IconName::Check, inside(exe), [t!("add.exe_found").into_owned()]),
        dlss,
    ]
}

impl Form {
    fn picked(&mut self, root: Option<PathBuf>, cx: &mut Context<Self>) {
        self.no_picker = root.is_none();
        cx.notify();
        if let Some(root) = root {
            self.look(root, cx);
        }
    }

    /// Off the UI thread: somebody may pick a whole disk.
    pub fn look(&mut self, root: PathBuf, cx: &mut Context<Self>) {
        self.search = Search::Working;
        cx.notify();
        let task = cx.background_spawn(async move {
            let game = Game::picked(root.clone());
            let game = game.and_then(|game| Some((game::launch_exe(&game.exe_dir)?, game)));
            game.map_or(Search::Nothing(root), |(exe, game)| Search::Found(Box::new(game), exe))
        });
        cx.spawn(async move |form, cx| {
            let search = task.await;
            let _ = form.update(cx, |form, cx| {
                form.search = search;
                cx.notify();
            });
        })
        .detach();
    }

    /// Adds the game that was found and shows its page.
    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Search::Found(game, _) = &self.search else { return };
        let game = Game::clone(game);
        let id = self.state.update(cx, |state, cx| {
            cx.notify();
            state.add_game(game)
        });
        let _ = self.menu.update(cx, |menu, cx| menu.select(id, cx));
        window.close_dialog(cx);
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut known = false;
        let (intro, steps) = match &self.search {
            Search::Idle | Search::Working => ("add.body", guide()),
            Search::Nothing(root) => {
                let name = root.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                let help = t!("add.no_exe_help", levels = MAX_DEPTH - 1).into_owned();
                let no_exe = step(IconName::TriangleAlert, t!("add.no_exe").into_owned(), [help]);
                ("add.nothing", vec![folder(name, root), no_exe])
            }
            Search::Found(game, exe) => match self.state.read(cx).known(game) {
                Some(same) => {
                    known = true;
                    ("add.known", vec![folder(same.name.clone(), &same.root)])
                }
                None => ("add.found", found(game, exe)),
            },
        };
        let guiding = matches!(self.search, Search::Idle | Search::Working);
        let working = matches!(self.search, Search::Working);
        let has_game = matches!(self.search, Search::Found(..));

        let choose = |id, bright, label: &str, cx: &mut Context<Self>| {
            widgets::plate(id, bright, 40., cx, |button| {
                button
                    .disabled(working)
                    .labelled(13., t!(label).into_owned())
                    .on_click(cx.listener(|_, _, _, cx| pick(false, Self::picked, cx)))
            })
            .dim(working)
        };
        let mut buttons = widgets::buttons().child(widgets::plate("cancel", false, 40., cx, |button| {
            button.labelled(13., t!("install.cancel").into_owned()).on_click(|_, window, cx| window.close_dialog(cx))
        }));
        if has_game {
            let label = if known { "add.show" } else { "add.go" };
            buttons = buttons.child(choose("again", false, "add.again", cx)).child(widgets::plate(
                "go",
                true,
                40.,
                cx,
                |button| {
                    button
                        .labelled(13., t!(label).into_owned())
                        .on_click(cx.listener(|form, _, window, cx| form.add(window, cx)))
                },
            ));
        } else {
            let label = match self.search {
                Search::Working => "add.looking",
                Search::Nothing(_) => "add.again",
                _ => "add.choose",
            };
            buttons = buttons.child(choose("choose", true, label, cx));
        }

        widgets::dialog(t!("add.title").into_owned())
            .id("add-form")
            .child(widgets::caption(t!(intro).into_owned()))
            .child(widgets::surface(16.).p(px(15.)).flex().flex_col().gap(px(14.)).children(steps))
            .children(guiding.then(|| widgets::hint(t!("add.later").into_owned())))
            .children(self.no_picker.then(|| widgets::alert(t!("error.no_picker").into_owned())))
            .child(buttons)
    }
}

impl Menu {
    pub fn open_add(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<Form> {
        let (menu, state) = (cx.weak_entity(), self.state.clone());
        let form = cx.new(|_| Form { menu, state, search: Search::Idle, no_picker: false });
        show(form.clone(), window, cx);
        form
    }
}
