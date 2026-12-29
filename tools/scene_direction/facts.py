"""Extracts scene facts, area layouts, recordings lists, and job manifests from KOTOR and KOTOR II.

    python facts.py [--game tsl|k1|both] [--module M] [--dlg D] [--out DIR]
                    [--lines-dir DIR] [--limits FILE] [--count-only]

Reads the game installs and their baseline mods (K1CP for KOTOR, TSLRCM for KOTOR II)
using the exact VFS precedence of the engine (docs/VFS.md, FORMAT.md chapter 2).
Writes all game-derived output outside the repository (default: ~/kjk-scenes).
"""
from __future__ import annotations

import argparse
import collections
import hashlib
import json
import math
import os
import re
import struct
import sys
import unicodedata
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Iterator, Sequence

from script_moves import Prototype, moves_of, parse_prototype, settle

# ---------------------------------------------------------------------------
# Default paths & constants
# ---------------------------------------------------------------------------

DEFAULT_K1_BASE = (
    Path.home()
    / "Library/Application Support/Steam/steamapps/common/swkotor/"
    "Knights of the Old Republic.app/Contents/Assets"
)
DEFAULT_K1_OVERLAY = (
    Path.home()
    / "Library/Caches/kjk/vpatch-v2/4a/"
    "4a8baf1d552df7965441b487f436f988a4097833f52b35171f2ac9f50267413b/files"
)
DEFAULT_TSL_BASE = (
    Path.home()
    / "Library/Application Support/Steam/steamapps/common/"
    "Knights of the Old Republic II/KOTOR2.app/Contents/GameData"
)
DEFAULT_TSL_OVERLAY = (
    Path.home()
    / "Library/Application Support/Steam/steamapps/workshop/content/208580/485537937"
)
DEFAULT_OUT_DIR = Path.home() / "kjk-scenes"

# Odyssey resource type IDs (crates/fmt_odyssey/src/restype.rs)
RES_WAV = 4
RES_BMU = 8
RES_NSS = 2009
RES_NCS = 2010
RES_ARE = 2012
RES_2DA = 2017
RES_GIT = 2023
RES_UTC = 2027
RES_DLG = 2029
RES_UTD = 2042
RES_UTP = 2044

EXT_TO_RES = {
    ".wav": RES_WAV,
    ".bmu": RES_BMU,
    ".mp3": RES_BMU,
    ".nss": RES_NSS,
    ".ncs": RES_NCS,
    ".are": RES_ARE,
    ".2da": RES_2DA,
    ".git": RES_GIT,
    ".utc": RES_UTC,
    ".dlg": RES_DLG,
    ".utd": RES_UTD,
    ".utp": RES_UTP,
}

SOUND_FOLDERS = ("streamwaves", "streamvoice", "streamsounds")

BASELINE_COUNTS = {
    "tsl": {
        "voiced_convs": 707,
        "voiced_lines": 16334,
        "unique_recordings": 14442,
        "unvoiced_lines": 4675,
    },
    "k1": {
        "voiced_convs": 695,
        "voiced_lines": 15121,
        "unique_recordings": 12879,
        "unvoiced_lines": 4628,
    },
}

SLUG_RE = re.compile(r"^[a-z][a-z0-9_]{0,47}$")
VALID_LIMITS = {
    "left_hand_missing",
    "right_hand_missing",
    "no_hands",
    "no_legs",
    "blind",
    "face_hidden",
    "face_does_not_move",
    "wounded",
    "bound",
}
VALID_AFFORDANCES = {
    "stand",
    "sit_chair",
    "sit_floor",
    "lean_wall",
    "lean_rail",
    "work_surface",
    "prop_surface",
    "doorway",
    "console",
}

NOISES = set(
    "ahem beep chuckle chuckles click cough coughs cries gasp gasps groan groans growl grunt grunts gulp hic laugh laughs moan pause "
    "scoff shock shrug sigh sighs sniff snort sob sobs wheeze whisper whispers whistle yawn yawns".split()
)

# ---------------------------------------------------------------------------
# Character tables (companions, major opponents, canonical slugs)
# ---------------------------------------------------------------------------

TSL_COMPANIONS = {
    "kreia",
    "atton",
    "bao_dur",
    "t3_m4",
    "hk_47",
    "handmaiden",
    "disciple",
    "visas",
    "mira",
    "hanharr",
    "g0_t0",
    "mandalore",
}

K1_COMPANIONS = {
    "bastila",
    "carth",
    "mission",
    "zaalbar",
    "t3_m4",
    "canderous",
    "juhani",
    "jolee",
    "hk_47",
}

MAIN_OPPONENTS = {
    "k1": {"malak", "calo_nord", "saul_karath", "darth_bandon", "uthar_wynn", "yuthura"},
    "tsl": {"kreia", "sion", "nihilus", "atris", "vrook", "kavar", "zez_kai_ell", "hk_50", "azkul", "vaklu"},
}

# Canonical character mapping from raw speaker tags / display names / DLG prefixes.
_CHAR_ALIASES: dict[str, str] = {
    # TSL companions & main characters
    "kreia": "kreia",
    "darth_traya": "kreia",
    "traya": "kreia",
    "p_kreia": "kreia",
    "n_kreia": "kreia",
    "krealone": "kreia",
    "kreiaend": "kreia",
    "kreiaevil": "kreia",
    "kreiare": "kreia",
    "kreiatch": "kreia",
    "kreiavoi": "kreia",
    "kreatris": "kreia",
    "atton": "atton",
    "atton_rand": "atton",
    "p_atton": "atton",
    "attpazzak": "atton",
    "attoncrash": "atton",
    "attond": "atton",
    "attondem": "atton",
    "attonend": "atton",
    "attonpre": "atton",
    "attontmp": "atton",
    "baodur": "bao_dur",
    "bao_dur": "bao_dur",
    "p_bao_dur": "bao_dur",
    "p_baodur": "bao_dur",
    "232bdur": "bao_dur",
    "901bao": "bao_dur",
    "handmaiden": "handmaiden",
    "brianna": "handmaiden",
    "p_handmaiden": "handmaiden",
    "disciple": "disciple",
    "mical": "disciple",
    "p_disciple": "disciple",
    "disc_enc": "disciple",
    "discadm": "disciple",
    "discend": "disciple",
    "visas": "visas",
    "visas_marr": "visas",
    "visasmarr": "visas",
    "p_visasmarr": "visas",
    "p_visas": "visas",
    "852sacri": "visas",
    "c_852sacri": "visas",
    "visasend": "visas",
    "visasface": "visas",
    "mira": "mira",
    "p_mira": "mira",
    "mirademo": "mira",
    "miraend": "mira",
    "miratch": "mira",
    "hanharr": "hanharr",
    "p_hanharr": "hanharr",
    "g0t0": "g0_t0",
    "g0_t0": "g0_t0",
    "goto": "g0_t0",
    "p_g0t0": "g0_t0",
    "p_goto": "g0_t0",
    "gotoholo": "g0_t0",
    "gotovoic": "g0_t0",
    "gotoucieka": "g0_t0",
    "g0t0hk47": "g0_t0",
    "mand": "mandalore",
    "mandalore": "mandalore",
    "p_mand": "mandalore",
    "p_mandalore": "mandalore",
    "mandbark": "mandalore",
    "mandlook": "mandalore",
    "hk47": "hk_47",
    "hk_47": "hk_47",
    "p_hk47": "hk_47",
    "hk47temp": "hk_47",
    "hk47hk51": "hk_47",
    "hk50": "hk_50",
    "hk_50": "hk_50",
    "hk50ambush": "hk_50",
    "hk50com2": "hk_50",
    "hk50cut": "hk_50",
    "hk50cut2": "hk_50",
    "hk50dr": "hk_50",
    "hk50mun": "hk_50",
    "hk50rea": "hk_50",
    "hk50shoot": "hk_50",
    "t3m4": "t3_m4",
    "t3_m4": "t3_m4",
    "p_t3m4": "t3_m4",
    "t3": "t3_m4",
    "t3m3": "t3_m4",
    "610t3greet": "t3_m4",
    "vrook": "vrook",
    "master_vrook": "vrook",
    "vrook_lamar": "vrook",
    "atris": "atris",
    "atriscs1": "atris",
    "atriscs3": "atris",
    "atrissis": "atris",
    "zezkaiel": "zez_kai_ell",
    "zez_kai_ell": "zez_kai_ell",
    "zez_kai": "zez_kai_ell",
    "zezkaiell": "zez_kai_ell",
    "master_zez_kai_ell": "zez_kai_ell",
    "sion": "sion",
    "darth_sion": "sion",
    "kavar": "kavar",
    "master_kavar": "kavar",
    "nihilus": "nihilus",
    "darth_nihilus": "nihilus",
    # K1 companions & main characters
    "bastila": "bastila",
    "bastila_shan": "bastila",
    "p_bastila": "bastila",
    "unk44_evilbast2": "bastila",
    "unk44_evilbastila": "bastila",
    "carth": "carth",
    "carth_onasi": "carth",
    "p_carth": "carth",
    "carthend": "carth",
    "carthforward": "carth",
    "mission": "mission",
    "mission_vao": "mission",
    "p_mission": "mission",
    "zaalbar": "zaalbar",
    "p_zaalbar": "zaalbar",
    "cand": "canderous",
    "canderous": "canderous",
    "canderous_ordo": "canderous",
    "p_cand": "canderous",
    "tar03_cand031": "canderous",
    "tar03_cand033": "canderous",
    "lev40_cand_dlg": "canderous",
    "lev40_candtrig": "canderous",
    "rulan_cand": "canderous",
    "juhani": "juhani",
    "p_juhani": "juhani",
    "jolee": "jolee",
    "jolee_bindo": "jolee",
    "p_jolee": "jolee",
    "malak": "malak",
    "darth_malak": "malak",
    "k_sta_darthmalak": "malak",
    "darthmalak400": "malak",
    "calo": "calo_nord",
    "calo_nord": "calo_nord",
    "calonord": "calo_nord",
    "calo082": "calo_nord",
    "saul": "saul_karath",
    "saul_karath": "saul_karath",
    "admiral_karath": "saul_karath",
    "admiral_saul_kar": "saul_karath",
    "admiral_saul_karath": "saul_karath",
    "lev40_saul402": "saul_karath",
    "saulkarath402": "saul_karath",
    "bandon": "darth_bandon",
    "darth_bandon": "darth_bandon",
    "yuthura": "yuthura",
    "yuthura_ban": "yuthura",
    "dan13_yuthura": "yuthura",
    "kor33_yuthura": "yuthura",
    "trask": "trask",
    "trask_ulgo": "trask",
}

# Patterns matching TSL/K1 module-prefixed tags/dlgs for major characters
_CHAR_PATTERNS: list[tuple[re.Pattern[str], str]] = [
    (re.compile(r"(?:^|_)(?:kreia|traya|krealone)(?:$|_|\d)"), "kreia"),
    (re.compile(r"(?:^\d{3})kreia"), "kreia"),
    (re.compile(r"(?:^\d{3}|^|_)atton(?:$|_|\d)"), "atton"),
    (re.compile(r"(?:^\d{3}|^|_)bao_?dur(?:$|_|\d)"), "bao_dur"),
    (re.compile(r"(?:^\d{3}|^|_)(?:handmaiden|brianna|handm)(?:$|_|\d)"), "handmaiden"),
    (re.compile(r"(?:^\d{3}|^|_)(?:disciple|disci|disc\d|mical)(?:$|_|\d)"), "disciple"),
    (re.compile(r"(?:^\d{3}|^|_)visas(?:marr)?(?:$|_|\d)"), "visas"),
    (re.compile(r"(?:^\d{3}|^|_)mira(?:$|_|\d)"), "mira"),
    (re.compile(r"(?:^\d{3}|^|_)hanharr(?:$|_|\d)"), "hanharr"),
    (re.compile(r"(?:^\d{3}|^|_)(?:g0_?t0|goto)(?:$|_|\d|cut)"), "g0_t0"),
    (re.compile(r"(?:^\d{3}|^|_)mand(?:alore)?(?:$|_|\d)"), "mandalore"),
    (re.compile(r"(?:^\d{3}|^|_)hk_?47(?:$|_|\d)"), "hk_47"),
    (re.compile(r"(?:^\d{3}|^|_)hk_?50(?:$|_|\d)"), "hk_50"),
    (re.compile(r"(?:^\d{3}|^|_)t3_?m4(?:$|_|\d)"), "t3_m4"),
    (re.compile(r"(?:^\d{3}|^|_)vrook(?:$|_|\d)"), "vrook"),
    (re.compile(r"(?:^\d{3}|^|_)(?:atris|atrend)(?:$|_|\d)"), "atris"),
    (re.compile(r"(?:^\d{3}|^|_)zez_?kai(?:_?ell?)?(?:$|_|\d)"), "zez_kai_ell"),
    (re.compile(r"(?:^\d{3}|^|_)sion(?:$|_|\d|cut)"), "sion"),
    (re.compile(r"(?:^\d{3}|^|_)kavar(?:$|_|\d)"), "kavar"),
    (re.compile(r"(?:^\d{3}|^|_)nihil(?:us)?(?:$|_|\d)"), "nihilus"),
    (re.compile(r"(?:^|_)(?:bastila|hbas)(?:$|_|\d)"), "bastila"),
    (re.compile(r"(?:^|_)(?:carth|hcar)(?:$|_|\d)"), "carth"),
    (re.compile(r"(?:^|_)(?:mission|hmis)(?:$|_|\d)"), "mission"),
    (re.compile(r"(?:^|_)(?:zaalbar|hzaa)(?:$|_|\d)"), "zaalbar"),
    (re.compile(r"(?:^|_)(?:canderous|hcan)(?:$|_|\d)"), "canderous"),
    (re.compile(r"(?:^|_)(?:juhani|hjuh)(?:$|_|\d)"), "juhani"),
    (re.compile(r"(?:^|_)(?:jolee|hjol)(?:$|_|\d)"), "jolee"),
    (re.compile(r"(?:^|_)(?:hk_?47|hhkd)(?:$|_|\d)"), "hk_47"),
    (re.compile(r"(?:^|_)(?:t3_?m4|ht3m)(?:$|_|\d)"), "t3_m4"),
    (re.compile(r"(?:^|_)malak(?:$|_|\d)"), "malak"),
]

# Story ordering hints for job manifests
TSL_MODULE_ORDER = [
    "001ebo", "002ebo", "101per", "102per", "103per", "104per", "105per", "106per", "107per",
    "003ebo", "004ebo", "005ebo", "006ebo", "007ebo",
    "201tel", "202tel", "203tel", "204tel", "205tel", "207tel", "208tel", "209tel", "211tel",
    "220tel", "221tel", "222tel", "231tel", "232tel", "233tel", "261tel", "262tel", "298tel", "299tel",
    "301nar", "302nar", "303nar", "304nar", "305nar", "306nar", "351nar", "352nar", "371nar",
    "401dxn", "402dxn", "403dxn", "404dxn", "410dxn", "411dxn", "421dxn",
    "501ond", "502ond", "503ond", "504ond", "505ond", "506ond", "510ond", "511ond", "512ond",
    "601dan", "602dan", "603dan", "604dan", "605dan", "610dan", "650dan",
    "701kor", "702kor", "710kor", "711kor",
    "851nih", "852nih", "853nih",
    "901mal", "902mal", "903mal", "904mal", "905mal", "906mal", "907mal",
    "global",
]

K1_MODULE_ORDER = [
    "end_m01aa", "end_m01ab",
    "tar_m02aa", "tar_m02ab", "tar_m02ac", "tar_m02ad", "tar_m02ae", "tar_m02af",
    "tar_m03aa", "tar_m03ab", "tar_m03ad", "tar_m03ae", "tar_m03af", "tar_m03mg",
    "tar_m04aa", "tar_m05aa", "tar_m08aa", "tar_m09aa", "tar_m09ab",
    "tar_m10aa", "tar_m10ab", "tar_m10ac", "tar_m11aa", "tar_m11ab",
    "ebo_m12aa", "ebo_m40aa", "ebo_m40ad", "ebo_m41aa", "ebo_m46ab",
    "danm13", "danm14aa", "danm14ab", "danm14ac", "danm14ad", "danm14ae", "danm15", "danm16",
    "tat_m17aa", "tat_m17ab", "tat_m17ac", "tat_m17ad", "tat_m17ae", "tat_m17af", "tat_m17ag", "tat_m17mg",
    "tat_m18aa", "tat_m18ab", "tat_m18ac", "tat_m20aa",
    "kas_m22aa", "kas_m22ab", "kas_m23aa", "kas_m23ab", "kas_m23ac", "kas_m23ad",
    "kas_m24aa", "kas_m25aa",
    "manm26aa", "manm26ab", "manm26ac", "manm26ad", "manm26ae", "manm26mg",
    "manm27aa", "manm28aa", "manm28ab", "manm28ac", "manm28ad",
    "lev_m40aa", "lev_m40ab", "lev_m40ac", "lev_m40ad",
    "korr_m33aa", "korr_m33ab", "korr_m34aa", "korr_m35aa", "korr_m36aa", "korr_m37aa",
    "korr_m38aa", "korr_m38ab", "korr_m39aa",
    "unk_m41aa", "unk_m41ab", "unk_m41ac", "unk_m41ad", "unk_m42aa", "unk_m43aa", "unk_m44aa", "unk_m44ab",
    "sta_m45aa", "sta_m45ab", "sta_m45ac", "sta_m45ad",
    "global",
]

# ---------------------------------------------------------------------------
# Slug & text helpers
# ---------------------------------------------------------------------------


def make_slug(raw: str, prefix: str = "x", max_len: int = 48) -> str:
    """Turn any string into a valid schema Slug: ^[a-z][a-z0-9_]{0,47}$."""
    s = strip_accents(raw or "").lower()
    s = re.sub(r"[^a-z0-9]+", "_", s).strip("_")
    if not s:
        s = prefix
    if not s[0].isalpha():
        s = f"{prefix}_{s}"
    s = s[:max_len].rstrip("_")
    if not s or not s[0].isalpha():
        s = prefix
    return s


def strip_accents(text: str) -> str:
    """Remove diacritics while preserving word boundaries ('Naïve' -> 'Naive')."""
    if not text:
        return ""
    repl = {
        "ß": "ss",
        "æ": "ae",
        "Æ": "AE",
        "œ": "oe",
        "Œ": "OE",
        "ø": "o",
        "Ø": "O",
        "ł": "l",
        "Ł": "L",
        "’": "'",
        "‘": "'",
        "“": '"',
        "”": '"',
        "–": "-",
        "—": "-",
        "…": "...",
    }
    for k, v in repl.items():
        if k in text:
            text = text.replace(k, v)
    nfkd = unicodedata.normalize("NFKD", text)
    return "".join(ch for ch in nfkd if not unicodedata.combining(ch))


def canonical_character(
    tag: str = "",
    display_name: str = "",
    dlg_name: str = "",
    template: str = "",
    game: str = "",
) -> str:
    """Map a speaker tag / display name / DLG name to a canonical character slug."""
    candidates = [
        tag.strip().lower(),
        make_slug(display_name, "c") if display_name.strip() else "",
        template.strip().lower(),
        dlg_name.strip().lower(),
    ]
    for raw in candidates:
        if not raw:
            continue
        clean = re.sub(r"[^a-z0-9_]+", "_", strip_accents(raw)).strip("_")
        if clean in _CHAR_ALIASES:
            return _CHAR_ALIASES[clean]
        # Strip leading n_/p_/c_/g_ prefixes used by templates
        stripped = re.sub(r"^(?:n_|p_|c_|g_|k_)", "", clean)
        if stripped in _CHAR_ALIASES:
            return _CHAR_ALIASES[stripped]
    # Try regex patterns on display_name, tag, template, dlg_name
    for raw in (display_name, tag, template, dlg_name):
        if not raw:
            continue
        low = strip_accents(raw).lower().strip()
        low_u = re.sub(r"[^a-z0-9]+", "_", low).strip("_")
        for pat, canon in _CHAR_PATTERNS:
            if pat.search(low_u):
                if canon == "handmaiden" and ("sister" in low_u or re.search(r"handm\d|handmaiden\d|handmaiden_\d", low_u)):
                    continue
                # Avoid false match on "canderous" in TSL vs "mandalore"
                if canon == "canderous" and game == "tsl":
                    return "mandalore"
                return canon
    # Fallback to display name or tag or dlg_name
    best = display_name.strip() or tag.strip() or template.strip() or dlg_name.strip() or "speaker"
    return make_slug(best, "c")


# ---------------------------------------------------------------------------
# Binary format parsers: TLK, GFF, 2DA, Archive (KEY/BIF/ERF/MOD/RIM), WAV, NCS
# ---------------------------------------------------------------------------


def _cstr(raw: bytes) -> str:
    return raw.split(b"\0", 1)[0].decode("latin1")


