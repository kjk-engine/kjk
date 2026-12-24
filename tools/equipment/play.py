"""Puts all remade garments, weapons and masks into one mod for each game, with a profile that starts the game with it.

    python play.py

The folders are play/k1 and play/tsl. Their files are links to the finished garments, weapons and masks, so they take no room. Run it
again after a rebuild. Start the game with `kjk play --profile play/k1.toml`.
"""
from __future__ import annotations

import os
import shutil
from pathlib import Path

from common import EQ, read_json, say, write_json
from rebuild import MOD

PLAY = EQ / "play"
# A folder for KOTOR 2 comes after the folder for both games, because its files replace those.
MORE = {"k1": [EQ / "weapons/mod", EQ / "masks/mod"], "tsl": [EQ / "weapons/mod", EQ / "weapons/mod_tsl", EQ / "masks/mod", EQ / "masks/mod_tsl"]}
MANIFEST = """[mod]
id = "remade-equipment-{0}"
name = "Remade equipment"
version = "0.1.0"
game = "{0}"
engine_api = "0.4"
redistributable = false

[capabilities]
assets = true
"""
PROFILE = """schema_version = 1
name = "remade-equipment-{0}"
game = "{0}"

[[layers]]
name = "remade-equipment-{0}"
kind = "mod_folder"
path = "{1}"
enabled = true
"""
# The bodies that wear remade equipment. The player and the companions share the bodies of KOTOR's three classes.
PEOPLE = {
    "k1": [("p_bastilaba", "female", "p_bastilah"), ("p_carthba", "male", "p_carthh")] + [(f"p{g[0]}b{s}", w, "") for g, w in (("f", "female"), ("m", "male")) for s in ("am", "al", "as")],
    "tsl": [(f"p{g}b{s}", w, "") for g, w in (("f", "female"), ("m", "male")) for s in ("am", "al", "as")],
}


def main() -> None:
    for game, people in PEOPLE.items():
        to = PLAY / game
        shutil.rmtree(to, ignore_errors=True)
        for mod in [MOD, *MORE[game]]:
            for p in mod.rglob("*") if mod.is_dir() else ():
                q = to / p.relative_to(mod)
                if p.is_file() and p.name not in ("mod.toml", "equipment.json"):
                    q.parent.mkdir(parents=True, exist_ok=True)
                    q.unlink(missing_ok=True)
                    os.link(p, q)
        (to / "mpfb_gear").mkdir(parents=True, exist_ok=True)
        (to / "mod.toml").write_text(MANIFEST.format(game), encoding="utf-8")
        rows = [r for r in read_json(MOD / "mpfb_gear/equipment.json")["outfits"] if r["game"] == game]
        write_json(to / "mpfb_gear/equipment.json", {"version": 1, "outfits": rows})
        write_json(to / "mpfb_gear/people.json", {"version": 1, "people": [{"game": game, "body": b, "gender": g} | ({"head": h} if h else {}) for b, g, h in people]})
        (PLAY / f"{game}.toml").write_text(PROFILE.format(game, to.as_posix()), encoding="utf-8")
        say(f"{game}: {len(rows)} looks of garments, profile {PLAY / game}.toml")


if __name__ == "__main__":
    main()
