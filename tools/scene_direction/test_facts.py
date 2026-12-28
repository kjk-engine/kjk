"""Unit and integration tests for facts.py.

    python test_facts.py
"""
from __future__ import annotations

import json
import math
import struct
import sys
import tempfile
import unittest
from pathlib import Path
from typing import Any

HERE = Path(__file__).parent
if str(HERE) not in sys.path:
    sys.path.insert(0, str(HERE))

import facts as F
from check_scene import check
from join import join


# ---------------------------------------------------------------------------
# Synthetic binary builders (TLK, GFF V3.2, 2DA V2.b, RIM, ERF/MOD, KEY/BIF, WAV, NCS)
# ---------------------------------------------------------------------------


def make_tlk(entries: list[tuple[str, str]]) -> bytes:
    """Build a minimal valid dialog.tlk binary from [(text, sound_resref), ...]."""
    count = len(entries)
    str_start = 20 + 40 * count
    table = bytearray()
    blob = bytearray()
    for text, sound in entries:
        tb = text.encode("cp1252")
        sb = sound.encode("latin1")[:16].ljust(16, b"\0")
        flags = (1 if tb else 0) | (2 if sound else 0)
        table.extend(struct.pack("<I16sIIIIf", flags, sb, 0, 0, len(blob), len(tb), 0.0))
        blob.extend(tb)
    header = b"TLK V3.0" + struct.pack("<III", 0, count, str_start)
    return bytes(header + table + blob)


def make_gff(file_type: bytes, root: dict[str, tuple[int, Any]]) -> bytes:
    """Build a valid GFF V3.2 binary from a typed nested dict.

    Each field value is `(type_id, value)`:
      0=byte, 2=word, 4=dword, 5=int, 8=float, 10=string, 11=resref,
      12=LocString(strref, [(lang, text), ...]), 14=struct dict, 15=list of struct dicts.
    """
    structs: list[tuple[int, int, int]] = []
    fields: list[tuple[int, int, int]] = []
    labels: list[str] = []
    label_idx: dict[str, int] = {}
    field_data = bytearray()
    field_indices = bytearray()
    list_indices = bytearray()

    def get_label(name: str) -> int:
        if name not in label_idx:
            label_idx[name] = len(labels)
            labels.append(name)
        return label_idx[name]

    def add_struct(obj: dict[str, tuple[int, Any]], struct_id: int = 0) -> int:
        s_idx = len(structs)
        structs.append((struct_id, 0, 0))
        f_list: list[int] = []
        for k, (kind, val) in obj.items():
            li = get_label(k)
            if kind in (0, 2, 4):
                data_val = int(val) & 0xFFFFFFFF
            elif kind == 5:
                data_val = struct.unpack("<I", struct.pack("<i", int(val)))[0]
            elif kind == 8:
                data_val = struct.unpack("<I", struct.pack("<f", float(val)))[0]
            elif kind == 10:
                data_val = len(field_data)
                b = str(val).encode("cp1252")
                field_data.extend(struct.pack("<I", len(b)) + b)
            elif kind == 11:
                data_val = len(field_data)
                b = str(val).encode("latin1")[:16]
                field_data.extend(bytes([len(b)]) + b)
            elif kind == 12:
                data_val = len(field_data)
                strref, subs = val
                sub_buf = bytearray()
                for lang, stxt in subs:
                    sb = stxt.encode("cp1252")
                    sub_buf.extend(struct.pack("<II", lang, len(sb)) + sb)
                total = 8 + len(sub_buf)
                field_data.extend(struct.pack("<IiI", total, strref, len(subs)) + sub_buf)
            elif kind == 14:
                data_val = add_struct(val)
            elif kind == 15:
                child_ids = [add_struct(item, idx) for idx, item in enumerate(val)]
                data_val = len(list_indices)
                list_indices.extend(struct.pack("<I", len(child_ids)))
                for cid in child_ids:
                    list_indices.extend(struct.pack("<I", cid))
            else:
                raise ValueError(f"Unsupported synthetic GFF kind {kind}")
            fi = len(fields)
            fields.append((kind, li, data_val))
            f_list.append(fi)
        if len(f_list) == 0:
            structs[s_idx] = (struct_id, 0, 0)
        elif len(f_list) == 1:
            structs[s_idx] = (struct_id, f_list[0], 1)
        else:
            off = len(field_indices)
            for fi in f_list:
                field_indices.extend(struct.pack("<I", fi))
            structs[s_idx] = (struct_id, off, len(f_list))
        return s_idx

    add_struct(root, 0xFFFFFFFF)

    struct_bytes = b"".join(struct.pack("<3I", *s) for s in structs)
    field_bytes = b"".join(struct.pack("<3I", *f) for f in fields)
    label_bytes = b"".join(name.encode("latin1")[:16].ljust(16, b"\0") for name in labels)

    off = 56
    s_off = off; off += len(struct_bytes)
    f_off = off; off += len(field_bytes)
    l_off = off; off += len(label_bytes)
    d_off = off; off += len(field_data)
    fi_off = off; off += len(field_indices)
    li_off = off; off += len(list_indices)

    header = file_type[:4].ljust(4, b" ") + b"V3.2" + struct.pack(
        "<12I",
        s_off, len(structs),
        f_off, len(fields),
        l_off, len(labels),
        d_off, len(field_data),
        fi_off, len(field_indices),
        li_off, len(list_indices),
    )
    return header + struct_bytes + field_bytes + label_bytes + bytes(field_data) + bytes(field_indices) + bytes(list_indices)


def make_2da(columns: list[str], rows: list[list[str]]) -> bytes:
    buf = bytearray(b"2DA V2.b\n")
    for c in columns:
        buf.extend(c.encode("latin1") + b"\t")
    buf.append(0)
    buf.extend(struct.pack("<I", len(rows)))
    for i in range(len(rows)):
        buf.extend(str(i).encode("latin1") + b"\t")
    data = bytearray()
    offsets: list[int] = []
    seen: dict[str, int] = {}
    for r in rows:
        for val in r:
            if val not in seen:
                seen[val] = len(data)
                data.extend(val.encode("cp1252") + b"\0")
            offsets.append(seen[val])
    for off in offsets:
        buf.extend(struct.pack("<H", off))
    buf.extend(struct.pack("<H", len(data)))
    buf.extend(data)
    return bytes(buf)


def make_rim(entries: list[tuple[str, int, bytes]]) -> bytes:
    hdr_size = 120
    entry_table_off = hdr_size
    data_off = entry_table_off + 32 * len(entries)
    table = bytearray()
    blob = bytearray()
    for i, (name, kind, raw) in enumerate(entries):
        nb = name.encode("latin1")[:16].ljust(16, b"\0")
        table.extend(struct.pack("<16sIIII", nb, kind, i, data_off + len(blob), len(raw)))
        blob.extend(raw)
    hdr = b"RIM V1.0" + struct.pack("<III", 0, len(entries), entry_table_off) + b"\0" * (hdr_size - 20)
    return hdr + bytes(table) + bytes(blob)


def make_erf(entries: list[tuple[str, int, bytes]], tag: bytes = b"MOD ") -> bytes:
    hdr_size = 160
    keys_off = hdr_size
    res_off = keys_off + 24 * len(entries)
    data_off = res_off + 8 * len(entries)
    keys = bytearray()
    res = bytearray()
    blob = bytearray()
    for i, (name, kind, raw) in enumerate(entries):
        nb = name.encode("latin1")[:16].ljust(16, b"\0")
        keys.extend(struct.pack("<16sIHH", nb, i, kind, 0))
        res.extend(struct.pack("<II", data_off + len(blob), len(raw)))
        blob.extend(raw)
    hdr = bytearray(hdr_size)
    hdr[0:8] = tag[:4] + b"V1.0"
    struct.pack_into("<III", hdr, 16, len(entries), 0, keys_off)
    struct.pack_into("<I", hdr, 28, res_off)
    return bytes(hdr) + bytes(keys) + bytes(res) + bytes(blob)


