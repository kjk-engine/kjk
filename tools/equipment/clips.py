"""The 20 test clips, frame by frame, as poses of our bodies.

`clips.json` names the clips. KOTOR's clips are read from the skeleton files of KOTOR 2, which has all of them at 30 frames
for each second. Jedi Academy's clips have their own number of frames for each second.
"""
from __future__ import annotations

import shutil
import tomllib
import zlib
from functools import lru_cache

import numpy as np

import originals
from common import EQ, GENDER, HERE, SOURCES, WORK, core, read_json

RATE = 30
# A clip that the first file does not have comes from the second one, as in the game.
FILES = {"m": ("s_male02",), "f": ("s_female03", "s_male02")}


def folder():
    """A folder with the skeleton files of KOTOR 2, for the program that reads the poses."""
    out = EQ / "pose"
    if not (out / "done").is_file():
        shutil.copytree(WORK / "agent_kit/pose/mdl", out, dirs_exist_ok=True)
        for n in ("s_male01", "s_male02", "s_female01", "s_female02", "s_female03"):
            originals.model("tsl", n)
            for e in ("mdl", "mdx"):
                shutil.copyfile(SOURCES / "tsl" / n / f"{n}.{e}", out / f"{n}.{e}")
        (out / "done").write_text("")
    return out


@lru_cache(maxsize=8)
def lengths(name: str) -> dict:
    originals.model("tsl", name)
    p = next((SOURCES / "tsl" / name).glob("*.toml"))
    return {a["name"].lower(): a["length"] for a in tomllib.loads(p.read_text(encoding="utf-8"))["animations"]}


@lru_cache(maxsize=2)
def frames(side: str) -> list[tuple[str, str]]:
    """(clip, pose) for every frame of every clip."""
    ja = {}
    for l in (WORK / "agent_kit/pose/ja/animation.cfg").read_text(errors="ignore").splitlines():
        w = l.split()
        if len(w) >= 5 and w[0].startswith("BOTH_"):
            ja[w[0]] = int(w[2]), abs(float(w[4]))
    out = []
    for c in read_json(HERE / "clips.json")["clips"]:
        if c.startswith("ja:"):
            n, rate = ja[c[3:]]
            out += [(c, f"{c}@{i / rate:.4f}") for i in range(n)]
            continue
        f, long = next((f, lengths(f)[c]) for f in FILES[side] if c in lengths(f))
        out += [(c, f"{f}:{c}@{i / RATE:.4f}") for i in range(int(round(long * RATE)) + 1)]
    return out


@lru_cache(maxsize=4)
def motion(side: str, specs: tuple | None = None):
    """The poses as `motion.Motion` of the fitter. They are read once and kept."""
    import motion as mo
    import posed

    g = GENDER[side]
    specs = [p for _, p in frames(side)] if specs is None else list(specs)
    kit = posed.KIT
    new = EQ / "pose_kit"
    if not (new / "pose/mdl").is_dir():
        for a, b in ((kit / "bin", new / "bin"), (kit / "pose/ja", new / "pose/ja"), (folder(), new / "pose/mdl")):
            shutil.copytree(a, b, dirs_exist_ok=True)
    old = mo.CACHE, posed.CLIPS, posed.KIT
    mo.CACHE, posed.CLIPS, posed.KIT = core.OUTFITS / f"cache/clips_{zlib.crc32(repr(specs).encode()):08x}", {g: tuple(specs)}, new
    try:
        return mo.Motion(g)
    finally:
        mo.CACHE, posed.CLIPS, posed.KIT = old


def moves(side: str, step: int = 1) -> np.ndarray:
    """What the bones do to a point of the base body in every `step`-th frame, in our axes: frames x bones x 3 x 4. The field `move` of
    `motion` holds the same in the axes of the game."""
    m = motion(side)
    return np.stack([np.asarray(m.bones(i), float) for i in range(0, len(m.poses), step)])


if __name__ == "__main__":
    for side in "mf":
        f = frames(side)
        m = motion(side)
        assert len(m.poses) == len(f)
        print(GENDER[side], len(f), "frames in", len({c for c, _ in f}), "clips; bones", m.move.shape, "largest move", np.abs(m.move[:, :, :, 3]).max())
