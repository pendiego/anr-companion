//! Shortcuts, how each program spells them, and handing the overlay over from the DLL to the app.

use std::{collections::BTreeMap, io, path::PathBuf};

use serde::{Deserialize, Serialize};

use crate::{
    config::Saved,
    game::{InstallKind, Layout},
    ini::IniFile,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    ToggleHud,
    OpenMenu,
    Record,
    Capture,
    Compare,
    OptiMenu,
}

impl Action {
    pub const ALL: [Action; 6] =
        [Self::ToggleHud, Self::OpenMenu, Self::Record, Self::Capture, Self::Compare, Self::OptiMenu];

    /// Locale key.
    pub fn id(self) -> &'static str {
        match self {
            Self::ToggleHud => "toggle_hud",
            Self::OpenMenu => "open_menu",
            Self::Record => "record",
            Self::Capture => "capture",
            Self::Compare => "compare",
            Self::OptiMenu => "opti_menu",
        }
    }

    /// The app's own actions take modifiers; the DLL and OptiScaler take a single key.
    pub fn takes_modifiers(self) -> bool {
        matches!(self, Self::ToggleHud | Self::OpenMenu)
    }
}

/// Each value is `""` (none) or `[Ctrl+][Alt+][Shift+]Key`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shortcuts {
    pub toggle_hud: String,
    pub open_menu: String,
    pub record: String,
    pub capture: String,
    pub compare: String,
    pub opti_menu: String,
}

impl Default for Shortcuts {
    fn default() -> Self {
        let s = str::to_owned;
        Shortcuts {
            toggle_hud: s("F11"),
            open_menu: s("Ctrl+F11"),
            record: s("F6"),
            capture: s("F7"),
            compare: s(""),
            opti_menu: s("Insert"),
        }
    }
}

const NAMED: &[(&str, u16)] = &[
    ("Backspace", 0x08), ("Tab", 0x09), ("Enter", 0x0D), ("Pause", 0x13), ("Escape", 0x1B), ("Space", 0x20),
    ("PageUp", 0x21), ("PageDown", 0x22), ("End", 0x23), ("Home", 0x24), ("Left", 0x25), ("Up", 0x26),
    ("Right", 0x27), ("Down", 0x28), ("PrintScreen", 0x2C), ("Insert", 0x2D), ("Delete", 0x2E),
    ("ScrollLock", 0x91),
];

/// Windows virtual-key code of a key name, ignoring case.
pub fn vk(key: &str) -> Option<u16> {
    if let Some(&(_, code)) = NAMED.iter().find(|(name, _)| name.eq_ignore_ascii_case(key)) {
        return Some(code);
    }
    match key.as_bytes() {
        [c] if c.is_ascii_alphanumeric() => Some(u16::from(c.to_ascii_uppercase())),
        [b'f' | b'F', digits @ ..] => {
            let n: u16 = std::str::from_utf8(digits).ok()?.parse().ok()?;
            (1..=24).contains(&n).then(|| 0x6F + n)
        }
        _ => None,
    }
}

/// The navigation keys of their own block, which Windows tells from the numeric pad's by a flag: Page Up to the arrows,
/// Insert and Delete.
pub fn extended(vk: u16) -> bool {
    matches!(vk, 0x21..=0x28 | 0x2D | 0x2E)
}

fn key_part(chord: &str) -> &str {
    chord.rsplit('+').next().unwrap_or_default()
}

/// Canonical spelling of a key press; `None` for keys no program here understands.
pub fn chord(ctrl: bool, alt: bool, shift: bool, key: &str) -> Option<String> {
    let code = vk(key)?;
    let name = match NAMED.iter().find(|(_, c)| *c == code) {
        Some((name, _)) if !key.starts_with(['f', 'F']) || key.len() == 1 => (*name).to_owned(),
        _ => key.to_ascii_uppercase(),
    };
    let mut out = String::new();
    for (on, modifier) in [(ctrl, "Ctrl+"), (alt, "Alt+"), (shift, "Shift+")] {
        if on {
            out.push_str(modifier);
        }
    }
    out.push_str(&name);
    Some(out)
}

/// How the DLL reads a key in its `.ini`: `F1`..`F24` by name, the rest as `0xNN`.
pub fn dll_key(chord: &str) -> String {
    match vk(key_part(chord)) {
        Some(code @ 0x70..=0x87) => format!("F{}", code - 0x6F),
        Some(code) => format!("0x{code:02X}"),
        None => String::new(),
    }
}

pub fn opti_key(chord: &str) -> String {
    vk(key_part(chord)).map_or_else(|| "-1".to_owned(), |code| format!("0x{code:02X}"))
}

