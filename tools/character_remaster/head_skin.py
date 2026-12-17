"""Finish H5 complexion, scalp, ear and hand textures. Inputs stay immutable."""
import argparse
import json
from pathlib import Path
import sys

import cv2
import numpy as np
from PIL import Image

sys.path.insert(0, str(Path(__file__).parent / "blender"))
import uv_raster

SIZE = 4096


def ramp(x, low, high):
    q = np.clip((x-low)/(high-low), 0, 1)
    return q*q*(3-2*q)


def pixels(path):
    return np.array(Image.open(path).convert("RGBA"))


def byte(x):
    return np.rint(x).clip(0, 255).astype(np.uint8)


def ivory(rgb):
    # Match the original diffuse midtones while retaining the sculpt's shading.
    weight = ramp(rgb[:, 0], 95, 190) * ramp(rgb[:, 1], 57, 134)
    return rgb + weight[:, None] * ([10., 29., 41.] - .12*(rgb - [218., 156., 122.]))


def roots(x, z, edge, seed):
    """Distance from the frontal scalp boundary, including the temple turns.

    Generate a dense bed of fine, swept fibres at higher resolution than
    the texture. Deposit pigment at their roots and thin it towards the skin.
    """
    guide = edge[(edge[:, 1] > 28) & (edge[:, 2] > 155)]
    angle = np.arctan2(guide[:, 0], guide[:, 2]-157)
    order = np.argsort(angle)
    r = np.hypot(guide[:, 0], guide[:, 2]-157)
    a = np.arctan2(x, z-157)
    d = np.interp(a, angle[order], r[order]) - np.hypot(x, z-157)
    d -= 5.3*ramp(abs(a), 1.14, 1.46)
    d += .46*np.sin(21*a) + .21*np.sin(49*a) + .08*np.sin(149*a)
    arc = 62*a
    # Warp the transverse coordinate towards the crown. Each follicle
    # varies in length, tilt, colour and density with its small neighbours.
    along = arc + d*(.16-.93*np.sin(1.3*a)) + .07*d*np.sin(arc*.51+d*.32)
    width = 32
    rng = np.random.default_rng(seed)
    field = np.zeros((22*width, 245*width), np.uint8)
    for i in range(3100):
        u = rng.uniform(2, 242)
        span = rng.uniform(1, 5.8) + rng.exponential(.68)
        bend = rng.uniform(-.42, .42)
        drift = rng.uniform(-1.2, 1.2)
        value = rng.uniform(90, 225)
        path = []
        for j in range(7):
            t = j/6
            path.append((round(width*(u+drift*t+bend*np.sin(t*np.pi))), round(width*(7+t*(span+1)))))
            if j:
                cv2.line(field, path[-2], path[-1], int(value*(1-.59*t)), max(1, round(4-3*t)), cv2.LINE_AA)
    field = cv2.GaussianBlur(field, (3,3), .85)
    ix = np.rint((along + 122)*width).astype(int).clip(0, field.shape[1]-1)
    iy = np.rint((d+8)*width).astype(int).clip(0, field.shape[0]-1)
    strands = np.clip(field[iy, ix]/235., 0., 1.)
    soft = .72*ramp(d, 3.2, -.34) + .12*ramp(d, 6.8, 0)
    coverage = soft + (1-soft)*strands
    return coverage*ramp(z, 154, 168), strands


def field(rng, spacing, size=SIZE):
    k = round(size/spacing)
    return cv2.resize(rng.standard_normal((k,k), dtype=np.float32), (size,size), interpolation=cv2.INTER_CUBIC)


