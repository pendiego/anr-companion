//! Game discovery, ANR install detection and the option table behind the game page.
//! The game's `.ini` files are the only source of truth for every option here.

use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

use crate::{
    compat, covers,
    gpu::{self, Card},
    ini::IniFile,
    risk::{self, Risk},
    state::lower,
    steam,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallKind {
    None,
    Standalone,
    OptiScaler,
    OptiScalerAddon,
    /// ANR 1.0 (the FG V.B beta: frame generation only) with its OptiScaler.
    BetaOptiScaler,
    BetaAddon,
}

impl InstallKind {
    pub fn is_optiscaler(self) -> bool {
        matches!(self, Self::OptiScaler | Self::OptiScalerAddon | Self::BetaOptiScaler | Self::BetaAddon)
    }

    pub fn is_beta(self) -> bool {
        matches!(self, Self::BetaOptiScaler | Self::BetaAddon)
    }
}

#[derive(Clone, Debug)]
pub struct Game {
    pub id: String,
    pub name: String,
    pub root: PathBuf,
    pub exe_dir: PathBuf,
    pub kind: InstallKind,
    /// Every folder below `root` with an ANR of ours, by its install record.
    pub installs: Vec<PathBuf>,
    /// The DLSS libraries it came with. Without one, ANR may have nothing to take the place of.
    pub dlss: Vec<PathBuf>,
    pub anti_cheat: bool,
    /// The names of those anti-cheats, as far as they are known.
    pub anti_cheats: Vec<String>,
    /// How it is played, as Steam's cache tells.
    pub play: Option<steam::Play>,
    /// It ships a library that only a DirectX 12 game has.
    pub likely_modern: bool,
    /// It ships DLSS Frame Generation.
    pub native_fg: bool,
    /// The graphics APIs in it, when its files tell.
    pub build: Option<compat::Build>,
    pub manual: bool,
    /// What starts it: an address, or a program and its arguments. Empty: its own `.exe`.
    pub launch: Vec<String>,
    /// The Wine prefix its launcher gives it, on Linux.
    pub prefix: Option<PathBuf>,
    /// The picture its launcher has of it.
    pub cover: Option<PathBuf>,
}

/// How deep to look into a game's folder. Unreal games keep DLSS nine levels down:
/// `Engine/Plugins/Runtime/Nvidia/DLSS/Binaries/ThirdParty/Win64/nvngx_dlss.dll`.
pub const MAX_DEPTH: usize = 10;
const NOT_THE_GAME: [&str; 9] =
    ["crash", "setup", "redist", "unins", "installer", "launcher", "easyanticheat", "battleye", "start_protected"];
/// The names OptiScaler can load under, in the order to try them.
pub const PROXIES: [&str; 3] = ["dxgi.dll", "winmm.dll", "version.dll"];
const OPTI_RECORD: &str = "OptiScaler/anr_optiscaler_install.json";
const BETA_RECORD: &str = "OptiScaler/nr_fg_install.json";
const ANR_DIR: &str = "OptiScaler/custom/Apex Neural Rendering";
const BETA_DIR: &str = "OptiScaler/custom/Apex Neural Rendering FG";
/// What `OptiScaler.ini` calls ANR 1.0. The option table reads and writes it as [`APEX`].
const BETA_APEX: &str = "Apex Neural Rendering FG";

/// Visits every entry below `dir`, `depth` levels deep.
fn walk(dir: &Path, depth: usize, visit: &mut impl FnMut(&fs::DirEntry, bool)) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        visit(&entry, kind.is_dir());
        if kind.is_dir() && depth > 1 {
            walk(&entry.path(), depth - 1, visit);
        }
    }
}

#[derive(Default)]
struct Scan {
    shipping: Option<PathBuf>,
    others: Vec<(u64, PathBuf)>,
    /// The game's own DLSS libraries.
    dlss: Vec<PathBuf>,
    installs: Vec<PathBuf>,
    anti_cheats: Vec<&'static str>,
    likely_modern: bool,
    native_fg: bool,
}

fn scan(root: &Path, depth: usize) -> Scan {
    let mut found = Scan::default();
    walk(root, depth, &mut |entry, is_dir| {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        let path = entry.path();
        let Some(dir) = path.parent() else { return };
        found.anti_cheats.extend(risk::of_file(&name, is_dir));
        if !brought(path.strip_prefix(root).unwrap_or(&path)) {
            found.native_fg |= name == "nvngx_dlssg.dll";
            found.likely_modern |= name == "nvngx_dlssg.dll" || name == "d3d12core.dll";
        }
        if is_dir {
            let ours = match name.as_str() {
                "anr" => path.join("anr_standalone_install.json").is_file(),
                "optiscaler" => dir.join(OPTI_RECORD).is_file() || dir.join(BETA_RECORD).is_file(),
                _ => false,
            };
            if ours {
                found.installs.push(dir.to_owned());
            }
            return;
        }
        // ANR ships its own nvngx_dlss*.dll under OptiScaler/custom.
        if is_dlss(&name) && !path.components().any(|c| c.as_os_str() == "OptiScaler") {
            found.dlss.push(path);
            return;
        }
        if !name.ends_with(".exe") || NOT_THE_GAME.iter().any(|w| name.contains(w)) {
            return;
        }
        if name.ends_with("-win64-shipping.exe") {
            found.shipping = Some(path);
            return;
        }
        found.others.push((entry.metadata().map_or(0, |m| m.len()), path));
    });
    found
}

