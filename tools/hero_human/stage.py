"""Makes a mod folder with the new heads on the current bodies: `python stage.py <mod folder> [female male]`.

Body files come from the live character mod. Textures of the live mod are linked and are never written to.
Every texture that this script makes is written to a new file first and then put in place.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import threading
from concurrent.futures import ProcessPoolExecutor, ThreadPoolExecutor
from pathlib import Path

import numpy as np
from PIL import Image
from scipy.ndimage import gaussian_filter, maximum_filter

import common as c
from head_parts import WET_ROOM

mhr = c.exporter()

Image.MAX_IMAGE_PIXELS = None
LIVE = c.WORK / "mod_mhr_character"
# The bodies with their version 2 slider banks. The live mod still has the older ones.
BODIES = c.WORK / "h4_body/mod2"
SHARED = c.HERO / "textures/shared"
BODY = {"female": "p_bastilaba", "male": "p_carthba"}
# The film curve takes colour out of bright skin, so the skin is a little warmer here than in the pictures.
SKIN = {"skin_sss": 0.30, "skin_sheen": 0.24, "skin_micro_scale": 64, "skin_micro_strength": 0.085, "skin_oil_roughness": 0.30,
        "skin_oil_strength": 1.6, "skin_tone": [1.0, 0.98, 0.965]}
# Only the head has a map of its thin parts, and only the body has the map for flexing muscles.
# `wrinkles` is how deep the skin folds when the face moves. A young face has almost none. The folds of a smile (`skin_folds`) are there at any age,
# and `skin_flush` is how red the cheeks and the nose are.
SKIN_HEAD, SKIN_BODY = {"skin_thin": 0.7, "wrinkles": 0.02, "skin_folds": 0.45, "skin_flush": 0.55}, {"skin_def_masks": 1}
EYE = "eye_shader 1; eye_iris_r 0.141; eye_pupil 0.36; eye_ring 0.12; eye_light_size 0.10; sclera_tint 0.96 0.94 0.93; eye_tint 0.90 0.90 0.90"
WET = "wet_shader 1; wet_strength 2.4; wet_rough 0.04; wet_light_size 0.06"
# Light spreads inside gums, tongues and teeth as it does in skin, and spit covers them all. They have no pores.
TEETH = "skin_sss 0.42; skin_sheen 0; skin_micro_strength 0; skin_oil_roughness 0.18; skin_oil_strength 0.8; skin_tone 1 1 1; skin_film 1; skin_film_size 0.075"
# The colour of the light deep inside the mouth.
FLESH_LIGHT = (0.86, 0.56, 0.48)
LASH = "hair_shader 1; hair_soft 1; hair_shine 0.05; hair_through 0.1; hair_root 0; hair_inside 0; hair_vary 0.2; hair_rough 0.6"
BROW = "hair_shader 1; hair_soft 1; hair_flow 1; hair_shine 0.22; hair_through 0.2; hair_root 0.2; hair_inside 0; hair_vary 0.5; hair_rough 0.62"
LOOK = {
    "female": {"eye": "eye_blue_grey_color", "brow": "brow_natural", "lash": "lash_natural", "brow_keys": {"hair_tint": [0.36, 0.25, 0.19]}},
    "male": {"eye": "eye_hazel_color", "brow": "brow_male", "lash": "lash_short", "brow_keys": {"hair_tint": [0.27, 0.19, 0.15]}},
}
TONE = {"female": (205, 158, 136), "male": (190, 141, 117)}


# The largest size of each kind of picture. The colours and the normals of faces and hair stay at their full size.
SIZES = (("_teeth_rm", 1024), ("_teeth", 2048), ("_eye_n", 1024), ("_brow_n", 1024), ("_brow_rm", 1024), ("undw_n", 1024), ("undw_rm", 1024), ("_rm", 2048), ("01", 2048), ("01_n", 2048), ("_eye", 2048))


def packing(name: str, img: Image.Image, normal: bool) -> list[str]:
    """How the pixels of a texture are stored: BC7 or BC5, which take 1 byte for each pixel, or as they are when the picture is tiny."""
    if max(img.size) <= 64:
        return ["--format", "rgba8" if img.mode == "RGBA" else "rgb8"] + ["--normal-map"] * normal
    masked = img.mode == "RGBA" and img.getchannel("A").getextrema()[0] < 255
    out = ["--format", "bc5"] if normal and not masked else ["--format", "bc7"] + ["--normal-map"] * normal
    most = next((k for end, k in SIZES if name.endswith(end) or (end == "_teeth" and end in name)), 4096)
    if max(img.size) > most:
        out += ["--max-size", str(most)]
    # Hair is cut out along its alpha. The smaller detail levels must cover as much as the largest one.
    return out + ["--keep-coverage"] * (name.endswith("_hr") or (name.startswith("hr_") and not name.endswith(("_n", "_rm", "l", "g"))))


def compile_texture(image: Image.Image | Path, out: Path, kind: str, txi: str = "", normal: bool = False) -> None:
    """Compiles one picture. `kind` starts with `rgba` when the alpha matters. The result is kept in a cache, so an unchanged picture is compiled only once."""
    img = Image.open(image) if isinstance(image, Path) else image
    img = img.convert({"rgb8": "RGB", "dxt1": "RGB"}.get(kind, "RGBA"))
    how = packing(out.stem, img, normal)
    h = hashlib.sha1(img.tobytes())
    h.update(repr((img.size, how, txi)).encode())
    cache = c.HERO / "tpc_cache"
    cache.mkdir(parents=True, exist_ok=True)
    made = cache / f"{h.hexdigest()[:24]}.tpc"
    if not made.is_file():
        tag = f"{made.stem}.{os.getpid()}.{threading.get_ident()}"
        png, part = cache / f"{tag}.png", cache / f"{tag}.new.tpc"
        img.save(png, compress_level=1)
        mhr.run_kjk(["mdl", "tex", str(png), "--out", str(part), *how, *(["--txi", txi] if txi else [])], capture=True)
        os.replace(part, made)
        png.unlink()
    link(made, out)


def link(made: Path, out: Path) -> None:
    new = out.with_name(out.name + ".new")
    new.unlink(missing_ok=True)
    os.link(made, new)
    os.replace(new, out)


def repack(source: Path, out: Path) -> None:
    """Compresses a texture that another tool made, with the same keys. A small or compressed one is only linked."""
    from export_gltf import read_texture

    head = source.read_bytes()[:16]
    size, kind = int.from_bytes(head[:4], "little"), head[12]
    if size or kind not in (2, 4) or source.stat().st_size < 64 * 64 * 6:
        return link(source, out)
    a, _ = read_texture(source)
    data = source.read_bytes()
    w, h, channels = a.shape[1], a.shape[0], a.shape[2]
    pixels = sum(max(1, w >> i) * max(1, h >> i) * channels for i in range(data[13]))
    keys = "; ".join(re.split(r"[\r\n]+", data[128 + pixels :].decode("latin-1").strip("\0\r\n ")))
    compile_texture(Image.fromarray(a), out, "rgba8" if kind == 4 else "rgb8", keys, normal=out.stem.endswith("_n"))


def rm_picture(rough: np.ndarray, gloss_mask=0.0, cavity=None, skin=0.0) -> Image.Image:
    """Roughness, extra mask (thinness on skin), cavity and the inverse of the skin mask in one picture."""
    one = np.ones_like(rough)
    a = np.stack([rough, one * gloss_mask, one if cavity is None else cavity, one * (1 - skin)], -1)
    return Image.fromarray((np.clip(a, 0, 1) * 255 + 0.5).astype(np.uint8), "RGBA")


def strand_ways(path: Path) -> Image.Image:
    """The directions of a hair picture's strands. The hair shader counts them down the picture, and the painted ones count up.

    Normal maps need no such change, because their green points up in the engine as well.
    """
    a = np.asarray(Image.open(path).convert("RGB")).copy()
    a[..., 1] = 255 - a[..., 1]
    return Image.fromarray(a).convert("RGBA")


def wet_picture() -> Image.Image:
    """Red is the film of tears, green its lean across the line, and alpha the shadow under the upper lid.

    The lower half of the picture belongs to the lower lid. The lid's edge is at the top of each half.
    """
    w, h = 256, 128
    a = np.zeros((h, w, 4), np.float32)
    x = np.linspace(0, 1, w)
    ends = c.smoothstep(0.0, 0.14, x) * c.smoothstep(0.0, 0.10, 1 - x)
    v = 1 - (np.arange(h) + 0.5) / h
    # `head_parts.py` uses only the middle of each half (`WET_ROOM`). Without room between them, the smaller copies of the picture
    # would mix the upper lid's shadow into the lower lid's line.
    edge = np.clip((np.where(v > 0.5, (v - 0.5) * 2, v * 2) - WET_ROOM) / (1 - 2 * WET_ROOM), 0, 1)[:, None]
    upper = (v > 0.5)[:, None]
    film = np.where(upper, 0.35 * c.smoothstep(0.80, 0.97, edge), c.smoothstep(0.12, 0.45, edge) * ends)
    a[..., 0] = film
    # The film of the lower lid is a hollow curve. It leans towards the eye at its foot and up the lid at the edge.
    a[..., 1] = np.where(upper, 0.5 + 0.09 * edge**1.5, 0.34 + 0.50 * edge**1.1)
    a[..., 3] = np.where(upper, 0.58 * edge**1.5, 0.0)
    return Image.fromarray((np.clip(a, 0, 1) * 255 + 0.5).astype(np.uint8), "RGBA")


def strand_maps(picture: Path, seed: int = 5) -> tuple[Image.Image, Image.Image]:
    """The direction of the hairs and the hair map of a brow, found in its picture.

    The direction map holds, in red and green, the way from the root to the tip of each hair in the picture.
    """
    alpha = np.asarray(Image.open(picture).convert("RGBA"))[..., 3].astype(np.float32) / 255
    gy, gx = np.gradient(gaussian_filter(alpha, 1.0))
    size = alpha.shape[1] / 1024
    xx, yy, xy = (gaussian_filter(p, 7 * size) for p in (gx * gx, gy * gy, gx * gy))
    # Hairs run across the steepest change.
    turn = 0.5 * np.arctan2(2 * xy, xx - yy) + np.pi / 2
    dx, dy = np.cos(turn), np.sin(turn)
    # Brow hairs grow upward and outward, and the outer end of the brow lies at the right of the picture.
    back = np.where(dx * 0.8 - dy * 0.6 < 0, -1.0, 1.0)
    dx, dy = gaussian_filter(dx * back * (xx + yy), 5 * size), gaussian_filter(dy * back * (xx + yy), 5 * size)
    n = np.maximum(np.hypot(dx, dy), 1e-12)
    flow = np.stack([dx / n * 0.5 + 0.5, dy / n * 0.5 + 0.5, np.ones_like(dx), np.ones_like(dx)], -1)
    rng = np.random.default_rng(seed)
    noise = gaussian_filter(rng.normal(size=alpha.shape), 2.5 * size)
    noise = np.clip(0.5 + 0.2 * noise / noise.std(), 0, 1)
    rm = np.stack([np.full_like(alpha, 0.5), noise, np.ones_like(alpha), np.full_like(alpha, 0.55)], -1)
    return tuple(Image.fromarray((np.clip(m, 0, 1) * 255 + 0.5).astype(np.uint8), "RGBA") for m in (flow, rm))


def grey(path: Path) -> np.ndarray:
    a = np.asarray(Image.open(path)).astype(np.float32)
    a = a[..., 0] if a.ndim == 3 else a
    return a / (65535.0 if a.max() > 255 else 255.0)


def keys(given: dict | None) -> str:
    """More material keys from a character file, such as {"hair_tint": [0.4, 0.3, 0.2]}."""
    return "".join(f"; {k} " + " ".join(f"{x:g}" for x in (v if isinstance(v, (list, tuple)) else [v])) for k, v in (given or {}).items())


def hair_keys(style: Path, given: dict | None = None) -> dict:
    """The material keys of a hair style from its `hair_rm.txi`, with the values of `given` in place of its own."""
    out = {}
    for line in (style / "hair_rm.txi").read_text(encoding="utf8").splitlines():
        k, _, v = line.strip().partition(" ")
        if k:
            v = [float(x) for x in v.split()]
            out[k] = v[0] if len(v) == 1 else v
    return {**out, **(given or {})}


# The loose strands use this part of the hair picture's width. They are thinner than a pixel, so they need soft edges.
LOOSE_FROM = 0.80


def hair_textures(style: Path, name: str, out: Path, given: dict | None = None) -> list:
    """The jobs that compile the pictures of a hair style: `<name>`, `<name>_n` and `<name>_rm`, the same for its loose strands, and the metal."""
    txi = keys(hair_keys(style, given)).lstrip("; ")
    metal = Image.new("RGBA", (16, 16), (82, 255, 255, 255))
    # A style with metal of two colours has a picture of its own for it. Otherwise all its metal is gold.
    gold = Image.open(style / "metal.png") if (style / "metal.png").is_file() else Image.new("RGB", (16, 16), (214, 160, 84))
    color, normal, rm = Image.open(style / "hair.png"), strand_ways(style / "hair_n.png"), Image.open(style / "hair_rm.png")
    # The strands' numbers lie close to the middle. Spread over the whole range, they break up the highlights.
    strand = np.asarray(rm.getchannel("G")).astype(np.float32) / 255
    on = np.asarray(color.getchannel("A")) > 128
    strand = np.clip(0.5 + (strand - strand[on].mean()) * 0.29 / max(float(strand[on].std()), 1e-3), 0, 1)
    b = list(rm.split())
    b[1] = Image.fromarray((strand * 255 + 0.5).astype(np.uint8))
    rm = Image.merge("RGBA", b)
    jobs = [
        ((color, out / f"{name}.tpc", "rgba8"), {}),
        ((normal, out / f"{name}_n.tpc", "rgba8"), {"normal": True}),
        ((rm, out / f"{name}_rm.tpc", "rgba8", txi), {}),
        # The metal's map holds its roughness, full metal, full light, and no skin.
        ((gold, out / f"{name}g.tpc", "rgb8"), {}),
        ((metal, out / f"{name}g_rm.tpc", "rgba8"), {}),
    ]
    box = (round(LOOSE_FROM * color.width), 0, color.width, color.height)
    size = (512, 2048)
    for tail, i, kind in (("", color, {}), ("_n", normal, {"normal": True}), ("_rm", rm, {})):
        # Each channel is resized alone, because a picture library would let the alpha fade the others.
        part = Image.merge(i.mode, [b.crop(box).resize(size, Image.LANCZOS) for b in i.split()])
        jobs.append(((part, out / f"{name}l{tail}.tpc", "rgba8", f"{txi}; hair_soft 1" if tail == "_rm" else ""), kind))
    return jobs


def body_skin(path: Path, look: dict) -> None:
    """Gives the body's skin the same look as the head's. Only the text at the end of the texture changes, and the file is written anew."""
    data = path.read_bytes()
    text = data.rfind(b"skin_sss")
    if text < len(data) - 2000:
        raise ValueError(f"{path.name} has no skin keys at its end")
    new = path.with_name(path.name + ".new")
    new.write_bytes(data[:text] + keys(look).lstrip("; ").replace("; ", "\n").encode() + b"\n")
    os.replace(new, path)


def textures(gender: str, prefix: str, out: Path, look: dict | None = None, body: str | None = None) -> None:
    """Compiles all pictures of a character, unless nothing changed since the last time.

    `prefix` starts the names of the head's textures, and `body` is the name of the body model.
    """
    look = {**LOOK[gender], **(look or {})}
    body = body or BODY[gender]
    base = c.HERO / "textures" / c.PREFIX[gender]
    folders = [base, look.get("face", base), SHARED, *(c.HERO / k / look[n] for k, n in (("hair", "hair"), ("beards", "beard")) if look.get(n))]
    used = [f for d in folders for f in sorted(d.iterdir()) if f.suffix in (".png", ".txi")]
    rules = (SKIN, SKIN_HEAD, SKIN_BODY, EYE, WET, TEETH, FLESH_LIGHT, LASH, BROW, SIZES, LOOSE_FROM)
    made = lambda: [f for f in sorted(out.glob("*.tpc")) if f.stem.startswith((f"{prefix}_", f"{body}01")) and "_undw" not in f.stem and "_skin" not in f.stem]  # noqa: E731
    key = (gender, prefix, str(out), body, json.dumps({k: str(v) if isinstance(v, Path) else v for k, v in look.items()}, sort_keys=True), rules, *used, *c.code("stage", "neck_band"))
    c.once(key, made, lambda: _textures(gender, prefix, out, look, body))


def shaded(cavity: np.ndarray, face: Path, gender: str) -> np.ndarray:
    """The cavity of a head's skin with the shade of the places that hardly see any light: the nostrils, the bowl of the ear and the inside of the mouth."""
    import neck_band

    # Every head has these places at the same spots of the picture, so a skin without its own uses those of its gender.
    own = next((f for f in (face / "face_open.png", c.HERO / "textures" / c.PREFIX[gender] / "face_open.png") if f.is_file()), None)
    if own is None:
        return cavity
    fit = lambda a: np.asarray(Image.fromarray(a).resize(cavity.shape[::-1], Image.BILINEAR))  # noqa: E731
    seen = fit(grey(own))
    # The cavity of the lowest part of the neck comes from the body and already contains the shade there. A second shade would end in a line at the ring.
    high = fit(np.minimum(neck_band.places(gender)[0], neck_band.FULL))
    seen = 1 - (1 - seen) * c.smoothstep(0.0, neck_band.FULL, high)
    out = cavity * seen * (0.25 + 0.75 * c.smoothstep(0.1, 0.6, seen))
    # The wet lining of the mouth takes a little light through the cheeks. Without any, only its grey shine would show.
    size = np.array(out.shape)
    (top, left), (bottom, right) = ((1 - 0.990, 0.868) * size).astype(int), ((1 - 0.916, 0.991) * size).astype(int)
    out[top:bottom, left:right] = np.maximum(out[top:bottom, left:right], 0.35)
    return out