def skin(args, report):
    source = np.load(args.eyes / "surface.npz")
    # Texture coordinates and the tangent frame both run bottom to top.
    xyz = np.zeros((SIZE, SIZE, 3), np.float32)
    covered = np.zeros((SIZE, SIZE), np.uint8)
    for i, y, x, points in uv_raster.rasterize(SIZE, source["uv"], source["xyz"]):
        xyz[y, x] = points
        covered[y, x] = 1
    # Grow only into the bake gutter. Leave the tear ducts, lining, globe,
    # teeth, blink sheets and their own borders intact.
    dist, label = cv2.distanceTransformWithLabels(1-covered, cv2.DIST_L2, 5, labelType=cv2.DIST_LABEL_PIXEL)
    border = (dist > 0) & (dist < 6)
    xyz[border] = xyz[covered > 0][label[border]-1]
    del label, dist
    names = ["p_bastilah04" + ext + ".png" for ext in ("", "_n", "_rm")]
    colour, normal, rm = maps = [pixels(args.eyes / n)[::-1] for n in names]
    # Keep alpha=255 everywhere outside living skin so eyeballs, teeth, lashes,
    # eyebrows, eyeliner, and hair roots never receive skin SSS or micro-oil coat.
    rm[:, :, 3] = 255
    rng = np.random.default_rng(7469)
    # Multi-scale mip-resilient photographic skin micro-relief (~9.6 texels/mm on cheeks):
    # Fine, uniform, bounded youthful micro-pores & tactile skin grain — strictly
    # tanh-capped so rare Gaussian outliers can NEVER punch dark blackhead-like dots
    # into cavity or albedo around the mouth, chin, or cheeks.
    fine_grain = field(rng, 2.1)
    pore_xs = np.maximum(0.0, field(rng, 2.7) - 0.65)
    pore_xs = cv2.GaussianBlur(pore_xs, (3, 3), 0.65)
    pore_sm = np.maximum(0.0, field(rng, 3.7) - 0.85)
    pore_sm = cv2.GaussianBlur(pore_sm, (5, 5), 0.82)
    # Soft tanh ceiling caps pits strictly in [0, 1) — zero 3-sigma giant crater outliers!
    pits = np.tanh(0.68 * pore_xs + 0.38 * pore_sm)
    macro_und = 0.55 * field(rng, 14.0) + 0.45 * field(rng, 34.0)
    relief = 0.46 * fine_grain - 1.85 * pits + 0.34 * field(rng, 4.0) + 0.22 * macro_und
    mottling = 0.44 * field(rng, 13.0) + 0.34 * field(rng, 34.0) + 0.22 * field(rng, 82.0)
    capillary = 0.64 * field(rng, 6.0) + 0.36 * field(rng, 15.0)
    dx = cv2.Sobel(relief, cv2.CV_32F, 1, 0, ksize=3, scale=0.125)
    dy = cv2.Sobel(relief, cv2.CV_32F, 0, 1, ksize=3, scale=0.125)
    skin_mask = (covered > 0) | border
    for start in range(0, SIZE, 128):
        v, u = np.nonzero(skin_mask[start:start+128])
        v += start
        x, y, z = xyz[v, u].T
        a = abs(x)
        rgb = colour[v, u, :3].astype(np.float32)
        # Cool fair porcelain-ivory complexion matching the signed-off reference.
        base = ivory(rgb)
        mask = ramp(rgb[:, 0], 103, 189) * ramp(rgb[:, 1], 61, 136)
        face = ramp(y, 20, 62)
        nose = np.exp(-(x / 13.5) ** 2 - ((z - 115) / 24) ** 2) * face
        nose_tip = np.exp(-(x / 10.5) ** 2 - ((z - 104) / 11) ** 2) * face
        chin = np.exp(-(x / 19) ** 2 - ((z - 53) / 13) ** 2) * face
        perioral = np.exp(-(x / 28) ** 2 - ((z - 68) / 20) ** 2) * face
        cheek = np.exp(-((a - 33) / 21) ** 2 - ((z - 116) / 15) ** 2) * face
        cheek_hi = np.exp(-((a - 35) / 17) ** 2 - ((z - 124) / 12) ** 2) * face
        forehead = np.exp(-(x / 36) ** 2 - ((z - 182) / 20) ** 2) * face
        under_eye = np.exp(-((a - 24) / 13) ** 2 - ((z - 131) / 6.5) ** 2) * face
        temple_cool = np.exp(-((a - 49) / 12) ** 2 - ((z - 155) / 26) ** 2) * ramp(y, 28, 56)
        brow_bone = np.exp(-((a - 26) / 18) ** 2 - ((z - 158) / 8) ** 2) * face
        cupid = np.exp(-(x / 11) ** 2 - ((z - 86) / 6) ** 2) * face
        lip = ramp(rgb[:, 0] - rgb[:, 1], 48, 71) * ramp(rgb[:, 1], 129, 83)
        lip *= ramp(a, 26, 19) * ramp(abs(z - 77), 12, 8) * face

        # Cool porcelain balancing: eliminate yellow-tan warmth under SSS so lit skin
        # reads luminous fair porcelain-ivory with delicate rose flush.
        base += (mask * (1.0 - lip))[:, None] * np.array([-3.0, 0.2, 7.2])

        # Anatomical pore density: crisp on nose & upper cheeks, silky & delicate
        # around the mouth/chin (perioral damping prevents coarse chin dots).
        pores = (0.76 + 0.62 * nose + 0.38 * cheek + 0.26 * forehead + 0.10 * chin)
        pores *= (1.0 - 0.38 * perioral) * mask * (1.0 - lip)

        # Living biological color zones (cool rose-pink hemoglobin flush + subtle
        # cool tear-trough/temple undertones + fine living micro-capillary texture).
        flush = mottling[v, u]
        cap = capillary[v, u]
        rose_zone = (0.78 * cheek + 0.56 * nose_tip + 0.30 * nose + 0.20 * chin) * (0.78 + 0.22 * np.clip(flush * 0.5 + 0.5, 0.0, 1.0))
        # Cool porcelain rose-pink flush (keep blue positive so cheeks read soft rose, never orange).
        base += (mask * (1.0 - lip) * rose_zone)[:, None] * np.array([3.8, -6.2, 0.8])
        # Subtle cool violet-blue undertone in thin under-eye tear trough & temples.
        base += (mask * (1.0 - lip) * under_eye)[:, None] * np.array([-4.8, -3.2, 5.4])
        base += (mask * (1.0 - lip) * temple_cool)[:, None] * np.array([-3.0, -1.0, 2.8])
        # Thin frontal bone over forehead stays luminous cool porcelain ivory.
        base += (mask * (1.0 - lip) * forehead)[:, None] * np.array([1.0, 1.6, 3.2])
        # Fine living vascular micro-variation (cool rose/ivory speckle).
        base += (mask * (1.0 - lip) * (0.42 * flush + 0.58 * cap))[:, None] * np.array([3.0, -2.5, 0.0])
        # Whisper-soft albedo pore tint — 3D normal + dual-lobe specular carry tactile
        # pore visibility so zero dark dots ever appear on the chin or lower face.
        p_pit = pits[v, u] * pores
        base += (fine_grain[v, u] * 2.2 * pores)[:, None]
        base -= p_pit[:, None] * np.array([1.1, 1.8, 1.6])

        # Directional fine epidermal micro-creases under eyes, along cheeks & neck.
        crease_phase = z * 3.8 + 0.35 * a + 1.4 * macro_und[v, u]
        crease_mask = (0.55 * under_eye + 0.22 * cheek + 0.35 * ramp(z, 65, 32)) * mask * (1.0 - lip)
        crease_g = np.cos(crease_phase) * crease_mask

        # Natural vertical vermilion lip micro-furrows + cooler natural rose-berry lip tone.
        axis = x * (1.0 - 0.009 * (z - 76)) + 0.08 * np.sin(z * 1.6 + x)
        grooves = np.maximum(0.0, np.cos(axis * 7.4 + 0.85 * np.sin(2.5 * x)) - 0.30)
        lip_fine = np.maximum(0.0, np.cos(axis * 14.5 + 0.5 * z) - 0.44)
        base += lip[:, None] * np.array([-3.5, 3.0, 9.5]) - (lip * (grooves * 13.5 + lip_fine * 5.5))[:, None]

        # Crisp tangent-space normal relief so pores & lip lines catch photographic specular glints.
        n = normal[v, u, :3] / 127.5 - 1.0
        n[:, :2] *= (1.0 - 0.14 * mask[:, None])
        n[:, 0] -= 1.18 * dx[v, u] * pores + 0.16 * lip * np.sin(7.4 * axis)
        n[:, 1] -= 1.18 * dy[v, u] * pores + 0.055 * crease_g
        n /= np.maximum(np.linalg.norm(n, axis=1, keepdims=True), 0.001)
        normal[v, u, :3] = byte((1.0 + n) * 127.5)

        # Anatomically zoned base roughness with crisp pore/grain variation.
        rough = 0.490 - 0.145 * nose - 0.125 * cheek_hi - 0.055 * cheek - 0.048 * chin - 0.065 * forehead
        rough += 0.068 * np.exp(-((a - 29) / 13) ** 2 - ((z - 140) / 12) ** 2) * face
        rough += 0.062 * relief[v, u] + 0.032 * flush + 0.165 * pits[v, u]
        old = rm[v, u, 0] / 255.0
        skin_rough = np.clip(old + (rough - old) * mask, 0.19, 0.84)
        lip_rough = np.clip(0.240 + 0.12 * grooves + 0.045 * lip_fine, 0.19, 0.65)
        rm[v, u, 0] = byte(255.0 * (skin_rough * (1.0 - lip) + lip_rough * lip))
        rm[v, u, 1] = 0
        # Gentle cavity attenuation: keep skin cavity >= 218/255 (0.85) so diffuse_scale
        # never punches dark black dots on the chin/mouth, while lip grooves stay crisp.
        cav_drop = pores * (pits[v, u] * 14.0 + 2.0) + lip * grooves * 34.0
        rm[v, u, 2] = byte(np.clip(rm[v, u, 2].astype(np.float32) - cav_drop, 212.0, 255.0))
        # Dual-lobe skin/oil alpha mask: stronger micro-oil sheen on nose, upper cheekbone,
        # brow bone, Cupid's bow & moist lower lip; softer on outer jaw/neck.
        oil_zone = (
            0.28
            + 0.50 * nose
            + 0.34 * nose_tip
            + 0.40 * cheek_hi
            + 0.26 * brow_bone
            + 0.30 * cupid
            + 0.18 * forehead
            + 0.16 * chin
        )
        oil_pore_mod = np.clip(1.0 - 0.62 * pits[v, u] + 0.22 * fine_grain[v, u], 0.38, 1.28)
        oil_share = np.clip(oil_zone * oil_pore_mod, 0.24, 0.94) * mask * (1.0 - lip)
        oil_share += np.clip(0.88 - 0.38 * grooves, 0.35, 0.96) * lip
        rm[v, u, 3] = byte(255.0 * (1.0 - np.clip(oil_share, 0.0, 0.96)))
        colour[v, u, :3] = byte(base)
    # Place the irregular edge on the UV-mapped forehead, independently
    # of each island's orientation or sampling density.
    v, u = np.nonzero(skin_mask & (xyz[:, :, 1] > 24) & (xyz[:, :, 2] > 154))
    x, y, z = xyz[v, u].T
    alpha, strands = roots(x, z, source["edge"], 192)
    base = colour[v, u, :3]
    tint = np.array([53, 32, 22]) - strands[:, None] * [21, 13, 9]
    colour[v, u, :3] = byte(base + (tint - base) * alpha[:, None])
    rm[v, u, 0] = byte(rm[v, u, 0] + (134.0 - rm[v, u, 0]) * alpha)
    rm[v, u, 3] = byte(rm[v, u, 3] + (255.0 - rm[v, u, 3]) * alpha)
    report["scalp"] = int((alpha > 0.05).sum())

    # 0. Subtle ambient-occlusion contact shadow & scalp root grounding directly
    #    underneath the swept forehead bang, slender diagonal strand, and right
    #    temple hair cards (matching the grounded warmth of the approved concept).
    v, u = np.nonzero(skin_mask & (xyz[:, :, 1] > 32) & (xyz[:, :, 2] > 144))
    if len(v):
        x, y, z = xyz[v, u].T
        th = np.arctan2(x, y - 30.0)
        z_bot = 201.5 - 15.6 * th - 4.9 * (th ** 2) + 0.6 * (th ** 3)
        s = np.clip((th + 0.72) / 1.98, 0.0, 1.0)
        sin_s = np.maximum(0.0, np.sin(s * np.pi))
        z_sl = z_bot - 1.8 * (sin_s ** 0.55) - 3.2 * (sin_s ** 0.92)
        in_span = ramp(th, -0.84, -0.70) * ramp(th, 1.44, 1.32)
        # Soft hair-root fill strictly under the opaque upper swept bang (above z_bot + 1.5)
        under_bang = in_span * ramp(z, z_bot + 0.2, z_bot + 4.5)
        # Whisper-soft contact AO shadow immediately below the swept bang edge (~15%)
        ao_bang = in_span * np.exp(-((z - (z_bot - 0.8)) / 2.6) ** 2) * 0.16
        # Whisper-soft contact AO shadow right beneath the slender diagonal strand (~12%)
        ao_sl = in_span * ramp(th, -0.68, -0.40) * np.exp(-((z - (z_sl - 0.5)) / 1.8) ** 2) * 0.12
        # Soft right-temple root feathering strictly behind the upper-temple cards (th > 1.23)
        r_temple = ramp(th, 1.22, 1.32) * ramp(z, 152.0, 165.0) * ramp(z, 190.0, 180.0)
        root_mix = np.clip(under_bang * 0.88 + r_temple * 0.78, 0.0, 0.92)
        ao = np.clip(ao_bang + ao_sl, 0.0, 0.22)
        base = colour[v, u, :3].astype(np.float32)
        # Apply warm soft shadow first, then dark hair root directly under dense cards.
        shadow_tint = base * (1.0 - ao[:, None] * np.array([0.85, 1.02, 1.15]))
        dark_root = np.array([44.0, 26.0, 18.0])
        out_rgb = shadow_tint + (dark_root - shadow_tint) * root_mix[:, None]
        colour[v, u, :3] = byte(out_rgb)
        rm[v, u, 0] = byte(rm[v, u, 0] + (140.0 - rm[v, u, 0]) * root_mix)
        rm[v, u, 2] = byte(rm[v, u, 2].astype(np.float32) * (1.0 - 0.45 * ao))
        rm[v, u, 3] = byte(rm[v, u, 3] + (255.0 - rm[v, u, 3]) * root_mix)

    # 1. Fill the left-temple pocket behind the hanging lock with dark hair
    #    roots so no bare pale skin peeks through the filled strands.
    v, u = np.nonzero(
        skin_mask & (xyz[:, :, 0] < -40) & (xyz[:, :, 1] > 28) & (xyz[:, :, 1] < 66)
        & (xyz[:, :, 2] > 164) & (xyz[:, :, 2] < 214)
    )
    if len(v):
        x, y, z = xyz[v, u].T
        pocket = (
            ramp(-x, 42, 48) * ramp(y, 64, 56) * ramp(y, 30, 38)
            * ramp(z, 166, 174) * ramp(z, 214, 204)
        )
        base = colour[v, u, :3].astype(np.float32)
        dark = np.array([40.0, 24.0, 17.0])
        colour[v, u, :3] = byte(base + (dark - base) * pocket[:, None])
        rm[v, u, 0] = byte(rm[v, u, 0] + (142.0 - rm[v, u, 0]) * pocket)
        rm[v, u, 3] = byte(rm[v, u, 3] + (255.0 - rm[v, u, 3]) * pocket)

    # 2. Above/in front of both ears: bridge the upper-ear rim continuously
    #    into dark hair roots while keeping the cheek below z=138 clean skin.
    v, u = np.nonzero(
        skin_mask & (np.abs(xyz[:, :, 0]) > 56) & (xyz[:, :, 1] > -16) & (xyz[:, :, 1] < 32)
        & (xyz[:, :, 2] > 120) & (xyz[:, :, 2] < 172)
    )
    if len(v):
        x, y, z = xyz[v, u].T
        base = colour[v, u, :3].astype(np.float32)
        pale_mask = (z < 134) & (base[:, 0] > 185) & (base[:, 1] > 145)
        clean_cheek = np.median(base[pale_mask], axis=0) if pale_mask.any() else np.array([224.0, 187.0, 174.0])
        # Below the feathered sideburn edge (z < 139): lift leftover dark bake smudges to clean skin.
        low_clean = ramp(z, 141, 134) * ramp(z, 120, 125) * ramp(y, -10, 2) * ramp(base[:, 0], 190, 145)
        base = base + (clean_cheek - base) * low_clean[:, None]
        # Above z = 138 all the way to the top of the skin opening: dark hair root seamlessly matching the bridge.
        bridge = (
            ramp(np.abs(x), 57, 63)
            * ramp(z, 136, 143)
            * ramp(y, 28, 16) * ramp(y, -15, -6)
        )
        dark = np.array([42.0, 25.0, 18.0])
        base = base + (dark - base) * bridge[:, None]
        colour[v, u, :3] = byte(base)
        rm[v, u, 0] = byte(rm[v, u, 0] + (142.0 - rm[v, u, 0]) * bridge)
        rm[v, u, 3] = byte(rm[v, u, 3] + (255.0 - rm[v, u, 3]) * bridge)

    # 3. Below/behind both earlobes: remove the disconnected baked-hair brown
    #    blotch on the visible skin under the ear, and keep dark root colour
    #    tucked cleanly behind the back-hair line (y < -25).
    v, u = np.nonzero(
        skin_mask & (np.abs(xyz[:, :, 0]) > 48) & (xyz[:, :, 1] > -46) & (xyz[:, :, 1] < 14)
        & (xyz[:, :, 2] > 78) & (xyz[:, :, 2] < 122)
    )
    if len(v):
        x, y, z = xyz[v, u].T
        base = colour[v, u, :3].astype(np.float32)
        # Clean pale skin target sampled from adjacent clean neck/under-ear skin.
        pale_mask = (y > -22) & (base[:, 0] > 185) & (base[:, 1] > 145)
        clean_skin = np.median(base[pale_mask], axis=0) if pale_mask.any() else np.array([224.0, 187.0, 174.0])
        # Exposed under-ear area (y > -25): lift any dark brown hair smudge to clean skin.
        front_zone = ramp(y, -27, -18) * ramp(z, 80, 86) * ramp(z, 120, 112)
        is_smudge = ramp(base[:, 0], 190, 145)
        lift = front_zone * is_smudge
        base = base + (clean_skin - base) * lift[:, None]
        # Behind the back-hair line (y < -25): dark seamless root tucked under hair.
        back_zone = ramp(y, -21, -30) * ramp(z, 84, 92) * ramp(z, 122, 114)
        dark = np.array([44.0, 26.0, 19.0])
        base = base + (dark - base) * back_zone[:, None]
        colour[v, u, :3] = byte(base)
        rm[v, u, 0] = byte(rm[v, u, 0] + (142.0 - rm[v, u, 0]) * back_zone)
        rm[v, u, 3] = byte(rm[v, u, 3] + (255.0 - rm[v, u, 3]) * back_zone)

    for name, image in zip(names, maps):
        report[name] = int(np.any(image[::-1] != pixels(args.eyes / name), axis=2).sum())
        Image.fromarray(image[::-1]).save(args.out/name, compress_level=2)


