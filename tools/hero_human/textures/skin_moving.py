"""Draws the wrinkles that a moving face makes: `python skin_moving.py <female|male> [preview.png]`.

The picture `face_wrinkles.png` goes into the folder of the plain skin, and `stage.py` packs it as `<face>_w.tpc` for every skin of that gender.
Its channels hold the relief of four movements: red the raised brows, green the lowered brows and the wrinkled nose, blue the narrowed eyes, and
alpha the smile. Grey 0.5 is the skin at rest, and black and white are 0.6 mm below and above it. The engine mixes the channels by how far the
face moves (`crates/game/src/face_rig/wrinkles.rs`), so a resting face shows none of them. The lines of old skin lie in the same places
(`skin_marks.wrinkles`).

Raised brows fold nothing below the brows. There the red says how much blood shows in the skin, from 0.5 (none) to 1 (`blood`).
"""
from __future__ import annotations

import sys
from pathlib import Path

import numpy as np
from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import common as c  # noqa: E402
import skin_marks as marks  # noqa: E402
import skin_structure as st  # noqa: E402
from gpu import down, half, row, up, xp  # noqa: E402

RANGE = 1.2  # millimetres from black to white
SIZE = 2048


def groove(d: xp.ndarray, wide: float) -> xp.ndarray:
    """A furrow at distance `d`: a narrow valley between two soft rolls of skin. It is about 1 deep in the middle."""
    return 0.45 * np.exp(-((d / wide) ** 2)) + 0.60 * np.exp(-((d / (2.4 * wide)) ** 2)) - 0.30 * np.exp(-(((np.abs(d) - 3.4 * wide) / (2.2 * wide)) ** 2))


def bulge(d: xp.ndarray, high: float, reach: float) -> xp.ndarray:
    """Skin that is pushed over a fold. `d` is the distance from the fold, above zero on the side that bulges."""
    over = np.maximum(d, 0)
    return high * (1 - np.exp(-((over / 1.7) ** 2))) * np.exp(-((over / reach) ** 2))


def furrows(phase: xp.ndarray, gap: xp.ndarray | float, wide: float, rng, noise, p: xp.ndarray, broken: float = 0.5) -> xp.ndarray:
    """A furrow wherever `phase` is a whole number. `gap` is how many millimetres one step is."""
    k = np.round(phase)
    each = up(rng.uniform(0.60, 1.0, 512))[k.astype("i4") % 512]
    along = np.clip(0.85 + broken * noise(p * row(1, 0.35, 1) + (k * 13.7)[:, None], 16.0, 5), 0.1, 1.15)
    return each * along * groove((phase - k) * gap, wide)


def moving(skin, noise, share: dict, seed: int) -> xp.ndarray:
    """The height in millimetres of the four movements' wrinkles at each texel."""
    rng, p, at = np.random.default_rng(seed + 200), skin.p, marks.places(skin)
    x, y = np.abs(p[:, 0]), p[:, 1]
    front = c.smoothstep(20, 60, p[:, 2])
    out = xp.zeros((len(p), 4), "f4")

    # Raised brows fold the forehead. The folds rise over each brow, sink in the middle, and are strongest above the brows.
    soft = np.sqrt(x**2 + 64) - 8
    rise = y - 3.4 * np.sin(np.pi * np.clip(soft, 0, 60) / 78) ** 2 + 1.3 * noise(p, 30.0, 0) + 0.30 * noise(p, 8.0, 1)
    field = share["forehead_region"] * (1 - c.smoothstep(36, 60, x + 4 * noise(p, 16.0, 2))) * c.smoothstep(at["brow"] + 6, at["brow"] + 13, y)
    field = field * (1 - 0.75 * c.smoothstep(at["brow"] + 28, at["brow"] + 58, y))
    out[:, 0] = -0.34 * furrows(rise / 8.2, 8.2, 1.15, rng, noise, p) * field

    # Lowered brows fold the skin between them upright, and across the root of the nose. A wrinkled nose folds along its sides.
    frown = xp.zeros(len(p), "f4")
    for own_side, (middle, tall, deep) in enumerate(((8.2, 9.5, 1.0), (9.2, 8.0, 0.85))):
        own = (p[:, 0] > 0) == bool(own_side)
        frown += own * deep * groove(x - middle - 0.16 * (y - at["brow"]) - 0.6 * noise(p, 9.0, 3), 1.25) * np.exp(-(((y - at["brow"] - 3) / tall) ** 2))
    swell = np.exp(-((x / 5.0) ** 2) - ((y - at["brow"] - 2) / 9.0) ** 2)
    root_y = at["brow"] - 15.0
    root = groove(y - root_y + 0.012 * x**2 - 0.5 * noise(p, 8.0, 1), 1.0) * np.exp(-((x / 10.0) ** 2))
    root += 0.55 * groove(y - root_y - 5.5 + 0.012 * x**2 - 0.5 * noise(p, 8.0, 2), 0.9) * np.exp(-((x / 8.0) ** 2))
    wing = at["wing"]
    along = (y - 0.75 * x + 0.8 * noise(p, 9.0, 4)) / 4.6
    middle_y = 0.5 * (root_y + wing[1]) + 7.0
    bunny = furrows(along, 3.7, 0.75, rng, noise, p) * np.exp(-(((x - 13.5) / 4.2) ** 2) - ((y - middle_y) / 9.5) ** 2) * front
    out[:, 1] = (-0.34 * frown + 0.10 * swell - 0.22 * root - 0.16 * bunny) * front

    # Narrowed eyes fold the skin beside the outer corner like a fan, and in arcs below the lower lid.
    outer, inner = at["outer"], at["inner"]
    dx = np.hypot(x - outer[0], np.minimum(p[:, 2] - outer[2], 0)) * np.sign(x - outer[0])
    dy = y - outer[1]
    r, turn = np.hypot(dx, dy), np.arctan2(dy, dx)
    fan = furrows((turn + 0.08 * noise(p, 14.0, 4) + 0.012 * r) / 0.34, 0.34 * np.maximum(r, 3), 0.72, rng, noise, p, 0.35)
    fan *= c.smoothstep(3.5, 9.0, r) * (1 - c.smoothstep(15 + 5 * noise(p, 9.0, 5), 30.0, r)) * (1 - c.smoothstep(0.72, 1.05, np.abs(turn + 0.10)))
    ring = at["ring"]
    low = ring[ring[:, 1] < np.interp(ring[:, 0], [inner[0], outer[0]], [inner[1], outer[1]])]
    low = low[np.argsort(low[:, 0])]
    below = (xp.interp(x, up(low[:, 0]), up(low[:, 1])) - y).astype("f4")
    ends = c.smoothstep(inner[0] - 4, inner[0] + 7, x) * (1 - c.smoothstep(outer[0] - 3, outer[0] + 9, x)) * front
    bag = furrows((below + 0.12 * np.abs(x - 34) + 0.8 * noise(p, 11.0, 0)) / 4.4, 4.4, 0.72, rng, noise, p, 0.4)
    bag = bag * ends * c.smoothstep(3.5, 6.0, below) * (1 - c.smoothstep(9.0, 16.0, below))
    out[:, 2] = -0.24 * fan - 0.18 * bag

    # A smile deepens the fold from the nose to beside the mouth, and folds the cheek beside the mouth's corner in arcs.
    mouth = at["mouth"]
    fold = marks.smile_fold(at)
    d, t = marks.near_line(p + 0.5 * xp.stack([noise(p, 10.0, k) for k in range(3)], 1), fold)
    ways = c.smoothstep(0.0, 0.10, t) * (1 - c.smoothstep(0.55, 1.0, t))
    # The cheek bulges over the fold, and the skin beside the mouth stays flat. So the fold is a step with a narrow bottom.
    line = fold[np.argsort(fold[:, 1])]
    beyond = np.where(x > xp.interp(xp.ascontiguousarray(y), up(line[:, 1]), up(line[:, 0])), 1.0, -1.0)
    side = (0.75 * np.exp(-((d / 0.85) ** 2)) + 0.65 * np.exp(-((d / 2.2) ** 2)) - bulge(d * beyond, 1.0, 7.0)) * ways
    arc = marks.curve([[mouth[0] + 15.5, mouth[1] + 9], [mouth[0] + 18, mouth[1]], [mouth[0] + 16, mouth[1] - 11]])
    d, t = marks.near_line(p + 0.7 * xp.stack([noise(p, 10.0, k + 2) for k in range(3)], 1), arc)
    outside = 0.40 * groove(d, 1.6) * c.smoothstep(0.0, 0.3, t) * (1 - c.smoothstep(0.6, 1.0, t))
    out[:, 3] = (-0.34 * side - 0.30 * outside) * front
    out[:, 0] += 0.5 * RANGE * blood(noise, p, at)
    return out