/// Whether a path below a game's folder is in what ANR or OptiScaler brought: their libraries say nothing of the game.
fn brought(path: &Path) -> bool {
    path.components().any(|c| {
        let name = c.as_os_str().to_string_lossy().to_ascii_lowercase();
        name == "anr" || name.contains("optiscaler")
    })
}

/// A library that only a game with DLSS has, in lower case.
fn is_dlss(name: &str) -> bool {
    name == "sl.interposer.dll" || (name.starts_with("nvngx_dlss") && name.ends_with(".dll"))
}

impl Scan {
    /// Next to DLSS first: a bigger `.exe` elsewhere is a tool, an installer or the DirectX 11 build.
    fn executable(&self) -> Option<&PathBuf> {
        let by_dlss = |exe: &Path| self.dlss.iter().any(|dll| dll.parent() == exe.parent());
        let best = self.others.iter().max_by_key(|(size, exe)| (by_dlss(exe), *size));
        self.shipping.as_ref().or(best.map(|(_, path)| path))
    }
}

/// Crash reporters, launchers and the like, next to the game's own `.exe`.
pub fn is_helper(exe: &Path) -> bool {
    let name = exe.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    NOT_THE_GAME.iter().any(|w| name.contains(w))
}

/// Only launch executables directly inside the selected game directory.
pub fn launch_exe(dir: &Path) -> Option<PathBuf> {
    scan(dir, 1).executable().cloned()
}

/// Folder of the game's `.exe`: the Unreal shipping one, else one next to DLSS, else the biggest that is no helper.
pub fn find_exe_dir(root: &Path) -> Option<PathBuf> {
    scan(root, MAX_DEPTH).executable()?.parent().map(Path::to_owned)
}

/// An add-on's install record, up to 4 levels below the `.exe`, in a folder `wanted` accepts.
fn addon_record(exe_dir: &Path, name: &str, wanted: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let mut record = None;
    walk(exe_dir, 4, &mut |entry, is_dir| {
        if !is_dir && entry.file_name() == name && entry.path().parent().is_some_and(&wanted) {
            record = Some(entry.path());
        }
    });
    record
}

/// Where the add-on of one generation is installed.
fn addon_dir(exe_dir: &Path, beta: bool) -> Option<PathBuf> {
    let record = if beta {
        // The 1.0 full package leaves a record of the same name straight in `OptiScaler`.
        addon_record(exe_dir, "nr_fg_install.json", |dir| dir.ends_with("Apex Neural Rendering FG"))
    } else {
        addon_record(exe_dir, "anr_optiscaler_addon.json", |_| true)
    };
    record?.parent().map(Path::to_owned)
}

/// Every process and its executable. Takes a while: not for the UI thread, and not often.
pub fn processes() -> Vec<(u32, PathBuf)> {
    // Under Wine the process is Wine: the platform knows which `.exe` it runs.
    #[cfg(target_os = "linux")]
    return crate::platform::processes();
    #[cfg(not(target_os = "linux"))]
    {
        let Ok(mut system) = System::new().map_err(|e| log::error!("process list: {e}")) else { return Vec::new() };
        let what = ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::OnlyIfNotSet);
        system.refresh_processes_specifics(ProcessesToUpdate::All, true, what);
        system.processes().iter().filter_map(|(pid, p)| Some((pid.as_u32(), p.exe()?.to_owned()))).collect()
    }
}

/// Whether anything in a game's folder is running.
pub fn is_open(root: &Path) -> bool {
    let root = lower(root);
    processes().iter().any(|(_, exe)| lower(exe).starts_with(&root))
}

/// When a live process started.
pub fn started(pid: u32) -> Option<SystemTime> {
    let mut system = System::new().ok()?;
    let pid = Pid::from_u32(pid);
    let what = ProcessRefreshKind::nothing();
    system.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), true, what);
    Some(UNIX_EPOCH + Duration::from_secs(system.process(pid)?.start_time()))
}

pub fn install_kind(exe_dir: &Path) -> InstallKind {
    if exe_dir.join("anr/anr.ini").is_file() {
        InstallKind::Standalone
    } else if exe_dir.join(OPTI_RECORD).is_file() {
        InstallKind::OptiScaler
    } else if addon_dir(exe_dir, false).is_some() {
        InstallKind::OptiScalerAddon
    } else if exe_dir.join(BETA_RECORD).is_file() {
        InstallKind::BetaOptiScaler
    } else if addon_dir(exe_dir, true).is_some() {
        InstallKind::BetaAddon
    } else {
        InstallKind::None
    }
}