def _textures(gender: str, prefix: str, out: Path, look: dict, body: str) -> None:
    base = c.HERO / "textures" / c.PREFIX[gender]
    face = look.get("face", base)
    skin_keys = keys({**SKIN, **SKIN_HEAD, **look.get("skin_keys", {})}).lstrip("; ")
    jobs = []
    add = lambda *a, **k: jobs.append((a, k))  # noqa: E731
    body_keys = {**SKIN, **SKIN_BODY, **look.get("skin_keys", {}), **look.get("body_keys", {})}
    if (base / "body_color.png").is_file():
        add(base / "body_color.png", out / f"{body}01.tpc", "rgb8")
        add(base / "body_rm.png", out / f"{body}01_rm.tpc", "rgba8", keys(body_keys).lstrip("; "))
        if (base / "body_normal.png").is_file():
            add(base / "body_normal.png", out / f"{body}01_n.tpc", "rgba8", normal=True)
    else:
        body_skin(out / f"{body}01_rm.tpc", body_keys)
    if (face / "face_color.png").is_file():
        import neck_band

        # Under the ring the engine tints the body's picture, and above it the head's, so the pictures must differ by that much.
        head_tone = np.asarray(look.get("skin_keys", {}).get("skin_tone", SKIN["skin_tone"]), np.float64)
        clean = neck_band.clean(face, c.HERO / "textures" / "neck" / prefix, gender, np.asarray(body_keys["skin_tone"]) / head_tone)
        add(clean / "face_color.png", out / f"{prefix}_face.tpc", "rgb8")
        add(clean / "face_normal.png", out / f"{prefix}_face_n.tpc", "rgba8", normal=True)
        rough, cav = grey(clean / "face_rough.png"), grey(clean / "face_cavity.png")
        if cav.shape != rough.shape:
            cav = np.asarray(Image.fromarray(cav).resize(rough.shape[::-1], Image.BILINEAR))
        cav = shaded(cav, face, gender)
        thin = np.asarray(Image.fromarray(grey(face / "face_thin.png")).resize(rough.shape[::-1], Image.BILINEAR))
        add(rm_picture(rough, c.smoothstep(0.45, 1.0, thin), cav, 1.0), out / f"{prefix}_face_rm.tpc", "rgba8", skin_keys)
        if (base / "face_wrinkles.png").is_file():
            # The wrinkles of a moving face lie in the same places on every head of a gender.
            add(base / "face_wrinkles.png", out / f"{prefix}_face_w.tpc", "rgba8")
    else:
        print(f"{prefix}: no face skin yet, so a plain colour stands in")
        add(Image.new("RGB", (64, 64), TONE[gender]), out / f"{prefix}_face.tpc", "rgb8")
        add(Image.new("RGBA", (64, 64), (128, 128, 255, 255)), out / f"{prefix}_face_n.tpc", "rgba8", normal=True)
        add(rm_picture(np.full((64, 64), 0.48, np.float32), skin=1.0), out / f"{prefix}_face_rm.tpc", "rgba8", skin_keys)
    add(SHARED / f"{look['eye']}.png", out / f"{prefix}_eye.tpc", "rgb8")
    add(SHARED / "eye_normal.png", out / f"{prefix}_eye_n.tpc", "rgba8", normal=True)
    add(rm_picture(np.full((64, 64), 0.30, np.float32)), out / f"{prefix}_eye_rm.tpc", "rgba8", f"{EYE}{keys(look.get('eye_keys'))}")
    add(SHARED / "teeth_normal.png", out / f"{prefix}_teeth_n.tpc", "rgba8", normal=True)
    # Some light always gets around inside the mouth, so nothing in there goes black.
    rough = np.asarray(Image.fromarray(grey(SHARED / "teeth_rough.png")).resize((2048, 1024), Image.BILINEAR))
    seen = np.asarray(Image.fromarray(grey(SHARED / "teeth_open.png")).resize(rough.shape[::-1], Image.BILINEAR))
    # Light also goes through the teeth and the gums from the open places beside them, so the gaps between the teeth never go black.
    wide = gaussian_filter(maximum_filter(seen.astype(np.float32), 41), 12)
    # Only what is open to the room mirrors it. The green of the picture says how much, which keeps the back teeth dark.
    # The gums under the lips are as wet as the teeth beside them.
    film = np.maximum(np.clip(seen, 0, 1) ** 0.7, 0.75 * np.sqrt(np.clip(wide, 0, 1)))
    # The tongue has the right half of the picture. It looks up at the palate, so it mirrors the dark mouth and little of the room.
    film[:, film.shape[1] // 2 :] *= 0.25
    seen = np.maximum(np.sqrt(np.clip(seen, 0, 1)), 0.9 * np.sqrt(np.clip(wide, 0, 1)))
    # The light that reaches the back of the mouth has touched red flesh on its way, so the back teeth look warm and not grey.
    warm = np.asarray(FLESH_LIGHT) + (1 - np.asarray(FLESH_LIGHT)) * c.smoothstep(0.25, 0.75, seen)[..., None]
    colour = np.asarray(Image.open(SHARED / "teeth_color.png").convert("RGB").resize(rough.shape[::-1], Image.BILINEAR)) * warm
    add(Image.fromarray((colour + 0.5).astype(np.uint8)), out / f"{prefix}_teeth.tpc", "rgb8")
    add(rm_picture(rough, film, 0.18 + 0.82 * seen, 1.0), out / f"{prefix}_teeth_rm.tpc", "rgba8", TEETH)
    add(SHARED / f"{look['lash']}.png", out / f"{prefix}_lash.tpc", "rgba8", f"{LASH}{keys(look.get('lash_keys'))}")
    brow = SHARED / f"{look['brow']}.png"
    flow, rm = strand_maps(brow)
    add(brow, out / f"{prefix}_brow.tpc", "rgba8")
    add(flow, out / f"{prefix}_brow_n.tpc", "rgba8", normal=True)
    add(rm, out / f"{prefix}_brow_rm.tpc", "rgba8", f"{BROW}{keys(look.get('brow_keys'))}")
    add(wet_picture(), out / f"{prefix}_wet.tpc", "rgba8", WET)
    if look.get("hair"):
        jobs += hair_textures(c.HERO / "hair" / look["hair"], f"{prefix}_hr", out, look.get("hair_keys"))
    if look.get("beard"):
        jobs += hair_textures(c.HERO / "beards" / look["beard"], f"{prefix}_br", out, look.get("beard_keys"))
    with ThreadPoolExecutor(3) as pool:
        list(pool.map(lambda j: compile_texture(*j[0], **j[1]), jobs))


def bodies(mod: Path, live: Path = LIVE) -> None:
    """Links the textures and copies the models of the bodies. The old heads and their slider banks stay behind."""
    out = mod / "override"
    out.mkdir(parents=True, exist_ok=True)
    (mod / "models").mkdir(exist_ok=True)
    for f in (live / "override").iterdir():
        if f.stem.startswith(("p_bastilah", "p_carthh")) or f.stem.startswith(("mpfbf_skin", "mpfbm_skin")):
            continue
        t = out / f.name
        if f.suffix == ".tpc":
            repack(f, t)
        else:
            shutil.copyfile(f, t.with_name(t.name + ".new"))
            os.replace(t.with_name(t.name + ".new"), t)
            if t.suffix == ".mdl":
                c.take_all_light(t)


def one(gender: str, mod: Path, body: Path, model: bool, bank: bool) -> None:
    """The textures, the head's model and the slider bank of one gender."""
    textures(gender, c.PREFIX[gender], mod / "override")
    if model:
        import build_head

        print(gender, build_head.build(gender, mod, own_lashes=False)["parts"], flush=True)
    if bank:
        import head_bank

        head_bank.build(gender, mod, body)


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("mod", type=Path)
    p.add_argument("genders", nargs="*", default=list(c.GENDERS))
    p.add_argument("--body", type=Path, default=BODIES, help="the mod with the bodies and their version 2 slider banks")
    p.add_argument("--no-model", action="store_true")
    p.add_argument("--no-bank", action="store_true")
    a = p.parse_args()
    mod = a.mod.resolve()
    if mod == LIVE.resolve():
        raise SystemExit("The live mod is not a stage.")
    bodies(mod, a.body.resolve())
    # The two genders share no files, so they are built at the same time.
    with ProcessPoolExecutor(len(a.genders)) as pool:
        for w in [pool.submit(one, g, mod, a.body.resolve(), not a.no_model, not a.no_bank) for g in a.genders]:
            w.result()


if __name__ == "__main__":
    main()
