//! One game's page: its cover and what to do with it on the left, ANR's options on the right.

use std::{
    path::Path,
    process::Command,
    sync::atomic::Ordering,
    time::{Duration, SystemTime},
};

use gpui::{
    AnyElement, AppContext as _, ClipboardItem, Context, Div, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement, SharedString, StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    Disableable as _, Icon, WindowExt as _,
    menu::{DropdownMenu as _, PopupMenuItem},
    slider::{SliderEvent, SliderState},
};
use gpui_kit_assets::IconName;
use rust_i18n::t;

use super::{
    Menu, detection, hud,
    material::{Knob, Toggle},
    widgets::{self, Labelled as _},
};
use crate::{
    compat::Compat,
    game::{self, Control, Field, Game, Group, InstallKind},
    state::AppState,
    theme, updater,
};

/// The parts of a game's options.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Essential,
    Advanced,
    OptiScaler,
}

const APEX: &str = "Apex Neural Rendering";

/// Starts a game no launcher knows. Linux needs something that runs Windows programs. `Err` is a locale key.
fn start(exe: &Path, dir: &Path, prefix: Option<&Path>, dll: Option<&str>) -> Result<(), &'static str> {
    let mut command = if cfg!(target_os = "linux") {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let installed = |name: &&str| std::env::split_paths(&path).any(|folder| folder.join(name).is_file());
        let runner = ["umu-run", "wine"].into_iter().find(installed).ok_or("game.no_runner")?;
        let mut command = Command::new(runner);
        command.arg(exe);
        if runner == "umu-run" {
            command.env("GAMEID", "umu-default");
        }
        if let Some(prefix) = prefix {
            command.env("WINEPREFIX", prefix);
        }
        if let Some(dll) = dll {
            command.env("WINEDLLOVERRIDES", format!("{dll}=n,b"));
        }
        command
    } else {
        Command::new(exe)
    };
    command.current_dir(dir).spawn().map(drop).map_err(|_| "game.launch_failed")
}

/// ANR reads its folders as Windows does, and Wine shows the whole Linux disk as `Z:`.
fn windows_path(path: &Path) -> String {
    let path = path.to_string_lossy();
    if cfg!(target_os = "linux") { format!("Z:{}", path.replace('/', "\\")) } else { path.into_owned() }
}

/// Runs what opens a launcher or a file. False when it gives up right away: nothing here knows how.
fn opens(program: &str, arguments: &[String]) -> bool {
    let Ok(mut child) = Command::new(program).args(arguments).spawn() else { return false };
    let (done, ended) = std::sync::mpsc::channel();
    std::thread::spawn(move || done.send(child.wait().is_ok_and(|status| status.success())));
    // Still there after that, it became the program itself.
    ended.recv_timeout(Duration::from_secs(10)).unwrap_or(true)
}

fn label(value: &str) -> SharedString {
    value.strip_prefix('@').map_or_else(|| value.to_owned(), |key| t!(key).into_owned()).into()
}

pub(super) fn kind_key(kind: InstallKind) -> &'static str {
    match kind {
        InstallKind::None => "kind.none",
        InstallKind::Standalone => "kind.standalone",
        InstallKind::OptiScaler => "kind.optiscaler",
        InstallKind::OptiScalerAddon => "kind.addon",
        InstallKind::BetaOptiScaler => "kind.beta",
        InstallKind::BetaAddon => "kind.beta_addon",
    }
}

/// The newest `*.log` of an install.
fn latest_log(dirs: &[std::path::PathBuf]) -> Option<std::path::PathBuf> {
    dirs.iter()
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .flat_map(|entries| entries.flatten())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "log"))
        .max_by_key(|p| p.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH))
}

