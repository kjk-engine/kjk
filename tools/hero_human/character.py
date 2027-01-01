"""Builds a finished character: `python character.py <character.json> [more files] <mod folder> [--no-model]`.

The character file names the gender, the face (`likeness.py` writes it), the parts and the skin recipe:
    {"gender": "female", "face": "bastila_face.npz", "look": {"eye": "eye_blue_grey_color", "brow": "brow_straight_dark",
     "lash": "lash_long_dark"}, "skin": {"tone": [1, 1, 1], "layers": {"lipstick": 0.5}},
     "models": {"head": "p_bastilah", "body": "p_bastilaba"}}
`sculpt` holds small changes by hand (`sculpt.py`), `brow_pull` says how much of the frown in the game's clips the face shows (0 to 1), and `brow_lift` how far the inner ends of the brows go up in a sad or worried face (1 is as far as on other faces).
`models` names the models of the game that the character replaces. Each character has textures of its own, whose names start
with the name of the character file, so that one mod can hold many characters.

A character that was saved in kjk Studio has `sliders` and `shapes` in place of `face`. `studio_head.py` builds its head.
"""
from __future__ import annotations

import argparse
import json
import os
import sys
from pathlib import Path

import numpy as np

import body_models
import common as c
import skin_layers
import stage


def face(spec: dict, folder: Path):
    """The character's face as identity numbers, and what the person's usual expression adds to the head's points."""
    from base_faces import symmetric

    d = np.load(folder / spec["face"])
    share, extra, eyes = float(spec.get("expression", 0.0)), 0.0, np.zeros((2, 3))
    if share:
        # A part of the picture's expression that the person always wears, such as lifted mouth corners.
        g = c.gnm()
        e = np.tensordot(d["expression"], g.expression, 1)
        extra = share * 0.5 * (e + e[g.mirror] * [-1, 1, 1])
    if spec.get("adjust"):
        # Small corrections by hand, with the names and the range of the face sliders.
        b, s = np.load(c.HERO / f"base_{spec['gender']}.npz"), np.load(c.HERO / f"face_sliders_{spec['gender']}.npz")
        at = {str(n): k for k, n in enumerate(s["names"])}
        for name, x in spec["adjust"].items():
            k = at[f"face:{name}:{'pos' if x > 0 else 'neg'}"]
            extra = extra + abs(x) * s["moves"][k].astype(np.float64) @ b["turn"] / float(b["scale"])
            eyes = eyes + abs(x) * s["eyes"][k]
    z = symmetric(d["identity"])
    if spec.get("sculpt"):
        import sculpt

        g, b = c.gnm(), np.load(c.HERO / f"base_{spec['gender']}.npz")
        more, eye_moves = sculpt.moves(spec["sculpt"], g.shape(z) + extra, g.joint_places(z)[2:4])
        extra, eyes = extra + more, eyes + float(b["scale"]) * eye_moves @ b["turn"].T
    return z, extra, eyes


def points(spec: dict, folder: Path) -> np.ndarray:
    """The points of the character's face in the space of the head model, in metres."""
    z, extra, _ = face(spec, folder)
    return c.gnm().shape(z) + extra


def head(spec: dict, folder: Path):
    import build_head

    if "face" not in spec:
        import studio_head

        return studio_head.head(spec)
    z, extra, eyes = face(spec, folder)
    b, g = np.load(c.HERO / f"base_{spec['gender']}.npz"), c.gnm()
    put = lambda p: float(b["scale"]) * p @ b["turn"].T + b["move"]  # noqa: E731
    joints = put(g.joint_places(z))
    joints[2:4] += eyes
    h = build_head.Head(spec["gender"], identity=z, placed=put(g.shape(z) + extra), joints=joints)
    h.brow_pull = float(spec.get("brow_pull", 1.0))
    h.brow_lift = float(spec.get("brow_lift", 1.0))
    return h


