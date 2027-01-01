//! Downloads the official ANR release on demand and runs its own install scripts.
//! Apex's binaries carry no redistribution licence here: nothing is bundled.

use std::{
    collections::HashSet,
    fmt, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
};

use rust_i18n::t;
use sha2::{Digest, Sha256};
use ureq::ResponseExt as _;

use crate::{
    game::{self, InstallKind, Layout},
    ini::IniFile,
};

const RELEASES: &str = "https://github.com/apex-compute/ANR/releases";
/// ANR 1.0: the last frame-generation-only beta. No release follows it.
pub const BETA_TAG: &str = "FG-V.B20";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Package {
    Standalone,
    OptiScalerFull,
    OptiScalerAddon,
    BetaFull,
    BetaAddon,
}

impl Package {
    /// The package an install came from.
    pub fn of(kind: InstallKind) -> Option<Package> {
        match kind {
            InstallKind::None => None,
            InstallKind::Standalone => Some(Self::Standalone),
            InstallKind::OptiScaler => Some(Self::OptiScalerFull),
            InstallKind::OptiScalerAddon => Some(Self::OptiScalerAddon),
            InstallKind::BetaOptiScaler => Some(Self::BetaFull),
            InstallKind::BetaAddon => Some(Self::BetaAddon),
        }
    }

    pub fn is_beta(self) -> bool {
        matches!(self, Self::BetaFull | Self::BetaAddon)
    }

    pub fn suffix(self) -> &'static str {
        match self {
            Self::Standalone => "-standalone.zip",
            Self::OptiScalerFull => "-optiscaler-full.zip",
            Self::OptiScalerAddon => "-optiscaler-addon.zip",
            Self::BetaFull => "-full.zip",
            Self::BetaAddon => "-addon.zip",
        }
    }
}

#[derive(Debug)]
pub enum Error {
    /// The download does not match `SHA256SUMS.txt`.
    Hash,
    /// The official script failed; this is its stderr.
    Script(String),
    /// The game was opened, or its install changed, before the update could start.
    Busy,
    Other(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Hash => f.write_str(&t!("install.bad_hash")),
            Self::Busy => f.write_str(&t!("install.busy")),
            Self::Script(text) | Self::Other(text) => f.write_str(text),
        }
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Self::Other(e.to_string())
    }
}

impl From<ureq::Error> for Error {
    fn from(e: ureq::Error) -> Self {
        Self::Other(e.to_string())
    }
}

impl From<zip::result::ZipError> for Error {
    fn from(e: zip::result::ZipError) -> Self {
        Self::Other(e.to_string())
    }
}

pub struct Release {
    pub tag: String,
    /// The address its files are under.
    pub files: String,
}

impl Release {
    pub fn latest() -> Result<Release, Error> {
        Release::newest(RELEASES)
    }

    /// The release `package` comes from: the newest one, or the last of ANR 1.0.
    pub fn of(package: Package) -> Result<Release, Error> {
        if !package.is_beta() {
            return Release::latest();
        }
        Ok(Release { tag: BETA_TAG.to_owned(), files: format!("{RELEASES}/download/{BETA_TAG}") })
    }

    /// The newest release of a repository, from its releases page: `/latest` there leads to `/tag/<tag>`.
    /// GitHub's API says the same, but only 60 times an hour to everyone behind one address (#7).
    pub fn newest(releases: &str) -> Result<Release, Error> {
        let page = get(&format!("{releases}/latest"))?.get_uri().to_string();
        let (releases, tag) = page.split_once("/tag/").ok_or_else(|| Error::Other("no release".into()))?;
        // The tag names a cache folder.
        if tag.contains(['/', '\\']) || tag.starts_with('.') {
            return Err(Error::Other(format!("unexpected tag {tag}")));
        }
        Ok(Release { tag: tag.to_owned(), files: format!("{releases}/download/{tag}") })
    }

