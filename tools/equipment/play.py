"""Puts all remade garments, weapons and masks into one mod for each game, with a profile that starts the game with it.

    python play.py

The folders are play/k1 and play/tsl. Their files are links to the finished garments, weapons and masks, so they take no room. Run it
again after a rebuild. Start the game with `kjk play --profile play/k1.toml`.

The program needs no other tool of this folder. The garments only fit the new bodies. Without the bodies in `mod_remade`, the folders hold the weapons and masks alone.
"""
from __future__ import annotations

import json
import os
import shutil
from pathlib import Path

# This file needs none of the other tools, so everybody who only wants to use the equipment can run it with a plain Python.
EQ = Path(os.environ.get("MPFB_WORK_DIR", Path(__file__).resolve().parents[1] / "mpfb_mannequin/work_mpfb")) / "equipment"
MOD = EQ / "mod_remade"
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


def write_json(path: Path, data) -> None:
    path.write_text(json.dumps(data, indent=1), encoding="utf-8")


def main() -> None:
    bodies = (MOD / "mpfb_morphs").is_dir()
    if not bodies:
        print(f"The new bodies are missing in {MOD}, so the garments are left out.")
    for game, people in PEOPLE.items():
        to = PLAY / game
        shutil.rmtree(to, ignore_errors=True)
        for mod in [*([MOD] if bodies else []), *MORE[game]]:
            for p in mod.rglob("*") if mod.is_dir() else ():
                q = to / p.relative_to(mod)
                if p.is_file() and p.name not in ("mod.toml", "equipment.json"):
                    q.parent.mkdir(parents=True, exist_ok=True)
                    q.unlink(missing_ok=True)
                    os.link(p, q)
        (to / "mod.toml").write_text(MANIFEST.format(game), encoding="utf-8")
        (PLAY / f"{game}.toml").write_text(PROFILE.format(game, to.as_posix()), encoding="utf-8")
        if not bodies:
            print(f"{game}: weapons and masks, profile {PLAY / game}.toml")
            continue
        (to / "mpfb_gear").mkdir(parents=True, exist_ok=True)
        rows = [r for r in json.loads((MOD / "mpfb_gear/equipment.json").read_text(encoding="utf-8"))["outfits"] if r["game"] == game]
        write_json(to / "mpfb_gear/equipment.json", {"version": 1, "outfits": rows})
        write_json(to / "mpfb_gear/people.json", {"version": 1, "people": [{"game": game, "body": b, "gender": g} | ({"head": h} if h else {}) for b, g, h in people]})
        print(f"{game}: {len(rows)} looks of garments, profile {PLAY / game}.toml")


if __name__ == "__main__":
    main()
