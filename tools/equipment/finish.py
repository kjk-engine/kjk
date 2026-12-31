"""Writes the measured numbers of a finished look, and its picture beside the original.

    python finish.py h_01 --original           only takes pictures of the original, before anybody starts to draw its outlines
    python finish.py h_01                      one row of the list, see item_list.py
    python finish.py h_01 --verdict "text"     also writes down that a judge who did not work on it accepted the look
    python finish.py h_01 --reject "text"      writes down what the judge did not accept
    python finish.py w_lghtsbr_002 w_x_001     weapons, masks and grenades. All rows of one call share one run of Studio.
    python finish.py hilt                      all rows of a kind: hilt, blaster, melee, mask or grenade

For a garment, Studio takes the pictures: the original on KOTOR's own body and the remade one on our man and our woman, from four
sides and from close up, in the same light. The files are finished/<row>/numbers.json and sheet.png. The row counts as finished when all
tests are passed at all detail levels, the budgets are kept, and a judge has accepted the look.

The rows of weapons are closed by `finish_row.py` in the folder of the weapon scripts, and the rows of masks by the script with the
same name in the folder of the masks. Both folders are not in the repository, and a call may not mix masks with weapons. Each script knows
the same options, and it writes the same two files. It also has `--sheet`, which draws the sheets again from the last pictures, and
`--overview out.png`, which draws one sheet with all rows that were named.
"""
from __future__ import annotations

import argparse
import datetime
import os
import shutil
import subprocess
import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFont

import parts as pt
import to_game
from common import BUILD, EQ, GENDER, REPO, WORK, read_json, run, say, write_json
from rebuild import LEVELS, MOD, QUEUE, WEAPONS, cloth_faults, over

DONE, TMP = EQ / "finished", EQ / "tmp"
BUDGET = ((20000, 35000), (6000, 10000), (1500, 2500))        # triangles at each detail level
SIDES = {"front": 0, "left": 90, "back": 180, "right": -90}
CLOSE = {"chest": (1.30, 1.5, -20), "hips": (0.95, 1.5, 25), "legs": (0.42, 1.7, -25), "back": (1.22, 1.6, 160)}


def copy_of(mod: Path, to: Path, changed: dict) -> Path:
    """The same mod with some other textures. The files are links, so the copy takes no room."""
    shutil.rmtree(to, ignore_errors=True)
    for p in mod.rglob("*") if mod.is_dir() else ():
        q = to / p.relative_to(mod)
        if p.is_file() and p.name not in changed:
            q.parent.mkdir(parents=True, exist_ok=True)
            os.link(p, q)
    for name, source in changed.items():
        q = to / "override" / name
        q.parent.mkdir(parents=True, exist_ok=True)
        source(q) if callable(source) else shutil.copyfile(source, q)
    return to


def line(char: str, side: str, clip: str, cam: tuple, yaw: float) -> str:
    high, far = cam
    row = {"k1": (4, 6), "tsl": (92, 137)}[char.split(":")[0]][side == "m"]          # the row in appearance.2da of somebody whom the game has
    return (f"KJK-REPRO/1 clip={clip} f=1 spd=0.10 play=0 | char={char} app={row} sex={side} fit=supported uw=athletic | "
            f"cam=t[0.00,0.00,{high:.2f}] d={far} y={yaw} p=-3 fov=26.0 | light={0 if abs(yaw) < 100 else 180} lod=high dbg=off")


