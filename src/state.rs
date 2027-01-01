//! What every window shows. All writes to disk go through here.

use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
    time::Instant,
};

use rust_i18n::t;

use crate::{
    compat::{self, Compat},
    config::{Config, ManualGame},
    covers,
    game::{self, Field, Game, InstallKind},
    gpu::{self, Card, Reading},
    hotkeys::{self, Action},
    ini,
    install::{Package, Plan},
    pad::PadKind,
    report,
    selfupdate::SelfUpdate,
    steam,
    telemetry::{self, Metrics, Monitor},
    updater::{Latest, Updating},
    wine,
};

/// Whether a running game took in the library ANR comes through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Loaded {
    Yes,
    No,
    /// Windows does not let anyone look: an anti-cheat guards the game.
    Hidden,
    /// It did not, and Wine was never told to let it.
    Blocked,
}

pub struct AppState {
    pub config: Config,
    config_path: PathBuf,
    pub games: Vec<Game>,
    /// The launchers' libraries were read: an empty list is really empty.
    pub searched: bool,
    /// Ids of games with a process alive.
    pub running: HashSet<String>,
    /// Id and pid of the running game that has ANR.
    pub current: Option<(String, u32)>,
    /// The current game's window is in front.
    pub focused: bool,
    pub metrics: Metrics,
    /// Whether the current game is using DirectX 12 or Vulkan, once known.
    api_now: Option<bool>,
    /// The same for ANR's library.
    loaded: Option<Loaded>,
    /// Why the overlay cannot show over the current game, as a locale key.
    pub hidden: Option<&'static str>,
    monitor: Option<Monitor>,
    pub card: Option<Card>,
    /// What the card's driver said last.
    pub driver: Reading,
    /// Games whose settings changed while they were running.
    pub restart_needed: HashSet<String>,
    /// The shortcuts page is waiting for a key: global hotkeys must let it through.
    pub capturing: bool,
    /// A key for the game, once it has the keyboard back.
    pub press: Option<String>,
    /// Asks the menu over the game to close itself, with its animation.
    pub dismiss_menu: bool,
    /// The controller last used, until the mouse or the keyboard is.
    pub pad: Option<PadKind>,
    pub hotkey_failed: HashSet<Action>,
    pub latest: Latest,
    pub app_update: SelfUpdate,
    /// The user asked to start the new app.
    pub restart: bool,
    /// The user asked to leave.
    pub quit: bool,
    pub updating: Option<Updating>,
    /// Games whose last update did not work; they wait for the next check.
    pub update_failed: HashSet<String>,
    /// Errors waiting to be shown.
    pub notices: Vec<String>,
    /// Good news waiting to be shown.
    pub done: Option<String>,
    /// Games whose Wine prefix was seen to since they last ran.
    allowed: HashSet<String>,
}

/// What to do about a reason of [`AppState::silence`], short enough for the overlay. A locale key.
pub fn advice(why: &str) -> &'static str {
    match why {
        "warning.override" => "hud.reopen",
        "warning.refused" => "hud.close",
        "warning.no_way" | "warning.anti_cheat" => "hud.never",
        _ => "hud.inactive_help",
    }
}

/// Windows paths ignore case.
pub fn lower(path: &Path) -> PathBuf {
    path.as_os_str().to_ascii_lowercase().into()
}

/// The message for a failed write, naming the file.
pub fn save_error(path: &Path, error: &io::Error) -> String {
    if error.kind() == io::ErrorKind::PermissionDenied {
        // Linux has no "run as administrator".
        let advice = if cfg!(windows) { t!("error.permission") } else { t!("error.permission_linux") };
        format!("{advice}\n{}", path.display())
    } else {
        t!("error.save", path = path.display(), error = error).into_owned()
    }
}

