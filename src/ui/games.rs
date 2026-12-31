//! The games page: the list on the left, one game's settings on the right.

use std::{path::Path, sync::atomic::Ordering, time::SystemTime};

use gpui::{
    AnyElement, AppContext as _, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement as _, Styled, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    Disableable as _, Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    input::Input,
    menu::{DropdownMenu as _, PopupMenuItem},
    slider::{SliderEvent, SliderState},
};
use gpui_kit_assets::IconName;
use rust_i18n::t;

use super::{
    Menu, hud,
    material::{self, Knob, Toggle},
    widgets,
};
use crate::{
    compat::Compat,
    game::{self, Control, Field, Game, Group, InstallKind},
    theme, updater,
};

const APEX: &str = "Apex Neural Rendering";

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
        let state = self.state.read(cx);
        let count = state.games.len();
        let mut groups: [(&str, Vec<&Game>); 5] =
            ["games.running", "games.with_anr", "games.compatible", "games.unverified", "games.other"]
                .map(|k| (k, Vec::new()));
        for game in state.games.iter().filter(|g| g.name.to_lowercase().contains(&query)) {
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
            groups[group].1.push(game);
        }
        let rows: Vec<(&str, Vec<(String, String)>)> = groups
            .into_iter()
            .filter(|(_, games)| !games.is_empty())
            .map(|(key, games)| (key, games.iter().map(|g| (g.id.clone(), g.name.clone())).collect()))
            .collect();
        let searching = !query.is_empty();

        let liquid = self.liquid("game");
        let mut list = div()
            .id("game-list")
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(4.))
            // Scrolling clips: leave room for the drop's shadow.
            .mx(px(-8.))
            .px(px(8.))
            .child(liquid.body("game", &self.scene, 14.));
        if !self.over_game && searching && rows.is_empty() {
            list = list.child(widgets::caption(t!("games.no_match").into_owned()).p(px(12.)));
        }
        let mut row = 0usize;
        for (key, games) in rows {
            let others = key == "games.other";
            let open = !others || self.show_others || searching;
            let title = t!(key).into_owned();
            list = if others {
                list.child(
                    widgets::ghost("others", false, cx)
                        .h(px(36.))
                        .justify_start()
                        .rounded(px(12.))
                        .icon(if open { IconName::ChevronDown } else { IconName::ChevronRight })
                        .label(format!("{title} ({})", games.len()))
                        .on_click(cx.listener(|menu, _, _, cx| {
                            menu.show_others = !menu.show_others;
                            cx.notify();
                        })),
                )
            } else {
                list.child(
                    widgets::heading(title)
                        .px(px(12.))
                        .pt(px(12.))
                        .pb(px(4.))
                        .when(!self.over_game, |d| {
                            d.flex().items_center().justify_between().child(widgets::caption(games.len().to_string()))
                        }),
                )
            };
            if !open {
                continue;
            }
            for (id, name) in games {
                row += 1;
                let selected = self.selected.as_deref() == Some(id.as_str());
                list = list.child(
                    div().relative().flex_none().when(selected, |d| d.child(liquid.mark())).child(
                        widgets::ghost(("game", row), false, cx)
                            .h(px(40.))
                            .w_full()
                            .rounded(px(14.))
                            .aria_selected(selected)
                            .accessibility_label(name.clone())
                            .when(!self.over_game, |b| b.tooltip(name.clone()))
                            .child(div().w_full().min_w_0().px(px(4.)).truncate().child(name))
                            .on_click(cx.listener(move |menu, _, _, cx| menu.select(id.clone(), cx))),
                    ),
                );
            }
        }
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
        let problem = compat_problem(compat, installed);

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
                d.child(widgets::plate("play", true, 40., cx, |button| {
                    button.icon(IconName::Play).label(t!("game.play").into_owned())
                        .on_click(cx.listener(move |menu, _, _, cx| {
                            if let Some(id) = steam {
                                cx.open_url(&format!("steam://rungameid/{id}"));
                                return;
                            }
                            let started = game::launch_exe(&dir).is_some_and(|exe| {
                                std::process::Command::new(exe).current_dir(&dir).spawn().is_ok()
                            });
                            if !started {
                                menu.state.update(cx, |state, cx| {
                                    state.notices.push(t!("game.launch_failed").into_owned());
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
                Compat::Works if game.has_dlss => Some("compat.works"),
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
            body = body.child(
                (if self.over_game { div().flex() } else { widgets::card().flex_row() })
                    .flex_none()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(metric(t!("metric.fps_real").into_owned(), value(m.fps_real, 0), IconName::Activity))
                    .child(metric(t!("metric.cost").into_owned(), format!("{} ms", value(m.anr_ms(), 1)), IconName::Timer))
                    .child(metric(t!("metric.multiplier").into_owned(), m.multiplier.map_or_else(|| "—".to_owned(), |k| format!("{k}X")), IconName::Copy))
                    .child(metric(
                        m.render.map_or_else(
                            || t!("metric.resolution").into_owned(),
                            |(_, h)| t!("metric.from", height = h).into_owned(),
                        ),
                        hud::height(m.output),
                        IconName::Monitor,
                    )),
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

        if installed {
            for group in Group::ALL {
                let fields: Vec<&'static Field> = game::fields(game.kind).filter(|f| f.group == group).collect();
                if fields.is_empty() {
                    continue;
                }
                let open = match group {
                    Group::Advanced => Some(self.open_advanced),
                    Group::OptiScaler => Some(self.open_opti),
                    _ => None,
                };
                let name = widgets::tr(&format!("group.{}", group.id()));
                let mut card = widgets::card().flex_none();
                card = match open {
                    None => card.child(widgets::heading(name).when(!self.over_game, |d| {
                        d.text_color(theme::TEXT).text_size(px(16.)).pb(px(8.))
                    })),
                    Some(open) => card.child(
                        widgets::ghost(("group", group as usize), false, cx)
                            .h(px(36.))
                            .justify_start()
                            .rounded(px(12.))
                            .icon(if open { IconName::ChevronDown } else { IconName::ChevronRight })
                            .label(name)
                            .on_click(cx.listener(move |menu, _, _, cx| {
                                let flag = if group == Group::Advanced { &mut menu.open_advanced } else { &mut menu.open_opti };
                                *flag = !*flag;
                                cx.notify();
                            })),
                    ),
                };
                if open != Some(false) {
                    for field in fields {
                        if !self.over_game {
                            card = card.child(div().flex_none().h(px(1.)).bg(theme::CARD_TOP));
                        }
                        card = card.child(self.field_row(&game.id, field, cx));
                    }
                    if group == Group::OptiScaler
                        && let Some(path) = self.layout.opti.clone()
                    {
                        card = card.child(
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

    fn field_row(&mut self, id: &str, field: &'static Field, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let value = self.values.get(field.id).cloned().flatten();
        let name = widgets::tr(&format!("field.{}.label", field.id));
        let help = widgets::tr(&format!("field.{}.help", field.id));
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
                widgets::plate(field.id, false, 36., cx, |button| {
                    button
                        .min_w(px(160.))
                        .label(shown)
                        .dropdown_caret(true)
                        .accessibility_label(name.clone())
                        .dropdown_menu(move |mut popup, _, _| {
                            for &(option, text) in options.iter().filter(|o| !(no_apex && o.0 == APEX)) {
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
                    |p| Path::new(&p).file_name().map_or_else(|| p.clone(), |n| n.to_string_lossy().into_owned()),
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
                                    move |menu, path, cx| menu.write(&id, field, &path.to_string_lossy(), cx),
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
