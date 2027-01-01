//! What runs and what it has loaded, from `/proc`. Wine maps every `.exe` and `.dll` from its file, so a Proton
//! game shows the same as a native one.

use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::{OsStr, OsString},
    fs,
    os::unix::ffi::{OsStrExt as _, OsStringExt as _},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use super::launchers::STEAM;
use crate::compat;

/// A live process's executable. For Wine, the `.exe` it runs instead of Wine itself.
pub fn exe_of(pid: u32) -> Option<PathBuf> {
    let exe = fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    if !exe.file_name()?.as_bytes().starts_with(b"wine") {
        return Some(exe);
    }
    // Reading `maps` holds a lock of the game, and this is asked every few seconds: once per process.
    static FOUND: Mutex<BTreeMap<u32, (u64, PathBuf)>> = Mutex::new(BTreeMap::new());
    let started = start_time(pid)?;
    let mut found = FOUND.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, exe)) = found.get(&pid).filter(|known| known.0 == started) {
        return Some(exe.clone());
    }
    let cmdline = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let name = windows_exe(&cmdline)?;
    let maps = fs::read(format!("/proc/{pid}/maps")).ok()?;
    let is_it = |path: &&[u8]| {
        let file = path.rsplit(|&b| b == b'/').next().unwrap_or_default();
        String::from_utf8_lossy(file).eq_ignore_ascii_case(&name)
    };
    let exe = here(flatpak_of(pid).as_deref(), mapped(&maps).find(is_it)?);
    found.insert(pid, (started, exe.clone()));
    Some(exe)
}

/// The file name of the first argument that names an `.exe`.
fn windows_exe(cmdline: &[u8]) -> Option<String> {
    cmdline.split(|&b| b == 0).find_map(|argument| {
        let argument = String::from_utf8_lossy(argument);
        let end = argument.to_ascii_lowercase().find(".exe")? + 4;
        Some(compat::file_name(&argument[..end]).to_owned())
    })
}

/// Field 22 of `stat`: with the pid, it names one process for good.
fn start_time(pid: u32) -> Option<u64> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The name before it may hold spaces and parentheses.
    stat.rsplit_once(')')?.1.split_ascii_whitespace().nth(19)?.parse().ok()
}

/// The files of a `maps` listing. A path is the sixth field, and may hold spaces.
fn mapped(maps: &[u8]) -> impl Iterator<Item = &[u8]> {
    maps.split(|&b| b == b'\n').filter_map(|line| {
        let mut rest = line;
        for _ in 0..5 {
            rest = rest[rest.iter().position(|&b| b == b' ')?..].trim_ascii_start();
        }
        rest.starts_with(b"/").then_some(rest)
    })
}

/// The Flatpak a process runs in: every sandbox has this file.
fn flatpak_of(pid: u32) -> Option<String> {
    let info = fs::read_to_string(format!("/proc/{pid}/root/.flatpak-info")).ok()?;
    info.lines().find_map(|line| line.strip_prefix("name=")).map(str::to_owned)
}

/// Where a file of a Flatpak is for everybody else: it has its own `/var`, and may have its own home folder.
pub fn outside(app: &str, home: &Path, path: &Path) -> PathBuf {
    let own = home.join(".var/app").join(app);
    // Where `/home` is a link to `/var/home`, both names show up.
    let resolved = fs::canonicalize(home).unwrap_or_else(|_| home.to_owned());
    let inside = [Path::new("/var"), home, &resolved].into_iter();
    let mut found = inside.filter_map(|folder| Some(own.join(path.strip_prefix(folder).ok()?)));
    found.find(|path| path.exists()).unwrap_or_else(|| path.to_owned())
}

/// A path a process uses, outside the sandbox it may be in.
fn here(app: Option<&str>, path: &[u8]) -> PathBuf {
    let path = Path::new(OsStr::from_bytes(path));
    let app = match app {
        Some(app) => app,
        None if path.exists() => return path.to_owned(),
        None => STEAM,
    };
    dirs::home_dir().map_or_else(|| path.to_owned(), |home| outside(app, &home, path))
}

/// Full paths of the programs and libraries a process has loaded. Empty when the system does not let us look.
pub fn modules(pid: u32) -> Vec<String> {
    let maps = fs::read(format!("/proc/{pid}/maps")).unwrap_or_default();
    let code = |path: &&[u8]| {
        let name = String::from_utf8_lossy(path).to_ascii_lowercase();
        [".dll", ".exe", ".so"].iter().any(|end| name.ends_with(end))
    };
    let unique: BTreeSet<&[u8]> = mapped(&maps).filter(code).collect();
    let app = flatpak_of(pid);
    unique.into_iter().map(|path| here(app.as_deref(), path).to_string_lossy().into_owned()).collect()
}

fn pids() -> impl Iterator<Item = u32> {
    let entries = fs::read_dir("/proc").into_iter().flatten().flatten();
    entries.filter_map(|entry| entry.file_name().to_str()?.parse().ok())
}

/// Every process and its executable.
pub fn processes() -> Vec<(u32, PathBuf)> {
    pids().filter_map(|pid| Some((pid, exe_of(pid)?))).collect()
}

/// The Wine prefix a process was told to use.
pub fn wine_prefix(pid: u32) -> Option<PathBuf> {
    Some(here(flatpak_of(pid).as_deref(), variable(pid, "WINEPREFIX")?.as_bytes()))
}

/// Why the overlay cannot show over a process, as a locale key. Gamescope has an X server of its own, and a Wayland
/// window is on none.
pub fn hidden(pid: u32, modules: &[String]) -> Option<&'static str> {
    const GAMESCOPE: &str = "GAMESCOPE_WAYLAND_DISPLAY";
    if variable(pid, GAMESCOPE).is_some_and(|theirs| std::env::var_os(GAMESCOPE) != Some(theirs)) {
        return Some("game.overlay_gamescope");
    }
    modules.iter().any(|path| path.ends_with("/winewayland.so")).then_some("game.overlay_wayland")
}

/// Whether a Wine server is up for this prefix.
pub fn wineserver_runs(prefix: &Path) -> bool {
    let Ok(prefix) = fs::canonicalize(prefix) else { return false };
    pids()
        .filter(|pid| fs::read_link(format!("/proc/{pid}/exe")).is_ok_and(|exe| exe.ends_with("wineserver")))
        // Without the variable, Wine uses this one.
        .filter_map(|pid| wine_prefix(pid).or_else(|| Some(dirs::home_dir()?.join(".wine"))))
        .any(|used| fs::canonicalize(used).is_ok_and(|used| used == prefix))
}

/// One variable of a process's environment.
pub fn variable(pid: u32, name: &str) -> Option<OsString> {
    let environment = fs::read(format!("/proc/{pid}/environ")).ok()?;
    environment.split(|&b| b == 0).find_map(|entry| {
        let value = entry.strip_prefix(name.as_bytes())?.strip_prefix(b"=")?;
        Some(OsString::from_vec(value.to_vec()))
    })
}

pub fn environment_readable(pid: u32) -> bool {
    fs::read(format!("/proc/{pid}/environ")).is_ok()
}
