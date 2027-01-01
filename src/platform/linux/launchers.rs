//! The games of Heroic, Lutris and Bottles, and the ones added to Steam by hand. Read from the files each launcher
//! keeps, which also tell the Wine prefix, how to start the game and where its cover is.

use std::{
    fs,
    path::{Path, PathBuf},
};

use serde_json::Value;
use steamlocate::SteamDir;

use super::process::outside;
use crate::{
    covers,
    game::{Game, is_helper},
};

pub const STEAM: &str = "com.valvesoftware.Steam";
const HEROIC: &str = "com.heroicgameslauncher.hgl";
const LUTRIS: &str = "net.lutris.Lutris";
const BOTTLES: &str = "com.usebottles.bottles";
/// Folders where many programs lie side by side: none is one game.
const SHARED: [&str; 6] = ["drive_c", "games", "desktop", "downloads", "program files", "program files (x86)"];

/// Where one launcher keeps its files. `app` is its Flatpak's name, when it is one.
struct Place<'a> {
    app: Option<&'a str>,
    home: &'a Path,
    config: PathBuf,
    data: PathBuf,
}

impl Place<'_> {
    fn path(&self, path: &str) -> PathBuf {
        let path = path.strip_prefix("~/").map_or_else(|| path.into(), |rest| self.home.join(rest));
        self.app.map_or(path.clone(), |app| outside(app, self.home, &path))
    }

    /// `prefix` may be Proton's, which has the real one inside.
    fn game(
        &self,
        name: &str,
        root: &Path,
        prefix: Option<PathBuf>,
        launch: Vec<String>,
        cover: Option<PathBuf>,
    ) -> Option<Game> {
        let shared = |folder: &Path| {
            folder.file_name().is_some_and(|name| SHARED.iter().any(|shared| name.eq_ignore_ascii_case(shared)))
        };
        // Processes show resolved paths. A shared folder may be a link to one with another name.
        let (given, root) = (root, fs::canonicalize(root).ok()?);
        // The desktop and the downloads by the names the system gives them, which may be translated.
        let users = [dirs::desktop_dir(), dirs::download_dir()].into_iter().flatten();
        let users = users.filter_map(|folder| fs::canonicalize(folder).ok()).any(|folder| folder == root);
        // A program straight in the home folder or a shared one would make all of it one game.
        let home = fs::canonicalize(self.home).ok()?;
        if home.starts_with(&root) || shared(given) || shared(&root) || users {
            return None;
        }
        let mut game = Game::inspect(None, name.to_owned(), root, None, false)?;
        (game.prefix, game.launch, game.cover) = (prefix, launch, cover);
        Some(game)
    }
}

/// The game's whole folder, from its `.exe`: Unreal keeps the real one two folders down, or three with its engine
/// beside the game.
fn root_of(exe: &Path) -> Option<&Path> {
    let windows = exe.extension().is_some_and(|end| end.eq_ignore_ascii_case("exe"));
    let folder = exe.parent().filter(|_| windows && !is_helper(exe))?;
    let unreal = ["Binaries/Win64", "Binaries/WinGDK"].iter().any(|end| folder.ends_with(end));
    if !unreal {
        return Some(folder);
    }
    let outer = folder.ancestors().nth(3).filter(|outer| outer.join("Engine").is_dir());
    outer.or_else(|| folder.ancestors().nth(2))
}

