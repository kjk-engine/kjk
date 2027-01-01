"""Studio pictures of the body sliders. The underwear stays on in every picture.

  python pictures.py <work folder> <female|male> <set> [row ...]

The work folder holds the exported mod with a version 2 bank in `mod2`. The pictures go to `shots/<gender>/<set>` and one sheet per eight rows
to `sheets`. Sets: `ends` (every slider at both ends, standing), `poses` (both ends in a run, an attack and a crouch) and
`stacks` (many sliders at once, standing and in the same poses). Naming rows limits the run to those rows.

Studio cannot read a version 2 bank yet. A copy of the mod in `modt` gets a version 1 bank, in which the four new sliders
have the names of face sliders. Every stack, with its corrections, is one more channel there, also under such a name.
The joints stay where they are in these pictures, because a version 1 bank cannot move them.
"""
from __future__ import annotations

import os
import struct
import subprocess
import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFont

import bank

KIT = bank.WORK / "agent_kit"
BORROW = {"trapezius": "nose_width", "shoulder_muscle": "nose_length", "flanks": "mouth_width", "glute_lift": "upper_lip"}
SPARE = ("nose_tip", "eye_size", "eye_spacing", "brow_height", "brow_tilt", "forehead_height")
KEYS = ("gender", "age", "muscle", "weight", "proportions", "height", "cupsize", "firmness")
REST = {"female": (0.0, 0.45, 0.48, 0.43, 0.52, 0.50, 0.50, 0.65), "male": (1.0, 0.52, 0.62, 0.48, 0.54, 0.54, 0.0, 0.50)}
# clip, time / length, camera yaw, camera pitch, target height, distance, light yaw
FRONT, QUARTER, SIDE, BACK = (("pause1 t=0.5/6.667", y, -3, 0.93, 4.6, l) for y, l in ((0, 0), (45, 20), (90, 60), (180, 180)))
RUN = ("run t=0.269/0.733", 60, -5, 0.93, 4.6, 40)
RUN_BACK = ("run t=0.5/0.733", 215, -5, 0.93, 4.6, 190)
ATTACK = ("g2r1 t=0.5/1.467", 30, -5, 0.93, 4.8, 20)
ATTACK_BACK = ("g5r1 t=0.858/1.467", 200, -5, 0.93, 4.8, 180)
CROUCH = ("BOTH_CROUCH1IDLE t=0.0/0.1", 40, -5, 0.70, 4.2, 20)
CROUCH_BACK = ("BOTH_CROUCH1IDLE t=0.0/0.1", 205, -5, 0.70, 4.2, 180)
FLIP = ("BOTH_FLIP_B t=0.257/0.500", 266, -20, 0.96, 4.8, 180)
# Studio builds the character again when the light turns, and then goes back to the last clip of KOTOR. A clip of Jedi
# Academy (BOTH_...) therefore has to follow a picture with the same light.
VIEWS = {"ends": (FRONT, QUARTER, SIDE, BACK), "poses": (RUN, ATTACK, CROUCH, ATTACK_BACK),
         "stacks": (FRONT, QUARTER, SIDE, BACK, RUN, RUN_BACK, ATTACK, CROUCH, ATTACK_BACK, CROUCH_BACK, FLIP)}
STACKS = {
    "base": {},
    "heavy": dict(weight=1, waist_size=1, stomach_tone=-1, flanks=1, hip_width=1, glute_volume=1, thigh_muscle=1, cupsize=1),
    "strong": dict(muscle=1, shoulder_width=1, shoulder_muscle=1, upperarm_muscle=1, forearm_muscle=1, torso_vshape=1, trapezius=1, pectorals=1, thigh_muscle=1, calf_muscle=1, neck_width=1),
    "heavy and strong": dict(weight=1, muscle=1, proportions=1),
    "thin": dict(weight=-1, muscle=-1, proportions=-1, waist_size=-1, upperarm_muscle=-1, thigh_muscle=-1, calf_muscle=-1, hip_width=-1, glute_volume=-1, shoulder_width=-1),
    "pear": dict(shoulder_width=-1, torso_width=-1, waist_size=-1, hip_width=1, glute_volume=1, thigh_muscle=1, cupsize=-1),
    "old": dict(age=1, weight=0.5, muscle=-0.6, firmness=-1, glute_lift=-1),
    "other body type": dict(gender=1, muscle=0.6),
}


