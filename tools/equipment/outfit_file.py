"""Reads an outfit file. `parts.py` describes the fields."""
from __future__ import annotations

import json
from pathlib import Path

FOLDER = Path(__file__).resolve().parent / "outfits"
LOOK = "looks", "label", "shared", "only_colours"          # These fields change only the paint and the texts, and not the form.


def over(b: dict, o: dict) -> dict:
    """The outfit `b` with the changes of the file `o`, which only holds what differs."""
    o = dict(o)
    change = {p["name"]: p for p in o.pop("parts", [])}
    names = [p["name"] for p in b["parts"]]
    kept = [p for p in b["parts"] if p["name"] not in o.get("without", [])]
    # A part with a new outline forgets the line of the older part, and the other way round.
    shape = lambda p, q: {k: v for k, v in p.items() if not (k in ("outline", "line") and ("outline" in q or "line" in q))}  # noqa: E731
    b = {**b, "parts": [{**shape(p, change.get(p["name"], {})), **change.get(p["name"], {})} for p in kept] + [p for n, p in change.items() if n not in names]}
    return {**b, **o}


def read(path: Path) -> dict:
    o = json.loads(path.read_text(encoding="utf-8"))
    like = o.pop("like", None)
    if not like:
        return o
    # The first name is read with everything that it is like itself. The other files only add their own lines to it.
    first, *more = [like] if isinstance(like, str) else like
    b = read(path.with_name(first + ".json"))
    for name in more:
        b = over(b, {k: v for k, v in json.loads(path.with_name(name + ".json").read_text(encoding="utf-8")).items() if k != "like"})
    return over(b, o)


def used_less(first: dict, name: str) -> dict:
    """The field `use_in` of the first look names looks that are worn less or more than the first one, such as {"k1_02": {"hem": 0.1}}.
    `fine_in` does the same for the numbers of `fine`, such as {"k1_03": {"fine_coarse_mm": 3}} for a look with thicker threads."""
    return {k: {**first.get(k, {}), **first[k + "_in"][name]} for k in ("use", "fine") if first.get(k + "_in", {}).get(name)}


def others(path: Path, first: dict, plain: list | str = ()) -> list:
    """The looks that `looks.py` has found for this outfit. They take everything that they do not name from the first look.

    `plain` names the looks that only have other colours, or is "all". They need no painter and take the painted wear of the first look."""
    file = path.parent / "looks" / path.name
    out = []
    for x in json.loads(file.read_text(encoding="utf-8")) if file.is_file() else []:
        all_of = first.get("details", [])
        if x["of"] != first["name"] or x["details"] != len(all_of):
            raise SystemExit(f"The details of {path.stem} changed. Run `looks.py {path.stem}` again.")
        # The stains of the first look are its own. Whoever paints this look also paints its stains.
        clean = {k: {**m, "stained": 0} if m.get("stained") else m for k, m in first["materials"].items()}
        out.append({**first, "materials": clean, **{k: v for k, v in x.items() if k not in ("of", "keep")}, "details": [all_of[k] for k in x["keep"]], **used_less(first, x["name"]), "auto": not (plain == "all" or x["name"] in plain)})
    return out


def load(name: str, more: bool = False) -> dict:
    """An outfit with the looks that somebody has written. With `more` it also gets the looks that `looks.py` has found."""
    path = Path(name)
    if not path.suffix:
        path = FOLDER / f"{name}.json"
    o = read(path)
    every = o.pop("shared", {})
    if every:
        # Parts that several designs have in common bring their materials and details into each look.
        o["looks"] = [{**x, "materials": {**every.get("materials", {}), **x.get("materials", {})}, "details": every.get("details", []) + x.get("details", [])} for x in o.get("looks", [])]
    if more and o.get("looks"):
        o["looks"] = o["looks"] + others(path, o["looks"][0], o.get("only_colours", ()))
    return o


def ready(name: str) -> dict:
    """The outfit with all looks that can go into the game. A look from `looks.py` is ready when somebody has painted it (`overpaint.py`)."""
    from common import BUILD

    o = load(name, more=True)
    return {**o, "looks": [x for x in o["looks"] if not x.get("auto") or (BUILD / name / f"detail_{x['name']}.npz").is_file()]}


def form(name: str) -> dict:
    """The fields that decide about the form, without the paint."""
    return {k: v for k, v in load(name).items() if k not in LOOK}