def make_key_and_bif(base_dir: Path, bif_rel: str, entries: list[tuple[str, int, bytes]]) -> None:
    bif_path = base_dir / bif_rel
    bif_path.parent.mkdir(parents=True, exist_ok=True)
    # Build BIFF V1
    table_off = 20
    data_off = table_off + 16 * len(entries)
    vtable = bytearray()
    blob = bytearray()
    for i, (_, kind, raw) in enumerate(entries):
        vtable.extend(struct.pack("<4I", i, data_off + len(blob), len(raw), kind))
        blob.extend(raw)
    bif_hdr = b"BIFFV1  " + struct.pack("<3I", len(entries), 0, table_off)
    bif_path.write_bytes(bif_hdr + bytes(vtable) + bytes(blob))

    # Build KEY V1
    file_off = 64
    name_off = file_off + 12
    rel_b = bif_rel.replace("/", "\\").encode("latin1") + b"\0"
    key_off = name_off + len(rel_b)
    key_hdr = bytearray(64)
    key_hdr[0:8] = b"KEY V1  "
    struct.pack_into("<4I", key_hdr, 8, 1, len(entries), file_off, key_off)
    file_entry = struct.pack("<IIHH", bif_path.stat().st_size, name_off, len(rel_b) - 1, 1)
    key_table = bytearray()
    for i, (name, kind, _) in enumerate(entries):
        nb = name.encode("latin1")[:16].ljust(16, b"\0")
        key_table.extend(struct.pack("<16sHI", nb, kind, i))
    (base_dir / "chitin.key").write_bytes(bytes(key_hdr) + file_entry + rel_b + bytes(key_table))


def make_pcm_wav(duration_s: float, rate: int = 16000) -> bytes:
    n_samples = int(duration_s * rate)
    data = b"\x00\x00" * n_samples
    fmt = struct.pack("<HHIIHH", 1, 1, rate, rate * 2, 2, 16)
    body = b"WAVE" + b"fmt " + struct.pack("<I", len(fmt)) + fmt + b"data" + struct.pack("<I", len(data)) + data
    return b"RIFF" + struct.pack("<I", len(body)) + body


def make_ncs(instructions: list[bytes]) -> bytes:
    code = b"".join(instructions) + b"\x20\x00"  # a script ends with RETN
    total = 13 + len(code)
    return b"NCS V1.0" + bytes([0x42]) + struct.pack(">I", total) + code


def ncs_consts(s: str) -> bytes:
    b = s.encode("cp1252")
    return bytes([0x04, 0x05]) + struct.pack(">H", len(b)) + b


def ncs_action(routine_id: int, args: int = 0) -> bytes:
    return bytes([0x05, 0x00]) + struct.pack(">HB", routine_id, args)


def stub_valid_scene(facts: dict[str, Any], catalogue: dict[str, Any]) -> dict[str, Any]:
    """Construct a valid minimal body/face/camera triple and join it with facts."""
    spots = list(facts["spots"].keys())
    first_spot = spots[0]
    cast_body = {}
    for who in facts["cast"]:
        other = next((o for o in facts["cast"] if o != who), who)
        cast_body[who] = {
            "wants": "Complete the scene.",
            "hides": "",
            "begins": {
                "spot": first_spot,
                "posture": "stand",
                "faces": {"kind": "actor", "id": other},
                "holds": {},
                "activity": None,
            },
        }
    lines_body = {}
    for ln in facts["lines"]:
        item: dict[str, Any] = {"weight": "still"}
        if ln.get("notes"):
            item["writer_notes"] = [{"id": n["id"], "how": "Played according to direction."} for n in ln["notes"]]
        if ln.get("can_wait"):
            item["waits"] = {who: {"base": "stand_idle"} for who in facts["cast"]}
        lines_body[ln["node"]] = item
    parts = {
        "body": {
            "idea": "Synthetic test scene for validation.",
            "image": "Two people standing in the room.",
            "turn": None,
            "beats": [{"from": facts["lines"][0]["node"], "leads": None, "does": {next(iter(facts["cast"])): "listens"}}],
            "cast": cast_body,
            "props": {},
            "new_moves": [],
            "lines": lines_body,
        },
        "face": {"lines": {}},
        "camera": {"lines": {}},
    }
    return join(facts, parts, catalogue["version"])


# ---------------------------------------------------------------------------
# Tests
# ---------------------------------------------------------------------------


class TestHelpersAndClassification(unittest.TestCase):
    def test_slug_sanitization_and_leading_digits(self):
        for raw, expected in [
            ("003kreia_01", "s_003kreia_01"),
            ("3C-FD", "a_3c_fd"),
            ("Naïve Guard!", "naive_guard"),
            ("", "x"),
            ("a" * 60, "a" * 48),
        ]:
            prefix = "s" if raw.startswith("003") else ("a" if raw.startswith("3C") else "x")
            slug = F.make_slug(raw, prefix)
            self.assertEqual(slug, expected)
            self.assertRegex(slug, F.SLUG_RE)

    def test_note_extraction_and_priority(self):
        text = "{walks over to the door and angrily whispers} [GP: fade out to black] Hello there."
        notes = F.extract_notes(text)
        self.assertEqual(len(notes), 2)
        self.assertEqual(notes[0]["id"], "n1")
        # Staging beats acting when both match
        self.assertEqual(notes[0]["kind"], "staging")
        self.assertEqual(notes[1]["id"], "n2")
        self.assertEqual(notes[1]["kind"], "staging")

        self.assertEqual(F.classify_note("like someone who just got terrible news"), "comparison")
        self.assertEqual(F.classify_note("cold, bitter, sarcastic"), "acting")
        self.assertEqual(F.classify_note("over the comlink from the ship"), "situation")
        self.assertEqual(F.classify_note("cut off before finishing"), "clarification")
        self.assertEqual(F.classify_note("pronounced KRAY-ah"), "pronunciation")

    def test_accents_preserved_by_word_number(self):
        orig = "Naïve café résumé, isn't it?"
        ascii_text = F.strip_accents(orig)
        self.assertEqual(ascii_text, "Naive cafe resume, isn't it?")
        measured = [["Naive", 0.1, 0.4], ["cafe", 0.45, 0.8], ["resume", 0.85, 1.3], ["isn't", 1.35, 1.6], ["it", 1.65, 1.8]]
        restored = F.restore_accented_words(measured, orig)
        self.assertEqual([w[0] for w in restored], ["Naïve", "café", "résumé", "isn't", "it"])
        self.assertEqual(restored[0][1:], [0.1, 0.4])

    def test_clock_hours_and_detours(self):
        # Spot A at (0, 0) facing +Y (yaw = pi/2)
        coords = {
            "center": (0.0, 0.0, math.pi / 2.0),
            "ahead": (0.0, 4.0, -math.pi / 2.0),
            "right": (3.0, 0.0, math.pi),
            "behind": (0.0, -2.0, math.pi / 2.0),
            "left": (-3.0, 0.0, 0.0),
        }
        obstacles = [(0.0, 2.0, "table")]  # blocks center -> ahead
        dists, detours, clocks, free_floor = F.compute_distances_and_clocks(coords, obstacles)
        self.assertEqual(clocks["center"]["ahead"], 12)
        self.assertEqual(clocks["center"]["right"], 3)
        self.assertEqual(clocks["center"]["behind"], 6)
        self.assertEqual(clocks["center"]["left"], 9)
        self.assertAlmostEqual(dists["center|ahead"], 4.0, places=2)
        self.assertIn("center|ahead", detours)
        self.assertGreater(detours["center|ahead"], dists["center|ahead"])
        self.assertGreater(free_floor, 0.0)


