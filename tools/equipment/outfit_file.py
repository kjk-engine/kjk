"""Reads an outfit file. `parts.py` describes the fields."""
from __future__ import annotations

import json
from pathlib import Path

FOLDER = Path(__file__).resolve().parent / "outfits"
LOOK = "looks", "label"          # These fields change only the paint and the texts, and not the form.


def load(name: str) -> dict:
    path = Path(name)
    if not path.suffix:
        path = FOLDER / f"{name}.json"
    o = json.loads(path.read_text(encoding="utf-8"))
    base = o.pop("like", None)
    if base:
        # The woman's file only holds what differs from the man's file.
        b = load(str(path.with_name(base + ".json")))
        change = {p["name"]: p for p in o.pop("parts", [])}
        names = [p["name"] for p in b["parts"]]
        kept = [p for p in b["parts"] if p["name"] not in o.get("without", [])]
        # A part with a new outline forgets the line of the man's part, and the other way round.
        shape = lambda p, q: {k: v for k, v in p.items() if not (k in ("outline", "line") and ("outline" in q or "line" in q))}  # noqa: E731
        b["parts"] = [{**shape(p, change.get(p["name"], {})), **change.get(p["name"], {})} for p in kept] + [p for n, p in change.items() if n not in names]
        o = {**b, **o}
    return o


def form(name: str) -> dict:
    """The fields that decide about the form, without the paint."""
    return {k: v for k, v in load(name).items() if k not in LOOK}
