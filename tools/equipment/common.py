"""Places and shared helpers of the equipment tools.

All shapes are in metres in the axes of our bodies: Y up, +Z to the front, +X to the character's left.
"""
from __future__ import annotations

import json
import os
import subprocess
import sys
import zipfile
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
FITTING = REPO / "tools/hero_human/fitting"
for _p in (FITTING, HERE):
    if str(_p) in sys.path:
        sys.path.remove(str(_p))
    sys.path.insert(0, str(_p))

import core  # noqa: E402  (tools/hero_human/fitting/core.py)

WORK = core.WORK
EQ = WORK / "equipment"
KJK = EQ / "bin/kjk.exe"
SOURCES = EQ / "originals"
BUILD = Path(os.environ.get("EQUIPMENT_BUILD", EQ / "build"))          # another folder for trials
GENDER = {"m": "male", "f": "female"}
# The fitter keeps its caches here, so that the folder of the other clothes stays as it is.
core.OUTFITS = EQ / "fitting"
say = core.say


def run(*a, timeout: int = 300) -> str:
    r = subprocess.run([str(KJK), *map(str, a)], capture_output=True, text=True, timeout=timeout)
    if r.returncode:
        raise RuntimeError(f"kjk {' '.join(map(str, a))}: {(r.stdout + r.stderr)[-600:]}")
    return r.stdout


def read_json(path: Path) -> dict:
    return json.loads(Path(path).read_text(encoding="utf-8"))


def write_json(path: Path, data) -> None:
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(data, indent=1), encoding="utf-8")


def equal(a: Path, b: Path) -> bool:
    """Whether two .npz files hold the same arrays. Their bytes can differ all the same, because a file also notes the system that wrote it."""
    try:
        with zipfile.ZipFile(a) as x, zipfile.ZipFile(b) as y:
            parts = x.infolist(), y.infolist()
            if len({tuple((i.filename, i.file_size, i.CRC) for i in p) for p in parts}) > 1:
                return False
            for i, j in zip(*parts):
                with x.open(i) as f, y.open(j) as g:
                    while one := f.read(1 << 24):
                        if one != g.read(1 << 24):
                            return False
        return True
    except (OSError, zipfile.BadZipFile):            # there is no old file, or it is broken
        return False


def save(path: Path, packed: bool = False, /, **arrays) -> None:
    """Writes an .npz file as a whole, so that a stopped program never leaves half a file. An old file with the same arrays stays as it is.
    Otherwise `rebuild.py` would take it for a new one and run all steps again that read it. A `packed` file is smaller, but writing it takes longer."""
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    new = path.with_name(path.stem + ".new.npz")
    (np.savez_compressed if packed else np.savez)(new, **arrays)
    if equal(new, path):
        new.unlink()
    else:
        new.replace(path)


def solver(m):
    """Solves equations with a matrix that is the same across its diagonal and has no negative direction. All smoothing here is of that kind.
    The usual order of the unknowns is made for other matrices, and it takes about twice as long."""
    import scipy.sparse.linalg as sla

    return sla.splu(m.tocsc(), permc_spec="MMD_AT_PLUS_A", diag_pivot_thresh=0.0, options={"SymmetricMode": True})


def clothes_tools(*names):
    """Loads modules of tools/hero_human/fitting. Some of them need another module `common`, the one of tools/hero_human."""
    import importlib

    own = {k: sys.modules.pop(k) for k, m in list(sys.modules.items()) if getattr(m, "__file__", None) and Path(m.__file__).parent == HERE}
    at = sys.path.index(str(HERE))
    sys.path[at] = str(REPO / "tools/hero_human")
    try:
        return [importlib.import_module(n) for n in names]
    finally:
        for k, m in list(sys.modules.items()):
            if getattr(m, "__file__", None) and Path(m.__file__).parent == REPO / "tools/hero_human" and k in own:
                del sys.modules[k]
        sys.modules.update(own)
        sys.path[at] = str(HERE)