def read(b: bytes) -> tuple[bytes, list[int], dict]:
    """The start of a bank up to its channels, the number of points of each mesh, and the raw parts of each channel."""
    assert b[:5] == b"MPFBM"
    o = 8

    def text(o):
        n = struct.unpack_from("<H", b, o)[0]
        return b[o + 2:o + 2 + n].decode(), o + 2 + n

    _, o = text(o)
    o += 11 * 4
    assert struct.unpack_from("<H", b, o)[0] == 0
    o += 2
    sizes = []
    meshes = struct.unpack_from("<H", b, o)[0]
    o += 2
    for _ in range(meshes):
        _, o = text(o + 1)
        sizes.append(struct.unpack_from("<I", b, o)[0])
        o += 4
    count, at = struct.unpack_from("<H", b, o)[0], o
    o += 2
    out = {}
    for _ in range(count):
        name, o = text(o)
        parts = []
        n = struct.unpack_from("<H", b, o)[0]
        o += 2
        for _ in range(n):
            mesh, scale, k = struct.unpack_from("<HfI", b, o)
            o += 10
            parts.append((mesh, np.frombuffer(b, "<u4", k, o), np.frombuffer(b, "<i2", 3 * k, o + 4 * k).reshape(-1, 3) * scale,
                          np.frombuffer(b, "<i1", 3 * k, o + 10 * k).reshape(-1, 3)))
            o += 13 * k
        out[name] = parts
    return b"MPFBM001" + b[8:at], sizes, out


def packed(name: str, parts) -> bytes:
    o = [struct.pack("<H", len(name)), name.encode(), struct.pack("<H", len(parts))]
    for mesh, idx, move, turn in parts:
        scale = max(float(np.abs(move).max()) / 32767, 1e-7)
        o += [struct.pack("<HfI", mesh, scale, len(idx)), idx.astype("<u4").tobytes(), np.rint(move / scale).astype("<i2").tobytes(),
              np.clip(np.rint(turn), -127, 127).astype("<i1").tobytes()]
    return b"".join(o)


def convert(src: Path, dst: Path, gender: str) -> None:
    start, sizes, ch = read(src.read_bytes())
    out = {}
    for name, parts in ch.items():
        kind, sid, end = (name.split(":") + ["", ""])[:3]
        if kind != "corr" and sid not in BORROW.values() and sid not in SPARE:
            out[f"{kind}:{BORROW[sid]}:{end}" if sid in BORROW else name] = parts
    for row, values in STACKS.items():
        if not values:
            continue
        both = bank.with_corrections([(n, w) for k, v in values.items() for n, w in ends(gender, k, v) if n in ch], ch)
        total = {}
        for n, w in both:
            for mesh, idx, move, turn in ch[n]:
                m, t = total.setdefault(mesh, (np.zeros((sizes[mesh], 3)), np.zeros((sizes[mesh], 3))))
                m[idx] += w * move
                t[idx] += w * turn
        sid, sign = slot(row)
        out[f"bipolar:{sid}:{'pos' if sign > 0 else 'neg'}"] = [(k, *(lambda i: (i, m[i], t[i]))(np.nonzero(np.abs(m).max(1) + np.abs(t).max(1) > 1e-6)[0])) for k, (m, t) in total.items()]
    dst.write_bytes(start + struct.pack("<H", len(out)) + b"".join(packed(n, p) for n, p in out.items()))


def ends(gender: str, slider: str, value: float) -> list:
    """The channel and weight for a slider between -1 and 1."""
    if slider == "gender":
        return [("macro:gender:max" if gender == "female" else "macro:gender:min", value)]
    a, b = ("max", "min") if slider in KEYS else ("pos", "neg")
    return [(f"{'macro' if slider in KEYS else 'bipolar'}:{slider}:{a if value > 0 else b}", abs(value))]