/// The library through which an install gets into the game. `None` for an OptiScaler that is not ours.
pub fn entry(exe_dir: &Path, kind: InstallKind) -> Option<String> {
    let record = match kind {
        InstallKind::Standalone => return Some("_nvngx.dll".into()),
        InstallKind::OptiScaler => OPTI_RECORD,
        InstallKind::BetaOptiScaler => BETA_RECORD,
        _ => return None,
    };
    let json: Option<serde_json::Value> =
        fs::read(exe_dir.join(record)).ok().and_then(|text| serde_json::from_slice(&text).ok());
    Some(json.and_then(|j| Some(j["proxy"].as_str()?.to_owned())).unwrap_or_else(|| PROXIES[0].into()))
}

/// `name` in `dir`, however it is spelled: Wine takes `DXGI.dll` for `dxgi.dll`, and Linux keeps them apart.
pub fn any_case(dir: &Path, name: &str) -> Option<PathBuf> {
    let exact = dir.join(name);
    if exact.exists() {
        return Some(exact);
    }
    let mut paths = fs::read_dir(dir).ok()?.flatten().map(|entry| entry.path());
    paths.find(|path| path.file_name().is_some_and(|found| found.eq_ignore_ascii_case(name)))
}

fn opti_ini(exe_dir: &Path) -> PathBuf {
    any_case(exe_dir, "OptiScaler.ini").unwrap_or_else(|| exe_dir.join("OptiScaler.ini"))
}

/// Whether there is an OptiScaler here that did not come with ANR.
pub fn other_optiscaler(exe_dir: &Path) -> bool {
    any_case(exe_dir, "OptiScaler.ini").is_some_and(|ini| ini.is_file())
        && !exe_dir.join(OPTI_RECORD).is_file()
        && !exe_dir.join(BETA_RECORD).is_file()
}

/// Whether a process has DLSS loaded, by the paths of its libraries: only the game itself does.
pub fn runs_dlss(modules: &[String]) -> bool {
    modules.iter().any(|m| is_dlss(&compat::file_name(m).to_ascii_lowercase()))
}

fn steam_id(id: &str) -> Option<u32> {
    id.strip_prefix("steam:")?.parse().ok()
}

fn add(anti_cheats: &mut Vec<String>, name: &str) {
    if !anti_cheats.iter().any(|known| known == name) {
        anti_cheats.push(name.to_owned());
    }
}

/// How a game the user added is known, by the folder of its `.exe`.
pub fn manual_id(exe_dir: &Path) -> String {
    format!("path:{}", exe_dir.display())
}

impl Game {
    /// Whether Steam starts it: then there is one line for its launch options.
    pub fn on_steam(&self) -> bool {
        self.launch.first().is_some_and(|address| address.starts_with("steam://"))
    }

    /// A folder the user picked, as a game with its name.
    pub fn picked(root: PathBuf) -> Option<Game> {
        // Processes show resolved paths.
        #[cfg(target_os = "linux")]
        let root = fs::canonicalize(&root).unwrap_or(root);
        let name = root.file_name().map_or_else(|| root.display().to_string(), |n| n.to_string_lossy().into_owned());
        Game::inspect(None, name, root, None, true)
    }

    /// Looks at a game folder. `None` when there is no `.exe` to install next to.
    pub fn inspect(id: Option<String>, name: String, root: PathBuf, exe_dir: Option<PathBuf>, manual: bool) -> Option<Game> {
        let mut found = scan(&root, MAX_DEPTH);
        found.dlss.sort();
        let exe_dir = exe_dir.filter(|d| d.is_dir())
            .or_else(|| found.executable()?.parent().map(Path::to_owned))?;
        let id = id.unwrap_or_else(|| manual_id(&exe_dir));
        let mut anti_cheats = Vec::new();
        let files = found.anti_cheats.iter().copied();
        for anti_cheat in files.chain(risk::listed(steam_id(&id), &name)) {
            add(&mut anti_cheats, anti_cheat);
        }
        Some(Game {
            id,
            name,
            kind: install_kind(&exe_dir),
            build: compat::build(&exe_dir),
            root,
            exe_dir,
            installs: found.installs,
            dlss: found.dlss,
            anti_cheat: !anti_cheats.is_empty(),
            anti_cheats,
            play: None,
            likely_modern: found.likely_modern,
            native_fg: found.native_fg,
            manual,
            launch: Vec::new(),
            prefix: None,
            cover: None,
        })
    }

    /// Another folder below `root` turned out to be the one the game runs from.
    pub fn run_from(&mut self, exe_dir: PathBuf) {
        self.kind = install_kind(&exe_dir);
        self.build = compat::build(&exe_dir);
        self.exe_dir = exe_dir;
    }