impl AppState {
    pub fn new(config_path: PathBuf) -> AppState {
        let (config, invalid) = Config::load(&config_path);
        rust_i18n::set_locale(config.language.locale());
        gpui_component::set_locale(config.language.locale());
        report::set_enabled(config.send_errors);
        AppState {
            config,
            config_path,
            games: Vec::new(),
            searched: false,
            running: HashSet::new(),
            current: None,
            focused: false,
            metrics: Metrics::default(),
            api_now: None,
            loaded: None,
            hidden: None,
            monitor: None,
            card: None,
            driver: Reading::default(),
            restart_needed: HashSet::new(),
            capturing: false,
            press: None,
            dismiss_menu: false,
            pad: None,
            hotkey_failed: HashSet::new(),
            latest: Latest::Unknown,
            app_update: SelfUpdate::default(),
            restart: false,
            quit: false,
            updating: None,
            update_failed: HashSet::new(),
            notices: invalid.then(|| t!("error.config").into_owned()).into_iter().collect(),
            done: None,
            allowed: HashSet::new(),
        }
    }

    /// Whether it was saved. A failure is also a notice.
    pub fn save_config(&mut self) -> bool {
        let saved = self.config.save(&self.config_path);
        if let Err(error) = &saved {
            self.notices.push(save_error(&self.config_path, error));
        }
        saved.is_ok()
    }

    pub fn set_send_errors(&mut self, on: bool) {
        self.config.send_errors = on;
        report::set_enabled(on);
        self.save_config();
    }

    pub fn game(&self, id: &str) -> Option<&Game> {
        self.games.iter().find(|g| g.id == id)
    }

    /// The game the tray menu names, and whether ANR is at work in it. One without ANR is running, never `current`.
    pub fn tray_game(&self) -> Option<(&Game, bool)> {
        if let Some((id, _)) = &self.current {
            // The same test as in the panel over the game (ui/quick.rs).
            let active = self.metrics.has_data() && self.metrics.warning.is_none();
            return Some((self.game(id)?, active));
        }
        self.games.iter().find(|game| self.running.contains(&game.id)).map(|game| (game, false))
    }

    pub fn hud_enabled(&self, id: &str) -> bool {
        self.config.games.get(id).is_none_or(|g| g.hud_enabled)
    }

    /// Arguments for [`game::discover`].
    pub fn manual_games(&self) -> Vec<(String, PathBuf, Option<PathBuf>)> {
        self.config.manual_games.iter().map(|g| (g.name.clone(), g.root.clone(), g.exe_dir.clone())).collect()
    }

    pub fn set_games(&mut self, games: Vec<Game>) {
        self.games = games;
        self.searched = true;
        for game in &mut self.games {
            let known = self.config.games.get(&game.id).and_then(|g| g.exe_dir.clone());
            if let Some(dir) = known.filter(|d| d.is_dir()) {
                game.run_from(dir);
            }
        }
        let ids: Vec<String> = self.games.iter().map(|g| g.id.clone()).collect();
        for id in ids {
            if self.hud_enabled(&id) {
                self.adopt(&id);
            }
        }
    }

    /// Where the pictures the user chose are.
    fn covers(&self) -> PathBuf {
        self.config_path.with_file_name("covers")
    }

    /// Whether the user chose this game's cover.
    pub fn own_cover(&self, id: &str) -> Option<PathBuf> {
        Some(self.covers().join(self.config.games.get(id)?.cover.as_ref()?))
    }

    /// The picture of a game: the user's, or its launcher's.
    pub fn cover(&self, game: &Game) -> Option<PathBuf> {
        self.own_cover(&game.id).or_else(|| game.cover.clone())
    }

