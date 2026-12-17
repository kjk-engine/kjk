"""Readers for KOTOR's resource archives: KEY with its BIF files, ERF and RIM.

The module reads a KOTOR 1 or KOTOR 2 install with the same precedence as the
game and kjk (docs/VFS.md), from lowest to highest priority:

1. the BIF archives that chitin.key lists;
2. the texture pack (TexturePacks/swpc_tex_tpa.erf);
3. patch.erf (KOTOR 1 only);
4. the Override folder.

Every function only reads. Nothing here writes into the install.
"""

from __future__ import annotations

import os
import struct
from dataclasses import dataclass
from pathlib import Path

# Resource type numbers, from the BioWare Aurora resource type list.
RESTYPES = {
    1: "bmp",
    3: "tga",
    4: "wav",
    6: "plt",
    7: "ini",
    10: "txt",
    2002: "mdl",
    2009: "nss",
    2010: "ncs",
    2012: "are",
    2013: "set",
    2014: "ifo",
    2015: "bic",
    2016: "wok",
    2017: "2da",
    2022: "txi",
    2023: "git",
    2025: "uti",
    2027: "utc",
    2029: "dlg",
    2030: "itp",
    2032: "utt",
    2033: "dds",
    2035: "uts",
    2036: "ltr",
    2037: "gff",
    2038: "fac",
    2040: "ute",
    2042: "utd",
    2044: "utp",
    2045: "dft",
    2046: "gic",
    2047: "gui",
    2051: "utm",
    2052: "dwk",
    2053: "pwk",
    2056: "jrl",
    2058: "utw",
    2060: "ssf",
    2064: "ndb",
    2065: "ptm",
    2066: "ptt",
    3000: "lyt",
    3001: "vis",
    3003: "pth",
    3004: "lip",
    3007: "tpc",
    3008: "mdx",
}
EXTENSIONS = {ext: code for code, ext in RESTYPES.items()}


def _resref(raw: bytes) -> str:
    return raw.split(b"\0", 1)[0].decode("ascii", "replace").lower()


@dataclass
class Entry:
    """One resource inside one archive or folder."""

    resref: str
    ext: str
    source: str
    path: Path
    offset: int = 0
    size: int = -1  # -1: the whole file

    def read(self) -> bytes:
        with open(self.path, "rb") as handle:
            if self.size < 0:
                return handle.read()
            handle.seek(self.offset)
            return handle.read(self.size)


def read_key(install: Path) -> list[Entry]:
    """Every resource that chitin.key lists, with its place inside its BIF."""
    key_path = install / "chitin.key"
    data = key_path.read_bytes()
    if data[:8] != b"KEY V1  ":
        raise ValueError(f"{key_path}: not a KEY V1 file")
    bif_count, key_count, file_table, key_table = struct.unpack_from("<4I", data, 8)
    bifs: list[Path] = []
    for index in range(bif_count):
        _size, name_offset, name_size, _drives = struct.unpack_from(
            "<IIHH", data, file_table + index * 12
        )
        name = data[name_offset : name_offset + name_size].split(b"\0", 1)[0]
        bifs.append(install / name.decode("ascii").replace("\\", os.sep))
    # Read each BIF's table of contents once.
    tables: dict[int, dict[int, tuple[int, int]]] = {}

    def table(bif_index: int) -> dict[int, tuple[int, int]]:
        if bif_index not in tables:
            with open(bifs[bif_index], "rb") as handle:
                head = handle.read(20)
                if head[:8] != b"BIFFV1  ":
                    raise ValueError(f"{bifs[bif_index]}: not a BIFF V1 file")
                var_count, _fixed_count, var_offset = struct.unpack_from("<3I", head, 8)
                handle.seek(var_offset)
                raw = handle.read(var_count * 16)
            entries = {}
            for row in range(var_count):
                res_id, offset, size, _type = struct.unpack_from("<4I", raw, row * 16)
                entries[res_id & 0xFFFFF] = (offset, size)
            tables[bif_index] = entries
        return tables[bif_index]

    entries: list[Entry] = []
    for index in range(key_count):
        raw_name = data[key_table + index * 22 : key_table + index * 22 + 16]
        restype, res_id = struct.unpack_from("<HI", data, key_table + index * 22 + 16)
        ext = RESTYPES.get(restype)
        if ext is None:
            continue
        bif_index = res_id >> 20
        offset, size = table(bif_index).get(res_id & 0xFFFFF, (0, 0))
        entries.append(
            Entry(_resref(raw_name), ext, f"bif:{bifs[bif_index].name}", bifs[bif_index], offset, size)
        )
    return entries


