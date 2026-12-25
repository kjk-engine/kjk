"""Small readers for the original games' files: archives, GFF data and the headers of models.

They only read. `Game("k1")` and `Game("tsl")` find a file the way the game does: the override folder first, then the
texture packs, then the archives that `chitin.key` names. Files inside modules are listed apart, because each module has
its own copies.
"""
from __future__ import annotations

import struct
from pathlib import Path

ROOTS = {
    "k1": Path("C:/Program Files (x86)/Steam/steamapps/common/swkotor"),
    "tsl": Path("C:/Program Files (x86)/Steam/steamapps/common/Knights of the Old Republic II"),
}
TYPES = {3: "tga", 1: "bmp", 2002: "mdl", 2017: "2da", 2022: "txi", 2023: "git", 2025: "uti", 2027: "utc", 2029: "dlg",
         2010: "ncs", 2012: "are", 2014: "ifo", 2044: "utp", 2051: "utm", 3007: "tpc", 3008: "mdx"}


def erf_entries(path: Path) -> dict:
    """The files of an ERF, MOD, HAK or RIM archive: {(name, ending): (place, size)}."""
    out = {}
    with open(path, "rb") as f:
        head = f.read(160)
        if head[:3] == b"RIM":
            n, at = struct.unpack_from("<II", head, 12)
            f.seek(at)
            b = f.read(n * 32)
            for i in range(n):
                name, t, _, place, size = struct.unpack_from("<16sIIII", b, i * 32)
                out[(name.split(b"\0")[0].decode("latin1").lower(), TYPES.get(t, str(t)))] = (place, size)
        elif head[:3] in (b"ERF", b"MOD", b"SAV", b"HAK"):
            n, = struct.unpack_from("<I", head, 16)
            keys, places = struct.unpack_from("<II", head, 24)
            f.seek(keys)
            k = f.read(n * 24)
            f.seek(places)
            r = f.read(n * 8)
            for i in range(n):
                name, _, t, _ = struct.unpack_from("<16sIHH", k, i * 24)
                out[(name.split(b"\0")[0].decode("latin1").lower(), TYPES.get(t, str(t)))] = struct.unpack_from("<II", r, i * 8)
    return out


class Game:
    def __init__(self, name: str):
        self.name, self.root = name, ROOTS[name]
        self.where: dict[tuple[str, str], tuple] = {}
        self._keys()
        for folder in ("texturepacks", "TexturePacks"):
            p = self.root / folder / "swpc_tex_tpa.erf"
            if p.is_file():
                self.where |= {k: ("erf", p, *v) for k, v in erf_entries(p).items()}
                break
        for p in (self.root / "rims").glob("*.rim") if (self.root / "rims").is_dir() else []:
            for k, v in erf_entries(p).items():
                self.where.setdefault(k, ("erf", p, *v))

    def _keys(self) -> None:
        b = (self.root / "chitin.key").read_bytes()
        bifs, keys, at_bif, at_key = struct.unpack_from("<IIII", b, 8)
        files = []
        for i in range(bifs):
            _, at, n, _ = struct.unpack_from("<IIHH", b, at_bif + i * 12)
            files.append(self.root / b[at : at + n].split(b"\0")[0].decode("latin1").replace("\\", "/"))
        tables = {}
        for i in range(keys):
            name, t, rid = struct.unpack_from("<16sHI", b, at_key + i * 22)
            bif, idx = rid >> 20, rid & 0xFFFFF
            if bif not in tables:
                with open(files[bif], "rb") as f:
                    h = f.read(20)
                    n, _, at = struct.unpack_from("<III", h, 8)
                    f.seek(at)
                    tables[bif] = f.read(n * 16)
            _, place, size, _ = struct.unpack_from("<IIII", tables[bif], idx * 16)
            self.where[(name.split(b"\0")[0].decode("latin1").lower(), TYPES.get(t, str(t)))] = ("erf", files[bif], place, size)

    def names(self, ending: str) -> list[str]:
        return sorted(n for n, e in self.where if e == ending)

    def read(self, name: str, ending: str) -> bytes | None:
        w = self.where.get((name.lower(), ending))
        if not w:
            return None
        with open(w[1], "rb") as f:
            f.seek(w[2])
            return f.read(w[3])

    def modules(self) -> dict[str, list[Path]]:
        """All archives of each module: {module: [files]}."""
        out: dict[str, list[Path]] = {}
        for p in sorted((self.root / "Modules").glob("*")) if (self.root / "Modules").is_dir() else sorted((self.root / "modules").glob("*")):
            if p.suffix.lower() in (".rim", ".mod", ".erf"):
                stem = p.stem.lower()
                for tail in ("_s", "_dlg"):
                    stem = stem.removesuffix(tail)
                out.setdefault(stem, []).append(p)
        return out