def shoot(mod: Path | None, side: str, shots: dict, out: Path, game: str = "k1") -> None:
    """Studio takes pictures. `shots` has the line and the commands for each picture."""
    out.mkdir(parents=True, exist_ok=True)
    (out / "list.lst").write_text("\n".join(x for name, (l, more) in shots.items() for x in (name, l, *(f"> {c}" for c in more))) + "\n", encoding="utf-8")
    env = os.environ | {"CARGO_MANIFEST_DIR": str(REPO / "crates/ui")}          # a Studio from `cargo studio-dev` reads its shaders from a checkout
    r = subprocess.run([str(QUEUE), "--gb", "3", "--", sys.executable, str(WORK / "agent_kit/shoot3.py"), str(mod or "-"), GENDER[side], str(out / "list.lst"), str(out), "--game", game], capture_output=True, text=True, env=env)
    if r.returncode or "NOT OK" in r.stdout or not all((out / f"{n}.png").is_file() for n in shots):
        raise SystemExit(f"Studio did not take the pictures: {(r.stdout + r.stderr)[-800:]}")


def cameras(side: str) -> dict:
    size = 0.0 if side == "f" else 0.05
    return {k: ((0.90 + size, 4.3), y) for k, y in SIDES.items()} | {f"close_{k}": ((h + size, d), y) for k, (h, d, y) in CLOSE.items()}


def original(row: dict, side: str, out: Path, more: dict | None = None) -> None:
    """Pictures of the original on KOTOR's own body with a head, so that the hidden end of its neck stays hidden."""
    game = row["places"][0][0]
    model = row["models"][min("mf".index(side), len(row["models"]) - 1)]
    # The list names the man's texture first and then the woman's. Some designs use the same one for both.
    of_game = [t.split(":")[1] for t in row["textures"] if t.startswith(f"{game}:")]
    texture = of_game[min("mf".index(side), len(of_game) - 1)]
    # Studio does not use the name of the body in the line, so commands put on the original.
    worn = [f"character body {model}", f"character body_tex {texture}"]
    shoot(None, side, {k: (line(f"{game}:{model}", side, "rest t=0.0/1.0", c, y), worn) for k, (c, y) in (cameras(side) | (more or {})).items()}, out, game)


def both(row: dict, side: str, name: str, look: dict, tmp: Path) -> None:
    """Studio takes pictures of our garment and of the original."""
    n = to_game.names(pt.load(name))
    cams = cameras(side)
    # Our outfit in this look. The usual textures of the model are changed, so Studio needs no command for a look.
    ours = copy_of(MOD, tmp / f"mod_{name}", {f"{n.stuff(k)}{end}.tpc": MOD / "override" / f"{n.picture(look['name'], k)}{end}.tpc" for k in LEVELS for end in ("", "_n", "_rm", "_e")
                                               if (MOD / "override" / f"{n.picture(look['name'], k)}{end}.tpc").is_file()})
    char = "k1:p_bastilaba" if side == "f" else "k1:p_carthba"
    shoot(ours, side, {k: (line(char, side, "rest t=0.0/1.0", c, y), [f"character wear {n.outfit}"]) for k, (c, y) in cams.items()}, tmp / f"{side}_ours")
    original(row, side, tmp / f"{side}_original")


def pictures(row: dict, side: str, name: str, look: dict, tmp: Path) -> dict:
    both(row, side, name, look, tmp)
    return {k: (Image.open(tmp / f"{side}_original" / f"{k}.png").convert("RGB"), Image.open(tmp / f"{side}_ours" / f"{k}.png").convert("RGB")) for k in cameras(side)}


def sheet(row: dict, shown: dict, path: Path) -> None:
    font = ImageFont.truetype("C:/Windows/Fonts/segoeui.ttf", 30)
    cell, head = 620, 56
    rows = [(s, end, [f"{p}{k}" for k in (SIDES if not p else CLOSE)]) for s in shown for p in ("", "close_") for end in (0, 1)]
    out = Image.new("RGB", (4 * cell, head + len(rows) * (cell + 40)), (24, 25, 28))
    d = ImageDraw.Draw(out)
    d.text((16, 8), f"{row['row']}: {row['what']}, {', '.join(row['textures'][:2])}", fill="white", font=font)
    for y, (s, end, names) in enumerate(rows):
        top = head + y * (cell + 40)
        d.text((16, top), f"{ {'m': 'Man', 'f': 'Woman'}[s]}, {'remade' if end else 'original'}", fill=(150, 220, 160) if end else (230, 190, 130), font=font)
        for x, k in enumerate(names):
            out.paste(shown[s][k][end].resize((cell, cell), Image.LANCZOS), (x * cell, top + 40))
    path.parent.mkdir(parents=True, exist_ok=True)
    out.save(path)