def read_erf(path: Path) -> list[Entry]:
    """Every resource of an ERF, MOD or SAV archive."""
    with open(path, "rb") as handle:
        head = handle.read(160)
        if head[:4] not in (b"ERF ", b"MOD ", b"SAV ", b"HAK "):
            raise ValueError(f"{path}: not an ERF archive")
        (_langs, _loc_size, count, _loc_offset, key_offset, res_offset) = struct.unpack_from(
            "<6I", head, 8
        )
        handle.seek(key_offset)
        keys = handle.read(count * 24)
        handle.seek(res_offset)
        places = handle.read(count * 8)
    entries = []
    for index in range(count):
        raw_name = keys[index * 24 : index * 24 + 16]
        _res_id, restype, _unused = struct.unpack_from("<IHH", keys, index * 24 + 16)
        offset, size = struct.unpack_from("<II", places, index * 8)
        ext = RESTYPES.get(restype)
        if ext is None:
            continue
        entries.append(Entry(_resref(raw_name), ext, f"erf:{path.name}", path, offset, size))
    return entries


def read_rim(path: Path) -> list[Entry]:
    """Every resource of a RIM archive."""
    with open(path, "rb") as handle:
        head = handle.read(24)
        if head[:8] != b"RIM V1.0":
            raise ValueError(f"{path}: not a RIM V1.0 archive")
        count, key_offset = struct.unpack_from("<II", head, 12)
        if key_offset == 0:
            key_offset = 120
        handle.seek(key_offset)
        keys = handle.read(count * 32)
    entries = []
    for index in range(count):
        raw_name = keys[index * 32 : index * 32 + 16]
        restype, _res_id, offset, size = struct.unpack_from("<4I", keys, index * 32 + 16)
        ext = RESTYPES.get(restype)
        if ext is None:
            continue
        entries.append(Entry(_resref(raw_name), ext, f"rim:{path.name}", path, offset, size))
    return entries


def read_folder(path: Path, source: str) -> list[Entry]:
    """Every file of a folder and its subfolders whose extension is a known type."""
    entries = []
    if not path.is_dir():
        return entries
    for root, _dirs, files in os.walk(path):
        for name in files:
            stem, dot, ext = name.rpartition(".")
            if not dot or ext.lower() not in EXTENSIONS:
                continue
            entries.append(Entry(stem.lower(), ext.lower(), source, Path(root) / name))
    return entries


def _find_child(folder: Path, name: str) -> Path | None:
    """A child of a folder, found without regard to letter case."""
    if not folder.is_dir():
        return None
    for child in folder.iterdir():
        if child.name.lower() == name.lower():
            return child
    return None


class Install:
    """A KOTOR install, read with the game's precedence."""

    def __init__(self, root: Path, texture_pack: str = "swpc_tex_tpa.erf"):
        self.root = Path(root)
        self.layers: list[tuple[str, dict[tuple[str, str], Entry]]] = []
        self._add("key", read_key(self.root))
        packs = _find_child(self.root, "TexturePacks")
        pack = _find_child(packs, texture_pack) if packs else None
        if pack:
            self._add("texture pack", read_erf(pack))
        patch = _find_child(self.root, "patch.erf")
        if patch:
            self._add("patch.erf", read_erf(patch))
        override = _find_child(self.root, "override")
        if override:
            self._add("override", read_folder(override, "override"))

    def _add(self, name: str, entries: list[Entry]) -> None:
        table: dict[tuple[str, str], Entry] = {}
        for entry in entries:
            table[(entry.resref, entry.ext)] = entry
        self.layers.append((name, table))

    def find(self, resref: str, ext: str) -> Entry | None:
        """The resource that wins, or None."""
        key = (resref.lower(), ext.lower())
        for _name, table in reversed(self.layers):
            if key in table:
                return table[key]
        return None

    def all_copies(self, resref: str, ext: str) -> list[Entry]:
        """Every copy of the resource, from lowest to highest priority."""
        key = (resref.lower(), ext.lower())
        return [table[key] for _name, table in self.layers if key in table]
