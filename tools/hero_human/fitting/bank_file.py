"""Reads and writes the slider banks of a mod, version 1 and version 2.

A bank lists the meshes of a character with their number of points, and for each channel the points that move.
Version 2 also has a table of sliders, corrections for two sliders at once, and the movement of the bones.
"""
from __future__ import annotations

import json
import os
import struct
from pathlib import Path

import numpy as np


class BankFile:
    """`channels` holds for each name a list of (mesh number, scale, points, moves, turns)."""

    @classmethod
    def read(cls, path: Path) -> "BankFile":
        d = Path(path).read_bytes()
        b, at = cls(), 8
        b.version = {b"MPFBM001": 1, b"MPFBM002": 2}[d[:8]]

        def take(fmt):
            nonlocal at
            x = struct.unpack_from("<" + fmt, d, at)
            at += struct.calcsize("<" + fmt)
            return x if len(x) > 1 else x[0]

        def text():
            nonlocal at
            n = take("H")
            at += n
            return d[at - n : at].decode("utf-8")

        def array(kind, n):
            nonlocal at
            a = np.frombuffer(d, kind, n, at)
            at += a.nbytes
            return a

        b.prefix = text()
        b.head = take("8f3f")
        b.offsets = [(text(), take("f")) for _ in range(take("H"))]
        b.meshes = [(take("B"), text(), take("I")) for _ in range(take("H"))]
        b.channels = {}
        for _ in range(take("H")):
            name, rows = text(), []
            for _ in range(take("H")):
                mesh, scale, n = take("HfI")
                rows.append((mesh, scale, array("<u4", n), array("<i2", 3 * n).reshape(-1, 3), array("<i1", 3 * n).reshape(-1, 3)))
            b.channels[name] = rows
        b.extra = json.loads(d[at + 4 : at + 4 + struct.unpack_from("<I", d, at)[0]]) if b.version == 2 else {}
        return b

    def write(self, path: Path) -> None:
        text = lambda s: struct.pack("<H", len(s.encode("utf-8"))) + s.encode("utf-8")  # noqa: E731
        out = [b"MPFBM00" + str(self.version).encode(), text(self.prefix), struct.pack("<8f3f", *self.head), struct.pack("<H", len(self.offsets))]
        out += [text(n) + struct.pack("<f", x) for n, x in self.offsets]
        out.append(struct.pack("<H", len(self.meshes)))
        out += [struct.pack("<B", k) + text(n) + struct.pack("<I", c) for k, n, c in self.meshes]
        out.append(struct.pack("<H", len(self.channels)))
        for name, rows in self.channels.items():
            out += [text(name), struct.pack("<H", len(rows))]
            for mesh, scale, ids, p, n in rows:
                out += [struct.pack("<HfI", mesh, scale, len(ids)), ids.astype("<u4").tobytes(), p.astype("<i2").tobytes(), n.astype("<i1").tobytes()]
        if self.version == 2:
            t = json.dumps(self.extra, separators=(",", ":")).encode("utf-8")
            out += [struct.pack("<I", len(t)), t]
        path = Path(path)
        path.parent.mkdir(parents=True, exist_ok=True)
        new = path.with_name(path.name + ".new")
        new.write_bytes(b"".join(out))
        os.replace(new, path)


def pack_row(mesh: int, move: np.ndarray, turn: np.ndarray):
    """One mesh's part of a channel, or None when nothing moves. `move` is in metres, `turn` is the change of the normals."""
    on = np.nonzero((np.abs(move).max(1) > 4e-5) | (np.abs(turn).max(1) > 0.012))[0]
    if not len(on):
        return None
    scale = max(float(np.abs(move[on]).max()) / 32767.0, 1e-9)
    p = np.clip(np.rint(move[on] / scale), -32767, 32767).astype("<i2")
    n = np.clip(np.rint(turn[on] * 127 / 2), -127, 127).astype("<i1")
    return mesh, scale, on.astype("<u4"), p, n


def carry_row(row, mesh: int, old_point: np.ndarray):
    """A part of a channel for a mesh whose points are other copies of the old points. `old_point` tells which."""
    _, scale, ids, p, n = row
    at = np.full(max(int(old_point.max()) + 1, int(ids.max()) + 1), -1)
    at[ids] = np.arange(len(ids))
    k = at[old_point]
    on = np.nonzero(k >= 0)[0]
    return (mesh, scale, on.astype("<u4"), p[k[on]], n[k[on]]) if len(on) else None