class TestBinaryParsersAndVfs(unittest.TestCase):
    def test_gff_inline_locstring_and_tlk(self):
        tlk_bytes = make_tlk([("From TLK", "vo_tlk_01")])
        tlk = F.TlkTable(raw=tlk_bytes)
        self.assertEqual(tlk[0], ("From TLK", "vo_tlk_01"))

        raw = make_gff(
            b"DLG ",
            {
                "TextTLK": (12, (0, [])),
                "TextInline": (12, (-1, [(0, "Inline restored line")])),
                "AnimatedCut": (0, 1),
            },
        )
        parsed = F.parse_gff(raw)
        self.assertEqual(F.resolve_locstring(parsed["TextTLK"], tlk), ("From TLK", "vo_tlk_01"))
        self.assertEqual(F.resolve_locstring(parsed["TextInline"], tlk, allow_inline=True), ("Inline restored line", ""))
        self.assertEqual(F.resolve_locstring(parsed["TextInline"], tlk, allow_inline=False), ("", ""))
        self.assertEqual(parsed["AnimatedCut"], 1)

    def test_2da_and_wav_and_ncs_parsers(self):
        raw_2da = make_2da(["label", "modelname"], [["Chair_Metal", "plc_chair01"], ["Unused", "****"]])
        da = F.parse_2da(raw_2da)
        self.assertEqual(da.get(0, "label"), "Chair_Metal")
        self.assertIsNone(da.get(1, "modelname"))

        with tempfile.TemporaryDirectory() as td:
            wp = Path(td) / "test.wav"
            wp.write_bytes(make_pcm_wav(2.5))
            dur = F.wav_duration_s(wp)
            self.assertIsNotNone(dur)
            self.assertAlmostEqual(dur, 2.5, delta=0.05)

        nwscript = """
        // Routine 0
        object GetObjectByTag(string sTag, int nNth = 0);
        // Routine 1
        void ActionMoveToObject(object oMoveTo, int bRun = FALSE, float fRange = 1.0f);
        // Routine 2
        void ActionPauseConversation();
        """
        routines = F.parse_nwscript_routines(nwscript)
        self.assertEqual([name for name, _, _ in routines], ["GetObjectByTag", "ActionMoveToObject", "ActionPauseConversation"])
        ncs_raw = make_ncs([
            ncs_consts("wp_door"),
            ncs_action(0, 1),
            ncs_action(1, 1),
            ncs_action(2, 0),
        ])
        summary, script_state = F.summarize_ncs(
            "a_move_kreia",
            ncs_raw,
            routines,
            cast_tags={"kreia": "kreia"},
            spot_tags={"wp_door": "airlock_door"},
            owner_slug="kreia",
        )
        self.assertIn("moves", summary["summary"])
        self.assertIn("pauses_conversation", summary["summary"])
        self.assertEqual(script_state, {"kreia": {"spot": "airlock_door"}})

    def test_vfs_precedence_and_dedup(self):
        with tempfile.TemporaryDirectory() as td:
            base = Path(td) / "base"
            overlay = Path(td) / "overlay"
            (base / "modules").mkdir(parents=True)
            (base / "rims").mkdir(parents=True)
            (base / "override" / "a_sub").mkdir(parents=True)
            (base / "override" / "b_sub").mkdir(parents=True)
            (base / "streamvoice").mkdir(parents=True)
            (overlay / "modules").mkdir(parents=True)
            (overlay / "override").mkdir(parents=True)
            (overlay / "streamvoice").mkdir(parents=True)

            (base / "dialog.tlk").write_bytes(make_tlk([("Base TLK", "")]))
            (overlay / "dialog.tlk").write_bytes(make_tlk([("Overlay TLK", "")]))
            (base / "streamvoice" / "v1.wav").write_bytes(make_pcm_wav(1.0))
            (overlay / "streamvoice" / "v1.wav").write_bytes(make_pcm_wav(2.0))

            # Global precedence: BIF < patch.erf < rims/*.rim
            make_key_and_bif(base, "data/dlgs.bif", [("glob_dlg", F.RES_DLG, b"BIF_GLOB")])
            (base / "patch.erf").write_bytes(make_erf([("glob_dlg", F.RES_DLG, b"PATCH_GLOB")], b"ERF "))
            (base / "rims" / "global.rim").write_bytes(make_rim([("glob_dlg", F.RES_DLG, b"RIM_GLOB")]))

            # Module with .mod MUST ignore .rim, _s.rim, _dlg.erf
            (base / "modules" / "001ebo.rim").write_bytes(make_rim([("m_dlg", F.RES_DLG, b"RIM_IGNORED")]))
            (base / "modules" / "001ebo_dlg.erf").write_bytes(make_erf([("m_dlg", F.RES_DLG, b"ERF_IGNORED")], b"ERF "))
            (base / "modules" / "001ebo.mod").write_bytes(make_erf([("m_dlg", F.RES_DLG, b"BASE_MOD")], b"MOD "))
            (overlay / "modules" / "001ebo.mod").write_bytes(make_erf([("m_dlg", F.RES_DLG, b"OVR_MOD")], b"MOD "))

            # Module without .mod: _dlg.erf < _s.rim < .rim
            (base / "modules" / "002ebo_dlg.erf").write_bytes(make_erf([("r_dlg", F.RES_DLG, b"DLG_ERF")], b"ERF "))
            (base / "modules" / "002ebo_s.rim").write_bytes(make_rim([("r_dlg", F.RES_DLG, b"S_RIM")]))
            (base / "modules" / "002ebo.rim").write_bytes(make_rim([("r_dlg", F.RES_DLG, b"MAIN_RIM")]))

            # TSL override subfolders: sorted by name, first wins; overlay override beats base override
            (base / "override" / "a_sub" / "sub_dlg.dlg").write_bytes(b"SUB_A")
            (base / "override" / "b_sub" / "sub_dlg.dlg").write_bytes(b"SUB_B")
            (base / "override" / "ovr_dlg.dlg").write_bytes(b"BASE_OVR")
            (overlay / "override" / "ovr_dlg.dlg").write_bytes(b"MOD_OVR")

            # Identical copy across two modules for dedup
            (base / "modules" / "003ebo.rim").write_bytes(make_rim([("dup_dlg", F.RES_DLG, b"SAME_BYTES")]))
            (base / "modules" / "004ebo.rim").write_bytes(make_rim([("dup_dlg", F.RES_DLG, b"SAME_BYTES")]))

            vfs = F.GameVfs("tsl", base, overlay)
            self.assertEqual(vfs.tlk[0][0], "Overlay TLK")
            self.assertEqual(vfs.sounds_wav["v1"].parent.parent, overlay)
            self.assertEqual(vfs.get_resource("glob_dlg", F.RES_DLG), b"RIM_GLOB")
            self.assertEqual(vfs.get_resource("m_dlg", F.RES_DLG, "001ebo"), b"OVR_MOD")
            self.assertEqual(vfs.get_resource("r_dlg", F.RES_DLG, "002ebo"), b"MAIN_RIM")
            self.assertEqual(vfs.get_resource("sub_dlg", F.RES_DLG), b"SUB_A")
            self.assertEqual(vfs.get_resource("ovr_dlg", F.RES_DLG), b"MOD_OVR")

            dlgs = {name: (mod, raw, also) for mod, name, raw, also in vfs.load_all_dlgs()}
            self.assertEqual(dlgs["dup_dlg"], ("003ebo", b"SAME_BYTES", ["004ebo"]))