    /// Installs in folders the game does not run from: they do nothing there.
    pub fn strays(&self) -> impl Iterator<Item = &PathBuf> {
        let here = lower(&self.exe_dir);
        self.installs.iter().filter(move |dir| lower(dir) != here)
    }

    /// Whether `other` is this same game, found another way. Anything inside a launcher's game belongs to it.
    pub fn covers(&self, other: &Game) -> bool {
        let (root, exe_dir) = (lower(&self.root), lower(&other.exe_dir));
        root == lower(&other.root) || lower(&self.exe_dir) == exe_dir || (!self.manual && exe_dir.starts_with(root))
    }

    pub fn has_dlss(&self) -> bool {
        !self.dlss.is_empty()
    }

    /// What Steam's cache says of it. VAC is an anti-cheat like any other.
    pub fn set_steam(&mut self, info: steam::Info) {
        self.play = info.play;
        if info.vac {
            add(&mut self.anti_cheats, "VAC");
            self.anti_cheat = true;
        }
    }

    pub fn risk(&self) -> Risk {
        risk::risk(self.play, self.anti_cheat)
    }

    /// Whether installing here asks the user to accept the risk first.
    pub fn needs_confirmation(&self) -> bool {
        self.risk() == Risk::NotAdvised
    }

    /// Whether the game has DLSS Frame Generation of its own.
    pub fn native_frame_generation(&self) -> bool {
        self.native_fg
    }

    pub fn layout(&self) -> Layout {
        Layout::of(&self.exe_dir, self.kind)
    }
}

/// Steam games, the ones of other launchers on Linux, and the folders the user added. A missing launcher is an empty
/// list, not an error.
pub fn discover(manual: &[(String, PathBuf, Option<PathBuf>)]) -> Vec<Game> {
    let mut games = Vec::new();
    let mut seen = HashSet::new();
    #[cfg(target_os = "linux")]
    let mut elsewhere = crate::platform::launcher_games();
    for steam in steamlocate::locate_all().unwrap_or_default() {
        #[cfg(target_os = "linux")]
        elsewhere.extend(dirs::home_dir().map(|home| crate::platform::shortcuts(&steam, &home)).unwrap_or_default());
        #[cfg(target_os = "linux")]
        let libraries = dirs::home_dir().map(|home| crate::platform::libraries(&steam, &home)).unwrap_or_default();
        #[cfg(not(target_os = "linux"))]
        let libraries = steam.library_paths().unwrap_or_default();
        let first = games.len();
        for library in libraries.iter().filter_map(|path| steamlocate::Library::from_dir(path).ok()) {
            for app in library.apps().flatten() {
                let name = app.name.clone().unwrap_or_else(|| app.install_dir.clone());
                if ["Proton ", "Steam Linux Runtime", "Steamworks Common"].iter().any(|p| name.starts_with(p)) {
                    continue;
                }
                if !seen.insert(app.app_id) {
                    continue;
                }
                let root = library.resolve_app_dir(&app);
                // From the library, not from the game: `common` or its folder may be a link to another disk.
                let compatdata = || library.path().join(format!("steamapps/compatdata/{}", app.app_id));
                let prefix = cfg!(target_os = "linux").then(compatdata);
                // Processes show resolved paths, and `~/.steam` is made of links.
                #[cfg(target_os = "linux")]
                let root = fs::canonicalize(&root).unwrap_or(root);
                let game = Game::inspect(Some(format!("steam:{}", app.app_id)), name, root, None, false);
                let launch = vec![format!("steam://rungameid/{}", app.app_id)];
                let cover = covers::of_steam(steam.path(), app.app_id);
                games.extend(game.map(|game| Game { launch, cover, prefix, ..game }));
            }
        }
        // Steam's cache is big: read once for all of this install's games.
        let apps: HashSet<u32> = games[first..].iter().filter_map(|game| steam_id(&game.id)).collect();
        let cache = steam::read(steam.path(), &apps);
        for game in &mut games[first..] {
            if let Some(&info) = steam_id(&game.id).and_then(|app| cache.get(&app)) {
                game.set_steam(info);
            }
        }
        // Shows, on a player's PC, whether Steam keeps the categories where we look. No ids or names.
        let unknown = apps.iter().filter(|app| cache.get(app).is_none_or(|info| info.play.is_none())).count();
        if unknown > 0 {
            log::warn!("Steam cache: no category for {unknown} of {} games", apps.len());
        }
    }
    for (name, root, exe_dir) in manual {
        games.extend(Game::inspect(None, name.clone(), root.clone(), exe_dir.clone(), true));
    }
    #[cfg(target_os = "linux")]
    add_launched(&mut games, elsewhere);
    games.sort_by_cached_key(|g| g.name.to_lowercase());
    games
}

