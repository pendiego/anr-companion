//! The Wine prefix of a game on Linux. Proton only loads ANR's library from the game's folder when the prefix, or the
//! launch options, say to prefer it over Wine's own.

use std::{
    io,
    path::{Path, PathBuf},
};

use crate::{game::Game, ini::IniFile};

/// As `user.reg` spells it.
const OVERRIDES: &str = r"Software\\Wine\\DllOverrides";

fn registry(prefix: &Path) -> PathBuf {
    prefix.join("user.reg")
}

/// Where a game's Windows lives: Steam keeps it next to the library, other launchers say it in their settings, and a
/// running game shows it.
pub fn prefix(game: &Game, known: Option<&Path>) -> Option<PathBuf> {
    let steam = game.id.strip_prefix("steam:").and_then(|id| {
        // `<library>/steamapps/common/<game>`
        Some(game.root.ancestors().nth(2)?.join("compatdata").join(id).join("pfx"))
    });
    // Proton's is one folder further in.
    let told = game.prefix.iter().flat_map(|prefix| [prefix.join("pfx"), prefix.clone()]);
    steam.into_iter().chain(told).chain(known.map(Path::to_owned)).find(|p| registry(p).is_file())
}

/// Whether the prefix already prefers the game's own `dll`.
fn native_first(file: &IniFile, key: &str) -> bool {
    file.get(Some(OVERRIDES), key).is_some_and(|value| value.trim_start_matches('"').starts_with('n'))
}

/// Makes the prefix load the game's own `dll` (no `.dll`). True when it had to write. Fails without a `user.reg`.
pub fn allow(prefix: &Path, dll: &str) -> io::Result<bool> {
    let (path, key) = (registry(prefix), format!("\"{dll}\""));
    if native_first(&IniFile::load(&path)?, &key) {
        return Ok(false);
    }
    IniFile::update(&path, &[(Some(OVERRIDES), &key, "\"native,builtin\"")])?;
    Ok(true)
}

pub fn disallow(prefix: &Path, dll: &str) -> io::Result<()> {
    IniFile::remove(&registry(prefix), Some(OVERRIDES), &format!("\"{dll}\""))
}

/// Whether the prefix is in use: Wine rewrites `user.reg` when it closes, so writing before that is lost.
pub fn busy(prefix: &Path) -> bool {
    #[cfg(target_os = "linux")]
    return crate::platform::wineserver_runs(prefix);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = prefix;
        false
    }
}

/// Whether `WINEDLLOVERRIDES` (`a,b=n,b;c=b`) says anything about `dll`.
pub fn named(overrides: &str, dll: &str) -> bool {
    overrides
        .split(';')
        .filter_map(|entry| entry.split_once('='))
        .flat_map(|(names, _)| names.split(','))
        .any(|name| name.trim().trim_end_matches(".dll").eq_ignore_ascii_case(dll))
}

/// Whether the running process was told to take `dll` from the game's folder. True when nothing can tell, so a
/// name is not blamed for what may be another thing.
pub fn in_force(pid: u32, prefix: Option<&Path>, dll: &str) -> bool {
    #[cfg(target_os = "linux")]
    {
        use crate::platform;
        if !platform::environment_readable(pid) {
            return true;
        }
        let set = platform::variable(pid, "WINEDLLOVERRIDES");
        set.is_some_and(|set| named(&set.to_string_lossy(), dll))
            || prefix.is_some_and(|prefix| {
                IniFile::load(&registry(prefix)).is_ok_and(|file| native_first(&file, &format!("\"{dll}\"")))
            })
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (pid, prefix, dll);
        true
    }
}
