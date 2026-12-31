//! Language, autostart, updates and the recordings folder.

use gpui::{AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement, StatefulInteractiveElement as _, Styled, prelude::FluentBuilder as _, px, div};
use gpui_kit_assets::IconName;
use rust_i18n::t;

use gpui::{AppContext as _, Window};
use gpui_component::WindowExt as _;
use super::{Menu, material::Toggle, widgets};
use crate::{
    config::Language,
    selfupdate::{self, SelfUpdate},
    updater::Latest,
};

impl Menu {
    fn whats_new(&self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.clone();
        if state.read(cx).release_notes.is_none() {
            let task = cx.background_spawn(async { selfupdate::notes() });
            let target = state.clone();
            cx.spawn(async move |_, cx| {
                let notes = task.await.unwrap_or_else(|err| {
                    log::warn!("release notes: {err}");
                    String::new()
                });
                target.update(cx, |s, cx| {
                    s.release_notes = Some(notes.into());
                    cx.notify();
                });
            }).detach();
        }
        window.open_dialog(cx, move |dialog, _, cx| {
            let notes = match &state.read(cx).release_notes {
                None => t!("selfupdate.loading").into_owned().into(),
                Some(text) if text.is_empty() => t!("selfupdate.no_notes").into_owned().into(),
                Some(text) => text.clone(),
            };
            dialog.centered().w(px(520.)).bg(crate::theme::INK)
                .title(format!("{} · ANR Companion v{}", t!("selfupdate.news"), selfupdate::VERSION))
                .child(div().id("notes").max_h(px(260.)).mb(px(16.)).overflow_y_scroll().child(notes))
                .child(widgets::plate("release-link", false, 36., cx, |button| {
                    button.label(t!("selfupdate.notes").into_owned()).on_click(|_, _, cx| {
                        cx.open_url(&format!("https://github.com/pendiego/anr-companion/releases/tag/v{}", selfupdate::VERSION));
                    })
                }))
        });
    }