def outlines(row: dict, name: str) -> float:
    """How far the outline is from the original on our body, on average over four sides, in millimetres."""
    import cv2
    import overpaint
    from render import renderer

    o = pt.load(name)
    a, b, r = overpaint.original(o, o["side"], o["texture"]), overpaint.finished(name, o["looks"][0]["name"]), renderer()
    off = []
    for yaw in SIDES.values():
        m = [np.abs(r.look([x], yaw, 0, (0, 0.85, 0), 1.9, (950, 950), ground=(0.5, 0.0, 0.5)).astype(int) - (128, 0, 128)).max(2) > 6 for x in (a, b)]
        edge = [cv2.morphologyEx(x.astype(np.uint8), cv2.MORPH_GRADIENT, np.ones((3, 3))) > 0 for x in m]
        far = [cv2.distanceTransform((~e).astype(np.uint8), cv2.DIST_L2, 5) for e in edge]
        off.append(2.0 * (far[0][edge[1]].mean() + far[1][edge[0]].mean()) / 2)
    return round(float(np.mean(off)), 1)


def numbers(row: dict, names: list) -> dict:
    out, wrong = {}, []
    for name in names:
        check = read_json(BUILD / name / "check.json")
        with np.load(BUILD / name / "light.npz") as z, np.load(BUILD / name / "bind.npz") as b:
            triangles, growth = [len(z[f"f{k}"]) for k in LEVELS], float(b["growth"].max())
        one = {"triangles": triangles, "largest growth of a plate in percent": round(100 * growth, 1), "outline off the original in mm": outlines(row, name)}
        for k in LEVELS:
            for what in ("bodies", "clips"):
                c = check.get(f"{what} {k}")
                many = over(name, what, c) if c else 0
                if not c or many:
                    wrong.append(f"{name}: {what} at level {k}: " + (f"{many} of {c['of']} over the limit" if c else "not tested"))
                if c and c.get("layers_over"):
                    wrong.append(f"{name}: {what} at level {k}: an inner layer comes through in {c['layers_over']} of {c['of']}")
                if c:
                    one[f"{what} at level {k}"] = {"tested": c["of"], "over the limit": c["over"], "inner layer comes through": c.get("layers_over"), "most skin in percent": round(100 * max(r[1] + r[2] for r in c["rows"]), 3)}
        leaves = check.get("leaves")
        if not leaves or leaves["over"]:
            wrong.append(f"{name}: " + (f"{leaves['over']} parts float in front of the part that they sit on" if leaves else "nobody tested whether parts leave their place"))
        one["parts that leave their place"] = leaves and leaves["over"]
        plates = check.get("plates")
        if not plates or plates["over"]:
            wrong.append(f"{name}: " + (f"{plates['over']} stiff plates stand off the body or grow too much" if plates else "nobody tested whether stiff plates stand off the body"))
        one["plates that stand off the body"] = plates and plates["over"]
        wrong += [f"{name}: {n} triangles at level {k}" for k, (n, (lo, hi)) in enumerate(zip(triangles, BUDGET)) if not lo <= n <= hi]
        if growth > 0.25:
            wrong.append(f"{name}: a plate grows by {100 * growth:.0f} %")
        cloth = BUILD / name / "cloth_check.json"
        if (BUILD / name / "cloth.npz").is_file():
            c = read_json(cloth) if cloth.is_file() else {}
            one["cloth"] = c
            if not c or cloth_faults(name, c):
                wrong.append(f"{name}: the moving cloth " + ("fails" if c else "was not tested"))
        out[name] = one
    return {"garments": out, "wrong": wrong}