impl Shortcuts {
    pub fn get(&self, action: Action) -> &str {
        match action {
            Action::ToggleHud => &self.toggle_hud,
            Action::OpenMenu => &self.open_menu,
            Action::Record => &self.record,
            Action::Capture => &self.capture,
            Action::Compare => &self.compare,
            Action::OptiMenu => &self.opti_menu,
        }
    }

    fn slot(&mut self, action: Action) -> &mut String {
        match action {
            Action::ToggleHud => &mut self.toggle_hud,
            Action::OpenMenu => &mut self.open_menu,
            Action::Record => &mut self.record,
            Action::Capture => &mut self.capture,
            Action::Compare => &mut self.compare,
            Action::OptiMenu => &mut self.opti_menu,
        }
    }

    /// Stores `value` (`""` clears). The error is the action already using it; nothing changes then.
    pub fn set(&mut self, action: Action, value: &str) -> Result<(), Action> {
        let value = if action.takes_modifiers() { value } else { key_part(value) };
        // A single-key program sees the key whatever the modifiers, so compare the bare key with it.
        let clash = Action::ALL.into_iter().filter(|&other| other != action && !value.is_empty()).find(|&other| {
            let theirs = self.get(other);
            if action.takes_modifiers() && other.takes_modifiers() {
                theirs.eq_ignore_ascii_case(value)
            } else {
                let app_chord = if action.takes_modifiers() { value } else { theirs };
                !app_chord.contains('+') && key_part(theirs).eq_ignore_ascii_case(key_part(value))
            }
        });
        match clash {
            Some(other) => Err(other),
            None => {
                *self.slot(action) = value.to_owned();
                Ok(())
            }
        }
    }
}

type Error = (PathBuf, io::Error);

fn update(path: &std::path::Path, changes: &[crate::ini::Change<'_>]) -> Result<(), Error> {
    IniFile::update(path, changes).map_err(|e| (path.to_owned(), e))
}

/// Writes the in-game shortcuts into one install.
pub fn apply(layout: &Layout, shortcuts: &Shortcuts) -> Result<(), Error> {
    let record = dll_key(&shortcuts.record);
    let capture = dll_key(&shortcuts.capture);
    let toggle = dll_key(&shortcuts.compare);
    for path in layout.anr_inis() {
        let mut changes = vec![(None, "record_key", record.as_str()), (None, "capture_key", capture.as_str())];
        if layout.sr.as_deref() == Some(path) {
            changes.push((None, "toggle_key", toggle.as_str()));
        }
        update(path, &changes)?;
    }
    if let Some(path) = layout.opti.as_deref() {
        update(path, &[(Some("Menu"), "ShortcutKey", &opti_key(&shortcuts.opti_menu))])?;
    }
    Ok(())
}

/// The keys the app owns while its overlay is on, with their new and stock values.
fn owned(layout: &Layout, path: &std::path::Path) -> Vec<(&'static str, &'static str, &'static str)> {
    // (key, ours, DLL default). The key is cleared too: F11 would bring the old HUD back.
    let mut keys = vec![("overlay", "0", "1"), ("overlay_key", "", "F11")];
    if layout.sr.as_deref() == Some(path) {
        // Each summary counts the game's frames: this is how often the chart gets a new point.
        keys.extend([("profile", "1", "1"), ("summary_seconds", "0.1", "10")]);
    }
    keys
}

fn file_name(path: &std::path::Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// Turns the DLL's HUD off and remembers what was there. Safe to repeat.
pub fn take_overlay(layout: &Layout, saved: &mut Saved) -> Result<(), Error> {
    for path in layout.anr_inis() {
        let ini = IniFile::load(path).map_err(|e| (path.to_owned(), e))?;
        let keys = owned(layout, path);
        saved.entry(file_name(path)).or_insert_with(|| {
            let value = |&(key, _, stock): &(&str, &str, &str)| {
                (key.to_owned(), ini.get(None, key).unwrap_or(stock).to_owned())
            };
            keys.iter().map(value).collect::<BTreeMap<_, _>>()
        });
        let changes: Vec<_> = keys.iter().map(|&(key, ours, _)| (None, key, ours)).collect();
        update(path, &changes)?;
    }
    Ok(())
}

/// Puts the saved values back and forgets them.
pub fn restore_overlay(layout: &Layout, saved: &mut Saved) -> Result<(), Error> {
    for path in layout.anr_inis() {
        if let Some(values) = saved.get(&file_name(path)) {
            let changes: Vec<_> = values.iter().map(|(k, v)| (None, k.as_str(), v.as_str())).collect();
            update(path, &changes)?;
        }
    }
    saved.clear();
    Ok(())
}

/// Everything a fresh or newly seen install needs.
pub fn adopt(kind: InstallKind, layout: &Layout, shortcuts: &Shortcuts, saved: &mut Saved) -> Result<(), Error> {
    if kind == InstallKind::None {
        return Ok(());
    }
    apply(layout, shortcuts)?;
    take_overlay(layout, saved)
}
