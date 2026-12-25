"""Builds the clips in Blender: writes each as JSON for the game, draws a
sheet of pictures, and can save the scene.

    blender -b -P build.py -- --rig mannequin.gltf --out clips [--sheets DIR]
        [--only lean_back,sit] [--books leaning] [--views 0,90] [--frames 12]
"""
import argparse
import importlib
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

BOOKS = ("leaning", "sitting", "working", "weather", "idle", "together", "reactions", "trades", "moving", "asides", "care", "meals", "counters", "stances")


def clips(only, books=BOOKS):
    """Every clip of the `books`, in order; `only` keeps the names that begin
    with one of its words."""
    for book in books:
        if not os.path.exists(os.path.join(HERE, f"clips_{book}.py")):
            continue
        module = importlib.import_module("clips_" + book)
        for make in module.CLIPS:
            for clip in make():
                usual = getattr(module, "BLEND", clip.blend)
                clip.blend = getattr(module, "BLENDS", {}).get(clip.name, usual)
                if not only or any(clip.name.startswith(word) for word in only):
                    yield clip


def write(path, value):
    """Writes `value` as JSON in one step: a reader never sees half a file."""
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path + ".new", "w") as f:
        json.dump(value, f, separators=(",", ":"))
    os.replace(path + ".new", path)


def main(argv):
    args = argparse.ArgumentParser()
    args.add_argument("--rig")
    args.add_argument("--out")
    args.add_argument("--sheets")
    args.add_argument("--only", default="")
    args.add_argument("--books", default=",".join(BOOKS))
    args.add_argument("--views", default="0,60,90")
    args.add_argument("--frames", type=int, default=12)
    args = args.parse_args(argv)
    only = [w for w in args.only.split(",") if w]
    stage = None
    if args.sheets:
        import stage as stages
        stage = stages.Stage(args.rig)
    for clip in clips(only, args.books.split(",")):
        body = clip.pose()
        clip.curls = {s: clip.value("curl" + s)[:, 0] for s in "LR"}
        clip.indexes = {s: clip.value("index" + s)[:, 0] for s in "LR"}
        clip.heels = {s: clip.heel(s) for s in "LR"}
        short = {k: (round(float(v.max()), 3), round(float(clip.t[v.argmax()]), 1))
                 for k, v in body.short.items() if v.max() > 0.004}
        print("CLIP", clip.name, clip.length, "out of reach (metres, at)" if short else "", short or "")
        if args.out:
            write(os.path.join(args.out, clip.name + ".json"), clip.export())
            write(os.path.join(args.out, "props", clip.name + ".json"),
                  {"props": clip.props, "holds": clip.holds, "middle": clip.middle, "far": clip.far})
        if stage:
            stage.clear()
            for prop in clip.props:
                stage.box(*prop)
            stage.carry(clip.holds)
            n = args.frames
            times = [clip.length * k / (n if clip.loop else n - 1) for k in range(n)]
            stages.sheet(stage, clip, os.path.join(args.sheets, clip.name), times,
                         [float(v) for v in args.views.split(",")], clip.middle, clip.far)


if __name__ == "__main__":
    main(sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else sys.argv[1:])
