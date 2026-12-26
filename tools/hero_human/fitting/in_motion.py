"""Looks at a finished fit in more poses than the fit itself used, and corrects three things that only show there.

1. Cloth that is folded tightly at rest opens in a high kick. The engine turns the light directions of such points with the
   bones only, so a direction that is right in the fold can point away from the viewer in the kick. The cloth then looks
   like a dark hole. These points get a direction that is right where the cloth is open.
2. The engine does not draw the back of cloth. The inner sheet that shows it must reach as far as anyone can look in a pose.
3. Skin and underwear that can be seen in a pose must not be left out.

`wardrobe.py` uses this file. It changes the fit in memory only.
"""
from __future__ import annotations

import zlib
from functools import lru_cache

import numpy as np

import core as c
import rays
from underwear import underwear

# The left leg goes to the front in the run, and one leg goes up high.
MORE = {
    "female": ("s_female03:run@0.0", "s_female03:run@0.09", "s_female03:run@0.18", "s_female03:walk@0.0", "s_female03:walk@0.7"),
    "male": ("s_male02:run@0.0", "s_male02:run@0.09", "s_male02:run@0.18", "s_male02:walk@0.0", "s_male02:walk@0.7"),
}
KICKS = ("ja:BOTH_A7_KICK_F@0.2", "ja:BOTH_A7_KICK_F@0.35")
# Someone who looks at a place from this many of 13 directions can see it.
LEAST = 2
# Cloth is stretched open when it is this many times as large as at rest.
OPEN = 1.5


@lru_cache(maxsize=2)
def motion(gender: str):
    """The poses of the fit and the ones above. They are read once and kept in a folder of their own."""
    import motion as mo
    import posed

    clips = {g: tuple(dict.fromkeys(posed.CLIPS[g] + MORE[g] + KICKS)) for g in posed.CLIPS}
    old = mo.CACHE, posed.CLIPS
    mo.CACHE, posed.CLIPS = c.HERO / "h12" / "cache" / f"poses_{zlib.crc32(repr(sorted(clips.items())).encode()):08x}", clips
    try:
        return mo.Motion(gender)
    finally:
        mo.CACHE, posed.CLIPS = old


def put(v, w, bones) -> np.ndarray:
    import motion as mo

    return mo.skin(v, w, bones[None])[0].cpu().numpy().astype(float)


def faces(v, f) -> tuple[np.ndarray, np.ndarray]:
    t = v[f]
    return t.mean(1), c.unit(np.cross(t[:, 1] - t[:, 0], t[:, 2] - t[:, 0]))


def areas(v, f) -> np.ndarray:
    """A third of the triangles around each point."""
    t = v[f]
    a = np.linalg.norm(np.cross(t[:, 1] - t[:, 0], t[:, 2] - t[:, 0]), axis=1) / 6
    return np.bincount(f.ravel(), np.repeat(a, 3), len(v))


def light(r, poses) -> tuple[np.ndarray, np.ndarray]:
    """The light direction of each point, and from 0 to 1 how much it differs from the plain one.

    Only cloth that a pose stretches open counts. Cloth that a pose squeezes, such as the hollow of a bent knee, is right
    when the leg is straight, and it must stay that way.
    """
    n0 = c.normals(r.v, r.f)
    size = areas(r.v, r.f)
    total, worst = n0 * size[:, None], np.ones(len(n0))
    seen = [(np.tile(np.eye(3), (len(n0), 1, 1)), n0, size)]
    for m in poses:
        x = put(r.v, r.w, m)
        true = c.normals(x, r.f)
        turn = np.einsum("pj,jxy->pxy", r.w, m[:, :, :3])
        now = areas(x, r.f)
        seen.append((turn, true, now))
        good = (c.unit(np.einsum("pxy,py->px", turn, n0)) * true).sum(1)
        worst = np.where(now > OPEN * size, np.minimum(worst, good), worst)
        # The direction at rest that the bones turn into the true one. A nearly flat matrix has no safe inverse, so its transpose stands in.
        safe = np.abs(np.linalg.det(turn)) > 0.05
        back = np.where(safe[:, None, None], np.linalg.inv(np.where(safe[:, None, None], turn, np.eye(3))), turn.transpose(0, 2, 1))
        # Cloth that is wide open in a pose counts more than cloth in a fold.
        total += c.unit(np.einsum("pxy,py->px", back, true)) * now[:, None]
    much = np.clip((0.6 - worst) / 0.4, 0, 1)
    new = c.unit(n0 * (1 - much[:, None]) + c.unit(total) * much[:, None])
    # A point keeps its plain direction when the new one is not better over all poses together.
    fault = lambda n: sum(a * np.clip(0.6 - (c.unit(np.einsum("pxy,py->px", t, n)) * w).sum(1), 0, None) for t, w, a in seen)  # noqa: E731
    much[fault(new) >= fault(n0)] = 0
    return np.where(much[:, None] > 0, new, n0), much


