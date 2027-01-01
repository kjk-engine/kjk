"""Puts clothes, armour and equipment on the hero bodies. The README explains the steps.

  python fit.py list
  python fit.py new <name> <file> <female|male>       write a first outfit file for a garment
  python fit.py fit <outfit> ...                      fit and check
  python fit.py check <outfit> ...                    check again without a new fit
  python fit.py hide <outfit> ...                     look for the covered skin again, after a change of "show" or "hide"
  python fit.py hair <hat> <hair style> ...           press hair styles below a hat
  python fit.py preview <mod folder> <hat> <style> ... write head models that wear the hat, for pictures in Studio
  python fit.py picture <outfit>[,<outfit>] <out.png> clay pictures, see --bodies, --poses, --yaws, --span and --objects
  python fit.py export <mod folder> <outfit> ...      write the models, textures and slider banks of a mod
  python fit.py slots [<mod folder>]                  check the places for equipment, and write their table

An outfit is a name from the folder `outfits` or the path of a .json file.
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path

import core as c
import outfit


def is_hat(name: str) -> bool:
    return outfit.load(name)["slot"] == "head"


def show_list(a) -> None:
    for p in sorted(outfit.FOLDER.glob("*.json")):
        try:
            o = outfit.load(p.stem)
        except SystemExit as unfinished:
            c.say(f"{p.stem:22s} is not ready. {unfinished}")
            continue
        state = "fitted" if (c.OUTFITS / o["name"]).is_dir() else "not fitted yet"
        c.say(f"{o['name']:22s} {o['label']:32s} {o['gender']:7s} {o['layer']:7s} {o['slot']:11s} {o['licence']:6s} {state}")


def new(a) -> None:
    from read_files import author, licence, read

    out = outfit.FOLDER / f"{a.name}.json"
    if out.exists():
        raise SystemExit(f"{out} is there already.")
    src = Path(a.file).resolve()
    if src.suffix.lower() == ".mhclo":
        import source_body

        g = source_body.from_makehuman(src).garment
    else:
        g = read(src)
    found = licence(src) or "WRITE THE LICENCE HERE"
    inside = c.WORK in src.parents
    o = {"name": a.name, "label": a.name.replace("_", " ").capitalize(), "gender": a.gender, "layer": "middle", "slot": "whole body",
         "source": src.relative_to(c.WORK).as_posix() if inside else str(src), "author": author(src) or "WRITE THE AUTHOR HERE", "licence": found,
         "tints": [m.name for m in g.materials], "chest_fit": "supported" if a.gender == "female" else "natural"}
    out.write_text(json.dumps(o, indent=2) + "\n", encoding="utf-8")
    c.say(f"{out}\n  {len(g.v)} points, {len(g.f)} triangles, materials: {', '.join(m.name for m in g.materials)}")
    if g.meshes:
        c.say(f"  meshes: {', '.join(g.meshes)}. If one of them is the body the garment was made on, add \"body_meshes\": [\"its name\"].")
    c.say("  Now set the label, layer, slot, author and licence in this file, and look at the chest fit.")


def fit(a) -> None:
    for n in a.outfits:
        if is_hat(n):
            import headwear

            headwear.fit(n)
        else:
            outfit.fit(n)
        if not a.no_check:
            check_one(n, a.count)


def hide(a) -> None:
    for n in a.outfits:
        outfit.hide(n)


def check(a) -> None:
    for n in a.outfits:
        check_one(n, a.count)


def check_one(name: str, count: int) -> None:
    if is_hat(name):
        import headwear

        r = headwear.fit(name)
        got = r.check(count)
        key = r.settings["name"]
    else:
        import proof

        r = outfit.Result(name)
        c.say(f"{r.name}: checks")
        got, key = proof.run(r, count), r.name
    (c.OUTFITS / key / "check.json").write_text(json.dumps(got, indent=1), encoding="utf-8")


def hair(a) -> None:
    import hair_under
    import headwear

    h = headwear.fit(a.hat)
    for s in a.styles:
        hair_under.check(h, hair_under.make(h, s))


def preview(a) -> None:
    """Studio cannot hang a hat on a head yet. These head models hold the hair and the hat as meshes of their own."""
    import export as ex
    import gear
    import hair_under
    import headwear

    h, mod = headwear.fit(a.hat), Path(a.mod).resolve()
    (mod / "models").mkdir(parents=True, exist_ok=True)
    for k, s in enumerate(a.styles):
        stem = f"p_h7{h.settings['gender'][0]}{k}"
        style = hair_under.target(h.settings["name"], s)
        if not style.is_dir():
            raise SystemExit(f"{s} was not fitted to this hat yet. Run: fit.py hair {a.hat} {s}")
        gear.head_with(h, mod, stem, style)
        ex.all_light(mod)
        c.say(f"  {s}: write \"character head {stem}\" in Studio to see it")


def picture(a) -> None:
    import look

    look.draw(a.outfits.split(","), Path(a.out), a.bodies.split(","), [int(x) for x in a.poses.split(",")], a.yaws, a.span, a.whole, a.objects)
    c.say(str(Path(a.out).resolve()))


def export(a) -> None:
    import export as ex

    mod, base = Path(a.mod).resolve(), Path(a.base).resolve()
    ex.base_folder(mod, base)
    hats = [n for n in a.outfits if is_hat(n)]
    worn = [outfit.Result(n) for n in a.outfits if n not in hats]
    for g in c.GENDERS:
        mine = [r for r in worn if r.gender == g]
        if mine:
            for name, text in ex.Dressed(g, mine, mod, base).write().items():
                if name != "pack":
                    c.say(f"  {name}: {text}")
            ex.pictures_bank(mod, g)
    for n in hats:
        import gear
        import headwear

        c.say(f"  {n}: {gear.hat(headwear.fit(n), mod)}")
    ex.all_light(mod)
    c.say(str(mod))


def slots(a) -> None:
    import slots as s

    for g in c.GENDERS:
        s.check(g)
        if a.mod:
            s.write(g, Path(a.mod).resolve() / "mpfb_gear" / f"slots_{g}.json")


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(required=True)

    def command(name, run, *more):
        q = sub.add_parser(name)
        q.set_defaults(run=run)
        for args, kw in more:
            q.add_argument(*args, **kw)

    many, count = (("outfits",), {"nargs": "+"}), (("--count",), {"type": int, "default": 200, "help": "random bodies in the check"})
    command("list", show_list)
    command("new", new, (("name",), {}), (("file",), {}), (("gender",), {"choices": c.GENDERS}))
    command("fit", fit, many, count, (("--no-check",), {"action": "store_true"}))
    command("check", check, many, count)
    command("hide", hide, many)
    command("hair", hair, (("hat",), {}), (("styles",), {"nargs": "+"}))
    command("preview", preview, (("mod",), {}), (("hat",), {}), (("styles",), {"nargs": "+"}))
    command("picture", picture, (("outfits",), {}), (("out",), {}), (("--bodies",), {"default": "base"}), (("--poses",), {"default": "-1"}),
            (("--yaws",), {"default": "0,180"}), (("--span",), {"default": "0,1.78", "help": "lowest and highest metre in the picture"}),
            (("--whole",), {"action": "store_true", "help": "draw the hidden skin too"}),
            (("--objects",), {"action": "store_true", "help": "hang a box on every equipment slot"}))
    command("export", export, (("mod",), {}), many, (("--base",), {"default": str(c.HERO / "stage"), "help": "the mod with the undressed characters"}))
    command("slots", slots, (("mod",), {"nargs": "?"}))
    a = p.parse_args()
    a.run(a)


if __name__ == "__main__":
    main()