    /// Gives a game a cover of the user's, as [`covers::copy`] makes it. Without one, its launcher's is back.
    pub fn set_cover(&mut self, id: &str, picture: Option<&[u8]>) {
        let folder = self.covers();
        // By its content: another picture is another file, and no window shows the old one.
        let name = picture.map(|bytes| format!("{}.jpg", covers::hash(bytes)));
        if let (Some(bytes), Some(name)) = (picture, &name) {
            let path = folder.join(name);
            if let Err(error) = fs::create_dir_all(&folder).and_then(|()| ini::write_atomic(&path, bytes)) {
                self.notices.push(save_error(&path, &error));
                return;
            }
        }
        let old = std::mem::replace(&mut self.config.games.entry(id.to_owned()).or_default().cover, name);
        // Unsaved, the file on disk still names the old one. Two games may have the same one.
        if self.save_config()
            && let Some(old) = old.filter(|old| self.config.games.values().all(|game| game.cover.as_ref() != Some(old)))
        {
            let _ = fs::remove_file(folder.join(old));
        }
    }

    /// The game in the library that `picked` already is.
    pub fn known(&self, picked: &Game) -> Option<&Game> {
        self.games.iter().find(|game| game.covers(picked))
    }

    /// Adds what [`Game::picked`] found. Returns its id, or the id of the same game if it was there already.
    pub fn add_game(&mut self, game: Game) -> String {
        if let Some(known) = self.known(&game) {
            return known.id.clone();
        }
        let id = game.id.clone();
        self.config.manual_games.push(ManualGame { name: game.name.clone(), root: game.root.clone(), exe_dir: None });
        self.save_config();
        self.games.push(game);
        self.games.sort_by_cached_key(|g| g.name.to_lowercase());
        if self.hud_enabled(&id) {
            self.adopt(&id);
        }
        id
    }

    /// Applies the global shortcuts to an install and takes over its overlay.
    fn adopt(&mut self, id: &str) {
        let Some(game) = self.games.iter().find(|g| g.id == id).filter(|g| g.kind != InstallKind::None) else {
            return;
        };
        let (kind, layout) = (game.kind, game.layout());
        let mut saved = self.config.games.get(id).map(|g| g.saved.clone()).unwrap_or_default();
        let result = hotkeys::adopt(kind, &layout, &self.config.shortcuts, &mut saved);
        // Saved values are recorded even on failure: some files may already be changed.
        if self.config.games.get(id).map(|g| &g.saved) != Some(&saved) {
            self.config.games.entry(id.to_owned()).or_default().saved = saved;
            self.save_config();
        }
        if let Err((path, error)) = result {
            self.notices.push(save_error(&path, &error));
        }
    }

    /// Re-reads a game's folder after installing or uninstalling.
    pub fn refresh_game(&mut self, id: &str) {
        self.allowed.remove(id);
        let Some(old) = self.games.iter().position(|g| g.id == id) else { return };
        let g = &self.games[old];
        let fresh =
            Game::inspect(Some(g.id.clone()), g.name.clone(), g.root.clone(), Some(g.exe_dir.clone()), g.manual);
        if let Some(mut fresh) = fresh {
            let Game { launch, prefix, cover, play, anti_cheats, .. } = self.games[old].clone();
            // Steam's cache is not read again for one game.
            fresh.set_steam(steam::Info { play, vac: anti_cheats.iter().any(|name| name == "VAC") });
            self.games[old] = Game { launch, prefix, cover, ..fresh };
        }
        if self.current.as_ref().is_some_and(|c| c.0 == id) {
            self.set_current(None);
        }
    }

    /// The game runs from `exe_dir`: the user said so, or it was seen running there.
    pub fn set_exe_dir(&mut self, id: &str, exe_dir: PathBuf) {
        let Some(game) = self.games.iter_mut().find(|g| g.id == id) else { return };
        game.run_from(exe_dir.clone());
        let entry = self.config.games.entry(id.to_owned()).or_default();
        // What was learned about ANR in the other folder says nothing about this one.
        (entry.loads, entry.refused) = (false, Vec::new());
        entry.exe_dir = Some(exe_dir.clone());
        if let Some(manual) = self.config.manual_games.iter_mut().find(|m| m.root == game.root) {
            // The next start names the game after this folder.
            let entry = entry.clone();
            self.config.games.insert(game::manual_id(&exe_dir), entry);
            manual.exe_dir = Some(exe_dir);
        }
        self.save_config();
    }

