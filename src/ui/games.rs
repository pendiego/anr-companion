//! The games page: the list on the left, one game's settings on the right.

use std::{path::Path, process::Command, rc::Rc, sync::atomic::Ordering, time::SystemTime};

use gpui::{
    AnyElement, AppContext as _, ClipboardItem, Context, FontWeight, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement, ScrollStrategy, SharedString, StatefulInteractiveElement as _, Styled, Window, div,
    prelude::FluentBuilder as _, px, size,
};
use gpui_component::{
    Disableable as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    input::Input,
    menu::{DropdownMenu as _, PopupMenuItem},
    slider::{SliderEvent, SliderState},
    v_virtual_list,
};
use gpui_kit_assets::IconName;
use rust_i18n::t;

use super::{
    Menu, hud,
    material::{self, Knob, Liquid, Toggle},
    widgets,
};
use crate::{
    compat::Compat,
    game::{self, Control, Field, Game, Group, InstallKind},
    theme, updater,
};

const APEX: &str = "Apex Neural Rendering";

/// Starts a game that is not on Steam. Linux needs something that runs Windows programs. `Err` is a locale key.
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

/// The library an install comes through, as Wine names it.
fn override_name(game: &Game) -> Option<String> {
    let name = game::entry(&game.exe_dir, game.kind)?.to_ascii_lowercase();
    Some(name.strip_suffix(".dll").map_or_else(|| name.clone(), str::to_owned))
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

/// What keeps ANR from working in a game, and what to do about it.
fn compat_problem(compat: Compat, installed: bool) -> Option<String> {
    Some(match compat {
        Compat::Unknown | Compat::Works => return None,
        Compat::Switch(Some(option)) => t!("compat.option", option = option).into_owned(),
        Compat::Switch(None) => t!("compat.switch").into_owned(),
        Compat::Never if installed => format!("{} {}", t!("compat.never"), t!("compat.uninstall")),
        Compat::Never => t!("compat.never").into_owned(),
    })
}

/// One thing to know about the game, above its settings.
fn banner(icon: IconName, text: String) -> gpui::Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(12.))
        .px(px(16.))
        .py(px(12.))
        .rounded(px(18.))
        .relative()
        .bg(theme::SELECTED)
        .font_weight(FontWeight::MEDIUM)
        .child(material::static_rim(18., 0.8))
        .child(Icon::new(icon).size(px(20.)))
        .child(div().flex_1().min_w_0().child(text))
}

/// One line of the games list.
#[derive(Clone, Copy)]
enum Row {
    /// A locale key and how many games follow.
    Heading(&'static str, usize),
    /// The games ANR is not for: folded until asked for.
    Others { count: usize, open: bool },
    /// The game's place in the state's list.
    Game(usize),
}

impl Row {
    /// The list only draws the rows in view, so it has to know how tall the others are.
    fn height(self) -> f32 {
        if matches!(self, Row::Game(_)) { 40. } else { 36. }
    }
}

impl Menu {
    pub(super) fn games_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let selected = self.selected.clone().and_then(|id| self.state.read(cx).game(&id).cloned());
        let detail = match selected {
            Some(game) => self.game_detail(&game, cx),
            None => {
                let text = if self.state.read(cx).games.is_empty() { "games.empty" } else { "games.pick" };
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(widgets::caption(t!(text).into_owned()))
                    .into_any_element()
            }
        };
        if !self.over_game {
            return detail;
        }
        div().flex_1().min_w_0().flex().gap(px(24.)).child(self.game_list(cx)).child(detail).into_any_element()
    }