    /// The name of one file, and the hash it must have. `SHA256SUMS.txt` lists them all.
    fn asset(&self, matches: impl Fn(&str) -> bool) -> Result<(String, String), Error> {
        let sums = get(&format!("{}/SHA256SUMS.txt", self.files))?.into_body().read_to_string()?;
        sums.lines()
            .filter_map(|l| l.split_once(char::is_whitespace))
            .map(|(hash, name)| (name.trim().trim_start_matches('*'), hash))
            // The name becomes a path.
            .find(|(name, _)| matches(name) && !name.contains(['/', '\\']))
            .map(|(name, hash)| (name.to_owned(), hash.to_owned()))
            .ok_or_else(|| Error::Other("asset missing".into()))
    }

    /// Downloads, verifies and extracts one package; returns its folder. `progress` gets 0.0 to 1.0.
    pub fn fetch(&self, package: Package, progress: impl FnMut(f32)) -> Result<PathBuf, Error> {
        let (name, expected) = self.asset(|n| n.starts_with("anr-") && n.ends_with(package.suffix()))?;
        let dir = cache_dir().join(&self.tag);
        let dest = dir.join(name.trim_end_matches(".zip"));
        if dest.join("uninstall.ps1").is_file() {
            return Ok(dest);
        }
        fs::create_dir_all(&dir)?;
        let zip = dir.join(&name);
        self.download(&name, &zip, progress)?;
        verify_and_extract(&zip, &expected, &dest)?;
        fs::remove_file(&zip)?;
        Ok(dest)
    }

    /// Saves one asset to `dest`.
    fn download(&self, name: &str, dest: &Path, mut progress: impl FnMut(f32)) -> Result<(), Error> {
        let response = get(&format!("{}/{name}", self.files))?;
        let total = response.body().content_length().unwrap_or(0);
        let mut body = response.into_body().into_reader();
        let mut file = fs::File::create(dest)?;
        let mut buffer = vec![0; 256 << 10];
        let mut done = 0u64;
        loop {
            let n = body.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            file.write_all(&buffer[..n])?;
            done += n as u64;
            if total > 0 {
                progress(done as f32 / total as f32);
            }
        }
        Ok(())
    }

    /// Downloads one asset to `dest`, keeping it only when its hash is right.
    pub fn fetch_file(&self, name: &str, dest: &Path) -> Result<(), Error> {
        let (name, expected) = self.asset(|n| n == name)?;
        self.download(&name, dest, |_| {})?;
        verify(dest, &expected)
    }
}

fn get(url: &str) -> Result<ureq::http::Response<ureq::Body>, Error> {
    Ok(ureq::get(url).header("User-Agent", "anr-companion").call()?)
}

/// One install, update or removal at a time: they share the downloads and may share a game.
pub fn turn() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Deletes the downloads of every release not in `keep`.
pub fn prune(keep: &HashSet<String>) {
    for entry in fs::read_dir(cache_dir()).into_iter().flatten().flatten() {
        if !keep.contains(&*entry.file_name().to_string_lossy()) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

pub fn cache_dir() -> PathBuf {
    dirs::data_local_dir().unwrap_or_default().join("ANR Companion/packages")
}

fn sha256(path: &Path) -> io::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 256 << 10];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            return Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect());
        }
        hasher.update(&buffer[..n]);
    }
}

/// A bad download is deleted.
fn verify(file: &Path, expected: &str) -> Result<(), Error> {
    if !sha256(file)?.eq_ignore_ascii_case(expected) {
        fs::remove_file(file)?;
        return Err(Error::Hash);
    }
    Ok(())
}

/// Extracts `zip` into `dest` only when its hash is right. A bad download is deleted.
pub fn verify_and_extract(zip: &Path, expected: &str, dest: &Path) -> Result<(), Error> {
    verify(zip, expected)?;
    let mut archive = zip::ZipArchive::new(fs::File::open(zip)?)?;
    // Refuse the whole package before writing anything if one entry would escape.
    for i in 0..archive.len() {
        let entry = archive.by_index_raw(i)?;
        if entry.enclosed_name().is_none() {
            return Err(Error::Other(format!("unsafe path in package: entry {i}")));
        }
    }
    let mut partial = dest.as_os_str().to_owned();
    partial.push(".partial");
    let partial = PathBuf::from(partial);
    let _ = fs::remove_dir_all(&partial);
    archive.extract(&partial)?;
    let _ = fs::remove_dir_all(dest);
    fs::rename(&partial, dest)?;
    Ok(())
}