    /// What to install in a game, and the name OptiScaler takes there. `None` when every name failed or is taken.
    pub fn package(&self, game: &Game, beta: bool) -> Option<(Package, Option<&'static str>)> {
        // Somebody else's setup: only add to it.
        if game::other_optiscaler(&game.exe_dir) {
            return Some((if beta { Package::BetaAddon } else { Package::OptiScalerAddon }, None));
        }
        let refused = |name: &str| {
            self.config.games.get(&game.id).is_some_and(|g| g.refused.iter().any(|r| r.eq_ignore_ascii_case(name)))
        };
        let free = |name: &&str| !refused(name) && game::any_case(&game.exe_dir, name).is_none();
        let proxy = game::PROXIES.into_iter().find(free)?;
        Some((if beta { Package::BetaFull } else { Package::OptiScalerFull }, Some(proxy)))
    }

    /// How to get ANR going where it sits in the wrong folder or the game does not take it in.
    pub fn repair(&self, id: &str) -> Option<Plan> {
        let game = self.game(id)?;
        let compat = self.compat(id);
        if matches!(compat, Compat::Never | Compat::Switch(_)) {
            return None;
        }
        let known = self.config.games.get(id);
        let refused = match game.kind {
            // Games ask for NVIDIA's signature on this library, and fall back to the driver's in silence. The few
            // that do not leave a log.
            InstallKind::Standalone => {
                compat == Compat::Works
                    && !known.is_some_and(|g| g.loads)
                    && !game.layout().log_dirs.iter().any(|dir| telemetry::has_log(dir))
            }
            kind => game::entry(&game.exe_dir, kind).is_some_and(|name| known.is_some_and(|g| g.refused.contains(&name))),
        };
        let mut remove: Vec<PathBuf> = game.strays().cloned().collect();
        if refused {
            remove.insert(0, game.exe_dir.clone());
        }
        let beta = game::install_kind(remove.first()?).is_beta();
        let install = if refused || game.kind == InstallKind::None { Some(self.package(game, beta)?) } else { None };
        Some(Plan { install, remove })
    }

    /// Whether the app may repair or update a game on its own. Where installing has a risk to accept, the user decides.
    pub fn repairs_itself(&self, id: &str) -> bool {
        let safe = self.game(id).is_some_and(|g| !g.needs_confirmation());
        self.config.auto_update && safe && !self.update_failed.contains(id)
    }

    /// The closed game to bring up to date on its own.
    pub fn next_update(&self) -> Option<&str> {
        let mut closed = self.games.iter().map(|g| g.id.as_str()).filter(|id| !self.running.contains(*id));
        closed.find(|id| self.repairs_itself(id) && self.outdated(id).is_some())
    }

    /// The newest release, when this game's ANR is another one. An install made outside the app has no known
    /// version, so it is brought up to date once. ANR 1.0 stays as it is: moving to 2.0 is the user's choice.
    pub fn outdated(&self, id: &str) -> Option<&str> {
        let Latest::Ready(release) = &self.latest else { return None };
        self.game(id).filter(|g| g.kind != InstallKind::None && !g.kind.is_beta())?;
        let installed = self.config.games.get(id).and_then(|g| g.version.as_deref());
        (installed != Some(&release.tag)).then_some(&release.tag)
    }

    /// Called after an install script succeeds.
    pub fn installed(&mut self, id: &str, version: String) {
        // A fresh install has its own stock values.
        let entry = self.config.games.entry(id.to_owned()).or_default();
        entry.saved.clear();
        entry.loads = false;
        self.updated(id, version);
    }