/// What does not exist or cannot be read is `Null`, and everything in it too.
fn json(path: &Path) -> Value {
    fs::read(path).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

fn yaml(path: &Path) -> Value {
    fs::read_to_string(path).ok().and_then(|text| serde_saphyr::from_str(&text).ok()).unwrap_or_default()
}

fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn heroic(place: &Place) -> Vec<Game> {
    let folder = place.config.join("heroic");
    let read = |file: &str| json(&folder.join(file));
    let mut games = Vec::new();
    // It names the pictures it downloaded after their address, and asks Epic for them in one size.
    let cover = |address: &str| {
        if let Some(own) = address.strip_prefix("file://") {
            return Some(place.path(own)).filter(|path| path.is_file());
        }
        let addresses = [format!("{address}?h=400&resize=1&w=300"), address.to_owned()];
        addresses.iter().map(|address| folder.join("images-cache").join(covers::hash(address))).find(|p| p.is_file())
    };
    let mut add = |runner: &str, id: &Value, title: &Value, art: &Value, root: Option<PathBuf>| {
        let (Some(id), Some(root)) = (id.as_str(), root) else { return };
        let name = title.as_str().or_else(|| root.file_name()?.to_str()).unwrap_or(id);
        let prefix = read(&format!("GamesConfig/{id}.json"))[id]["winePrefix"].as_str().map(|p| place.path(p));
        let launch = vec![format!("heroic://launch/{runner}/{id}")];
        games.extend(place.game(name, &root, prefix, launch, art.as_str().and_then(cover)));
    };
    let folder_of = |path: &Value| path.as_str().map(|path| place.path(path));

    // What is installed, and what the library says of it, are in files apart.
    let known = |library: &Value, id: &Value| {
        list(library).find(|game| game["app_name"] == *id).cloned().unwrap_or_default()
    };
    let epic = read("legendaryConfig/legendary/installed.json");
    let library = read("store_cache/legendary_library.json");
    for game in epic.as_object().into_iter().flat_map(|games| games.values()).filter(|game| game["is_dlc"] != true) {
        let art = &known(&library["library"], &game["app_name"])["art_square"];
        add("legendary", &game["app_name"], &game["title"], art, folder_of(&game["install_path"]));
    }
    for store in ["gog", "zoom"] {
        let library = read(&format!("store_cache/{store}_library.json"));
        let installed = read(&format!("{store}_store/installed.json"));
        for game in list(&installed["installed"]).filter(|game| game["is_dlc"] != true) {
            let id = &game["appName"];
            let about = known(&library["games"], id);
            add(store, id, &about["title"], &about["art_square"], folder_of(&game["install_path"]));
        }
    }
    let library = read("store_cache/nile_library.json");
    for game in list(&read("nile_config/nile/installed.json")) {
        let about = known(&library["library"], &game["id"]);
        add("nile", &game["id"], &about["title"], &about["art_square"], folder_of(&game["path"]));
    }
    for game in list(&read("sideload_apps/library.json")["games"]) {
        let exe = folder_of(&game["install"]["executable"]);
        let root = exe.as_deref().and_then(root_of).map(Path::to_owned);
        add("sideload", &game["app_name"], &game["title"], &game["art_square"], root);
    }
    games
}

/// `the-witcher-3` as a name: Lutris keeps the real one in a database.
fn title_of(slug: &str) -> String {
    let words = slug.split('-').filter(|word| !word.is_empty()).map(|word| {
        let (first, rest) = word.split_at(word.chars().next().map_or(0, char::len_utf8));
        first.to_uppercase() + rest
    });
    words.collect::<Vec<_>>().join(" ")
}

fn lutris(place: &Place) -> Vec<Game> {
    // It moved from the first folder to the second, and stays where it already was.
    let folders = [&place.config, &place.data].map(|folder| folder.join("lutris/games"));
    let files = folders.iter().filter_map(|folder| fs::read_dir(folder).ok()).flatten().flatten().map(|f| f.path());
    let game = |file: PathBuf| {
        let config = yaml(&file);
        // `<slug>-<time>.yml`
        let slug = config["game_slug"].as_str().or_else(|| Some(file.file_stem()?.to_str()?.rsplit_once('-')?.0))?;
        let prefix = config["game"]["prefix"].as_str().map(|path| place.path(path));
        let exe = place.path(config["game"]["exe"].as_str()?);
        // Relative to the game's folder, which only the database has: the prefix is where it usually is.
        let exe = prefix.as_ref().map_or(exe.clone(), |prefix| prefix.join(exe));
        let name = config["name"].as_str().map_or_else(|| title_of(slug), str::to_owned);
        let cover = Some(place.data.join(format!("lutris/coverart/{slug}.jpg"))).filter(|path| path.is_file());
        place.game(&name, root_of(&exe)?, prefix, vec![format!("lutris:rungame/{slug}")], cover)
    };
    files.filter_map(game).collect()
}

fn bottles(place: &Place) -> Vec<Game> {
    let mut games = Vec::new();
    // Only the programs in its library have a cover, in a folder of their bottle.
    let library = yaml(&place.data.join("bottles/library.yml"));
    let cover = |bottle: &Path, owner: &str, name: &str| {
        let mut entries = library.as_object()?.values();
        let entry = entries.find(|entry| entry["name"] == name && entry["bottle"]["name"] == owner)?;
        let file = Path::new(entry["thumbnail"].as_str()?.strip_prefix("grid:")?).file_name()?;
        Some(bottle.join("grids").join(file)).filter(|path| path.is_file())
    };
    for folder in fs::read_dir(place.data.join("bottles/bottles")).into_iter().flatten().flatten() {
        // A bottle kept elsewhere leaves only its address here.
        let moved = yaml(&folder.path().join("placeholder.yml"))["Path"].as_str().map(|path| place.path(path));
        let bottle = moved.unwrap_or_else(|| folder.path());
        let config = yaml(&bottle.join("bottle.yml"));
        let programs = config["External_Programs"].as_object().into_iter().flat_map(|programs| programs.values());
        for program in programs.filter(|program| program["removed"] != true) {
            let (Some(owner), Some(name), Some(path)) =
                (config["Name"].as_str(), program["name"].as_str(), program["path"].as_str())
            else {
                continue;
            };
            let exe = match path.strip_prefix("C:\\") {
                Some(rest) => bottle.join("drive_c").join(rest.replace('\\', "/")),
                None => place.path(path),
            };
            let Some(root) = root_of(&exe) else { continue };
            let run: &[&str] = match place.app {
                Some(app) => &["flatpak", "run", "--command=bottles-cli", app],
                None => &["bottles-cli"],
            };
            let launch = run.iter().chain(&["run", "-b", owner, "-p", name]).map(|&part| part.to_owned()).collect();
            games.extend(place.game(name, root, Some(bottle.clone()), launch, cover(&bottle, owner, name)));
        }
    }
    games
}

/// Everything the launchers of this user have installed.
pub fn launcher_games() -> Vec<Game> {
    let (Some(home), Some(config), Some(data)) = (dirs::home_dir(), dirs::config_dir(), dirs::data_dir()) else {
        return Vec::new();
    };
    games_of(&home, &config, &data)
}

/// Each launcher as a package of the system and as a Flatpak.
pub fn games_of(home: &Path, config: &Path, data: &Path) -> Vec<Game> {
    let mut games = Vec::new();
    for (app, read) in [(HEROIC, heroic as fn(&Place) -> Vec<Game>), (LUTRIS, lutris), (BOTTLES, bottles)] {
        let own = home.join(".var/app").join(app);
        games.extend(read(&Place { app: None, home, config: config.into(), data: data.into() }));
        games.extend(read(&Place { app: Some(app), home, config: own.join("config"), data: own.join("data") }));
    }
    games
}

/// `Some` when these are the files of the Flatpak's Steam, which has its own names for them. Its `.steam` links are
/// written for inside the sandbox, and from outside may lead to the system's Steam.
fn sandbox(steam: &SteamDir, home: &Path) -> Option<&'static str> {
    let named = steam.path().components().any(|part| part.as_os_str() == STEAM);
    let real = |path: &Path| fs::canonicalize(path).ok();
    (named && real(steam.path()) != real(&home.join(".local/share/Steam"))).then_some(STEAM)
}

/// The library folders of a Steam, where they are for everybody else.
pub fn libraries(steam: &SteamDir, home: &Path) -> Vec<PathBuf> {
    let paths = steam.library_paths().unwrap_or_default();
    match sandbox(steam, home) {
        Some(app) => paths.iter().map(|path| outside(app, home, path)).collect(),
        None => paths,
    }
}

/// The Windows games somebody added to Steam by hand.
pub fn shortcuts(steam: &SteamDir, home: &Path) -> Vec<Game> {
    let app = sandbox(steam, home);
    let place = Place { app, home, config: PathBuf::new(), data: PathBuf::new() };
    let game = |shortcut: steamlocate::Shortcut| {
        let exe = place.path(shortcut.executable.trim_matches('"'));
        let id = shortcut.app_id;
        let prefix = steam.path().join(format!("steamapps/compatdata/{id}"));
        // Steam wants a longer number for what is not from its store.
        let address = format!("steam://rungameid/{}", u64::from(id) << 32 | 0x0200_0000);
        let cover = covers::of_steam(steam.path(), id);
        place.game(&shortcut.app_name, root_of(&exe)?, Some(prefix), vec![address], cover)
    };
    steam.shortcuts().into_iter().flatten().flatten().filter_map(game).collect()
}
