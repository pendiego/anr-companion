//! Keeps the app itself up to date from its GitHub releases. The new file takes over on the next start.

use std::{fs, io, path::Path, sync::Arc};

use gpui::{App, AppContext as _, Entity};
use rust_i18n::t;

use crate::{
    install::{Error, Release},
    platform,
    state::AppState,
};

const RELEASES: &str = "https://github.com/pendiego/anr-companion/releases";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Default)]
pub enum SelfUpdate {
    /// Nothing newer that we know of.
    #[default]
    Current,
    Available(Arc<Release>),
    Downloading,
    /// The new `.exe` is in place; this process is still the old one.
    Installed(String),
}

/// What changed in this version. The release on GitHub has the same in English.
pub fn notes(locale: &str) -> &'static str {
    match locale {
        "pt-BR" => include_str!(concat!("../docs/releases/v", env!("CARGO_PKG_VERSION"), ".pt-BR.md")),
        "de" => include_str!(env!("GERMAN_NOTES")),
        _ => include_str!(concat!("../docs/releases/v", env!("CARGO_PKG_VERSION"), ".md")),
    }
}

/// Whether the release `tag` (`v1.2.3`) is above version `than`. Anything else is not.
pub fn newer(tag: &str, than: &str) -> bool {
    let parse = |v: &str| v.split('.').map(|n| n.parse().ok()).collect::<Option<Vec<u32>>>();
    matches!((tag.strip_prefix('v').and_then(parse), parse(than)), (Some(new), Some(old)) if new > old)
}

/// Puts `new` where `exe` is. Windows lets a running program be renamed, not overwritten.
pub fn swap(exe: &Path, new: &Path) -> io::Result<()> {
    // A download cannot be run until it gets the old file's permissions.
    #[cfg(unix)]
    fs::set_permissions(new, fs::metadata(exe)?.permissions())?;
    let old = exe.with_extension("old");
    fs::rename(exe, &old)?;
    fs::rename(new, exe).inspect_err(|_| {
        let _ = fs::rename(&old, exe);
    })
}

/// Deletes what the last update left behind.
pub fn clean() {
    if let Ok(exe) = platform::app_file() {
        let _ = fs::remove_file(exe.with_extension("old"));
    }
}

/// Asks GitHub whether a newer app was released.
pub fn check(state: &Entity<AppState>, cx: &mut App) {
    let task = cx.background_spawn(async { Release::newest(RELEASES) });
    let state = state.clone();
    cx.spawn(async move |cx| {
        match task.await {
            Ok(release) if newer(&release.tag, VERSION) => state.update(cx, |state, cx| {
                if matches!(state.app_update, SelfUpdate::Current | SelfUpdate::Available(_)) {
                    state.app_update = SelfUpdate::Available(release.into());
                    cx.notify();
                }
            }),
            Ok(_) => {}
            Err(error) => log::warn!("latest app release: {error}"),
        }
    })
    .detach();
}

/// Installs a pending app update, if the user lets that happen on its own. Nothing downloads during a game.
pub fn next(state: &Entity<AppState>, cx: &mut App) {
    let s = state.read(cx);
    // A packaged app is replaced by its package's tool.
    if s.config.auto_update_app && s.current.is_none() && platform::asset().is_some() {
        start(state, cx);
    }
}

pub fn start(state: &Entity<AppState>, cx: &mut App) {
    let SelfUpdate::Available(release) = state.read(cx).app_update.clone() else { return };
    let Some(asset) = platform::asset() else {
        cx.open_url(&format!("{RELEASES}/latest"));
        return;
    };
    state.update(cx, |state, cx| {
        state.app_update = SelfUpdate::Downloading;
        cx.notify();
    });
    let task = cx.background_spawn(async move {
        let exe = platform::app_file()?;
        // Next to the app: a rename only works within one drive.
        let new = exe.with_extension("new");
        release.fetch_file(asset, &new)?;
        swap(&exe, &new)?;
        Ok::<_, Error>(release.tag.clone())
    });
    let state = state.clone();
    cx.spawn(async move |cx| {
        let result = task.await;
        state.update(cx, |state, cx| {
            state.app_update = match result {
                Ok(tag) => SelfUpdate::Installed(tag),
                // Found again by the next check.
                Err(error) => {
                    log::error!("updating the app: {error}");
                    state.notices.push(t!("selfupdate.failed", error = error).into_owned());
                    SelfUpdate::Current
                }
            };
            cx.notify();
        });
    })
    .detach();
}