@dataclass(frozen=True)
class LocString:
    strref: int  # signed int32; -1 means no TLK entry
    substrings: tuple[tuple[int, str], ...]


class TlkTable:
    """Reads strings and sound resrefs from dialog.tlk."""

    def __init__(self, path: Path | None = None, raw: bytes | None = None):
        if raw is None:
            raw = path.read_bytes() if path and path.exists() else b""
        self.raw = raw
        if len(self.raw) >= 20 and self.raw[:4] == b"TLK ":
            self.count, self.start = struct.unpack_from("<II", self.raw, 12)
        else:
            self.count, self.start = 0, 0

    def __getitem__(self, strref: int) -> tuple[str, str]:
        if not isinstance(strref, int) or not (0 <= strref < self.count):
            return "", ""
        entry_off = 20 + 40 * strref
        if entry_off + 40 > len(self.raw):
            return "", ""
        _, sound, _, _, start, length, _ = struct.unpack_from("<I16sIIIIf", self.raw, entry_off)
        abs_start = self.start + start
        if length == 0 or abs_start >= len(self.raw):
            text = ""
        else:
            text = self.raw[abs_start : abs_start + length].decode("cp1252", "replace")
        return text, _cstr(sound).lower()


def resolve_locstring(
    loc: Any,
    tlk: TlkTable,
    *,
    allow_inline: bool = True,
) -> tuple[str, str]:
    """Resolve a LocString (or int strref) to (text, tlk_sound_resref)."""
    if isinstance(loc, int):
        return tlk[loc] if loc >= 0 else ("", "")
    if not isinstance(loc, LocString):
        return "", ""
    if loc.strref >= 0 and loc.strref != 0xFFFFFFFF:
        text, sound = tlk[loc.strref]
        if text or sound or not allow_inline:
            return text, sound
    if allow_inline and loc.substrings:
        # Prefer English male (0) or female (1), else first non-empty
        for lang_id in (0, 1):
            for lid, txt in loc.substrings:
                if lid == lang_id and txt:
                    return txt, ""
        for _, txt in loc.substrings:
            if txt:
                return txt, ""
    return "", ""


def parse_gff(raw: bytes) -> dict[str, Any]:
    """Parse a GFF V3.2/V2.0 binary file into nested Python dicts and lists."""
    if len(raw) < 56:
        raise ValueError("GFF too short")
    (
        struct_off,
        struct_cnt,
        field_off,
        field_cnt,
        label_off,
        label_cnt,
        data_off,
        data_len,
        fidx_off,
        fidx_len,
        lidx_off,
        lidx_len,
    ) = struct.unpack_from("<12I", raw, 8)

    names = [
        _cstr(raw[label_off + 16 * i : label_off + 16 * i + 16])
        for i in range(label_cnt)
    ]

    def read_field(i: int, depth: int) -> tuple[str, Any] | None:
        if i >= field_cnt:
            return None
        kind, label_idx, val_u32 = struct.unpack_from("<III", raw, field_off + 12 * i)
        if label_idx >= label_cnt:
            return None
        label = names[label_idx]
        at = data_off + val_u32
        try:
            if kind == 0:
                val: Any = val_u32 & 0xFF
            elif kind == 1:
                val = struct.unpack("<b", struct.pack("<I", val_u32)[:1])[0]
            elif kind == 2:
                val = val_u32 & 0xFFFF
            elif kind == 3:
                val = struct.unpack("<h", struct.pack("<I", val_u32)[:2])[0]
            elif kind == 4:
                val = val_u32
            elif kind == 5:
                val = struct.unpack("<i", struct.pack("<I", val_u32))[0]
            elif kind == 6:
                val = struct.unpack_from("<Q", raw, at)[0]
            elif kind == 7:
                val = struct.unpack_from("<q", raw, at)[0]
            elif kind == 8:
                val = struct.unpack("<f", struct.pack("<I", val_u32))[0]
            elif kind == 9:
                val = struct.unpack_from("<d", raw, at)[0]
            elif kind == 10:
                slen = struct.unpack_from("<I", raw, at)[0]
                if val_u32 + 4 + slen > data_len:
                    return None
                val = raw[at + 4 : at + 4 + slen].decode("cp1252", "replace")
            elif kind == 11:
                slen = raw[at]
                if val_u32 + 1 + slen > data_len:
                    return None
                val = raw[at + 1 : at + 1 + slen].decode("latin1")
            elif kind == 12:
                total, strref, sub_cnt = struct.unpack_from("<IiI", raw, at)
                if val_u32 + 4 + total > data_len:
                    return None
                p = at + 12
                subs: list[tuple[int, str]] = []
                for _ in range(min(sub_cnt, 64)):
                    if p + 8 > at + 4 + total:
                        break
                    lang, slen = struct.unpack_from("<II", raw, p)
                    if p + 8 + slen > at + 4 + total:
                        break
                    subs.append((lang, raw[p + 8 : p + 8 + slen].decode("cp1252", "replace")))
                    p += 8 + slen
                val = LocString(strref=strref, substrings=tuple(subs))
            elif kind == 13:
                vlen = struct.unpack_from("<I", raw, at)[0]
                if val_u32 + 4 + vlen > data_len:
                    return None
                val = raw[at + 4 : at + 4 + vlen]
            elif kind == 14:
                val = read_struct(val_u32, depth + 1)
            elif kind == 15:
                if val_u32 + 4 > lidx_len:
                    return None
                l_at = lidx_off + val_u32
                cnt = struct.unpack_from("<I", raw, l_at)[0]
                if val_u32 + 4 + cnt * 4 > lidx_len:
                    return None
                indices = struct.unpack_from(f"<{cnt}I", raw, l_at + 4)
                val = [read_struct(s_idx, depth + 1) for s_idx in indices]
            elif kind == 16:
                val = struct.unpack_from("<4f", raw, at)
            elif kind == 17:
                val = struct.unpack_from("<3f", raw, at)
            elif kind == 18:
                slen = struct.unpack_from("<I", raw, at)[0]
                val = struct.unpack_from("<I", raw, at + 4)[0] if slen == 4 else None
            else:
                val = None
        except (struct.error, IndexError):
            return None
        return label, val

    def read_struct(i: int, depth: int) -> dict[str, Any]:
        if depth > 64 or i >= struct_cnt:
            return {}
        _, data_or_idx, count = struct.unpack_from("<3I", raw, struct_off + 12 * i)
        if count == 0:
            return {}
        if count == 1:
            indices = (data_or_idx,)
        else:
            if data_or_idx + count * 4 > fidx_len:
                return {}
            indices = struct.unpack_from(f"<{count}I", raw, fidx_off + data_or_idx)
        out: dict[str, Any] = {}
        for fi in indices:
            res = read_field(fi, depth)
            if res is not None:
                out[res[0]] = res[1]
        return out

    return read_struct(0, 0)


class TwoDa:
    """Binary 2DA V2.b table reader."""

    def __init__(self, columns: list[str], rows: list[list[str | None]]):
        self.columns = columns
        self.col_map = {c.lower(): idx for idx, c in enumerate(columns)}
        self.rows = rows

    def get(self, row_idx: int, col_name: str) -> str | None:
        ci = self.col_map.get(col_name.lower())
        if ci is None or not (0 <= row_idx < len(self.rows)):
            return None
        return self.rows[row_idx][ci]

    def row_dict(self, row_idx: int) -> dict[str, str | None]:
        if not (0 <= row_idx < len(self.rows)):
            return {}
        return {c: self.rows[row_idx][i] for i, c in enumerate(self.columns)}


def parse_2da(raw: bytes) -> TwoDa:
    """Parse a binary 2DA V2.b file."""
    sig = b"2DA V2.b\n"
    if not raw.startswith(sig):
        raise ValueError("Not a 2DA V2.b file")
    at = len(sig)
    columns: list[str] = []
    n = len(raw)
    while at < n:
        end = at
        while end < n and raw[end] not in (9, 0):
            end += 1
        if end == at:
            at = end + 1
            break
        columns.append(raw[at:end].decode("latin1"))
        at = end + 1
    row_count = struct.unpack_from("<I", raw, at)[0]
    at += 4
    for _ in range(row_count):
        while at < n and raw[at] not in (9, 0):
            at += 1
        at += 1
    num_cols = len(columns)
    cell_count = row_count * num_cols
    offsets_end = at + cell_count * 2
    offsets = struct.unpack_from(f"<{cell_count}H", raw, at)
    data = raw[offsets_end + 2 :]
    rows: list[list[str | None]] = []
    for r in range(row_count):
        row_vals: list[str | None] = []
        base_i = r * num_cols
        for c in range(num_cols):
            off = offsets[base_i + c]
            z = data.find(b"\0", off)
            val = data[off : z if z != -1 else len(data)].decode("cp1252", "replace")
            row_vals.append(None if not val or val == "****" else val)
        rows.append(row_vals)
    return TwoDa(columns, rows)


def iter_archive(path: Path) -> Iterator[tuple[str, int, bytes]]:
    """Yield (resref_lower, restype, raw_bytes) for every entry in an ERF, MOD, or RIM file."""
    raw = path.read_bytes()
    head = raw[:4]
    if head == b"RIM ":
        count, start = struct.unpack_from("<II", raw, 12)
        for i in range(count):
            name, kind, _, at, length = struct.unpack_from("<16sIIII", raw, start + 32 * i)
            yield _cstr(name).lower(), kind & 0xFFFF, raw[at : at + length]
    elif head in (b"ERF ", b"MOD "):
        count = struct.unpack_from("<I", raw, 16)[0]
        names_off, places_off = struct.unpack_from("<II", raw, 24)
        for i in range(count):
            name, _, kind, _ = struct.unpack_from("<16sIHH", raw, names_off + 24 * i)
            at, length = struct.unpack_from("<II", raw, places_off + 8 * i)
            yield _cstr(name).lower(), kind, raw[at : at + length]


# ---------------------------------------------------------------------------
# Pure-Python WAV / MP3 duration (mirrors crates/fmt_odyssey/src/wav.rs)
# ---------------------------------------------------------------------------

_MPEG1_KBPS = (0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320)
_MPEG2_KBPS = (0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160)
_MPEG_RATES = (44100, 48000, 32000)


def _mp3_frame(data: bytes, at: int) -> tuple[int, int, int] | None:
    if at + 4 > len(data):
        return None
    a, b, c = data[at], data[at + 1], data[at + 2]
    if a != 0xFF or (b & 0xE0) != 0xE0 or ((b >> 1) & 3) != 1:
        return None
    version = (b >> 3) & 3
    br_idx = c >> 4
    sr_idx = (c >> 2) & 3
    pad = (c >> 1) & 1
    if version == 1 or br_idx == 0 or br_idx == 15 or sr_idx == 3:
        return None
    mpeg1 = version == 3
    kbps = (_MPEG1_KBPS if mpeg1 else _MPEG2_KBPS)[br_idx]
    shift = 0 if version == 3 else (1 if version == 2 else 2)
    rate = _MPEG_RATES[sr_idx] >> shift
    samples, scale = (1152, 144) if mpeg1 else (576, 72)
    frame_len = (scale * kbps * 1000) // rate + pad
    if frame_len <= 4:
        return None
    return frame_len, samples, rate


def _mp3_duration_s(data: bytes) -> float | None:
    at = 0
    if data[:3] == b"ID3" and len(data) >= 10:
        size = ((data[6] & 0x7F) << 21) | ((data[7] & 0x7F) << 14) | ((data[8] & 0x7F) << 7) | (data[9] & 0x7F)
        at = 10 + size
    micros = 0
    frames = 0
    n = len(data)
    while at + 4 <= n:
        f = _mp3_frame(data, at)
        if f is not None:
            flen, samples, rate = f
            micros += (samples * 1_000_000) // rate
            frames += 1
            at += flen
        else:
            at += 1
    return (micros / 1_000_000.0) if frames > 0 else None