def slot(row: str) -> tuple[str, int]:
    """The face slider, and its end, that shows a stack."""
    i = [k for k, v in STACKS.items() if v].index(row)
    return SPARE[i // 2], 1 if i % 2 == 0 else -1


def test_mod(work: Path, gender: str) -> Path:
    out = work / "modt"
    for f in (work / "mod2").rglob("*"):
        t = out / f.relative_to(work / "mod2")
        if f.is_dir():
            t.mkdir(parents=True, exist_ok=True)
        elif f.suffix != ".mpfbm" and not t.exists():
            t.parent.mkdir(parents=True, exist_ok=True)
            os.link(f, t)
    f = work / "mod2/mpfb_morphs" / ("mpfbf.mpfbm" if gender == "female" else "mpfbm.mpfbm")
    tmp = out / "mpfb_morphs" / f"{f.name}.{os.getpid()}"
    convert(f, tmp, gender)
    os.replace(tmp, out / "mpfb_morphs" / f.name)
    return out


def line(gender: str, values: dict, view) -> str:
    clip, yaw, pitch, height, dist, light = view
    macro, morph = [], []
    for k, w in values.items():
        if k in KEYS:
            n = REST[gender][KEYS.index(k)]
            if k == "gender":
                x = w if gender == "female" else 1 - w
            else:
                x = n + w * ((1 - n) if w > 0 else (n - (0.28 if k == "age" else 0)))
            macro.append(f"{k}:{x:.4f}")
        else:
            morph.append(f"{BORROW.get(k, k)}:{w}")
    f = gender == "female"
    s = f"KJK-REPRO/1 clip={clip} f=1 spd=0.10 play=0 | char=k1:{'p_bastilaba' if f else 'p_carthba'} app={4 if f else 6} sex={gender[0]} fit={'supported' if f else 'natural'} uw=athletic"
    s += f" | cam=t[0.00,0.00,{height}] d={dist} y={yaw} p={pitch} fov=26.0"
    s += (" | macro=" + ",".join(macro) if macro else "") + (" | morph=" + ",".join(morph) if morph else "")
    return s + f" | phys=off | light={light} lod=high dbg=off"


def file(row: str, i: int) -> str:
    # Studio takes only plain letters in a file name.
    return f"{row.replace(' +', '_high').replace(' -', '_low').replace(' ', '_')}.{i}"


def main():
    work, gender, name = Path(sys.argv[1]).resolve(), sys.argv[2], sys.argv[3]
    only = sys.argv[4:]
    if name == "stacks":
        rows = {k: ({slot(k)[0]: slot(k)[1]} if v else {}) for k, v in STACKS.items()}
    else:
        ids = [i for i, *_ in bank.BODY if i != "gender" and (gender == "female" or i not in ("cupsize", "firmness"))]
        rows = {"base": {}, "gender +": {"gender": 1}}
        for i in ids:
            rows[f"{i} -"], rows[f"{i} +"] = {i: -1}, {i: 1}
    if only:
        rows = {k: v for k, v in rows.items() if k in only or k.split(" ")[0] in only}
    views = VIEWS[name]
    out = work / "shots" / gender / name
    out.mkdir(parents=True, exist_ok=True)
    lst = out / f"list_{os.getpid()}.lst"
    lst.write_text("".join(f"{file(r, i)}\n{line(gender, v, w)}\n" for r, v in rows.items() for i, w in enumerate(views)), encoding="utf8")
    subprocess.run([sys.executable, str(KIT / "shoot.py"), str(test_mod(work, gender)), gender, str(lst), str(out)], check=True, stdout=subprocess.DEVNULL)
    lst.unlink()
    sheet(work, gender, name, rows, len(views), out)


def sheet(work: Path, gender: str, name: str, rows: dict, views: int, out: Path) -> None:
    wide = name != "ends"
    font = ImageFont.truetype("C:/Windows/Fonts/segoeui.ttf", 20)
    keys = list(rows)
    per_line = 1 if views > 4 else 2
    lines = 3 if views <= 4 else 4
    (work / "sheets").mkdir(exist_ok=True)
    for page in range(0, len(keys), per_line * lines):
        part = keys[page:page + per_line * lines]
        w, h = (380, 480) if wide else (230, 480)
        img = Image.new("RGB", (per_line * views * w, -(-len(part) // per_line) * (h + 26)), (20, 22, 26))
        d = ImageDraw.Draw(img)
        for n, k in enumerate(part):
            x0, y0 = (n % per_line) * views * w, (n // per_line) * (h + 26)
            d.text((x0 + 6, y0), k, fill="white", font=font)
            for i in range(views):
                p = Image.open(out / f"{file(k, i)}.png").convert("RGB")
                cw = p.height * w // h
                p = p.crop(((p.width - cw) // 2, 0, (p.width + cw) // 2, p.height)).resize((w, h), Image.LANCZOS)
                img.paste(p, (x0 + i * w, y0 + 26))
        path = work / "sheets" / f"{name}_{gender}_{page // (per_line * lines) + 1}{'_part' if len(rows) < 9 and name != 'stacks' else ''}.png"
        img.save(path)
        print(path)


if __name__ == "__main__":
    main()