def weapons(words: list) -> int | None:
    """Hands rows of weapons to their own script. The answer is None when the words name garments."""
    kinds = {r["row"]: r["kind"] for r in read_json(EQ / "list.json")}
    asked = {kinds.get(w, w if w in kinds.values() else None) for w in words if not w.startswith("-")} - {None}
    if not asked or "garment" in asked:
        if asked - {"garment"}:
            raise SystemExit("Garments and weapons cannot be finished in one call")
        return None
    place = EQ / "masks" if asked == {"mask"} else WEAPONS        # the masks have a script of their own with the same options
    return subprocess.run([sys.executable, str(place / "finish_row.py"), *words], cwd=place, env=os.environ | {"PYTHONUTF8": "1"}).returncode


def wanted(row: dict) -> list:
    """The side, the garment and the look for each half of the sheet."""
    out = []
    for s in "mf" if len(row["models"]) == 2 else "f":
        look = next((k for k in pt.load(f"{row['design']}_{s}", more=True)["looks"] if row["places"][0] in k["items"]), None)
        if look is None:
            if not any(t.partition(":")[2].startswith(row["models"][-1 if s == "f" else 0]) for t in row["textures"]):
                continue          # the games have this look for the other body only
            raise SystemExit(f"{row['row']}: an outfit file has no look for {row['places'][0]}")
        out.append((s, f"{row['design']}_{s}", look))
    return out


def main(words: list | None = None) -> None:
    """`far.py pictures` calls this with the words of the command line, and puts its own way to take pictures in the place of `shoot`."""
    done = weapons(sys.argv[1:] if words is None else words)
    if done is not None:
        sys.exit(done)
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("row")
    p.add_argument("--verdict")
    p.add_argument("--reject")
    p.add_argument("--no-pictures", action="store_true")
    p.add_argument("--original", action="store_true")
    a = p.parse_args(words)
    row = next(r for r in read_json(EQ / "list.json") if r["row"] == a.row)
    folder = DONE / a.row
    path = folder / "numbers.json"
    old = read_json(path) if path.is_file() else {}
    sides = "mf" if len(row["models"]) == 2 else "f"
    if a.original:
        for s in sides:
            size = 0.0 if s == "f" else 0.05
            more = {f"neck_{k}": ((1.42 + size, 1.2), y) for k, y in {**SIDES, "half": 35}.items()} | {f"feet_{k}": ((0.25, 1.3), y) for k, y in SIDES.items()} | {f"hand_{k}": ((0.98 + size, 1.6), y) for k, y in SIDES.items()}
            original(row, s, folder / f"original_{s}", more)
        say(f"{a.row}: pictures of the original are in {folder}")
        return
    halves = wanted(row)
    new = numbers(row, [name for _, name, _ in halves])
    if not a.no_pictures and not (a.verdict or a.reject):
        shown = {s: pictures(row, s, n, k, TMP / a.row) for s, n, k in halves}
        sheet(row, shown, folder / "sheet.png")
        # The single pictures take about 190 MB for each row, and the sheet holds all of them.
        shutil.rmtree(EQ / "tmp" / a.row, ignore_errors=True)
        old.pop("look", None)
    elif a.verdict or a.reject:
        old["look"] = {"accepted": bool(a.verdict), "words": a.verdict or a.reject, "date": str(datetime.date.today())}
    new["look"] = old.get("look", {"accepted": False, "words": "no judge has seen it"})
    if not new["look"]["accepted"]:
        new["wrong"].append(f"look: {new['look']['words']}")
    new["passed"] = not new["wrong"]
    write_json(path, new)
    say(f"{a.row}: " + ("finished" if new["passed"] else "open. " + "; ".join(new["wrong"])))


if __name__ == "__main__":
    main()