def wav_duration_s(path: Path) -> float | None:
    """Measure duration in seconds of a KOTOR/TSL WAV or MP3 sound file."""
    try:
        raw = path.read_bytes()
    except OSError:
        return None
    if not raw:
        return None
    riff_pos = raw.find(b"RIFF", 0, 1024)
    if riff_pos == -1:
        return _mp3_duration_s(raw)
    data = raw[riff_pos:]
    if len(data) < 12 or data[8:12] != b"WAVE":
        return _mp3_duration_s(raw)
    at = 12
    fmt_tag = None
    channels = 0
    rate = 0
    bits = 0
    while at + 8 <= len(data):
        cid = data[at : at + 4]
        clen = struct.unpack_from("<I", data, at + 4)[0]
        body = at + 8
        if cid == b"fmt " and body + 16 <= len(data):
            fmt_tag, channels, rate = struct.unpack_from("<HHI", data, body)
            bits = struct.unpack_from("<H", data, body + 14)[0]
        elif cid == b"data":
            chunk = data[body : min(body + clen, len(data))]
            rest = data[body:]
            if fmt_tag == 0x55:
                return _mp3_duration_s(chunk)
            if rest[:3] == b"ID3" or _mp3_frame(rest, 0) is not None or clen == 0:
                d = _mp3_duration_s(rest)
                if d is not None:
                    return d
            if fmt_tag == 1 and channels > 0 and rate > 0 and bits > 0:
                frame_bytes = channels * ((bits + 7) // 8)
                return len(chunk) / (frame_bytes * rate) if frame_bytes > 0 else None
            if fmt_tag == 0x11 and channels > 0 and rate > 0:
                return (len(chunk) * 2.0) / (channels * rate)
            return None
        at = body + clen + (clen & 1)
    return None


# ---------------------------------------------------------------------------
# NWScript routine catalog & NCS bytecode inspector
# ---------------------------------------------------------------------------

_FALLBACK_ROUTINES_COMMON: dict[int, str] = {
    2: "ActionWait",
    3: "ActionStartConversation",
    4: "ActionPauseConversation",
    5: "ActionResumeConversation",
    6: "AssignCommand",
    7: "DelayCommand",
    20: "ActionMoveToLocation",
    21: "ActionMoveToObject",
    22: "ActionMoveAwayFromObject",
    25: "ActionPlayAnimation",
    26: "ActionOpenDoor",
    27: "ActionCloseDoor",
    28: "ActionOrientCamera",
    33: "ActionEquipItem",
    34: "ActionUnequipItem",
    35: "ActionAttack",
    39: "ActionJumpToObject",
    40: "ActionJumpToLocation",
    41: "ActionGiveItem",
    42: "ActionTakeItem",
    43: "ActionForceFollowObject",
    44: "ActionJumpToObject",
    58: "SetFacing",
    59: "SetFacingPoint",
    200: "GetObjectByTag",
    214: "JumpToLocation",
    215: "JumpToObject",
    224: "DestroyObject",
    243: "CreateObject",
    296: "SetGlobalBoolean",
    297: "SetGlobalNumber",
    298: "SetGlobalString",
    318: "GetWaypointByTag",
}

_NCS_CATEGORIES: list[tuple[str, tuple[str, ...]]] = [
    ("moves", ("ActionMoveToObject", "ActionForceMoveToObject", "ActionMoveToLocation", "ActionForceMoveToLocation", "ActionMoveAwayFromObject", "ActionForceFollowObject")),
    ("jumps", ("ActionJumpToObject", "ActionJumpToLocation", "JumpToObject", "JumpToLocation")),
    ("turns", ("SetFacing", "SetFacingPoint", "ActionOrientCamera", "SetLockOrientationInDialog")),
    ("animates", ("ActionPlayAnimation", "PlayAnimation")),
    ("equips", ("ActionEquipItem", "ActionUnequipItem", "ActionEquipMostDamagingMelee", "ActionEquipMostDamagingRanged")),
    ("hides_or_destroys", ("DestroyObject", "SetPlotFlag", "RemoveAvailableNPC", "RemovePartyMember", "ChangeToStandardFaction")),
    ("fades", ("SetGlobalFadeOut", "SetGlobalFadeIn", "HoldWorldFadeInForDialog")),
    ("pauses_conversation", ("ActionPauseConversation", "ActionResumeConversation")),
    ("starts_fight", ("ActionAttack", "ChangeToStandardFaction", "SetIsTemporaryEnemy", "GN_DetermineCombatRound", "DetermineCombatRound")),
    ("opens_door", ("ActionOpenDoor", "ActionCloseDoor", "SetLocked")),
    ("sets_global", ("SetGlobalBoolean", "SetGlobalNumber", "SetGlobalString", "SetLocalBoolean", "SetLocalNumber", "AddJournalQuestEntry")),
    ("gives_or_takes_item", ("CreateItemOnObject", "ActionGiveItem", "ActionTakeItem", "GivePlotXP", "GiveGoldToCreature")),
    ("starts_conversation", ("ActionStartConversation", "BeginConversation", "SpeakOneLinerConversation")),
    ("spawns_object", ("CreateObject", "SpawnAvailableNPC", "AddAvailableNPCByTemplate", "AddPartyMember")),
    ("plays_sound", ("PlaySound", "SoundObjectPlay", "SoundObjectStop", "MusicBackgroundChangeDay")),
]

_ROUTINE_TO_CATEGORY: dict[str, str] = {}
for _cat, _rnames in _NCS_CATEGORIES:
    for _rn in _rnames:
        _ROUTINE_TO_CATEGORY[_rn] = _cat


def parse_nwscript_routines(text: str) -> list[Prototype]:
    """Parse nwscript.nss prototypes in order to map ACTION routine ID -> name, result type and argument types."""
    # Remove // and /* */ comments while preserving quotes
    out_chars: list[str] = []
    i = 0
    n = len(text)
    in_str = False
    while i < n:
        c = text[i]
        if in_str:
            out_chars.append(c)
            if c == '"':
                in_str = False
            i += 1
        elif c == '"':
            in_str = True
            out_chars.append(c)
            i += 1
        elif c == "/" and i + 1 < n and text[i + 1] == "/":
            nl = text.find("\n", i)
            if nl == -1:
                break
            out_chars.append("\n")
            i = nl + 1
        elif c == "/" and i + 1 < n and text[i + 1] == "*":
            end = text.find("*/", i + 2)
            if end == -1:
                break
            out_chars.append(" ")
            i = end + 2
        else:
            out_chars.append(c)
            i += 1
    cleaned = "".join(out_chars)
    lines = [ln for ln in cleaned.splitlines() if not ln.lstrip().startswith("#define")]
    code = "\n".join(lines)
    # Split on top-level semicolons
    routines: list[Prototype] = []
    start = 0
    depth = 0
    in_str = False
    for idx, ch in enumerate(code):
        if ch == '"':
            in_str = not in_str
        elif not in_str:
            if ch in "([":
                depth += 1
            elif ch in ")]":
                depth -= 1
            elif ch == ";" and depth == 0:
                stmt = code[start:idx].strip()
                start = idx + 1
                if "(" in stmt:
                    head = stmt.split("(", 1)[0]
                    if "=" not in head and len(head.split()) >= 2:
                        routines.append(parse_prototype(stmt))
    return routines


def parse_ncs(raw: bytes, routines: list[Prototype] | None = None) -> dict[str, Any]:
    """Parse NCS V1.0 bytecode and return called routine names and string constants."""
    if len(raw) < 13 or raw[:8] != b"NCS V1.0" or raw[8] != 0x42:
        return {"actions": [], "strings": []}
    total_len = struct.unpack_from(">I", raw, 9)[0]
    end = min(len(raw), total_len)
    at = 13
    actions: list[str] = []
    strings: list[str] = []

    while at + 2 <= end:
        op = raw[at]
        qual = raw[at + 1]
        at += 2
        if op in (0x01, 0x03, 0x26, 0x27):  # CPDOWNSP, CPTOPSP, CPDOWNBP, CPTOPBP
            at += 6
        elif op == 0x02:  # RSADD
            pass
        elif op == 0x04:  # CONST
            if qual in (0x03, 0x04, 0x06):
                at += 4
            elif qual == 0x05:
                if at + 2 > end:
                    break
                slen = struct.unpack_from(">H", raw, at)[0]
                at += 2
                if at + slen > end:
                    break
                s = raw[at : at + slen].decode("cp1252", "replace")
                at += slen
                if s:
                    strings.append(s)
            else:
                break
        elif op == 0x05:  # ACTION
            if at + 3 > end:
                break
            routine_id = struct.unpack_from(">H", raw, at)[0]
            at += 3
            if routines and routine_id < len(routines):
                rname = routines[routine_id][0]
            else:
                rname = _FALLBACK_ROUTINES_COMMON.get(routine_id, f"routine_{routine_id}")
            actions.append(rname)
        elif op in (0x06, 0x07, 0x08, 0x09, 0x0A, 0x11, 0x12, 0x13, 0x18, 0x19, 0x1A, 0x20, 0x22, 0x2A, 0x2B, 0x2D):
            pass
        elif op in (0x0B, 0x0C, 0x0D, 0x0E, 0x0F, 0x10, 0x14, 0x15, 0x16, 0x17):
            if qual == 0x24:  # Struct
                at += 2
        elif op in (0x1B, 0x1D, 0x1E, 0x1F, 0x23, 0x24, 0x25, 0x28, 0x29):
            at += 4
        elif op == 0x21:  # DESTRUCT
            at += 6
        elif op == 0x2C:  # STORE_STATE
            at += 8
        else:
            break
    return {"actions": actions, "strings": strings}


def scripts_of(entry: dict[str, Any]) -> list[tuple[str, str, list[int]]]:
    """The scripts of a line, each with the text and the numbers that the conversation gives to it."""
    found = []
    for name_key, text_key, end in (("Script", "ActionParamStrA", ""), ("Script2", "ActionParamStrB", "b")):
        name = str(entry.get(name_key) or "").strip().lower()
        if name:
            # Only KOTOR II has these numbers. Without them, a script that asks for one is followed both ways.
            numbers = [int(entry[key]) for i in range(1, 6) if (key := f"ActionParam{i}{end}") in entry]
            found.append((name, str(entry.get(text_key) or "").strip(), numbers))
    return found


def summarize_ncs(
    script_name: str,
    raw: bytes | None,
    routines: list[Prototype] | None,
    cast_tags: dict[str, str],  # lower tag -> actor_slug
    spot_tags: dict[str, str],  # lower tag -> spot_slug
    owner_slug: str | None = None,
    params_str: str = "",
    numbers: Sequence[int] = (),
) -> tuple[dict[str, Any], dict[str, dict[str, str]]]:
    """Summarize a compiled NCS script and detect cast movement into script_state."""
    if raw is None:
        info: dict[str, Any] = {"name": script_name, "summary": [], "missing": True}
        if params_str:
            info["param_str"] = params_str
        return info, {}
    parsed = parse_ncs(raw, routines)
    cats: list[str] = []
    for rname in parsed["actions"]:
        cat = _ROUTINE_TO_CATEGORY.get(rname)
        if cat and cat not in cats:
            cats.append(cat)
    unique_strings = list(dict.fromkeys(s for s in parsed["strings"] if s))
    summary_entry: dict[str, Any] = {
        "name": script_name,
        "summary": cats,
    }
    if unique_strings:
        summary_entry["strings"] = unique_strings[:16]
    if params_str:
        summary_entry["param_str"] = params_str
    if any(numbers):
        summary_entry["params"] = list(numbers)

    moves, whole = moves_of(raw, routines or [], params_str, numbers)
    script_state, told = settle(moves, cast_tags, spot_tags, owner_slug)
    if told:
        summary_entry["moves"] = told
    if not whole:
        summary_entry["unread"] = True
    return summary_entry, script_state


# ---------------------------------------------------------------------------
# VFS with exact K1/K1CP and TSL/TSLRCM precedence (docs/VFS.md, FORMAT.md ch. 2)
# ---------------------------------------------------------------------------


def find_ci(folder: Path | None, name: str) -> Path | None:
    """Case-insensitive direct child lookup."""
    if folder is None or not folder.exists():
        return None
    direct = folder / name
    if direct.exists():
        return direct
    low = name.lower()
    try:
        for child in folder.iterdir():
            if child.name.lower() == low:
                return child
    except OSError:
        return None
    return None


def resolve_rel_ci(root: Path, rel_path: str) -> Path | None:
    """Case-insensitive relative path resolution (handles Windows backslashes in chitin.key)."""
    cur: Path | None = root
    for part in rel_path.replace("\\", "/").split("/"):
        if not part:
            continue
        cur = find_ci(cur, part)
        if cur is None:
            return None
    return cur


class GameVfs:
    """Virtual file system matching kjk's exact Odyssey precedence."""

    def __init__(self, game: str, base: Path, overlay: Path | None = None):
        self.game = game.lower()
        self.base = Path(base)
        self.overlay = Path(overlay) if overlay else None
        self.tlk = self._load_tlk()
        self.sounds_wav: dict[str, Path] = {}
        self.sounds_voice: dict[str, Path] = {}  # streamwaves / streamvoice only
        self.sounds_all: dict[str, Path] = {}
        self._scan_sounds()

        # Lazy BIF index: (resref_lower, restype) -> (bif_path, res_index)
        self._bif_paths: list[Path | None] = []
        self._bif_tables: dict[int, bytes] = {}
        self._key_index: dict[tuple[str, int], tuple[int, int]] = {}
        self._index_chitin_key()

        # Global ERF / RIM overlays (patch.erf < rims/*.rim)
        self._global_cache: dict[tuple[str, int], bytes] = {}
        self._index_global_archives()

        # Override layer (base top-level, TSL base 1-level subfolders first-wins, overlay top-level)
        self._override_files: dict[tuple[str, int], Path] = {}
        self._index_overrides()

        # Module file map: mod_name -> {"base": {...}, "overlay": {...}}
        self.modules: dict[str, dict[str, dict[str, Path]]] = {}
        self._index_modules()

        # Cached parsed per-module archives: mod -> {(name, kind): bytes}
        self._mod_cache: dict[str, dict[tuple[str, int], bytes]] = {}

        # Parsed 2DAs and NWScript routines (lazy)
        self._twoda_cache: dict[str, TwoDa | None] = {}
        self._routines: list[Prototype] | None = None

    def _load_tlk(self) -> TlkTable:
        if self.overlay:
            p = find_ci(self.overlay, "dialog.tlk")
            if p and p.is_file():
                return TlkTable(p)
        p = find_ci(self.base, "dialog.tlk")
        return TlkTable(p)

    def _scan_sounds(self) -> None:
        # Base first, then overlay (overlay beats base).
        for root in (self.base, self.overlay):
            if not root or not root.exists():
                continue
            for folder_name in SOUND_FOLDERS:
                d = find_ci(root, folder_name)
                if not d or not d.is_dir():
                    continue
                is_voice_folder = folder_name != "streamsounds"
                for dirpath, _, filenames in os.walk(d):
                    for fn in filenames:
                        low = fn.lower()
                        if low.endswith(".wav"):
                            stem = low[:-4]
                            p = Path(dirpath) / fn
                            self.sounds_wav[stem] = p
                            self.sounds_all[stem] = p
                            if is_voice_folder:
                                self.sounds_voice[stem] = p
                        elif low.endswith(".mp3"):
                            stem = low[:-4]
                            p = Path(dirpath) / fn
                            # Don't let base mp3 overwrite base wav, but overlay mp3 beats base
                            if root == self.overlay or stem not in self.sounds_all:
                                self.sounds_all[stem] = p
                            if is_voice_folder and (root == self.overlay or stem not in self.sounds_voice):
                                self.sounds_voice[stem] = p

    def _index_chitin_key(self) -> None:
        key_path = find_ci(self.base, "chitin.key")
        if not key_path or not key_path.is_file():
            return
        raw = key_path.read_bytes()
        if len(raw) < 24:
            return
        bif_count, key_count, file_off, key_off = struct.unpack_from("<4I", raw, 8)
        for i in range(bif_count):
            _, name_off, name_len, _ = struct.unpack_from("<IIHH", raw, file_off + 12 * i)
            rel = _cstr(raw[name_off : name_off + name_len])
            self._bif_paths.append(resolve_rel_ci(self.base, rel))
        for i in range(key_count):
            name_raw, kind, res_id = struct.unpack_from("<16sHI", raw, key_off + 22 * i)
            if kind in (RES_DLG, RES_NCS, RES_NSS, RES_2DA, RES_UTC, RES_UTP, RES_UTD, RES_ARE, RES_GIT):
                self._key_index[(_cstr(name_raw).lower(), kind)] = (res_id >> 20, res_id & 0xFFFFF)

    def _read_bif_resource(self, bif_idx: int, res_idx: int) -> bytes | None:
        if bif_idx >= len(self._bif_paths):
            return None
        bif_path = self._bif_paths[bif_idx]
        if bif_path is None or not bif_path.is_file():
            return None
        if bif_idx not in self._bif_tables:
            # Read only the fixed resource table header + entries if possible, or mmap/read file
            with bif_path.open("rb") as f:
                hdr = f.read(20)
                if len(hdr) < 20:
                    return None
                var_count, _, table_off = struct.unpack_from("<3I", hdr, 8)
                f.seek(table_off)
                self._bif_tables[bif_idx] = f.read(var_count * 16)
        tbl = self._bif_tables[bif_idx]
        off = res_idx * 16
        if off + 16 > len(tbl):
            return None
        _, data_off, data_len, _ = struct.unpack_from("<4I", tbl, off)
        with bif_path.open("rb") as f:
            f.seek(data_off)
            return f.read(data_len)

    def _index_global_archives(self) -> None:
        # patch.erf < rims/*.rim
        wanted = {RES_DLG, RES_NCS, RES_NSS, RES_2DA, RES_UTC, RES_UTP, RES_UTD, RES_ARE, RES_GIT}
        patch = find_ci(self.base, "patch.erf")
        if patch and patch.is_file():
            for name, kind, raw in iter_archive(patch):
                if kind in wanted:
                    self._global_cache[(name, kind)] = raw
        rims_dir = find_ci(self.base, "rims")
        if rims_dir and rims_dir.is_dir():
            for p in sorted(rims_dir.iterdir(), key=lambda x: x.name.lower()):
                if p.is_file() and p.suffix.lower() == ".rim":
                    for name, kind, raw in iter_archive(p):
                        if kind in wanted:
                            self._global_cache[(name, kind)] = raw

    def _index_overrides(self) -> None:
        base_ovr = find_ci(self.base, "override")
        if base_ovr and base_ovr.is_dir():
            # Top-level first
            for p in sorted(base_ovr.iterdir(), key=lambda x: x.name.lower()):
                if p.is_file():
                    kind = EXT_TO_RES.get(p.suffix.lower())
                    if kind is not None:
                        self._override_files.setdefault((p.stem.lower(), kind), p)
            # TSL only: 1-level subfolders sorted by name, first wins
            if self.game == "tsl":
                for sub in sorted(base_ovr.iterdir(), key=lambda x: x.name.lower()):
                    if sub.is_dir():
                        for p in sorted(sub.iterdir(), key=lambda x: x.name.lower()):
                            if p.is_file():
                                kind = EXT_TO_RES.get(p.suffix.lower())
                                if kind is not None:
                                    self._override_files.setdefault((p.stem.lower(), kind), p)
        if self.overlay:
            ovr = find_ci(self.overlay, "override")
            if ovr and ovr.is_dir():
                for p in sorted(ovr.iterdir(), key=lambda x: x.name.lower()):
                    if p.is_file():
                        kind = EXT_TO_RES.get(p.suffix.lower())
                        if kind is not None:
                            self._override_files[(p.stem.lower(), kind)] = p

    def _index_modules(self) -> None:
        mods: dict[str, dict[str, dict[str, Path]]] = collections.defaultdict(
            lambda: {"base": {}, "overlay": {}}
        )
        for side, root in (("base", self.base), ("overlay", self.overlay)):
            if not root:
                continue
            mdir = find_ci(root, "modules")
            if not mdir or not mdir.is_dir():
                continue
            for p in sorted(mdir.iterdir(), key=lambda x: x.name.lower()):
                if not p.is_file():
                    continue
                low = p.name.lower()
                if low.endswith(".mod"):
                    mods[low[:-4]][side]["mod"] = p
                elif low.endswith("_dlg.erf"):
                    mods[low[:-8]][side]["dlg_erf"] = p
                elif low.endswith("_s.rim"):
                    mods[low[:-6]][side]["s_rim"] = p
                elif low.endswith(".rim"):
                    mods[low[:-4]][side]["rim"] = p
        self.modules = dict(mods)

    def module_resources(self, mod: str) -> dict[tuple[str, int], bytes]:
        """Load resources belonging to one module with exact .mod vs .rim precedence."""
        if mod in self._mod_cache:
            return self._mod_cache[mod]
        if mod not in self.modules:
            return {}
        info = self.modules[mod]
        wanted = {RES_DLG, RES_NCS, RES_2DA, RES_UTC, RES_UTP, RES_UTD, RES_ARE, RES_GIT}
        res: dict[tuple[str, int], bytes] = {}
        has_mod = "mod" in info["base"] or "mod" in info["overlay"]
        if has_mod:
            for side in ("base", "overlay"):
                if "mod" in info[side]:
                    for name, kind, raw in iter_archive(info[side]["mod"]):
                        if kind in wanted:
                            res[(name, kind)] = raw
        else:
            for key in ("dlg_erf", "s_rim", "rim"):
                for side in ("base", "overlay"):
                    if key in info[side]:
                        for name, kind, raw in iter_archive(info[side][key]):
                            if kind in wanted:
                                res[(name, kind)] = raw
        self._mod_cache[mod] = res
        return res

    def evict_module_cache(self, mod: str) -> None:
        self._mod_cache.pop(mod, None)

    def get_resource(self, name: str, kind: int, module: str | None = None) -> bytes | None:
        """Resolve a resource by (name, type) with exact VFS precedence."""
        key = (name.lower(), kind)
        # 1. Override layer beats everything
        ovr_p = self._override_files.get(key)
        if ovr_p is not None:
            return ovr_p.read_bytes()
        # 2. Module layer (if a module is active)
        if module and module != "global":
            mod_res = self.module_resources(module)
            if key in mod_res:
                return mod_res[key]
        # 3. Global ERF/RIM layer (patch.erf < rims/*.rim)
        if key in self._global_cache:
            return self._global_cache[key]
        # 4. chitin.key BIFs
        bif_loc = self._key_index.get(key)
        if bif_loc is not None:
            return self._read_bif_resource(*bif_loc)
        return None

    def get_2da(self, name: str) -> TwoDa | None:
        low = name.lower()
        if low not in self._twoda_cache:
            raw = self.get_resource(low, RES_2DA)
            if raw:
                try:
                    self._twoda_cache[low] = parse_2da(raw)
                except Exception:
                    self._twoda_cache[low] = None
            else:
                self._twoda_cache[low] = None
        return self._twoda_cache[low]

    def get_routines(self) -> list[Prototype]:
        if self._routines is None:
            raw = self.get_resource("nwscript", RES_NSS)
            if raw:
                self._routines = parse_nwscript_routines(raw.decode("cp1252", "replace"))
            else:
                self._routines = []
        return self._routines

    def load_all_dlgs(
        self,
        module_filter: str | None = None,
        dlg_filter: str | None = None,
    ) -> list[tuple[str, str, bytes, list[str]]]:
        """Return deduplicated list of (canonical_module, dlg_name, raw_bytes, also_in_modules)."""
        override_dlgs: dict[str, bytes] = {}
        for (name, kind), p in self._override_files.items():
            if kind == RES_DLG:
                override_dlgs[name] = p.read_bytes()

        # Global DLGs: chitin.key < patch.erf < rims/*.rim
        global_dlgs: dict[str, bytes] = {}
        for (name, kind), bif_loc in self._key_index.items():
            if kind == RES_DLG:
                data = self._read_bif_resource(*bif_loc)
                if data is not None:
                    global_dlgs[name] = data
        for (name, kind), raw in self._global_cache.items():
            if kind == RES_DLG:
                global_dlgs[name] = raw

        records: list[tuple[str, str, bytes]] = []
        seen_in_mod: set[str] = set()

        for mod in sorted(self.modules):
            mod_res = self.module_resources(mod)
            mod_dlgs = {name: raw for (name, kind), raw in mod_res.items() if kind == RES_DLG}
            for name in sorted(mod_dlgs):
                raw = override_dlgs.get(name, mod_dlgs[name])
                records.append((mod, name, raw))
                seen_in_mod.add(name)

        all_global = dict(global_dlgs)
        for name, raw in override_dlgs.items():
            if name in all_global or name not in seen_in_mod:
                all_global[name] = raw
        for name in sorted(all_global):
            raw = override_dlgs.get(name, all_global[name])
            records.append(("global", name, raw))

        # Deduplicate byte-identical (dlg_name, raw_bytes), tracking also_in
        dedup_map: dict[tuple[str, bytes], int] = {}
        dedup: list[tuple[str, str, bytes, list[str]]] = []
        for mod, name, raw in records:
            key = (name, raw)
            if key in dedup_map:
                dedup[dedup_map[key]][3].append(mod)
            else:
                dedup_map[key] = len(dedup)
                dedup.append((mod, name, raw, []))

        if module_filter or dlg_filter:
            mf = module_filter.lower() if module_filter else None
            df = dlg_filter.lower() if dlg_filter else None
            filtered = []
            for mod, name, raw, also_in in dedup:
                if mf and mod != mf and mf not in also_in:
                    continue
                if df and name != df:
                    continue
                # If filtered to a module in also_in, show under that module
                use_mod = mf if (mf and mod != mf and mf in also_in) else mod
                filtered.append((use_mod, name, raw, also_in))
            return filtered
        return dedup


# ---------------------------------------------------------------------------
# Note extraction & classification (FORMAT.md ch. 2, CRAFT.md ch. 1)
# ---------------------------------------------------------------------------

_NOTE_PATTERN = re.compile(
    r"\{([^}]+)\}|\[((?:GP|Gameplay\s+Programmer)\b[^\]]*)\]",
    re.IGNORECASE,
)

_STAGING_RE = re.compile(
    r"\b(?:gp|gameplay\s+programmer|camera|cut\s+to|pan\s+to|zoom|fade\s+(?:in|out|to)|"
    r"black\s+screen|walk(?:s|ing|ed)?|step(?:s|ping)?|turn(?:s|ing|ed)?|look(?:s|ing)?\s+(?:at|away|over|down|up|back|around)|"
    r"point(?:s|ing)?|gesture(?:s|ing)?|nod(?:s|ding)?|shake(?:s|ing)?\s+(?:head|his|her)|"
    r"stand(?:s|ing)?|sit(?:s|ting)?|kneel(?:s|ing)?|bow(?:s|ing)?|fall(?:s|ing)?|"
    r"enter(?:s|ing)?|exit(?:s|ing)?|leave(?:s|ing)?|approach(?:es|ing)?|move(?:s|ing)?|run(?:s|ning)?|"
    r"draw(?:s|ing)?|ignite(?:s|ing)?|holster|equip|weapon|lightsaber|blaster|datapad|console|terminal|door|"
    r"open(?:s|ing)?|close(?:s|ing)?|pick(?:s|ing)?\s+up|put(?:s|ting)?\s+down|hand(?:s|ing)?\s+(?:over|to)|"
    r"anim(?:ation)?|cutscene|fx|effect|explosion|screen\s+shake|pause\s+\d|wait\s+\d|sfx|sound\s+effect|"
    r"force\s+(?:push|choke|lightning|pull)|dies|dead|collapses?|staggers?)\b",
    re.IGNORECASE,
)

_COMPARISON_RE = re.compile(
    r"\b(?:like\s+(?:a|an|the|someone|somebody|you|he|she|they)\b|"
    r"as\s+if\b|as\s+though\b|think\s+of\b|similar\s+to\b|imagine\b|"
    r"reminiscent\s+of\b|channeling\b|the\s+way\s+(?:a|an|someone)\b|"
    r"almost\s+like\b|sound(?:s|ing)?\s+like\b)",
    re.IGNORECASE,
)

_PRONUNCIATION_RE = re.compile(
    r"\b(?:pronounc(?:ed|iation)|rhymes?\s+with|say\s+it\s+(?:like|as)|"
    r"accent\s+on\s+the\s+(?:first|second|third|last)\s+syllable)\b|"
    r"(?:\b[A-Z]{2,}-[a-z]{2,}\b|\b[a-z]{2,}-[A-Z]{2,}\b)",
)

_CLARIFICATION_RE = re.compile(
    r"\b(?:cut\s+off|interrupted|typo|should\s+(?:be|read|say)|trails?\s+off|"
    r"incomplete|refers?\s+to|meaning\b|i\.e\.|not\s+a\s+typo|misspelled|"
    r"literal(?:ly)?|alt(?:ernate|ernative)?\s+line|placeholder|temp\s+line|"
    r"note\s+to\s+(?:editor|translator|voice)|don't\s+read|do\s+not\s+read)\b",
    re.IGNORECASE,
)

_SITUATION_RE = re.compile(
    r"\b(?:over\s+(?:the\s+)?(?:comlink|comm|intercom|radio|holo)|via\s+(?:comm|comlink|holo)|"
    r"hologram|telepath(?:y|ic)|in\s+(?:the\s+)?player'?s\s+(?:head|mind)|mental(?:ly)?|"
    r"overheard|off-?screen|from\s+(?:another|the\s+next)\s+room|in\s+the\s+background|"
    r"(?:the\s+)?player\s+(?:has\s+)?just\b|if\s+(?:the\s+)?player\b|when\s+(?:the\s+)?player\b|"
    r"after\s+(?:the\s+)?(?:player|battle|fight|combat)|before\s+(?:the\s+)?(?:fight|battle)|"
    r"during\s+(?:combat|battle|fight)|vision|flashback|illusion|memory|disguis(?:e|ed)|"
    r"mind\s+control|possessed|talking\s+to\s+|speaking\s+to\s+|addressing\s+|"
    r"to\s+(?:herself|himself|themselves)|under\s+(?:her|his|their)\s+breath|"
    r"combat\s+(?:shout|bark|taunt)|battle\s+cry)\b",
    re.IGNORECASE,
)

_ACTING_RE = re.compile(
    r"\b(?:angry|anger|furious|rage|annoyed|irritated|frustrated|bitter|resentful|hostile|"
    r"sad|sorrow|grief|mournful|melancholy|regret|remorse|guilty|ashamed|shame|hurt|pain|"
    r"afraid|fear|scared|terrified|nervous|anxious|worried|uneasy|tense|panic|panicked|frantic|"
    r"happy|joy|cheerful|pleased|amused|playful|teasing|joking|humorous|sarcastic|ironic|dry|wry|"
    r"mocking|taunting|condescending|smug|arrogant|contempt|disgust|scorn|dismissive|cold|icy|"
    r"warm|gentle|soft|tender|kind|sympathetic|sincere|honest|earnest|serious|solemn|grave|grim|"
    r"calm|quiet|whisper|hushed|low|loud|shout|yell|scream|bark|snap|sharp|curt|blunt|flat|deadpan|"
    r"tired|weary|exhausted|weak|breathless|hesitant|unsure|uncertain|confused|puzzled|curious|"
    r"suspicious|guarded|defensive|cautious|wary|urgent|desperate|pleading|begging|commanding|"
    r"authoritative|stern|strict|menacing|threatening|ominous|sinister|dark|evil|intense|passionate|"
    r"surprised|shocked|stunned|startled|awed|impressed|proud|confident|determined|resolute|"
    r"reluctant|resigned|matter-of-fact|professional|formal|polite|respectful|friendly|flirt|"
    r"sigh|laugh|chuckle|scoff|snort|groan|gasp|cough|hesitate|pause|beat|slowly|quickly|"
    r"emphasiz|stress|at\s+the\s+end|second\s+sentence|first\s+sentence|building|growing|fading|"
    r"tone|delivery|voice|quietly|softly|harshly|gently|coldly|warmly|dryly|sharply|calmly|sadly|angrily)\b",
    re.IGNORECASE,
)


def classify_note(text: str) -> str:
    """Classify a writer note by FORMAT.md priority: staging, comparison, acting, situation, clarification, pronunciation."""
    t = text.strip()
    if not t:
        return "clarification"
    # Check pure pronunciation first ONLY if it has no staging/comparison/acting/situation cues
    if _STAGING_RE.search(t):
        return "staging"
    if _COMPARISON_RE.search(t):
        return "comparison"
    if _ACTING_RE.search(t):
        return "acting"
    if _SITUATION_RE.search(t):
        return "situation"
    if _CLARIFICATION_RE.search(t):
        return "clarification"
    if _PRONUNCIATION_RE.search(t):
        return "pronunciation"
    return "acting"


def extract_notes(text: str, comment: str = "", include_comment: bool = False) -> list[dict[str, str]]:
    """Extract writer notes from {...}, [GP...]/[Gameplay Programmer...], and optionally Comment."""
    notes: list[dict[str, str]] = []
    seen_texts: set[str] = set()
    for m in _NOTE_PATTERN.finditer(text or ""):
        raw_note = (m.group(1) if m.group(1) is not None else m.group(2)) or ""
        cleaned = " ".join(raw_note.split()).strip()
        if cleaned and cleaned.lower() not in seen_texts:
            seen_texts.add(cleaned.lower())
            notes.append({"id": f"n{len(notes) + 1}", "kind": classify_note(cleaned), "text": cleaned})
    if include_comment and comment and comment.strip():
        cleaned = " ".join(comment.split()).strip()
        # Ignore purely trivial toolset bookkeeping comments (like single punctuation or numbers)
        if cleaned and re.search(r"[A-Za-z]", cleaned) and cleaned.lower() not in seen_texts:
            seen_texts.add(cleaned.lower())
            notes.append({"id": f"n{len(notes) + 1}", "kind": classify_note(cleaned), "text": cleaned})
    return notes


def clean_spoken_text(text: str) -> str:
    """Strip writer notes ({...}, [...], <...>) and starred sound effects, keeping spoken words."""
    if not text:
        return ""
    s = re.sub(r"\{[^}]*\}|\[[^\]]*\]|<[^>]*>", " ", text)

    def _starred(match: re.Match[str]) -> str:
        inner = match.group(1).strip()
        first = inner.lower().split()[:1]
        return " " if (not first or first[0] in NOISES) else inner

    s = re.sub(r"\*([^*]{1,40})\*", _starred, s)
    return " ".join(s.split())


def tokenize_words(text: str) -> list[str]:
    """Tokenize clean spoken text keeping accented characters intact inside each word."""
    # Match words containing Unicode letters (and internal apostrophes) or standalone ASCII-friendly tokens
    words: list[str] = []
    for tok in re.findall(r"[^\W\d_]+(?:['’][^\W\d_]+)*", text):
        if tok:
            words.append(tok)
    return words


def restore_accented_words(
    measured_words: list[list[Any]],
    original_clean_text: str,
) -> list[list[Any]]:
    """Preserve accented original spelling by word number when aligning against accent-stripped lines.py output."""
    orig_tokens = tokenize_words(original_clean_text)
    if not measured_words:
        return []
    if len(orig_tokens) == len(measured_words):
        return [[orig_tokens[i], w[1], w[2]] for i, w in enumerate(measured_words)]
    # Fallback: align sequentially by accent-stripped lowercase match
    out: list[list[Any]] = []
    oi = 0
    for w in measured_words:
        mw = str(w[0])
        mw_norm = strip_accents(mw).lower()
        matched = mw
        for probe in range(oi, min(len(orig_tokens), oi + 4)):
            if strip_accents(orig_tokens[probe]).lower() == mw_norm:
                matched = orig_tokens[probe]
                oi = probe + 1
                break
        out.append([matched, w[1], w[2]])
    return out


def estimate_word_timings(clean_text: str, duration_s: float) -> list[list[Any]]:
    """Evenly space words across [0.05*dur, 0.95*dur] when lines.py timings are unavailable."""
    tokens = tokenize_words(clean_text)
    if not tokens:
        return []
    start = 0.05 * duration_s
    span = max(0.05, 0.90 * duration_s)
    # Weight each word slightly by character length for more natural pacing
    weights = [max(1, len(w)) for w in tokens]
    total_w = sum(weights)
    out: list[list[Any]] = []
    t = start
    gap = min(0.03, span / (len(tokens) * 5.0))
    usable = max(0.05, span - gap * max(0, len(tokens) - 1))
    for i, (tok, wt) in enumerate(zip(tokens, weights)):
        w_dur = usable * (wt / total_w)
        t_end = min(duration_s, t + w_dur)
        out.append([tok, round(t, 3), round(t_end, 3)])
        t = t_end + gap
    return out


# ---------------------------------------------------------------------------
# Body type & limits
# ---------------------------------------------------------------------------


def infer_body_type(
    canonical: str,
    appearance_label: str = "",
    tag: str = "",
    display_name: str = "",
) -> str:
    """Determine schema BodyType from appearance.2da label and character identity."""
    if canonical in ("t3_m4",):
        return "droid_astromech"
    if canonical in ("g0_t0",):
        return "droid_hover"
    if canonical in ("hk_47", "hk_50"):
        return "droid_biped"
    if canonical in ("zaalbar", "hanharr"):
        return "wookiee"
    if canonical in (
        "kreia", "atton", "bao_dur", "handmaiden", "disciple", "visas", "mira", "mandalore",
        "vrook", "atris", "zez_kai_ell", "sion", "kavar", "nihilus",
        "bastila", "carth", "mission", "canderous", "juhani", "jolee", "malak", "calo_nord", "saul_karath", "darth_bandon",
    ):
        return "humanoid"

    blob = f"{appearance_label} {tag} {display_name}".lower()
    if any(k in blob for k in ("wookie", "wookiee", "zaalbar", "hanharr")):
        return "wookiee"
    if any(k in blob for k in ("astromech", "droid_astro", "utility_droid", "t3m4", "t3-m4", "3c-fd", "3cfd", "r2")):
        return "droid_astromech"
    if any(k in blob for k in ("probe", "hover", "g0t0", "goto", "remote", "interrogat", "floating_droid")):
        return "droid_hover"
    if any(k in blob for k in ("droid", "hk47", "hk50", "hk-47", "hk-50", "protocol", "war_droid", "battle_droid", "assassin_droid", "sentry", "mining_droid", "cleaning_droid", "c_drd")):
        return "droid_biped"
    if any(k in blob for k in (
        "selkath", "hutt", "ithorian", "rakata", "blackrak", "gizka", "jawa", "tusken", "rodian", "duros",
        "quarren", "aqualish", "gand", "sullustan", "gran", "bith", "gamorrean", "gammorean", "toydarian", "nikto", "weequay",
        "trandoshan", "tach", "kinrath", "rancor", "kath", "boma", "cannok", "laigrek", "shyrack",
        "tukata", "terentatek", "drexl", "zakkeg", "malakili", "chodo", "moza", "vogga", "goto_yacht",
        "ubese", "devaronian", "sith_beast", "creature",
    )):
        return "alien_nonhuman"
    return "humanoid"


def load_limits(path: Path | None) -> dict[str, list[str]]:
    """Load sheets/limits.json into {character_slug: [valid_limit, ...]}."""
    if path is None or not path.is_file():
        return {}
    try:
        data = json.loads(path.read_text("utf8"))
    except (OSError, json.JSONDecodeError):
        return {}
    out: dict[str, list[str]] = collections.defaultdict(list)
    if isinstance(data, dict) and "limits" in data and isinstance(data["limits"], list):
        data = data["limits"]
    if isinstance(data, list):
        for entry in data:
            if not isinstance(entry, dict):
                continue
            who = make_slug(str(entry.get("who", "")), "c")
            lim = entry.get("limit")
            if isinstance(lim, str) and lim in VALID_LIMITS and lim not in out[who]:
                out[who].append(lim)
            elif isinstance(entry.get("limits"), list):
                for l_item in entry["limits"]:
                    if isinstance(l_item, str) and l_item in VALID_LIMITS and l_item not in out[who]:
                        out[who].append(l_item)
    elif isinstance(data, dict):
        for k, v in data.items():
            who = make_slug(str(k), "c")
            if isinstance(v, list):
                for item in v:
                    lim = item.get("limit") if isinstance(item, dict) else item
                    if isinstance(lim, str) and lim in VALID_LIMITS and lim not in out[who]:
                        out[who].append(lim)
    return dict(out)


# ---------------------------------------------------------------------------
# Area layout & place.json builder
# ---------------------------------------------------------------------------


def _is_invisible_helper(
    name: str = "",
    tag: str = "",
    template: str = "",
    appearance: str = "",
    model: str = "",
) -> bool:
    blob = f"{name} {tag} {template} {appearance} {model}".lower()
    return any(k in blob for k in ("invis", "transition_abort", "plc_invis"))


def _classify_placeable_affordances(label: str, name: str, model: str) -> tuple[list[str], bool]:
    blob = f"{label} {name} {model}".lower()
    if any(k in blob for k in ("workbench", "desk", "table", "counter")):
        return ["stand", "work_surface", "prop_surface"], True
    if any(k in blob for k in ("console", "computer", "terminal")):
        return ["stand", "console", "work_surface"], False
    if any(k in blob for k in ("chair", "bench", "couch", "seat", "stool", "throne", "sofa")):
        return ["stand", "sit_chair"], ("bench" in blob or "couch" in blob or "sofa" in blob)
    if any(k in blob for k in ("panel", "monitor", "control", "holo", "nav", "security", "intercom", "turret", "comms", "display")):
        return ["stand", "console", "work_surface"], False
    if any(k in blob for k in ("lab", "medical", "kolto", "forge", "repair", "bar", "stand", "podium", "altar")):
        return ["stand", "work_surface", "prop_surface"], True
    if any(k in blob for k in ("crate", "footlocker", "locker", "chest", "box", "container", "barrel", "cylinder", "plasteel", "cargo", "corpse", "remains", "backpack", "bag")):
        return ["stand", "prop_surface"], True
    if any(k in blob for k in ("rail", "railing", "balcony", "ledge", "barrier", "fence", "banister")):
        return ["stand", "lean_rail"], True
    if any(k in blob for k in ("wall", "pillar", "column", "alcove", "statue", "monolith")):
        return ["stand", "lean_wall"], True
    if any(k in blob for k in ("bed", "bunk", "mat", "rug", "cushion", "pillow", "meditat")):
        return ["stand", "sit_floor"], True
    return ["stand", "prop_surface"], False


def _clock_hour(ax: float, ay: float, yaw: float, bx: float, by: float) -> int:
    """Clock hour 1..12 from spot A (facing yaw radians in XY) toward spot B."""
    vx, vy = bx - ax, by - ay
    if abs(vx) < 1e-6 and abs(vy) < 1e-6:
        return 12
    fx, fy = math.cos(yaw), math.sin(yaw)
    rx, ry = math.sin(yaw), -math.cos(yaw)  # clockwise 90 deg from forward in Z-up XY
    fwd = vx * fx + vy * fy
    right = vx * rx + vy * ry
    ang = math.atan2(right, fwd) % (2.0 * math.pi)
    hour = int((ang / (2.0 * math.pi)) * 12.0 + 0.5) % 12
    return 12 if hour == 0 else hour


def compute_distances_and_clocks(
    spot_coords: dict[str, tuple[float, float, float]],  # slug -> (x, y, yaw)
    obstacles: list[tuple[float, float, str]] | None = None,
) -> tuple[dict[str, float], dict[str, float], dict[str, dict[str, int]], float]:
    """Compute pairwise distances, furniture detours, clock_from, and estimated free floor area."""
    slugs = list(spot_coords.keys())
    distances_m: dict[str, float] = {}
    detour_m: dict[str, float] = {}
    clock_from: dict[str, dict[str, int]] = {s: {} for s in slugs}
    obs = obstacles or []

    for i, a in enumerate(slugs):
        ax, ay, ayaw = spot_coords[a]
        for j, b in enumerate(slugs):
            if i == j:
                continue
            bx, by, _ = spot_coords[b]
            clock_from[a][b] = _clock_hour(ax, ay, ayaw, bx, by)
            if j > i:
                dx, dy = bx - ax, by - ay
                dist = math.hypot(dx, dy)
                key = f"{a}|{b}"
                distances_m[key] = round(dist, 2)
                if dist > 0.8 and obs:
                    ux, uy = dx / dist, dy / dist
                    max_detour = 0.0
                    for ox, oy, o_slug in obs:
                        if o_slug in (a, b):
                            continue
                        px, py = ox - ax, oy - ay
                        proj = px * ux + py * uy
                        if 0.15 * dist < proj < 0.85 * dist:
                            perp = abs(px * (-uy) + py * ux)
                            if perp < 1.0:
                                # Path must skirt ~1.2m around obstacle center
                                extra = (1.2 - perp) * 1.6
                                if extra > max_detour:
                                    max_detour = extra
                    if max_detour > 0.25:
                        detour_m[key] = round(dist + max_detour, 2)

    if len(slugs) >= 2:
        xs = [spot_coords[s][0] for s in slugs]
        ys = [spot_coords[s][1] for s in slugs]
        w = max(3.0, max(xs) - min(xs) + 2.0)
        h = max(3.0, max(ys) - min(ys) + 2.0)
        raw_area = w * h
        obs_footprint = len(obs) * 1.5
        free_floor_m2 = round(max(4.0, raw_area - obs_footprint), 1)
    else:
        free_floor_m2 = 16.0
    return distances_m, detour_m, clock_from, free_floor_m2


def portable_place(game: str = "", module: str = "global") -> dict[str, Any]:
    """Standard 4-spot layout for portable/global scenes (FORMAT.md ch. 2)."""
    spots = {
        "talk_place": {"affordances": ["stand"], "room_for_more": True},
        "near": {"affordances": ["stand"], "room_for_more": True},
        "far": {"affordances": ["stand"], "room_for_more": True},
        "aside": {"affordances": ["stand"], "room_for_more": True},
    }
    coords = {
        "talk_place": (0.0, 0.0, math.pi / 2.0),
        "near": (0.0, 1.5, -math.pi / 2.0),
        "far": (0.0, 3.5, -math.pi / 2.0),
        "aside": (2.0, 0.8, math.atan2(-0.8, -2.0)),
    }
    distances_m, detour_m, clock_from, free_floor = compute_distances_and_clocks(coords)
    return {
        "game": game,
        "module": module,
        "name": "Portable space",
        "portable": True,
        "spots": spots,
        "spot_coords": {k: {"x": v[0], "y": v[1], "yaw": round(v[2], 3)} for k, v in coords.items()},
        "distances_m": distances_m,
        "detour_m": detour_m,
        "clock_from": clock_from,
        "free_floor_m2": free_floor,
        "doors": [],
        "objects": [],
        "creatures": [],
        "waypoints": [],
    }


def build_place(vfs: GameVfs, module: str) -> dict[str, Any]:
    """Build place.json for a module by parsing its .are, .git, and referenced .utc/.utp/.utd templates."""
    if module == "global" or module not in vfs.modules:
        return portable_place(vfs.game, module)

    mod_res = vfs.module_resources(module)
    are_raw = next((raw for (_, kind), raw in mod_res.items() if kind == RES_ARE), None)
    git_raw = next((raw for (_, kind), raw in mod_res.items() if kind == RES_GIT), None)
    if git_raw is None:
        return portable_place(vfs.game, module)

    area_name = module
    area_tag = module
    if are_raw:
        try:
            are = parse_gff(are_raw)
            nm, _ = resolve_locstring(are.get("Name"), vfs.tlk)
            if nm.strip():
                area_name = nm.strip()
            area_tag = str(are.get("Tag") or module)
        except Exception:
            pass

    try:
        git = parse_gff(git_raw)
    except Exception:
        return portable_place(vfs.game, module)

    placeables_2da = vfs.get_2da("placeables")
    appearance_2da = vfs.get_2da("appearance")

    used_slugs: set[str] = set()

    def unique_slug(raw_name: str, prefix: str) -> str:
        base = make_slug(raw_name, prefix, max_len=42)
        if base not in used_slugs:
            used_slugs.add(base)
            return base
        n = 2
        while f"{base}_{n}" in used_slugs:
            n += 1
        s = f"{base}_{n}"
        used_slugs.add(s)
        return s

    spots: dict[str, dict[str, Any]] = {}
    spot_coords: dict[str, tuple[float, float, float]] = {}
    spot_tags: dict[str, str] = {}  # lower tag -> spot_slug
    obstacles: list[tuple[float, float, str]] = []

    doors: list[dict[str, Any]] = []
    for d in git.get("Door List") or []:
        tmpl = str(d.get("TemplateResRef") or "").lower()
        tag = str(d.get("Tag") or tmpl)
        x, y, z = float(d.get("X") or 0.0), float(d.get("Y") or 0.0), float(d.get("Z") or 0.0)
        bearing = float(d.get("Bearing") or 0.0)
        dname = ""
        if tmpl:
            utd_raw = vfs.get_resource(tmpl, RES_UTD, module)
            if utd_raw:
                try:
                    utd = parse_gff(utd_raw)
                    dname, _ = resolve_locstring(utd.get("LocName"), vfs.tlk)
                    if not tag:
                        tag = str(utd.get("Tag") or tmpl)
                except Exception:
                    pass
        slug = unique_slug(dname or tag or "door", "door")
        spots[slug] = {"affordances": ["stand", "doorway", "lean_wall"], "room_for_more": True}
        spot_coords[slug] = (x, y, bearing)
        if tag:
            spot_tags.setdefault(tag.lower(), slug)
        doors.append({
            "spot": slug,
            "tag": tag,
            "template": tmpl,
            "name": dname or tag,
            "x": round(x, 2),
            "y": round(y, 2),
            "z": round(z, 2),
            "bearing": round(bearing, 3),
        })

    objects: list[dict[str, Any]] = []
    for p in git.get("Placeable List") or []:
        tmpl = str(p.get("TemplateResRef") or "").lower()
        x, y, z = float(p.get("X") or 0.0), float(p.get("Y") or 0.0), float(p.get("Z") or 0.0)
        bearing = float(p.get("Bearing") or 0.0)
        tag = str(p.get("Tag") or tmpl)
        pname = ""
        conv = ""
        app_label = ""
        app_model = ""
        if tmpl:
            utp_raw = vfs.get_resource(tmpl, RES_UTP, module)
            if utp_raw:
                try:
                    utp = parse_gff(utp_raw)
                    pname, _ = resolve_locstring(utp.get("LocName"), vfs.tlk)
                    if not tag:
                        tag = str(utp.get("Tag") or tmpl)
                    conv = str(utp.get("Conversation") or "").lower()
                    app_id = utp.get("Appearance")
                    if isinstance(app_id, int) and placeables_2da:
                        app_label = placeables_2da.get(app_id, "label") or ""
                        app_model = placeables_2da.get(app_id, "modelname") or ""
                except Exception:
                    pass
        if _is_invisible_helper(pname, tag, tmpl, app_label, app_model):
            continue
        aff, rfm = _classify_placeable_affordances(app_label, pname, app_model)
        slug = unique_slug(pname or app_label or tag or "object", "obj")
        spot_entry: dict[str, Any] = {"affordances": aff}
        if rfm:
            spot_entry["room_for_more"] = True
        spots[slug] = spot_entry
        spot_coords[slug] = (x, y, bearing)
        if tag:
            spot_tags.setdefault(tag.lower(), slug)
        obstacles.append((x, y, slug))
        objects.append({
            "spot": slug,
            "tag": tag,
            "template": tmpl,
            "name": pname or app_label or tag,
            "appearance": app_label,
            "conversation": conv,
            "affordances": aff,
            "x": round(x, 2),
            "y": round(y, 2),
            "z": round(z, 2),
            "bearing": round(bearing, 3),
        })

    creatures: list[dict[str, Any]] = []
    for c in git.get("Creature List") or []:
        tmpl = str(c.get("TemplateResRef") or "").lower()
        x = float(c.get("XPosition") or 0.0)
        y = float(c.get("YPosition") or 0.0)
        z = float(c.get("ZPosition") or 0.0)
        ox = float(c.get("XOrientation") or 0.0)
        oy = float(c.get("YOrientation") or 1.0)
        yaw = math.atan2(oy, ox) if (abs(ox) > 1e-6 or abs(oy) > 1e-6) else 0.0
        tag = tmpl
        first_name = ""
        last_name = ""
        conv = ""
        app_row = -1
        app_label = ""
        if tmpl:
            utc_raw = vfs.get_resource(tmpl, RES_UTC, module)
            if utc_raw:
                try:
                    utc = parse_gff(utc_raw)
                    tag = str(utc.get("Tag") or tmpl)
                    first_name, _ = resolve_locstring(utc.get("FirstName"), vfs.tlk)
                    last_name, _ = resolve_locstring(utc.get("LastName"), vfs.tlk)
                    conv = str(utc.get("Conversation") or "").lower()
                    app_val = utc.get("Appearance_Type")
                    if isinstance(app_val, int):
                        app_row = app_val
                        if appearance_2da:
                            app_label = appearance_2da.get(app_row, "label") or ""
                except Exception:
                    pass
        full_name = " ".join(part for part in (first_name.strip(), last_name.strip()) if part).strip()
        if _is_invisible_helper(full_name, tag, tmpl, app_label):
            continue
        mark_slug = unique_slug(f"{full_name or tag}_mark", "mark")
        spots[mark_slug] = {"affordances": ["stand"], "room_for_more": True}
        spot_coords[mark_slug] = (x, y, yaw)
        if tag:
            spot_tags.setdefault(tag.lower(), mark_slug)
        creatures.append({
            "spot": mark_slug,
            "tag": tag,
            "template": tmpl,
            "name": full_name or tag,
            "conversation": conv,
            "appearance_row": app_row,
            "appearance_label": app_label,
            "x": round(x, 2),
            "y": round(y, 2),
            "z": round(z, 2),
            "yaw": round(yaw, 3),
        })

    waypoints: list[dict[str, Any]] = []
    for w in git.get("WaypointList") or []:
        tag = str(w.get("Tag") or w.get("TemplateResRef") or "")
        x = float(w.get("XPosition") or 0.0)
        y = float(w.get("YPosition") or 0.0)
        z = float(w.get("ZPosition") or 0.0)
        ox = float(w.get("XOrientation") or 0.0)
        oy = float(w.get("YOrientation") or 1.0)
        yaw = math.atan2(oy, ox) if (abs(ox) > 1e-6 or abs(oy) > 1e-6) else 0.0
        wname, _ = resolve_locstring(w.get("LocalizedName"), vfs.tlk)
        wp_slug = unique_slug(tag or wname or "wp", "wp")
        if tag:
            spot_tags.setdefault(tag.lower(), wp_slug)
        waypoints.append({
            "spot": wp_slug,
            "tag": tag,
            "name": wname or tag,
            "x": round(x, 2),
            "y": round(y, 2),
            "z": round(z, 2),
            "yaw": round(yaw, 3),
        })
        # Also record waypoint coordinates for potential script_state targets
        spot_coords.setdefault(wp_slug, (x, y, yaw))

    # If area had zero spots, fall back to portable spots
    if not spots:
        return portable_place(vfs.game, module)

    # Cap pairwise matrix in place.json to primary spots (at most 48) to keep place.json compact
    primary_slugs = list(spots.keys())[:48]
    primary_coords = {s: spot_coords[s] for s in primary_slugs}
    distances_m, detour_m, clock_from, free_floor = compute_distances_and_clocks(primary_coords, obstacles)

    return {
        "game": vfs.game,
        "module": module,
        "name": area_name,
        "area_tag": area_tag,
        "portable": False,
        "spots": {s: spots[s] for s in primary_slugs},
        "all_spots": spots,
        "spot_coords": {k: {"x": round(v[0], 2), "y": round(v[1], 2), "yaw": round(v[2], 3)} for k, v in spot_coords.items()},
        "spot_tags": spot_tags,
        "obstacles": [(round(ox, 2), round(oy, 2), oslug) for ox, oy, oslug in obstacles],
        "distances_m": distances_m,
        "detour_m": detour_m,
        "clock_from": clock_from,
        "free_floor_m2": free_floor,
        "doors": doors,
        "objects": objects,
        "creatures": creatures,
        "waypoints": waypoints,
    }


def invented_spots(ox: float, oy: float) -> dict[str, tuple[float, float, float]]:
    """The places around the anchor of a scene that a scene gets when the area has too few of its own near it."""
    return {
        "talk_mark": (ox + 1.6, oy + 0.0, math.pi),
        "near_spot": (ox - 0.8, oy + 1.8, math.atan2(-1.8, 0.8)),
        "aside_spot": (ox + 1.2, oy - 2.6, math.atan2(2.6, -1.2)),
    }


def select_scene_spots(
    place: dict[str, Any],
    staging_mode: str,
    owner_coord: tuple[float, float] | None,
    required_spots: set[str] | None = None,
    max_spots: int = 16,
) -> tuple[dict[str, dict[str, Any]], dict[str, float], dict[str, float], dict[str, dict[str, int]], float]:
    """Select local spots within 20m of the scene anchor (plus required spots) and compute exact metrics."""
    if staging_mode == "portable" or place.get("portable"):
        p = portable_place(place.get("game", ""), place.get("module", "global"))
        return p["spots"], p["distances_m"], p["detour_m"], p["clock_from"], p["free_floor_m2"]

    all_spots: dict[str, dict[str, Any]] = place.get("all_spots") or place.get("spots") or {}
    all_coords_raw: dict[str, dict[str, float]] = place.get("spot_coords") or {}
    obstacles = place.get("obstacles") or []

    req = set(required_spots or set())
    selected: list[str] = []
    # Always include required spots (e.g., script_state targets and owner mark)
    for s in sorted(req):
        if s in all_spots or s in all_coords_raw:
            selected.append(s)

    anchor = owner_coord
    if anchor is None:
        for s in selected:
            if s in all_coords_raw:
                anchor = (float(all_coords_raw[s]["x"]), float(all_coords_raw[s]["y"]))
                break

    candidates = [s for s in all_spots if s not in req]
    if anchor is not None:
        ox, oy = anchor
        candidates.sort(
            key=lambda s: math.hypot(
                all_coords_raw.get(s, {}).get("x", 0.0) - ox,
                all_coords_raw.get(s, {}).get("y", 0.0) - oy,
            )
        )
        pool = [
            s
            for s in candidates
            if math.hypot(
                all_coords_raw.get(s, {}).get("x", 0.0) - ox,
                all_coords_raw.get(s, {}).get("y", 0.0) - oy,
            ) <= 20.0
        ]
    else:
        pool = candidates

    for s in pool:
        if len(selected) >= max_spots:
            break
        selected.append(s)

    scene_spots: dict[str, dict[str, Any]] = {}
    scene_coords: dict[str, tuple[float, float, float]] = {}
    for s in selected:
        scene_spots[s] = all_spots.get(s, {"affordances": ["stand"], "room_for_more": True})
        c = all_coords_raw.get(s, {"x": 0.0, "y": 0.0, "yaw": 0.0})
        scene_coords[s] = (float(c["x"]), float(c["y"]), float(c["yaw"]))

    # Ensure at least 3 walkable spots within 12m of the anchor
    if anchor is None and scene_coords:
        first_c = next(iter(scene_coords.values()))
        anchor = (first_c[0], first_c[1])
    if anchor is not None:
        ox, oy = anchor
        within_12 = sum(1 for sx, sy, _ in scene_coords.values() if math.hypot(sx - ox, sy - oy) <= 12.0)
        if within_12 < 3:
            for s_name, s_coord in invented_spots(ox, oy).items():
                if within_12 >= 3:
                    break
                if s_name not in scene_spots:
                    scene_spots[s_name] = {"affordances": ["stand"], "room_for_more": True}
                    scene_coords[s_name] = s_coord
                    within_12 += 1

    if not scene_spots:
        p = portable_place(place.get("game", ""), place.get("module", "global"))
        return p["spots"], p["distances_m"], p["detour_m"], p["clock_from"], p["free_floor_m2"]

    if anchor is not None:
        ox, oy = anchor
        local_obstacles = [
            obs for obs in obstacles if math.hypot(obs[0] - ox, obs[1] - oy) <= 25.0
        ]
    else:
        local_obstacles = obstacles

    distances_m, detour_m, clock_from, free_floor = compute_distances_and_clocks(scene_coords, local_obstacles)
    return scene_spots, distances_m, detour_m, clock_from, free_floor


# ---------------------------------------------------------------------------
# DLG graph analysis, splitting & enrichment
# ---------------------------------------------------------------------------


def detect_staging_mode(
    dlg: dict[str, Any],
    module: str,
    owner_kind: str = "",
    owner_name: str = "",
    scene_has_stunt: bool | None = None,
) -> str:
    """Detect staging_mode: animated_cut, staged, computer, portable, or anchored."""
    if int(dlg.get("AnimatedCut") or 0) == 1:
        return "animated_cut"
    stunts = dlg.get("StuntList") or []
    if module.startswith("stunt_"):
        return "staged"
    if stunts and (scene_has_stunt is True or scene_has_stunt is None):
        return "staged"
    conv_type = int(dlg.get("ConversationType") or 0)
    if conv_type == 1:
        return "computer"
    if owner_kind == "placeable" and any(
        k in owner_name.lower() for k in ("computer", "terminal", "console", "intercom", "comm", "panel", "monitor")
    ):
        return "computer"
    if module == "global":
        return "portable"
    return "anchored"


def _scene_uses_stunt(
    scene_entry_indices: list[int],
    entries: list[dict[str, Any]],
    entry_data: dict[int, dict[str, Any]],
) -> bool:
    """Return True if at least one line in this scene uses stunt camera/animation features."""
    for ei in scene_entry_indices:
        e = entries[ei]
        if int(e.get("CameraAngle") or 0) == 5:
            return True
        if int(e.get("CameraAnimation") or 0) > 0:
            return True
        for anim in entry_data[ei]["original"].get("anims", ()):
            if str(anim.get("animation") or "").startswith("cut"):
                return True
    return False


def _resolve_alien_voice(
    vfs: GameVfs,
    dlg: dict[str, Any],
    entry: dict[str, Any],
) -> tuple[str | None, bool]:
    """Check TSL AlienRaceNode/AlienRaceOwner + alienvo.2da + emotion.2da."""
    if vfs.game != "tsl":
        return None, False
    race = int(entry.get("AlienRaceNode") or 0)
    if race <= 0 and not (entry.get("Speaker") or "").strip():
        race = int(dlg.get("AlienRaceOwner") or 0)
    if race <= 0:
        return None, False
    alienvo = vfs.get_2da("alienvo")
    emotion_2da = vfs.get_2da("emotion")
    if not alienvo or not emotion_2da:
        return None, True
    emo_row = int(entry.get("Emotion") or 0)
    emo_label = emotion_2da.get(emo_row, "label") or "normal"
    if emo_label.lower() == "silence":
        return None, True
    vo_base = alienvo.get(race, emo_label)
    if not vo_base:
        return None, True
    low = vo_base.lower()
    # Check variant 1..3 or exact name in sounds
    for cand in (low, f"{low}1", f"{low}2", f"{low}3"):
        if cand in vfs.sounds_all:
            return cand, True
    return None, True


_PHYSICAL_SCRIPT_CATEGORIES = {
    "moves",
    "jumps",
    "turns",
    "opens_door",
    "animates",
    "starts_fight",
    "fades",
}

_TRIVIAL_IDLE_ANIMS = {
    "stand_attention",
    "listen",
    "pause",
    "pause1",
    "pause2",
    "pause3",
    "standstill",
    "ready",
}


# Matches tools/face_lines/speech.py FITS = -1.5: recordings below this do not match English text (e.g. alien VO).
ALIEN_FITS_THRESHOLD = -1.5

# Generic non-English alien soundbank prefixes across K1 and TSL.
ALIEN_VOICE_PREFIXES = (
    "n_genhutt_",
    "n_ithorian_",
    "n_rodian_",
    "n_twilek_",
    "n_selkath_",
    "n_wookiee_",
    "n_duros_",
    "n_jawas_",
    "n_sandp_",
    "n_rakata_",
    "n_sullust_",
    "n_bith_",
    "n_gammor_",
    "n_aquali_",
    "n_trandosh_",
    # Actual K1 generic alien soundbank prefixes verified across streamwaves
    "n_genith_",
    "n_genjawa_",
    "n_gengamm_",
    "n_genbith_",
    "n_gsel2_",
    "n_grodian_",
    "n_gtrodian_",
    "n_gmtwilek_",
    "n_gftwilek_",
    "n_gtmtwlek_",
    "n_grakata_",
    "n_gduros_",
    "n_gtwook_",
    "n_gtusken_",
    "n_ghktusk_",
    "n_gtrand_",
    "n_gsasha_",
)


def _detect_voice_kind(
    voice: str | None,
    clean_text: str,
    notes: list[dict[str, str]],
    speaker_body_type: str,
    is_alien_race: bool,
    has_physical_action: bool,
    from_streamsounds: bool = False,
) -> str:
    """Classify line voice_kind into spoken, droid, alien, silent, or not_acted."""
    if not voice:
        if clean_text.strip() or notes or has_physical_action:
            return "silent"
        return "not_acted"
    vlow = voice.lower()
    if (
        speaker_body_type == "droid_astromech"
        or vlow.startswith(("n_t3m4", "p_t3m4", "t3m4", "c_drd", "avo_drd", "avo_ast", "n_drd", "n_gendro_"))
        or (from_streamsounds and ("drd" in vlow or "droid" in vlow or "beep" in vlow))
    ):
        return "droid"
    if (
        is_alien_race
        or vlow.startswith(("avo_", "n_al", "n_gw"))
        or vlow.startswith(ALIEN_VOICE_PREFIXES)
        or speaker_body_type == "wookiee"
        or from_streamsounds
        or (speaker_body_type == "alien_nonhuman" and any(vlow.startswith(p) for p in ("n_selk", "n_hutt", "n_ith", "n_jawa", "n_tusk", "n_rod", "n_twil", "n_raka", "n_duro", "n_quar", "n_gand", "n_gran", "n_bith", "n_sull", "n_gam")))
    ):
        return "alien"
    return "spoken"


def _anim_name(vfs: GameVfs, anim_id: int) -> str:
    """Resolve a DLG AnimList Animation number to a human-readable clip/row name."""
    if anim_id >= 10000:
        row = anim_id - 10000
        da = vfs.get_2da("dialoganimations")
        if da:
            nm = da.get(row, "name") or da.get(row, "label")
            if nm:
                return nm.lower()
        return f"dialog_anim_{row}"
    if 1000 <= anim_id < 1800:
        endings = ("", "w", "l", "wl")
        run = (anim_id - 1000) // 200
        num = (anim_id - 1000) % 200 + 1
        if 0 <= run < 4 and num <= 128:
            return f"cut{num:03d}{endings[run]}"
    return f"anim_{anim_id}"


def analyze_dlg_graph(dlg: dict[str, Any]) -> dict[str, Any]:
    """Compute reachability, edges, connected components of StartingList roots, and hub/loop nodes."""
    entries = dlg.get("EntryList") or []
    replies = dlg.get("ReplyList") or []
    starts = dlg.get("StartingList") or []

    # Adjacency: entry_idx -> list of (reply_idx, target_entry_idx, is_child)
    out_edges: dict[int, list[tuple[int, int, bool]]] = collections.defaultdict(list)
    in_edges: dict[int, list[str]] = collections.defaultdict(list)
    in_from_entry: dict[int, set[int]] = collections.defaultdict(set)
    in_link_conds: dict[int, list[tuple[int | None, tuple[str, ...]]]] = collections.defaultdict(list)
    is_child_target: set[int] = set()

    def _link_cond_names(link: dict[str, Any]) -> tuple[str, ...]:
        out: list[str] = []
        for sk in ("Active", "Active2"):
            sn = str(link.get(sk) or "").strip().lower()
            if sn:
                out.append(sn)
        return tuple(out)

    for ei, entry in enumerate(entries):
        for rlink in entry.get("RepliesList") or []:
            ri = rlink.get("Index")
            if not isinstance(ri, int) or not (0 <= ri < len(replies)):
                continue
            r_conds = _link_cond_names(rlink)
            reply = replies[ri]
            for elink in reply.get("EntriesList") or []:
                tei = elink.get("Index")
                if not isinstance(tei, int) or not (0 <= tei < len(entries)):
                    continue
                is_child = bool(elink.get("IsChild"))
                out_edges[ei].append((ri, tei, is_child))
                edge_id = f"E{ei}->R{ri}"
                if edge_id not in in_edges[tei]:
                    in_edges[tei].append(edge_id)
                in_from_entry[tei].add(ei)
                in_link_conds[tei].append((ei, r_conds + _link_cond_names(elink)))
                if is_child:
                    is_child_target.add(tei)

    start_indices: list[int] = []
    for slink in starts:
        ei = slink.get("Index")
        if isinstance(ei, int) and 0 <= ei < len(entries):
            if ei not in start_indices:
                start_indices.append(ei)
            if "start" not in in_edges[ei]:
                in_edges[ei].insert(0, "start")
            in_link_conds[ei].append((None, _link_cond_names(slink)))

    # BFS from each StartingList root to find reachable set per root
    root_reach: dict[int, set[int]] = {}
    all_reachable: set[int] = set()
    for root in start_indices:
        seen: set[int] = set()
        q = collections.deque([root])
        while q:
            cur = q.popleft()
            if cur in seen:
                continue
            seen.add(cur)
            for _, nxt, _ in out_edges.get(cur, ()):
                if nxt not in seen:
                    q.append(nxt)
        root_reach[root] = seen
        all_reachable |= seen

    # Group StartingList roots whose reachable sets overlap into connected components
    comp_roots: list[list[int]] = []
    comp_nodes: list[set[int]] = []
    for root in start_indices:
        rset = root_reach[root]
        overlapping = [idx for idx, cset in enumerate(comp_nodes) if cset & rset]
        if not overlapping:
            comp_roots.append([root])
            comp_nodes.append(set(rset))
        else:
            keep = overlapping[0]
            comp_roots[keep].append(root)
            comp_nodes[keep] |= rset
            for extra in reversed(overlapping[1:]):
                comp_roots[keep].extend(comp_roots.pop(extra))
                comp_nodes[keep] |= comp_nodes.pop(extra)

    # Detect loop / hub nodes (may_reset):
    # - Secondary openings in a multi-root component
    # - Nodes reached via IsChild link or with >= 2 distinct predecessor entries (hub/return)
    # - Nodes that are part of a cycle (reachable from themselves in >=1 steps)
    may_reset: set[int] = set(is_child_target)
    for roots in comp_roots:
        for r in roots[1:]:
            may_reset.add(r)
    for ei in all_reachable:
        if len(in_from_entry[ei]) >= 2:
            may_reset.add(ei)
        # Quick cycle check
        q = collections.deque(nxt for _, nxt, _ in out_edges.get(ei, ()))
        seen_c: set[int] = set()
        while q:
            c = q.popleft()
            if c == ei:
                may_reset.add(ei)
                break
            if c in seen_c:
                continue
            seen_c.add(c)
            for _, nxt, _ in out_edges.get(c, ()):
                if nxt not in seen_c:
                    q.append(nxt)

    unreachable = [ei for ei in range(len(entries)) if ei not in all_reachable]

    return {
        "out_edges": out_edges,
        "in_edges": in_edges,
        "in_link_conds": in_link_conds,
        "start_indices": start_indices,
        "components": list(zip(comp_roots, comp_nodes)),
        "all_reachable": all_reachable,
        "unreachable": unreachable,
        "may_reset": may_reset,
    }


def split_component(
    roots: list[int],
    nodes: set[int],
    out_edges: dict[int, list[tuple[int, int, bool]]],
    voiced_set: set[int],
    max_voiced: int = 30,
    max_total: int = 180,
) -> list[list[int]]:
    """Split a connected component into sequential chunks of <= max_voiced voiced lines (and <= max_total lines).

    Guarantees every chunk is cleanly cut at topic/branch boundaries where possible
    and preserves reachability from start / continues_from edges.
    """
    voiced_in_comp = [n for n in nodes if n in voiced_set]
    if len(voiced_in_comp) <= max_voiced and len(nodes) <= max_total:
        # Order nodes via DFS/topic order from roots so reading order is natural
        ordered: list[int] = []
        seen: set[int] = set()

        def dfs(u: int) -> None:
            if u in seen or u not in nodes:
                return
            seen.add(u)
            ordered.append(u)
            for _, v, is_child in out_edges.get(u, ()):
                if not is_child and v in nodes and v not in seen:
                    dfs(v)
            for _, v, is_child in out_edges.get(u, ()):
                if is_child and v in nodes and v not in seen:
                    dfs(v)

        for r in roots:
            dfs(r)
        for n in sorted(nodes):
            if n not in seen:
                dfs(n)
        return [ordered]

    # Build a spanning forest rooted at `roots` (BFS order ensures shortest path from roots)
    tree_children: dict[int, list[int]] = collections.defaultdict(list)
    visited: set[int] = set()
    q: collections.deque[int] = collections.deque()
    for r in roots:
        if r not in visited:
            visited.add(r)
            q.append(r)
    while q:
        u = q.popleft()
        for _, v, _ in out_edges.get(u, ()):
            if v in nodes and v not in visited:
                visited.add(v)
                tree_children[u].append(v)
                q.append(v)

    def subtree_nodes(u: int) -> list[int]:
        res = [u]
        for ch in tree_children.get(u, ()):
            res.extend(subtree_nodes(ch))
        return res

    chunks: list[list[int]] = []
    current: list[int] = []
    current_voiced = 0

    def flush() -> None:
        nonlocal current, current_voiced
        if current:
            chunks.append(current)
            current = []
            current_voiced = 0

    def pack_node(u: int) -> None:
        nonlocal current, current_voiced
        sub = subtree_nodes(u)
        sub_v = sum(1 for x in sub if x in voiced_set)
        if current_voiced + sub_v <= max_voiced and len(current) + len(sub) <= max_total:
            current.extend(sub)
            current_voiced += sub_v
            return
        if current and sub_v <= max_voiced and len(sub) <= max_total:
            flush()
            current.extend(sub)
            current_voiced += sub_v
            return
        u_v = 1 if u in voiced_set else 0
        if current and (current_voiced + u_v > max_voiced or len(current) + 1 > max_total):
            flush()
        current.append(u)
        current_voiced += u_v
        for ch in tree_children.get(u, ()):
            pack_node(ch)

    for r in roots:
        pack_node(r)
    flush()

    placed = {x for ch in chunks for x in ch}
    missing = sorted(nodes - placed)
    if missing:
        if chunks:
            chunks[-1].extend(missing)
        else:
            chunks.append(missing)
    return chunks


def compute_facts_digest(facts_without_digest: dict[str, Any]) -> str:
    """Compute deterministic sha256:<32 hex> digest over canonical JSON."""
    payload = json.dumps(facts_without_digest, sort_keys=True, ensure_ascii=False, separators=(",", ":")).encode("utf8")
    return "sha256:" + hashlib.sha256(payload).hexdigest()[:32]


def _load_lines_py_data(lines_dir: Path | None, voice: str | None) -> dict[str, Any] | None:
    if not lines_dir or not voice:
        return None
    p = lines_dir / f"{voice}.json"
    if not p.is_file():
        return None
    try:
        return json.loads(p.read_text("utf8"))
    except (OSError, json.JSONDecodeError):
        return None


def _summarize_audio(ldata: dict[str, Any]) -> dict[str, Any]:
    out: dict[str, Any] = {}
    for src, dst in (("hz", "hz"), ("level", "level_db"), ("effort", "effort"), ("fits", "fits")):
        if src in ldata:
            out[dst] = ldata[src]
    loud = ldata.get("loudness")
    if isinstance(loud, list) and loud:
        out["loudness_min"] = round(min(loud), 1)
        out["loudness_max"] = round(max(loud), 1)
        out["loudness_mean"] = round(sum(loud) / len(loud), 1)
    pitch = ldata.get("pitch")
    if isinstance(pitch, list) and pitch:
        out["pitch_min"] = round(min(pitch), 2)
        out["pitch_max"] = round(max(pitch), 2)
    return out


# ---------------------------------------------------------------------------
# Full extraction & counting
# ---------------------------------------------------------------------------


def count_game(vfs: GameVfs, module_filter: str | None = None, dlg_filter: str | None = None) -> dict[str, Any]:
    """Compute both baseline (MASTER-PROMPT verified) and enriched counts for a game."""
    dlgs = vfs.load_all_dlgs(module_filter=module_filter, dlg_filter=dlg_filter)
    # Baseline: matches MASTER-PROMPT.md table (strref-only .wav for TSL; text-or-comment .wav for K1)
    b_convs = 0
    b_voiced = 0
    b_unvoiced = 0
    b_unique: set[str] = set()

    # Enriched: includes inline CExoLocString substrings, comments, and .mp3 stream files
    e_convs = 0
    e_voiced = 0
    e_unvoiced = 0
    e_unique: set[str] = set()

    for _, _, raw, _ in dlgs:
        try:
            d = parse_gff(raw)
        except Exception:
            continue
        entries = d.get("EntryList") or []

        cv_b, cu_b, set_b = 0, 0, set()
        cv_e, cu_e, set_e = 0, 0, set()
        for entry in entries:
            loc = entry.get("Text")
            txt_b, tlk_snd_b = resolve_locstring(loc, vfs.tlk, allow_inline=False)
            txt_e, tlk_snd_e = resolve_locstring(loc, vfs.tlk, allow_inline=True)
            comment = (entry.get("Comment") or "").strip()

            vo_b = (entry.get("VO_ResRef") or entry.get("Sound") or tlk_snd_b or "").lower()
            vo_e = (entry.get("VO_ResRef") or entry.get("Sound") or tlk_snd_e or "").lower()

            has_content_b = bool(txt_b.strip() or comment) if vfs.game == "k1" else bool(txt_b.strip())
            if vo_b and vo_b in vfs.sounds_wav and has_content_b:
                cv_b += 1
                set_b.add(vo_b)
            else:
                cu_b += 1

            has_content_e = bool(txt_e.strip() or comment)
            if vo_e and vo_e in vfs.sounds_all and has_content_e:
                cv_e += 1
                set_e.add(vo_e)
            else:
                cu_e += 1

        if cv_b > 0:
            b_convs += 1
            b_voiced += cv_b
            b_unvoiced += cu_b
            b_unique |= set_b
        if cv_e > 0:
            e_convs += 1
            e_voiced += cv_e
            e_unvoiced += cu_e
            e_unique |= set_e

    return {
        "game": vfs.game,
        "baseline": {
            "voiced_convs": b_convs,
            "voiced_lines": b_voiced,
            "unique_recordings": len(b_unique),
            "unvoiced_lines": b_unvoiced,
        },
        "enriched": {
            "voiced_convs": e_convs,
            "voiced_lines": e_voiced,
            "unique_recordings": len(e_unique),
            "unvoiced_lines": e_unvoiced,
        },
    }


def _find_owner_info(place: dict[str, Any], dlg_name: str, vfs: GameVfs, module: str) -> dict[str, Any]:
    """Find the creature or placeable that owns a DLG in a module."""
    low_dlg = dlg_name.lower()
    for c in place.get("creatures") or []:
        if c.get("conversation") == low_dlg:
            return {
                "kind": "creature",
                "tag": c.get("tag", ""),
                "name": c.get("name", ""),
                "template": c.get("template", ""),
                "appearance_row": c.get("appearance_row", -1),
                "appearance_label": c.get("appearance_label", ""),
                "spot": c.get("spot", ""),
                "coord": (float(c.get("x", 0.0)), float(c.get("y", 0.0))),
            }
    for o in place.get("objects") or []:
        if o.get("conversation") == low_dlg:
            return {
                "kind": "placeable",
                "tag": o.get("tag", ""),
                "name": o.get("name", ""),
                "template": o.get("template", ""),
                "appearance_row": -1,
                "appearance_label": o.get("appearance", ""),
                "spot": o.get("spot", ""),
                "coord": (float(o.get("x", 0.0)), float(o.get("y", 0.0))),
            }
    # Try resolving a UTC with the same name as the DLG
    utc_raw = vfs.get_resource(low_dlg, RES_UTC, module)
    if utc_raw:
        try:
            utc = parse_gff(utc_raw)
            fn, _ = resolve_locstring(utc.get("FirstName"), vfs.tlk)
            ln, _ = resolve_locstring(utc.get("LastName"), vfs.tlk)
            full = " ".join(p for p in (fn.strip(), ln.strip()) if p).strip()
            app_row = int(utc.get("Appearance_Type") or -1)
            app_da = vfs.get_2da("appearance")
            app_label = app_da.get(app_row, "label") if (app_da and app_row >= 0) else ""
            return {
                "kind": "creature",
                "tag": str(utc.get("Tag") or low_dlg),
                "name": full,
                "template": low_dlg,
                "appearance_row": app_row,
                "appearance_label": app_label or "",
                "spot": "",
                "coord": None,
            }
        except Exception:
            pass
    return {
        "kind": "",
        "tag": "",
        "name": "",
        "template": "",
        "appearance_row": -1,
        "appearance_label": "",
        "spot": "",
        "coord": None,
    }


def _lookup_tag_creature(
    tag: str,
    place: dict[str, Any],
    vfs: GameVfs,
    module: str,
) -> dict[str, Any]:
    """Look up display name & appearance for a Speaker/Listener tag."""
    low = tag.lower()
    for c in place.get("creatures") or []:
        if (c.get("tag") or "").lower() == low:
            return c
    for o in place.get("objects") or []:
        if (o.get("tag") or "").lower() == low:
            return o
    # Try UTC template by tag or p_<tag>
    for cand in (low, f"p_{low}", f"n_{low}"):
        utc_raw = vfs.get_resource(cand, RES_UTC, module)
        if utc_raw:
            try:
                utc = parse_gff(utc_raw)
                fn, _ = resolve_locstring(utc.get("FirstName"), vfs.tlk)
                ln, _ = resolve_locstring(utc.get("LastName"), vfs.tlk)
                full = " ".join(p for p in (fn.strip(), ln.strip()) if p).strip()
                app_row = int(utc.get("Appearance_Type") or -1)
                app_da = vfs.get_2da("appearance")
                app_label = app_da.get(app_row, "label") if (app_da and app_row >= 0) else ""
                return {
                    "tag": str(utc.get("Tag") or tag),
                    "name": full,
                    "template": cand,
                    "appearance_row": app_row,
                    "appearance_label": app_label or "",
                }
            except Exception:
                pass
    return {"tag": tag, "name": "", "template": "", "appearance_row": -1, "appearance_label": ""}


def has_own_body(tag: str, first: str, place: dict[str, Any]) -> bool:
    """Whether a tag means another body than the first tag of the same character.

    Many tags are only invisible targets of a look or a camera, and those stay the same person. Several droids or
    thugs with one name each have a body of their own."""
    low, first = tag.strip().lower(), first.strip().lower()
    if not low or not first or low == first or low == "owner" or "invis" in low:
        return False
    if any((c.get("tag") or "").lower() == low for c in place.get("creatures") or []):
        return True
    return low.rstrip("0123456789") == first.rstrip("0123456789")


def build_scene_facts(
    vfs: GameVfs,
    module: str,
    dlg_name: str,
    dlg: dict[str, Any],
    place: dict[str, Any],
    also_in: list[str],
    limits_map: dict[str, list[str]],
    lines_dir: Path | None,
    first_version_index: dict[str, dict[tuple[str, str], dict[str, str]]],
) -> tuple[list[dict[str, Any]], list[dict[str, Any]], list[dict[str, Any]]]:
    """Build all scene facts dicts for one DLG, plus unreachable voiced records and recordings rows."""
    entries = dlg.get("EntryList") or []
    replies = dlg.get("ReplyList") or []
    graph = analyze_dlg_graph(dlg)
    routines = vfs.get_routines()

    owner_info = _find_owner_info(place, dlg_name, vfs, module)
    companions = TSL_COMPANIONS if vfs.game == "tsl" else K1_COMPANIONS
    owner_canon = canonical_character(
        tag=owner_info.get("tag", ""),
        display_name=owner_info.get("name", ""),
        dlg_name=dlg_name,
        template=owner_info.get("template", ""),
        game=vfs.game,
    )
    owner_slug = make_slug(owner_canon, "owner")
    if owner_slug == "player":
        owner_slug = "speaker"

    # If owner_info has no coord (e.g. 101atton where creature tag is Atton), match owner_canon against place creatures/waypoints
    if owner_info.get("coord") is None:
        matched_creature = None
        for c in place.get("creatures") or []:
            c_canon = canonical_character(
                tag=c.get("tag", ""),
                display_name=c.get("name", ""),
                template=c.get("template", ""),
                game=vfs.game,
            )
            if c_canon == owner_canon or (c.get("tag") or "").lower() == owner_canon.lower():
                matched_creature = c
                break
        if matched_creature is not None:
            owner_info = dict(owner_info)
            owner_info["coord"] = (float(matched_creature.get("x", 0.0)), float(matched_creature.get("y", 0.0)))
            if not owner_info.get("spot"):
                owner_info["spot"] = matched_creature.get("spot", "")
            if not owner_info.get("kind"):
                owner_info["kind"] = "creature"
            if not owner_info.get("tag"):
                owner_info["tag"] = matched_creature.get("tag", "")
            if not owner_info.get("name"):
                owner_info["name"] = matched_creature.get("name", "")
            if not owner_info.get("template"):
                owner_info["template"] = matched_creature.get("template", "")
            if owner_info.get("appearance_row", -1) < 0:
                owner_info["appearance_row"] = matched_creature.get("appearance_row", -1)
            if not owner_info.get("appearance_label"):
                owner_info["appearance_label"] = matched_creature.get("appearance_label", "")
        else:
            # Try matching owner_canon against place waypoints
            oc_low = owner_canon.lower()
            for wp in place.get("waypoints") or []:
                wp_blob = f"{wp.get('tag', '')} {wp.get('name', '')}".lower()
                if oc_low and len(oc_low) >= 3 and oc_low in wp_blob:
                    owner_info = dict(owner_info)
                    owner_info["coord"] = (float(wp.get("x", 0.0)), float(wp.get("y", 0.0)))
                    break

    # Resolve all entries up front
    entry_data: dict[int, dict[str, Any]] = {}
    voiced_indices: set[int] = set()
    recordings_rows: list[dict[str, Any]] = []

    # Map raw speaker tags -> actor slug, and collect cast_info
    cast_defs: dict[str, dict[str, Any]] = {}
    cast_info: dict[str, dict[str, Any]] = {}
    tag_to_slug: dict[str, str] = {}

    def ensure_actor(raw_tag: str, is_owner: bool = False, is_player: bool = False) -> str:
        if is_player:
            if "player" not in cast_defs:
                cast_defs["player"] = {
                    "binding": {"kind": "player"},
                    "presence": "always",
                    "body_type": "humanoid",
                    "limits": list(limits_map.get("player", [])),
                }
                cast_info["player"] = {
                    "display_name": "Player",
                    "tag": "PLAYER",
                    "canonical_character": "player",
                }
            return "player"

        if is_owner or not raw_tag or (owner_info.get("tag") and raw_tag.lower() == owner_info["tag"].lower()):
            if owner_slug not in cast_defs:
                bt = infer_body_type(
                    owner_canon,
                    owner_info.get("appearance_label", ""),
                    owner_info.get("tag", ""),
                    owner_info.get("name", ""),
                )
                lims = list(limits_map.get(owner_slug, limits_map.get(owner_canon, [])))
                cast_defs[owner_slug] = {
                    "binding": {"kind": "owner"},
                    "presence": "always",
                    "body_type": bt,
                    "limits": lims,
                }
                cast_info[owner_slug] = {
                    "display_name": owner_info.get("name") or owner_info.get("tag") or dlg_name,
                    "tag": owner_info.get("tag") or "",
                    "template": owner_info.get("template") or "",
                    "appearance_row": owner_info.get("appearance_row", -1),
                    "appearance_label": owner_info.get("appearance_label", ""),
                    "canonical_character": owner_canon,
                }
                if owner_info.get("tag"):
                    tag_to_slug[owner_info["tag"].lower()] = owner_slug
                tag_to_slug.setdefault(owner_canon.lower(), owner_slug)
                tag_to_slug.setdefault(owner_slug, owner_slug)
            return owner_slug

        low = raw_tag.lower()
        if low in ("player", "pc"):
            return ensure_actor("", is_player=True)
        if low == "owner":
            return ensure_actor("", is_owner=True)
        if low in tag_to_slug:
            return tag_to_slug[low]

        cinfo = _lookup_tag_creature(raw_tag, place, vfs, module)
        canon = canonical_character(
            tag=raw_tag,
            display_name=cinfo.get("name", ""),
            template=cinfo.get("template", ""),
            game=vfs.game,
        )
        slug = make_slug(canon, "a")
        if slug == "player":
            slug = make_slug(f"npc_{raw_tag}", "a")
        if slug in cast_defs and (slug != owner_slug or has_own_body(raw_tag, owner_info.get("tag") or "", place)):
            # Disambiguate if two different tags map to the same non-companion generic slug
            if canon not in companions:
                base = slug
                n = 2
                while f"{base}_{n}" in cast_defs:
                    n += 1
                slug = f"{base}_{n}"
        tag_to_slug[low] = slug
        if slug not in cast_defs:
            bt = infer_body_type(
                canon,
                cinfo.get("appearance_label", ""),
                raw_tag,
                cinfo.get("name", ""),
            )
            presence = "optional_companion" if canon in companions else "always"
            lims = list(limits_map.get(slug, limits_map.get(canon, [])))
            cast_defs[slug] = {
                "binding": {"kind": "tag", "tag": raw_tag[:32]},
                "presence": presence,
                "body_type": bt,
                "limits": lims,
            }
            cast_info[slug] = {
                "display_name": cinfo.get("name") or raw_tag,
                "tag": raw_tag,
                "template": cinfo.get("template", ""),
                "appearance_row": cinfo.get("appearance_row", -1),
                "appearance_label": cinfo.get("appearance_label", ""),
                "canonical_character": canon,
            }
        return slug

    # Pre-register player & owner definitions (they are only added to scene_cast if they participate)
    ensure_actor("", is_owner=True)
    ensure_actor("", is_player=True)

    # First pass over all entries to resolve text, voice, notes, speaker, replies
    include_comment = vfs.game == "k1"
    conditions: dict[str, str] = {}

    def record_condition(link: dict[str, Any]) -> list[str]:
        conds: list[str] = []
        for s_key, not_key in (("Active", "Not"), ("Active2", "Not2")):
            sname = str(link.get(s_key) or "").strip().lower()
            if sname:
                neg = bool(link.get(not_key))
                cslug = make_slug(("not_" if neg else "") + sname, "cond")
                if cslug not in conditions:
                    conditions[cslug] = f"{'NOT ' if neg else ''}{sname}"
                conds.append(cslug)
        return conds

    for slink in dlg.get("StartingList") or []:
        record_condition(slink)

    for ei, entry in enumerate(entries):
        raw_text, tlk_snd = resolve_locstring(entry.get("Text"), vfs.tlk, allow_inline=True)
        comment = (entry.get("Comment") or "").strip()

        # Voice resolution priority:
        # 1) TSL alien_vo from AlienRaceNode/AlienRaceOwner + alienvo.2da
        # 2) Sound if it exists in streamwaves/streamvoice (non-streamsounds voice folders)
        # 3) VO_ResRef if it exists in vfs.sounds_all
        # 4) Sound if it exists in vfs.sounds_all (including streamsounds)
        # 5) tlk_snd if it exists in vfs.sounds_all
        vo_field = str(entry.get("VO_ResRef") or "").strip().lower()
        snd_field = str(entry.get("Sound") or "").strip().lower()
        tlk_field = (tlk_snd or "").strip().lower()
        alien_vo, is_alien_race = _resolve_alien_voice(vfs, dlg, entry)
        vo_from_streamsounds = False
        if alien_vo:
            vo_resref = alien_vo
        elif snd_field and snd_field in vfs.sounds_voice:
            vo_resref = snd_field
        elif vo_field and vo_field in vfs.sounds_all:
            vo_resref = vo_field
            vo_from_streamsounds = vo_field not in vfs.sounds_voice
        elif snd_field and snd_field in vfs.sounds_all:
            vo_resref = snd_field
            vo_from_streamsounds = True
        elif tlk_field and tlk_field in vfs.sounds_all:
            vo_resref = tlk_field
            vo_from_streamsounds = tlk_field not in vfs.sounds_voice
        else:
            vo_resref = None

        notes = extract_notes(raw_text, comment=comment, include_comment=include_comment)
        clean_text = clean_spoken_text(raw_text)
        # If K1CP entry has voice + comment but empty text (e.g. unk41_mission), keep it voiced
        has_voice_content = bool(clean_text.strip() or raw_text.strip() or comment)
        voice = vo_resref if (vo_resref and has_voice_content) else None
        # Ensure voice matches schema pattern ^[a-z0-9_]{1,32}$
        if voice and not re.match(r"^[a-z0-9_]{1,32}$", voice):
            voice = None

        spk_raw = str(entry.get("Speaker") or "").strip()
        spk_slug = ensure_actor(spk_raw, is_owner=(not spk_raw))
        lst_raw = str(entry.get("Listener") or "").strip()
        explicit_lst = ensure_actor(lst_raw) if (lst_raw and "invis" not in lst_raw.lower()) else None

        # Outgoing replies
        reply_items: list[dict[str, Any]] = []
        has_nonempty_reply = False
        for rlink in entry.get("RepliesList") or []:
            ri = rlink.get("Index")
            if not isinstance(ri, int) or not (0 <= ri < len(replies)):
                continue
            rnode = replies[ri]
            r_raw_text, _ = resolve_locstring(rnode.get("Text"), vfs.tlk, allow_inline=True)
            r_clean = clean_spoken_text(r_raw_text)
            if r_clean.strip():
                has_nonempty_reply = True
            r_conds = record_condition(rlink)
            next_nodes: list[str] = []
            for elink in rnode.get("EntriesList") or []:
                tei = elink.get("Index")
                if isinstance(tei, int) and 0 <= tei < len(entries):
                    record_condition(elink)
                    next_nodes.append(f"E{tei}")
            reply_items.append({
                "edge": f"E{ei}->R{ri}",
                "reply": f"R{ri}",
                "text": r_clean,
                "next": next_nodes,
                "conditions": r_conds,
            })
        can_wait = has_nonempty_reply or len(reply_items) >= 2

        # Scripts on entry
        entry_scripts = scripts_of(entry)

        # Original animations & camera metadata
        anims_out = []
        anim_raw_parts: list[str] = []
        for a in entry.get("AnimList") or []:
            part = str(a.get("Participant") or "").strip()
            aid = int(a.get("Animation") or 0)
            anim_raw_parts.append(part)
            anims_out.append({
                "participant": ensure_actor(part, is_owner=(not part)) if part else owner_slug,
                "animation": _anim_name(vfs, aid),
                "animation_id": aid,
            })

        fade_type = int(entry.get("FadeType") or 0)
        delay_raw = entry.get("Delay")
        delay_s = float(delay_raw) if (isinstance(delay_raw, int) and 0 < delay_raw < 0xFFFFFFFF) else None

        has_meaningful_anims = any(a["animation"] not in _TRIVIAL_IDLE_ANIMS for a in anims_out)
        has_physical_base = bool(has_meaningful_anims or fade_type)
        voice_kind = _detect_voice_kind(
            voice,
            clean_text,
            notes,
            cast_defs[spk_slug]["body_type"],
            is_alien_race,
            has_physical_base,
            from_streamsounds=vo_from_streamsounds,
        )
        if voice:
            voiced_indices.add(ei)

        # Word timings & duration
        ldata = _load_lines_py_data(lines_dir, voice)
        spk_body_type = cast_defs[spk_slug]["body_type"]
        if ldata is not None and voice_kind == "spoken":
            fits_val = ldata.get("fits")
            if (
                (spk_body_type in ("alien_nonhuman", "wookiee") or is_alien_race)
                and isinstance(fits_val, (int, float))
                and not isinstance(fits_val, bool)
                and fits_val < ALIEN_FITS_THRESHOLD
            ):
                voice_kind = "alien"
        words_measured = False
        audio_summary: dict[str, Any] | None = None
        if ldata is not None and voice_kind == "spoken":
            duration_s = round(max(0.1, float(ldata.get("length") or 1.0)), 3)
            raw_words = ldata.get("words") or []
            if raw_words:
                words = restore_accented_words(raw_words, clean_text)
                words_measured = True
            else:
                words = estimate_word_timings(clean_text, duration_s)
                words_measured = False
            audio_summary = _summarize_audio(ldata)
        elif ldata is not None and voice is not None:
            duration_s = round(max(0.1, float(ldata.get("length") or 1.0)), 3)
            words = []
            words_measured = True
            audio_summary = _summarize_audio(ldata)
        else:
            wav_dur = wav_duration_s(vfs.sounds_all[voice]) if (voice and voice in vfs.sounds_all) else None
            if wav_dur is not None and wav_dur >= 0.15:
                duration_s = round(min(600.0, wav_dur), 3)
            elif delay_s is not None:
                duration_s = round(min(600.0, max(0.5, delay_s)), 3)
            else:
                duration_s = round(min(600.0, max(1.0, 0.1125 * len(clean_text))), 3)
            words = estimate_word_timings(clean_text, duration_s) if voice_kind == "spoken" else []

        orig_meta: dict[str, Any] = {}
        if anims_out:
            orig_meta["anims"] = anims_out
        cam_angle = int(entry.get("CameraAngle") or 0)
        cam_id = int(entry.get("CameraID") or -1)
        cam_anim = int(entry.get("CameraAnimation") or 0)
        if cam_angle:
            orig_meta["camera_angle"] = cam_angle
        if cam_id >= 0:
            orig_meta["camera_id"] = cam_id
        if cam_anim:
            orig_meta["camera_animation"] = cam_anim
        if fade_type:
            orig_meta["fade"] = {
                "type": fade_type,
                "delay": round(float(entry.get("FadeDelay") or 0.0), 3),
                "length": round(float(entry.get("FadeLength") or 0.0), 3),
            }
        if delay_s is not None:
            orig_meta["delay_s"] = delay_s

        entry_data[ei] = {
            "node": f"E{ei}",
            "voice": voice,
            "voice_kind": voice_kind,
            "speaker": spk_slug,
            "raw_speaker": spk_raw,
            "explicit_listener": explicit_lst,
            "is_alien_race": is_alien_race,
            "from_streamsounds": vo_from_streamsounds,
            "has_physical_base": has_physical_base,
            "anim_raw_parts": anim_raw_parts,
            "duration_s": duration_s,
            "can_wait": can_wait,
            "may_reset": ei in graph["may_reset"],
            "text": clean_text,
            "raw_text": raw_text,
            "words": words,
            "words_measured": words_measured,
            "audio": audio_summary,
            "notes": notes,
            "replies": reply_items,
            "entry_scripts": entry_scripts,
            "original": orig_meta,
        }

    # Log unreachable voiced entries
    unreachable_rows: list[dict[str, Any]] = []
    for ei in graph["unreachable"]:
        ed = entry_data[ei]
        if ed["voice"]:
            unreachable_rows.append({
                "game": vfs.game,
                "module": module,
                "dlg": dlg_name,
                "node": ed["node"],
                "voice": ed["voice"],
                "speaker": ed["speaker"],
                "text": ed["text"],
            })

    # Inspect scripts & detect script_state (need spot_tags from place)
    place_spot_tags: dict[str, str] = place.get("spot_tags") or {}
    all_script_summaries: dict[int, list[dict[str, Any]]] = {}
    all_script_states: dict[int, dict[str, dict[str, str]]] = {}

    for ei, ed in entry_data.items():
        if ei not in graph["all_reachable"]:
            continue
        s_list: list[dict[str, Any]] = []
        s_state: dict[str, dict[str, str]] = {}
        has_physical_script = False
        for sn, pstr, numbers in ed["entry_scripts"]:
            ncs_raw = vfs.get_resource(sn, RES_NCS, module)
            summary, moved = summarize_ncs(
                sn,
                ncs_raw,
                routines,
                tag_to_slug,
                place_spot_tags,
                owner_slug=owner_slug,
                params_str=pstr,
                numbers=numbers,
            )
            s_list.append(summary)
            if any(cat in _PHYSICAL_SCRIPT_CATEGORIES for cat in summary.get("summary", ())):
                has_physical_script = True
            for who, st in moved.items():
                if who in cast_defs:
                    s_state[who] = st
        all_script_summaries[ei] = s_list
        all_script_states[ei] = s_state
        # Finalize voice_kind for empty voiceless lines using physical script inspection
        if not ed["voice"]:
            ed["voice_kind"] = _detect_voice_kind(
                None,
                ed["text"],
                ed["notes"],
                cast_defs[ed["speaker"]]["body_type"],
                ed["is_alien_race"],
                ed["has_physical_base"] or has_physical_script,
                from_streamsounds=ed["from_streamsounds"],
            )

    # Build scenes from connected components of StartingList roots (with voiced lines)
    scenes: list[dict[str, Any]] = []
    scene_counter = 0
    is_later_version = dlg_name in first_version_index
    first_ver_lines = first_version_index.get(dlg_name, {})
    place_coords_raw: dict[str, dict[str, float]] = place.get("spot_coords") or {}

    def _is_party_cond(cname: str) -> bool:
        low = cname.lower()
        return any(k in low for k in ("inparty", "partymember", "isavailable", "pm", "npm", "party_"))

    for comp_roots, comp_nodes in graph["components"]:
        if not (comp_nodes & voiced_indices):
            continue
        chunks = split_component(comp_roots, comp_nodes, graph["out_edges"], voiced_indices, max_voiced=30)

        # Assign scene slugs to every chunk first so continues_from can reference them
        chunk_slugs: list[str] = []
        node_to_chunk: dict[int, int] = {}
        for ci, ch in enumerate(chunks):
            scene_counter += 1
            s_slug = make_slug(f"{dlg_name}_{scene_counter:02d}", "s")
            chunk_slugs.append(s_slug)
            for n in ch:
                node_to_chunk[n] = ci

        for ci, ch in enumerate(chunks):
            ch_set = set(ch)
            s_slug = chunk_slugs[ci]

            # Per-scene staging_mode
            scene_has_stunt = _scene_uses_stunt(ch, entries, entry_data)
            scene_staging_mode = detect_staging_mode(
                dlg,
                module,
                owner_kind=owner_info.get("kind", ""),
                owner_name=owner_info.get("name", ""),
                scene_has_stunt=scene_has_stunt,
            )

            # Build strictly acyclic continues_from edges (ONLY from strictly earlier chunks prev_ci < ci)
            continues_by_scene: dict[str, list[str]] = collections.defaultdict(list)
            external_in_edges: set[str] = set()
            for n in ch:
                for edge in graph["in_edges"].get(n, ()):
                    if edge == "start":
                        continue
                    src_node = int(edge.split("->", 1)[0][1:])
                    if src_node not in ch_set and src_node in node_to_chunk:
                        prev_ci = node_to_chunk[src_node]
                        if prev_ci < ci:
                            prev_slug = chunk_slugs[prev_ci]
                            if edge not in continues_by_scene[prev_slug]:
                                continues_by_scene[prev_slug].append(edge)
                            external_in_edges.add(edge)

            # Determine per-scene anchor coordinate and required spots
            scene_required_spots: set[str] = set()
            if owner_info.get("spot"):
                scene_required_spots.add(owner_info["spot"])
            script_ref_coords: list[tuple[float, float]] = []
            for n in ch:
                for st in all_script_states.get(n, {}).values():
                    sp = st.get("spot")
                    if sp:
                        scene_required_spots.add(sp)
                        if sp in place_coords_raw:
                            script_ref_coords.append((float(place_coords_raw[sp]["x"]), float(place_coords_raw[sp]["y"])))
                for s_sum in all_script_summaries.get(n, ()):
                    for s_str in s_sum.get("strings", ()):
                        sp = place_spot_tags.get(s_str.lower())
                        if sp and sp in place_coords_raw:
                            script_ref_coords.append((float(place_coords_raw[sp]["x"]), float(place_coords_raw[sp]["y"])))

            anchor_coord: tuple[float, float] | None = owner_info.get("coord")
            if anchor_coord is None and script_ref_coords:
                anchor_coord = script_ref_coords[0]

            # Build real participating cast for this scene (do NOT blindly add owner_slug or player)
            scene_cast_keys: set[str] = set()
            for n in ch:
                ed = entry_data[n]
                is_invis_spk = "invis" in ed["raw_speaker"].lower()
                if not (is_invis_spk and ed["voice_kind"] == "not_acted"):
                    if not (ed["voice_kind"] == "not_acted" and not ed["raw_speaker"] and ed["speaker"] == owner_slug):
                        scene_cast_keys.add(ed["speaker"])
                if ed["explicit_listener"]:
                    scene_cast_keys.add(ed["explicit_listener"])
                for anim, raw_part in zip(ed["original"].get("anims", ()), ed["anim_raw_parts"]):
                    if "invis" in raw_part.lower():
                        continue
                    if ed["voice_kind"] == "not_acted" and not raw_part and anim["participant"] == owner_slug:
                        continue
                    scene_cast_keys.add(anim["participant"])
                for who in all_script_states.get(n, ()):
                    scene_cast_keys.add(who)

            # Drop ghost DLG-filename owner when it has no matched creature/placeable and 0 voiced lines in this chunk
            ghost_owner_remap: str | None = None
            if not owner_info.get("kind") and owner_slug in scene_cast_keys:
                owner_has_voice = any(entry_data[n]["speaker"] == owner_slug and entry_data[n]["voice"] for n in ch)
                real_voiced_spk = next(
                    (
                        entry_data[n]["speaker"]
                        for n in ch
                        if entry_data[n]["voice"]
                        and entry_data[n]["speaker"] != owner_slug
                        and entry_data[n]["speaker"] in scene_cast_keys
                    ),
                    None,
                )
                if not owner_has_voice and real_voiced_spk is not None:
                    ghost_owner_remap = real_voiced_spk
                    scene_cast_keys.discard(owner_slug)
                    for n in ch:
                        if entry_data[n]["speaker"] == owner_slug:
                            entry_data[n]["speaker"] = ghost_owner_remap
                        if entry_data[n]["explicit_listener"] == owner_slug:
                            entry_data[n]["explicit_listener"] = None

            if anchor_coord is None:
                # Match active scene speakers against place creatures or waypoints
                spk_canons = {
                    cast_info[who].get("canonical_character", who)
                    for who in scene_cast_keys
                    if who != "player" and who in cast_info
                }
                for c in place.get("creatures") or []:
                    c_canon = canonical_character(
                        tag=c.get("tag", ""),
                        display_name=c.get("name", ""),
                        template=c.get("template", ""),
                        game=vfs.game,
                    )
                    if c_canon in spk_canons:
                        anchor_coord = (float(c.get("x", 0.0)), float(c.get("y", 0.0)))
                        if c.get("spot"):
                            scene_required_spots.add(c["spot"])
                        break
                if anchor_coord is None:
                    for wp in place.get("waypoints") or []:
                        wp_blob = f"{wp.get('tag', '')} {wp.get('name', '')}".lower()
                        if any(len(sc_c) >= 3 and sc_c in wp_blob for sc_c in spk_canons):
                            anchor_coord = (float(wp.get("x", 0.0)), float(wp.get("y", 0.0)))
                            break

            # Select local spots for this scene
            scene_spots, distances_m, detour_m, clock_from, free_floor = select_scene_spots(
                place,
                scene_staging_mode,
                owner_coord=anchor_coord,
                required_spots=scene_required_spots,
            )

            player_participates = ("player" in scene_cast_keys) or any(entry_data[n]["can_wait"] for n in ch)
            if player_participates:
                scene_cast_keys.add("player")

            distinct_speakers = [
                s
                for s in dict.fromkeys(
                    entry_data[n]["speaker"]
                    for n in ch
                    if entry_data[n]["speaker"] in scene_cast_keys and entry_data[n]["voice_kind"] != "not_acted"
                )
            ]
            if not distinct_speakers:
                distinct_speakers = [
                    s for s in dict.fromkeys(entry_data[n]["speaker"] for n in ch if entry_data[n]["speaker"] in scene_cast_keys)
                ]

            # Resolve listener per docs/DIALOGUE.md for each line in this scene
            resolved_listeners: dict[int, str | None] = {}
            last_other_by_spk: dict[str, str] = {}
            last_acted_speaker: str | None = None
            for idx, n in enumerate(ch):
                ed = entry_data[n]
                cur_spk = ed["speaker"]
                if ed["explicit_listener"]:
                    lst = ed["explicit_listener"]
                else:
                    # 1. Speaker of the immediately preceding line in this scene (if different from current speaker)
                    prev_spk: str | None = None
                    for edge in graph["in_edges"].get(n, ()):
                        if edge == "start":
                            continue
                        src = int(edge.split("->", 1)[0][1:])
                        if src in ch_set and entry_data[src]["voice_kind"] != "not_acted":
                            cand = entry_data[src]["speaker"]
                            if cand != cur_spk and cand in scene_cast_keys:
                                prev_spk = cand
                                break
                    if prev_spk is None and last_acted_speaker and last_acted_speaker != cur_spk and last_acted_speaker in scene_cast_keys:
                        prev_spk = last_acted_speaker
                    if prev_spk is not None:
                        lst = prev_spk
                    elif player_participates and cur_spk != "player":
                        lst = "player"
                    else:
                        other = last_other_by_spk.get(cur_spk) or next((s for s in distinct_speakers if s != cur_spk), None)
                        if other is not None:
                            lst = other
                        elif cur_spk != "player":
                            lst = "player"
                            scene_cast_keys.add("player")
                            player_participates = True
                        else:
                            lst = owner_slug if owner_slug in scene_cast_keys else None
                resolved_listeners[n] = lst
                if lst and lst in cast_defs:
                    scene_cast_keys.add(lst)
                if ed["voice_kind"] != "not_acted" and cur_spk in scene_cast_keys:
                    if last_acted_speaker and last_acted_speaker != cur_spk:
                        last_other_by_spk[cur_spk] = last_acted_speaker
                        last_other_by_spk[last_acted_speaker] = cur_spk
                    last_acted_speaker = cur_spk

            if not scene_cast_keys:
                scene_cast_keys.add(owner_slug)

            # Build per-scene cast with accurate per-scene presence
            scene_cast: dict[str, dict[str, Any]] = {}
            scene_cast_info: dict[str, dict[str, Any]] = {}
            in_link_conds = graph["in_link_conds"]
            for k in cast_defs:
                if k not in scene_cast_keys:
                    continue
                actor_def = dict(cast_defs[k])
                canon = cast_info[k].get("canonical_character", k)
                if k != "player" and k != owner_slug and canon in companions:
                    spoken_nodes = [
                        n for n in ch if entry_data[n]["speaker"] == k and entry_data[n]["voice_kind"] != "not_acted"
                    ]
                    if not spoken_nodes:
                        actor_def["presence"] = "optional_companion"
                    elif owner_slug not in scene_cast_keys:
                        # Companion-to-companion scene (e.g. attkreia)
                        actor_def["presence"] = "always"
                    else:
                        # Check if companion speaks unconditionally inside this scene
                        has_uncond = False
                        for n in spoken_nodes:
                            links = in_link_conds.get(n, [])
                            for src_n, cnames in links:
                                if src_n is not None and src_n in ch_set and not cnames:
                                    has_uncond = True
                                    break
                                if src_n is None and (not cnames or not any(_is_party_cond(c) for c in cnames)):
                                    has_uncond = True
                                    break
                            if has_uncond:
                                break
                        actor_def["presence"] = "always" if has_uncond else "optional_companion"
                scene_cast[k] = actor_def
                scene_cast_info[k] = cast_info[k]

            # Build line objects for this chunk
            lines_out: list[dict[str, Any]] = []
            for n in ch:
                ed = entry_data[n]
                # Keep comes_from edges that are "start", internal to this chunk, or strictly-earlier external_in_edges
                comes_from = [
                    e
                    for e in graph["in_edges"].get(n, ())
                    if e == "start"
                    or e in external_in_edges
                    or int(e.split("->", 1)[0][1:]) in ch_set
                ]
                if not comes_from:
                    comes_from = ["start"]

                line_script_state = {
                    who: st
                    for who, st in all_script_states.get(n, {}).items()
                    if who in scene_cast and (st.get("spot") in scene_spots or st.get("spot") == "off_camera")
                }

                line_obj: dict[str, Any] = {
                    "node": ed["node"],
                    "voice": ed["voice"],
                    "voice_kind": ed["voice_kind"],
                    "speaker": ed["speaker"],
                    "listener": resolved_listeners[n],
                    "duration_s": ed["duration_s"],
                    "comes_from": comes_from,
                    "can_wait": ed["can_wait"],
                    "text": ed["text"],
                    "words": ed["words"],
                    "words_measured": ed["words_measured"],
                    "notes": ed["notes"],
                }
                if ed["may_reset"]:
                    line_obj["may_reset"] = True
                if ed["audio"]:
                    line_obj["audio"] = ed["audio"]
                if ed["replies"]:
                    line_obj["replies"] = ed["replies"]
                if all_script_summaries.get(n):
                    line_obj["scripts"] = all_script_summaries[n]
                if line_script_state:
                    line_obj["script_state"] = line_script_state
                if ed["original"]:
                    line_obj["original"] = ed["original"]

                # Mark same_as for later versions of the same DLG
                if ed["voice"]:
                    sig = (ed["voice"], ed["text"])
                    if is_later_version and sig in first_ver_lines:
                        line_obj["same_as"] = dict(first_ver_lines[sig])
                    elif not is_later_version:
                        first_version_index.setdefault(dlg_name, {}).setdefault(
                            sig,
                            {"module": module, "dlg": dlg_name, "scene": s_slug, "node": ed["node"]},
                        )

                    # Emit row for lines.py alignment (accent-stripped text!)
                    wav_path = vfs.sounds_all.get(ed["voice"])
                    if wav_path is not None:
                        recordings_rows.append({
                            "voice": ed["voice"],
                            "wav": str(wav_path),
                            "game": vfs.game,
                            "module": module,
                            "dlg": dlg_name,
                            "scene": s_slug,
                            "node": ed["node"],
                            "speaker": ed["speaker"],
                            "text": strip_accents(ed["text"]),
                        })

                lines_out.append(line_obj)

            # Meta MUST ONLY contain valid Meta schema keys!
            meta: dict[str, Any] = {
                "game": vfs.game,
                "module": module,
                "dlg": dlg_name,
                "scene": s_slug,
                "staging_mode": scene_staging_mode,
            }
            if continues_by_scene:
                meta["continues_from"] = [
                    {"scene": ps, "edges": sorted(edges)}
                    for ps, edges in sorted(continues_by_scene.items())
                ]

            facts_doc: dict[str, Any] = {
                "meta": meta,
                "spots": scene_spots,
                "distances_m": distances_m,
                "cast": scene_cast,
                "conditions": conditions,
                "lines": lines_out,
                "clock_from": clock_from,
                "detour_m": detour_m,
                "free_floor_m2": free_floor,
                "cast_info": scene_cast_info,
                "source_info": {
                    "also_in": list(also_in),
                    "owner_tag": owner_info.get("tag", ""),
                    "owner_template": owner_info.get("template", ""),
                    "is_later_version": is_later_version,
                },
            }
            facts_doc["meta"]["facts_digest"] = compute_facts_digest(facts_doc)
            scenes.append(facts_doc)

    return scenes, unreachable_rows, recordings_rows


# ---------------------------------------------------------------------------
# Job cutting & story ordering (MASTER-PROMPT.md ch. 3 & 4)
# ---------------------------------------------------------------------------


def _module_rank(game: str, module: str) -> int:
    order = TSL_MODULE_ORDER if game == "tsl" else K1_MODULE_ORDER
    try:
        return order.index(module)
    except ValueError:
        return len(order)


def _importance_score(scene: dict[str, Any]) -> float:
    """Heuristic importance score to pick ~40 flagship scenes per game."""
    game = scene["meta"]["game"]
    mod = scene["meta"]["module"]
    dlg = scene["meta"]["dlg"]
    companions = TSL_COMPANIONS if game == "tsl" else K1_COMPANIONS
    opponents = MAIN_OPPONENTS.get(game, set())

    canons = {
        info.get("canonical_character", "")
        for who, info in scene.get("cast_info", {}).items()
        if who != "player"
    }
    voiced_lines = [ln for ln in scene["lines"] if ln.get("voice")]
    note_lines = sum(1 for ln in voiced_lines if ln.get("notes"))
    score = 0.0
    if canons & opponents:
        score += 40.0
    if canons & companions:
        score += 25.0 + 5.0 * min(3, len(canons & companions))
    score += min(30.0, len(voiced_lines) * 0.8)
    score += min(30.0, note_lines * 1.5)
    # Key climax / milestone modules
    key_mods = {
        "tsl": {"101per", "105per", "106per", "262tel", "003ebo", "650dan", "852nih", "903mal", "904mal", "711kor"},
        "k1": {"end_m01aa", "tar_m03aa", "tar_m09aa", "danm13", "lev_m40ab", "lev_m40ac", "lev_m40ad", "unk_m44aa", "sta_m45ac", "sta_m45ad"},
    }
    if mod in key_mods.get(game, set()):
        score += 20.0
    # Slight boost for opening scenes (_01)
    if scene["meta"]["scene"].endswith("_01"):
        score += 5.0
    # Boost recognizable milestone DLG names
    if any(k in dlg for k in ("kreia", "atris", "sion", "nihil", "malak", "bastila", "revan", "enclave", "council", "traya", "carth", "atton")):
        score += 10.0
    return score


def cut_jobs(scenes: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """Group scenes into jobs:
    - Pack small disconnected scenes (<=10 voiced lines, not important) from the same (game, module, dlg)
      up to 5 scenes and <=30 voiced lines.
    - Pack small scenes (<=3 voiced lines, not important) from the same (game, module)
      up to 5 scenes and <=30 voiced lines.
    - Assign team: full (important, or companion/opponent speaks >=3 or >=25% of voiced lines, or >=25% notes),
      small (all scenes <=3 voiced lines and no companion/opponent primary speaker), or middle.
    """
    # Identify ~40 important scenes per game (max 1 per DLG unless huge)
    important_keys: set[tuple[str, str, str, str]] = set()
    by_game: dict[str, list[dict[str, Any]]] = collections.defaultdict(list)
    for sc in scenes:
        by_game[sc["meta"]["game"]].append(sc)

    for game, g_scenes in by_game.items():
        ranked = sorted(
            g_scenes,
            key=lambda s: (-_importance_score(s), s["meta"]["module"], s["meta"]["dlg"], s["meta"]["scene"]),
        )
        seen_dlgs: set[str] = set()
        picked = 0
        for sc in ranked:
            m = sc["meta"]
            if m["dlg"] in seen_dlgs:
                continue
            seen_dlgs.add(m["dlg"])
            important_keys.add((m["game"], m["module"], m["dlg"], m["scene"]))
            picked += 1
            if picked >= 40:
                break

    def _voiced_count(sc: dict[str, Any]) -> int:
        return sum(1 for ln in sc["lines"] if ln.get("voice"))

    def job_team(batch: list[dict[str, Any]], is_important: bool) -> str:
        if is_important:
            return "full"
        game = batch[0]["meta"]["game"]
        companions = TSL_COMPANIONS if game == "tsl" else K1_COMPANIONS
        opponents = MAIN_OPPONENTS.get(game, set())
        key_chars = companions | opponents

        total_voiced = 0
        note_voiced = 0
        key_char_voiced: dict[str, int] = collections.Counter()
        max_scene_voiced = 0

        for sc in batch:
            sc_voiced = 0
            cinfo = sc.get("cast_info", {})
            for ln in sc["lines"]:
                if not ln.get("voice"):
                    continue
                total_voiced += 1
                sc_voiced += 1
                if ln.get("notes"):
                    note_voiced += 1
                spk = ln.get("speaker", "")
                canon = cinfo.get(spk, {}).get("canonical_character", spk)
                if canon in key_chars:
                    key_char_voiced[canon] += 1
            if sc_voiced > max_scene_voiced:
                max_scene_voiced = sc_voiced

        has_key_primary = any(
            cnt >= 3 or (total_voiced > 0 and cnt * 4 >= total_voiced)
            for cnt in key_char_voiced.values()
        )
        if has_key_primary:
            return "full"
        if total_voiced > 0 and note_voiced * 4 >= total_voiced:
            return "full"
        if max_scene_voiced <= 3 and not has_key_primary:
            return "small"
        return "middle"

    def scene_ref(sc: dict[str, Any]) -> dict[str, Any]:
        m = sc["meta"]
        return {
            "game": m["game"],
            "module": m["module"],
            "dlg": m["dlg"],
            "scene": m["scene"],
            "facts_path": f"facts/{m['game']}/{m['module']}/{m['dlg']}/{m['scene']}.json",
            "voiced_lines": _voiced_count(sc),
        }

    def make_job(job_id: str, game: str, module: str, batch: list[dict[str, Any]], is_imp: bool = False) -> dict[str, Any]:
        chars = sorted({
            info.get("canonical_character", who)
            for s in batch
            for who, info in s.get("cast_info", {}).items()
            if who != "player"
        })
        return {
            "job": job_id,
            "game": game,
            "module": module,
            "team": job_team(batch, is_imp),
            "important": is_imp,
            "voiced_lines": sum(_voiced_count(s) for s in batch),
            "characters": chars,
            "scenes": [scene_ref(s) for s in batch],
        }

    dlg_small_buckets: dict[tuple[str, str, str], list[dict[str, Any]]] = collections.defaultdict(list)
    mod_small_buckets: dict[tuple[str, str], list[dict[str, Any]]] = collections.defaultdict(list)
    regular_scenes: list[dict[str, Any]] = []

    for sc in scenes:
        m = sc["meta"]
        vc = _voiced_count(sc)
        key = (m["game"], m["module"], m["dlg"], m["scene"])
        is_imp = key in important_keys
        if is_imp:
            regular_scenes.append(sc)
        elif vc <= 10 and not m.get("continues_from"):
            dlg_small_buckets[(m["game"], m["module"], m["dlg"])].append(sc)
        elif vc <= 3:
            mod_small_buckets[(m["game"], m["module"])].append(sc)
        else:
            regular_scenes.append(sc)

    jobs: list[dict[str, Any]] = []

    for sc in regular_scenes:
        m = sc["meta"]
        key = (m["game"], m["module"], m["dlg"], m["scene"])
        is_imp = key in important_keys
        jobs.append(make_job(f"{m['game']}_{m['module']}_{m['scene']}", m["game"], m["module"], [sc], is_imp=is_imp))

    # Pack small disconnected scenes (<=10 voiced lines) from the same (game, module, dlg) up to 5 scenes & <=30 lines
    for (game, module, dlg), group in sorted(dlg_small_buckets.items()):
        group.sort(key=lambda s: s["meta"]["scene"])
        if len(group) < 5 and all(_voiced_count(s) <= 3 for s in group):
            mod_small_buckets[(game, module)].extend(group)
            continue
        if len(group) == 1:
            only = group[0]
            m = only["meta"]
            jobs.append(make_job(f"{m['game']}_{m['module']}_{m['scene']}", game, module, [only]))
            continue

        batches: list[list[dict[str, Any]]] = []
        batch: list[dict[str, Any]] = []
        batch_v = 0
        for sc in group:
            vc = _voiced_count(sc)
            if batch and (batch_v + vc > 30 or len(batch) >= 5):
                batches.append(batch)
                batch, batch_v = [], 0
            batch.append(sc)
            batch_v += vc
        if batch:
            batches.append(batch)

        bnum = 0
        for b in batches:
            if len(b) == 1 and _voiced_count(b[0]) <= 3:
                mod_small_buckets[(game, module)].append(b[0])
            elif len(b) == 1:
                m = b[0]["meta"]
                jobs.append(make_job(f"{m['game']}_{m['module']}_{m['scene']}", game, module, b))
            else:
                bnum += 1
                jobs.append(make_job(f"{game}_{module}_{make_slug(dlg, 'd')}_pack_{bnum:02d}", game, module, b))

    # Pack remaining small scenes (<=3 voiced lines) from the same (game, module) up to 5 scenes & <=30 lines
    for (game, module), group in sorted(mod_small_buckets.items()):
        group.sort(key=lambda s: (s["meta"]["dlg"], s["meta"]["scene"]))
        batch = []
        batch_v = 0
        bnum = 0
        for sc in group:
            vc = _voiced_count(sc)
            if batch and (batch_v + vc > 30 or len(batch) >= 5):
                bnum += 1
                jobs.append(make_job(f"{game}_{module}_small_{bnum:02d}", game, module, batch))
                batch, batch_v = [], 0
            batch.append(sc)
            batch_v += vc
        if batch:
            bnum += 1
            jobs.append(make_job(f"{game}_{module}_small_{bnum:02d}", game, module, batch))

    # Order jobs: TSL first (0), then K1 (1); within each game: full/important first, then story module order
    team_priority = {"full": 0, "middle": 1, "small": 2}
    jobs.sort(
        key=lambda j: (
            0 if j["game"] == "tsl" else 1,
            0 if j["important"] else 1,
            team_priority.get(j["team"], 2),
            _module_rank(j["game"], j["module"]),
            j["module"],
            j["job"],
        )
    )
    for idx, job in enumerate(jobs):
        job["order_index"] = idx
    return jobs


def extract_game(
    vfs: GameVfs,
    out_dir: Path,
    lines_dir: Path | None = None,
    limits_path: Path | None = None,
    module_filter: str | None = None,
    dlg_filter: str | None = None,
) -> dict[str, Any]:
    """Run full extraction for one game, writing place.json, scene facts, recordings, unreachable, and returning scenes."""
    limits_map = load_limits(limits_path)
    dlgs = vfs.load_all_dlgs(module_filter=module_filter, dlg_filter=dlg_filter)

    # Group DLGs by module so we build place.json once per module and keep memory low
    by_mod: dict[str, list[tuple[str, bytes, list[str]]]] = collections.defaultdict(list)
    for mod, dlg_name, raw, also_in in dlgs:
        by_mod[mod].append((dlg_name, raw, also_in))

    all_scenes: list[dict[str, Any]] = []
    all_unreachable: list[dict[str, Any]] = []
    all_recordings: dict[str, dict[str, Any]] = {}
    first_version_index: dict[str, dict[tuple[str, str], dict[str, str]]] = {}

    facts_root = out_dir / "facts" / vfs.game
    facts_root.mkdir(parents=True, exist_ok=True)

    for mod in sorted(by_mod):
        place = build_place(vfs, mod)
        mod_dir = facts_root / mod
        mod_dir.mkdir(parents=True, exist_ok=True)
        # Write clean place.json (omit internal helper caches)
        place_public = {k: v for k, v in place.items() if k not in ("all_spots", "spot_tags", "obstacles")}
        (mod_dir / "place.json").write_text(
            json.dumps(place_public, ensure_ascii=False, indent=1) + "\n",
            "utf8",
        )

        for dlg_name, raw, also_in in by_mod[mod]:
            try:
                dlg = parse_gff(raw)
            except Exception:
                continue
            scenes, unreach, recs = build_scene_facts(
                vfs,
                mod,
                dlg_name,
                dlg,
                place,
                also_in,
                limits_map,
                lines_dir,
                first_version_index,
            )
            all_unreachable.extend(unreach)
            for rec in recs:
                all_recordings.setdefault(rec["voice"], rec)
            for sc in scenes:
                dlg_dir = mod_dir / dlg_name
                dlg_dir.mkdir(parents=True, exist_ok=True)
                sc_path = dlg_dir / f"{sc['meta']['scene']}.json"
                sc_path.write_text(json.dumps(sc, ensure_ascii=False, indent=1) + "\n", "utf8")
                all_scenes.append(sc)

        vfs.evict_module_cache(mod)

    # Emit unreachable_<game>.jsonl
    unreach_path = out_dir / f"unreachable_{vfs.game}.jsonl"
    with unreach_path.open("w", encoding="utf8") as f:
        for row in all_unreachable:
            f.write(json.dumps(row, ensure_ascii=False) + "\n")

    # Emit <game>_recordings.jsonl (compatible with tools/face_lines/lines.py)
    rec_path = out_dir / f"{vfs.game}_recordings.jsonl"
    with rec_path.open("w", encoding="utf8") as f:
        for voice in sorted(all_recordings):
            f.write(json.dumps(all_recordings[voice], ensure_ascii=False) + "\n")

    return {
        "game": vfs.game,
        "scenes": all_scenes,
        "unreachable_count": len(all_unreachable),
        "recordings_count": len(all_recordings),
        "modules_count": len(by_mod),
    }


# ---------------------------------------------------------------------------
# CLI
# ---------------------------------------------------------------------------


def build_arg_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(
        description=__doc__,
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    p.add_argument("--game", choices=("tsl", "k1", "both"), default="both")
    p.add_argument("--module", default=None, help="Filter to a single module (e.g. 003ebo, tar_m02aa, global)")
    p.add_argument("--dlg", default=None, help="Filter to a single DLG resref")
    p.add_argument("--out", type=Path, default=DEFAULT_OUT_DIR, help="Output root directory (default: ~/kjk-scenes)")
    p.add_argument("--lines-dir", type=Path, default=None, help="Directory containing <voice>.json files from lines.py")
    p.add_argument("--limits", type=Path, default=None, help="Path to sheets/limits.json")
    p.add_argument("--count-only", action="store_true", help="Print exact baseline & enriched counts and verify baseline")
    p.add_argument("--k1-base", type=Path, default=DEFAULT_K1_BASE)
    p.add_argument("--k1-overlay", type=Path, default=DEFAULT_K1_OVERLAY)
    p.add_argument("--tsl-base", type=Path, default=DEFAULT_TSL_BASE)
    p.add_argument("--tsl-overlay", type=Path, default=DEFAULT_TSL_OVERLAY)
    return p


def main(argv: list[str] | None = None) -> int:
    args = build_arg_parser().parse_args(argv)
    games = ["tsl", "k1"] if args.game == "both" else [args.game]
    limits_path = args.limits or (args.out / "sheets" / "limits.json")

    def open_vfs(game: str) -> GameVfs:
        if game == "k1":
            return GameVfs("k1", args.k1_base, args.k1_overlay if args.k1_overlay.exists() else None)
        return GameVfs("tsl", args.tsl_base, args.tsl_overlay if args.tsl_overlay.exists() else None)

    if args.count_only:
        failed = False
        for game in games:
            vfs = open_vfs(game)
            res = count_game(vfs, module_filter=args.module, dlg_filter=args.dlg)
            b = res["baseline"]
            e = res["enriched"]
            print(
                f"{game.upper()} baseline: {b['voiced_convs']} voiced convs, "
                f"{b['voiced_lines']} voiced lines, {b['unique_recordings']} unique recordings, "
                f"{b['unvoiced_lines']} unvoiced lines"
            )
            if e != b:
                print(
                    f"{game.upper()} enriched (inline+mp3): {e['voiced_convs']} voiced convs, "
                    f"{e['voiced_lines']} voiced lines, {e['unique_recordings']} unique recordings, "
                    f"{e['unvoiced_lines']} unvoiced lines"
                )
            if not args.module and not args.dlg:
                expected = BASELINE_COUNTS[game]
                if b != expected:
                    print(f"MISMATCH for {game.upper()}: expected {expected}, got {b}", file=sys.stderr)
                    failed = True
                else:
                    print(f"{game.upper()} baseline VERIFIED OK")
        return 1 if failed else 0

    args.out.mkdir(parents=True, exist_ok=True)
    all_scenes: list[dict[str, Any]] = []
    for game in games:
        vfs = open_vfs(game)
        res = extract_game(
            vfs,
            out_dir=args.out,
            lines_dir=args.lines_dir,
            limits_path=limits_path,
            module_filter=args.module,
            dlg_filter=args.dlg,
        )
        all_scenes.extend(res["scenes"])
        print(
            f"{game.upper()}: {len(res['scenes'])} scenes across {res['modules_count']} modules, "
            f"{res['recordings_count']} recordings, {res['unreachable_count']} unreachable voiced entries"
        )

    jobs = cut_jobs(all_scenes)
    manifest_path = args.out / "jobs_manifest.json"
    manifest = {
        "games": games,
        "total_scenes": len(all_scenes),
        "total_jobs": len(jobs),
        "important_jobs": sum(1 for j in jobs if j["important"]),
        "teams": dict(collections.Counter(j["team"] for j in jobs)),
        "jobs": jobs,
    }
    manifest_path.write_text(json.dumps(manifest, ensure_ascii=False, indent=1) + "\n", "utf8")
    print(f"Wrote {len(jobs)} jobs to {manifest_path}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