def body_tone(gender: str, own: Path | None, tone) -> list[float]:
    """What the stored colour of the painted body is multiplied by, so that it has the skin colour of the face."""
    k = np.asarray(tone, np.float64)
    if own and (own / "notes.json").is_file():
        neck = json.loads((own / "notes.json").read_text(encoding="utf8")).get("neck_rgb")
        if neck:
            sys.path.insert(0, str(Path(__file__).with_name("textures")))
            from skin_surface import neck_colour

            k = k * np.asarray(neck) / neck_colour(gender, c.body(gender)).mean(0)
    return [round(float(x), 4) for x in k * stage.SKIN["skin_tone"]]


def build(path: Path, mod: Path, body_mod: Path, models=True) -> None:
    spec = json.loads(path.read_text(encoding="utf8"))
    gender, name = spec["gender"], path.stem
    if len(name) > 10:
        raise SystemExit(f"{name} is too long. The names of the game's files have 16 letters at most.")
    stem = spec.get("models", {}).get("head", {"female": "p_bastilah", "male": "p_carthh"}[gender])
    body = spec.get("models", {}).get("body", stage.BODY[gender])
    out = mod / "override"
    out.mkdir(parents=True, exist_ok=True)
    # The pictures of the body that every character of a gender shares.
    for f in (body_mod / "override").glob("*.tpc"):
        shared = f.stem.startswith(f"{c.PREFIX[gender]}_undw")
        if shared or f.stem == f"{stage.BODY[gender]}01_n":
            t = out / (f.name if shared else f"{body}01_n.tpc")
            stage.repack(f, t)
    look = dict(spec.get("look", {}))
    base = c.HERO / "textures" / c.PREFIX[gender]
    own = c.HERO / "textures" / "chars" / name
    own = own if (own / "face_color.png").is_file() else None
    recipe = spec.get("skin", {})
    skin = c.HERO / "textures" / "finished" / name
    skin.mkdir(parents=True, exist_ok=True)
    scalp = c.HERO / "hair" / look["hair"] / "scalp_hair.png" if look.get("hair") else None
    masks = {"scalp_hair": scalp} if scalp else {}
    if look.get("beard"):
        masks["stubble"] = c.HERO / "beards" / look["beard"] / "skin_hair.png"
    face_of = own or base
    used = [*sorted(face_of.glob("*.png")), *sorted((face_of / "layers").glob("*.png")), *masks.values(), *c.code("skin_layers")]
    c.once((name, str(skin), json.dumps(recipe), *used), lambda: [skin / f"face_{n}.png" for n in ("color", "rough", "normal")],
           lambda: skin_layers.save(skin, skin_layers.compose(face_of, recipe, masks=masks)))
    for n in ("cavity", "thin", "open"):
        t = skin / f"face_{n}.png"
        t.unlink(missing_ok=True)
        source = (own or base) / f"face_{n}.png"
        t.hardlink_to(source if source.is_file() else base / f"face_{n}.png")
    look["face"] = skin
    if "skin_tone" not in look.get("body_keys", {}):
        mine = np.asarray(look.get("skin_keys", {}).get("skin_tone", stage.SKIN["skin_tone"])) / stage.SKIN["skin_tone"]
        look["body_keys"] = {**look.get("body_keys", {}), "skin_tone": [round(float(x), 4) for x in mine * body_tone(gender, own, recipe.get("tone", (1, 1, 1)))]}
    stage.textures(gender, name, out, look, body)
    if models:
        import build_head

        body_models.finish(body_mod, mod, stage.BODY[gender], body)
        hair = c.HERO / "hair" / look["hair"] if look.get("hair") else None
        beard = c.HERO / "beards" / look["beard"] if look.get("beard") else None
        print(name, build_head.build(gender, mod, head(spec, path.parent), stem=stem, texture=name, hair=hair, beard=beard)["parts"], flush=True)


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("characters", type=Path, nargs="+")
    p.add_argument("mod", type=Path)
    p.add_argument("--body", type=Path, default=stage.BODIES, help="the mod with the bodies")
    p.add_argument("--no-model", action="store_true")
    a = p.parse_args()
    mod = a.mod.resolve()
    if mod == stage.LIVE.resolve():
        raise SystemExit("The live mod is not a stage.")
    for x in a.characters:
        build(x, mod, a.body.resolve(), not a.no_model)


if __name__ == "__main__":
    main()
