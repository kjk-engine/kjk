"""Simulates burning gas, smoke and dust, and renders the frames of the explosion sheets.

One run makes one sheet's frames: `simulate.py fireball out_folder [--n 256]`.
It solves the air's motion on a grid (MacCormack advection, a multigrid pressure
solve, and burning fuel that expands, heats up, cools by radiation and leaves
soot), then marches parallel rays through the result. README.md lists the sheets.
"""
import argparse
import math
import pathlib
import time

import numpy as np
import warp as wp

wp.config.quiet = True
wp.config.enable_backward = False
wp.init()
DEV = "cuda:0"
F3 = wp.array3d(dtype=wp.float32)


# ---------------------------------------------------------------- sampling
@wp.func
def at(a: F3, i: int, j: int, k: int):
    return a[wp.clamp(i, 0, a.shape[0] - 1), wp.clamp(j, 0, a.shape[1] - 1), wp.clamp(k, 0, a.shape[2] - 1)]


@wp.func
def tri(a: F3, p: wp.vec3):
    fx = wp.floor(p[0]); fy = wp.floor(p[1]); fz = wp.floor(p[2])
    i = int(fx); j = int(fy); k = int(fz)
    x = p[0] - fx; y = p[1] - fy; z = p[2] - fz
    lo = wp.lerp(wp.lerp(at(a, i, j, k), at(a, i + 1, j, k), x), wp.lerp(at(a, i, j + 1, k), at(a, i + 1, j + 1, k), x), y)
    hi = wp.lerp(wp.lerp(at(a, i, j, k + 1), at(a, i + 1, j, k + 1), x), wp.lerp(at(a, i, j + 1, k + 1), at(a, i + 1, j + 1, k + 1), x), y)
    return wp.lerp(lo, hi, z)


# Grid positions are in cells. Cell (i, j, k) has its centre at (i, j, k).
@wp.func
def velocity(u: F3, v: F3, w: F3, p: wp.vec3):
    return wp.vec3(
        tri(u, p + wp.vec3(0.5, 0.0, 0.0)),
        tri(v, p + wp.vec3(0.0, 0.5, 0.0)),
        tri(w, p + wp.vec3(0.0, 0.0, 0.5)),
    )


@wp.func
def trace(u: F3, v: F3, w: F3, p: wp.vec3, s: float):
    mid = p - velocity(u, v, w, p) * (0.5 * s)
    return p - velocity(u, v, w, mid) * s


@wp.kernel
def advect(a: F3, u: F3, v: F3, w: F3, off: wp.vec3, s: float, edge: float, out: F3):
    i, j, k = wp.tid()
    p = wp.vec3(float(i), float(j), float(k))
    q = trace(u, v, w, p + off, s) - off
    out[i, j, k] = tri(a, q)
    if edge >= 0.0:
        n = wp.vec3(float(a.shape[0]), float(a.shape[1]), float(a.shape[2]))
        if q[0] < 0.0 or q[1] < 0.0 or q[0] > n[0] - 1.0 or q[1] > n[1] - 1.0 or q[2] > n[2] - 1.0:
            out[i, j, k] = edge


@wp.kernel
def correct(a: F3, fwd: F3, back: F3, u: F3, v: F3, w: F3, off: wp.vec3, s: float, out: F3):
    i, j, k = wp.tid()
    p = wp.vec3(float(i), float(j), float(k))
    q = trace(u, v, w, p + off, s) - off
    i0 = int(wp.floor(q[0])); j0 = int(wp.floor(q[1])); k0 = int(wp.floor(q[2]))
    lo = float(1.0e9)
    hi = float(-1.0e9)
    for c in range(8):
        x = at(a, i0 + (c & 1), j0 + ((c >> 1) & 1), k0 + (c >> 2))
        lo = wp.min(lo, x)
        hi = wp.max(hi, x)
    out[i, j, k] = wp.clamp(fwd[i, j, k] + 0.5 * (a[i, j, k] - back[i, j, k]), lo, hi)


# ---------------------------------------------------------------- burning
@wp.kernel
def burn(T: F3, F: F3, S: F3, D: F3, dt: float, rate: float, heat: float, soot: float,
         expand: float, radiate: float, cool: float, fade: float, air: float):
    i, j, k = wp.tid()
    f = F[i, j, k]
    t = T[i, j, k]
    s = S[i, j, k]
    lit = wp.smoothstep(0.12, 0.3, t)
    # Rich fuel burns where it meets air, so the outside burns first.
    oxygen = wp.clamp(air + 1.3 * (1.0 - f) * (1.0 - 0.5 * s), 0.0, 1.0)
    b = f * (1.0 - wp.exp(-rate * lit * oxygen * dt))
    F[i, j, k] = f - b
    S[i, j, k] = (s + soot * b) * wp.exp(-fade * dt)
    t = t + heat * b
    t = t / wp.pow(1.0 + 3.0 * radiate * dt * t * t * t, 1.0 / 3.0)
    T[i, j, k] = t * wp.exp(-cool * dt)
    D[i, j, k] = expand * b / dt