class TestEndToEndSyntheticPipeline(unittest.TestCase):
    def test_synthetic_extraction_splitting_script_state_and_check_scene(self):
        catalogue = json.loads((HERE / "catalogue.start.json").read_text("utf8"))
        with tempfile.TemporaryDirectory() as td:
            td_p = Path(td)
            base = td_p / "base"
            out = td_p / "out"
            lines_dir = td_p / "lines"
            (base / "modules").mkdir(parents=True)
            (base / "streamvoice").mkdir(parents=True)
            lines_dir.mkdir(parents=True)

            # Build 36 voiced entries in one branch + 1 disconnected opening + 1 unreachable voiced entry
            tlk_entries = [
                ("Bridge Deck", ""),             # 0 area name
                ("Main Airlock", ""),            # 1 door name
                ("Navigation Console", ""),      # 2 console name
                ("Kreia", ""),                   # 3 creature first name
            ]
            # Entries 4..39 -> 36 voiced lines, 40 -> disconnected opening, 41 -> unreachable, 42 -> reply text
            for i in range(36):
                txt = "{coldly, walking to airlock} Naïve choice number " + str(i) if i == 0 else f"Line number {i} spoken clearly."
                tlk_entries.append((txt, ""))
                (base / "streamvoice" / f"v_{i:02d}.wav").write_bytes(make_pcm_wav(2.2))
            tlk_entries.append(("{bitterly} Second disconnected scene.", ""))  # 40
            (base / "streamvoice" / "v_disc.wav").write_bytes(make_pcm_wav(1.8))
            tlk_entries.append(("Unreachable secret line.", ""))  # 41
            (base / "streamvoice" / "v_unr.wav").write_bytes(make_pcm_wav(1.5))
            tlk_entries.append(("Tell me more.", ""))  # 42

            (base / "dialog.tlk").write_bytes(make_tlk(tlk_entries))

            # Provide lines.py JSON for v_00 to verify accented word restoration + audio summary
            (lines_dir / "v_00.json").write_text(
                json.dumps({
                    "text": "Naive choice number 0",
                    "length": 2.4,
                    "words": [["Naive", 0.1, 0.5], ["choice", 0.6, 1.0], ["number", 1.1, 1.5]],
                    "hz": 165.0,
                    "level": -12.3,
                    "effort": 1.05,
                    "fits": -0.4,
                    "loudness": [-20.0, -5.0, -10.0],
                    "pitch": [-2.0, 1.5, 3.0],
                }),
                "utf8",
            )

            # Build nwscript.nss + 2DAs in chitin.key
            nwscript = (
                "object GetObjectByTag(string sTag, int nNth = 0);\n"
                "void ActionMoveToObject(object oMoveTo, int bRun = FALSE, float fRange = 1.0f);\n"
            )
            ncs_move = make_ncs([
                ncs_consts("door_airlock"),
                ncs_action(0, 1),
                ncs_action(1, 1),
            ])
            make_key_and_bif(
                base,
                "data/core.bif",
                [
                    ("nwscript", F.RES_NSS, nwscript.encode("cp1252")),
                    ("placeables", F.RES_2DA, make_2da(["label", "modelname"], [["Console_Nav", "plc_console"]])),
                    ("appearance", F.RES_2DA, make_2da(["label"], [["P_Kreia"]])),
                    ("dialoganimations", F.RES_2DA, make_2da(["name"], [["Talk_Normal"]])),
                ],
            )

            # Build DLG: E0 -> R0 -> E1 -> R1 -> ... -> E35 (with E0 having real reply text -> can_wait=True)
            entries_gff = []
            replies_gff = []
            for i in range(36):
                r_links = []
                if i < 35:
                    ri = len(replies_gff)
                    replies_gff.append({
                        "Text": (12, (42 if i == 0 else -1, [])),
                        "EntriesList": (15, [{"Index": (4, i + 1), "IsChild": (0, 0)}]),
                    })
                    r_links.append({"Index": (4, ri)})
                e_dict: dict[str, tuple[int, Any]] = {
                    "Text": (12, (4 + i, [])),
                    "VO_ResRef": (11, f"v_{i:02d}"),
                    "Speaker": (10, ""),
                    "RepliesList": (15, r_links),
                }
                if i == 0:
                    e_dict["Script"] = (11, "a_move_kreia")
                entries_gff.append(e_dict)
            # Disconnected E36
            entries_gff.append({
                "Text": (12, (40, [])),
                "VO_ResRef": (11, "v_disc"),
                "Speaker": (10, ""),
                "RepliesList": (15, []),
            })
            # Unreachable E37
            entries_gff.append({
                "Text": (12, (41, [])),
                "VO_ResRef": (11, "v_unr"),
                "Speaker": (10, ""),
                "RepliesList": (15, []),
            })

            dlg_raw = make_gff(
                b"DLG ",
                {
                    "StartingList": (15, [{"Index": (4, 0)}, {"Index": (4, 36)}]),
                    "EntryList": (15, entries_gff),
                    "ReplyList": (15, replies_gff),
                },
            )
            are_raw = make_gff(b"ARE ", {"Name": (12, (0, [])), "Tag": (10, "003ebo")})
            git_raw = make_gff(
                b"GIT ",
                {
                    "Door List": (15, [{"Tag": (10, "door_airlock"), "TemplateResRef": (11, "utd_air"), "X": (8, 0.0), "Y": (8, 4.0), "Z": (8, 0.0), "Bearing": (8, 0.0)}]),
                    "Placeable List": (15, [{"Tag": (10, "plc_nav"), "TemplateResRef": (11, "utp_nav"), "X": (8, 2.0), "Y": (8, 1.0), "Z": (8, 0.0), "Bearing": (8, 1.57)}]),
                    "Creature List": (15, [{"TemplateResRef": (11, "utc_kreia"), "XPosition": (8, 0.0), "YPosition": (8, 0.0), "ZPosition": (8, 0.0), "XOrientation": (8, 0.0), "YOrientation": (8, 1.0)}]),
                    "WaypointList": (15, []),
                },
            )
            utd_raw = make_gff(b"UTD ", {"LocName": (12, (1, [])), "Tag": (10, "door_airlock")})
            utp_raw = make_gff(b"UTP ", {"LocName": (12, (2, [])), "Tag": (10, "plc_nav"), "Appearance": (4, 0)})
            utc_raw = make_gff(
                b"UTC ",
                {
                    "Tag": (10, "kreia"),
                    "FirstName": (12, (3, [])),
                    "Conversation": (11, "003kreia"),
                    "Appearance_Type": (2, 0),
                },
            )

            (base / "modules" / "003ebo.mod").write_bytes(
                make_erf(
                    [
                        ("003kreia", F.RES_DLG, dlg_raw),
                        ("003ebo", F.RES_ARE, are_raw),
                        ("003ebo", F.RES_GIT, git_raw),
                        ("utd_air", F.RES_UTD, utd_raw),
                        ("utp_nav", F.RES_UTP, utp_raw),
                        ("utc_kreia", F.RES_UTC, utc_raw),
                        ("a_move_kreia", F.RES_NCS, ncs_move),
                    ],
                    b"MOD ",
                )
            )
            # Second module with a later version of 003kreia sharing v_disc -> tests same_as
            dlg_v2 = make_gff(
                b"DLG ",
                {
                    "StartingList": (15, [{"Index": (4, 0)}]),
                    "EntryList": (15, [{
                        "Text": (12, (40, [])),
                        "VO_ResRef": (11, "v_disc"),
                        "Speaker": (10, ""),
                        "RepliesList": (15, []),
                    }]),
                    "ReplyList": (15, []),
                },
            )
            (base / "modules" / "004ebo.mod").write_bytes(make_erf([("003kreia", F.RES_DLG, dlg_v2)], b"MOD "))

            # Limits file
            limits_path = out / "sheets" / "limits.json"
            limits_path.parent.mkdir(parents=True)
            limits_path.write_text(json.dumps([{"who": "kreia", "limit": "blind", "from": "the beginning"}]), "utf8")

            vfs = F.GameVfs("tsl", base, None)
            res = F.extract_game(vfs, out, lines_dir=lines_dir, limits_path=limits_path)
            # 36-line component splits into 2 scenes (<=30 voiced each) + 1 disconnected scene + 1 scene in 004ebo = 4 scenes
            self.assertEqual(len(res["scenes"]), 4)
            self.assertEqual(res["unreachable_count"], 1)

            # Verify every scene passes join.py + check_scene.py with 0 faults!
            s003 = [s for s in res["scenes"] if s["meta"]["module"] == "003ebo"]
            self.assertEqual(len(s003), 3)
            for sc in res["scenes"]:
                self.assertRegex(sc["meta"]["scene"], F.SLUG_RE)
                self.assertRegex(sc["meta"]["facts_digest"], r"^sha256:[a-f0-9]{32}$")
                self.assertLessEqual(sum(1 for l in sc["lines"] if l["voice"]), 30)
                # Meta and Cast MUST have only schema keys
                self.assertTrue(set(sc["meta"]) <= {"game", "module", "dlg", "scene", "staging_mode", "continues_from", "facts_digest"})
                for who, actor in sc["cast"].items():
                    self.assertEqual(set(actor), {"binding", "presence", "body_type", "limits"})
                joined = stub_valid_scene(sc, catalogue)
                faults, _ = check(joined, sc, catalogue)
                self.assertEqual(faults, [], f"Faults in {sc['meta']['scene']}: {faults}")

            # Verify E0 specifics: accented word restored, audio summary, script_state, limits, can_wait
            first_scene = s003[0]
            e0 = first_scene["lines"][0]
            self.assertTrue(e0["words_measured"])
            self.assertEqual(e0["words"][0][0], "Naïve")
            self.assertEqual(e0["audio"]["hz"], 165.0)
            self.assertTrue(e0["can_wait"])
            self.assertEqual(e0["script_state"], {"kreia": {"spot": "main_airlock"}})
            self.assertEqual(first_scene["cast"]["kreia"]["limits"], ["blind"])

            # Verify second chunk has continues_from
            self.assertIn("continues_from", s003[1]["meta"])

            # Verify same_as in 004ebo
            s004 = [s for s in res["scenes"] if s["meta"]["module"] == "004ebo"][0]
            self.assertIn("same_as", s004["lines"][0])
            self.assertEqual(s004["lines"][0]["same_as"]["module"], "003ebo")

            # Verify recordings jsonl has accent-stripped text for lines.py
            recs = [json.loads(line) for line in (out / "tsl_recordings.jsonl").read_text("utf8").splitlines() if line]
            rec0 = next(r for r in recs if r["voice"] == "v_00")
            self.assertIn("Naive", rec0["text"])
            self.assertNotIn("Naïve", rec0["text"])

            # Verify job cutting
            jobs = F.cut_jobs(res["scenes"])
            self.assertGreaterEqual(len(jobs), 2)
            self.assertEqual([j["order_index"] for j in jobs], list(range(len(jobs))))


