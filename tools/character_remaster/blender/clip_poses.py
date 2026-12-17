"""Write the poses of a model's animation clips as JSON, for the checks of step H3.

KOTOR's clips turn a node with absolute orientation keys and move it with
position keys that are offsets from the node's place at rest. KotorBlender
imports a position key as the rest place plus the offset, so the script
subtracts the node's rest place again. kjk reads the keys the same way.

The output holds, for each clip, its length in frames and, for every frame,
the orientation (w, x, y, z) and the position offset (x, y, z, in metres) of
each node that the clip keys. Frames run at 30 per second, as KotorBlender
lays them out.

Run through run_blender.py:
    python run_blender.py clip_poses.py -- --model s_female03.mdl --clips pause1,tlknorm,talk,dead \
        --nodes eyeLlid,eyeRlid,f_jaw_g --out clip-poses.json
"""

from __future__ import annotations

import argparse
import json
import os
import sys
from pathlib import Path

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import bpy  # noqa: E402

import kb_common  # noqa: E402

REST_OFFSET = 5


def fcurves(obj: bpy.types.Object) -> list:
    action = obj.animation_data.action if obj.animation_data else None
    if action is None:
        return []
    try:
        return list(action.fcurves)
    except AttributeError:
        found = []
        for layer in action.layers:
            for strip in layer.strips:
                for bag in strip.channelbags:
                    found += list(bag.fcurves)
        return found


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--model", required=True)
    parser.add_argument("--clips", required=True, help="clip names, comma separated")
    parser.add_argument("--nodes", default="", help="node names, comma separated; all keyed nodes when empty")
    parser.add_argument("--out", required=True)
    args = parser.parse_args(kb_common.script_args())
    kb_common.enable_kotorblender()
    kb_common.empty_scene()
    bpy.ops.kb.mdlimport(filepath=str(Path(args.model).resolve()))
    root = next(o for o in bpy.data.objects if o.parent is None and o.kb.anim_list)
    ranges = {a.name.lower(): (int(a.frame_start), int(a.frame_end)) for a in root.kb.anim_list}
    wanted = {n.lower() for n in args.nodes.split(",") if n}
    out: dict = {"model": str(Path(args.model).resolve()), "frames_per_second": 30, "clips": {}}
    for clip in args.clips.split(","):
        start, end = ranges[clip.lower()]
        nodes = {}
        for obj in bpy.data.objects:
            if wanted and obj.name.lower() not in wanted:
                continue
            curves = {(c.data_path, c.array_index): c for c in fcurves(obj)}
            keyed = [c for c in curves.values() if any(start <= k.co[0] <= end for k in c.keyframe_points)]
            if not keyed:
                continue
            # KotorBlender keys the rest pose 5 frames before each clip.
            rest = [curves[("location", i)].evaluate(start - REST_OFFSET) if ("location", i) in curves
                    else obj.location[i] for i in range(3)]
            frames = []
            for frame in range(start, end + 1):
                rotation = [curves[("rotation_quaternion", i)].evaluate(frame) if ("rotation_quaternion", i) in curves
                            else obj.rotation_quaternion[i] for i in range(4)]
                offset = [curves[("location", i)].evaluate(frame) - rest[i] if ("location", i) in curves else 0.0
                          for i in range(3)]
                frames.append({"rotation": [round(v, 6) for v in rotation], "offset": [round(v, 6) for v in offset]})
            nodes[obj.name] = frames
        out["clips"][clip] = {"frames": end - start + 1, "nodes": nodes}
        print(f"[clip_poses] {clip}: {end - start + 1} frames, {len(nodes)} nodes")
    Path(args.out).write_text(json.dumps(out), encoding="utf-8")


if __name__ == "__main__":
    main()