fn answers(game: &Game, compat: Compat, blocked: bool) -> Div {
    let installed = game.kind != InstallKind::None;
    let mut help = match compat {
        Compat::Works => t!("compat.works").into_owned(),
        Compat::Likely => t!("compat.likely_help").into_owned(),
        Compat::Unknown => t!("compat.unknown").into_owned(),
        Compat::Switch(Some(option)) => t!("compat.option", option = option).into_owned(),
        Compat::Switch(None) => t!("compat.switch").into_owned(),
        Compat::Never if installed => format!("{} {}", t!("compat.never"), t!("compat.uninstall")),
        Compat::Never => t!("compat.never").into_owned(),
    };
    if matches!(compat, Compat::Likely | Compat::Unknown) && (!game.anti_cheat || installed) {
        help = format!("{help} {}", t!("compat.check"));
    }
    let row = |icon, title: String, help: String| {
        div().flex().gap(px(10.)).child(Icon::new(icon).size(px(16.)).flex_none()).child(
            div().flex_1().min_w_0().child(widgets::label(title)).child(widgets::caption(help)),
        )
    };
    let (icon, key) = detection::technical(compat);
    let (shield, risk) = detection::recommendation(game.risk());
    let (reason, names) = detection::reason(game, false);
    let mut advice = t!(reason, name = names).into_owned();
    if blocked {
        let warning = t!("warning.inactive", reason = t!("warning.anti_cheat"));
        advice = format!("{advice} {warning}.");
    }
    div().w_full().flex_none().flex().flex_col().gap(px(12.))
        .child(row(icon, format!("{} · {}", t!("compat.question"), t!(key)), help))
        .child(row(shield, format!("{} · {}", t!("risk.title"), t!(risk)), advice))
}

/// The three things ANR does, as their options are called.
pub(super) fn feature_icon(id: &str) -> IconName {
    match id {
        "sr" => IconName::Scaling,
        "rr" => IconName::Sun,
        _ => IconName::Layers,
    }
}

/// One of them: white while it is on. `control` goes in its corner.
fn feature(id: &str, help: String, on: bool, control: Option<AnyElement>) -> Div {
    let tile = if on { widgets::bright(20.) } else { widgets::surface(20.) };
    tile.flex_1()
        .min_w_0()
        .min_h(px(108.))
        .p(px(14.))
        .flex()
        .flex_col()
        .justify_between()
        .gap(px(12.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .h(px(26.))
                .child(Icon::new(feature_icon(id)).size(px(20.)))
                .children(control),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    widgets::label(widgets::tr(&format!("field.{id}.label"))).font_weight(FontWeight::BOLD).truncate(),
                )
                .child(widgets::hint(help).when(on, |d| d.text_color(theme::INK_MUTED))),
        )
}

impl Menu {
    /// Starts a game.
    pub(super) fn play(&mut self, id: &str, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let Some(game) = state.game(id) else { return };
        let (program, arguments) = match game.launch.as_slice() {
            // Linux can tell when nobody answers to an address.
            [address] if cfg!(target_os = "linux") => ("xdg-open".to_owned(), vec![address.clone()]),
            [address] => {
                cx.open_url(address);
                return self.tell(t!("game.opening").into_owned(), false, cx);
            }
            [program, arguments @ ..] => (program.clone(), arguments.to_vec()),
            [] => {
                let prefix = state.config.games.get(id).and_then(|known| known.prefix.as_deref());
                let dll = AppState::library(game);
                let started = game::launch_exe(&game.exe_dir)
                    .ok_or("game.launch_failed")
                    .and_then(|exe| start(&exe, &game.exe_dir, prefix, dll.as_deref()));
                let text = t!(started.err().unwrap_or("game.opening")).into_owned();
                return self.tell(text, started.is_err(), cx);
            }
        };
        self.tell(t!("game.opening").into_owned(), false, cx);
        self.run(program, arguments, "game.no_launcher", cx);
    }

    /// Runs what opens something else, and says `failed`, a locale key, when nothing did.
    fn run(&self, program: String, arguments: Vec<String>, failed: &'static str, cx: &mut Context<Self>) {
        let opened = cx.background_spawn(async move { opens(&program, &arguments) });
        cx.spawn(async move |menu, cx| {
            if !opened.await {
                let _ = menu.update(cx, |menu, cx| menu.tell(t!(failed).into_owned(), true, cx));
            }
        })
        .detach();
    }

