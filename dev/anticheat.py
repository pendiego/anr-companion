#!/usr/bin/env python3
"""Rewrites assets/anticheat.tsv from AreWeAntiCheatYet (MIT). Run it with: python3 -I dev/anticheat.py"""

import json
import re
import urllib.request
from pathlib import Path

SOURCE = "https://raw.githubusercontent.com/AreWeAntiCheatYet/AreWeAntiCheatYet/HEAD/"
# Entries for one league of a game, not for the game.
LEAGUE = re.compile(r"\((FACEIT|ESEA|ESL|Esportal|ChallengerMode|GamersClub|ESGPLAY|pDxPlay)\)$")
# The same anti-cheat under two spellings.
SAME = {"Valve Anti-Cheat": "VAC", "Punkbuster": "PunkBuster", "Ricochet": "RICOCHET", "UNCHEATER": "Uncheater",
        "Crackproof": "CrackProof"}
# Listed with the anti-cheats, and watches nothing.
NOT_ONE = {"PlayStation Overlay"}


def get(name):
    request = urllib.request.Request(SOURCE + name, headers={"User-Agent": "anr-companion"})
    with urllib.request.urlopen(request, timeout=60) as answer:
        return answer.read().decode("utf-8")


def clean(text):
    """One line without tabs or commas, which separate the fields."""
    return " ".join(str(text).replace(",", " ").split())


games = {}
for game in json.loads(get("games.json")):
    name = " ".join(str(game["name"]).split())
    if LEAGUE.search(name):
        continue
    steam = str((game.get("storeIds") or {}).get("steam") or "")
    if not steam.isdigit():
        steam = ""
    _, found = games.setdefault(steam or name, ((steam, name), []))
    for anti_cheat in game.get("anticheats") or []:
        anti_cheat = clean(SAME.get(anti_cheat, anti_cheat))
        if anti_cheat and anti_cheat not in found and anti_cheat not in NOT_ONE:
            found.append(anti_cheat)

header = ["Games with an anti-cheat, from https://github.com/AreWeAntiCheatYet/AreWeAntiCheatYet",
          "Written by dev/anticheat.py. Steam id (may be empty), name, anti-cheats.", ""]
header += get("LICENSE").strip().splitlines()
lines = [f"# {line}".rstrip() for line in header]
for (steam, name), found in sorted(games.values(), key=lambda game: (game[0][1].lower(), game[0][0])):
    if found:
        lines.append(f"{steam}\t{name}\t{','.join(found)}")

out = Path(__file__).resolve().parent.parent / "assets" / "anticheat.tsv"
out.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
print(f"{out}: {sum(not line.startswith('#') for line in lines)} games")
