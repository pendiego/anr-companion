//! Language, autostart, the available ANR version and the recordings folder.

use gpui::{Context, InteractiveElement as _, IntoElement, ParentElement, StatefulInteractiveElement as _, Styled, prelude::FluentBuilder as _, px};
use gpui_kit_assets::IconName;
use rust_i18n::t;

use super::{Menu, material::Toggle, widgets};
use crate::{config::Language, updater::Latest};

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

    pub(super) fn preferences_page(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let config = &self.state.read(cx).config;
        let (language, autostart, auto_update) = (config.language, config.start_with_windows, config.auto_update);
        let menu = cx.entity().downgrade();
        let languages = widgets::segmented(
            "language",
            &[
                (Language::System, t!("preferences.system").into_owned().into()),
                (Language::PtBr, "Português".into()),
                (Language::En, "English".into()),
            ],
            language,
            move |language, _, cx| {
                let _ = menu.update(cx, |menu, cx| menu.set_language(language, cx));
            },
            (&self.liquid("language"), &self.scene),
            cx,
        );
        let version = match &self.state.read(cx).latest {
            Latest::Unknown => "—".to_owned(),
            Latest::Checking => t!("preferences.checking").into_owned(),
            Latest::Ready(release) => release.tag.clone(),
            Latest::Offline => t!("preferences.offline").into_owned(),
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
            )));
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
