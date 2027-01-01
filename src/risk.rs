//! How risky it is to put ANR in a game: what watches it, by the files in its folder and by a list that ships with the
//! app, and whether it is played online.

use crate::steam::Play;

/// AreWeAntiCheatYet's games, cut down by `examples/anticheat.rs`: Steam id, name, anti-cheats. Its licence is at the
/// top.
const LIST: &str = include_str!("../assets/anticheat.tsv");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Risk {
    /// An anti-cheat, or only online.
    NotAdvised,
    /// One player and online, with no anti-cheat known.
    Careful,
    /// One player only, with no anti-cheat known. Which is not to say safe.
    Fine,
    Unknown,
}

pub fn risk(play: Option<Play>, anti_cheat: bool) -> Risk {
    match play {
        _ if anti_cheat => Risk::NotAdvised,
        Some(Play::Online) => Risk::NotAdvised,
        Some(Play::Both) => Risk::Careful,
        Some(Play::Single) => Risk::Fine,
        None => Risk::Unknown,
    }
}

/// The anti-cheat that leaves this file or folder in a game. `name` is in lower case. The names are the ones of
/// SteamDatabase/FileDetectionRuleSets.
pub fn of_file(name: &str, is_dir: bool) -> Option<&'static str> {
    const STARTS: [(&str, &str); 4] = [
        ("easyanticheat", "Easy Anti-Cheat"),
        ("start_protected_game", "Easy Anti-Cheat"),
        ("battleye", "BattlEye"),
        ("beservice", "BattlEye"),
    ];
    if let Some(&(_, found)) = STARTS.iter().find(|(start, _)| name.starts_with(start)) {
        return Some(found);
    }
    if is_dir {
        return match name {
            "anticheatexpert" | "aceantibotclient" => Some("Anti-Cheat Expert"),
            "fredaikisanticheat" => Some("Fredaikis Anti-Cheat"),
            "hshield" => Some("AhnLab HackShield"),
            "punkbuster" => Some("PunkBuster"),
            _ => None,
        };
    }
    match name {
        "ace-base.sys" | "ace-core.sys" | "ace-base64.dll" => Some("Anti-Cheat Expert"),
        "anybrainsdk.dll" => Some("AnyBrain"),
        "blackcall.aes" | "blackcall64.aes" | "blackcat64.sys" => Some("BlackCipher"),
        "eac_server64.dll" => Some("Easy Anti-Cheat"),
        "eaanticheat.installer.exe" => Some("EA anticheat"),
        "equ8_conf.json" => Some("EQU8"),
        "neacsafe64.sys" | "neacsafe64_ex.sys" => Some("NEAC Protect"),
        "gameguard.des" => Some("nProtect GameGuard"),
        "pnkbstra.exe" | "pbsvc.exe" | "pbsv.dll" => Some("PunkBuster"),
        "randgrid.sys" => Some("RICOCHET"),
        "tp3helper.exe" => Some("TenProtect"),
        _ => name.ends_with(".xem").then_some("XIGNCODE3"),
    }
}

/// The anti-cheats the list has for a game: by its Steam id, else by its exact name.
pub fn listed(steam: Option<u32>, name: &str) -> Vec<&'static str> {
    let entries = || {
        LIST.lines().filter(|line| !line.starts_with('#')).filter_map(|line| {
            let mut fields = line.split('\t');
            Some((fields.next()?.parse::<u32>().ok(), fields.next()?, fields.next()?))
        })
    };
    let mut found: Vec<_> = entries().filter(|&(id, ..)| steam.is_some() && id == steam).collect();
    let name = plain(name);
    if found.is_empty() && !name.is_empty() {
        // For a game with a Steam id, an entry with another one is another game of the same name.
        found = entries().filter(|&(id, other, _)| (steam.is_none() || id.is_none()) && plain(other) == name).collect();
    }
    found.into_iter().flat_map(|(.., anti_cheats)| anti_cheats.split(',')).collect()
}

/// A name without case, spaces and marks.
fn plain(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}
