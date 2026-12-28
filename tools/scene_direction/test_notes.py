"""Unit and integration tests for notes.py.

    python test_notes.py
"""
from __future__ import annotations

import json
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).parent
if str(HERE) not in sys.path:
    sys.path.insert(0, str(HERE))

import facts as F
import notes as N
from test_facts import make_erf, make_gff, make_pcm_wav, make_tlk


class TestNoteFlags(unittest.TestCase):
    def test_all_seven_flags(self):
        self.assertIn("copy", N.detect_note_flags("quiet", is_copy=True))
        self.assertIn("combat_shout", N.detect_note_flags("shouting in combat"))
        self.assertIn("vision", N.detect_note_flags("pitiful illusion of Kreia"))
        self.assertIn("vision", N.detect_note_flags("calm", module="711kor"))
        self.assertIn("disguise", N.detect_note_flags("pretending to be a guard in disguise"))
        self.assertIn("mind_control", N.detect_note_flags("under mind control, flat"))
        self.assertIn("overheard", N.detect_note_flags("inner thought, overheard by player"))
        self.assertIn("fourth_wall", N.detect_note_flags("breaking character, fourth wall joke"))

        # Normal situation note about player should NOT trigger fourth_wall
        normal = N.detect_note_flags("if the player helped the merchant, warm and sincere")
        self.assertEqual(normal, [])


class TestSyntheticNotesExtraction(unittest.TestCase):
    def test_tsl_notes_and_index(self):
        with tempfile.TemporaryDirectory() as td:
            td_p = Path(td)
            base = td_p / "base"
            out = td_p / "out"
            (base / "modules").mkdir(parents=True)
            (base / "streamvoice").mkdir(parents=True)

            tlk_entries = [
                ("Kreia", ""),                                                              # 0
                ("Atton", ""),                                                              # 1
                ("Why did you come here?", ""),                                             # 2 reply
                ("{coldly, quiet} {like a teacher testing a pupil} Listen carefully.", ""), # 3 E0
                ("[GP: camera pans to door] {overheard inner thought} She knows.", ""),     # 4 E1
                ("{pitiful illusion in the tomb} Help me!", ""),                            # 5 E2
            ]
            (base / "dialog.tlk").write_bytes(make_tlk(tlk_entries))
            for v in ("v_k0", "v_a1", "v_k2"):
                (base / "streamvoice" / f"{v}.wav").write_bytes(make_pcm_wav(1.5))

            dlg1 = make_gff(
                b"DLG ",
                {
                    "StartingList": (15, [{"Index": (4, 0)}]),
                    "EntryList": (
                        15,
                        [
                            {
                                "Text": (12, (3, [])),
                                "VO_ResRef": (11, "v_k0"),
                                "Speaker": (10, ""),
                                "RepliesList": (15, [{"Index": (4, 0)}]),
                            },
                            {
                                "Text": (12, (4, [])),
                                "VO_ResRef": (11, "v_a1"),
                                "Speaker": (10, "atton"),
                                "RepliesList": (15, []),
                            },
                        ],
                    ),
                    "ReplyList": (
                        15,
                        [
                            {
                                "Text": (12, (2, [])),
                                "EntriesList": (15, [{"Index": (4, 1)}]),
                            }
                        ],
                    ),
                },
            )
            # Second module with vision + copy of v_k0
            dlg2 = make_gff(
                b"DLG ",
                {
                    "StartingList": (15, [{"Index": (4, 0)}]),
                    "EntryList": (
                        15,
                        [
                            {
                                "Text": (12, (3, [])),
                                "VO_ResRef": (11, "v_k0"),
                                "Speaker": (10, "kreia"),
                                "RepliesList": (15, []),
                            },
                            {
                                "Text": (12, (5, [])),
                                "VO_ResRef": (11, "v_k2"),
                                "Speaker": (10, "kreia"),
                                "RepliesList": (15, []),
                            },
                        ],
                    ),
                    "ReplyList": (15, []),
                },
            )

            git = make_gff(
                b"GIT ",
                {
                    "Creature List": (15, [{"TemplateResRef": (11, "p_kreia"), "XPosition": (8, 0.0), "YPosition": (8, 0.0), "ZPosition": (8, 0.0), "XOrientation": (8, 0.0), "YOrientation": (8, 1.0)}]),
                },
            )
            utc_k = make_gff(b"UTC ", {"Tag": (10, "kreia"), "FirstName": (12, (0, [])), "Conversation": (11, "003kreia")})
            utc_a = make_gff(b"UTC ", {"Tag": (10, "atton"), "FirstName": (12, (1, []))})

            (base / "modules" / "003ebo.mod").write_bytes(
                make_erf([("003kreia", F.RES_DLG, dlg1), ("003ebo", F.RES_GIT, git), ("p_kreia", F.RES_UTC, utc_k), ("p_atton", F.RES_UTC, utc_a)], b"MOD ")
            )
            (base / "modules" / "711kor.mod").write_bytes(make_erf([("tomb_kreia", F.RES_DLG, dlg2)], b"MOD "))

            vfs = F.GameVfs("tsl", base, None)
            rows_by_char, stats = N.extract_notes_for_game(vfs)
            idx_path = N.write_notes(out, rows_by_char, stats, ["tsl"])

            self.assertTrue((out / "notes" / "kreia.jsonl").is_file())
            self.assertTrue((out / "notes" / "atton.jsonl").is_file())
            idx = json.loads(idx_path.read_text("utf8"))
            self.assertEqual(idx["characters"][0]["character"], "kreia")
            self.assertEqual(idx["characters"][0]["unique_recordings_with_note"], 2)

            atton_rows = [json.loads(ln) for ln in (out / "notes" / "atton.jsonl").read_text("utf8").splitlines() if ln]
            self.assertEqual(len(atton_rows), 2)
            req_keys = {"game", "module", "dlg", "node", "voice", "speaker", "character", "text", "before", "note_id", "kind", "note", "flags"}
            for r in atton_rows:
                self.assertEqual(set(r.keys()), req_keys)
                self.assertEqual(r["before"], "Why did you come here?")
            self.assertEqual(atton_rows[0]["kind"], "staging")
            self.assertIn("overheard", atton_rows[1]["flags"])

            kreia_rows = [json.loads(ln) for ln in (out / "notes" / "kreia.jsonl").read_text("utf8").splitlines() if ln]
            copy_rows = [r for r in kreia_rows if "copy" in r["flags"]]
            vision_rows = [r for r in kreia_rows if "vision" in r["flags"]]
            self.assertGreaterEqual(len(copy_rows), 2)
            self.assertGreaterEqual(len(vision_rows), 1)

    def test_k1_comment_extraction(self):
        with tempfile.TemporaryDirectory() as td:
            td_p = Path(td)
            base = td_p / "base"
            out = td_p / "out"
            (base / "modules").mkdir(parents=True)
            (base / "streamwaves").mkdir(parents=True)
            (base / "dialog.tlk").write_bytes(make_tlk([("We should move.", "")]))
            (base / "streamwaves" / "carth_01.wav").write_bytes(make_pcm_wav(1.2))
            dlg = make_gff(
                b"DLG ",
                {
                    "StartingList": (15, [{"Index": (4, 0)}]),
                    "EntryList": (
                        15,
                        [
                            {
                                "Text": (12, (0, [])),
                                "VO_ResRef": (11, "carth_01"),
                                "Speaker": (10, "carth"),
                                "Comment": (10, "Said right after the attack on the Spire"),
                                "RepliesList": (15, []),
                            }
                        ],
                    ),
                    "ReplyList": (15, []),
                },
            )
            (base / "modules" / "end_m01aa.rim").write_bytes(make_erf([("end_carth", F.RES_DLG, dlg)], b"ERF "))
            vfs = F.GameVfs("k1", base, None)
            rows_by_char, stats = N.extract_notes_for_game(vfs)
            self.assertIn("carth", rows_by_char)
            self.assertEqual(rows_by_char["carth"][0]["note"], "Said right after the attack on the Spire")