class TestExampleFactsSchemaParity(unittest.TestCase):
    def test_example_facts_keys_compatible(self):
        ex = json.loads((HERE / "scene.example.facts.json").read_text("utf8"))
        self.assertTrue(set(ex["meta"]) <= {"game", "module", "dlg", "scene", "staging_mode", "continues_from", "facts_digest"})
        for actor in ex["cast"].values():
            self.assertEqual(set(actor), {"binding", "presence", "body_type", "limits"})


class TestAuditFixRegressionsSynthetic(unittest.TestCase):
    def test_workbench_affordance_and_invis_skip_and_spot_synthesis(self):
        aff_wb, rfm_wb = F._classify_placeable_affordances("RepairTable2", "Workbench", "plc_workb_rep")
        self.assertEqual(aff_wb, ["stand", "work_surface", "prop_surface"])
        self.assertTrue(rfm_wb)

        aff_bench, rfm_bench = F._classify_placeable_affordances("Bench", "Park Bench", "plc_bench")
        self.assertEqual(aff_bench, ["stand", "sit_chair"])
        self.assertTrue(rfm_bench)

        aff_term, _ = F._classify_placeable_affordances("BenchTerminal", "Terminal", "plc_term")
        self.assertEqual(aff_term, ["stand", "console", "work_surface"])

        # Build a synthetic place with invisible helpers + 1 distant spot (>20m) + 1 near spot
        with tempfile.TemporaryDirectory() as td:
            base = Path(td)
            (base / "modules").mkdir(parents=True)
            (base / "dialog.tlk").write_bytes(make_tlk([
                ("Test Area", ""),     # 0
                ("Workbench", ""),     # 1
                ("KreiaInvis", ""),    # 2
                ("Transition Abort Object", ""),  # 3
                ("Far Crate", ""),     # 4
            ]))
            make_key_and_bif(
                base,
                "data/core.bif",
                [
                    ("placeables", F.RES_2DA, make_2da(["label", "modelname"], [
                        ["RepairTable2", "plc_workb_rep"],
                        ["Invisible", "plc_invis"],
                        ["Crate", "plc_crate"],
                    ])),
                ],
            )
            are_raw = make_gff(b"ARE ", {"Name": (12, (0, [])), "Tag": (10, "tmod")})
            git_raw = make_gff(
                b"GIT ",
                {
                    "Door List": (15, []),
                    "Placeable List": (15, [
                        {"Tag": (10, "plc_workb_rep"), "TemplateResRef": (11, "utp_wb"), "X": (8, 0.0), "Y": (8, 0.0), "Z": (8, 0.0), "Bearing": (8, 0.0)},
                        {"Tag": (10, "invisible008"), "TemplateResRef": (11, "utp_invis"), "X": (8, 1.0), "Y": (8, 1.0), "Z": (8, 0.0), "Bearing": (8, 0.0)},
                        {"Tag": (10, "transition_abort_object"), "TemplateResRef": (11, "utp_abort"), "X": (8, 2.0), "Y": (8, 0.0), "Z": (8, 0.0), "Bearing": (8, 0.0)},
                        {"Tag": (10, "far_crate"), "TemplateResRef": (11, "utp_far"), "X": (8, 50.0), "Y": (8, 0.0), "Z": (8, 0.0), "Bearing": (8, 0.0)},
                    ]),
                    "Creature List": (15, []),
                    "WaypointList": (15, []),
                },
            )
            utp_wb = make_gff(b"UTP ", {"LocName": (12, (1, [])), "Tag": (10, "plc_workb_rep"), "Appearance": (4, 0)})
            utp_invis = make_gff(b"UTP ", {"LocName": (12, (2, [])), "Tag": (10, "invisible008"), "Appearance": (4, 1)})
            utp_abort = make_gff(b"UTP ", {"LocName": (12, (3, [])), "Tag": (10, "transition_abort_object"), "Appearance": (4, 1)})
            utp_far = make_gff(b"UTP ", {"LocName": (12, (4, [])), "Tag": (10, "far_crate"), "Appearance": (4, 2)})
            (base / "modules" / "tmod.mod").write_bytes(make_erf([
                ("tmod", F.RES_ARE, are_raw),
                ("tmod", F.RES_GIT, git_raw),
                ("utp_wb", F.RES_UTP, utp_wb),
                ("utp_invis", F.RES_UTP, utp_invis),
                ("utp_abort", F.RES_UTP, utp_abort),
                ("utp_far", F.RES_UTP, utp_far),
            ], b"MOD "))

            vfs = F.GameVfs("tsl", base, None)
            place = F.build_place(vfs, "tmod")
            self.assertIn("workbench", place["all_spots"])
            self.assertEqual(place["all_spots"]["workbench"]["affordances"], ["stand", "work_surface", "prop_surface"])
            for sp in place["all_spots"]:
                self.assertNotIn("invis", sp)
                self.assertNotIn("abort", sp)

            # select_scene_spots excludes >20m spot and synthesizes up to 3 nearby spots when <3 within 12m
            spots, dists, _, _, _ = F.select_scene_spots(place, "anchored", owner_coord=(0.0, 0.0))
            self.assertIn("workbench", spots)
            self.assertNotIn("far_crate", spots)
            self.assertGreaterEqual(len(spots), 3)
            self.assertIn("talk_mark", spots)
            self.assertIn("near_spot", spots)

    def test_voice_priority_stunt_per_scene_cast_cleanup_not_acted_and_acyclic(self):
        catalogue = json.loads((HERE / "catalogue.start.json").read_text("utf8"))
        with tempfile.TemporaryDirectory() as td:
            td_p = Path(td)
            base = td_p / "base"
            out = td_p / "out"
            (base / "modules").mkdir(parents=True)
            (base / "streamwaves").mkdir(parents=True)
            (base / "streamsounds").mkdir(parents=True)

            # Audio files: Sound in streamwaves beats dead VO_ResRef; Sound in streamsounds -> alien/droid
            (base / "streamwaves" / "real_sound.wav").write_bytes(make_pcm_wav(1.5))
            (base / "streamsounds" / "c_wraid_bat1.wav").write_bytes(make_pcm_wav(1.2))
            (base / "streamsounds" / "c_drd_beep1.wav").write_bytes(make_pcm_wav(1.1))
            for i in range(32):
                (base / "streamwaves" / f"loop_{i:02d}.wav").write_bytes(make_pcm_wav(1.3))

            tlk_entries = [
                ("Test Line Sound", ""),       # 0
                ("Alien Roar Line", ""),       # 1
                ("Droid Beep Line", ""),       # 2
                ("It is time.", ""),           # 3
                ("Where are we going?", ""),   # 4
                ("Back to the start.", ""),    # 5
            ] + [(f"Loop line {i}.", "") for i in range(32)]
            (base / "dialog.tlk").write_bytes(make_tlk(tlk_entries))

            nwscript = (
                "void SetLocalBoolean(object oObject, int nIndex, int nValue);\n"
                "object GetObjectByTag(string sTag, int nNth = 0);\n"
                "void ActionMoveToLocation(location lDestination, int bRun = FALSE);\n"
            )
            ncs_global_only = make_ncs([ncs_action(0, 3)])
            make_key_and_bif(
                base,
                "data/core.bif",
                [
                    ("nwscript", F.RES_NSS, nwscript.encode("cp1252")),
                    ("dialoganimations", F.RES_2DA, make_2da(["name"], [["Stand_Attention"]])),
                ],
            )

            # 1) DLG testing voice resolution priority + per-scene staging_mode + empty bookkeeping not_acted
            dlg_voice = make_gff(
                b"DLG ",
                {
                    "StuntList": (15, [{"Participant": (10, "OWNER"), "StuntModel": (11, "stunt01")}]),
                    "StartingList": (15, [{"Index": (4, 0)}, {"Index": (4, 3)}]),
                    "EntryList": (15, [
                        # E0: empty bookkeeping node with sets_global script + trivial Stand_Attention -> not_acted!
                        {
                            "Text": (12, (-1, [])),
                            "Speaker": (10, "invis_helper"),
                            "Script": (11, "a_flag"),
                            "AnimList": (15, [{"Participant": (10, "OWNER"), "Animation": (4, 10000)}]),
                            "RepliesList": (15, [{"Index": (4, 0)}]),
                        },
                        # E1: dead VO_ResRef + real Sound in streamwaves + stunt CameraAngle=5 -> staged
                        {
                            "Text": (12, (0, [])),
                            "VO_ResRef": (11, "missing_vo_999"),
                            "Sound": (11, "real_sound"),
                            "Speaker": (10, ""),
                            "CameraAngle": (4, 5),
                            "RepliesList": (15, [{"Index": (4, 1)}]),
                        },
                        # E2: streamsounds alien VO
                        {
                            "Text": (12, (1, [])),
                            "VO_ResRef": (11, "missing_vo_888"),
                            "Sound": (11, "c_wraid_bat1"),
                            "Speaker": (10, ""),
                            "RepliesList": (15, []),
                        },
                        # E3: second disconnected scene with NO stunt camera/anim -> anchored! + droid streamsounds VO
                        {
                            "Text": (12, (2, [])),
                            "VO_ResRef": (11, "missing_vo_777"),
                            "Sound": (11, "c_drd_beep1"),
                            "Speaker": (10, ""),
                            "RepliesList": (15, []),
                        },
                    ]),
                    "ReplyList": (15, [
                        {"Text": (12, (-1, [])), "EntriesList": (15, [{"Index": (4, 1), "IsChild": (0, 0)}])},
                        {"Text": (12, (-1, [])), "EntriesList": (15, [{"Index": (4, 2), "IsChild": (0, 0)}])},
                    ]),
                },
            )

            # 2) Companion-to-companion DLG (like attkreia) with no owner/player participation
            dlg_comp = make_gff(
                b"DLG ",
                {
                    "StartingList": (15, [{"Index": (4, 0)}]),
                    "EntryList": (15, [
                        {"Text": (12, (3, [])), "VO_ResRef": (11, "real_sound"), "Speaker": (10, "Kreia"), "Listener": (10, "KreiaInvis"), "RepliesList": (15, [{"Index": (4, 0)}])},
                        {"Text": (12, (4, [])), "VO_ResRef": (11, "real_sound"), "Speaker": (10, "Atton"), "Listener": (10, ""), "RepliesList": (15, [])},
                    ]),
                    "ReplyList": (15, [
                        {"Text": (12, (-1, [])), "EntriesList": (15, [{"Index": (4, 1), "IsChild": (0, 0)}])},
                    ]),
                },
            )

            # 3) Split component with a loop-back edge from E31 back to E0 -> must stay acyclic!
            loop_entries = []
            loop_replies = []
            for i in range(32):
                ri = len(loop_replies)
                target = (i + 1) if i < 31 else 0
                loop_replies.append({
                    "Text": (12, (-1, [])),
                    "EntriesList": (15, [{"Index": (4, target), "IsChild": (0, 1 if i == 31 else 0)}]),
                })
                loop_entries.append({
                    "Text": (12, (6 + i, [])),
                    "VO_ResRef": (11, f"loop_{i:02d}"),
                    "Speaker": (10, ""),
                    "RepliesList": (15, [{"Index": (4, ri)}]),
                })
            dlg_loop = make_gff(
                b"DLG ",
                {
                    "StartingList": (15, [{"Index": (4, 0)}]),
                    "EntryList": (15, loop_entries),
                    "ReplyList": (15, loop_replies),
                },
            )

            (base / "modules" / "mtest.mod").write_bytes(make_erf([
                ("d_voice", F.RES_DLG, dlg_voice),
                ("attkreia", F.RES_DLG, dlg_comp),
                ("d_loop", F.RES_DLG, dlg_loop),
                ("a_flag", F.RES_NCS, ncs_global_only),
            ], b"MOD "))

            vfs = F.GameVfs("tsl", base, None)
            res = F.extract_game(vfs, out)
            by_dlg: dict[str, list[dict[str, Any]]] = {}
            for sc in res["scenes"]:
                by_dlg.setdefault(sc["meta"]["dlg"], []).append(sc)
                joined = stub_valid_scene(sc, catalogue)
                faults, _ = check(joined, sc, catalogue)
                self.assertEqual(faults, [], f"Faults in {sc['meta']['scene']}: {faults}")

            # Verify d_voice
            dv = by_dlg["d_voice"]
            self.assertEqual(len(dv), 2)
            self.assertEqual(dv[0]["meta"]["staging_mode"], "staged")
            self.assertEqual(dv[1]["meta"]["staging_mode"], "anchored")
            self.assertNotIn("invis_helper", dv[0]["cast"])
            l_by_node = {ln["node"]: ln for ln in dv[0]["lines"]}
            self.assertEqual(l_by_node["E0"]["voice_kind"], "not_acted")
            self.assertEqual(l_by_node["E1"]["voice"], "real_sound")
            self.assertEqual(l_by_node["E1"]["voice_kind"], "spoken")
            self.assertEqual(l_by_node["E2"]["voice"], "c_wraid_bat1")
            self.assertEqual(l_by_node["E2"]["voice_kind"], "alien")
            self.assertEqual(dv[1]["lines"][0]["voice"], "c_drd_beep1")
            self.assertEqual(dv[1]["lines"][0]["voice_kind"], "droid")

            # Verify attkreia companion-to-companion cast & listener & presence
            ak = by_dlg["attkreia"][0]
            self.assertEqual(set(ak["cast"]), {"kreia", "atton"})
            self.assertEqual(ak["cast"]["kreia"]["presence"], "always")
            self.assertEqual(ak["cast"]["atton"]["presence"], "always")
            self.assertEqual(ak["lines"][0]["listener"], "atton")
            self.assertEqual(ak["lines"][1]["listener"], "kreia")

            # Verify d_loop acyclic continues_from
            dl = by_dlg["d_loop"]
            self.assertEqual(len(dl), 2)
            self.assertNotIn("continues_from", dl[0]["meta"])
            self.assertEqual(dl[0]["lines"][0]["comes_from"], ["start"])
            self.assertTrue(dl[0]["lines"][0].get("may_reset"))
            self.assertIn("continues_from", dl[1]["meta"])
            self.assertEqual(dl[1]["meta"]["continues_from"][0]["scene"], dl[0]["meta"]["scene"])

    def test_cut_jobs_packing_and_team_rules(self):
        def mk_scene(mod: str, dlg: str, sc_name: str, n_voiced: int, speaker: str = "guard", notes: int = 0) -> dict[str, Any]:
            lines = []
            for i in range(n_voiced):
                lines.append({
                    "node": f"E{i}",
                    "voice": f"v_{sc_name}_{i}",
                    "voice_kind": "spoken",
                    "speaker": speaker,
                    "notes": [{"id": "n1", "kind": "acting", "text": "quietly"}] if i < notes else [],
                })
            return {
                "meta": {"game": "tsl", "module": mod, "dlg": dlg, "scene": sc_name, "staging_mode": "anchored"},
                "cast_info": {speaker: {"canonical_character": speaker}},
                "lines": lines,
            }

        # 3 disconnected <=10-line scenes from same DLG (6 + 5 + 4 = 15) + 4 <=3-line scenes from different DLGs in same module
        scenes = [
            mk_scene("201tel", "d_big", "d_big_01", 20, speaker="guard"),  # will be marked important since <40 scenes!
            mk_scene("201tel", "d_multi", "d_multi_01", 6, speaker="guard"),
            mk_scene("201tel", "d_multi", "d_multi_02", 5, speaker="guard"),
            mk_scene("201tel", "d_multi", "d_multi_03", 4, speaker="guard"),
            mk_scene("201tel", "d_s1", "d_s1_01", 2, speaker="guard"),
            mk_scene("201tel", "d_s2", "d_s2_01", 2, speaker="guard"),
            mk_scene("201tel", "d_s3", "d_s3_01", 1, speaker="guard"),
        ]
        # Add 40 higher-scoring companion scenes so d_multi & d_s* are NOT in top-40 important
        for i in range(40):
            scenes.append(mk_scene("101per", f"d_imp_{i:02d}", f"d_imp_{i:02d}_01", 12, speaker="kreia", notes=4))
        # Also add a 12-line NPC scene with only 1 companion interjection (<3 lines and <25%) -> must be middle, not full!
        interj = mk_scene("201tel", "d_interj", "d_interj_01", 11, speaker="guard")
        interj["cast_info"]["atton"] = {"canonical_character": "atton"}
        interj["lines"].append({"node": "E11", "voice": "v_int", "voice_kind": "spoken", "speaker": "atton", "notes": []})
        scenes.append(interj)

        jobs = F.cut_jobs(scenes)
        by_dlg_scenes = {tuple(s["scene"] for s in j["scenes"]): j for j in jobs}
        # d_multi_01..03 packed into 1 middle job (15 lines, 3 scenes)
        multi_job = by_dlg_scenes[("d_multi_01", "d_multi_02", "d_multi_03")]
        self.assertEqual(multi_job["voiced_lines"], 15)
        self.assertEqual(multi_job["team"], "middle")
        # d_s1..03 packed into 1 small job (5 lines, 3 scenes)
        small_job = by_dlg_scenes[("d_s1_01", "d_s2_01", "d_s3_01")]
        self.assertEqual(small_job["voiced_lines"], 5)
        self.assertEqual(small_job["team"], "small")
        # d_interj_01 has only 1/12 companion line -> middle (not full!)
        interj_job = by_dlg_scenes[("d_interj_01",)]
        self.assertEqual(interj_job["team"], "middle")

    def test_alien_fits_and_generic_soundbank_detection(self):
        # 1) Direct soundbank prefix checks
        for pref in (
            "n_genhutt_comm1_",
            "n_ithorian_comm1",
            "n_rodian_comm1",
            "n_twilek_comm1",
            "n_selkath_comm1",
            "n_wookiee_comm1",
            "n_duros_comm1",
            "n_jawas_comm1",
            "n_sandp_comm1",
            "n_rakata_comm1",
            "n_sullust_comm1",
            "n_bith_comm1",
            "n_gammor_comm1",
            "n_aquali_comm1",
            "n_trandosh_comm1",
            "n_genith_comm",
            "n_gsel2_coml",
            "n_grodian_comm1",
            "n_gmtwilek_comm1",
            "n_grakata_angm",
            "n_gengamm_coms1",
            "n_genjawa_coms1",
        ):
            self.assertEqual(
                F._detect_voice_kind(pref, "Some subtitle", [], "humanoid", False, False),
                "alien",
                f"Expected {pref} to be classified as alien",
            )
        self.assertEqual(
            F._detect_voice_kind("n_gendro_coms1", "Beep", [], "humanoid", False, False),
            "droid",
        )
        self.assertEqual(
            F._detect_voice_kind("nm01aatras02000_", "Hello there", [], "humanoid", False, False),
            "spoken",
        )

        # 2) End-to-end synthetic extraction with --lines-dir verifying fits < -1.5 vs fits >= -1.5 and generic bank
        catalogue = json.loads((HERE / "catalogue.start.json").read_text("utf8"))
        with tempfile.TemporaryDirectory() as td:
            td_p = Path(td)
            base = td_p / "base"
            out = td_p / "out"
            lines_dir = td_p / "lines"
            (base / "modules").mkdir(parents=True)
            (base / "streamwaves").mkdir(parents=True)
            lines_dir.mkdir(parents=True)

            voices = [
                ("v_eng_ok", -0.4, [["Hello", 0.1, 0.5], ["friend", 0.6, 1.0]], ""),
                ("v_eng_edge", -1.5, [["Right", 0.1, 0.5], ["here", 0.6, 1.0]], ""),
                ("v_alien_fits", -2.2, [["Phantom", 0.1, 0.5], ["words", 0.6, 1.0]], "rodian_npc"),
                ("n_genhutt_comm1_", -1.2, [["Hutt", 0.1, 0.5], ["gibberish", 0.6, 1.0]], ""),
                ("v_vocoder_short", -2.86, [], ""),
            ]
            tlk_entries = [
                ("Hello friend.", ""),
                ("Right here.", ""),
                ("Alien speech without bank prefix.", ""),
                ("Hutt speech with bank prefix.", ""),
                ("Failed.", ""),
            ]
            for vname, fits_val, wlist, _ in voices:
                (base / "streamwaves" / f"{vname}.wav").write_bytes(make_pcm_wav(2.0))
                (lines_dir / f"{vname}.json").write_text(
                    json.dumps({"length": 2.0, "words": wlist, "fits": fits_val, "hz": 120.0}),
                    "utf8",
                )
            (base / "dialog.tlk").write_bytes(make_tlk(tlk_entries))
            make_key_and_bif(base, "data/core.bif", [("nwscript", F.RES_NSS, b"")])

            entries_gff = []
            replies_gff = []
            for i, (vname, _, _, spk_tag) in enumerate(voices):
                rlinks = []
                if i < len(voices) - 1:
                    replies_gff.append({
                        "Text": (12, (-1, [])),
                        "EntriesList": (15, [{"Index": (4, i + 1), "IsChild": (0, 0)}]),
                    })
                    rlinks.append({"Index": (4, i)})
                entries_gff.append({
                    "Text": (12, (i, [])),
                    "VO_ResRef": (11, vname),
                    "Speaker": (10, spk_tag),
                    "RepliesList": (15, rlinks),
                })
            dlg_raw = make_gff(
                b"DLG ",
                {
                    "StartingList": (15, [{"Index": (4, 0)}]),
                    "EntryList": (15, entries_gff),
                    "ReplyList": (15, replies_gff),
                },
            )
            (base / "modules" / "m_alien.mod").write_bytes(make_erf([("d_alien", F.RES_DLG, dlg_raw)], b"MOD "))

            vfs = F.GameVfs("k1", base, None)
            res = F.extract_game(vfs, out, lines_dir=lines_dir)
            sc = res["scenes"][0]
            by_node = {ln["node"]: ln for ln in sc["lines"]}

            # E0: fits -0.4 -> spoken with words
            self.assertEqual(by_node["E0"]["voice_kind"], "spoken")
            self.assertEqual(len(by_node["E0"]["words"]), 2)
            # E1: fits -1.5 (not < -1.5) -> spoken with words
            self.assertEqual(by_node["E1"]["voice_kind"], "spoken")
            self.assertEqual(len(by_node["E1"]["words"]), 2)
            # E2: alien_nonhuman speaker with fits -2.2 < -1.5 -> alien with empty words
            self.assertEqual(by_node["E2"]["voice_kind"], "alien")
            self.assertEqual(by_node["E2"]["words"], [])
            self.assertEqual(by_node["E2"]["audio"]["fits"], -2.2)
            # E3: n_genhutt_ prefix even when fits is -1.2 -> alien with empty words
            self.assertEqual(by_node["E3"]["voice_kind"], "alien")
            self.assertEqual(by_node["E3"]["words"], [])
            # E4: humanoid English speaker with low fits (-2.86) & empty words -> stays spoken with estimated words
            self.assertEqual(by_node["E4"]["voice_kind"], "spoken")
            self.assertEqual(len(by_node["E4"]["words"]), 1)
            self.assertEqual(by_node["E4"]["words"][0][0], "Failed")

            joined = stub_valid_scene(sc, catalogue)
            faults, _ = check(joined, sc, catalogue)
            self.assertEqual(faults, [])

    def test_speaker_alias_normalization(self):
        cases = [
            # Explicitly audited stray companion tags
            ({"dlg_name": "disc_enc", "game": "tsl"}, "disciple"),
            ({"dlg_name": "carthend", "game": "tsl"}, "carth"),
            ({"dlg_name": "unk44_evilbast2", "game": "k1"}, "bastila"),
            ({"dlg_name": "tar03_cand031", "game": "k1"}, "canderous"),
            # Additional verified companion / main-character aliases
            ({"dlg_name": "discadm", "game": "tsl"}, "disciple"),
            ({"dlg_name": "discend", "game": "tsl"}, "disciple"),
            ({"tag": "unk44_evilBastila", "game": "k1"}, "bastila"),
            ({"dlg_name": "tar03_cand033", "game": "k1"}, "canderous"),
            ({"dlg_name": "lev40_cand_dlg", "game": "k1"}, "canderous"),
            ({"tag": "rulan_cand", "game": "k1"}, "canderous"),
            ({"dlg_name": "attontmp", "game": "tsl"}, "atton"),
            ({"dlg_name": "232bdur", "game": "tsl"}, "bao_dur"),
            ({"dlg_name": "visasend", "game": "tsl"}, "visas"),
            ({"dlg_name": "kreatris", "game": "tsl"}, "kreia"),
            ({"dlg_name": "k_sta_darthmalak", "game": "k1"}, "malak"),
            ({"dlg_name": "lev40_saul402", "game": "k1"}, "saul_karath"),
            ({"tag": "T3M3", "game": "k1"}, "t3_m4"),
            ({"dlg_name": "dan13_yuthura", "game": "k1"}, "yuthura"),
            # Guard: Admiral Varko reuses AdmrlSaulKar tag in K1 stunt_19 and must NOT alias to saul_karath
            ({"tag": "AdmrlSaulKar", "display_name": "Admiral Varko", "game": "k1"}, "admiral_varko"),
        ]
        for kwargs, expected in cases:
            self.assertEqual(F.canonical_character(**kwargs), expected, f"Failed for {kwargs}")