def views(p, n, blockers) -> np.ndarray:
    """From how many of 13 directions around `n` each place can be seen from 1 metre away.

    Each blocker has points, triangles and the distance from which it counts. A sock lies less than 1 mm above the skin, so cloth counts
    almost at once.
    """
    from cover import ways

    count = np.zeros(len(p), int)
    for d in [n, *ways(n, 40.0, 6), *ways(n, 65.0, 6, 0.5)]:
        i = np.arange(len(p))
        for v, f, start in blockers:
            i = i[~np.isfinite(rays.first_hit(p[i], d[i], v, f, 1.0, start)[0])]
        count[i] += 1
    return count


def grown(f, on, size: int) -> np.ndarray:
    """The chosen triangles and the ones around them."""
    for _ in range(3):
        ring = np.zeros(size, bool)
        ring[f[on]] = True
        on = ring[f].any(1)
    return on


def kept_at(r, mo_):
    """The file for the result of `in_view`. Its name changes with the fit and with the poses."""
    stamp = zlib.crc32(repr((mo_.poses, r.settings["slot"], LEAST)).encode())
    for x in (r.v.astype(np.float32), r.f.astype(np.int32), r.w.astype(np.float32), r.hide_body, r.hide_under, r.hide_own):
        stamp = zlib.crc32(np.ascontiguousarray(x).tobytes(), stamp)
    return c.HERO / "h12" / "cache" / "in_view" / f"{r.name}_{stamp:08x}.npz"


def in_view(r, mo_, poses) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    """The garment's triangles that someone can see from behind, and the hidden skin and underwear that can be seen, in any of the poses.

    This takes some minutes, so the result is kept on disk for the same fit and the same poses.
    """
    from place import Skin

    path = kept_at(r, mo_)
    if path.is_file():
        with np.load(path) as z:
            return z["back"], z["skin"], z["cloth"]
    body, under = Skin(r.gender, r.settings["chest_fit"]), underwear(r.gender)
    shown = r.f[~r.hide_own]
    back = np.zeros(len(r.f), bool)
    skin, cloth = np.zeros(len(body.f), bool), np.zeros(len(under.f), bool)
    for m in poses:
        x, b, u = put(r.v, r.w, m), put(body.v, mo_.w, m), put(under.v, under.w, m)
        walls = [(x, shown, 1e-5), (b, body.f, 1e-3)]
        p, n = faces(x, r.f)
        i = np.nonzero(~back & ~r.hide_own)[0]
        back[i[views(p[i] - 1e-4 * n[i], -n[i], walls) >= LEAST]] = True
        # A foot fills its shoe, and parts of it come out through the shoe. The fit knows them, so the lists of shoes stay.
        for v, f, hide, seen in () if r.settings["slot"] == "feet" else ((b, body.f, r.hide_body, skin), (u, under.f, r.hide_under, cloth)):
            i = np.nonzero(hide & ~seen)[0]
            p, n = faces(v, f[i])
            # What has only come through the cloth has the cloth right behind it. It stays hidden.
            free = ~np.isfinite(rays.first_hit(p, -n, x, shown, 0.03, 1e-5)[0])
            i, p, n = i[free], p[free], n[free]
            seen[i[views(p, n, walls) >= LEAST]] = True
    back = grown(r.f, back, len(r.v))
    skin, cloth = grown(body.f, skin, len(body.v)) & r.hide_body, grown(under.f, cloth, len(under.v)) & r.hide_under
    path.parent.mkdir(parents=True, exist_ok=True)
    np.savez_compressed(path, back=back, skin=skin, cloth=cloth)
    return back, skin, cloth


def prepare(r, log=True) -> None:
    """Corrects a fit in memory. It gets `n`, `much`, `lined`, and shorter lists of hidden skin and underwear."""
    mo_ = motion(r.gender)
    poses = [mo_.bones(k) for k in range(len(mo_.poses))]
    r.n, r.much = light(r, poses)
    back, skin, cloth = in_view(r, mo_, poses)
    free = ~r.hide_own & ~rays.backed(r.v, r.f)
    old, r.lined = r.lining & free, (r.lining | back) & free
    if log:
        c.say(f"  {r.name} in {len(poses)} poses: {(r.much > 0).sum()} of {len(r.v)} points get another light direction. The inner sheet grows from {old.sum()} to "
              f"{r.lined.sum()} triangles. {skin.sum()} of {r.hide_body.sum()} hidden triangles of the skin and {cloth.sum()} of {r.hide_under.sum()} of the "
              f"underwear can be seen and stay.")
    r.hide_body, r.hide_under = r.hide_body & ~skin, r.hide_under & ~cloth