class TestLiveTslTopCharacters(unittest.TestCase):
    @unittest.skipUnless(
        F.DEFAULT_TSL_BASE.exists() and F.DEFAULT_TSL_OVERLAY.exists(),
        "TSL + TSLRCM install not present",
    )
    def test_top_characters_match_master_prompt(self):
        vfs = F.GameVfs("tsl", F.DEFAULT_TSL_BASE, F.DEFAULT_TSL_OVERLAY)
        _, stats = N.extract_notes_for_game(vfs)
        ranked = sorted(
            stats.values(),
            key=lambda x: (-x["unique_recordings_with_note"], -x["notes_total"], x["character"]),
        )
        top16 = {c["character"] for c in ranked[:16]}
        expected_15 = {
            "kreia",
            "atton",
            "mira",
            "handmaiden",
            "visas",
            "disciple",
            "bao_dur",
            "g0_t0",
            "mandalore",
            "hk_47",
            "vrook",
            "atris",
            "zez_kai_ell",
            "sion",
            "kavar",
        }
        missing = expected_15 - top16
        self.assertEqual(missing, set(), f"Missing from top 16: {missing}")
        self.assertGreaterEqual(stats["kreia"]["unique_recordings_with_note"], 550)
        self.assertGreaterEqual(stats["atton"]["unique_recordings_with_note"], 350)


if __name__ == "__main__":
    unittest.main(verbosity=2)