@wp.kernel
def vorticity(u: F3, v: F3, w: F3, h: float, mag: F3, ox: F3, oy: F3, oz: F3):
    i, j, k = wp.tid()
    p = wp.vec3(float(i), float(j), float(k))
    dx = velocity(u, v, w, p + wp.vec3(1.0, 0.0, 0.0)) - velocity(u, v, w, p - wp.vec3(1.0, 0.0, 0.0))
    dy = velocity(u, v, w, p + wp.vec3(0.0, 1.0, 0.0)) - velocity(u, v, w, p - wp.vec3(0.0, 1.0, 0.0))
    dz = velocity(u, v, w, p + wp.vec3(0.0, 0.0, 1.0)) - velocity(u, v, w, p - wp.vec3(0.0, 0.0, 1.0))
    o = wp.vec3(dy[2] - dz[1], dz[0] - dx[2], dx[1] - dy[0]) / (2.0 * h)
    ox[i, j, k] = o[0]; oy[i, j, k] = o[1]; oz[i, j, k] = o[2]
    mag[i, j, k] = wp.length(o)


@wp.kernel
def force(T: F3, S: F3, mag: F3, ox: F3, oy: F3, oz: F3, h: float, curl: float, lift: float, weight: float,
          churn: float, churn_scale: float, time: float, fx: F3, fy: F3, fz: F3):
    i, j, k = wp.tid()
    g = wp.vec3(at(mag, i + 1, j, k) - at(mag, i - 1, j, k), at(mag, i, j + 1, k) - at(mag, i, j - 1, k),
                at(mag, i, j, k + 1) - at(mag, i, j, k - 1))
    n = g / (wp.length(g) + 1.0e-4)
    here = wp.clamp(T[i, j, k] * 2.0 + S[i, j, k], 0.0, 1.0)
    f = wp.cross(n, wp.vec3(ox[i, j, k], oy[i, j, k], oz[i, j, k])) * (curl * h * here)
    if churn > 0.0 and here > 0.02:
        p = wp.vec3(float(i), float(j), float(k)) * (h * churn_scale)
        r = wp.rand_init(17)
        f = f + (wp.curlnoise(r, wp.vec4(p[0], p[1], p[2], time * 2.0)) + 0.6 * wp.curlnoise(r, wp.vec4(p[0] * 2.3, p[1] * 2.3, p[2] * 2.3, time * 5.0))) * (churn * here)
    fx[i, j, k] = f[0]
    fy[i, j, k] = f[1]
    fz[i, j, k] = f[2] + lift * T[i, j, k] - weight * S[i, j, k]


@wp.kernel
def push(q: F3, f: F3, axis: int, dt: float, drag: float):
    i, j, k = wp.tid()
    di = 0; dj = 0; dk = 0
    if axis == 0: di = 1
    if axis == 1: dj = 1
    if axis == 2: dk = 1
    q[i, j, k] = (q[i, j, k] + 0.5 * dt * (at(f, i, j, k) + at(f, i - di, j - dj, k - dk))) * wp.exp(-drag * dt)
    if axis == 2 and k == 0:
        q[i, j, k] = 0.0


# ---------------------------------------------------------------- pressure
@wp.kernel
def divergence(u: F3, v: F3, w: F3, D: F3, h: float, dt: float, b: F3):
    i, j, k = wp.tid()
    d = (u[i + 1, j, k] - u[i, j, k] + v[i, j + 1, k] - v[i, j, k] + w[i, j, k + 1] - w[i, j, k]) / h
    b[i, j, k] = (d - D[i, j, k]) / dt


@wp.func
def around(p: F3, i: int, j: int, k: int):
    s = 0.0
    if i > 0: s += p[i - 1, j, k]
    if j > 0: s += p[i, j - 1, k]
    if k > 0: s += p[i, j, k - 1]
    if i < p.shape[0] - 1: s += p[i + 1, j, k]
    if j < p.shape[1] - 1: s += p[i, j + 1, k]
    if k < p.shape[2] - 1: s += p[i, j, k + 1]
    return s


# The floor lets nothing through. The other walls are open: the pressure is zero
# on the wall itself, half a cell out, on every level of the multigrid.
@wp.func
def links(p: F3, i: int, j: int, k: int):
    d = 6.0
    if i == 0: d += 1.0
    if j == 0: d += 1.0
    if k == 0: d -= 1.0
    if i == p.shape[0] - 1: d += 1.0
    if j == p.shape[1] - 1: d += 1.0
    if k == p.shape[2] - 1: d += 1.0
    return d


@wp.kernel
def jacobi(p: F3, b: F3, h2: float, out: F3):
    i, j, k = wp.tid()
    out[i, j, k] = 0.2 * p[i, j, k] + 0.8 * (around(p, i, j, k) - h2 * b[i, j, k]) / links(p, i, j, k)


