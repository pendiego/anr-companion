//! The app's own settings, its news and what an error report has.

use gpui::{
    AnyElement, App, Context, Div, Entity, InteractiveElement as _, IntoElement, ParentElement,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{Disableable as _, WindowExt as _, dialog::Dialog, text::TextView};
use gpui_kit_assets::IconName;
use rust_i18n::t;

use super::{
    Menu,
    material::Toggle,
    widgets::{self, Labelled as _},
};
use crate::{
    config::{Config, Language},
    report,
    selfupdate::{self, SelfUpdate},
    state::AppState,
    theme,
    updater::Latest,
};

/// A dialog of the app around text.
fn styled(dialog: Dialog, width: f32, title: String) -> Dialog {
    dialog
        .centered()
        .close_button(false)
        .w(px(width))
        .p(px(24.))
        .rounded(px(28.))
        .bg(theme::SURFACE_STRONG)
        .border_color(theme::BORDER_STRONG)
        .text_size(px(13.))
        .text_color(theme::MUTED)
        .title(widgets::title(title).text_color(theme::TEXT))
}

fn close(cx: &App) -> impl IntoElement + use<> {
    widgets::plate("close", true, 40., cx, |button| {
        button.labelled(13., t!("close").into_owned()).on_click(|_, window, cx| window.close_dialog(cx))
    })
}

impl Menu {
    /// `ask` adds the switch for error reports, out of the notes' scroll so nobody misses it.
    fn whats_new(&self, ask: bool, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let link = widgets::plate("release-link", false, 40., cx, |button| {
                button.labelled(13., t!("selfupdate.notes").into_owned()).on_click(|_, _, cx| {
                    cx.open_url(&format!(
                        "https://github.com/pendiego/anr-companion/releases/tag/v{}",
                        selfupdate::VERSION
                    ));
                })
            });
            styled(dialog, 500., format!("{} · {}", t!("selfupdate.news"), selfupdate::VERSION))
                .child(TextView::markdown("notes", selfupdate::notes(&rust_i18n::locale())))
                .footer(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(16.))
                        .when(ask, |d| d.child(widgets::surface(16.).p(px(12.)).child(Self::reports_row(&state, cx))))
                        .child(widgets::buttons().child(link).child(close(cx))),
                )
        });
    }

    /// The switch for error reports, beside what they are.
    fn reports_row(state: &Entity<AppState>, cx: &mut App) -> Div {
        let what = widgets::plate("explain-reports", false, 36., cx, |button| {
            button
                .labelled(13., t!("preferences.reports_what").into_owned())
                .on_click(|_, window, cx| Self::explain_reports(window, cx))
        });
        widgets::setting_row(
            t!("preferences.send_errors").into_owned(),
            Some(t!("preferences.send_errors_help").into_owned().into()),
            div().flex().items_center().gap(px(12.)).child(what).child(Self::reports_toggle(state, cx)),
        )
        .text_color(theme::TEXT)
    }

    pub(super) fn reports_toggle(state: &Entity<AppState>, cx: &App) -> Toggle {
        let on = state.read(cx).config.send_errors;
        let state = state.clone();
        Toggle::new("send-errors", on, t!("preferences.send_errors").into_owned(), move |on, _, cx| {
            state.update(cx, |state, cx| {
                state.set_send_errors(on);
                cx.notify();
            })
        })
    }

    /// What a report has, where it goes, and the ones already sent.
    pub fn explain_reports(window: &mut Window, cx: &mut App) {
        window.open_dialog(cx, |dialog, _, cx| {
            let sent = report::copies();
            let any = sent.is_file();
            let open = widgets::plate("sent-reports", false, 40., cx, |button| {
                let label = if any { "preferences.reports_open" } else { "preferences.reports_none" };
                button
                    .labelled(13., t!(label).into_owned())
                    .disabled(!any)
                    .on_click(move |_, _, cx| cx.open_with_system(&sent))
            })
            .dim(!any);
            let header = gpui::StyleRefinement::default().text_color(theme::TEXT);
            let reports = TextView::markdown("reports", report::explained(&rust_i18n::locale()))
                .style(gpui_component::text::TextViewStyle::default().table_head(header));
            styled(dialog, 600., t!("preferences.reports").into_owned())
                .child(reports)
                .footer(widgets::buttons().child(open).child(close(cx)))
        });
    }

    pub(super) fn show_release_notice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let s = self.state.read(cx);
        if s.current.is_some() {
            return;
        }
        if s.config.seen_version != selfupdate::VERSION {
            let seen = self.state.update(cx, |s, _| {
                let seen = std::mem::replace(&mut s.config.seen_version, selfupdate::VERSION.into());
                s.save_config();
                seen
            });
            self.whats_new(report::never_asked(&seen), window, cx);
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
        let (title, help) = if ready {
            (t!("selfupdate.ready", version = tag), t!("selfupdate.ready_help"))
        } else {
            (t!("selfupdate.available", version = tag), t!("selfupdate.available_help"))
        };
        let (title, help) = (title.into_owned(), help.into_owned());
        let state = self.state.clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let later = widgets::plate("later", false, 40., cx, |button| {
                button
                    .labelled(13., t!("selfupdate.later").into_owned())
                    .on_click(|_, window, cx| window.close_dialog(cx))
            });
            styled(dialog, 460., title.clone())
                .child(help.clone())
                .footer(widgets::buttons().child(later).children(Self::update_button(&state, true, cx)))
        });
    }

    /// The next step for a newer version of the app, if there is one.
    fn update_button(state: &Entity<AppState>, popup: bool, cx: &mut App) -> Option<AnyElement> {
        let height = if popup { 40. } else { 36. };
        let button = match &state.read(cx).app_update {
            SelfUpdate::Current => return None,
            SelfUpdate::Downloading => {
                return Some(widgets::caption(t!("selfupdate.downloading").into_owned()).into_any_element());
            }
            SelfUpdate::Available(release) => {
                let (label, state) = (t!("selfupdate.update", version = release.tag).into_owned(), state.clone());
                widgets::plate("app-update", true, height, cx, |button| {
                    button.labelled(13., label).on_click(move |_, window, cx| {
                        if popup {
                            window.close_dialog(cx);
                        }
                        selfupdate::start(&state, cx)
                    })
                })
            }
            SelfUpdate::Installed(_) => {
                let state = state.clone();
                widgets::plate("app-restart", true, height, cx, |button| {
                    button.labelled(13., t!("selfupdate.restart").into_owned()).on_click(move |_, _, cx| {
                        state.update(cx, |state, cx| {
                            state.restart = true;
                            cx.notify();
                        })
                    })
                })
            }
        };
        Some(button.into_any_element())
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
        let options = [
            (Language::En, "English".into()),
            (Language::PtBr, "Português".into()),
            (Language::De, "Deutsch".into()),
            (Language::System, t!("preferences.system").into_owned().into()),
        ];
        let pick = move |language, _: &mut Window, cx: &mut App| {
            let _ = menu.update(cx, |menu, cx| menu.set_language(language, cx));
        };
        widgets::segmented(
            "language", widgets::tr("preferences.language"), &options, Some(language), true, pick,
            &self.liquid("language"), cx,
        )
    }

    /// A switch of the app's own settings.
    fn setting(
        &self,
        id: &'static str,
        name: &str,
        help: &str,
        on: bool,
        set: fn(&mut Config, bool),
    ) -> impl IntoElement + use<> {
        let state = self.state.clone();
        let name = t!(name).into_owned();
        let toggle = Toggle::new(id, on, name.clone(), move |on, _, cx| {
            state.update(cx, |state, cx| {
                set(&mut state.config, on);
                state.save_config();
                cx.notify();
            })
        });
        widgets::setting_row(name, Some(t!(help).into_owned().into()), toggle)
    }

    pub(super) fn preferences_page(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let room = self.room(window);
        let wide = room > 800.;
        let languages = self.language_picker(cx);
        let language = t!("preferences.language").into_owned();
        // In a narrow card the languages do not fit next to their label.
        let languages = if room > 1000. {
            widgets::setting_row(language, None, div().w(px(360.)).child(languages))
        } else {
            div().flex().flex_col().gap(px(8.)).child(widgets::label(language)).child(languages)
        };
        let state = self.state.read(cx);
        let config = &state.config;
        let (autostart, auto_update, auto_update_app) =
            (config.start_with_windows, config.auto_update, config.auto_update_app);
        let mut about = format!("ANR Companion {}", selfupdate::VERSION);
        if let Some(card) = &state.card {
            about = format!("{about} · {} · driver {}", card.name, card.driver);
        }
        let version = match &state.latest {
            Latest::Unknown => "—".to_owned(),
            Latest::Checking => t!("preferences.checking").into_owned(),
            Latest::Ready(release) => release.tag.clone(),
            Latest::Offline => t!("preferences.offline").into_owned(),
        };
        let app_update = Self::update_button(&self.state, false, cx);
        let button = |id: &'static str,
                      icon: IconName,
                      label: &str,
                      cx: &mut Context<Self>,
                      click: fn(&mut Menu, &mut Window, &mut Context<Menu>)| {
            widgets::plate(id, false, 36., cx, |button| {
                button
                    .icon(icon)
                    .labelled(13., t!(label).into_owned())
                    .on_click(cx.listener(move |menu, _, window, cx| click(menu, window, cx)))
            })
        };
        let row = |name: &str, help: String, control: AnyElement| {
            widgets::setting_row(t!(name).into_owned(), Some(help.into()), control)
        };

        let recordings = button("recordings", IconName::FolderOpen, "preferences.open", cx, |menu, _, cx| {
            let folder = dirs::data_local_dir().unwrap_or_default().join("nr-record");
            // The DLL creates it on the first recording.
            let _ = std::fs::create_dir_all(&folder);
            menu.open_path(&folder, cx);
        });
        let tour = button("tour", IconName::Play, "preferences.tour_go", cx, |menu, _, cx| menu.start_onboarding(cx));
        let quit = button("quit", IconName::PowerOff, "tray.quit", cx, |menu, _, cx| {
            menu.state.update(cx, |state, _| state.quit = true)
        });
        let general = widgets::card(t!("preferences.general").into_owned())
            .child(widgets::line())
            .child(languages)
            .child(widgets::line())
            .child(self.setting(
                "autostart",
                "preferences.autostart",
                "preferences.autostart_help",
                autostart,
                |config, on| config.start_with_windows = on,
            ))
            // The tour belongs to the desktop window.
            .when(!self.over_game, |card| {
                let help = t!("preferences.tour_help").into_owned();
                card.child(widgets::line()).child(row("preferences.tour", help, tour.into_any_element()))
            })
            .child(widgets::line())
            .child(row(
                "preferences.recordings",
                t!("preferences.recordings_help").into_owned(),
                recordings.into_any_element(),
            ))
            // The tray has it too, but not every desktop has a tray.
            .when(!self.over_game, |card| {
                let help = t!("preferences.quit_help").into_owned();
                card.child(widgets::line()).child(row("preferences.quit", help, quit.into_any_element()))
            });

        let updates = widgets::card(t!("preferences.updates").into_owned())
            .child(widgets::line())
            .child(self.setting(
                "auto-update",
                "preferences.auto_update",
                "preferences.auto_update_help",
                auto_update,
                |config, on| config.auto_update = on,
            ))
            .child(widgets::line())
            .child(self.setting(
                "auto-update-app",
                "preferences.auto_update_app",
                "preferences.auto_update_app_help",
                auto_update_app,
                |config, on| config.auto_update_app = on,
            ))
            .when_some(app_update, |card, update| {
                let name = t!("preferences.new_version").into_owned();
                card.child(widgets::line()).child(widgets::setting_row(name, None, update))
            })
            .child(widgets::line())
            .child(widgets::setting_row(t!("preferences.version").into_owned(), None, widgets::caption(version)));

        let what = button("explain-reports", IconName::Eye, "preferences.reports_see", cx, |_, window, cx| {
            Self::explain_reports(window, cx)
        });
        let privacy = widgets::card(t!("preferences.privacy").into_owned())
            .child(widgets::line())
            .child(row(
                "preferences.send_errors",
                t!("preferences.send_errors_short").into_owned(),
                Self::reports_toggle(&self.state, cx).into_any_element(),
            ))
            .child(widgets::line())
            .child(row(
                "preferences.reports_what",
                t!("preferences.reports_what_help").into_owned(),
                what.into_any_element(),
            ));

        let news = button("news", IconName::FileText, "preferences.read", cx, |menu, window, cx| {
            menu.whats_new(false, window, cx)
        });
        let follow = widgets::plate("follow-x", false, 36., cx, |button| {
            let logo = gpui::Image::from_bytes(gpui::ImageFormat::Svg, include_bytes!("../../assets/x.svg").to_vec());
            button
                .child(gpui::img(std::sync::Arc::new(logo)).size(px(16.)).flex_none())
                .labelled(13., widgets::tr("preferences.follow"))
                .accessibility_label(widgets::tr("preferences.follow_x"))
                .on_click(|_, _, cx| cx.open_url("https://x.com/pendieg0"))
        });
        let bug = button("report-bug", IconName::Bug, "preferences.bug", cx, |_, _, cx| {
            cx.open_url("https://github.com/pendiego/anr-companion/issues/new")
        });
        let version = t!("preferences.this_version", version = selfupdate::VERSION).into_owned();
        let about_card = widgets::card(t!("preferences.about").into_owned())
            .child(widgets::line())
            .child(row("selfupdate.news", version, news.into_any_element()))
            .child(widgets::line())
            .child(row("preferences.news_x", "@pendieg0".into(), follow.into_any_element()))
            .child(widgets::line())
            .child(row("preferences.bug_help", t!("preferences.bug_where").into_owned(), bug.into_any_element()));

        let column = |cards: [super::controller::Row; 2]| div().flex().flex_col().gap(px(12.)).children(cards);
        let left = column([self.row("general", general), self.row("updates", updates)]);
        let right = column([self.row("privacy", privacy), self.row("about", about_card)]);
        let columns = div().flex_none().flex().gap(px(if wide { 16. } else { 12. }));
        let columns = if wide {
            columns.items_start().child(left.flex_1().min_w_0()).child(right.flex_1().min_w_0())
        } else {
            columns.flex_col().child(left).child(right)
        };
        div()
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(widgets::page_title(t!("preferences.title").into_owned(), about))
            .child(
                div().id("preferences-page").flex_1().min_h_0().overflow_y_scroll()
                    .track_scroll(&self.scroll).flex().flex_col().child(columns),
            )
    }
}
