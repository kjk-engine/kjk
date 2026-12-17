"""Step 0.3: import each model with KotorBlender and export it again with no change.

Run through run_blender.py:
    python run_blender.py roundtrip.py -- --out <folder> model.mdl [more.mdl ...]

Each model's MDX file must sit beside its MDL file. The exports go to the
output folder under the same names, and `roundtrip.json` there records what
KotorBlender reported for each model.
"""

from __future__ import annotations

import json
import os
import sys
import time
from pathlib import Path

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import bpy  # noqa: E402

import kb_common  # noqa: E402


class Reports:
    def __init__(self):
        self.lines: list[str] = []


def main() -> None:
    args = kb_common.script_args()
    out = Path(args[args.index("--out") + 1])
    models = [a for i, a in enumerate(args) if a != "--out" and (i == 0 or args[i - 1] != "--out")]
    out.mkdir(parents=True, exist_ok=True)
    version = kb_common.enable_kotorblender()
    results = {"kotorblender": version, "blender": bpy.app.version_string, "models": {}}
    for model in models:
        source = Path(model).resolve()
        target = out / source.name
        kb_common.empty_scene()
        started = time.time()
        entry = {"source": str(source), "export": str(target)}
        try:
            result = bpy.ops.kb.mdlimport(filepath=str(source))
            entry["import"] = sorted(result)
            entry["objects"] = len(bpy.data.objects)
            entry["actions"] = len(bpy.data.actions)
            for obj in bpy.context.selected_objects:
                obj.select_set(False)
            result = bpy.ops.kb.mdlexport(filepath=str(target))
            entry["export_result"] = sorted(result)
            entry["written"] = target.exists() and target.with_suffix(".mdx").exists()
        except Exception as error:  # noqa: BLE001 - every failure is recorded
            entry["error"] = repr(error)
        entry["seconds"] = round(time.time() - started, 2)
        results["models"][source.name] = entry
        print(f"[roundtrip] {source.name}: {entry}")
    (out / "roundtrip.json").write_text(json.dumps(results, indent=2), encoding="utf-8")


main()
