//! The short verdict on a cover and the two independent answers on a game's page.

use crate::{compat::Compat, game::{Game, InstallKind}, gpu::FrameGeneration, risk::Risk};
use gpui_kit_assets::IconName;
use rust_i18n::t;

pub fn technical(compat: Compat) -> (IconName, &'static str) {
    match compat {
        Compat::Works => (IconName::Check, "compat.yes"),
        Compat::Likely => (IconName::CircleDashed, "compat.likely"),
        Compat::Unknown => (IconName::CircleQuestionMark, "compat.unsure"),
        Compat::Never => (IconName::Ban, "compat.no"),
        Compat::Switch(_) => (IconName::SlidersHorizontal, "compat.change"),
    }
}

pub fn recommendation(risk: Risk) -> (IconName, &'static str) {
    match risk {
        Risk::Fine => (IconName::Check, "risk.use"),
        Risk::Unknown => (IconName::CircleQuestionMark, "risk.unknown"),
        Risk::Careful => (IconName::TriangleAlert, "risk.caution"),
        Risk::NotAdvised => (IconName::ShieldAlert, "risk.avoid"),
    }
}

pub fn reason(game: &Game, confirm: bool) -> (&'static str, String) {
    let names = game.anti_cheats.iter()
        .flat_map(|s| s.split(','))
        .map(str::trim)
        .filter(|s| !matches!(*s, "" | "Unknown (Custom)" | "Custom (Unknown)"))
        .collect::<Vec<_>>()
        .join(", ");
    let key = match game.risk() {
        Risk::Fine => "risk.single",
        Risk::Unknown => "risk.missing",
        Risk::Careful => "risk.both",
        Risk::NotAdvised if !game.anti_cheat => if confirm { "install.online" } else { "risk.online" },
        Risk::NotAdvised if names.is_empty() => if confirm { "install.anticheat" } else { "risk.cheat" },
        Risk::NotAdvised => if confirm { "install.named" } else { "risk.named" },
    };
    (key, names)
}

pub(super) fn advice(game: &Game, confirm: bool) -> String {
    let (key, names) = reason(game, confirm);
    let (_, label) = recommendation(game.risk());
    format!("{} · {}", t!(label), t!(key, name = names))
}

pub fn verdict(game: &Game, compat: Compat) -> (IconName, &'static str) {
    match compat {
        Compat::Never | Compat::Switch(_) => technical(compat),
        _ if !game.has_dlss() && !game.manual => (IconName::Ban, "games.no_dlss"),
        _ if matches!(game.risk(), Risk::NotAdvised | Risk::Careful) => recommendation(game.risk()),
        Compat::Unknown => (IconName::CircleQuestionMark, "games.not_verified"),
        Compat::Likely if game.risk() == Risk::Fine => technical(compat),
        _ => recommendation(game.risk()),
    }
}

pub fn action(game: &Game, compat: Compat, details: bool) -> &'static str {
    match compat {
        _ if game.needs_confirmation() => "games.risks",
        Compat::Never | Compat::Switch(_) => "games.why",
        _ if !game.has_dlss() && !game.manual => "games.why",
        Compat::Unknown => "games.verify",
        _ if details || game.risk() != Risk::Fine => "games.details",
        _ => "game.install",
    }
}

pub fn tip(game: &Game, windows: bool, capability: Option<FrameGeneration>) -> Option<FrameGeneration> {
    (windows && game.kind == InstallKind::None && game.native_frame_generation()).then_some(capability).flatten()
}

pub fn blocked(required: bool, uninstall: bool, acknowledged: bool, working: bool) -> bool {
    working || (required && !uninstall && !acknowledged)
}

pub fn tip_text(kind: FrameGeneration, driver: Option<bool>) -> (&'static str, Option<&'static str>) {
    let key = match kind {
        FrameGeneration::Single => "game.fg40",
        FrameGeneration::Multi => "game.fg50",
    };
    (key, (driver == Some(true)).then_some("game.fg_driver"))
}
