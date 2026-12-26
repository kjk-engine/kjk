"""The slider table of a version 2 morph bank, and the reader of the files that `sliders.py` writes. Needs only NumPy."""
from __future__ import annotations

import json
import os
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
WORK = Path(os.environ.get("MPFB_WORK_DIR", HERE.parent / "work_mpfb")).resolve()
OUT = Path(os.environ.get("BODY_SHAPE_OUT", WORK / "h4_body")).resolve()

# id, label, group, what the channels are called. Every slider runs from -1 to 1 and rests at 0.
BODY = (
    ("weight", "Weight", "Whole body", "macro"),
    ("muscle", "Muscle", "Whole body", "macro"),
    ("age", "Age", "Whole body", "macro"),
    ("proportions", "Frame", "Whole body", "macro"),
    ("gender", "Body type", "Whole body", "macro"),
    ("height", "Height", "Whole body", "macro"),
    ("neck_width", "Neck width", "Neck and shoulders", "bipolar"),
    ("neck_length", "Neck length", "Neck and shoulders", "bipolar"),
    ("trapezius", "Trapezius", "Neck and shoulders", "bipolar"),
    ("shoulder_width", "Shoulder width", "Neck and shoulders", "bipolar"),
    ("shoulder_muscle", "Shoulder muscle", "Neck and shoulders", "bipolar"),
    ("torso_width", "Ribcage width", "Torso", "bipolar"),
    ("chest_depth", "Ribcage depth", "Torso", "bipolar"),
    ("torso_vshape", "V shape", "Torso", "bipolar"),
    ("pectorals", "Chest muscle", "Torso", "bipolar"),
    ("cupsize", "Bust size", "Torso", "macro"),
    ("firmness", "Bust height", "Torso", "macro"),
    ("waist_size", "Waist", "Waist and hips", "bipolar"),
    ("stomach_tone", "Flat stomach", "Waist and hips", "bipolar"),
    ("flanks", "Flanks", "Waist and hips", "bipolar"),
    ("hip_width", "Hip width", "Waist and hips", "bipolar"),
    ("hip_depth", "Hip depth", "Waist and hips", "bipolar"),
    ("glute_volume", "Buttock size", "Waist and hips", "bipolar"),
    ("glute_lift", "Buttock height", "Waist and hips", "bipolar"),
    ("upperarm_muscle", "Upper arms", "Arms and legs", "bipolar"),
    ("forearm_muscle", "Forearms", "Arms and legs", "bipolar"),
    ("thigh_muscle", "Thighs", "Arms and legs", "bipolar"),
    ("calf_muscle", "Calves", "Arms and legs", "bipolar"),
)
FACE = (
    ("head_width", "Head width", "Head"), ("head_length", "Head length", "Head"), ("face_shape", "Jaw angle", "Head"),
    ("forehead_height", "Forehead height", "Head"), ("brow_height", "Brow height", "Eyes and brows"),
    ("brow_tilt", "Brow tilt", "Eyes and brows"), ("eye_size", "Eye size", "Eyes and brows"),
    ("eye_spacing", "Eye spacing", "Eyes and brows"), ("nose_width", "Nose width", "Nose"),
    ("nose_length", "Nose length", "Nose"), ("nose_tip", "Nose tip", "Nose"), ("cheekbones", "Cheekbones", "Cheeks"),
    ("cheek_fullness", "Cheek fullness", "Cheeks"), ("mouth_width", "Mouth width", "Mouth"), ("upper_lip", "Upper lip", "Mouth"),
    ("chin_width", "Chin width", "Chin and jaw"), ("chin_projection", "Chin depth", "Chin and jaw"), ("jaw_drop", "Jaw height", "Chin and jaw"),
)


def corr_name(a: str, b: str) -> str:
    return f"corr:{a}*{b}"


def corr_parts(name: str) -> list[str]:
    return name.removeprefix("corr:").split("*")


def with_corrections(parts, names) -> list[tuple[str, float]]:
    """Adds the correcting channels to a list of (channel, weight). A correction weighs the product of its two channels."""
    w: dict[str, float] = {}
    for n, x in parts:
        w[n] = w.get(n, 0.0) + x
    out = list(w.items())
    for n in names:
        if n.startswith("corr:"):
            a, b = corr_parts(n)
            if w.get(a) and w.get(b):
                out.append((n, w[a] * w[b]))
    return out


def slider_table(channels) -> list[dict]:
    """The sliders whose channels are in the bank. A slider with one end only goes to that end."""
    have, out = set(channels), []
    rows = [(i, l, "body", g, k) for i, l, g, k in BODY] + [(i, l, "face", g, "bipolar") for i, l, g in FACE]
    for i, label, tab, group, kind in rows:
        neg, pos = (f"{kind}:{i}:{e}" for e in (("min", "max") if kind == "macro" else ("neg", "pos")))
        neg, pos = neg if neg in have else None, pos if pos in have else None
        if neg or pos:
            out.append({"id": i, "label": label, "tab": tab, "group": group, "neg": neg, "pos": pos,
                        "min": -1.0 if neg else 0.0, "max": 1.0 if pos else 0.0, "default": 0.0})
    return out


def load(gender: str, base: np.ndarray) -> tuple[dict, dict, dict]:
    """The movement of the skin and of the underwear for every body channel in metres, and how far each bone moves.

    `base` is the body that the caller exports. The channels fit only the body that they were made for.
    """
    files = [OUT / f"body_{n}_{gender}.npz" for n in ("channels", "cloth")]
    how = "Run shape_space.py and then sliders.py in tools/mpfb_mannequin/body_shape, with the gender as argument."
    missing = [str(p) for p in files if not p.is_file()]
    if missing:
        raise FileNotFoundError(f"The body sliders have not been made: {', '.join(missing)}. {how}")
    with np.load(files[0]) as z, np.load(files[1]) as c:
        if z["base"].shape != base.shape or np.abs(z["base"] - base).max() > 1e-5:
            raise ValueError(f"The body sliders in {files[0]} were made for another {gender} body. {how}")
        names = [k for k in z.files if ":" in k]
        return {k: z[k].astype(np.float64) for k in names}, {k: c[k].astype(np.float64) for k in names}, json.loads(str(z["bones"]))