@wp.kernel
def restrict_residual(p: F3, b: F3, h2: float, out: F3):
    i, j, k = wp.tid()
    s = float(0.0)
    for c in range(8):
        x = 2 * i + (c & 1); y = 2 * j + ((c >> 1) & 1); z = 2 * k + (c >> 2)
        s += b[x, y, z] - (around(p, x, y, z) - links(p, x, y, z) * p[x, y, z]) / h2
    out[i, j, k] = s * 0.125


@wp.kernel
def prolong(c: F3, p: F3):
    i, j, k = wp.tid()
    p[i, j, k] = p[i, j, k] + c[i / 2, j / 2, k / 2]


@wp.kernel
def laplacian(p: F3, h2: float, out: F3):
    i, j, k = wp.tid()
    out[i, j, k] = (around(p, i, j, k) - links(p, i, j, k) * p[i, j, k]) / h2


@wp.kernel
def blend(a: F3, x: float, b: F3, y: float, out: F3):
    i, j, k = wp.tid()
    out[i, j, k] = x * a[i, j, k] + y * b[i, j, k]


@wp.kernel
def project(q: F3, p: F3, axis: int, s: float):
    i, j, k = wp.tid()
    a = 0.0
    b = 0.0
    if i < p.shape[0] and j < p.shape[1] and k < p.shape[2]:
        a = p[i, j, k]
    if axis == 0 and i > 0: b = p[i - 1, j, k]
    if axis == 1 and j > 0: b = p[i, j - 1, k]
    if axis == 2 and k > 0: b = p[i, j, k - 1]
    if axis == 0 and i == 0: b = -a
    if axis == 1 and j == 0: b = -a
    if axis == 0 and i == p.shape[0]: a = -b
    if axis == 1 and j == p.shape[1]: a = -b
    if axis == 2 and k == p.shape[2]: a = -b
    q[i, j, k] = q[i, j, k] - s * (a - b)
    if axis == 2 and k == 0:
        q[i, j, k] = 0.0


@wp.kernel
def speed(u: F3, v: F3, w: F3, out: wp.array(dtype=wp.float32)):
    i, j, k = wp.tid()
    wp.atomic_max(out, 0, wp.max(wp.abs(u[i, j, k]), wp.max(wp.abs(v[i, j, k]), wp.abs(w[i, j, k]))))


# ---------------------------------------------------------------- light
@wp.kernel
def optics(T: F3, S: F3, F: F3, soot: float, flame: float, glow_floor: float, hot_soot: float, ext: F3, glow: F3):
    i, j, k = wp.tid()
    t = T[i, j, k]
    # Hot gas is thin. The same soot packs closer as it cools.
    ext[i, j, k] = S[i, j, k] * soot / (0.35 + 1.5 * t) + hot_soot * wp.smoothstep(0.2, 0.6, t) * flame
    glow[i, j, k] = wp.smoothstep(glow_floor, glow_floor + 0.25, t) * flame * wp.min(1.0, 3.0 * (S[i, j, k] + F[i, j, k]))


# How much light reaches each cell from one side: a sum of thinner and
# thinner copies of the smoke, which stands in for light scattered many times.
@wp.kernel
def shine(ext: F3, axis: int, sign: int, h: float, out: F3):
    a, b = wp.tid()
    n = ext.shape[0]
    if axis == 1: n = ext.shape[1]
    if axis == 2: n = ext.shape[2]
    tau = float(0.0)
    for m in range(n):
        c = m
        if sign < 0: c = n - 1 - m
        i = a; j = b; k = c
        if axis == 0:
            i = c; j = a; k = b
        if axis == 1:
            i = a; j = c; k = b
        half = 0.5 * h * ext[i, j, k]
        tau += half
        out[i, j, k] = 0.58 * wp.exp(-tau) + 0.27 * wp.exp(-0.32 * tau) + 0.15 * wp.exp(-0.09 * tau)
        tau += half


@wp.kernel
def halve(a: F3, out: F3):
    i, j, k = wp.tid()
    s = float(0.0)
    for c in range(8):
        s += a[2 * i + (c & 1), 2 * j + ((c >> 1) & 1), 2 * k + (c >> 2)]
    out[i, j, k] = 0.125 * s


@wp.func
def heat_colour(t: float):
    # Black body colours from 900 K to 2800 K in linear light, by Planck's law.
    kelvin = 900.0 + 1500.0 * wp.clamp(t, 0.0, 1.25)
    c2 = 14388.0
    r = 1.0 / (wp.exp(c2 / (0.615 * kelvin)) - 1.0) * 11.4
    g = 1.0 / (wp.exp(c2 / (0.545 * kelvin)) - 1.0) * 20.8
    b = 1.0 / (wp.exp(c2 / (0.455 * kelvin)) - 1.0) * 51.3
    return wp.vec3(r, g, b) * 40000.0