    pub(super) fn show_release_notice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let s = self.state.read(cx);
        if s.current.is_some() { return; }
        if s.config.seen_version != selfupdate::VERSION {
            self.state.update(cx, |s, _| {
                s.config.seen_version = selfupdate::VERSION.into();
                s.save_config();
            });
            self.whats_new(window, cx);
            return;
        }
        let (tag, ready) = match &s.app_update {
            SelfUpdate::Available(release) if !s.config.auto_update_app => (&release.tag, false),
            SelfUpdate::Installed(tag) => (tag, true),
            _ => return,
        };
        if self.announced.as_ref().is_some_and(|(version, installed)| version == tag && *installed == ready) {
            return;
        }
        self.announced = Some((tag.clone(), ready));
        let message = if ready {
            t!("selfupdate.ready", version = tag)
        } else {
            t!("selfupdate.available", version = tag)
        }.into_owned();
        let state = self.state.clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            dialog.centered().w(px(460.)).bg(crate::theme::INK).title(t!("app.name").into_owned())
                .child(message.clone())
                .child(div().mt(px(16.)).flex().justify_end().gap(px(8.))
                    .child(widgets::plate("later", false, 36., cx, |button| {
                        button.label(t!("selfupdate.later").into_owned()).on_click(|_, window, cx| window.close_dialog(cx))
                    }))
                    .child(Self::update_control(&state, true, cx)))
        });
    }

    fn update_control(state: &gpui::Entity<crate::state::AppState>, popup: bool, cx: &mut gpui::App) -> gpui::Div {
        match &state.read(cx).app_update {
            SelfUpdate::Current => div().child(selfupdate::VERSION),
            SelfUpdate::Downloading => div().child(t!("selfupdate.downloading").into_owned()),
            SelfUpdate::Available(release) => {
                let label = t!("selfupdate.update", version = release.tag).into_owned();
                let state = state.clone();
                div().child(widgets::plate("app-update", true, 36., cx, |button| {
                    button.label(label).on_click(move |_, window, cx| {
                        if popup { window.close_dialog(cx); }
                        selfupdate::start(&state, cx)
                    })
                }))
            }
            SelfUpdate::Installed(_) => {
                let state = state.clone();
                div().child(widgets::plate("app-restart", true, 36., cx, |button| {
                    button.label(t!("selfupdate.restart").into_owned()).on_click(move |_, _, cx| {
                        state.update(cx, |state, cx| {
                            state.restart = true;
                            cx.notify();
                        })
                    })
                }))
            }
        }
    }

    fn set_language(&mut self, language: Language, cx: &mut Context<Self>) {
        rust_i18n::set_locale(language.locale());
        gpui_component::set_locale(language.locale());
        self.state.update(cx, |state, cx| {
            state.config.language = language;
            state.save_config();
            cx.notify();
        });
        cx.refresh_windows();
    }

    pub(super) fn language_picker(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let language = self.state.read(cx).config.language;
        let menu = cx.entity().downgrade();
        widgets::segmented(
            "language",
            &[
                (Language::En, "English".into()),
                (Language::PtBr, "Português".into()),
                (Language::System, t!("preferences.system").into_owned().into()),
            ],
            language,
            move |language, _, cx| {
                let _ = menu.update(cx, |menu, cx| menu.set_language(language, cx));
            },
            (&self.liquid("language"), &self.scene),
            cx,
        )
    }

    pub(super) fn preferences_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let config = &self.state.read(cx).config;
        let (autostart, auto_update) = (config.start_with_windows, config.auto_update);
        let graphics = self.state.read(cx).card.as_ref().map(|card| format!("{} · {}", card.name, card.driver));
        let languages = self.language_picker(cx);
        let version = match &self.state.read(cx).latest {
            Latest::Unknown => "—".to_owned(),
            Latest::Checking => t!("preferences.checking").into_owned(),
            Latest::Ready(release) => release.tag.clone(),
            Latest::Offline => t!("preferences.offline").into_owned(),
        };
        let auto_update_app = self.state.read(cx).config.auto_update_app;
        let app_update = Self::update_control(&self.state, false, cx);
        let row = |row: gpui::Div| {
            row.when(!self.over_game, |d| {
                d.min_h(px(68.)).px(px(8.)).border_t_1().border_color(crate::theme::CARD_TOP)
            })
        };
        let card = widgets::card()
            .flex_none()
            .child(widgets::setting_row(t!("preferences.language").into_owned(), None, languages)
                .when(!self.over_game, |d| d.min_h(px(68.)).px(px(8.))))
            .child(row(widgets::setting_row(
                t!("preferences.autostart").into_owned(),
                Some(t!("preferences.autostart_help").into_owned().into()),
                Toggle::new("autostart", autostart, t!("preferences.autostart").into_owned(), {
                    let state = self.state.clone();
                    move |on, _, cx| {
                        state.update(cx, |state, cx| {
                            state.config.start_with_windows = on;
                            state.save_config();
                            cx.notify();
                        })
                    }
                }),
            )))
            .child(row(widgets::setting_row(
                t!("preferences.auto_update").into_owned(),
                Some(t!("preferences.auto_update_help").into_owned().into()),
                Toggle::new("auto-update", auto_update, t!("preferences.auto_update").into_owned(), {
                    let state = self.state.clone();
                    move |on, _, cx| {
                        state.update(cx, |state, cx| {
                            state.config.auto_update = on;
                            state.save_config();
                            cx.notify();
                        })
                    }
                }),
            )))
            .child(row(widgets::setting_row(
                t!("preferences.auto_update_app").into_owned(),
                Some(t!("preferences.auto_update_app_help").into_owned().into()),
                Toggle::new("auto-update-app", auto_update_app, t!("preferences.auto_update_app").into_owned(), {
                    let state = self.state.clone();
                    move |on, _, cx| {
                        state.update(cx, |state, cx| {
                            state.config.auto_update_app = on;
                            state.save_config();
                            cx.notify();
                        })
                    }
                }),
            )))
            .child(row(widgets::setting_row(t!("app.name").into_owned(), None,
                div().flex().items_center().gap(px(12.)).when(!self.over_game, |d| {
                    d.child(widgets::plate("news", false, 36., cx, |button| {
                        button.label(t!("selfupdate.news").into_owned())
                            .on_click(cx.listener(|menu, _, window, cx| menu.whats_new(window, cx)))
                    }))
                }).child(app_update))))
            .when(!self.over_game, |card| {
                card.child(row(widgets::setting_row(
                    t!("preferences.bug_help").into_owned(), None,
                    widgets::plate("report-bug", false, 36., cx, |button| {
                        button.label(t!("preferences.bug").into_owned()).on_click(|_, _, cx| {
                            cx.open_url("https://github.com/pendiego/anr-companion/issues/new");
                        })
                    }),
                )))
            })
            .child(row(widgets::setting_row(t!("preferences.version").into_owned(), None, version)))
            .when_some(graphics, |card, graphics| {
                card.child(row(widgets::setting_row(t!("preferences.card").into_owned(), None, graphics)))
            })
            .child(row(widgets::setting_row(
                t!("preferences.recordings").into_owned(),
                None,
                widgets::plate("recordings", false, 36., cx, |button| {
                    button.icon(IconName::FolderOpen).label(t!("preferences.open").into_owned()).on_click(|_, _, cx| {
                        let folder = dirs::data_local_dir().unwrap_or_default().join("nr-record");
                        // The DLL creates it on the first recording.
                        let _ = std::fs::create_dir_all(&folder);
                        cx.open_with_system(&folder);
                    })
                }),
            )))
            // The tour belongs to the desktop window.
            .when(!self.over_game, |card| {
                card.child(row(widgets::setting_row(
                    t!("preferences.tour").into_owned(),
                    None,
                    widgets::plate("tour", false, 36., cx, |button| {
                        button
                            .icon(IconName::Play)
                            .label(t!("preferences.tour_go").into_owned())
                            .on_click(cx.listener(|menu, _, _, cx| menu.start_onboarding(cx)))
                    }),
                )))
            });
        gpui::div()
            .id("preferences-page")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(widgets::title(t!("preferences.title").into_owned()))
            .child(card)
    }
}
