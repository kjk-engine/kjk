"""Makes the files again that are made from the bodies and that all garments or masks share.

`rebuild.py` starts this program when the body is a new one. It can also run alone:

    python new_body.py                  makes everything below again
    python new_body.py slots poses      makes only these
    python new_body.py fits             only looks whether the sliders belong to the body. `MPFB_WORK_DIR` may name another work folder

| Name | What it makes |
|---|---|
| `slots` | The places on the body for hilts, holsters and bags (`tools/hero_human/fitting/slots/<gender>.json`). |
| `poses` | The poses of the test clips for both bodies (`fitting/cache`). `rebuild.py` throws the old ones away first. |
| `mod` | The files of the bare body in `mod_remade/mpfb_gear`. The engine refuses clothes when these belong to another body. |
| `heads` | The heads that the masks are built on (`masks/build/heads.npz`), and the skulls of both in the test of the bands (`masks/build/skulls.npz`). |

A file is only replaced when its contents differ. Several mods can share one file on the disk, so no file is written over in its place.
"""
from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

import numpy as np

from common import EQ, GENDER, KJK, WORK, clothes_tools, core, say

os.environ.setdefault("KJK_BIN", str(KJK))          # for the tools of the clothes, which are loaded below
MOD = EQ / "mod_remade"
MASKS = EQ / "masks"
HELPERS = b"hlp_"          # the names of the bones that only the newer bodies have, and that no clip moves
PLAIN = "posedump_plain.exe"          # the older program for poses. It does not know these bones


def swap(new: Path, old: Path) -> bool:
    """Puts a copy of `new` in the place of `old` when their contents differ. `old` may be a link that others use, so it is never written over."""
    if old.is_file() and old.stat().st_size == new.stat().st_size and old.read_bytes() == new.read_bytes():
        return False
    old.parent.mkdir(parents=True, exist_ok=True)
    part = old.with_name(old.name + ".new")
    shutil.copyfile(new, part)
    os.replace(part, old)
    return True


def tell(path: Path, new: bool) -> None:
    say(f"{path.relative_to(EQ) if EQ in path.parents else path.name}: {'made again' if new else 'the same as before'}")


def fits() -> None:
    """Stops when the sliders were made for another shape of the body."""
    for g in core.GENDERS:
        say(f"{g}: {len(core.moves(g))} sliders fit the body")


def slots(work: Path) -> None:
    import slots as s

    for g in core.GENDERS:
        new = work / f"{g}.json"
        new.write_text(json.dumps(s.make(g)).replace('"back"', '\n"back"'), encoding="utf-8", newline="\n")
        tell(s.FOLDER / new.name, swap(new, s.FOLDER / new.name))
    s.table.cache_clear()


def program() -> bool:
    """Puts the right program for poses into the folders of the clips. Gives whether the bodies have bones that only the newer one can move."""
    import motion as mo
    import posed

    newer = [HELPERS in (mo.BODY_MOD / "override" / f"{core.BODY_MODEL[g]}.mdl").read_bytes() for g in core.GENDERS]
    if any(newer) != all(newer):
        raise SystemExit("One body has helper bones and the other one has none. They do not belong together")
    for folder in (EQ / "pose_kit/bin", posed.KIT / "bin"):
        at, plain = folder / "posedump.exe", folder / PLAIN
        if at.is_file() and not plain.is_file():
            shutil.copyfile(at, plain)
        source = EQ / "pose_play/bin/posedump.exe" if newer[0] else plain
        if source.is_file() and at.is_file():
            tell(at, swap(source, at))
    return newer[0]


def helpers_move(m) -> None:
    """Stops when no helper bone moves against the bone that it hangs on. The program for poses is then too old for this body."""
    own = [i for i, n in enumerate(m.names) if HELPERS.decode() in n.lower()]
    up = np.asarray(m.parent)[own]
    local = np.linalg.inv(m.world[:, up]) @ m.world[:, own]
    moved = np.abs(local - local[:1]).max((0, 2, 3)) > 1e-3
    if own and not moved.any():
        raise SystemExit(f"None of the {len(own)} helper bones of the {m.gender} body moves in the test clips. `pose_play/bin/posedump.exe` is too old for this body")
    say(f"{m.gender}: {len(m.poses)} poses, {moved.sum()} of {len(own)} helper bones move")


def poses(side: str) -> None:
    """The three sets of poses of one body: as the game draws them, those that the shape of a garment is made with, and the few of the fitter."""
    import arms_out
    import clips
    import motion as mo

    played = arms_out.played(side)
    helpers_move(played)
    clips.motion(side)
    mo.motion(GENDER[side])


