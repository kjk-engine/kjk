"""Keeps the list of everything that has to be remade: one row for each look of each item of both games.

    python item_list.py           reads the games again, and shows how many rows are finished
    python item_list.py open      shows the open rows

The rows come from the files of the games. A look is one picture on one design, and only pictures that an item uses count. The table
UNUSED names the models that have a row without an item.
When both games have the same mesh and the same picture, there is one row. The list stands in $W/equipment/list.json. The row
of a garment covers the man and the woman.

A row is finished when `finished/<row>/numbers.json` says that every test passed, and when the picture beside the original,
`finished/<row>/sheet.png`, is there. `sheets.py` and the weapon tools write these files.
"""
from __future__ import annotations

import collections
import re
import sys

import numpy as np

import odyssey
from common import EQ, KJK, read_json, run, say, write_json

LIST, DONE = EQ / "list.json", EQ / "finished"
# Garments: the letter of the item, and what the player's characters of a game wear with it, which is one or more designs.
# A design has a name, its models and its textures for the man and the woman, its place in the order and a title.
# In KOTOR 1 the class of the character decides about the clothing: `s` is the scoundrel, `m` the scout and `l` the soldier.
# KOTOR 2 gives its players the clothing of the commoners. In KOTOR 1 only other people wear it.
CLOTHES = {
    "h": ("h", "p{s}bhm", "p{s}bh", 1, "Heavy armor of class 9"),
    "i": ("i", "p{s}bim", "p{s}bi", 2, "Jedi robe"),
    "g": ("g", "p{s}bgm", "p{s}bg", 20, "Heavy armor of class 8"),
    "n": ("n", "p{s}bnm", "pfbn", 21, "Robe of a Jedi Master in KOTOR 2"),
    "j": ("j", "p{s}bjm", "pmbj", 22, "Robe of Darth Revan"),
    "e": ("e", "p{s}bem", "p{s}be", 23, "Medium armor of class 6"),
    "f": ("f", "p{s}bfm", "p{s}bf", 24, "Medium armor of class 7"),
    "c": ("c", "p{s}bcm", "p{s}bc", 25, "Light armor of class 4"),
    "d": ("d", "p{s}bdm", "p{s}bd", 26, "Light armor of class 5"),
    "m": ("m", "p{s}bmm", "p{s}bm", 27, "Zeison Sha armor"),
    "k": ("k", "p{s}bkm", "p{s}bk", 28, "Armored flight suit"),
    "b": ("b", "n_comm{s}", "n_comm{s}", 50, "Clothing"),
    "l": ("l", "p{s}bl", "p{s}bla", 52, "Dancer's outfit"),
}
CLASSES = {"bs": ("s", "Clothing of the scoundrel"), "bm": ("m", "Clothing of the scout"), "bl": ("l", "Clothing of the soldier")}
SECOND = {"i": ("i2", "Jedi robe of KOTOR 2")}      # the same letter has another mesh in KOTOR 2
# These rows have the mesh of another design, but their pictures show another cut, so they are a design of their own. The rows keep their names.
CUT = {k: ("m2", "Zeison Sha armor with a cloth skirt") for k in ("m_02", "m_05")}
PLACE = {"hilt": 10, "blaster": 40, "melee": 40, "mask": 60, "grenade": 61}
# Models that get a row although no item of the game uses them. KOTOR 2 has a shape of its own for this mask, and mods can give it to an item.
UNUSED = {"tsl": (("mask", "i_mask_002"),)}


def table(game: str, name: str) -> dict:
    lines = run("show", game, f"{name}.2da").splitlines()
    head = lines[0].split("\t")
    return {c[0]: {h: (c[i].strip() if i < len(c) else "") for i, h in enumerate(head)} for c in (x.split("\t") for x in lines[1:])}