    /// Called after an update, which kept the settings and so the values saved from them.
    pub fn updated(&mut self, id: &str, version: String) {
        self.refresh_game(id);
        self.config.games.entry(id.to_owned()).or_default().version = Some(version);
        self.save_config();
        if self.hud_enabled(id) {
            self.adopt(id);
        } else if let Some(game) = self.game(id)
            && let Err((path, error)) = hotkeys::apply(&game.layout(), &self.config.shortcuts)
        {
            self.notices.push(save_error(&path, &error));
        }
    }

    pub fn uninstalled(&mut self, id: &str) {
        self.refresh_game(id);
        if let Some(entry) = self.config.games.get_mut(id) {
            entry.version = None;
            entry.saved.clear();
            entry.loads = false;
            self.save_config();
        }
        self.restart_needed.remove(id);
        self.disallow(id);
    }

    /// The library ANR comes through, as Wine names it.
    pub fn library(game: &Game) -> Option<String> {
        let name = game::entry(&game.exe_dir, game.kind)?.to_ascii_lowercase();
        Some(name.strip_suffix(".dll").map_or_else(|| name.clone(), str::to_owned))
    }

    fn prefix_of(&self, game: &Game) -> Option<PathBuf> {
        wine::prefix(game, self.config.games.get(&game.id).and_then(|g| g.prefix.as_deref()))
    }

    /// Whether ANR waits for the game's first start: that is what makes its Wine prefix.
    pub fn awaits_start(&self, game: &Game) -> bool {
        cfg!(target_os = "linux") && Self::library(game).is_some() && self.prefix_of(game).is_none()
    }

    /// What to set where the game is started, each as `NAME=value`.
    pub fn variables(&self, game: &Game) -> Vec<String> {
        let mut out = Vec::new();
        if game.on_steam() && self.awaits_start(game) {
            out.extend(Self::library(game).map(|dll| format!("WINEDLLOVERRIDES=\"{dll}=n,b\"")));
        }
        if self.current.as_ref().is_some_and(|current| current.0 == game.id) {
            if self.hidden == Some("game.overlay_wayland") && self.hud_enabled(&game.id) {
                out.push("PROTON_ENABLE_WAYLAND=0".into());
            }
            if self.metrics.silent && self.silence() == "warning.dlss_hidden_linux" {
                out.push("PROTON_FORCE_NVAPI=1".into());
            }
        }
        out
    }

    /// Takes back the line this app added to a game's prefix. A prefix in use keeps it for later.
    fn disallow(&mut self, id: &str) {
        let Some(dll) = self.config.games.get(id).and_then(|g| g.dll_override.clone()) else { return };
        let Some(prefix) = self.game(id).and_then(|game| self.prefix_of(game)) else { return };
        if wine::busy(&prefix) {
            return;
        }
        match wine::disallow(&prefix, &dll) {
            Ok(()) => {
                self.config.games.entry(id.to_owned()).or_default().dll_override = None;
                self.save_config();
            }
            Err(error) => self.notices.push(save_error(&prefix.join("user.reg"), &error)),
        }
    }

    /// Under Wine a game only takes ANR's library in when its prefix says so. Called while no game with ANR runs.
    /// True when there is something to tell.
    pub fn allow_libraries(&mut self) -> bool {
        let notices = self.notices.len();
        for index in 0..self.games.len() {
            let game = &self.games[index];
            if self.running.contains(&game.id) || self.allowed.contains(&game.id) {
                continue;
            }
            let (id, dll) = (game.id.clone(), Self::library(game));
            let ours = self.config.games.get(&id).and_then(|g| g.dll_override.clone());
            if dll.is_none() && ours.is_none() {
                continue;
            }
            let Some(prefix) = self.prefix_of(game).filter(|p| !wine::busy(p)) else { continue };
            if ours.is_some() && ours != dll {
                self.disallow(&id);
            }
            if let Some(dll) = dll {
                match wine::allow(&prefix, &dll) {
                    Ok(true) => {
                        self.config.games.entry(id.clone()).or_default().dll_override = Some(dll);
                        self.save_config();
                    }
                    Ok(false) => {}
                    Err(error) => self.notices.push(save_error(&prefix.join("user.reg"), &error)),
                }
            }
            // A failure too: the same notice every few seconds helps nobody.
            self.allowed.insert(id);
        }
        self.notices.len() > notices
    }