    /// Opens a file or a folder with the program the system has for it.
    pub(super) fn open_path(&self, path: &Path, cx: &mut Context<Self>) {
        if cfg!(target_os = "linux") {
            self.run("xdg-open".into(), vec![path.display().to_string()], "error.no_program", cx);
        } else {
            cx.open_with_system(path);
        }
    }

    pub(super) fn game_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(game) = self.selected.as_ref().and_then(|id| self.state.read(cx).game(id).cloned()) else {
            // It left the library.
            return self.back(cx).into_any_element();
        };
        let wide = self.room(window) > 1000.;
        div()
            .size_full()
            .min_w_0()
            .flex()
            .gap(px(24.))
            .child(self.game_side(&game, cx))
            .child(self.game_options(&game, wide, window.has_active_dialog(cx), cx))
            .into_any_element()
    }

    fn back(&self, cx: &mut Context<Self>) -> Div {
        div().flex_none().flex().child(widgets::plate("back", false, 34., cx, |button| {
            button
                .px(px(12.))
                .icon(IconName::ChevronLeft)
                .labelled(13., t!("games.library").into_owned())
                .on_click(cx.listener(|menu, _, _, cx| menu.leave_game(cx)))
        }))
    }

    /// The cover, the way in, and what to do with the game's files.
    fn game_side(&mut self, game: &Game, cx: &mut Context<Self>) -> Div {
        let state = self.state.read(cx);
        let running = state.running.contains(&game.id);
        let installed = game.kind != InstallKind::None;
        let hud_enabled = state.hud_enabled(&game.id);
        let id = game.id.clone();
        let play = if running {
            widgets::surface(24.)
                .flex_none()
                .h(px(48.))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .child(Icon::new(IconName::Activity).size(px(16.)))
                .child(widgets::label(t!("game.running").into_owned()))
                .into_any_element()
        } else {
            widgets::plate("play", installed, 48., cx, |button| {
                button
                    .w_full()
                    .font_weight(FontWeight::BOLD)
                    .icon(IconName::Play)
                    .labelled(15., t!("game.play").into_owned())
                    .on_click(cx.listener(move |menu, _, _, cx| menu.play(&id, cx)))
            })
            .into_any_element()
        };

        let overlay = installed.then(|| {
            let (state, id) = (self.state.clone(), game.id.clone());
            let name = t!("game.overlay_here").into_owned();
            widgets::surface(18.)
                .flex_none()
                .h(px(52.))
                .px(px(14.))
                .flex()
                .items_center()
                .justify_between()
                .child(widgets::label(name.clone()).text_size(px(13.)))
                .child(Toggle::new("hud-here", hud_enabled, name, move |on, _, cx| {
                    state.update(cx, |state, cx| {
                        state.set_hud_enabled(&id, on);
                        cx.notify();
                    });
                }))
        });

        let folder = game.exe_dir.clone();
        let mut files = widgets::surface(18.).flex_none().p(px(5.)).flex().flex_col().gap(px(2.)).child(
            widgets::item("open-folder", IconName::FolderOpen, t!("game.open_folder").into_owned(), cx)
                .on_click(cx.listener(move |menu, _, _, cx| menu.open_path(&folder, cx))),
        );
        if installed {
            let logs = self.layout.log_dirs.clone();
            files = files.child(
                widgets::item("open-log", IconName::FileText, t!("game.open_log").into_owned(), cx).on_click(
                    cx.listener(move |menu, _, _, cx| match latest_log(&logs) {
                        Some(log) => menu.open_path(&log, cx),
                        None => menu.tell(t!("game.no_log").into_owned(), true, cx),
                    }),
                ),
            );
        }
        if installed || game.strays().next().is_some() {
            let id = game.id.clone();
            files = files.child(
                widgets::item("uninstall", IconName::Trash, t!("game.uninstall").into_owned(), cx)
                    .on_click(cx.listener(move |menu, _, window, cx| menu.open_uninstall(id.clone(), window, cx))),
            );
        }

        div()
            .flex_none()
            .w(px(240.))
            .h_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(self.back(cx))
            // It gives way in a low window.
            .child(self.page_cover(game, cx).flex_1().min_h(px(64.)).max_h(px(320.)))
            .child(play)
            .children(overlay)
            .child(files)
    }

    fn game_options(&mut self, game: &Game, wide: bool, dialog: bool, cx: &mut Context<Self>) -> Div {
        let state = self.state.read(cx);
        let running = state.running.contains(&game.id);
        let current = state.current.as_ref().is_some_and(|c| c.0 == game.id);
        let restart = state.restart_needed.contains(&game.id);
        let metrics = current.then(|| state.metrics.clone());
        let hidden = state.hidden.filter(|_| current && state.hud_enabled(&game.id));
        let version = state.config.games.get(&game.id).and_then(|g| g.version.clone());
        let accent = theme::accent(state.config.hud.accent);
        let installed = game.kind != InstallKind::None;
        let compat = state.compat(&game.id);
        let problem = state.card.as_ref().and_then(|card| card.least())
            .map(|least| t!("card.old", least = least).into_owned());
        let blocked = hidden == Some("warning.anti_cheat");
        let hidden = hidden.filter(|_| !blocked);
        let vendor = state.card.as_ref().map(|card| card.vendor);
        let generates = matches!(self.values.get("fg").and_then(|v| v.as_deref()), Some("1" | APEX));
        // The driver may have settings for each game: what it said is about the one that is running.
        let clash = (installed && generates && (current || state.current.is_none()))
            .then(|| state.driver.clashes.join(" + "))
            .filter(|clashes| !clashes.is_empty())
            .zip(state.card.as_ref())
            .map(|(clashes, card)| {
                // Linux has no settings program: what clashes there is a launch option.
                let key = if cfg!(target_os = "linux") { "driver.clash_linux" } else { "driver.clash" };
                t!(key, what = clashes, app = card.software()).into_owned()
            });
        let fine = problem.is_none() && !matches!(compat, Compat::Never | Compat::Switch(_));
        let silent = metrics.as_ref().and_then(|m| m.warning.as_ref()).filter(|_| fine);
        let silent = silent.map(|reason| t!("warning.inactive", reason = reason).into_owned());

        let mut subtitle = t!(kind_key(game.kind)).into_owned();
        if let Some(version) = version.filter(|_| installed) {
            subtitle = format!("{subtitle} · {version}");
        }
        let has_opti = game.kind.is_optiscaler();
        if self.tab == Tab::OptiScaler && !has_opti || !installed {
            self.tab = Tab::Essential;
        }
        let tabs = installed.then(|| {
            let mut tabs = vec![(Tab::Essential, "tab.essential"), (Tab::Advanced, "tab.advanced")];
            tabs.extend(has_opti.then_some((Tab::OptiScaler, "tab.optiscaler")));
            let tabs: Vec<_> = tabs.into_iter().map(|(tab, name)| (tab, t!(name).into_owned().into())).collect();
            let menu = cx.entity().downgrade();
            let pick = move |tab, _: &mut Window, cx: &mut gpui::App| {
                let _ = menu.update(cx, |menu, cx| menu.show_tab(tab, cx));
            };
            widgets::segmented(
                "tabs", widgets::tr("games.settings"), &tabs, Some(self.tab), false, pick,
                &self.liquid("tabs"), cx,
            )
        });
        let title = div()
            .text_size(px(if wide { 30. } else { 24. }))
            .line_height(px(36.))
            .font_weight(FontWeight::BOLD)
            .truncate();
        let header = div()
            .flex_none()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(8.))
            .child(div().w_full().child(title.child(game.name.clone())).child(widgets::caption(subtitle)))
            .children(tabs);

        let mut body = div()
            .id("game-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll().track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .gap(px(12.))
            // Scrolling clips: leave room for shadows.
            .mx(px(-8.))
            .px(px(8.))
            .pb(px(8.));

        // In a folder the game does not use: there is something to repair, not to install.
        let astray = !installed && game.strays().next().is_some();
        if !installed && !astray {
            body = body.child(self.row("offer", self.offer(game, compat, fine, dialog, cx))).child(
                div().flex_none().flex().gap(px(12.)).children(
                    ["sr", "rr", "fg"].map(|id| feature(id, widgets::tr(&format!("field.{id}.help")), false, None)),
                ),
            );
        } else {
            body = body.child(answers(game, compat, blocked));
        }
        body = body.children(self.launch_options(game, cx).map(|d| self.row("launch", d)));

        let options = |group: Group, menu: &mut Menu, cx: &mut Context<Menu>| {
            let mut card = widgets::card(widgets::tr(&format!("group.{}", group.id())));
            let mut any = false;
            for field in game::fields(game.kind).filter(|f| f.group == group && f.suits(vendor)) {
                any = true;
                card = card.child(widgets::line()).child(menu.field_row(&game.id, field, cx));
            }
            any.then_some(card)
        };
        // Side by side, or one under the other where there is no room.
        let share = |left: Option<Div>, right: Option<Div>| {
            let pair = div().flex_none().flex().gap(px(12.));
            if wide {
                let (left, right) = (left.map(|d| d.w(gpui::relative(0.55))), right.map(|d| d.flex_1().min_w_0()));
                pair.items_start().children(left).children(right)
            } else {
                pair.flex_col().children(left).children(right)
            }
        };
        if installed {
            match self.tab {
                Tab::Essential => {
                    if let Some(m) = metrics.as_ref().filter(|m| m.has_data()) {
                        body = body.child(hud::live(m, accent, cx));
                    }
                    let mut tiles = div().flex_none().flex().gap(px(12.));
                    for field in game::fields(game.kind).filter(|f| f.group == Group::Features && f.suits(vendor)) {
                        let on = self.is_on(field);
                        let help = widgets::tr(&field.help(self.state.read(cx).card.as_ref()));
                        let toggle = self.field_toggle(&game.id, field, cx);
                        let toggle = if on { toggle.on_white() } else { toggle };
                        tiles = tiles.child(feature(field.id, help, on, Some(toggle.into_any_element())));
                    }
                    let (left, right) = (options(Group::FrameGen, self, cx), options(Group::Quality, self, cx));
                    body = body.child(self.row("features", tiles)).child(share(left, right));
                }
                Tab::Advanced => body = body.children(options(Group::Advanced, self, cx)),
                Tab::OptiScaler => {
                    let left = options(Group::Upscaling, self, cx);
                    let mut right = options(Group::Tuning, self, cx);
                    if let Some(path) = self.layout.opti.clone() {
                        let open = widgets::plate("open-opti", false, 36., cx, |button| {
                            button
                                .icon(IconName::FileText)
                                .labelled(13., t!("preferences.open").into_owned())
                                .on_click(cx.listener(move |menu, _, _, cx| menu.open_path(&path, cx)))
                        });
                        let help = t!("game.open_opti").into_owned().into();
                        let row = widgets::setting_row("OptiScaler.ini", Some(help), open);
                        right = right.map(|card| card.child(widgets::line()).child(self.row("ini", row)));
                    }
                    body = body.child(share(left, right));
                }
            }
        }

        let update = self.update_banner(&game.id, running, cx);
        let stop = if compat == Compat::Never { IconName::Ban } else { IconName::TriangleAlert };
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(header)
            .children(problem.map(|text| widgets::notice(stop, text)))
            .children(silent.map(|text| widgets::notice(IconName::PowerOff, text)))
            .children(clash.map(|text| widgets::notice(IconName::Timer, text)))
            .when(restart, |d| d.child(widgets::notice(IconName::Check, t!("game.restart").into_owned())))
            .children(hidden.map(|why| widgets::notice(IconName::Info, t!(why).into_owned())))
            .children(update)
            .child(body)
    }

    /// What ANR would do for a game without it, and the way to install it.
    fn offer(&self, game: &Game, compat: Compat, fine: bool, dialog: bool, cx: &mut Context<Self>) -> Div {
        let note = self.fg_tip.map(|(kind, driver)| {
            let (key, extra) = detection::tip_text(kind, driver);
            let mut text = t!(key).into_owned();
            if let Some(extra) = extra {
                text = format!("{text} {}", t!(extra));
            }
            widgets::notice(IconName::Info, text).w_full()
        });
        let go = fine && !game.needs_confirmation();
        let label = if go { "game.install" } else { "game.install_anyway" };
        let id = game.id.clone();
        widgets::surface(24.)
            .flex_none()
            .p(px(23.))
            .flex()
            .flex_col()
            .items_start()
            .gap(px(10.))
            .child(widgets::title(t!("game.no_anr").into_owned()).font_weight(FontWeight::SEMIBOLD))
            .child(answers(game, compat, false).when(dialog, |d| d.opacity(0.)))
            .when(!game.has_dlss(), |d| d.child(widgets::caption(t!("game.no_dlss").into_owned())))
            .children(note)
            .child(widgets::plate("install", go, 44., cx, |button| {
                button
                    .icon(IconName::Download)
                    .labelled(14., t!(label).into_owned())
                    .on_click(cx.listener(move |menu, _, window, cx| menu.open_install(id.clone(), window, cx)))
            }))
    }

    /// What is left to do outside the app, on Linux: start the game once, or set something where it is started.
    fn launch_options(&self, game: &Game, cx: &mut Context<Self>) -> Option<Div> {
        let state = self.state.read(cx);
        let (first, variables) = (state.awaits_start(game), state.variables(game).join(" "));
        if !first && variables.is_empty() {
            return None;
        }
        let say = |key: &str| widgets::caption(t!(key).into_owned());
        let text = div().flex_1().min_w_0().flex().flex_col().gap(px(6.));
        let text = text.when(first, |d| d.child(say("launch.first")));
        let card = widgets::surface(20.).flex_none().p(px(17.)).flex().items_center().gap(px(16.));
        if variables.is_empty() {
            return Some(card.child(text));
        }
        let steam = game.on_steam();
        let (place, line) = match steam {
            true if first => ("launch.or_steam", format!("{variables} %command%")),
            true => ("launch.steam", format!("{variables} %command%")),
            false => ("launch.variables", variables),
        };
        let copy = ClipboardItem::new_string(line.clone());
        let button = widgets::plate("copy-launch", false, 36., cx, |button| {
            button.icon(IconName::Copy).labelled(13., t!("launch.copy").into_owned()).on_click(cx.listener(
                move |menu, _, _, cx| {
                    cx.write_to_clipboard(copy.clone());
                    menu.tell(t!("launch.copied").into_owned(), false, cx);
                },
            ))
        });
        let text = text.child(say(place)).child(line).when(steam, |d| d.child(say("launch.single")));
        Some(card.child(text).child(button))
    }

    /// What is about to change in this game's ANR: under way, waiting for the game to close, or a button away.
    fn update_banner(&self, id: &str, running: bool, cx: &mut Context<Self>) -> Option<Div> {
        let state = self.state.read(cx);
        let plan = state.repair(id);
        let version = state.outdated(id).unwrap_or_default().to_owned();
        if let Some(updating) = state.updating.as_ref().filter(|u| u.game == id) {
            let text = match (updating.repair, updating.progress.load(Ordering::Relaxed)) {
                (true, progress) => t!("repair.running", percent = progress / 10),
                (false, 1000) => t!("update.running", version = version),
                (false, progress) => t!("update.downloading", version = version, percent = progress / 10),
            };
            return Some(widgets::notice(IconName::Download, text.into_owned()));
        }
        let (state_, id_, busy) = (self.state.clone(), id.to_owned(), state.updating.is_some());
        if let Some(plan) = plan {
            let here = state.game(id).is_some_and(|g| plan.remove.contains(&g.exe_dir));
            let why = t!(if here { "repair.refused" } else { "repair.folder" });
            if running {
                let then = t!(if state.repairs_itself(id) { "repair.after" } else { "repair.close" });
                return Some(widgets::notice(IconName::TriangleAlert, format!("{why} {then}")));
            }
            return Some(
                widgets::notice(IconName::TriangleAlert, why.into_owned()).child(
                    widgets::plate("repair", true, 32., cx, |button| {
                        button
                            .disabled(busy)
                            .labelled(13., t!("repair.go").into_owned())
                            .on_click(move |_, _, cx| updater::repair(&state_, id_.clone(), cx))
                    })
                    .dim(busy),
                ),
            );
        }
        if version.is_empty() {
            return None;
        }
        if running {
            let itself = state.repairs_itself(id);
            let text = if itself { "update.after" } else { "update.close" };
            return Some(widgets::notice(IconName::Download, t!(text, version = version).into_owned()));
        }
        Some(
            widgets::notice(IconName::Download, t!("update.available", version = version).into_owned()).child(
                widgets::plate("update", true, 32., cx, |button| {
                    button
                        .disabled(busy)
                        .labelled(13., t!("update.go").into_owned())
                        .on_click(move |_, _, cx| updater::start(&state_, id_.clone(), cx))
                })
                .dim(busy),
            ),
        )
    }

    pub(super) fn write(&mut self, id: &str, field: &'static Field, value: &str, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            state.set_field(id, field, value);
            cx.notify();
        });
        self.reload(cx);
    }

    /// Whether a feature is turned on.
    pub(super) fn is_on(&self, field: &Field) -> bool {
        let value = self.values.get(field.id).and_then(|value| value.as_deref());
        match field.control {
            Control::Toggle { on, .. } => value == Some(on),
            Control::OptiFrameGen => value == Some(APEX),
            _ => false,
        }
    }

    pub(super) fn turn_field(&mut self, id: &str, field: &'static Field, on: bool, cx: &mut Context<Self>) {
        let value = match field.control {
            Control::Toggle { on: yes, off: no } => {
                if on {
                    yes
                } else {
                    no
                }
            }
            _ if on => APEX,
            _ => "None",
        };
        self.write(id, field, value, cx);
    }

    fn field_toggle(&self, id: &str, field: &'static Field, cx: &mut Context<Self>) -> Toggle {
        let (menu, id) = (cx.entity().downgrade(), id.to_owned());
        let name = widgets::tr(&format!("field.{}.label", field.id));
        Toggle::new(field.id, self.is_on(field), name, move |on, _, cx| {
            let _ = menu.update(cx, |menu, cx| menu.turn_field(&id, field, on, cx));
        })
    }

    fn field_row(&mut self, id: &str, field: &'static Field, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let value = self.values.get(field.id).cloned().flatten();
        let name = widgets::tr(&format!("field.{}.label", field.id));
        let help = widgets::tr(&field.help(self.state.read(cx).card.as_ref()));
        let id = id.to_owned();
        let control = match field.control {
            Control::Toggle { .. } | Control::OptiFrameGen => self.field_toggle(&id, field, cx).into_any_element(),
            Control::Choice(options) => {
                let shown = value.as_deref().map_or_else(
                    || t!("choice.default").into_owned().into(),
                    // A value this app does not know is shown as it is.
                    |v| options.iter().find(|o| o.0 == v).map_or_else(|| v.to_owned().into(), |o| label(o.1)),
                );
                let menu = cx.entity().downgrade();
                // ANR 1.0 has no upscaler to pick.
                let no_apex = field.section == Some("Upscalers") && self.layout.is_beta();
                let vendor = self.state.read(cx).card.as_ref().map(|card| card.vendor);
                widgets::plate(field.id, false, 32., cx, |button| {
                    button
                        .font_weight(FontWeight::NORMAL)
                        .labelled(13., shown)
                        .dropdown_caret(true)
                        .accessibility_label(name.clone())
                        .dropdown_menu(move |mut popup, _, _| {
                            for &(option, text) in options.iter().filter(|o| {
                                !(no_apex && o.0 == APEX)
                                    && (field.offers(o.0, vendor) || value.as_deref() == Some(o.0))
                            }) {
                                let (menu, id) = (menu.clone(), id.clone());
                                popup = popup.item(
                                    PopupMenuItem::new(label(text)).checked(value.as_deref() == Some(option)).on_click(
                                        move |_, _, cx| {
                                            let _ = menu.update(cx, |menu, cx| menu.write(&id, field, option, cx));
                                        },
                                    ),
                                );
                            }
                            popup
                        })
                })
                .into_any_element()
            }
            Control::Slider { min, max, step } => {
                let number = value.as_deref().and_then(|v| v.parse::<f32>().ok());
                let shown: SharedString = match value.as_deref() {
                    Some("auto") if field.id == "fps_limit" => "0".into(),
                    Some(v) => v.to_owned().into(),
                    None => t!("choice.default").into_owned().into(),
                };
                let (slider, _) = self.sliders.entry(field.id).or_insert_with(|| {
                    let slider = cx
                        .new(|_| SliderState::new().min(min).max(max).step(step).default_value(number.unwrap_or(min)));
                    let subscription = cx.subscribe(&slider, move |menu, _, event: &SliderEvent, cx| {
                        if let SliderEvent::Release(value) = event {
                            // Steps like 0.05 accumulate float noise.
                            let value = (value.start() * 100.).round() / 100.;
                            menu.write(&id, field, &value.to_string(), cx);
                        }
                    });
                    (slider, subscription)
                });
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(div().w(px(140.)).child(Knob::new(field.id, slider, name.clone())))
                    .child(
                        div()
                            .w(px(44.))
                            .text_size(px(13.))
                            .whitespace_nowrap()
                            .font_features(theme::tabular())
                            .child(shown),
                    )
                    .into_any_element()
            }
            Control::Folder => {
                let path = value.filter(|v| !v.is_empty());
                let shown = path.clone().map_or_else(
                    || t!("choice.default").into_owned(),
                    // Windows spelling, also on Linux.
                    |p| Some(crate::compat::file_name(&p)).filter(|n| !n.is_empty()).unwrap_or(&p).to_owned(),
                );
                let id2 = id.clone();
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(widgets::caption(shown).max_w(px(160.)).truncate())
                    .child(widgets::plate("pick-folder", false, 36., cx, |button| {
                        button.labelled(13., t!("choice.folder").into_owned()).on_click(cx.listener(
                            move |_, _, _, cx| {
                                let id = id.clone();
                                super::pick(
                                    false,
                                    move |menu: &mut Menu, path, cx| match path {
                                        Some(path) => menu.write(&id, field, &windows_path(&path), cx),
                                        None => menu.tell(t!("error.no_picker").into_owned(), true, cx),
                                    },
                                    cx,
                                )
                            },
                        ))
                    }))
                    .when(path.is_some(), |d| {
                        d.child(
                            widgets::ghost("clear-folder", false, cx)
                                .size(px(36.))
                                .px(px(0.))
                                .icon(IconName::X)
                                .accessibility_label(t!("choice.clear").into_owned())
                                .on_click(cx.listener(move |menu, _, _, cx| menu.write(&id2, field, "", cx))),
                        )
                    })
                    .into_any_element()
            }
        };
        self.row(field.id, widgets::setting_row(name.clone(), Some(help.into()), control))
    }
}