    pub(super) fn game_list(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let query = self.search.read(cx).value().to_lowercase();
        let searching = !query.is_empty();
        let state = self.state.read(cx);
        let count = state.games.len();
        let mut groups: [(&str, Vec<usize>); 5] =
            ["games.running", "games.with_anr", "games.compatible", "games.unverified", "games.other"]
                .map(|k| (k, Vec::new()));
        for (index, game) in state.games.iter().enumerate() {
            if searching && !game.name.to_lowercase().contains(&query) {
                continue;
            }
            let group = if state.running.contains(&game.id) {
                0
            } else if game.kind != InstallKind::None {
                1
            } else {
                match state.compat(&game.id) {
                    Compat::Works if game.has_dlss || game.manual => 2,
                    Compat::Unknown if game.has_dlss || game.manual => 3,
                    _ => 4,
                }
            };
            groups[group].1.push(index);
        }
        let mut rows = Vec::with_capacity(count + groups.len());
        for (key, games) in groups.into_iter().filter(|(_, games)| !games.is_empty()) {
            let others = key == "games.other";
            let open = !others || self.show_others || searching;
            rows.push(if others { Row::Others { count: games.len(), open } } else { Row::Heading(key, games.len()) });
            if open {
                rows.extend(games.into_iter().map(Row::Game));
            }
        }

        let nothing = !self.over_game && searching && rows.is_empty();
        let liquid = self.liquid("game");
        let (rows, scroll) = (Rc::new(rows), self.list_scroll.offset().y);
        let sizes = Rc::new(rows.iter().map(|row| size(px(0.), px(row.height()))).collect::<Vec<_>>());
        let list = div()
            .id("games")
            .relative()
            .flex_1()
            .min_h_0()
            // Scrolling clips: leave room for the drop's shadow.
            .mx(px(-8.))
            .overflow_hidden()
            // Rows out of view do not exist, so Tab stops at the list and the arrows move through it.
            .track_focus(&self.list_focus)
            .on_key_down({
                let rows = rows.clone();
                cx.listener(move |menu, event: &KeyDownEvent, window, cx| menu.walk_list(&rows, event, window, cx))
            })
            // Moves with the rows, so the drop stays on its own.
            .child(div().absolute().top(scroll).left_0().size_full().child(liquid.body("game", &self.scene, 14.)))
            .child(
                v_virtual_list(cx.entity(), "game-list", sizes, move |menu, visible, window, cx| {
                    visible.map(|at| menu.game_row(at, rows[at], &liquid, window, cx)).collect()
                })
                .track_scroll(&self.list_scroll)
                .gap(px(4.))
                .px(px(8.)),
            )
            .when(nothing, |d| {
                d.child(widgets::caption(t!("games.no_match").into_owned()).absolute().top_0().p(px(12.)))
            });
        div()
            .flex_none()
            .w(px(260.))
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(8.))
            .when(!self.over_game, |d| {
                d.pt(px(12.)).child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px(px(8.))
                        .pb(px(8.))
                        .child(widgets::title(t!("games.library").into_owned()).text_size(px(22.)))
                        .child(widgets::caption(count.to_string()).rounded_full().bg(theme::HOVER).px(px(10.))),
                )
            })
            .child(Input::new(&self.search).prefix(Icon::new(IconName::Search).size(px(16.))))
            .child(list)
            .child(
                widgets::plate("add-game", false, 40., cx, |button| {
                    button
                        .w_full()
                        .icon(IconName::Plus)
                        .label(t!("games.add").into_owned())
                        .on_click(cx.listener(|menu, _, _, cx| menu.add_game(cx)))
                }),
            )
            .into_any_element()
    }

    fn game_row(&mut self, at: usize, row: Row, liquid: &Liquid, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let index = match row {
            Row::Heading(key, count) => {
                return widgets::heading(t!(key).into_owned())
                    .w_full()
                    .px(px(12.))
                    .pt(px(12.))
                    .pb(px(4.))
                    .when(!self.over_game, |d| {
                        d.flex().items_center().justify_between().child(widgets::caption(count.to_string()))
                    })
                    .into_any_element();
            }
            Row::Others { count, open } => {
                return widgets::ghost("others", false, cx)
                    .w_full()
                    .h(px(row.height()))
                    .justify_start()
                    .rounded(px(12.))
                    .icon(if open { IconName::ChevronDown } else { IconName::ChevronRight })
                    .label(format!("{} ({count})", t!("games.other")))
                    .on_click(cx.listener(|menu, _, _, cx| {
                        menu.show_others = !menu.show_others;
                        cx.notify();
                    }))
                    .into_any_element();
            }
            Row::Game(index) => index,
        };
        let game = &self.state.read(cx).games[index];
        let (id, name) = (game.id.clone(), SharedString::from(game.name.clone()));
        let selected = self.selected.as_ref() == Some(&id);
        let focused = selected && self.list_focus.is_focused(window) && window.last_input_was_keyboard();
        div()
            .relative()
            .w_full()
            .when(selected, |d| d.child(liquid.mark()))
            .child(
                widgets::ghost(("game", at), false, cx)
                    .h(px(row.height()))
                    .w_full()
                    .rounded(px(14.))
                    .tab_stop(false)
                    .aria_selected(selected)
                    .accessibility_label(name.clone())
                    .when(!self.over_game, |b| b.tooltip(name.clone()))
                    .child(div().w_full().min_w_0().px(px(4.)).truncate().child(name))
                    .on_click(cx.listener(move |menu, _, window, cx| {
                        menu.list_focus.focus(window, cx);
                        menu.select(id.clone(), cx)
                    })),
            )
            .when(focused, |d| {
                d.child(div().absolute().inset_0().rounded(px(14.)).border_2().border_color(theme::TEXT))
            })
            .into_any_element()
    }

    /// Up and down pick the game before or after the selected one.
    fn walk_list(&mut self, rows: &[Row], event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let games = &self.state.read(cx).games;
        let id = |at: usize| match rows[at] {
            Row::Game(index) => games.get(index).map(|g| &g.id),
            _ => None,
        };
        let here = (0..rows.len()).find(|&at| self.selected.is_some() && id(at) == self.selected.as_ref());
        let next = match event.keystroke.key.as_str() {
            "up" => (0..here.unwrap_or(0)).rev().find(|&at| id(at).is_some()),
            "down" => (here.map_or(0, |at| at + 1)..rows.len()).find(|&at| id(at).is_some()),
            _ => return,
        };
        let picked = next.and_then(id).cloned();
        cx.stop_propagation();
        // Past the last game there is still its group's heading, or the folded group.
        let edge = if event.keystroke.key == "up" { 0 } else { rows.len().saturating_sub(1) };
        self.list_scroll.scroll_to_item(next.unwrap_or(edge), ScrollStrategy::Nearest);
        self.list_focus.focus(window, cx);
        match picked {
            Some(id) => self.select(id, cx),
            None => cx.notify(),
        }
    }

    fn game_detail(&mut self, game: &Game, cx: &mut Context<Self>) -> AnyElement {
        let state = self.state.read(cx);
        let running = state.running.contains(&game.id);
        let current = state.current.as_ref().is_some_and(|c| c.0 == game.id);
        let restart = state.restart_needed.contains(&game.id);
        let metrics = current.then(|| state.metrics.clone());
        let version = state.config.games.get(&game.id).and_then(|g| g.version.clone());
        let hud_enabled = state.hud_enabled(&game.id);
        let accent = theme::accent(state.config.hud.accent);
        let installed = game.kind != InstallKind::None;
        let compat = state.compat(&game.id);
        let problem = compat_problem(compat, installed).or_else(|| {
            let least = state.card.as_ref()?.least()?;
            Some(t!("card.old", least = least).into_owned())
        });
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

        let status = if running {
            "game.running"
        } else if installed {
            "game.ready"
        } else {
            "game.not_installed"
        };
        let mut subtitle = t!(kind_key(game.kind)).into_owned();
        if let Some(version) = version.filter(|_| installed) {
            subtitle = format!("{subtitle} · {version}");
        }
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .child(
                div()
                    .min_w_0()
                    .child(widgets::title(game.name.clone()).truncate())
                    .when(installed || self.over_game, |d| d.child(widgets::caption(subtitle)))
                    .when(!running && !installed, |d| d.child(widgets::caption(t!(status).into_owned()))),
            )
            .when(!running, |d| {
                let steam = game.id.strip_prefix("steam:").and_then(|id| id.parse::<u32>().ok());
                let dir = game.exe_dir.clone();
                let prefix = state.config.games.get(&game.id).and_then(|g| g.prefix.clone());
                let dll = override_name(game);
                d.child(widgets::plate("play", true, 40., cx, |button| {
                    button.icon(IconName::Play).label(t!("game.play").into_owned())
                        .on_click(cx.listener(move |menu, _, _, cx| {
                            if let Some(id) = steam {
                                cx.open_url(&format!("steam://rungameid/{id}"));
                                return;
                            }
                            let started = game::launch_exe(&dir)
                                .ok_or("game.launch_failed")
                                .and_then(|exe| start(&exe, &dir, prefix.as_deref(), dll.as_deref()));
                            if let Err(why) = started {
                                menu.state.update(cx, |state, cx| {
                                    state.notices.push(t!(why).into_owned());
                                    cx.notify();
                                });
                            }
                        }))
                }))
            })
            .when(running, |d| d.child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(32.))
                    .px(px(12.))
                    .rounded_full()
                    .text_size(px(13.))
                    .bg(if running { theme::SELECTED } else { theme::CARD })
                    .child(Icon::new(if running { IconName::Play } else { IconName::Circle }).size(px(12.)))
                    .child(t!(status).into_owned()),
            ));

        let mut body = div()
            .id("game-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(16.))
            // Scrolling clips: leave room for shadows.
            .mx(px(-10.))
            .px(px(10.));

        // In a folder the game does not use: there is something to repair, not to install.
        let astray = !installed && game.strays().next().is_some();
        if !installed && !astray {
            let id = game.id.clone();
            let note = match compat {
                _ if game.anti_cheat => Some("game.anti_cheat"),
                Compat::Works if game.has_dlss && problem.is_none() => Some("compat.works"),
                Compat::Unknown => Some("compat.unknown"),
                _ => None,
            };
            let (go, label) = match problem {
                None if !game.anti_cheat => (true, "game.install"),
                _ => (false, "game.install_anyway"),
            };
            body = body.child(
                widgets::card()
                    .gap(px(16.))
                    .items_start()
                    .child(t!("game.no_anr").into_owned())
                    .when(!game.has_dlss, |c| c.child(widgets::caption(t!("game.no_dlss").into_owned())))
                    .when_some(note, |c, note| c.child(widgets::caption(t!(note).into_owned())))
                    .child(
                        widgets::plate("install", go, 44., cx, |button| {
                            button.icon(IconName::Download).label(t!(label).into_owned()).on_click(
                                cx.listener(move |menu, _, window, cx| menu.open_install(id.clone(), window, cx)),
                            )
                        }),
                    ),
            );
        }

        if let Some(m) = &metrics {
            let value = |v: Option<f32>, decimals: usize| {
                v.map_or_else(|| "—".to_owned(), |v| format!("{v:.decimals$}"))
            };
            let metric = |label: String, value: String, icon| {
                if self.over_game {
                    return widgets::metric_card(label, value, icon);
                }
                div()
                    .flex_1()
                    .min_w_0()
                    .child(widgets::caption(label).truncate())
                    .child(widgets::title(value).text_size(px(22.)).font_features(theme::tabular()).truncate())
            };
            let (fps, name) = m.fps().unzip();
            let name = match m.fps_real.filter(|_| m.fps_shown.is_some() && !self.over_game) {
                Some(real) => t!("metric.fps_both", real = format!("{real:.0}")),
                None => t!(name.unwrap_or("metric.fps_real")),
            };
            body = body.child(
                (if self.over_game { div().flex() } else { widgets::card().flex_row() })
                    .flex_none()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(metric(name.into_owned(), value(fps, 0), IconName::Activity))
                    .child(metric(t!("metric.cost").into_owned(), format!("{} ms", value(m.anr_ms(), 1)), IconName::Timer))
                    .child(metric(t!("metric.multiplier").into_owned(), m.multiplier.map_or_else(|| "—".to_owned(), |k| format!("{k}X")), IconName::Copy))
                    .child(metric(
                        m.render.map_or_else(
                            || t!("metric.resolution").into_owned(),
                            |(_, h)| t!("metric.from", height = h).into_owned(),
                        ),
                        hud::height(m.output),
                        IconName::Monitor,
                    ))
                    .when_some(m.load.percent, |d, percent| {
                        // Five cards over the game leave no room for the rest.
                        let heat = m.load.heat().filter(|_| !self.over_game);
                        let name = heat.map_or_else(|| "GPU".to_owned(), |heat| format!("GPU · {heat}"));
                        d.child(metric(name, format!("{percent}%"), IconName::Gpu))
                    }),
            );
            if let Some(reason) = m.warning.as_ref().filter(|_| problem.is_none()) {
                body = body.child(
                    widgets::card()
                        .flex_row()
                        .items_center()
                        .gap(px(12.))
                        .child(Icon::new(IconName::TriangleAlert).size(px(20.)))
                        .child(t!("warning.inactive", reason = reason).into_owned()),
                );
            }
            if m.history.len() > 1 {
                body = body.child(
                    widgets::card()
                        .flex_none()
                        .gap(px(8.))
                        .child(widgets::caption(t!("metric.frame_time").into_owned()))
                        .child(material::well().h(px(if self.over_game { 112. } else { 88. })).w_full().p(px(8.)).child(hud::chart(m, accent))),
                );
            }
        }

        // A Steam game never started has no Wine prefix for the app to write to yet.
        if cfg!(target_os = "linux")
            && installed
            && let Some(dll) = override_name(game)
            && crate::wine::prefix(game, self.state.read(cx).config.games.get(&game.id).and_then(|g| g.prefix.as_deref()))
                .is_none()
        {
            let options = format!("WINEDLLOVERRIDES=\"{dll}=n,b\" %command%");
            let copy = ClipboardItem::new_string(options.clone());
            body = body.child(
                widgets::card()
                    .flex_none()
                    .gap(px(12.))
                    .items_start()
                    .child(widgets::caption(t!("launch.help").into_owned()))
                    .child(options)
                    .child(widgets::plate("copy-launch", false, 36., cx, |button| {
                        button
                            .icon(IconName::Copy)
                            .label(t!("launch.copy").into_owned())
                            .on_click(move |_, _, cx| cx.write_to_clipboard(copy.clone()))
                    })),
            );
        }

        if installed {
            for group in Group::ALL {
                let fields: Vec<&'static Field> =
                    game::fields(game.kind).filter(|f| f.group == group && f.suits(vendor)).collect();
                if fields.is_empty() {
                    continue;
                }
                let open = match group {
                    Group::Advanced => Some(self.open_advanced),
                    Group::OptiScaler => Some(self.open_opti),
                    _ => None,
                };
                let name = widgets::tr(&format!("group.{}", group.id()));
                let heading = widgets::heading(name.clone())
                    .when(!self.over_game, |d| d.text_color(theme::TEXT).text_size(px(16.)));
                let Some(open) = open else {
                    let mut card = widgets::card().flex_none().child(heading.when(!self.over_game, |d| d.pb(px(8.))));
                    for field in fields {
                        card = card.children(self.divided_row(&game.id, field, cx));
                    }
                    body = body.child(card);
                    continue;
                };
                // The header is the card's whole top, so the light under the pointer fills the glass to its rim.
                let mut card = widgets::card().flex_none().p(px(0.)).child(
                    widgets::ghost(("group", group as usize), false, cx)
                        .w_full()
                        .h(px(52.))
                        .px(px(16.))
                        .rounded(px(18.))
                        .when(open, |b| b.rounded_b(px(0.)))
                        .accessibility_label(name)
                        .aria_expanded(open)
                        .child(
                            div().w_full().flex().items_center().justify_between().child(heading).child(
                                Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight })
                                    .size(px(16.))
                                    .text_color(theme::MUTED),
                            ),
                        )
                        .on_click(cx.listener(move |menu, _, _, cx| {
                            let flag = if group == Group::Advanced { &mut menu.open_advanced } else { &mut menu.open_opti };
                            *flag = !*flag;
                            cx.notify();
                        })),
                );
                if open {
                    let mut rows = div().flex().flex_col().px(px(16.)).pb(px(16.));
                    for field in fields {
                        rows = rows.children(self.divided_row(&game.id, field, cx));
                    }
                    if group == Group::OptiScaler
                        && let Some(path) = self.layout.opti.clone()
                    {
                        rows = rows.child(
                            div().pt(px(8.)).flex().child(
                                widgets::plate("open-opti", false, 36., cx, |button| {
                                    button
                                        .icon(IconName::FileText)
                                        .label(t!("game.open_opti").into_owned())
                                        .on_click(move |_, _, cx| cx.open_with_system(&path))
                                }),
                            ),
                        );
                    }
                    card = card.child(rows);
                }
                body = body.child(card);
            }
        }

        let update = self.update_banner(&game.id, running, cx);
        let folder = game.exe_dir.clone();
        let logs = self.layout.log_dirs.clone();
        let (id, id2) = (game.id.clone(), game.id.clone());
        let desktop = !self.over_game;
        let action = |button: Button, label: String| {
            if desktop {
                button.w(px(36.)).px(px(0.)).accessibility_label(label.clone()).tooltip(label)
            } else {
                button.label(label)
            }
        };
        let mut footer = div().flex().flex_wrap().items_center().gap(px(8.)).child(widgets::plate(
            "open-folder",
            false,
            36.,
            cx,
            |button| {
                action(button.icon(IconName::FolderOpen), t!("game.open_folder").into_owned())
                    .on_click(move |_, _, cx| cx.open_with_system(&folder))
            },
        ));
        if installed {
            let state = self.state.clone();
            footer = footer
                .child(widgets::plate("open-log", false, 36., cx, |button| {
                    action(button.icon(IconName::FileText), t!("game.open_log").into_owned()).on_click(cx.listener(
                        move |menu, _, _, cx| match latest_log(&logs) {
                            Some(log) => cx.open_with_system(&log),
                            None => menu.state.update(cx, |state, cx| {
                                state.notices.push(t!("game.no_log").into_owned());
                                cx.notify();
                            }),
                        },
                    ))
                }))
                .child(
                    div().px(px(8.)).child(
                        Toggle::new("hud-here", hud_enabled, t!("game.overlay_here").into_owned(), move |on, _, cx| {
                            state.update(cx, |state, cx| {
                                state.set_hud_enabled(&id, on);
                                cx.notify();
                            });
                        })
                        .labelled(),
                    ),
                );
        }
        if installed || astray {
            footer = footer.child(div().flex_1()).child(widgets::plate("uninstall", false, 36., cx, |button| {
                action(button.icon(IconName::Trash), t!("game.uninstall").into_owned()).on_click(
                    cx.listener(move |menu, _, window, cx| menu.open_uninstall(id2.clone(), window, cx)),
                )
            }));
        }

        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(header)
            .when_some(problem, |d, text| d.child(banner(IconName::TriangleAlert, text)))
            .when_some(clash, |d, text| d.child(banner(IconName::TriangleAlert, text)))
            .when(restart, |d| {
                d.child(banner(IconName::Info, t!("game.restart").into_owned()))
            })
            .children(update)
            .child(body)
            .child(footer)
            .into_any_element()
    }

    /// What is about to change in this game's ANR: under way, waiting for the game to close, or a button away.
    fn update_banner(&self, id: &str, running: bool, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let state = self.state.read(cx);
        let plan = state.repair(id);
        let version = state.outdated(id).unwrap_or_default().to_owned();
        if let Some(updating) = state.updating.as_ref().filter(|u| u.game == id) {
            let text = match (updating.repair, updating.progress.load(Ordering::Relaxed)) {
                (true, progress) => t!("repair.running", percent = progress / 10),
                (false, 1000) => t!("update.running", version = version),
                (false, progress) => t!("update.downloading", version = version, percent = progress / 10),
            };
            return Some(banner(IconName::Download, text.into_owned()));
        }
        let (state_, id_, busy) = (self.state.clone(), id.to_owned(), state.updating.is_some());
        if let Some(plan) = plan {
            let here = state.game(id).is_some_and(|g| plan.remove.contains(&g.exe_dir));
            let why = t!(if here { "repair.refused" } else { "repair.folder" });
            if running {
                let then = t!(if state.repairs_itself(id) { "repair.after" } else { "repair.close" });
                return Some(banner(IconName::TriangleAlert, format!("{why} {then}")));
            }
            return Some(banner(IconName::TriangleAlert, why.into_owned()).child(
                widgets::plate("repair", true, 36., cx, |button| {
                    button
                        .disabled(busy)
                        .label(t!("repair.go").into_owned())
                        .on_click(move |_, _, cx| updater::repair(&state_, id_.clone(), cx))
                })
                .dim(busy),
            ));
        }
        if version.is_empty() {
            return None;
        }
        if running {
            let itself = state.config.auto_update && !state.update_failed.contains(id);
            let text = if itself { "update.after" } else { "update.close" };
            return Some(banner(IconName::Download, t!(text, version = version).into_owned()));
        }
        Some(banner(IconName::Download, t!("update.available", version = version).into_owned()).child(
            widgets::plate("update", true, 36., cx, |button| {
                button
                    .disabled(busy)
                    .label(t!("update.go").into_owned())
                    .on_click(move |_, _, cx| updater::start(&state_, id_.clone(), cx))
            })
            .dim(busy),
        ))
    }

    fn write(&mut self, id: &str, field: &'static Field, value: &str, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            state.set_field(id, field, value);
            cx.notify();
        });
        self.reload(cx);
    }

    /// A field's row, under a hairline in the desktop window.
    fn divided_row(&mut self, id: &str, field: &'static Field, cx: &mut Context<Self>) -> [AnyElement; 2] {
        let line = div().flex_none().when(!self.over_game, |d| d.h(px(1.)).bg(theme::CARD_TOP));
        [line.into_any_element(), self.field_row(id, field, cx).into_any_element()]
    }

    fn field_row(&mut self, id: &str, field: &'static Field, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let value = self.values.get(field.id).cloned().flatten();
        let name = widgets::tr(&format!("field.{}.label", field.id));
        let help = widgets::tr(&field.help(self.state.read(cx).card.as_ref()));
        let id = id.to_owned();
        let switch = |checked: bool, on: &'static str, off: &'static str, id: String, cx: &mut Context<Self>| {
            let menu = cx.entity().downgrade();
            Toggle::new(field.id, checked, name.clone(), move |checked, _, cx| {
                let _ = menu.update(cx, |menu, cx| menu.write(&id, field, if checked { on } else { off }, cx));
            })
            .into_any_element()
        };
        let control = match field.control {
            Control::Toggle { on, off } => switch(value.as_deref() == Some(on), on, off, id, cx),
            Control::OptiFrameGen => switch(value.as_deref() == Some(APEX), APEX, "None", id, cx),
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
                widgets::plate(field.id, false, 36., cx, |button| {
                    button
                        .min_w(px(160.))
                        .label(shown)
                        .dropdown_caret(true)
                        .accessibility_label(name.clone())
                        .dropdown_menu(move |mut popup, _, _| {
                            for &(option, text) in options.iter().filter(|o| {
                                !(no_apex && o.0 == APEX) && (field.offers(o.0, vendor) || value.as_deref() == Some(o.0))
                            }) {
                                let (menu, id) = (menu.clone(), id.clone());
                                popup = popup.item(
                                    PopupMenuItem::new(label(text))
                                        .checked(value.as_deref() == Some(option))
                                        .on_click(move |_, _, cx| {
                                            let _ = menu.update(cx, |menu, cx| menu.write(&id, field, option, cx));
                                        }),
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
                    let slider = cx.new(|_| {
                        SliderState::new().min(min).max(max).step(step).default_value(number.unwrap_or(min))
                    });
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
                    .child(div().w(px(160.)).child(Knob::new(slider, name.clone())))
                    .child(div().w(px(48.)).whitespace_nowrap().font_features(theme::tabular()).child(shown))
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
                    .child(div().max_w(px(160.)).truncate().text_color(theme::MUTED).child(shown))
                    .child(
                        widgets::plate("pick-folder", false, 36., cx, |button| {
                            button.label(t!("choice.folder").into_owned()).on_click(cx.listener(move |menu, _, _, cx| {
                                let id = id.clone();
                                menu.pick_folder(
                                    move |menu, path, cx| menu.write(&id, field, &windows_path(&path), cx),
                                    cx,
                                )
                            }))
                        }),
                    )
                    .when(path.is_some(), |d| {
                        d.child(
                            Button::new("clear-folder")
                                .ghost()
                                .small()
                                .size(px(36.))
                                .icon(IconName::Close)
                                .accessibility_label(t!("choice.clear").into_owned())
                                .on_click(cx.listener(move |menu, _, _, cx| menu.write(&id2, field, "", cx))),
                        )
                    })
                    .into_any_element()
            }
        };
        widgets::setting_row(name.clone(), Some(help.into()), control)
    }
}
