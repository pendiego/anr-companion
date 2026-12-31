//! Language, autostart, updates and the recordings folder.

use gpui::{AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement, StatefulInteractiveElement as _, Styled, prelude::FluentBuilder as _, px, div};
use gpui_kit_assets::IconName;
use rust_i18n::t;

use super::{Menu, material::Toggle, widgets};
use crate::{
    config::Language,
    selfupdate::{self, SelfUpdate},
    updater::Latest,
};

impl Menu {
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
        let languages = self.language_picker(cx);
        let version = match &self.state.read(cx).latest {
            Latest::Unknown => "—".to_owned(),
            Latest::Checking => t!("preferences.checking").into_owned(),
            Latest::Ready(release) => release.tag.clone(),
            Latest::Offline => t!("preferences.offline").into_owned(),
        };
        let auto_update_app = self.state.read(cx).config.auto_update_app;
        let app_update = match &self.state.read(cx).app_update {
            SelfUpdate::Current => div().child(selfupdate::VERSION),
            SelfUpdate::Downloading => div().child(t!("selfupdate.downloading").into_owned()),
            SelfUpdate::Available(release) => {
                let label = t!("selfupdate.update", version = release.tag).into_owned();
                let state = self.state.clone();
                div().child(widgets::plate("app-update", true, 36., cx, |button| {
                    button.label(label).on_click(move |_, _, cx| selfupdate::start(&state, cx))
                }))
            }
            SelfUpdate::Installed => {
                let state = self.state.clone();
                div().child(widgets::plate("app-restart", true, 36., cx, |button| {
                    button.label(t!("selfupdate.restart").into_owned()).on_click(move |_, _, cx| {
                        state.update(cx, |state, cx| {
                            state.restart = true;
                            cx.notify();
                        })
                    })
                }))
            }
        };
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
            .child(row(widgets::setting_row(t!("app.name").into_owned(), None, app_update)))
            .child(row(widgets::setting_row(t!("preferences.version").into_owned(), None, version)))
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