def every_item(g) -> dict:
    """All items of a game, also the ones that only one module has, and how often a placed creature wears each of them."""
    items, worn = {n: odyssey.gff(g.read(n, "uti")) for n in g.names("uti")}, collections.Counter()
    for files in g.modules().values():
        have = {}
        for p in files:
            for k, v in odyssey.erf_entries(p).items():
                have.setdefault(k, (p, *v))

        def rd(name, end):
            w = have.get((name, end))
            if not w:
                return g.read(name, end)
            with open(w[0], "rb") as f:
                f.seek(w[1])
                return f.read(w[2])

        for n, e in have:
            if e == "uti" and n not in items:
                items[n] = odyssey.gff(rd(n, "uti"))
        for n, e in have:
            if e == "git":
                for c in odyssey.gff(rd(n, "git")).get("Creature List", []):
                    b = rd(c.get("TemplateResRef", ""), "utc")
                    for s in odyssey.gff(b).get("Equip_ItemList", []) if b else []:
                        worn[s.get("EquippedRes", "").lower()] += 1
    return {k: (v, worn[k]) for k, v in items.items()}


def kind_of(label: str, model: str, row: dict) -> str | None:
    slots = int(row.get("equipableslots") or "0", 16)
    if slots & 0x1C000 or "droid" in label.lower() or model.startswith("it_"):
        return None
    if "saber" in label.lower() or re.search(r"lght|sbr|lsbr", model):
        return "hilt"
    if slots & 1:
        return "mask"
    if "grenade" in label.lower() or "grenade" in model or "detonator" in label.lower():
        return "grenade"
    if slots & 0x30:
        return "blaster" if row.get("rangedweapon") not in ("", "0", None) else "melee"
    return None


def picture(game: str, name: str):
    """A small copy of a texture. Both games can store the same picture in two ways, so their files differ."""
    import cv2
    import originals

    try:
        return cv2.resize(np.asarray(originals.picture(game, name), np.float32)[..., :3], (32, 32), interpolation=cv2.INTER_AREA)
    except Exception:  # a texture that the game does not have
        return None


def same(a, b) -> bool:
    return a is None and b is None or a is not None and b is not None and float(np.abs(a - b).mean()) < 0.004


def garment(rows: dict, g, game: str, design: str, what: str, order: int, number: int, files: dict, tags: list) -> None:
    """Adds a look of a garment to the row that has the same meshes and the same pictures, or makes a new row."""
    have = {s: (m, f"{t}{number:02d}") for s, (m, t) in files.items() if (m, "mdl") in g.where}
    meshes = [odyssey.shape(g, m)["mesh"] for m, _ in have.values()]
    pics = [picture(game, t) for _, t in have.values()]
    if all(p is None for p in pics):
        return say(f"  {game}: {design} {number} has no picture, and these items name it: {', '.join(t for t, _ in tags)}")
    other = [r for r in rows.values() if r["kind"] == "garment" and r["design"] == design]
    if other and other[0]["mesh"] != meshes and design in SECOND:
        design, what = SECOND[design]
        order += 1 if order > 2 else 17
        other = [r for r in rows.values() if r["kind"] == "garment" and r["design"] == design]
    assert not other or other[0]["mesh"] == meshes, f"{game}: the design {design} has other meshes"
    row = next((r for r in other if len(r["pictures"]) == len(pics) and all(map(same, r["pictures"], pics))), None)
    if row is None:
        name = f"{design}_{number:02d}"
        name += f"_{game}" if name in rows else ""
        row = rows[name] = {"kind": "garment", "design": design, "mesh": meshes, "what": what, "order": order, "models": [m for m, _ in have.values()], "textures": [], "pictures": pics, "places": [], "items": [], "worn": 0}
    row["textures"] += [f"{game}:{t}" for (_, t), p in zip(have.values(), pics) if p is not None]
    row["places"].append([game, number])
    row["items"] += [f"{game}:{t}" for t, _ in tags]
    row["worn"] += sum(w for _, w in tags)