class TestLiveAuditRegressions(unittest.TestCase):
    @unittest.skipUnless(
        F.DEFAULT_K1_BASE.exists() and F.DEFAULT_K1_OVERLAY.exists(),
        "K1 + K1CP install not present",
    )
    def test_k1_end_trask01_and_unk41_mission(self):
        vfs = F.GameVfs("k1", F.DEFAULT_K1_BASE, F.DEFAULT_K1_OVERLAY)
        with tempfile.TemporaryDirectory() as td:
            res_trask = F.extract_game(vfs, Path(td), module_filter="end_m01aa", dlg_filter="end_trask01")
            lines_trask = {ln["node"]: ln for sc in res_trask["scenes"] for ln in sc["lines"]}
            self.assertEqual(lines_trask["E55"]["voice"], "nm01aatras02000_")
            self.assertEqual(lines_trask["E57"]["voice"], "nm01aatras02002_")
            self.assertEqual(lines_trask["E58"]["voice"], "nm01aatras02003_")
            for nid in ("E55", "E57", "E58"):
                self.assertEqual(lines_trask[nid]["voice_kind"], "spoken")

            res_unk = F.extract_game(vfs, Path(td), module_filter="unk_m41aa", dlg_filter="unk41_mission")
            sc_by_name = {sc["meta"]["scene"]: sc for sc in res_unk["scenes"]}
            self.assertEqual(sc_by_name["unk41_mission_01"]["meta"]["staging_mode"], "staged")
            self.assertEqual(sc_by_name["unk41_mission_02"]["meta"]["staging_mode"], "anchored")
            z_lines = {ln["node"]: ln for ln in sc_by_name["unk41_mission_01"]["lines"] if ln["speaker"] == "zaalbar"}
            for nid in ("E3", "E5", "E6", "E8", "E12"):
                self.assertIsNotNone(z_lines[nid]["voice"])
                self.assertEqual(z_lines[nid]["voice_kind"], "alien")

    @unittest.skipUnless(
        F.DEFAULT_TSL_BASE.exists() and F.DEFAULT_TSL_OVERLAY.exists(),
        "TSL + TSLRCM install not present",
    )
    def test_tsl_attkreia_101atton_101kreia_and_003ebo(self):
        vfs = F.GameVfs("tsl", F.DEFAULT_TSL_BASE, F.DEFAULT_TSL_OVERLAY)
        # 003ebo workbench & no *invis* spots
        p003 = F.build_place(vfs, "003ebo")
        self.assertIn("workbench", p003["all_spots"])
        self.assertIn("work_surface", p003["all_spots"]["workbench"]["affordances"])
        self.assertNotIn("sit_chair", p003["all_spots"]["workbench"]["affordances"])
        self.assertEqual([s for s in p003["all_spots"] if "invis" in s or "transition_abort" in s], [])

        with tempfile.TemporaryDirectory() as td:
            # attkreia_01: no fake attkreia actor, real Kreia/Atton listeners, presence always
            res_ak = F.extract_game(vfs, Path(td), module_filter="003ebo", dlg_filter="attkreia")
            ak1 = next(sc for sc in res_ak["scenes"] if sc["meta"]["scene"] == "attkreia_01")
            self.assertNotIn("attkreia", ak1["cast"])
            self.assertEqual(set(ak1["cast"]), {"kreia", "atton"})
            self.assertEqual(ak1["cast"]["kreia"]["presence"], "always")
            self.assertEqual(ak1["cast"]["atton"]["presence"], "always")
            for ln in ak1["lines"]:
                self.assertIn(ln["listener"], {"kreia", "atton"})
                self.assertNotEqual(ln["listener"], ln["speaker"])

            # 101atton: E56 not_acted, E134 script_state, no backward continues_from
            res_att = F.extract_game(vfs, Path(td), module_filter="101per", dlg_filter="101atton")
            idx_map = {sc["meta"]["scene"]: i for i, sc in enumerate(res_att["scenes"])}
            for i, sc in enumerate(res_att["scenes"]):
                for cf in sc["meta"].get("continues_from", []):
                    self.assertLess(idx_map[cf["scene"]], i)
            s1 = res_att["scenes"][0]
            self.assertNotIn("continues_from", s1["meta"])
            lines_s1 = {ln["node"]: ln for ln in s1["lines"]}
            self.assertEqual(lines_s1["E56"]["voice_kind"], "not_acted")
            # The script names Atton, but it is the player who walks to his cage
            self.assertEqual(lines_s1["E134"].get("script_state"), {"player": {"spot": "wp_attoncage"}})

            # 101kreia: non-stunt scenes are anchored
            res_kr = F.extract_game(vfs, Path(td), module_filter="101per", dlg_filter="101kreia")
            self.assertTrue(any(sc["meta"]["staging_mode"] == "anchored" for sc in res_kr["scenes"]))
            self.assertTrue(all(sc["meta"]["staging_mode"] == "anchored" for sc in res_kr["scenes"]))


class TestLiveBaselineCounts(unittest.TestCase):
    @unittest.skipUnless(
        F.DEFAULT_TSL_BASE.exists() and F.DEFAULT_TSL_OVERLAY.exists(),
        "TSL + TSLRCM install not present",
    )
    def test_tsl_baseline_counts(self):
        vfs = F.GameVfs("tsl", F.DEFAULT_TSL_BASE, F.DEFAULT_TSL_OVERLAY)
        res = F.count_game(vfs)
        self.assertEqual(res["baseline"], F.BASELINE_COUNTS["tsl"])

    @unittest.skipUnless(
        F.DEFAULT_K1_BASE.exists() and F.DEFAULT_K1_OVERLAY.exists(),
        "K1 + K1CP install not present",
    )
    def test_k1_baseline_counts(self):
        vfs = F.GameVfs("k1", F.DEFAULT_K1_BASE, F.DEFAULT_K1_OVERLAY)
        res = F.count_game(vfs)
        self.assertEqual(res["baseline"], F.BASELINE_COUNTS["k1"])


if __name__ == "__main__":
    unittest.main(verbosity=2)
