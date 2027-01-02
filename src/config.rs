//! The app's own settings. Game options are never copied here: the `.ini` files own them.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::hotkeys::Shortcuts;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    #[serde(rename = "system")]
    System,
    #[serde(rename = "pt-BR")]
    PtBr,
    #[serde(rename = "de")]
    De,
    #[default]
    #[serde(rename = "en")]
    En,
}

impl Language {
    pub fn locale(self) -> &'static str {
        match self {
            Self::PtBr => "pt-BR",
            Self::De => "de",
            Self::En => "en",
            Self::System => match sys_locale::get_locale().as_deref().and_then(|l| l.get(..2)) {
                Some("pt") => "pt-BR",
                Some("de") => "de",
                _ => "en",
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HudStyle {
    Minimal,
    #[default]
    Pill,
    Card,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Position {
    TopLeft,
    TopCenter,
    #[default]
    TopRight,
    MiddleLeft,
    MiddleRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

impl Position {
    /// The 3×3 grid, row by row, without its centre.
    pub const GRID: [Option<Position>; 9] = [
        Some(Self::TopLeft),
        Some(Self::TopCenter),
        Some(Self::TopRight),
        Some(Self::MiddleLeft),
        None,
        Some(Self::MiddleRight),
        Some(Self::BottomLeft),
        Some(Self::BottomCenter),
        Some(Self::BottomRight),
    ];

    /// Placement along each axis: 0 start, 1 middle, 2 end.
    pub fn anchor(self) -> (u8, u8) {
        let i = Self::GRID.iter().position(|p| *p == Some(self)).unwrap_or(2) as u8;
        (i % 3, i / 3)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Accent {
    #[default]
    White,
    Yellow,
    Orange,
    Purple,
    Blue,
    Green,
}

impl Accent {
    pub const ALL: [Accent; 6] = [Self::White, Self::Yellow, Self::Orange, Self::Purple, Self::Blue, Self::Green];
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hud {
    /// The user turned the overlay off, with its key, the tray or a style named “Hidden”.
    pub hidden: bool,
    pub style: HudStyle,
    pub position: Position,
    /// Percent.
    pub scale: u32,
    /// Percent.
    pub opacity: u32,
    pub accent: Accent,
    pub fps: bool,
    pub multiplier: bool,
    pub cost: bool,
    pub resolution: bool,
    pub chart: bool,
    /// Load, temperature and power of the card.
    pub gpu: bool,
}

impl Default for Hud {
    fn default() -> Self {
        Hud {
            hidden: false,
            style: HudStyle::Pill,
            position: Position::TopRight,
            scale: 100,
            // Nothing blurs the game behind it, so it has to be dark enough to read on its own.
            opacity: 85,
            accent: Accent::White,
            fps: true,
            multiplier: true,
            cost: true,
            resolution: true,
            chart: true,
            gpu: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ManualGame {
    pub name: String,
    pub root: PathBuf,
    /// Set when the user changed the detected `.exe` folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exe_dir: Option<PathBuf>,
}

/// `.ini` file name → key → value as it was before the app took the overlay over.
pub type Saved = BTreeMap<String, BTreeMap<String, String>>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameConfig {
    pub hud_enabled: bool,
    /// ANR release this app installed here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Whether it used DirectX 12 or Vulkan the last time it ran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modern_api: Option<bool>,
    /// Where the game really runs from, when it is not the folder its files suggest.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exe_dir: Option<PathBuf>,
    /// The cover the user chose: a file in the app's own folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
    /// ANR's library was seen loaded in it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub loads: bool,
    /// The Wine prefix it was seen running in, on Linux.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefix: Option<PathBuf>,
    /// The library this app told that prefix to prefer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dll_override: Option<String>,
    /// Names OptiScaler tried here that the game never loaded.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub refused: Vec<String>,
    #[serde(skip_serializing_if = "Saved::is_empty")]
    pub saved: Saved,
}

impl Default for GameConfig {
    fn default() -> Self {
        GameConfig {
            hud_enabled: true,
            version: None,
            modern_api: None,
            exe_dir: None,
            cover: None,
            loads: false,
            prefix: None,
            dll_override: None,
            refused: Vec::new(),
            saved: Saved::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub language: Language,
    pub start_with_windows: bool,
    /// A controller opens the menu and moves around in it.
    pub controller: bool,
    /// Update ANR in the games by itself.
    pub auto_update: bool,
    /// Update the app itself.
    pub auto_update_app: bool,
    /// Send errors to the developer. Only the user turns it on.
    pub send_errors: bool,
    pub tray_notice_shown: bool,
    /// The tour was seen. A settings file from before there was one belongs to somebody who knows the app.
    #[serde(default = "seen")]
    pub onboarded: bool,
    // Older settings have no marker. A fresh install starts with the tour instead.
    #[serde(default)]
    pub seen_version: String,
    pub shortcuts: Shortcuts,
    pub hud: Hud,
    pub manual_games: Vec<ManualGame>,
    pub games: BTreeMap<String, GameConfig>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            language: Language::default(),
            start_with_windows: false,
            controller: true,
            auto_update: true,
            auto_update_app: true,
            send_errors: false,
            tray_notice_shown: false,
            onboarded: false,
            seen_version: crate::selfupdate::VERSION.into(),
            shortcuts: Shortcuts::default(),
            hud: Hud::default(),
            manual_games: Vec::new(),
            games: BTreeMap::new(),
        }
    }
}

fn seen() -> bool {
    true
}

impl Config {
    pub fn default_path() -> PathBuf {
        dirs::config_dir().unwrap_or_default().join("ANR Companion/config.toml")
    }

    /// The flag is true when the file was invalid and set aside as `config.invalid.toml`.
    pub fn load(path: &Path) -> (Config, bool) {
        let Ok(text) = fs::read_to_string(path) else { return (Config::default(), false) };
        match toml::from_str(&text) {
            Ok(config) => (config, false),
            Err(error) => {
                log::warn!("{}: {error}", path.display());
                let _ = fs::rename(path, path.with_file_name("config.invalid.toml"));
                (Config::default(), true)
            }
        }
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let text = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        crate::ini::write_atomic(path, text.as_bytes())
    }
}
