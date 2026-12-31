//! What every window shows. All writes to disk go through here.

use std::{
    collections::HashSet,
    io,
    path::{Path, PathBuf},
    time::Instant,
};

use rust_i18n::t;

use crate::{
    compat::{self, Compat},
    config::{Config, ManualGame},
    game::{self, Field, Game, InstallKind},
    hotkeys::{self, Action},
    selfupdate::SelfUpdate,
    telemetry::{Metrics, Monitor},
    updater::{Latest, Updating},
};

pub struct AppState {
    pub config: Config,
    config_path: PathBuf,
    pub games: Vec<Game>,
    /// Ids of games with a process alive.
    pub running: HashSet<String>,
    /// Id and pid of the running game that has ANR.
    pub current: Option<(String, u32)>,
    /// The current game's window is in front.
    pub focused: bool,
    /// The F11 switch.
    pub hud_on: bool,
    pub metrics: Metrics,
    /// Whether the current game is using DirectX 12 or Vulkan, once known.
    api_now: Option<bool>,
    monitor: Option<Monitor>,
    /// Games whose settings changed while they were running.
    pub restart_needed: HashSet<String>,
    /// The shortcuts page is waiting for a key: global hotkeys must let it through.
    pub capturing: bool,
    /// Asks the menu over the game to close itself, with its animation.
    pub dismiss_menu: bool,
    pub hotkey_failed: HashSet<Action>,
    pub latest: Latest,
    pub app_update: SelfUpdate,
    /// The user asked to start the new app.
    pub restart: bool,
    pub updating: Option<Updating>,
    /// Games whose last update did not work; they wait for the next check.
    pub update_failed: HashSet<String>,
    /// Errors waiting to be shown.
    pub notices: Vec<String>,
}

/// Windows paths ignore case.
pub fn lower(path: &Path) -> PathBuf {
    path.as_os_str().to_ascii_lowercase().into()
}

/// The message for a failed write, naming the file.
pub fn save_error(path: &Path, error: &io::Error) -> String {
    if error.kind() == io::ErrorKind::PermissionDenied {
        format!("{}\n{}", t!("error.permission"), path.display())
    } else {
        t!("error.save", path = path.display(), error = error).into_owned()
    }
}

impl AppState {
    pub fn new(config_path: PathBuf) -> AppState {
        let (config, invalid) = Config::load(&config_path);
        rust_i18n::set_locale(config.language.locale());
        gpui_component::set_locale(config.language.locale());
        AppState {
            config,
            config_path,
            games: Vec::new(),
            running: HashSet::new(),
            current: None,
            focused: false,
            hud_on: true,
            metrics: Metrics::default(),
            api_now: None,
            monitor: None,
            restart_needed: HashSet::new(),
            capturing: false,
            dismiss_menu: false,
            hotkey_failed: HashSet::new(),
            latest: Latest::Unknown,
            app_update: SelfUpdate::default(),
            restart: false,
            updating: None,
            update_failed: HashSet::new(),
            notices: invalid.then(|| t!("error.config").into_owned()).into_iter().collect(),
        }
    }

    pub fn save_config(&mut self) {
        if let Err(error) = self.config.save(&self.config_path) {
            self.notices.push(save_error(&self.config_path, &error));
        }
    }

    pub fn game(&self, id: &str) -> Option<&Game> {
        self.games.iter().find(|g| g.id == id)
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
        let ids: Vec<String> = self.games.iter().map(|g| g.id.clone()).collect();
        for id in ids {
            if self.hud_enabled(&id) {
                self.adopt(&id);
            }
        }
    }

    /// Returns the new game's id.
    pub fn add_game(&mut self, root: PathBuf) -> Option<String> {
        let name = root.file_name().map_or_else(|| root.display().to_string(), |n| n.to_string_lossy().into_owned());
        let Some(game) = Game::inspect(None, name.clone(), root.clone(), None, true) else {
            self.notices.push(t!("games.no_exe").into_owned());
            return None;
        };
        let id = game.id.clone();
        if self.game(&id).is_none() {
            self.config.manual_games.push(ManualGame { name, root, exe_dir: None });
            self.save_config();
            self.games.push(game);
            self.games.sort_by_cached_key(|g| g.name.to_lowercase());
            if self.hud_enabled(&id) {
                self.adopt(&id);
            }
        }
        Some(id)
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
        let Some(old) = self.games.iter().position(|g| g.id == id) else { return };
        let g = &self.games[old];
        let fresh =
            Game::inspect(Some(g.id.clone()), g.name.clone(), g.root.clone(), Some(g.exe_dir.clone()), g.manual);
        if let Some(fresh) = fresh {
            self.games[old] = Game { art: g.art.clone(), ..fresh };
        }
        if self.current.as_ref().is_some_and(|c| c.0 == id) {
            self.set_current(None);
        }
    }

    pub fn set_exe_dir(&mut self, id: &str, exe_dir: PathBuf) {
        let Some(game) = self.games.iter_mut().find(|g| g.id == id) else { return };
        game.kind = game::install_kind(&exe_dir);
        game.build = compat::build(&exe_dir);
        game.exe_dir = exe_dir.clone();
        if let Some(manual) = self.config.manual_games.iter_mut().find(|m| m.root == game.root) {
            manual.exe_dir = Some(exe_dir);
            self.save_config();
        }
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
        self.config.games.entry(id.to_owned()).or_default().saved.clear();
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
            self.save_config();
        }
        self.restart_needed.remove(id);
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
        self.focused = false;
        self.current = current;
    }

    pub fn compat(&self, id: &str) -> Compat {
        let seen = self.config.games.get(id).and_then(|g| g.modern_api);
        compat::judge(self.game(id).and_then(|g| g.build), seen)
    }

    /// The game whose graphics API this process shows. Leaves alone what has an anti-cheat, unless ANR is there.
    pub fn drawn_by(&self, exe: &Path) -> Option<&Game> {
        let dir = lower(exe.parent()?);
        let game = self.games.iter().find(|g| lower(&g.exe_dir) == dir)?;
        (!game::is_helper(exe) && (!game.anti_cheat || game.kind != InstallKind::None)).then_some(game)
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
                Compat::Works | Compat::Unknown => false,
            });
        let changed = metrics != self.metrics || metrics.recording_since.is_some();
        self.metrics = metrics;
        changed
    }

    pub fn hud_visible(&self) -> bool {
        self.hud_on && self.focused && self.current.as_ref().is_some_and(|(id, _)| self.hud_enabled(id))
    }
}
