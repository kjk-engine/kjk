#!/usr/bin/env python3
"""Persistent warm Blender MPFB2 worker for `kjk-studio` live MakeHuman sliders.

Protocol: newline-delimited JSON on stdin/stdout.
  - Duplicates real OS fd 1 before redirecting fd 1 -> fd 2 so ALL Blender / MPFB2
    stdout noise goes strictly to stderr while the JSON protocol channel stays clean.
  - Ready message: {"ready": true}
  - Requests:
      {"cmd": "quit"}
      {"cmd": "build", "spec": {...}, "mod_dir": "...", "bake_lods": false}
  - Responses:
      {"ok": true, "prefix": "...", "elapsed_ms": ..., "dirty_files": [...], "baked_lods": ...}
      {"ok": false, "error": "..."}
"""

from __future__ import annotations

import hashlib
import json
import os
import shutil
import sys
import time
import traceback
from pathlib import Path
from typing import Any

# Isolate OS stdout fd 1 strictly for newline-delimited JSON protocol messages.
_PROTO_FD = os.dup(1)
os.dup2(2, 1)
_PROTO_OUT = os.fdopen(_PROTO_FD, "w", encoding="utf-8", buffering=1)
sys.stdout = sys.stderr

SCRIPT_DIR = Path(__file__).resolve().parent
if str(SCRIPT_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPT_DIR))

import build_mpfb_mannequin_mod as M  # noqa: E402


def _send(obj: dict[str, Any]) -> None:
    _PROTO_OUT.write(json.dumps(obj, separators=(",", ":")) + "\n")
    _PROTO_OUT.flush()


def _hash_obj(obj: Any) -> str:
    raw = json.dumps(obj, sort_keys=True, separators=(",", ":")).encode("utf-8")
    return hashlib.sha256(raw).hexdigest()


def _group_hashes(spec: dict[str, Any]) -> dict[str, str]:
    app = spec.get("appearance", {})
    is_female = bool(spec["is_female"])
    return {
        "skin": _hash_obj(
            {
                "skin": app.get("skin", spec["skin"]),
                "is_female": is_female,
                "skin_warmth": app.get("skin_warmth"),
                "skin_sss": app.get("skin_sss"),
                "skin_oil_strength": app.get("skin_oil_strength"),
                "skin_micro_strength": app.get("skin_micro_strength"),
                "skin_tint": app.get("skin_tint"),
                "skin_roughness": app.get("skin_roughness"),
            }
        ),
        "eye": _hash_obj(
            app.get("eye_color", ("brown", "hazel", "green", "blue") if is_female else ("blue", "grey", "brown"))
        ),
        "hair": _hash_obj(app.get("hair", spec["hair"])),
        "lash": _hash_obj({"lash": app.get("eyelashes", spec["eyelashes"]), "is_female": is_female}),
        "brow": _hash_obj({"brow": app.get("eyebrows", spec["eyebrows"]), "is_female": is_female}),
        "teeth": _hash_obj("teeth_tongue_v1"),
        "underwear": _hash_obj(
            {
                "style": str(app.get("underwear", "athletic")).strip().lower(),
                "color": str(app.get("underwear_color", "charcoal")).strip().lower(),
            }
        ),
    }


def _expected_group_files(spec: dict[str, Any]) -> dict[str, list[str]]:
    prefix = spec["prefix"]
    slot = spec["body_tex_slot"]
    app = spec.get("appearance", {})
    undw_style = str(app.get("underwear", "athletic")).strip().lower()
    undw_enabled = undw_style not in ("none", "off", "naked", "")
    return {
        "skin": [f"{prefix}_skin.tpc", f"{slot}.tpc"],
        "eye": [f"{prefix}_eye.tpc"],
        "hair": [f"{prefix}_hair.tpc"],
        "lash": [f"{prefix}_lash.tpc"],
        "brow": [f"{prefix}_brow.tpc"],
        "teeth": [f"{prefix}_tth.tpc", f"{prefix}_tng.tpc"],
        "underwear": (
            [f"{prefix}_undw.tpc", f"{prefix}_undw_n.tpc", f"{prefix}_undw_rm.tpc"]
            + [f"{prefix}_undw_{c}.tpc" for c in M.UNDERWEAR_PALETTES]
        ) if undw_enabled else [],
    }


def _default_spec_for(incoming: dict[str, Any]) -> dict[str, Any]:
    defaults = M.get_default_specs()
    pref = incoming.get("prefix")
    hstem = incoming.get("head_stem")
    for s in defaults:
        if (pref and s["prefix"] == pref) or (hstem and s["head_stem"] == hstem):
            return s
    is_fem = incoming.get("is_female")
    if is_fem is None:
        is_fem = float(incoming.get("macro", {}).get("gender", 0.0)) < 0.5
    return defaults[0] if is_fem else defaults[1]


