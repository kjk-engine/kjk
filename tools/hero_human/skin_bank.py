"""Writes the skins, brows, eyes and painted hair that the character creator mixes from: `python skin_bank.py <mod folder>`.

They go to `<mod>/mpfb_skins`, so that a mod with the creator's heads needs no other folder:
    mpfbf, mpfbm        the plain skin of the women and the men
    chars/<name>        a finished skin, with `skin.json` (label, gender, the skin's natural tone, and how deep it folds when the face moves)
    shared              the pictures of the eyes, brows, lashes and teeth
    scalp/<style>.png   where a hair style paints the scalp
    stubble/<beard>.png where a beard paints the skin

The colour of a finished skin is stored for the pale body: it is divided by the skin's natural tone. One tone then colours the
face and the body, and every skin works with every tone. Where the light parts of a dark skin would not fit into the picture, the
whole picture is stored darker, and `gain` in `skin.json` says by how much. The lowest part of each neck runs into the body's skin
(`neck_band.py`). The nostrils, the ears and the inside of the mouth have the same shade as on a finished character (`stage.shaded`).
"""
from __future__ import annotations

import argparse
import json
import sys
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import numpy as np
from PIL import Image

import common as c

# This share of the texels may be cut off at the top of the picture.
CUT = 0.0005


def link(source: Path, target: Path) -> None:
    target.parent.mkdir(parents=True, exist_ok=True)
    target.unlink(missing_ok=True)
    try:
        target.hardlink_to(source)
    except OSError:
        target.write_bytes(source.read_bytes())


def natural_tone(face: Path, gender: str) -> np.ndarray:
    """The colour of the skin's neck, in shares of the body's neck colour."""
    sys.path.insert(0, str(Path(__file__).with_name("textures")))
    from skin_surface import neck_colour

    if not (face / "notes.json").is_file():
        # A skin that names no neck colour (`Look.neck`) keeps the neck of the plain skin, and it has no notes.
        return np.ones(3)
    neck = json.loads((face / "notes.json").read_text(encoding="utf8")).get("neck_rgb")
    if not neck:
        raise SystemExit(f"{face}/notes.json has no neck_rgb")
    return np.asarray(neck, np.float64) / neck_colour(gender, c.body(gender)).mean(0)


def neutral(picture: np.ndarray, tone: np.ndarray) -> tuple[np.ndarray, np.ndarray]:
    """The picture divided by the tone and by the gain, and the gain."""
    a = picture.astype(np.float32) / tone.astype(np.float32)
    top = np.quantile(a.reshape(-1, 3)[::7], 1 - CUT, axis=0)
    gain = np.maximum(top / 253.0, 1.0)
    return np.clip(a / gain.astype(np.float32) + 0.5, 0, 255).astype(np.uint8), gain


def skin(face: Path, out: Path, gender: str, facts: dict | None) -> str:
    """Writes one skin. A finished skin has `facts`, and the plain one has none."""
    import neck_band
    from stage import grey, shaded

    k = np.ones(3) if facts is None else natural_tone(face, gender)
    kept = c.HERO / "textures/neck" / f"bank_{face.name}"
    neck_band.clean(face, kept, gender, factor=k)
    out.mkdir(parents=True, exist_ok=True)
    for n in ("normal", "rough"):
        link(kept / f"face_{n}.png", out / f"face_{n}.png")
    c.save_picture(out / "face_cavity.png", (shaded(grey(kept / "face_cavity.png"), face, gender) * 255 + 0.5).astype(np.uint8))
    thin = face / "face_thin.png"
    link(thin if thin.is_file() else c.HERO / "textures" / c.PREFIX[gender] / "face_thin.png", out / "face_thin.png")
    gain = np.ones(3)
    if facts is None:
        link(kept / "face_color.png", out / "face_color.png")
    else:
        a, gain = neutral(np.asarray(Image.open(kept / "face_color.png").convert("RGB")), k)
        c.save_picture(out / "face_color.png", a)
        numbers = {"tone": [round(float(x), 4) for x in k], "gain": [round(float(x), 4) for x in gain]}
        text = json.dumps({**facts, "gender": gender, **numbers}, indent=1, ensure_ascii=False)
        (out / "skin.json").write_text(text, encoding="utf8")
    plain = c.HERO / "textures" / c.PREFIX[gender] / "layers"
    own = face / "layers"
    for f in sorted(plain.glob("*.png")):
        link(own / f.name if (own / f.name).is_file() else f, out / "layers" / f.name)
    return f"{out.name}: tone {np.round(k, 3).tolist()}, gain {np.round(gain, 3).tolist()}"


def library() -> list[tuple[Path, str, dict]]:
    """Every finished skin with its gender and its facts: the heroes and the invented people."""
    out = []
    for f in sorted((c.HERO / "characters").glob("*.json")):
        spec, face = json.loads(f.read_text(encoding="utf8")), c.HERO / "textures/chars" / f.stem
        if (face / "face_color.png").is_file():
            out.append((face, spec["gender"], {"label": spec.get("label", f.stem.capitalize()), "folds": spec.get("look", {}).get("skin_keys", {}).get("wrinkles", 0.0)}))
    listed = Path(__file__).with_name("skins.json")
    labels = json.loads(listed.read_text(encoding="utf8")) if listed.is_file() else {}
    for face in sorted((c.HERO / "textures/skins").glob("[fm]_*")):
        if (face / "face_color.png").is_file() and face.name in labels:
            out.append((face, {"f": "female", "m": "male"}[face.name[0]], {"label": labels[face.name]["label"], "folds": labels[face.name].get("wrinkles", 0.0)}))
    return out


def pictures(out: Path) -> None:
    for f in sorted((c.HERO / "textures/shared").glob("*.png")):
        link(f, out / "shared" / f.name)
    for folder, kind, name in (("hair", "scalp", "scalp_hair"), ("beards", "stubble", "skin_hair")):
        for f in sorted((c.HERO / folder).glob(f"*/{name}.png")):
            style = f.parent.name
            if not style.startswith("_") and style.rsplit("_v", 1)[-1] != "1":
                link(f, out / kind / f"{style}.png")


def build(mod: Path, only: list[str], jobs: int) -> None:
    out = mod / "mpfb_skins"
    todo = [(c.HERO / "textures" / c.PREFIX[g], out / c.PREFIX[g], g, None) for g in c.GENDERS]
    todo += [(face, out / "chars" / face.name, g, facts) for face, g, facts in library()]
    todo = [t for t in todo if not only or t[0].name in only]
    with ProcessPoolExecutor(jobs) as pool:
        for line in pool.map(skin, *zip(*todo)):
            print(line, flush=True)
    pictures(out)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("mod", type=Path)
    p.add_argument("--only", nargs="*", default=[], help="the names of the skins to write again")
    p.add_argument("--jobs", type=int, default=2)
    a = p.parse_args()
    build(a.mod.resolve(), a.only, a.jobs)