@wp.kernel
def flame_light(glow: F3, T: F3, out: wp.array3d(dtype=wp.vec3)):
    i, j, k = wp.tid()
    out[i, j, k] = heat_colour(T[i, j, k]) * glow[i, j, k]


# Light of the flames spreading through the smoke: a steady diffusion.
@wp.kernel
def spread(phi: wp.array3d(dtype=wp.vec3), src: wp.array3d(dtype=wp.vec3), ext: F3, h: float, out: wp.array3d(dtype=wp.vec3)):
    i, j, k = wp.tid()
    s = wp.vec3(0.0, 0.0, 0.0)
    if i > 0: s += phi[i - 1, j, k]
    if j > 0: s += phi[i, j - 1, k]
    if k > 0: s += phi[i, j, k - 1]
    if i < phi.shape[0] - 1: s += phi[i + 1, j, k]
    if j < phi.shape[1] - 1: s += phi[i, j + 1, k]
    if k < phi.shape[2] - 1: s += phi[i, j, k + 1]
    e = 0.6 + ext[i, j, k]
    out[i, j, k] = (s + src[i, j, k] * (3.0 * e * h * h)) / (6.0 + 1.1 * e * e * h * h)


@wp.func
def tri3(a: wp.array3d(dtype=wp.vec3), p: wp.vec3):
    fx = wp.floor(p[0]); fy = wp.floor(p[1]); fz = wp.floor(p[2])
    s = wp.vec3(0.0, 0.0, 0.0)
    for c in range(8):
        i = int(fx) + (c & 1); j = int(fy) + ((c >> 1) & 1); k = int(fz) + (c >> 2)
        wx = p[0] - fx; wy = p[1] - fy; wz = p[2] - fz
        if (c & 1) == 0: wx = 1.0 - wx
        if ((c >> 1) & 1) == 0: wy = 1.0 - wy
        if (c >> 2) == 0: wz = 1.0 - wz
        s += a[wp.clamp(i, 0, a.shape[0] - 1), wp.clamp(j, 0, a.shape[1] - 1), wp.clamp(k, 0, a.shape[2] - 1)] * (wx * wy * wz)
    return s


@wp.kernel
def march(ext: F3, glow: F3, T: F3, right: F3, left: F3, top: F3, front: F3, phi: wp.array3d(dtype=wp.vec3),
          h: float, size: int, window: wp.vec3, pitch: float, albedo: float, gain: float,
          fire: wp.array2d(dtype=wp.vec3), smoke: wp.array2d(dtype=wp.vec4), ahead: wp.array2d(dtype=wp.float32)):
    y, x = wp.tid()
    n = wp.vec3(float(ext.shape[0]), float(ext.shape[1]), float(ext.shape[2]))
    # The camera looks along +y and down by `pitch`.
    sx = (float(x) + 0.5) / float(size) - 0.5
    sy = 0.5 - (float(y) + 0.5) / float(size)
    d = wp.vec3(0.0, wp.cos(pitch), -wp.sin(pitch))
    up = wp.vec3(0.0, wp.sin(pitch), wp.cos(pitch))
    centre = wp.vec3(0.5 * n[0], 0.5 * n[1], window[1] / h)
    reach = 0.72 * n[1]
    p = centre + wp.vec3(1.0, 0.0, 0.0) * (sx * window[0] / h) + up * (sy * window[0] / h) - d * reach
    trans = float(1.0)
    light = wp.vec4(0.0, 0.0, 0.0, 0.0)
    seen = wp.vec3(0.0, 0.0, 0.0)
    steps = int(2.0 * reach)
    for s in range(steps):
        q = p + d * (float(s) + 0.5)
        if q[0] < 0.0 or q[1] < 0.0 or q[2] < 0.0 or q[0] > n[0] - 1.0 or q[1] > n[1] - 1.0 or q[2] > n[2] - 1.0:
            continue
        e = tri(ext, q)
        g = tri(glow, q)
        if e < 1.0e-4 and g < 1.0e-4:
            continue
        a = 1.0 - wp.exp(-e * h)
        light += wp.vec4(tri(right, q), tri(left, q), tri(top, q), tri(front, q)) * (a * trans)
        half = q * 0.25 - wp.vec3(0.375, 0.375, 0.375)
        seen += (heat_colour(tri(T, q)) * (g * h) + tri3(phi, half) * (albedo * a)) * trans
        trans *= 1.0 - a
        if trans < 0.002:
            break
    fire[y, x] = seen * gain
    smoke[y, x] = wp.vec4(light[0], light[1], light[2], 1.0 - trans)
    ahead[y, x] = light[3]


# ---------------------------------------------------------------- sources
@wp.func
def fbm(r: wp.uint32, p: wp.vec3):
    return wp.noise(r, p) + 0.5 * wp.noise(r, p * 2.1) + 0.25 * wp.noise(r, p * 4.3) + 0.12 * wp.noise(r, p * 8.7)


