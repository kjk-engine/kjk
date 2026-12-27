"""Makes the mod folder of the living areas from its sources.

    python3 tools/living/make_mod.py OUT --clips FOLDER

OUT gets a copy of `data/mods/nar-shaddaa-life` (with the models and textures
that `tools/living/props/build.py` has put there), one creature template for
each body of `tools/living/bodies.toml`, the conversations of
`tools/living/talks` and `tools/living/remarks.toml` (`talk.py`), every area as its file in `tools/living/areas`
(or each `--layout`) lays it out (`lay_out.py`), and the clips that
`tools/life_clips/build.py` has made, in one file. `pack-clips` has to be built
first: `cargo build --release -p living --bin pack-clips`.
"""
import argparse
import glob
import os
import shutil
import subprocess
import tomllib
from functools import partial

import gff
from lay_out import lay_out
from talk import remarks, remarks_of, talks

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
SOURCE = os.path.join(ROOT, "data", "mods", "nar-shaddaa-life")
TALKS = os.path.join(HERE, "talks")
# The conversation that has the residents' remarks.
REMARKS = "kjkl_remarks"
# Clips that are also played on the upper body of somebody who walks on.
WALKING = ["brushed_l", "brushed_r"]
NEUTRAL, SCOUT, HUMANOID, BODY = 5, 1, 6, 2


def template(body):
    """The UTC of one body: no scripts, no conversation, nothing to loot."""
    points = body.get("points", 14)
    worn = [[BODY, f"g_a_clothes0{body['clothes']}"]] if "clothes" in body else []
    worn = [(slot, [("EquippedRes", "resref", item), ("Dropable", "byte", 0)])
            for slot, item in worn + body.get("wears", [])]
    abilities = [(name, "byte", 10) for name in ("Str", "Dex", "Con", "Int", "Wis", "Cha")]
    return gff.write("UTC ", [
        ("TemplateResRef", "resref", body["template"]),
        ("Tag", "string", body["template"]),
        ("Race", "byte", HUMANOID),
        ("SubraceIndex", "byte", 0),
        ("FirstName", "text", body["name"]),
        ("LastName", "text", ""),
        ("Appearance_Type", "word", body["look"]),
        ("Gender", "byte", 1 if body.get("female") else 0),
        ("Conversation", "resref", ""),
        ("FactionID", "word", NEUTRAL),
        ("SoundSetFile", "word", body["voice"]),
        ("Plot", "byte", 0),
        ("Interruptable", "byte", 1),
        ("NotReorienting", "byte", 0),
        ("BodyBag", "byte", 0),
        ("BodyVariation", "byte", 1),
        ("TextureVar", "byte", 1),
        ("MultiplierSet", "byte", 3),
        *abilities,
        ("WalkRate", "int", body.get("walk", 3)),
        ("NaturalAC", "byte", 0),
        ("HitPoints", "short", points),
        ("CurrentHitPoints", "short", points),
        ("MaxHitPoints", "short", points),
        ("ChallengeRating", "float", 1.0),
        ("PerceptionRange", "byte", 11),
        ("ClassList", "list", [(2, [("Class", "int", SCOUT), ("ClassLevel", "short", 1)])]),
        ("Equip_ItemList", "list", worn),
    ])


def read(name):
    with open(os.path.join(HERE, name), "rb") as file:
        return tomllib.load(file)


def main():
    args = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    args.add_argument("out")
    args.add_argument("--clips", required=True)
    args.add_argument("--props", help="a folder with models and textures to use instead of the mod's own")
    args.add_argument("--light", default="", help="a bake's folder `b`, whose pictures light the things, or `new` for the mod that such a bake is made from")
    args.add_argument("--layout", action="append", help="an area's file, in place of all in tools/living/areas")
    args.add_argument("--pack", default=os.path.join(ROOT, "target", "release", "pack-clips"))
    args = args.parse_args()
    if os.path.exists(args.out) and not os.path.exists(os.path.join(args.out, "mod.toml")):
        raise SystemExit(f"{args.out} is there and is not a mod")
    shutil.rmtree(args.out, ignore_errors=True)
    shutil.copytree(SOURCE, args.out)
    for kind in ("shared", "override", "surface") if args.props else ():
        shutil.copytree(os.path.join(args.props, kind), os.path.join(args.out, kind), dirs_exist_ok=True)
    for picture in glob.glob(os.path.join(args.light, "*_life_*")) if args.light not in ("", "new") else ():
        os.makedirs(os.path.join(args.out, "rooms", "light"), exist_ok=True)
        shutil.copy(picture, os.path.join(args.out, "rooms", "light"))
    bodies, tongues, lines = read("bodies.toml")["body"], read("voices.toml"), read("remarks.toml")["line"]
    folder = os.path.join(args.out, "override")
    os.makedirs(folder, exist_ok=True)
    for body in bodies:
        with open(os.path.join(folder, body["template"] + ".utc"), "wb") as file:
            file.write(template(body))
    spoken = [talks(os.path.join(TALKS, source)) for source in sorted(os.listdir(TALKS))]
    for talk in [*spoken, {REMARKS: remarks(lines)}]:
        for name, written in talk.items():
            with open(os.path.join(folder, name + ".dlg"), "wb") as file:
                file.write(written)

    def speech(tongue, temper):
        return tongues[tongue], remarks_of(lines, tongue, tongues[tongue], temper)

    voices = {body["template"]: partial(speech, body["tongue"]) for body in bodies}
    areas = args.layout or sorted(glob.glob(os.path.join(HERE, "areas", "*.toml")))
    places = sum(len(lay_out(area, args.out, voices, REMARKS, args.light == "new")) for area in areas)
    subprocess.run([args.pack, args.clips, os.path.join(args.out, "living", "clips.bin"), *WALKING], check=True)
    print(f"{args.out}: {len(bodies)} bodies, {len(areas)} areas, {places} places")


if __name__ == "__main__":
    main()