    /// Writes one option. On failure nothing changes and a notice is queued.
    pub fn set_field(&mut self, id: &str, field: &Field, value: &str) {
        let Some(game) = self.game(id) else { return };
        match field.write(&game.layout(), value) {
            Ok(()) => {
                if self.running.contains(id) {
                    self.restart_needed.insert(id.to_owned());
                }
            }
            Err((path, error)) => self.notices.push(save_error(&path, &error)),
        }
    }

    pub fn set_hud_enabled(&mut self, id: &str, enabled: bool) {
        self.config.games.entry(id.to_owned()).or_default().hud_enabled = enabled;
        if enabled {
            self.adopt(id);
        } else if let Some(game) = self.games.iter().find(|g| g.id == id) {
            let entry = self.config.games.entry(id.to_owned()).or_default();
            if let Err((path, error)) = hotkeys::restore_overlay(&game.layout(), &mut entry.saved) {
                self.notices.push(save_error(&path, &error));
            }
        }
        if self.running.contains(id) {
            self.restart_needed.insert(id.to_owned());
        }
        self.save_config();
    }

    pub fn set_shortcut(&mut self, action: Action, value: &str) -> Result<(), Action> {
        self.config.shortcuts.set(action, value)?;
        self.save_config();
        let installs: Vec<_> = self
            .games
            .iter()
            .filter(|g| g.kind != InstallKind::None)
            .map(|g| (g.id.clone(), g.layout()))
            .collect();
        for (id, layout) in installs {
            match hotkeys::apply(&layout, &self.config.shortcuts) {
                Ok(()) => {
                    if self.running.contains(&id) && !action.takes_modifiers() {
                        self.restart_needed.insert(id);
                    }
                }
                Err((path, error)) => self.notices.push(save_error(&path, &error)),
            }
        }
        Ok(())
    }

    /// Whether an executable lives in a known game's folder.
    pub fn is_game(&self, exe: &Path) -> bool {
        let exe = lower(exe);
        self.games.iter().any(|g| exe.starts_with(lower(&g.root)))
    }