def main() -> int:
    M.WORK_DIR.mkdir(parents=True, exist_ok=True)
    M.init_mpfb()

    ref_cache: dict[str, tuple] = {}
    tex_hashes: dict[tuple[str, str], dict[str, str]] = {}

    _send({"ready": True})

    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            req = json.loads(line)
        except Exception as exc:
            _send({"ok": False, "error": f"invalid JSON: {exc}"})
            continue

        cmd = str(req.get("cmd", "")).strip().lower()
        if cmd == "quit":
            _send({"ok": True, "bye": True})
            return 0
        if cmd != "build":
            _send({"ok": False, "error": f"unknown cmd: {cmd!r}"})
            continue

        t0 = time.perf_counter()
        stage_dir: Path | None = None
        try:
            incoming = req.get("spec")
            if not isinstance(incoming, dict):
                raise ValueError("build requires object 'spec'")
            mod_dir_str = req.get("mod_dir")
            if not mod_dir_str:
                raise ValueError("build requires 'mod_dir'")
            bake_lods = bool(req.get("bake_lods", False))

            mod_dir = Path(mod_dir_str).resolve()
            override_dir = mod_dir / "override"
            models_dir = mod_dir / "models"
            override_dir.mkdir(parents=True, exist_ok=True)
            models_dir.mkdir(parents=True, exist_ok=True)

            base = _default_spec_for(incoming)
            merged = M._merge_character_spec(base, incoming)
            prefix = merged["prefix"]
            head_stem = merged["head_stem"]
            body_stem = merged["body_stem"]

            # Determine which texture groups actually need recompiling
            new_hashes = _group_hashes(merged)
            prev_hashes = tex_hashes.get((str(mod_dir), prefix), {})
            expected = _expected_group_files(merged)
            dirty_textures: set[str] = set()
            for grp, hval in new_hashes.items():
                files_present = all((override_dir / fn).is_file() for fn in expected[grp])
                if prev_hashes.get(grp) != hval or not files_present:
                    dirty_textures.add(grp)

            cwork = M.WORK_DIR / prefix
            already_unpacked = all(
                (cwork / f"{st}.mdl").is_file() and (cwork / f"unp_{st}" / f"{st}.glb").is_file()
                for st in (head_stem, body_stem)
            )

            # Atomic staging inside mod_dir so Studio never observes half-written MDLs/TPCs
            stage_dir = mod_dir / f".mpfb_stage_{prefix}"
            if stage_dir.exists():
                shutil.rmtree(stage_dir, ignore_errors=True)
            stage_override = stage_dir / "override"
            stage_override.mkdir(parents=True, exist_ok=True)

            summary = M.build_mannequin(
                merged,
                stage_override,
                models_dir,
                skip_extract=already_unpacked,
                dirty_textures=dirty_textures,
                generate_lods=bake_lods,
                ref_cache=ref_cache,
                bake_morph_bank=bake_lods,
                morph_dir=stage_dir / "mpfb_morphs",
            )

            moved_paths: list[str] = []
            for p in sorted(stage_override.iterdir()):
                if not p.is_file():
                    continue
                dst = override_dir / p.name
                os.replace(str(p), str(dst))
                moved_paths.append(str(dst))

            stage_morphs = stage_dir / "mpfb_morphs"
            if stage_morphs.is_dir():
                dst_morphs = mod_dir / "mpfb_morphs"
                dst_morphs.mkdir(parents=True, exist_ok=True)
                for p in sorted(stage_morphs.iterdir()):
                    if p.is_file():
                        os.replace(str(p), str(dst_morphs / p.name))

            tex_hashes[(str(mod_dir), prefix)] = new_hashes
            elapsed_ms = (time.perf_counter() - t0) * 1000.0
            _send(
                {
                    "ok": True,
                    "prefix": prefix,
                    "elapsed_ms": round(elapsed_ms, 1),
                    "dirty_textures": sorted(dirty_textures),
                    "dirty_files": moved_paths,
                    "baked_lods": bake_lods,
                    "body_tris": summary["body_tris"],
                    "head_tris": summary["head_tris"],
                }
            )
        except Exception as exc:
            traceback.print_exc(file=sys.stderr)
            _send({"ok": False, "error": str(exc)})
        finally:
            if stage_dir is not None and stage_dir.exists():
                shutil.rmtree(stage_dir, ignore_errors=True)

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
