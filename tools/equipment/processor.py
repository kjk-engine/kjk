"""Runs the small programs of `drape.py` on processor cores, for a computer that has no graphics card.

`drape.py` asks for cupy, which needs a card. `graphics()` gives cupy where there is one. Elsewhere it gives this file, which has the few
things of cupy that `drape.py` uses, and which lets the C++ compiler of the computer build the same programs as loops over all points.
"""
from __future__ import annotations

import ctypes
import hashlib
import os
import re
import subprocess
import sys
import tempfile
from functools import lru_cache
from pathlib import Path

import numpy as np

int32, float32 = np.int32, np.float32

BEFORE = """
#include <cmath>
#include <cstddef>
#define __device__ static
#define __forceinline__ inline
#define __global__ static inline
struct float3 { float x, y, z; };
static inline float3 make_float3(float x, float y, float z) { return {x, y, z}; }
static inline void atomicAdd(float *p, float a) {
#pragma omp atomic
  *p += a; }
static inline void atomicAdd(unsigned long long *p, unsigned long long a) {
#pragma omp atomic
  *p += a; }
static thread_local int me;
"""
# How far a surface wraps around each place of a grid. This is by far the longest of the programs, so it is written for the wide registers of
# a processor. The angle is right to 0.0002, and `drape.py` only asks whether the sum is above one half.
AROUND = """
#include <vector>
static inline float angle(float y, float x) {
  float a = fabsf(x), b = fabsf(y), q = fminf(a, b) / (fmaxf(a, b) + 1e-30f), s = q * q;
  float r = ((-0.0464964749f * s + 0.15931422f) * s - 0.327622764f) * s * q + q;
  r = b > a ? 1.57079633f - r : r; r = x < 0 ? 3.14159265f - r : r; return y < 0 ? -r : r; }
extern "C" void go_around(int count_, int n, int ny, int nz, float ox, float oy, float oz, float size, int m, const float *t, float *out) {
  std::vector<float> c[9];
  for (int j = 0; j < 9; j++) { c[j].resize(m); for (int k = 0; k < m; k++) c[j][k] = t[9 * k + j]; }
  const float *a = c[0].data(), *b = c[1].data(), *d = c[2].data(), *e = c[3].data(), *f = c[4].data(), *g = c[5].data(), *h = c[6].data(), *u = c[7].data(), *v = c[8].data();
#pragma omp parallel for schedule(static)
  for (int i = 0; i < n; i++) {
    float x = ox + size * (i / (ny * nz)), y = oy + size * (i / nz % ny), z = oz + size * (i % nz), s = 0;
#pragma omp simd reduction(+ : s)
    for (int k = 0; k < m; k++) {
      float ax = a[k] - x, ay = b[k] - y, az = d[k] - z, bx = e[k] - x, by = f[k] - y, bz = g[k] - z, cx = h[k] - x, cy = u[k] - y, cz = v[k] - z;
      float A = sqrtf(ax * ax + ay * ay + az * az), B = sqrtf(bx * bx + by * by + bz * bz), C = sqrtf(cx * cx + cy * cy + cz * cz);
      s += angle(ax * (by * cz - bz * cy) + ay * (bz * cx - bx * cz) + az * (bx * cy - by * cx),
                 A * B * C + (ax * bx + ay * by + az * bz) * C + (bx * cx + by * cy + bz * cz) * A + (cx * ax + cy * ay + cz * az) * B); }
    out[i] = s / 6.2831853f; } }
"""


class Field(np.ndarray):
    """An array that answers like one of cupy."""

    def get(self) -> np.ndarray:
        return np.array(self)


def asarray(a, kind=None) -> Field:
    return np.array(a, dtype=kind, order="C").view(Field)


def zeros(shape, kind) -> Field:
    return np.zeros(shape, kind).view(Field)


def zeros_like(a) -> Field:
    return np.zeros_like(a).view(Field)


class RawModule:
    def __init__(self, code: str) -> None:
        text, self.words = BEFORE + re.sub(r"#define ME .*", "#define ME me", code), {}
        for name, words in re.findall(r"__global__ void (\w+)\(([^)]*)\)", code):
            self.words[name] = [ctypes.c_void_p if "*" in w else {"int": ctypes.c_int, "float": ctypes.c_float}[w.split()[0]] for w in words.split(",")]
            if name == "around":
                text += AROUND
                continue
            names = ",".join(re.split(r"[ *]", w)[-1] for w in words.split(","))
            text += f'extern "C" void go_{name}(int count_,{words}) {{\n#pragma omp parallel for schedule(static)\n  for (int i_ = 0; i_ < count_; i_++) {{ me = i_; {name}({names}); }} }}\n'
        path = Path(tempfile.gettempdir()) / f"drape-{hashlib.sha1(text.encode()).hexdigest()[:12]}.so"
        if not path.is_file():
            new = path.with_name(f"{path.name}.{os.getpid()}")
            subprocess.run(["g++", "-x", "c++", "-Ofast", "-march=native", "-fopenmp", "-shared", "-fPIC", "-o", str(new), "-"], input=text.encode(), check=True)
            os.replace(new, path)
        self.made = ctypes.CDLL(str(path))

    def get_function(self, name: str):
        go, words = getattr(self.made, f"go_{name}"), self.words[name]
        go.argtypes, go.restype = [ctypes.c_int, *words], None

        def run(blocks: tuple, size: tuple, given: tuple) -> None:
            go(blocks[0] * size[0], *(a.ctypes.data if w is ctypes.c_void_p else a.item() for a, w in zip(given, words)))

        return run


@lru_cache(maxsize=1)
def graphics():
    """cupy, or this file when the computer has no graphics card for it."""
    try:
        import cupy

        cupy.cuda.runtime.getDeviceCount()
        return cupy
    except Exception:  # noqa: BLE001
        if os.name == "nt":
            raise
        return sys.modules[__name__]