@wp.kernel
def charge(blobs: wp.array(dtype=wp.vec4), kick: wp.array(dtype=wp.vec3), h: float, seed: int, rough: float,
           fuel: float, heat: float, soot: float, T: F3, F: F3, S: F3, fx: F3, fy: F3, fz: F3):
    i, j, k = wp.tid()
    n = T.shape
    p = wp.vec3((float(i) + 0.5 - 0.5 * float(n[0])) * h, (float(j) + 0.5 - 0.5 * float(n[1])) * h, (float(k) + 0.5) * h)
    r = wp.rand_init(seed)
    best = float(0.0)
    go = wp.vec3(0.0, 0.0, 0.0)
    for b in range(blobs.shape[0]):
        c = blobs[b]
        q = p - wp.vec3(c[0], c[1], c[2])
        d = 1.0 - wp.length(q) / c[3] + rough * fbm(r, p * (1.6 / c[3]) + wp.vec3(float(b), 0.0, 0.0))
        m = wp.smoothstep(0.0, 0.25, d)
        go += kick[b] * m
        best = wp.max(best, m)
    vary = 0.75 + 0.5 * fbm(r, p * 5.0)
    F[i, j, k] = wp.max(F[i, j, k], best * fuel * wp.clamp(vary, 0.3, 1.0))
    T[i, j, k] = wp.max(T[i, j, k], best * heat)
    S[i, j, k] = wp.max(S[i, j, k], best * soot * wp.clamp(vary, 0.2, 1.3))
    fx[i, j, k] = go[0]; fy[i, j, k] = go[1]; fz[i, j, k] = go[2]


# Loose dust on the floor, which the wind of the blast sweeps up.
@wp.kernel
def sweep(u: F3, v: F3, h: float, depth: float, amount: float, dt: float, S: F3):
    i, j, k = wp.tid()
    n = S.shape
    p = wp.vec3((float(i) + 0.5 - 0.5 * float(n[0])) * h, (float(j) + 0.5 - 0.5 * float(n[1])) * h, (float(k) + 0.5) * h)
    r = wp.rand_init(29)
    wind = wp.length(wp.vec2(u[i, j, k], v[i, j, k]))
    m = wp.smoothstep(1.5, 9.0, wind) * wp.exp(-p[2] / depth) * wp.clamp(0.45 + 1.3 * fbm(r, p * 2.2), 0.0, 1.0)
    S[i, j, k] = wp.lerp(S[i, j, k], wp.max(S[i, j, k], amount), 1.0 - wp.exp(-40.0 * m * dt))


# A burning or smoking patch that keeps feeding gas. Its feed wanders over time.
@wp.kernel
def feed(h: float, radius: float, depth: float, time: float, dt: float, fuel: float, heat: float, soot: float, rate: float,
         T: F3, F: F3, S: F3):
    i, j, k = wp.tid()
    n = T.shape
    p = wp.vec3((float(i) + 0.5 - 0.5 * float(n[0])) * h, (float(j) + 0.5 - 0.5 * float(n[1])) * h, (float(k) + 0.5) * h)
    r = wp.rand_init(5)
    d = 1.0 - wp.length(wp.vec2(p[0], p[1])) / radius + 0.55 * wp.noise(r, wp.vec4(p[0] * 2.6 / radius, p[1] * 2.6 / radius, 0.0, time * 1.6))
    patchy = wp.smoothstep(-0.25, 0.3, wp.noise(r, wp.vec4(p[0] * 5.0 / radius, p[1] * 5.0 / radius, 3.0, time * 3.0)))
    m = wp.smoothstep(0.0, 0.3, d) * wp.exp(-p[2] / depth) * patchy
    a = 1.0 - wp.exp(-rate * m * dt)
    F[i, j, k] = wp.lerp(F[i, j, k], fuel, a)
    T[i, j, k] = wp.max(T[i, j, k], heat * wp.min(1.0, a * 4.0))
    S[i, j, k] = wp.lerp(S[i, j, k], soot, a)


