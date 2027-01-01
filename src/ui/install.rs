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
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement, Render, SharedString,
    Styled, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{Disableable as _, WindowExt as _, checkbox::Checkbox};
use gpui_kit_assets::IconName;
use rust_i18n::t;

use super::{
    Menu,
    material::Liquid,
    widgets::{self, Labelled as _},
};
use crate::{
    game::{self, InstallKind},
    install::{self, Error, Package, Plan},
    state::AppState,
};

enum Status {
    Idle,
    Working,
    Failed(SharedString),
}

pub struct Form {
    state: Entity<AppState>,
    title: SharedString,
    game: String,
    uninstall: bool,
    /// ANR 1.0 rather than the newest.
    beta: bool,
    versions: Liquid,
    exe_dir: PathBuf,
    acknowledged: bool,
    /// The folder picker did not open.
    no_picker: bool,
    status: Status,
    /// Download progress in permille; 1000 once the script runs.
    progress: Arc<AtomicU32>,
}

impl Form {
    fn new(
        state: Entity<AppState>,
        title: SharedString,
        game: String,
        uninstall: bool,
        cx: &mut Context<Self>,
    ) -> Option<Self> {
        let found = state.read(cx).game(&game)?;
        let exe_dir = found.exe_dir.clone();
        Some(Form {
            state,
            title,
            game,
            uninstall,
            beta: false,
            versions: Liquid::default(),
            exe_dir,
            acknowledged: false,
            no_picker: false,
            status: Status::Idle,
            progress: Arc::default(),
        })
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let Some(game) = state.game(&self.game) else { return };
        let working = matches!(self.status, Status::Working);
        if super::detection::blocked(game.needs_confirmation(), self.uninstall, self.acknowledged, working) {
            return;
        }
        let mut remove: Vec<PathBuf> = game.strays().cloned().collect();
        let install = if self.uninstall {
            if game.kind != InstallKind::None {
                remove.insert(0, self.exe_dir.clone());
            }
            None
        } else {
            // With every name taken, the script keeps a copy of the file it replaces.
            let full = if self.beta { Package::BetaFull } else { Package::OptiScalerFull };
            Some(state.package(game, self.beta).unwrap_or((full, None)))
        };
        let (plan, exe_dir, root) = (Plan { install, remove }, self.exe_dir.clone(), game.root.clone());
        self.status = Status::Working;
        self.progress.store(0, Ordering::Relaxed);
        cx.notify();
        let progress = self.progress.clone();
        let task = cx.background_spawn(async move {
            let _turn = install::turn();
            plan.carry_out(&exe_dir, &root, &progress)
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
                        match version {
                            Some(version) => state.installed(&id, version),
                            None => state.uninstalled(&id),
                        }
                        let done = if uninstall { "uninstall.done" } else { "install.done" };
                        state.done = Some(t!(done).into_owned());
                        cx.notify();
                    });
                    form.status = Status::Idle;
                    window.close_dialog(cx);
                }
                Err(error) => {
                    if !matches!(error, Error::Busy) {
                        log::error!("{}: {error}", if form.uninstall { "uninstall" } else { "install" });
                    }
                    form.status = Status::Failed(error.to_string().into());
                    // It may have stopped halfway.
                    let id = form.game.clone();
                    form.state.update(cx, |state, cx| {
                        state.refresh_game(&id);
                        cx.notify();
                    });
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let working = matches!(self.status, Status::Working);
        let failed = matches!(self.status, Status::Failed(_));
        let state = self.state.read(cx);
        let found = state.game(&self.game);
        let required = found.is_some_and(|found| found.needs_confirmation());
        let blocked = found.is_none()
            || super::detection::blocked(required, self.uninstall, self.acknowledged, working);
        let progress = self.progress.load(Ordering::Relaxed);

        let mut form = widgets::dialog(self.title.clone());
        if self.uninstall {
            form = form.child(widgets::caption(t!("uninstall.body").into_owned()));
        } else {
            let compat = state.compat(&self.game);
            let (_, key) = super::detection::technical(compat);
            form = form.child(widgets::hint(t!(key).into_owned()));
            if compat == crate::compat::Compat::Never {
                form = form.child(widgets::alert(t!("compat.forced").into_owned()));
            }
            let advice = found.map(|g| super::detection::advice(g, required)).unwrap_or_default();
            let options = [(false, t!("install.v2").into_owned().into()), (true, t!("install.v1").into_owned().into())];
            let this = cx.entity().downgrade();
            let pick = move |beta, _: &mut Window, cx: &mut App| {
                let _ = this.update(cx, |form, cx| {
                    // Under way, there is no other choice.
                    if !matches!(form.status, Status::Working) {
                        form.beta = beta;
                        cx.notify();
                    }
                });
            };
            let what = t!(if self.beta { "install.v1_help" } else { "install.v2_help" });
            let how = t!(if game::other_optiscaler(&self.exe_dir) { "install.addon" } else { "install.how" });
            let change = widgets::plate("change-folder", false, 32., cx, |button| {
                button.disabled(working).labelled(13., t!("install.change").into_owned()).on_click(cx.listener(
                    |_, _, _, cx| {
                        let changed = |form: &mut Form, path: Option<PathBuf>, cx: &mut Context<Form>| {
                            form.no_picker = path.is_none();
                            cx.notify();
                            let Some(path) = path else { return };
                            form.state.update(cx, |state, cx| {
                                state.set_exe_dir(&form.game, path.clone());
                                cx.notify();
                            });
                            form.exe_dir = path;
                        };
                        super::pick(false, changed, cx);
                    },
                ))
            });
            form = form
                .child(widgets::segmented(
                    "version", widgets::tr("install.version"), &options, Some(self.beta), true, pick,
                    &self.versions, cx,
                ))
                .child(widgets::caption(format!("{what} {how}")))
                .child(
                    widgets::surface(16.)
                        .p(px(11.))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(widgets::label(t!("install.folder").into_owned()))
                                .child(widgets::hint(self.exe_dir.display().to_string()).truncate()),
                        )
                        .child(change.dim(working)),
                );
            if !required {
                form = form.child(widgets::hint(format!("{} · {advice}", t!("risk.title"))));
            } else {
                form = form.child(
                    Checkbox::new("anticheat")
                        .checked(self.acknowledged)
                        .disabled(working)
                        .label(advice)
                        .on_click(cx.listener(|form, on: &bool, _, cx| {
                            form.acknowledged = *on;
                            cx.notify();
                        })),
                );
            }
        }
        if self.no_picker {
            form = form.child(widgets::alert(t!("error.no_picker").into_owned()));
        }
        if let Status::Failed(error) = &self.status {
            form = form.child(widgets::alert(error.clone()));
        }
        if working {
            form = form.child(widgets::progress(progress as f32 / 1000.));
        }
        let go = if !working {
            let go = if self.uninstall { "uninstall.go" } else { "install.go" };
            t!(if failed { "install.again" } else { go }).into_owned()
        } else if progress < 1000 {
            t!("install.downloading", percent = progress / 10).into_owned()
        } else if self.uninstall {
            t!("uninstall.running").into_owned()
        } else {
            t!("install.running").into_owned()
        };
        let uninstall = self.uninstall && !working;
        form.id("install-form").child(
            widgets::buttons()
                .child(
                    widgets::plate("cancel", false, 42., cx, |button| {
                        button
                            .min_w(px(140.))
                            .disabled(working)
                            .labelled(14., t!("install.cancel").into_owned())
                            .on_click(|_, window, cx| window.close_dialog(cx))
                    })
                    .dim(working),
                )
                .child(
                    widgets::plate("go", true, 42., cx, |button| {
                        button
                            .min_w(px(180.))
                            .disabled(blocked)
                            .when(uninstall, |b| b.icon(IconName::Trash))
                            .labelled(14., go)
                            .on_click(cx.listener(|form, _, window, cx| form.start(window, cx)))
                    })
                    // While it works the label is what matters.
                    .dim(blocked && !working),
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
        let state = self.state.clone();
        let form = cx.new(|cx| Form::new(state, title.into(), id, uninstall, cx).expect("game checked above"));
        show(form, window, cx);
    }
}

/// Opens a dialog for a form that is a [`widgets::dialog`].
pub(super) fn show(form: Entity<impl Render>, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .w(px(480.))
            .centered()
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