def ears(args, report):
    # The upper atlas holds the opaque scalp and ear islands. The lower
    # half holds cards. Reject gold and strands by their blue component.
    name = "p_bastilah_hr.png"
    a = pixels(args.hair / name)
    y, x = np.nonzero((a[:SIZE//2, :, 2] > 62) & (a[:SIZE//2, :, 0] > 123) & (a[:SIZE//2, :, 3] > 0))
    rgb = a[y, x, :3].astype(np.float32)
    mask = ramp(rgb[:, 2], 62, 99) * ramp(rgb[:, 1] - rgb[:, 2], 60, 33)
    # Match pale ivory base + warm living hemoglobin cartilage flush & subtle micro-grain.
    rng = np.random.default_rng(9137)
    ear_grain = field(rng, 5.5, SIZE)
    ear_flush = field(rng, 24.0, SIZE)
    ear_ivory = ivory(rgb)
    # Cool rose-pink cartilage flush (preserve blue so ears read rosy porcelain, not orange).
    ear_warm = ear_ivory + (0.65 + 0.35 * ear_flush[y, x])[:, None] * np.array([4.5, -5.8, 1.5])
    ear_warm += (ear_grain[y, x] * 2.4)[:, None]
    a[y, x, :3] = byte(rgb + (ear_warm - rgb) * mask[:, None])
    # Give the bottom-half 4K hair-card strips warm chestnut strand highlight
    # separation matching the glossy combed sheen of the sculpted hair shell.
    bot = a[SIZE//2:, :, :]
    m_str = bot[:, :, 3] > 24
    if m_str.any():
        brgb = bot[m_str, :3].astype(np.float32)
        # Lift mid-to-bright auburn highlights slightly while preserving deep dark valleys.
        hi = ramp(brgb[:, 0], 38.0, 68.0)
        brgb[:, 0] *= (1.0 + 0.24 * hi)
        brgb[:, 1] *= (1.0 + 0.19 * hi)
        brgb[:, 2] *= (1.0 + 0.11 * hi)
        bot[m_str, :3] = byte(brgb)
    report[name] = int(np.any(a != pixels(args.hair / name), axis=2).sum())
    Image.fromarray(a).save(args.out / name, compress_level=2)

    # Match bottom-half hair-card roughness closer to the shell's silky sheen
    # AND set alpha < 255 strictly on the ear skin island so the ears receive
    # warm cartilage subsurface scattering without affecting hair or gold!
    rm_name = "p_bastilah_hr_rm.png"
    rm_src = args.hair / rm_name
    if rm_src.exists():
        hrm = pixels(rm_src)
        hrm[:, :, 3] = 255
        hrm[y, x, 0] = byte(np.clip(hrm[y, x, 0].astype(np.float32) * 0.92 + ear_grain[y, x] * 8.0, 85.0, 175.0))
        hrm[y, x, 3] = byte(255.0 - mask * 145.0)
        hbot = hrm[SIZE//2:, :, :]
        hbot[:, :, 0] = byte(hbot[:, :, 0].astype(np.float32) * 0.56)
        report[rm_name] = int(np.any(hrm != pixels(rm_src), axis=2).sum())
        Image.fromarray(hrm).save(args.out / rm_name, compress_level=2)


def hands(args, report):
    from game_paint import FLAG_HAND, GROW
    name = "p_bastilabb01.png"
    ids = pixels(args.body_bake / "p_bastilabb01_ids.png")
    a = pixels(args.body / name)
    hand = ((ids[:,:,1] & FLAG_HAND) != 0) & (ids[:,:,3]>0)
    # Hand islands include glove leather. Keep the dark glove and the
    # woven orange suit, including the rear torso panel, unchanged.
    near = cv2.dilate(hand.astype(np.uint8), np.ones((2*GROW+1, 2*GROW+1), np.uint8))
    y,x = np.nonzero(hand | ((near>0) & (ids[:,:,3]==0)))
    rgb = a[y,x,:3].astype(float)
    mask = ramp(rgb[:,2], 66, 116) * ramp(rgb[:,0]-rgb[:,1], 95, 60)
    a[y,x,:3] = byte(rgb + (ivory(rgb)-rgb)*mask[:,None])
    report[name] = int(np.any(a != pixels(args.body/name),axis=2).sum())
    Image.fromarray(a).save(args.out/name, compress_level=2)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("eyes","hair","body","body-bake","out"):
        parser.add_argument("--"+key, required=True, type=Path)
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    report = {}
    skin(args, report)
    ears(args, report)
    hands(args, report)
    (args.out/"skin.json").write_text(json.dumps(report,indent=2))
    print(report)


if __name__ == "__main__":
    main()