class Sim:
    def __init__(self, shape, h):
        self.shape, self.h = shape, h
        z = lambda s=shape: wp.zeros(s, dtype=wp.float32, device=DEV)
        nx, ny, nz = shape
        self.vel = [z((nx + 1, ny, nz)), z((nx, ny + 1, nz)), z((nx, ny, nz + 1))]
        self.off = [wp.vec3(-0.5, 0, 0), wp.vec3(0, -0.5, 0), wp.vec3(0, 0, -0.5)]
        self.T, self.F, self.S, self.D = z(), z(), z(), z()
        self.f = [z(), z(), z()]
        self.o = [z(), z(), z(), z()]
        self.tmp = {s: [z(s), z(s), z(s)] for s in {shape, *(a.shape for a in self.vel)}}
        self.p, self.d, self.ad = z(), z(), z()
        self.levels = []
        s, hh = shape, h
        while True:
            self.levels.append((z(s), z(s), z(s), hh * hh))
            if min(s) <= 8 or any(a % 2 for a in s):
                break
            s, hh = tuple(a // 2 for a in s), hh * 2
        self.peak = wp.zeros(1, dtype=wp.float32, device=DEV)
        self.time = 0.0

    def go(self, kernel, dim, inputs):
        wp.launch(kernel, dim=dim, inputs=inputs, device=DEV)

    def carry(self, a, off, s, edge=-1.0):
        fwd, back, out = self.tmp[a.shape]
        self.go(advect, a.shape, [a, *self.vel, off, s, edge, fwd])
        self.go(advect, a.shape, [fwd, *self.vel, off, -s, -1.0, back])
        self.go(correct, a.shape, [a, fwd, back, *self.vel, off, s, out])
        return out

    def cycle(self, l=0):
        p, b, t, h2 = self.levels[l]
        last = l == len(self.levels) - 1
        for _ in range(12 if last else 1):
            self.go(jacobi, p.shape, [p, b, h2, t]); self.go(jacobi, p.shape, [t, b, h2, p])
        if last:
            return
        cp, cb, _, _ = self.levels[l + 1]
        self.go(restrict_residual, cb.shape, [p, b, h2, cb])
        cp.zero_()
        self.cycle(l + 1)
        self.go(prolong, p.shape, [cp, p])
        for _ in range(1):
            self.go(jacobi, p.shape, [p, b, h2, t]); self.go(jacobi, p.shape, [t, b, h2, p])

    def solve(self, dt):
        # Conjugate gradients, with one multigrid cycle as the preconditioner.
        # The cycle reads the residual `r` and leaves its answer in `z`.
        z, r, _, h2 = self.levels[0]
        p, d, ad = self.p, self.d, self.ad
        dot = lambda a, b: float(wp.utils.array_inner(a.flatten(), b.flatten()))
        mix = lambda a, x, b, y, out: self.go(blend, self.shape, [a, x, b, y, out])
        self.go(divergence, self.shape, [*self.vel, self.D, self.h, dt, r])
        goal = 1e-6 * dot(r, r)
        self.go(laplacian, self.shape, [p, h2, ad])
        mix(r, 1.0, ad, -1.0, r)
        z.zero_()
        self.cycle()
        wp.copy(d, z)
        rz = dot(r, z)
        for _ in range(12):
            self.go(laplacian, self.shape, [d, h2, ad])
            down = dot(d, ad)
            if down == 0.0:
                break
            a = rz / down
            mix(p, 1.0, d, a, p)
            mix(r, 1.0, ad, -a, r)
            self.left = dot(r, r) / max(goal, 1e-30) * 1e-6
            if self.left < 1e-6:
                break
            z.zero_()
            self.cycle()
            last, rz = rz, dot(r, z)
            mix(z, 1.0, d, rz / last, d)
        for axis, q in enumerate(self.vel):
            self.go(project, q.shape, [q, p, axis, dt / self.h])

    def step(self, dt, c):
        s = dt / self.h
        moved = [self.carry(q, o, s) for q, o in zip(self.vel, self.off)]
        # Velocities have three shapes, so each has scratch fields of its own.
        scalars = []
        for a in (self.T, self.F, self.S):
            out = self.carry(a, wp.vec3(0, 0, 0), s, 0.0)
            scalars.append(wp.clone(out))
        for q, m in zip(self.vel, moved):
            wp.copy(q, m)
        for a, m in zip((self.T, self.F, self.S), scalars):
            wp.copy(a, m)
        if c.get("feed"):
            on = c["feed"].get("until", 1e9)
            if self.time < on:
                g = c["feed"]
                self.go(feed, self.shape, [self.h, g["radius"], g["depth"], self.time, dt, g["fuel"], g["heat"], g["soot"], g["rate"], self.T, self.F, self.S])
        self.go(burn, self.shape, [self.T, self.F, self.S, self.D, dt, c["rate"], c["heat"], c["soot"], c["expand"], c["radiate"], c["cool"], c["fade"], c["air"]])
        if "dust" in c and self.time < 0.35:
            self.go(sweep, self.shape, [self.vel[0], self.vel[1], self.h, *c["dust"], dt, self.S])
        if c.get("blast") and self.time < c["blast"][1]:
            self.go(puff_out, self.shape, [self.S, self.D, c["blast"][0]])
        self.go(vorticity, self.shape, [*self.vel, self.h, self.o[0], self.o[1], self.o[2], self.o[3]])
        self.go(force, self.shape, [self.T, self.S, *self.o, self.h, c["curl"], c["lift"], c["weight"], c["churn"] * math.exp(-self.time * c["churn_fade"]), c["churn_scale"], self.time, *self.f])
        for axis, q in enumerate(self.vel):
            self.go(push, q.shape, [q, self.f[axis], axis, dt, c["drag"]])
        self.solve(dt)
        self.time += dt

    def advance(self, until, c, cfl=2.5, longest=1 / 60):
        while self.time < until - 1e-6:
            self.peak.zero_()
            self.go(speed, self.shape, [*self.vel, self.peak])
            v = max(float(self.peak.numpy()[0]), 1e-3)
            # Expanding gas speeds up within the step, so start gently.
            limit = min(longest, c.get("first", longest) * (1.0 + 60.0 * self.time))
            self.step(min(cfl * self.h / v, limit, until - self.time), c)

    def picture(self, size, c):
        h = self.h
        ext, glow = wp.zeros(self.shape, dtype=wp.float32, device=DEV), wp.zeros(self.shape, dtype=wp.float32, device=DEV)
        self.go(optics, self.shape, [self.T, self.S, self.F, c["thick"], c["flame"], c["glow_floor"], c["hot_soot"], ext, glow])
        sides = []
        for axis, sign in ((0, -1), (0, 1), (2, -1), (1, 1)):
            out = wp.zeros(self.shape, dtype=wp.float32, device=DEV)
            other = [a for i, a in enumerate(self.shape) if i != axis]
            self.go(shine, tuple(other), [ext, axis, sign, h, out])
            sides.append(out)
        low = [ext, glow, self.T]
        for _ in range(2):
            nxt = []
            for a in low:
                o = wp.zeros(tuple(x // 2 for x in a.shape), dtype=wp.float32, device=DEV)
                self.go(halve, o.shape, [a, o]); nxt.append(o)
            low = nxt
        src, phi, tmp = (wp.zeros(low[0].shape, dtype=wp.vec3, device=DEV) for _ in range(3))
        self.go(flame_light, src.shape, [low[1], low[2], src])
        for _ in range(40):
            self.go(spread, src.shape, [phi, src, low[0], h * 4, tmp]); self.go(spread, src.shape, [tmp, src, low[0], h * 4, phi])
        fire = wp.zeros((size, size), dtype=wp.vec3, device=DEV)
        smoke = wp.zeros((size, size), dtype=wp.vec4, device=DEV)
        ahead = wp.zeros((size, size), dtype=wp.float32, device=DEV)
        self.go(march, (size, size), [ext, glow, self.T, *sides, phi, h, size, wp.vec3(c["window"], c["centre"], 0.0), math.radians(c["pitch"]), c["albedo"], c["gain"], fire, smoke, ahead])
        return fire.numpy(), smoke.numpy(), ahead.numpy()


# Cold smoke driven outward for the first instants, as by a small charge.
@wp.kernel
def puff_out(S: F3, D: F3, strength: float):
    i, j, k = wp.tid()
    D[i, j, k] = D[i, j, k] + strength * wp.min(S[i, j, k], 1.0)


BASE = dict(rate=20.0, heat=1.0, soot=0.5, expand=4.0, radiate=3.0, cool=0.3, fade=0.0, air=0.1, curl=6.0, lift=14.0, weight=0.0,
            churn=0.0, churn_fade=2.0, churn_scale=2.0, drag=0.4, thick=10.0, flame=1.0, glow_floor=0.15, hot_soot=1.5, albedo=0.35, gain=1.0, pitch=12.0)


def scattered(seed, count, spread_m, size, height, kick, up, tall=(0.4, 1.3)):
    """Uneven lumps of fuel around the charge, so the fireball is never a ball."""
    g = np.random.default_rng(seed)
    blobs, kicks = [], []
    for _ in range(count):
        a, r = g.uniform(0, 2 * math.pi), spread_m * math.sqrt(g.uniform(0, 1))
        z = height * g.uniform(*tall)
        s = size * g.uniform(0.55, 1.25)
        d = np.array([math.cos(a), math.sin(a), up * g.uniform(0.2, 1.5)])
        blobs.append((r * math.cos(a), r * math.sin(a), max(z, 0.5 * s), s))
        kicks.append(tuple(d / np.linalg.norm(d) * kick * g.uniform(0.3, 1.6)))
    return np.array(blobs, np.float32), np.array(kicks, np.float32)


PRESETS = {
    # A fuel-rich charge at floor height.
    "fireball": dict(BASE, seconds=1.4, power=1.6, domain=8.4, window=7.8, centre=3.0, seed=11,
                     charge=dict(count=22, spread=0.5, size=0.27, height=0.42, kick=34.0, up=0.8, rough=1.1, fuel=1.0, heat=0.7, soot=0.12),
                     dust=(0.09, 0.6), gain=6.0,
                     rate=42.0, soot=1.0, heat=0.52, expand=3.9, radiate=4.2, cool=0.8, air=0.02, churn=260.0, churn_fade=7.0, churn_scale=1.5, curl=11.0, lift=15.0, first=0.0012, thick=9.0, hot_soot=5.0, flame=1.6, drag=0.9),
    # Burning liquid on a floor, as a loop.
    "flame": dict(BASE, start=1.2, seconds=1.6, power=1.0, domain=2.0, window=1.8, centre=0.78, loop=0.3,
                  feed=dict(radius=0.5, depth=0.06, fuel=1.0, heat=0.75, soot=0.03, rate=14.0),
                  rate=5.0, heat=1.0, soot=0.1, expand=0.9, radiate=1.3, cool=1.5, fade=1.0, air=0.05, lift=12.0, curl=5.0, churn=7.0, churn_fade=0.0, churn_scale=3.2, drag=0.3, thick=1.6, hot_soot=1.2, flame=9.0, gain=6.0),
    # Dust and powder smoke thrown sideways by shrapnel.
    "burst": dict(BASE, seconds=1.0, power=1.7, domain=8.0, window=8.0, centre=2.6, seed=5,
                  charge=dict(count=90, spread=0.6, size=0.12, height=0.16, kick=95.0, up=0.35, rough=1.2, fuel=0.0, heat=0.0, soot=1.0),
                  dust=(0.11, 1.0), blast=(60.0, 0.03), first=0.0012, curl=12.0, churn=320.0, churn_fade=9.0, churn_scale=1.8, lift=0.0, weight=1.5, drag=2.4, fade=1.9, thick=3.2, flame=0.0),
    # One slow roll of gas or cold vapour, as a loop.
    "puff": dict(BASE, start=0.7, seconds=3.2, power=1.0, domain=4.0, window=3.9, centre=1.95, seed=3, loop=0.35,
                 charge=dict(count=13, spread=0.42, size=0.42, height=2.1, tall=(0.8, 1.2), kick=1.7, up=0.0, rough=1.0, fuel=0.0, heat=0.0, soot=1.0),
                 lift=0.0, weight=0.0, curl=3.0, churn=2.6, churn_fade=0.0, churn_scale=1.6, drag=0.9, thick=3.6, flame=0.0, pitch=8.0),
}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("sheet", help="one of: " + ", ".join(PRESETS) + ", or several with commas")
    ap.add_argument("out", type=pathlib.Path)
    ap.add_argument("--n", type=int, default=256)
    ap.add_argument("--size", type=int, default=256)
    ap.add_argument("--frames", type=int, default=64)
    ap.add_argument("--set", action="append", default=[], help="name=value, to try a constant")
    args = ap.parse_args()
    for sheet in args.sheet.split(","):
        make(sheet, args)


def make(sheet, args):
    c = dict(PRESETS[sheet])
    for item in args.set:
        name, value = item.split("=")
        c[name] = float(value)
    n = args.n
    sim = Sim((n, n, n), c["domain"] / n)
    if "charge" in c:
        g = c["charge"]
        blobs, kicks = scattered(c["seed"], g["count"], g["spread"], g["size"], g["height"], g["kick"], g["up"], g.get("tall", (0.4, 1.3)))
        sim.go(charge, sim.shape, [wp.array(blobs, dtype=wp.vec4, device=DEV), wp.array(kicks, dtype=wp.vec3, device=DEV), sim.h, c["seed"], g["rough"], g["fuel"], g["heat"], g["soot"], sim.T, sim.F, sim.S, *sim.f])
        for axis, q in enumerate(sim.vel):
            sim.go(push, q.shape, [q, sim.f[axis], axis, 1.0, 0.0])
    start = c.get("start", 0.0)
    # A looping sheet blends its first frames with frames simulated past its end.
    extra = int(round(args.frames * c.get("loop", 0.0)))
    fires, smokes, fronts = [], [], []
    began = time.time()
    for i in range(args.frames + extra):
        a = (i + (0.35 if start == 0.0 else 0.0)) / args.frames
        sim.advance(start + c["seconds"] * a ** c["power"], c)
        fire, smoke, front = sim.picture(args.size, c)
        fires.append(fire); smokes.append(smoke); fronts.append(front)
    fires, smokes, fronts = (np.stack(x).astype(np.float32) for x in (fires, smokes, fronts))
    if extra:
        k = (np.arange(extra) + 0.5) / extra
        for x in (fires, smokes, fronts):
            m = k.reshape((-1,) + (1,) * (x.ndim - 1))
            x[:extra] = x[:extra] * m + x[args.frames:] * (1 - m)
        fires, smokes, fronts = (x[:args.frames] for x in (fires, smokes, fronts))
    args.out.mkdir(parents=True, exist_ok=True)
    np.savez(args.out / f"{sheet}.npz", fire=fires.astype(np.float16), smoke=smokes.astype(np.float16), front=fronts.astype(np.float16))
    print(f"{sheet}: {time.time() - began:.0f} s, brightest {fires.max():.1f}, thickest {smokes[..., 3].max():.2f}")


if __name__ == "__main__":
    main()