def blood(noise, p: xp.ndarray, at: dict) -> xp.ndarray:
    """How much blood shows in the skin at each texel, from 0 to 1: on the cheeks and the nose, and a little on the chin."""
    x, y, wing = np.abs(p[:, 0]), p[:, 1], at["wing"]
    front = c.smoothstep(15, 55, p[:, 2])
    spot = lambda px, py, wide, high: np.exp(-(((x - px) / wide) ** 2) - ((y - py) / high) ** 2)  # noqa: E731
    cheek = 0.9 * spot(wing[0] + 17, wing[1] + 4, 21, 15) + 0.35 * spot(wing[0] + 36, wing[1] + 9, 17, 15)
    nose = 0.75 * spot(0, at["nose_low"] + 9, 11, 9) + 0.30 * spot(wing[0], wing[1], 5, 7)
    chin = 0.18 * spot(0, at["lip_low"] - 17, 14, 8)
    # Blood lies in patches, with fine veins between them.
    patches = 0.92 + 0.10 * noise(p, 7.0, 1) + 0.09 * noise(p, 2.6, 2)
    out = np.clip(cheek + nose + chin, 0, 1) * np.clip(patches, 0.3, 1.2) * front
    return np.clip(out, 0, 1) * (1 - c.smoothstep(at["brow"] - 22, at["brow"] - 14, y))


def main() -> None:
    gender = sys.argv[1]
    skin, noise = st.skin_of(gender), st.Noise(21)
    g = c.gnm()
    share = {"forehead_region": skin.soft(g.group("forehead_region").astype(np.float32), 6.0)}
    a = moving(skin, noise, share, {"female": 3, "male": 4}[gender])
    left = float(xp.median((skin.at % st.SIZE)[skin.p[:, 0] > 30])) / st.SIZE
    print(gender, "the left side lies at", round(left, 2), "deepest", a.min(0).round(2), "highest", a.max(0).round(2))
    if left < 0.5:
        raise SystemExit("The engine expects the character's left side on the right half of the picture.")
    picture = down((half(skin.picture(np.clip(0.5 + a / RANGE, 0, 1), 0.5)) * 255 + 0.5).astype("u1"))
    out = c.HERO / "textures" / c.PREFIX[gender] / "face_wrinkles.png"
    Image.fromarray(picture, "RGBA").save(out)
    if len(sys.argv) > 2:
        shown = np.concatenate([picture[..., k] for k in range(4)], 1)
        Image.fromarray(shown).crop((0, int(0.1 * SIZE), 4 * SIZE, int(0.75 * SIZE))).resize((2400, 390)).save(sys.argv[2])


if __name__ == "__main__":
    main()