/// Adds the games of other launchers. One that is there already, by hand or from another launcher, only learns how to
/// start and what it looks like.
pub fn add_launched(games: &mut Vec<Game>, launched: Vec<Game>) {
    for game in launched {
        let Some(known) = games.iter_mut().find(|known| known.covers(&game)) else {
            games.push(game);
            continue;
        };
        if known.launch.is_empty() {
            (known.launch, known.prefix) = (game.launch, game.prefix);
        }
        known.cover = known.cover.take().or(game.cover);
    }
}

/// Where an install keeps its settings and logs.
#[derive(Clone, Debug, Default)]
pub struct Layout {
    /// `anr.ini` (standalone) or `anr_sr.ini`.
    pub sr: Option<PathBuf>,
    /// `anr.ini` (standalone) or `nr_fg.ini`.
    pub fg: Option<PathBuf>,
    pub opti: Option<PathBuf>,
    pub log_dirs: Vec<PathBuf>,
}

impl Layout {
    pub fn of(exe_dir: &Path, kind: InstallKind) -> Layout {
        let split = |base: PathBuf| Layout {
            sr: Some(base.join("dlss/anr_sr.ini")),
            fg: Some(base.join("dlssg/nr_fg.ini")),
            opti: Some(opti_ini(exe_dir)),
            log_dirs: vec![base.join("dlss"), base.join("dlssg")],
        };
        match kind {
            InstallKind::None => Layout::default(),
            InstallKind::Standalone => {
                let ini = exe_dir.join("anr/anr.ini");
                Layout { sr: Some(ini.clone()), fg: Some(ini), opti: None, log_dirs: vec![exe_dir.join("anr")] }
            }
            InstallKind::OptiScaler => split(exe_dir.join(ANR_DIR)),
            InstallKind::BetaOptiScaler => Layout::fg_only(exe_dir, exe_dir.join(BETA_DIR)),
            InstallKind::OptiScalerAddon => addon_dir(exe_dir, false).map(split).unwrap_or_default(),
            InstallKind::BetaAddon => {
                addon_dir(exe_dir, true).map(|base| Layout::fg_only(exe_dir, base)).unwrap_or_default()
            }
        }
    }

    fn fg_only(exe_dir: &Path, base: PathBuf) -> Layout {
        Layout {
            sr: None,
            fg: Some(base.join("dlssg/nr_fg.ini")),
            opti: Some(opti_ini(exe_dir)),
            log_dirs: vec![base.join("dlssg")],
        }
    }

    /// An ANR 1.0 install: no super resolution file behind OptiScaler.
    pub fn is_beta(&self) -> bool {
        self.sr.is_none() && self.opti.is_some()
    }

    pub fn path(&self, file: File) -> Option<&Path> {
        match file {
            File::Sr => self.sr.as_deref(),
            File::Fg => self.fg.as_deref(),
            File::Opti => self.opti.as_deref(),
        }
    }