    /// `processes` are `(pid, executable)` of everything alive that could be a game.
    pub fn set_processes<'a>(&mut self, processes: impl Iterator<Item = (u32, &'a Path)>) {
        let roots: Vec<PathBuf> = self.games.iter().map(|g| lower(&g.root)).collect();
        let mut running = HashSet::new();
        let mut current = None;
        for (pid, exe) in processes {
            let exe = lower(exe);
            for (game, root) in self.games.iter().zip(&roots) {
                if exe.starts_with(root) {
                    running.insert(game.id.clone());
                    // Stay with the current process while it lives; a game has helpers.
                    let keeps = self.current.as_ref().is_some_and(|c| c.1 == pid);
                    let in_exe_dir = exe.parent() == Some(&lower(&game.exe_dir)) && !game::is_helper(&exe);
                    if game.kind != InstallKind::None && (keeps || (current.is_none() && in_exe_dir)) {
                        current = Some((game.id.clone(), pid));
                    }
                }
            }
        }
        self.restart_needed.retain(|id| running.contains(id));
        // A game that closed gets its prefix seen to again.
        for closed in self.running.difference(&running) {
            self.allowed.remove(closed);
        }
        self.running = running;
        self.set_current(current);
    }

    fn set_current(&mut self, current: Option<(String, u32)>) {
        if current == self.current {
            return;
        }
        self.monitor = current.as_ref().and_then(|(id, pid)| {
            let dirs = self.game(id)?.layout().log_dirs;
            Some(Monitor::new(&dirs).game_started(game::started(*pid)))
        });
        self.metrics = Metrics::default();
        self.api_now = None;
        self.loaded = None;
        self.hidden = None;
        self.focused = false;
        self.current = current;
    }

    pub fn compat(&self, id: &str) -> Compat {
        let seen = self.config.games.get(id).and_then(|g| g.modern_api);
        let game = self.game(id);
        // A guess only stands in for knowing nothing.
        match compat::judge(game.and_then(|g| g.build), seen) {
            Compat::Unknown if game.is_some_and(|g| g.likely_modern) => Compat::Likely,
            compat => compat,
        }
    }

    /// The game whose graphics API this process shows. Leaves alone what has an anti-cheat, unless ANR is there.
    pub fn drawn_by(&self, exe: &Path) -> Option<&Game> {
        let dir = lower(exe.parent()?);
        self.inspectable(exe).filter(|g| lower(&g.exe_dir) == dir)
    }

    /// The game a process belongs to, when the app may look inside it.
    pub fn inspectable(&self, exe: &Path) -> Option<&Game> {
        let path = lower(exe);
        let game = self.games.iter().find(|g| path.starts_with(lower(&g.root)))?;
        let has_anr = game.kind != InstallKind::None || game.strays().next().is_some();
        (!game::is_helper(exe) && (!game.anti_cheat || has_anr)).then_some(game)
    }

    /// Learns from the libraries a running process loaded, by full path: where the game runs from, what it draws
    /// with and whether ANR got in. `settled` is when what is missing by now is not coming; `front` is whether its
    /// window is in front. True when something is news.
    pub fn inspect(&mut self, pid: u32, exe: &Path, modules: &[String], settled: bool, front: bool) -> bool {
        let mut news = false;
        let (Some(game), Some(dir)) = (self.inspectable(exe), exe.parent()) else { return false };
        if lower(dir) != lower(&game.exe_dir) {
            // An anti-cheat hides the libraries: then the window is the only sign that this is the game.
            let game_runs_here = if modules.is_empty() { settled && front } else { game::runs_dlss(modules) };
            if !game_runs_here {
                return false;
            }
            let id = game.id.clone();
            self.set_exe_dir(&id, dir.to_owned());
            news = true;
        }
        #[cfg(target_os = "linux")]
        if let Some(id) = self.inspectable(exe).filter(|g| !g.id.starts_with("steam:")).map(|g| g.id.clone())
            && let Some(prefix) = crate::platform::wine_prefix(pid)
        {
            let entry = self.config.games.entry(id).or_default();
            if entry.prefix.as_ref() != Some(&prefix) {
                entry.prefix = Some(prefix);
                self.save_config();
                news = true;
            }
        }
        #[cfg(target_os = "linux")]
        if self.current.as_ref().is_some_and(|current| current.1 == pid) {
            let hidden = crate::platform::hidden(pid, modules);
            news |= std::mem::replace(&mut self.hidden, hidden) != hidden;
        }
        let modern = compat::modern_api(modules);
        if let Some(modern) = modern.filter(|&modern| modern || settled) {
            news |= self.set_api(pid, exe, modern);
        }
        news | self.see_entry(pid, modules, settled, modern == Some(true))
    }

    /// Whether ANR's library got into the current game.
    fn see_entry(&mut self, pid: u32, modules: &[String], settled: bool, modern: bool) -> bool {
        let Some((id, _)) = self.current.clone().filter(|c| c.1 == pid) else { return false };
        let Some(game) = self.game(&id) else { return false };
        let (kind, dir) = (game.kind, game.exe_dir.clone());
        let Some(name) = game::entry(&dir, kind) else { return false };
        let library = lower(&dir.join(&name));
        let loaded = if modules.iter().any(|m| lower(Path::new(m)) == library) {
            Loaded::Yes
        } else if !settled {
            return false;
        } else if modules.is_empty() {
            Loaded::Hidden
        } else if !modern {
            return false;
        } else if wine::in_force(pid, self.prefix_of(game).as_deref(), name.to_ascii_lowercase().trim_end_matches(".dll"))
        {
            Loaded::No
        } else {
            Loaded::Blocked
        };
        let entry = self.config.games.entry(id).or_default();
        let before = (entry.loads, entry.refused.clone());
        match loaded {
            Loaded::Yes => {
                entry.loads = true;
                entry.refused.retain(|r| *r != name);
            }
            Loaded::No if kind != InstallKind::Standalone && !entry.refused.contains(&name) => entry.refused.push(name),
            _ => {}
        }
        if before != (entry.loads, entry.refused.clone()) {
            self.save_config();
        }
        self.loaded.replace(loaded) != Some(loaded)
    }

    /// Why the current game, running for a while, has nothing from ANR. A locale key.
    pub fn silence(&self) -> &'static str {
        let Some((id, _)) = &self.current else { return "warning.not_loaded" };
        match self.loaded {
            // OptiScaler makes any card pass for an NVIDIA one, but some games still do not offer DLSS.
            Some(Loaded::Yes)
                if self.card.as_ref().is_some_and(|card| card.vendor != gpu::NVIDIA)
                    && self.game(id).is_some_and(|g| g.kind.is_optiscaler()) =>
            {
                if cfg!(target_os = "linux") { "warning.dlss_hidden_linux" } else { "warning.dlss_hidden" }
            }
            Some(Loaded::Yes) => "warning.dlss_off",
            Some(Loaded::Blocked) => "warning.override",
            Some(Loaded::No) if self.repair(id).is_some() => "warning.refused",
            Some(Loaded::No) => "warning.no_way",
            Some(Loaded::Hidden) if self.game(id).is_some_and(|g| g.anti_cheat) => "warning.anti_cheat",
            _ => "warning.not_loaded",
        }
    }

    /// Remembers what a running game draws with. True when that is news.
    pub fn set_api(&mut self, pid: u32, exe: &Path, modern: bool) -> bool {
        let Some(id) = self.drawn_by(exe).map(|g| g.id.clone()) else { return false };
        let mut news = false;
        if self.current.as_ref().is_some_and(|c| c.1 == pid) {
            news = self.api_now.replace(modern) != Some(modern);
        }
        let entry = self.config.games.entry(id).or_default();
        if entry.modern_api.replace(modern) != Some(modern) {
            self.save_config();
            news = true;
        }
        news
    }

    /// Reads new log lines. True when something to show changed.
    pub fn poll_metrics(&mut self) -> bool {
        let Some(monitor) = &mut self.monitor else { return false };
        let mut metrics = monitor.poll(Instant::now());
        metrics.wrong_api = metrics.anr_ms().is_none()
            && self.current.as_ref().is_some_and(|(id, _)| match self.compat(id) {
                Compat::Never => true,
                // What it did last time says nothing about now.
                Compat::Switch(_) => self.api_now == Some(false),
                Compat::Works | Compat::Likely | Compat::Unknown => false,
            });
        if metrics.silent {
            let why = self.silence();
            (metrics.warning, metrics.advice) = (Some(t!(why).into_owned()), Some(advice(why)));
        }
        metrics.load = self.driver.load;
        let changed = metrics != self.metrics || metrics.recording_since.is_some();
        self.metrics = metrics;
        changed
    }

    /// True when there is something to say about the driver's settings. The sensors go with the metrics.
    pub fn set_driver(&mut self, reading: Reading) -> bool {
        let news = reading.clashes != self.driver.clashes;
        self.driver = reading;
        news
    }

    pub fn hud_visible(&self) -> bool {
        !self.config.hud.hidden && self.focused && self.current.as_ref().is_some_and(|(id, _)| self.hud_enabled(id))
    }
}