/// Runs `install` or `uninstall` of an extracted package, windowless: the `.ps1` on Windows, the `.sh` elsewhere.
/// The scripts back up, keep the user's `.ini` and refuse a running game. `proxy` is the name OptiScaler takes.
pub fn run_script(package: &Path, script: &str, exe_dir: &Path, proxy: Option<&str>) -> Result<(), Error> {
    #[cfg(windows)]
    let mut command = {
        let mut command = Command::new("powershell");
        command
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(package.join(format!("{script}.ps1")))
            .arg("-Game")
            .arg(exe_dir);
        if let Some(proxy) = proxy {
            command.args(["-Proxy", proxy]);
        }
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000); // CREATE_NO_WINDOW
        command
    };
    #[cfg(not(windows))]
    let mut command = {
        let mut command = Command::new("sh");
        command.arg(package.join(format!("{script}.sh"))).arg(exe_dir).args(proxy);
        command
    };
    let output = command.output()?;
    if output.status.success() {
        return Ok(());
    }
    // The shell scripts say what went wrong on stdout.
    let said = [&output.stderr, &output.stdout].map(|text| String::from_utf8_lossy(text).trim().to_owned());
    let [errors, printed] = said;
    Err(Error::Script(if errors.is_empty() { printed } else { errors }))
}

/// What to change in one game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// What goes into the game's folder, and the name OptiScaler takes there. `None` only removes.
    pub install: Option<(Package, Option<&'static str>)>,
    /// Folders to take ANR out of: of the first one, the settings go to the new install.
    pub remove: Vec<PathBuf>,
}

impl Plan {
    /// Returns the installed release. `progress` is in permille; 1000 once files change.
    pub fn carry_out(&self, exe_dir: &Path, root: &Path, progress: &AtomicU32) -> Result<Option<String>, Error> {
        let fetch = |package| {
            let release = Release::of(package)?;
            let folder = release.fetch(package, |p| progress.store((p * 999.) as u32, Ordering::Relaxed))?;
            Ok::<_, Error>((release.tag, folder))
        };
        // Everything is here before anything changes.
        let mut old = Vec::new();
        for dir in &self.remove {
            let kind = game::install_kind(dir);
            if let Some(package) = Package::of(kind) {
                old.push((dir, kind, fetch(package)?.1));
            }
        }
        let new = self.install.map(|(package, proxy)| Ok::<_, Error>((package, proxy, fetch(package)?))).transpose()?;
        if game::is_open(root) {
            return Err(Error::Busy);
        }
        progress.store(1000, Ordering::Relaxed);

        let settings = old.first().map(|(dir, kind, _)| game::settings(*kind, &Layout::of(dir, *kind)));
        // Two OptiScalers do not fit in one folder. Anything else leaves only once its replacement is in.
        let (before, after): (Vec<_>, Vec<_>) = old
            .into_iter()
            .partition(|(dir, kind, _)| new.is_none() || (dir.as_path() == exe_dir && kind.is_optiscaler()));
        for (dir, _, folder) in &before {
            run_script(folder, "uninstall", dir, None)?;
        }
        let Some((package, proxy, (tag, folder))) = new else { return Ok(None) };
        run_script(&folder, "install", exe_dir, proxy)?;
        for (dir, _, folder) in &after {
            run_script(folder, "uninstall", dir, None)?;
        }

        let kind = game::install_kind(exe_dir);
        let layout = Layout::of(exe_dir, kind);
        if let Some(path) = layout.opti.as_deref().filter(|_| package == Package::OptiScalerFull) {
            // The package only turns ANR on for DirectX 12.
            IniFile::update(path, &[(Some("Upscalers"), "VulkanUpscaler", game::APEX.0)])?;
        }
        game::restore(kind, &layout, &settings.unwrap_or_default());
        Ok(Some(tag))
    }
}

/// Brings an install to the release in `package`, keeping its settings. `installed` is the release it has now.
pub fn update(package: &Path, kind: InstallKind, exe_dir: &Path, installed: Option<&str>) -> Result<(), Error> {
    let stock = installed
        .filter(|_| kind == InstallKind::OptiScaler)
        .and_then(|tag| fs::read_dir(cache_dir().join(tag)).ok())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path().join("game/OptiScaler.ini"))
        .find(|p| p.is_file());
    // The shell script would move OptiScaler to `dxgi.dll` and leave the old copy; the `.ps1` reads the record.
    let proxy = game::entry(exe_dir, kind)
        .filter(|_| cfg!(not(windows)) && matches!(kind, InstallKind::OptiScaler | InstallKind::BetaOptiScaler));
    replace(kind, exe_dir, stock.as_deref(), || run_script(package, "install", exe_dir, proxy.as_deref()))
}