    /// ANR's own `.ini` files (one when standalone, two behind OptiScaler).
    pub fn anr_inis(&self) -> Vec<&Path> {
        let mut inis: Vec<&Path> = [&self.sr, &self.fg].into_iter().filter_map(|p| p.as_deref()).collect();
        inis.dedup();
        inis
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum File {
    Sr,
    Fg,
    Opti,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Features,
    FrameGen,
    Quality,
    Advanced,
    /// OptiScaler's own: what draws the frames, then the rest.
    Upscaling,
    Tuning,
}

impl Group {
    /// Locale key.
    pub fn id(self) -> &'static str {
        match self {
            Self::Features => "features",
            Self::FrameGen => "framegen",
            Self::Quality => "quality",
            Self::Advanced => "advanced",
            Self::Upscaling => "upscaling",
            Self::Tuning => "tuning",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Control {
    Toggle { on: &'static str, off: &'static str },
    /// Frame generation behind OptiScaler is two keys, not one.
    OptiFrameGen,
    /// `(value, label)`; a label starting with `@` is a locale key.
    Choice(&'static [(&'static str, &'static str)]),
    Slider { min: f32, max: f32, step: f32 },
    Folder,
}

#[derive(Clone, Copy, Debug)]
pub enum Applies {
    All,
    Standalone,
    OptiScaler,
}

#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub id: &'static str,
    pub group: Group,
    pub applies: Applies,
    pub files: &'static [File],
    pub section: Option<&'static str>,
    pub key: &'static str,
    pub control: Control,
}

const ON_OFF: Control = Control::Toggle { on: "1", off: "0" };
const SR: &[File] = &[File::Sr];
const FG: &[File] = &[File::Fg];
const BOTH: &[File] = &[File::Sr, File::Fg];
const OPTI: &[File] = &[File::Opti];
pub const APEX: (&str, &str) = ("Apex Neural Rendering", "Apex Neural Rendering");

const fn field(id: &'static str, group: Group, files: &'static [File], key: &'static str, control: Control) -> Field {
    Field { id, group, applies: Applies::All, files, section: None, key, control }
}

const fn opti(id: &'static str, section: &'static str, key: &'static str, control: Control) -> Field {
    Field { id, group: Group::Tuning, applies: Applies::OptiScaler, files: OPTI, section: Some(section), key, control }
}

const fn upscaling(field: Field) -> Field {
    Field { group: Group::Upscaling, ..field }
}

pub const FIELDS: &[Field] = &[
    field("sr", Group::Features, SR, "sr", ON_OFF),
    field("rr", Group::Features, SR, "rr", ON_OFF),
    Field { applies: Applies::Standalone, ..field("fg", Group::Features, FG, "fg", ON_OFF) },
    Field {
        group: Group::Features,
        ..opti("fg", "FrameGen", "FGNvngxReplacement", Control::OptiFrameGen)
    },
    Field { applies: Applies::Standalone, ..field("max_generated", Group::FrameGen, FG, "max_generated",
        Control::Choice(&[("1", "2X"), ("2", "3X"), ("3", "4X"), ("4", "5X"), ("5", "6X")])) },
    // ANR's limit is only announced to the game, which may go on asking for more: OptiScaler can replace what it asks.
    // This one writes ANR's limit too, so that no old limit holds back what is chosen here.
    Field {
        group: Group::FrameGen,
        ..opti("multiplier", "DLSSG", "OverrideInterpolationCount", Control::Choice(&[
            ("auto", "@choice.game"), ("limit1", "@choice.up_to_2x"), ("limit2", "@choice.up_to_3x"),
            ("limit3", "@choice.up_to_4x"), ("limit4", "@choice.up_to_5x"), ("1", "2X"), ("2", "3X"), ("3", "4X"),
            ("4", "5X"), ("5", "6X"),
        ]))
    },
    field("hud_input", Group::FrameGen, FG, "hud_input", Control::Choice(&[
        ("auto", "@choice.auto"), ("backbuffer", "@choice.compat"),
    ])),
    field("scene_cut", Group::FrameGen, FG, "scene_cut", ON_OFF),
    field("fallback", Group::Quality, SR, "fallback", Control::Choice(&[
        ("nvidia", "DLSS"), ("none", "@choice.nothing"),
    ])),
    field("resample", Group::Quality, SR, "resample", ON_OFF),
    field("path", Group::Advanced, FG, "path", Control::Choice(&[
        ("auto", "@choice.auto"), ("coopmat", "coopmat"), ("packed", "packed"), ("dp4a", "dp4a"),
        ("portable", "portable"), ("portable-linalg", "portable-linalg"), ("portable-xmx", "portable-xmx"),
        ("portable-xmx8", "portable-xmx8"),
    ])),
    field("nits_per_unit", Group::Advanced, FG, "nits_per_unit", Control::Slider { min: 40., max: 500., step: 10. }),
    field("auto_dumps", Group::Advanced, BOTH, "auto_dumps", ON_OFF),
    Field {
        group: Group::Advanced,
        ..opti("fps_limit", "Framerate", "FramerateLimit", Control::Slider { min: 0., max: 360., step: 1. })
    },
    field("capture_frames", Group::Advanced, BOTH, "capture_frames", Control::Slider { min: 1., max: 60., step: 1. }),
    field("record_dir", Group::Advanced, BOTH, "record_dir", Control::Folder),
    upscaling(opti("dx12", "Upscalers", "Dx12Upscaler", Control::Choice(&[
        ("auto", "@choice.auto"), APEX, ("dlss", "DLSS"), ("ffx", "FSR 3 / FSR 4"), ("fsr22", "FSR 2.2"),
        ("fsr21", "FSR 2.1"), ("xess", "XeSS"),
    ]))),
    upscaling(opti("dx11", "Upscalers", "Dx11Upscaler", Control::Choice(&[
        ("auto", "@choice.auto"), ("fsr22", "fsr22"), ("fsr31", "fsr31"), ("xess", "xess"), ("xess_12", "xess_12"),
        ("fsr21_12", "fsr21_12"), ("fsr22_12", "fsr22_12"), ("ffx_12", "ffx_12"), ("dlss", "DLSS"),
    ]))),
    upscaling(opti("vulkan", "Upscalers", "VulkanUpscaler", Control::Choice(&[
        ("auto", "@choice.auto"), APEX, ("fsr21", "fsr21"), ("fsr22", "fsr22"), ("ffx", "ffx"), ("xess", "xess"),
        ("fsr21_12", "fsr21_12"), ("ffx_12", "ffx_12"), ("dlss", "DLSS"),
    ]))),
    // The package ships with these off: ANR then only answers to DLSS.
    opti("fsr_input", "Inputs", "EnableFfxInputs", Control::Toggle { on: "true", off: "false" }),
    upscaling(opti("fg_input", "FrameGen", "FGInput", Control::Choice(&[
        ("auto", "@choice.auto"), ("nofg", "nofg"), ("dlssg", "dlssg"), ("nvngxfg", "nvngxfg"), ("fsrfg", "fsrfg"),
        ("upscaler", "upscaler"), ("fsrfg30", "fsrfg30"), ("xefg", "xefg"),
    ]))),
    upscaling(opti("fg_output", "FrameGen", "FGOutput", Control::Choice(&[
        ("auto", "@choice.auto"), ("nofg", "nofg"), ("fsrfg", "fsrfg"), ("xefg", "xefg"), ("dlssg", "dlssg"),
        ("flipmeter", "flipmeter"),
    ]))),
    upscaling(opti("fg_replacement", "FrameGen", "FGNvngxReplacement", Control::Choice(&[
        ("auto", "@choice.auto"), ("None", "@choice.nothing"), APEX, ("Nukems", "Nukems"), ("Arturs", "Arturs"),
        ("FFX", "FFX"), ("Combo", "Combo"),
    ]))),
    opti("depth_copy", "NvngxFG", "MakeDepthCopy", Control::Toggle { on: "true", off: "false" }),
    opti("own_dlss", "NvApi", "DisableOTA", Control::Toggle { on: "true", off: "false" }),
    opti("unreal_dx12", "Spoofing", "UEIntelAtomics", Control::Toggle { on: "true", off: "false" }),
    opti("sharpness_override", "Sharpness", "OverrideSharpness", Control::Toggle { on: "true", off: "false" }),
    opti("sharpness", "Sharpness", "Sharpness", Control::Slider { min: 0., max: 1., step: 0.05 }),
];

impl Field {
    /// Whether the option means something on a card of this PCI vendor.
    pub fn suits(&self, vendor: Option<u32>) -> bool {
        match self.id {
            // AMD's Windows driver may corrupt the depth a game shares: no other card needs the copy.
            "depth_copy" => vendor == Some(gpu::AMD),
            // It falls back to NVIDIA's own DLSS.
            "fallback" => vendor.is_none_or(|v| v == gpu::NVIDIA),
            // Only NVIDIA's driver downloads other versions of DLSS.
            "own_dlss" => vendor == Some(gpu::NVIDIA),
            // Unreal Engine needs 64-bit atomics, which Intel's driver only turns on for a program that asks.
            "unreal_dx12" => vendor == Some(gpu::INTEL),
            _ => true,
        }
    }

    /// The same for one choice of the option.
    pub fn offers(&self, choice: &str, vendor: Option<u32>) -> bool {
        // Only tells what is set already: nobody picks it.
        if choice.starts_with("limit") {
            return false;
        }
        let only = match choice {
            "dlss" => gpu::NVIDIA,
            // In DirectX 11, XeSS itself only runs on Intel; `xess_12` goes through DirectX 12.
            "xess" if self.id == "dx11" => gpu::INTEL,
            // Instructions of Intel's matrix units.
            "portable-xmx" | "portable-xmx8" => gpu::INTEL,
            // Frame pacing by AMD's driver.
            "flipmeter" => gpu::AMD,
            _ => return true,
        };
        vendor.is_none_or(|v| v == only)
    }

    /// Locale key of the text about the option. On some cards there is more to say.
    pub fn help(&self, card: Option<&Card>) -> String {
        let more = match (self.id, card) {
            // ANR's issue 126: far slower there than DLSS.
            ("sr", Some(card)) if card.is_rtx_20() => "_rtx_20",
            // ANR's issue 103: 43 ms of latency became 28 ms. On a Radeon the same can stutter (issue 100).
            ("fps_limit", Some(card)) if card.vendor != gpu::AMD => "_latency",
            _ => "",
        };
        format!("field.{}.help{more}", self.id)
    }

    pub fn applies_to(&self, kind: InstallKind) -> bool {
        let applies = match self.applies {
            Applies::All => kind != InstallKind::None,
            Applies::Standalone => kind == InstallKind::Standalone,
            Applies::OptiScaler => kind.is_optiscaler(),
        };
        // ANR 1.0 only reads these keys of its own; the rest are newer.
        applies
            && (!kind.is_beta()
                || self.files == OPTI
                || matches!(self.id, "scene_cut" | "path" | "nits_per_unit"))
    }

    /// The raw value in the first file that has the key.
    pub fn read(&self, layout: &Layout) -> Option<String> {
        if self.id == "multiplier" {
            return multiplier(layout);
        }
        self.files.iter().find_map(|&file| {
            let ini = IniFile::load(layout.path(file)?).ok()?;
            let value = ini.get(self.section, self.key)?;
            Some(if value == BETA_APEX { APEX.0 } else { value }.to_owned())
        })
    }

    /// Writes a value the UI chose. Errors carry the file that could not be written.
    pub fn write(&self, layout: &Layout, value: &str) -> Result<(), (PathBuf, io::Error)> {
        if self.id == "multiplier" {
            return set_multiplier(layout, value);
        }
        let apex = APEX.0;
        let named = if value == apex && layout.is_beta() { BETA_APEX } else { value };
        let changes: Vec<(Option<&str>, &str, &str)> = match self.control {
            Control::OptiFrameGen if value == apex => {
                vec![(self.section, "FGInput", "nvngxfg"), (self.section, self.key, named)]
            }
            // 0 means "no limit", which OptiScaler spells `auto`.
            _ if self.id == "fps_limit" && value == "0" => vec![(self.section, self.key, "auto")],
            // One switch for every version of FSR.
            _ if self.id == "fsr_input" => {
                [self.key, "EnableFsr3Inputs", "EnableFsr2Inputs"].map(|key| (self.section, key, named)).to_vec()
            }
            _ => vec![(self.section, self.key, named)],
        };
        let mut done: Vec<&Path> = Vec::new();
        for &file in self.files {
            let Some(path) = layout.path(file) else { continue };
            if done.contains(&path) {
                continue;
            }
            IniFile::update(path, &changes).map_err(|e| (path.to_owned(), e))?;
            done.push(path);
        }
        Ok(())
    }
}

/// OptiScaler's override wins over what the game asks for. Without one the game picks, and a lower limit of ANR's is
/// shown with it.
fn multiplier(layout: &Layout) -> Option<String> {
    let value = |file, section, key| Some(IniFile::load(layout.path(file)?).ok()?.get(section, key)?.to_owned());
    let forced = value(File::Opti, Some("DLSSG"), "OverrideInterpolationCount");
    if let Some(count) = forced.as_ref().filter(|count| *count != "auto") {
        return Some(count.clone());
    }
    let limit = value(File::Fg, None, "max_generated");
    match limit.as_deref() {
        Some(limit @ ("1" | "2" | "3" | "4")) => Some(format!("limit{limit}")),
        _ => forced.or(limit).map(|_| "auto".to_owned()),
    }
}

/// `auto` leaves the choice to the game, a number forces it and `limit<n>` only lowers what the game may choose.
/// Only that one brings ANR's limit down: a game opened at the top lets OptiScaler's menu change a number while it runs.
fn set_multiplier(layout: &Layout, value: &str) -> Result<(), (PathBuf, io::Error)> {
    let (forced, limit) = match value.strip_prefix("limit") {
        Some(limit) => ("auto", limit),
        None => (value, "5"),
    };
    // OptiScaler's file goes last: if either write fails, the screen still shows what OptiScaler will force.
    let changes = [
        (File::Fg, None, "max_generated", limit),
        (File::Opti, Some("DLSSG"), "OverrideInterpolationCount", forced),
    ];
    for (file, section, key, value) in changes {
        if let Some(path) = layout.path(file) {
            IniFile::update(path, &[(section, key, value)]).map_err(|e| (path.to_owned(), e))?;
        }
    }
    Ok(())
}

pub fn fields(kind: InstallKind) -> impl Iterator<Item = &'static Field> {
    FIELDS.iter().filter(move |f| f.applies_to(kind))
}

/// The settings of an install, by option, to carry over to another.
pub fn settings(kind: InstallKind, layout: &Layout) -> Vec<(&'static str, String)> {
    fields(kind).filter_map(|f| Some((f.id, f.read(layout)?))).collect()
}

/// The value for an option among those of another install. The multiplier is one option for ANR on its own and
/// another behind OptiScaler.
fn carried(id: &str, settings: &[(&str, String)]) -> Option<String> {
    let find = |id: &str| settings.iter().find(|(other, _)| *other == id).map(|(_, value)| value.as_str());
    let same = find(id).map(str::to_owned);
    match id {
        // A limit stays a limit: nothing gets forced that the player did not force.
        "multiplier" => same.or_else(|| match find("max_generated")? {
            "5" => Some("auto".to_owned()),
            limit @ ("1" | "2" | "3" | "4") => Some(format!("limit{limit}")),
            _ => None,
        }),
        "max_generated" => same.or_else(|| match find("multiplier")? {
            "auto" => Some("5".to_owned()),
            // OptiScaler's menu also has off and 7X, which ANR's limit cannot say.
            value => match value.strip_prefix("limit").unwrap_or(value) {
                count @ ("1" | "2" | "3" | "4" | "5") => Some(count.to_owned()),
                _ => None,
            },
        }),
        _ => same,
    }
}

/// Writes what [`settings`] read, where this install has the same option.
pub fn restore(kind: InstallKind, layout: &Layout, settings: &[(&str, String)]) {
    for field in fields(kind) {
        let Some(value) = carried(field.id, settings) else { continue };
        let value = match (field.control, value.as_str()) {
            // On its own, ANR spells this switch as a number.
            (Control::OptiFrameGen, "0") => "None",
            (Control::OptiFrameGen, "1") => APEX.0,
            (_, value) => value,
        };
        if field.read(layout).as_deref() != Some(value)
            && let Err((path, error)) = field.write(layout, value)
        {
            log::warn!("{}: {error}", path.display());
        }
    }
}
