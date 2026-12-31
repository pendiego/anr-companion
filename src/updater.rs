//! Keeps ANR up to date in every game that has it. Files change only while the game is closed.

use std::{
    collections::HashSet,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

use gpui::{App, AppContext as _, Entity};
use rust_i18n::t;

use crate::{
    game,
    install::{self, Error, Package, Release},
    state::{self, AppState},
};

/// The newest ANR release, as far as we know.
#[derive(Clone)]
pub enum Latest {
    Unknown,
    Checking,
    Ready(Arc<Release>),
    Offline,
}

/// The game being updated.
pub struct Updating {
    pub game: String,
    /// Download progress in permille; 1000 while the files are being replaced.
    pub progress: Arc<AtomicU32>,
}

/// Asks GitHub for the newest release.
pub fn check(state: &Entity<AppState>, cx: &mut App) {
    if matches!(state.read(cx).latest, Latest::Checking) {
        return;
    }
    state.update(cx, |state, cx| {
        // A known release stays on screen while we look again.
        if !matches!(state.latest, Latest::Ready(_)) {
            state.latest = Latest::Checking;
            cx.notify();
        }
    });
    let task = cx.background_spawn(async { Release::latest() });
    let state = state.clone();
    cx.spawn(async move |cx| {
        let result = task.await;
        state.update(cx, |state, cx| {
            match result {
                Ok(release) => {
                    state.latest = Latest::Ready(release.into());
                    state.update_failed.clear();
                }
                Err(error) => {
                    log::warn!("latest release: {error}");
                    if !matches!(state.latest, Latest::Ready(_)) {
                        state.latest = Latest::Offline;
                    }
                }
            }
            cx.notify();
        });
    })
    .detach();
}

/// Starts the next pending update, if the user lets them happen on their own. Nothing downloads during a game.
pub fn next(state: &Entity<AppState>, cx: &mut App) {
    let s = state.read(cx);
    if !s.config.auto_update || s.current.is_some() || s.updating.is_some() {
        return;
    }
    let pending = s.games.iter().map(|g| &g.id).find(|id| {
        s.outdated(id).is_some() && !s.running.contains(*id) && !s.update_failed.contains(*id)
    });
    if let Some(id) = pending.cloned() {
        start(state, id, cx);
    }
}

/// Updates one game to the newest release.
pub fn start(state: &Entity<AppState>, id: String, cx: &mut App) {
    let s = state.read(cx);
    let (Latest::Ready(release), None, Some(game)) = (&s.latest, &s.updating, s.game(&id)) else { return };
    let Some(package) = Package::of(game.kind) else { return };
    let (release, kind) = (release.clone(), game.kind);
    let (exe_dir, root) = (game.exe_dir.clone(), state::lower(&game.root));
    let version_of = |id: &str| s.config.games.get(id).and_then(|g| g.version.clone());
    let installed = version_of(&id);
    // Downloads still needed: the new one, and those of games on another version.
    let keep: HashSet<String> = s
        .games
        .iter()
        .filter(|g| g.id != id)
        .filter_map(|g| version_of(&g.id))
        .chain([release.tag.clone()])
        .collect();
    let progress = Arc::new(AtomicU32::new(0));

    state.update(cx, |state, cx| {
        state.updating = Some(Updating { game: id.clone(), progress: progress.clone() });
        state.update_failed.remove(&id);
        cx.notify();
    });
    let tag = release.tag.clone();
    let task = cx.background_spawn(async move {
        let _turn = install::turn();
        let folder = release.fetch(package, |p| progress.store((p * 999.) as u32, Ordering::Relaxed))?;
        // All this took a while: the game may have been opened or changed meanwhile.
        if game::install_kind(&exe_dir) != kind || game::processes().iter().any(|(_, exe)| state::lower(exe).starts_with(&root)) {
            return Err(Error::Busy);
        }
        progress.store(1000, Ordering::Relaxed);
        install::update(&folder, kind, &exe_dir, installed.as_deref())?;
        install::prune(&keep);
        Ok(())
    });

    // Repaint the progress while the work runs.
    let watched = state.clone();
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(Duration::from_millis(250)).await;
            let working = watched.update(cx, |state, cx| {
                cx.notify();
                state.updating.is_some()
            });
            if !working {
                break;
            }
        }
    })
    .detach();

    let state = state.clone();
    cx.spawn(async move |cx| {
        let result = task.await;
        state.update(cx, |state, cx| {
            state.updating = None;
            match result {
                Ok(()) => state.updated(&id, tag),
                Err(error) => {
                    // Tried again after the next check, or when the user asks.
                    state.update_failed.insert(id.clone());
                    log::warn!("updating {id}: {error}");
                    if !matches!(error, Error::Busy) {
                        let game = state.game(&id).map(|g| g.name.clone()).unwrap_or_default();
                        state.notices.push(t!("update.failed", game = game, error = error).into_owned());
                    }
                }
            }
            cx.notify();
        });
    })
    .detach();
}