def mod(work: Path) -> None:
    """The files of the bare body in the mod: which triangle is which, the slots for the engine, and the points that swing softly."""
    wardrobe, soft, slots = clothes_tools("wardrobe", "soft", "slots")
    # The weights of the soft points come from the exported body itself. The folder of the earlier bodies is not needed for that.
    soft.OLD = WORK / "h4_body/mod2"
    (work / "override").mkdir(parents=True)
    for g in core.GENDERS:
        stem = core.BODY_MODEL[g]
        for p in (MOD / "override").glob(f"{stem}*.md?"):
            shutil.copyfile(p, work / "override" / p.name)
        wardrobe.body_file(g, work)
        slots.write(g, work / "mpfb_gear" / f"slots_{g}.json")
        soft.body(g, work)
    for p in sorted((work / "mpfb_gear").iterdir()):
        tell(MOD / "mpfb_gear" / p.name, swap(p, MOD / "mpfb_gear" / p.name))


# The test of the bands knows the backs of ten skulls. Two of them belong to the bodies here. The others are finished heroes and stay as they are.
SKULLS = """
import sys
import numpy as np
import heads, band
old = np.load("build/skulls.npz")
out = {k: old[k] for k in old.files}
for who, (model, _, _) in heads.HEADS.items():
    m = heads.read(heads.MOD / f"override/{model}.mdl", "k1")
    at = next(n["world"][:3, 3] for n in m["nodes"] if n["name"].lower() == "gogglehook")
    own = [q for q in m["meshes"] if "pos" in q]
    skin = [q for q in own if q["node"].lower().startswith("hd_face")] or [q for q in own if q["texture"].endswith("face")]
    start = np.cumsum([0] + [len(q["pos"]) for q in skin])
    p, t = (np.concatenate([q["pos"] for q in skin]) - at) * 1000, np.concatenate([q["tris"] + k for q, k in zip(skin, start)])
    q = p[t]
    i, k = np.unique(t[(q[:, :, 1].min(1) < -60) & (q[:, :, 2].min(1) < 30) & (q[:, :, 2].max(1) > -30)], return_inverse=True)
    out[f"{who}_middle"], out[f"{who}_pos"], out[f"{who}_tris"] = band.middle_of(p), p[i], k.reshape(-1, 3)
np.savez(sys.argv[1], **out)
"""


def heads(work: Path) -> None:
    if not (MASKS / "heads.py").is_file():
        return say("There are no masks here, so no heads are made for them")
    new, hair = work / "heads.npz", MOD / "mpfb_hair"
    code = "import sys, heads; from pathlib import Path; heads.FILE = Path(sys.argv[1])\nif len(sys.argv) > 2: heads.HAIR = Path(sys.argv[2])\nheads.build()"
    subprocess.run([sys.executable, "-c", code, str(new), *([str(hair)] if hair.is_dir() else [])], cwd=MASKS, check=True)
    tell(MASKS / "build/heads.npz", swap(new, MASKS / "build/heads.npz"))
    if (MASKS / "build/skulls.npz").is_file():
        subprocess.run([sys.executable, "-c", SKULLS, str(work / "skulls.npz")], cwd=MASKS, check=True)
        tell(MASKS / "build/skulls.npz", swap(work / "skulls.npz", MASKS / "build/skulls.npz"))


def main() -> None:
    every = "slots", "poses", "mod", "heads"
    asked = sys.argv[1:] or every
    if asked == ["fits"]:
        return fits()
    if asked[0] == "poses" and asked[1:] in (["m"], ["f"]):
        return poses(asked[1])
    if wrong := set(asked) - {*every}:
        raise SystemExit(f"Unknown: {', '.join(sorted(wrong))}. Choose from {', '.join(every)}")
    (EQ / "tmp").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=EQ / "tmp") as t:
        for name in [x for x in every if x in asked]:
            start, work = time.time(), Path(t) / name
            work.mkdir()
            if name == "poses":
                program()
                # Each body takes about two minutes, and they do not need each other.
                runs = [subprocess.Popen([sys.executable, __file__, "poses", side]) for side in "mf"]
                if any([r.wait() for r in runs]):
                    raise SystemExit("The poses were not made")
            else:
                {"slots": slots, "mod": mod, "heads": heads}[name](work)
            say(f"{name} took {time.time() - start:.0f} s")


if __name__ == "__main__":
    main()
