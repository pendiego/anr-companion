//! The install and uninstall dialogs.

use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

use gpui::{
    AppContext as _, Context, Entity, FontWeight, InteractiveElement as _, IntoElement, ParentElement, Render, SharedString,
    Styled, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    Disableable as _, WindowExt as _,
    checkbox::Checkbox,
    notification::Notification,
};
use gpui_kit_assets::IconName;
use rust_i18n::t;

use super::{
    Menu,
    material::{self, Scene},
    widgets,
};
use crate::{
    install::{self, Error, Package, Release},
    state::AppState,
    theme,
};

enum Status {
    Idle,
    Working,
    Failed(SharedString),
}

pub struct Form {
    state: Entity<AppState>,
    scene: Scene,
    title: SharedString,
    game: String,
    uninstall: bool,
    package: Package,
    /// The only package offered: there is an OptiScaler here that is not ours.
    addon: bool,
    exe_dir: PathBuf,
    anti_cheat: bool,
    acknowledged: bool,
    status: Status,
    /// Download progress in permille; 1000 once the script runs.
    progress: Arc<AtomicU32>,
}

impl Form {
    fn new(
        state: Entity<AppState>,
        scene: Scene,
        title: SharedString,
        game: String,
        uninstall: bool,
        cx: &mut Context<Self>,
    ) -> Option<Self> {
        let found = state.read(cx).game(&game)?;
        let (kind, exe_dir, anti_cheat) = (found.kind, found.exe_dir.clone(), found.anti_cheat);
        // An OptiScaler.ini without ANR's record is somebody else's setup: only add to it.
        let addon = !uninstall && exe_dir.join("OptiScaler.ini").is_file();
        let fresh = if addon { Package::OptiScalerAddon } else { Package::Standalone };
        let package = Package::of(kind).unwrap_or(fresh);
        Some(Form {
            state,
            scene,
            title,
            game,
            uninstall,
            package,
            addon,
            exe_dir,
            anti_cheat,
            acknowledged: false,
            status: Status::Idle,
            progress: Arc::default(),
        })
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.status = Status::Working;
        self.progress.store(0, Ordering::Relaxed);
        cx.notify();
        let (package, exe_dir, uninstall, progress) =
            (self.package, self.exe_dir.clone(), self.uninstall, self.progress.clone());
        let task = cx.background_spawn(async move {
            let _turn = install::turn();
            let release = Release::of(package)?;
            let folder = release.fetch(package, |p| progress.store((p * 999.) as u32, Ordering::Relaxed))?;
            progress.store(1000, Ordering::Relaxed);
            let script = if uninstall { "uninstall.ps1" } else { "install.ps1" };
            install::run_script(&folder, script, &exe_dir)?;
            Ok::<_, Error>(release.tag)
        });
        // Repaint the progress while the work runs.
        cx.spawn(async move |form, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(200)).await;
                let working = form.update(cx, |form, cx| {
                    cx.notify();
                    matches!(form.status, Status::Working)
                });
                if !matches!(working, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
        cx.spawn_in(window, async move |form, cx| {
            let result = task.await;
            let _ = form.update_in(cx, |form, window, cx| match result {
                Ok(version) => {
                    let (id, uninstall) = (form.game.clone(), form.uninstall);
                    form.state.update(cx, |state, cx| {
                        if uninstall {
                            state.uninstalled(&id);
                        } else {
                            state.installed(&id, version);
                        }
                        cx.notify();
                    });
                    form.status = Status::Idle;
                    window.close_dialog(cx);
                    let done = if uninstall { "uninstall.done" } else { "install.done" };
                    window.push_notification(Notification::success(t!(done).into_owned()), cx);
                }
                Err(error) => {
                    form.status = Status::Failed(error.to_string().into());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn choice(
        &self,
        package: Package,
        chosen: bool,
        name: &str,
        help: Option<&str>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        // The version and the graphics card can lead to the same package: the id tells the two cards apart.
        widgets::ghost((if help.is_some() { "package" } else { "version" }, package as usize), chosen, cx)
            .flex_1()
            .min_w_0()
            .h(px(if help.is_some() { 80. } else { 40. }))
            .rounded(px(if help.is_some() { 18. } else { 20. }))
            .border_1()
            .border_color(if chosen { theme::TEXT } else { theme::PANEL_BORDER })
            .accessibility_label(t!(name).into_owned())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(4.))
                    .w_full()
                    .px(px(8.))
                    .whitespace_normal()
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .items_center()
                            .when(chosen, |d| d.child(IconName::Check))
                            .child(t!(name).into_owned()),
                    )
                    .when_some(help, |d, help| d.child(widgets::caption(t!(help).into_owned()))),
            )
            .on_click(cx.listener(move |form, _, _, cx| {
                form.package = package;
                cx.notify();
            }))
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let working = matches!(self.status, Status::Working);
        let blocked = working || (!self.uninstall && self.anti_cheat && !self.acknowledged);
        let progress = self.progress.load(Ordering::Relaxed);

        let mut form = div()
            .id("install-form")
            .relative()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(20.))
            .font_family(theme::FONT)
            .child(material::pane("dialog", &self.scene, 28., material::PANEL, 1.))
            .child(div().relative().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).child(self.title.clone()));
        if self.uninstall {
            form = form.child(t!("uninstall.body").into_owned());
        } else {
            // ANR 1.0 has no standalone package: every graphics card gets it through OptiScaler.
            let beta = self.package.is_beta();
            let current = if self.addon { Package::OptiScalerAddon } else { Package::Standalone };
            let previous = if self.addon { Package::BetaAddon } else { Package::BetaFull };
            let newest = if beta { current } else { self.package };
            form = form.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(widgets::heading(t!("install.version").into_owned()))
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(self.choice(newest, !beta, "install.v2", None, cx))
                            .child(self.choice(previous, beta, "install.v1", None, cx)),
                    )
                    .child(widgets::caption(t!(if beta { "install.v1_help" } else { "install.v2_help" }).into_owned())),
            );
            let package = self.package;
            if self.addon {
                let only = if beta { previous } else { current };
                let card = self.choice(only, true, "install.addon", Some("install.addon_help"), cx);
                form = form.child(div().flex().child(card));
            } else if !beta {
                let nvidia = package == Package::Standalone;
                let amd = package == Package::OptiScalerFull;
                form = form.child(widgets::heading(t!("install.gpu").into_owned())).child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(self.choice(Package::Standalone, nvidia, "install.nvidia", Some("install.nvidia_help"), cx))
                        .child(self.choice(Package::OptiScalerFull, amd, "install.amd", Some("install.amd_help"), cx)),
                );
            }
            form = form.child(
                widgets::card().gap(px(4.)).child(widgets::caption(t!("install.folder").into_owned())).child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .child(div().min_w_0().truncate().child(self.exe_dir.display().to_string()))
                        .child(
                            widgets::plate("change-folder", false, 36., cx, |button| button
                                .disabled(working)
                                .label(t!("install.change").into_owned())
                                .on_click(cx.listener(|_, _, _, cx| {
                                    let paths = cx.prompt_for_paths(gpui::PathPromptOptions {
                                        files: false,
                                        directories: true,
                                        multiple: false,
                                        prompt: None,
                                    });
                                    cx.spawn(async move |form, cx| {
                                        let Ok(Ok(Some(paths))) = paths.await else { return };
                                        let Some(path) = paths.into_iter().next() else { return };
                                        let _ = form.update(cx, |form, cx| {
                                            form.state.update(cx, |state, cx| {
                                                state.set_exe_dir(&form.game, path.clone());
                                                cx.notify();
                                            });
                                            form.exe_dir = path;
                                            cx.notify();
                                        });
                                    })
                                    .detach();
                                }))),
                        ),
                ),
            );
            form = form.child(widgets::caption(t!("install.offline").into_owned()));
            if self.anti_cheat {
                form = form.child(
                    Checkbox::new("anticheat")
                        .checked(self.acknowledged)
                        .label(t!("install.anticheat").into_owned())
                        .on_click(cx.listener(|form, on: &bool, _, cx| {
                            form.acknowledged = *on;
                            cx.notify();
                        })),
                );
            }
        }
        if let Status::Failed(error) = &self.status {
            form = form.child(div().text_color(theme::ERROR).child(error.clone()));
        }
        let go = if !working {
            if self.uninstall { t!("uninstall.go") } else { t!("install.go") }.into_owned()
        } else if progress < 1000 {
            t!("install.downloading", percent = progress / 10).into_owned()
        } else if self.uninstall {
            t!("uninstall.running").into_owned()
        } else {
            t!("install.running").into_owned()
        };
        form.child(
            div()
                .flex()
                .justify_end()
                .gap(px(8.))
                .child(
                    widgets::plate("cancel", false, 40., cx, |button| {
                        button
                            .disabled(working)
                            .label(t!("install.cancel").into_owned())
                            .on_click(|_, window, cx| window.close_dialog(cx))
                    }),
                )
                .child(
                    widgets::plate("go", true, 40., cx, |button| {
                        button
                            .disabled(blocked)
                            .label(go)
                            .on_click(cx.listener(|form, _, window, cx| form.start(window, cx)))
                    })
                    .dim(blocked),
                ),
        )
    }
}

impl Menu {
    pub fn open_install(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.open_form(id, false, window, cx);
    }

    pub(super) fn open_uninstall(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.open_form(id, true, window, cx);
    }

    fn open_form(&mut self, id: String, uninstall: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.state.read(cx).game(&id).map(|g| g.name.clone()) else { return };
        let title =
            if uninstall { t!("uninstall.title", game = name) } else { t!("install.title", game = name) }.into_owned();
        let (state, scene) = (self.state.clone(), self.scene.clone());
        let heading = title.clone();
        let form = cx.new(|cx| Form::new(state, scene, heading.into(), id, uninstall, cx).expect("game checked above"));
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .w(px(520.))
                .centered()
                // The form paints its own glass.
                .p(px(0.))
                .border_0()
                .bg(gpui::transparent_black())
                .shadow(Vec::new())
                // Closing mid-install would hide the result.
                .close_button(false)
                .overlay_closable(false)
                .child(form.clone())
        });
    }
}