def gff(b: bytes) -> dict:
    """A GFF file as plain dictionaries and lists."""
    so, sn, fo, fn, lo, ln, do, dn, io, in_, lio, lin = struct.unpack_from("<12I", b, 8)
    labels = [b[lo + i * 16 : lo + i * 16 + 16].split(b"\0")[0].decode("latin1") for i in range(ln)]

    def field(i: int):
        t, l, v = struct.unpack_from("<III", b, fo + i * 12)
        raw = b[fo + i * 12 + 8 : fo + i * 12 + 12]
        if t == 0: v = raw[0]
        elif t == 1: v = struct.unpack("<b", raw[:1])[0]
        elif t == 2: v = struct.unpack("<H", raw[:2])[0]
        elif t == 3: v = struct.unpack("<h", raw[:2])[0]
        elif t == 5: v = struct.unpack("<i", raw)[0]
        elif t == 8: v = struct.unpack("<f", raw)[0]
        elif t == 10:
            n, = struct.unpack_from("<I", b, do + v); v = b[do + v + 4 : do + v + 4 + n].decode("latin1")
        elif t == 11:
            n = b[do + v]; v = b[do + v + 1 : do + v + 1 + n].decode("latin1").lower()
        elif t == 12:
            _, ref, n = struct.unpack_from("<IiI", b, do + v); v = ref
        elif t == 14: v = struct_(v)
        elif t == 15:
            n, = struct.unpack_from("<I", b, lio + v)
            v = [struct_(x) for x in struct.unpack_from(f"<{n}I", b, lio + v + 4)]
        return labels[l], v

    def struct_(i: int) -> dict:
        t, d, n = struct.unpack_from("<III", b, so + i * 12)
        if n == 1:
            return dict([field(d)])
        return dict(field(x) for x in struct.unpack_from(f"<{n}I", b, io + d)) if n else {}

    return struct_(0)


def model(mdl: bytes, game: str) -> dict:
    """The meshes of a model: name, kind, triangles, points, textures and whether the game draws them."""
    g = mdl[12:]
    off = lambda p: struct.unpack_from("<I", g, p)[0]
    root, node_count = off(40), off(44)
    names_at, names_n = struct.unpack_from("<II", g, 184)
    names = []
    for i in range(names_n):
        p = off(names_at + 4 * i)
        names.append(g[p : g.index(b"\0", p)].decode("latin1"))
    out = {"meshes": [], "nodes": names, "count": node_count, "super": g[136:168].split(b"\0")[0].decode("latin1").lower()}
    todo, seen = [root], set()
    while todo:
        p = todo.pop()
        if p in seen or p + 80 > len(g):
            continue
        seen.add(p)
        flags, _, num = struct.unpack_from("<HHH", g, p)
        kids, kn = struct.unpack_from("<II", g, p + 44)
        todo += [off(kids + 4 * i) for i in range(kn)]
        if flags & 0x20:
            m = p + 80
            tris = off(m + 12)
            tex = g[m + 88 : m + 120].split(b"\0")[0].decode("latin1").lower()
            verts, = struct.unpack_from("<H", g, m + 304)
            drawn = g[m + 313]
            if game == "tsl":
                drawn = g[m + 313]
            kind = "skin" if flags & 0x40 else "dangly" if flags & 0x100 else "aabb" if flags & 0x200 else "blade" if flags & 0x800 else "mesh"
            out["meshes"].append({"name": names[num] if num < len(names) else str(num), "kind": kind, "tris": tris, "verts": verts, "tex": tex, "drawn": bool(drawn)})
    return out


def shape(g: Game, name: str) -> dict | None:
    """A number for the places of a model's points, its visible triangles and its textures. The planes of a blade are left out.

    Two models with the same number have the same mesh, also when one is from KOTOR 1 and the other from KOTOR 2.
    """
    import hashlib

    import numpy as np

    a, x = g.read(name, "mdl"), g.read(name, "mdx")
    if not a:
        return None
    b = a[12:]
    todo, got, textures, triangles = [struct.unpack_from("<I", b, 40)[0]], [], set(), 0
    while todo:
        p = todo.pop()
        kind = struct.unpack_from("<H", b, p)[0]
        k, many = struct.unpack_from("<II", b, p + 44)
        todo += [struct.unpack_from("<I", b, k + 4 * i)[0] for i in range(many)]
        if not kind & 0x20 or kind & 0x200 or kind & 0x800:
            continue
        m = p + 80
        if not b[m + 313]:
            continue
        count, = struct.unpack_from("<H", b, m + 304)
        size, _, at = struct.unpack_from("<III", b, m + 252)
        start, = struct.unpack_from("<I", b, m + (324 if g.name == "k1" else 332))
        if size and x and start + count * size <= len(x):
            q = np.frombuffer(x, np.uint8, count * size, start).reshape(count, size)[:, at : at + 12].copy().view("<f4")
            q = np.round(q, 3) + 0.0
            got.append(np.ascontiguousarray(q[np.lexsort(q.T)]).tobytes())
            triangles += struct.unpack_from("<I", b, m + 12)[0]
            textures.add(b[m + 88 : m + 120].split(b"\0")[0].decode("latin1").lower())
    return {"mesh": hashlib.sha1(b"".join(sorted(got))).hexdigest()[:8], "triangles": triangles, "textures": sorted(textures)}