def make() -> list:
    rows = {}
    for game in ("k1", "tsl"):
        g = odyssey.Game(game)
        base, items = table(game, "baseitems"), every_item(g)
        users = collections.defaultdict(list)
        for tag, (it, worn) in items.items():
            b = base.get(str(it["BaseItem"]), {})
            letter = (b.get("bodyvar") or "").lower()
            if int(b.get("equipableslots") or "0", 16) & 2 and letter in CLOTHES and "droid" not in b.get("label", "").lower():
                users["body", letter, it.get("TextureVar", 1)].append((tag, worn))
                continue
            # The game builds the name of the model from the class. The default model only lies on the ground, and it can be another weapon.
            stem = (b.get("itemclass") or b.get("defaultmodel") or "").lower()
            kind = kind_of(b.get("label", ""), stem, b)
            if kind and stem:
                users[kind, re.sub(r"_?\d{3}$", "", stem) + f"_{it.get('ModelVariation', 1):03d}"].append((tag, worn))
        # Garments: every number of a texture that an item of the game names.
        for (kind, letter, number), tags in sorted((k, v) for k, v in users.items() if k[0] == "body"):
            design, model, stem, order, what = CLOTHES[letter]
            garment(rows, g, game, design, what, order, number, {s: (model.format(s=s), stem.format(s=s)) for s in "mf"}, tags)
            if letter == "b" and game == "k1" and number == 1:
                for d, (size, title) in CLASSES.items():
                    garment(rows, g, game, d, title, 51, 1, {s: (f"p{s}bb{size}", f"p{s}bb{size}") for s in "mf"}, [t for k, v in users.items() if k[:2] == (kind, letter) for t in v])
        # Weapons and masks: every model that an item names, and the models of UNUSED.
        for key in UNUSED.get(game, ()):
            users.setdefault(key, [])
        for key, tags in sorted((k, v) for k, v in users.items() if k[0] != "body"):
            kind, name = key
            if (name, "mdl") not in g.where:
                continue
            form = odyssey.shape(g, name)
            if not form["triangles"]:          # the hidden weapon of a droid or an animal
                continue
            pics = [picture(game, t) for t in form["textures"]]
            row = next((r for r in rows.values() if r["kind"] == kind and r["design"] == name and r["mesh"] == form["mesh"] and len(r["pictures"]) == len(pics) and all(map(same, r["pictures"], pics))), None)
            if row is None:
                row = rows[name if name not in rows else f"{name}_{game}"] = {"kind": kind, "design": name, "mesh": form["mesh"], "what": kind, "order": PLACE[kind], "textures": [], "pictures": pics, "places": [], "items": [], "worn": 0}
            row["textures"].append(f"{game}:{name}")
            row["places"].append([game, name])
            row["items"] += [f"{game}:{t}" for t, _ in tags]
            row["worn"] += sum(w for _, w in tags)
    for k, (design, what) in CUT.items():
        rows[k].update(design=design, what=what)
    out = [{"row": k, **{x: y for x, y in r.items() if x != "pictures"}} for k, r in rows.items()]
    return sorted(out, key=lambda r: (r["order"], -r["worn"] if r["order"] == 40 else 0, r["row"]))


def finished(row: str) -> bool:
    n = DONE / row / "numbers.json"
    return n.is_file() and (DONE / row / "sheet.png").is_file() and bool(read_json(n).get("passed"))


def main() -> None:
    if len(sys.argv) < 2 or not LIST.is_file():
        write_json(LIST, make())
    rows = read_json(LIST)
    kinds = collections.defaultdict(lambda: [0, 0])
    for r in rows:
        k = f"{r['design']} {r['what']}" if r["kind"] == "garment" else r["kind"]
        kinds[k][1] += 1
        kinds[k][0] += finished(r["row"])
        if len(sys.argv) > 1 and not finished(r["row"]):
            say(f"{r['row']:<24} {r['what']:<28} worn by {r['worn']:>3} placed people, {len(r['items'])} items")
    for k, (a, b) in kinds.items():
        say(f"  {k:<32} {a:>3} of {b}")
    say(f"{sum(a for a, _ in kinds.values())} of {len(rows)} rows are finished")


if __name__ == "__main__":
    main()