/// Runs `install` over an existing install. If it fails, every file goes back to how it was.
///
/// The official scripts keep ANR's own `.ini` files but reset `OptiScaler.ini`, so its values are written again.
/// `stock` is that file as the old release shipped it: what the user never changed follows the new release.
pub fn replace(
    kind: InstallKind,
    exe_dir: &Path,
    stock: Option<&Path>,
    install: impl FnOnce() -> Result<(), Error>,
) -> Result<(), Error> {
    let layout = Layout::of(exe_dir, kind);
    let mut files = match kind {
        InstallKind::None => Vec::new(),
        InstallKind::Standalone => vec![exe_dir.join("_nvngx.dll"), exe_dir.join("anr")],
        // OptiScaler loads under one of these names.
        InstallKind::OptiScaler | InstallKind::BetaOptiScaler => {
            let names = ["OptiScaler", "dxgi.dll", "winmm.dll", "version.dll"];
            names.iter().filter_map(|name| game::any_case(exe_dir, name)).collect()
        }
        // `<add-on>/dlss/anr_sr.ini`, or `<add-on>/dlssg/nr_fg.ini`
        InstallKind::OptiScalerAddon | InstallKind::BetaAddon => {
            layout.sr.iter().chain(&layout.fg).take(1).filter_map(|p| p.ancestors().nth(2)).map(Path::to_owned).collect()
        }
    };
    files.extend(layout.opti.clone());
    files.retain(|f| f.exists());

    let settings = layout.opti.as_deref().map(IniFile::load).transpose()?;
    let stock = stock.map(IniFile::load).transpose()?;
    // ponytail: a power cut halfway leaves this copy in %TEMP% for a person to restore, not the app.
    let safe = std::env::temp_dir().join(format!("anr-companion-before-{}", std::process::id()));
    let _ = fs::remove_dir_all(&safe);
    let copies: Vec<PathBuf> = (0..files.len()).map(|i| safe.join(i.to_string())).collect();
    fs::create_dir_all(&safe)?;
    if let Err(error) = files.iter().zip(&copies).try_for_each(|(file, copy)| set_aside(file, copy)) {
        let _ = fs::remove_dir_all(&safe);
        return Err(error.into());
    }

    let result = install().and_then(|()| {
        if let (Some(path), Some(settings)) = (&layout.opti, &settings) {
            IniFile::update(path, &settings.changes_from(stock.as_ref()))?;
        }
        Ok(())
    });
    if let Err(error) = &result
        && let Err(lost) = files.iter().zip(&copies).try_for_each(|(file, copy)| put_back(copy, file))
    {
        return Err(Error::Other(t!("update.not_restored", error = error, lost = lost, copy = safe.display()).into_owned()));
    }
    let _ = fs::remove_dir_all(&safe);
    result
}

/// Copies a file or folder. Fails when a file is in use or protected: better now than halfway through replacing it.
fn set_aside(from: &Path, to: &Path) -> io::Result<()> {
    if from.is_dir() {
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            set_aside(&entry.path(), &to.join(entry.file_name()))?;
        }
        return Ok(());
    }
    let named = |e: io::Error| io::Error::new(e.kind(), format!("{}: {e}", from.display()));
    fs::OpenOptions::new().append(true).open(from).map_err(named)?;
    fs::copy(from, to).map(drop).map_err(named)
}

/// Copies back what is missing or different, and touches nothing else.
fn put_back(from: &Path, to: &Path) -> io::Result<()> {
    if from.is_dir() {
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            put_back(&entry.path(), &to.join(entry.file_name()))?;
        }
        return Ok(());
    }
    if fs::read(to).is_ok_and(|now| fs::read(from).is_ok_and(|before| before == now)) {
        return Ok(());
    }
    fs::copy(from, to).map(drop)
}
