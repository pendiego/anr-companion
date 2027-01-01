//! Rewrites assets/anticheat.tsv from AreWeAntiCheatYet (MIT). A tool for who works on the app, not a part of it:
//! dev/run.sh cargo run --profile dev-fast --example anticheat

use std::{fs, time::Duration};

use anyhow::{Context as _, Result};
use regex::Regex;
use serde_json::Value;

const SOURCE: &str = "https://raw.githubusercontent.com/AreWeAntiCheatYet/AreWeAntiCheatYet/HEAD/";
const OUT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/anticheat.tsv");
/// Entries for one league of a game, not for the game.
const LEAGUE: &str = r"\((FACEIT|ESEA|ESL|Esportal|ChallengerMode|GamersClub|ESGPLAY|pDxPlay)\)$";
/// Listed with the anti-cheats, and watches nothing.
const NOT_ONE: &str = "PlayStation Overlay";

struct Game {
    steam: String,
    name: String,
    anti_cheats: Vec<String>,
}

fn main() -> Result<()> {
    let league = Regex::new(LEAGUE)?;
    let list: Vec<Value> = serde_json::from_str(&get("games.json")?)?;
    let mut games: Vec<Game> = Vec::new();
    for entry in &list {
        let name = one_line(entry["name"].as_str().context("a game without a name")?);
        if league.is_match(&name) {
            continue;
        }
        let steam = match &entry["storeIds"]["steam"] {
            Value::String(id) => id.clone(),
            id => id.to_string(),
        };
        let steam = if steam.bytes().all(|b| b.is_ascii_digit()) { steam } else { String::new() };
        // One line for each Steam id, or for each name when there is none.
        let same = |g: &Game| g.steam == steam && (!steam.is_empty() || g.name == name);
        let at = games.iter().position(same).unwrap_or_else(|| {
            games.push(Game { steam: steam.clone(), name: name.clone(), anti_cheats: Vec::new() });
            games.len() - 1
        });
        let found = &mut games[at].anti_cheats;
        for anti_cheat in entry["anticheats"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            // Commas separate the anti-cheats.
            let anti_cheat = one_line(&spelling(anti_cheat).replace(',', " "));
            if !anti_cheat.is_empty() && anti_cheat != NOT_ONE && !found.contains(&anti_cheat) {
                found.push(anti_cheat);
            }
        }
    }
    games.retain(|g| !g.anti_cheats.is_empty());
    games.sort_by_cached_key(|g| (g.name.to_lowercase(), g.steam.clone()));

    let licence = get("LICENSE")?;
    let header = [
        "Games with an anti-cheat, from https://github.com/AreWeAntiCheatYet/AreWeAntiCheatYet",
        "Written by examples/anticheat.rs. Steam id (may be empty), name, anti-cheats.",
        "",
    ];
    let mut text = String::new();
    for line in header.into_iter().chain(licence.trim().lines()) {
        text += format!("# {line}").trim_end();
        text.push('\n');
    }
    for Game { steam, name, anti_cheats } in &games {
        text += &format!("{steam}\t{name}\t{}\n", anti_cheats.join(","));
    }
    fs::write(OUT, text)?;
    println!("{OUT}: {} games", games.len());
    Ok(())
}

fn get(name: &str) -> Result<String> {
    let request = ureq::get(format!("{SOURCE}{name}")).header("User-Agent", "anr-companion");
    let mut answer = request.config().timeout_global(Some(Duration::from_secs(60))).build().call()?;
    Ok(answer.body_mut().read_to_string()?)
}

/// The same anti-cheat under two spellings.
fn spelling(name: &str) -> &str {
    match name {
        "Valve Anti-Cheat" => "VAC",
        "Punkbuster" => "PunkBuster",
        "Ricochet" => "RICOCHET",
        "UNCHEATER" => "Uncheater",
        "Crackproof" => "CrackProof",
        _ => name,
    }
}

/// Without tabs or line breaks, which separate the fields and the games.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
