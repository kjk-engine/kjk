"""Lays out a living area: from one file that says what stands where, the
files that the game reads.

    lay_out(area.toml, OUT, voices, remarks) writes OUT/living/<area>.toml
    (activities, places, residents, scenes), OUT/areas/<area>.toml (what is
    solid, effects), OUT/fires/<area>.toml (lamps, embers, hot air) and
    OUT/rooms/<room>/living.toml (what is drawn).

The tables of `library.toml` are there for every area. An area's own table of
the same name replaces one. A `[[scene]]` is the library's scene of that `id`
(or of `like`) with the area's `at`, `gap` and whatever else it names, and its
`spots` say where a cue's `go = "<name>"` is.

A `[model.<name>]` says of one of `shared/<name>.glb`: `solid` boxes (middle
and size), `closed` boxes (the same, where nobody plans a way, round seats that
stand close to a table), `places` for its users (`id`, `at`, `yaw`, `does`, ...; `steps`, the
points one steps along between things that stand close, inward; `out`, other
such ways that lead out), `lamps`
(`at`, `colour`, `reach`, `strength` and `waver`, how much it flickers),
`embers` and `shimmers` (as a fires file has them), `noises` (`at`, `sounds`,
`every`, `heard`: how far off they are as loud as they get and how far off one
hears nothing, and `loud`) and `effects` (`at`,
`effect`, `every`), and which other models stand `with` it, all in the
model's own space. A `[[thing]]` puts one of them into the area. A thing whose
model is not in the mod is left out, with its places. A `[[closed]]` of the
area (`id`, `at`, `size`, `yaw`) is a box that nobody plans a way through, for
a corner of a wall that walkers would cut. `[held.<name>]` is what the clips'
hands have. Everything else goes into the living file as it is.
`voices` has by a resident's template a function that says, for its temper, what
its voice and its remarks are, which are lines of the conversation `remarks`.
"""
import itertools
import json
import math
import os
import re
import tomllib

LIBRARY = os.path.join(os.path.dirname(os.path.abspath(__file__)), "library.toml")
# Half of a body's width (metres). A body's box always lies along the axes.
HALF = 0.381


def clearance(yaw, room):
    """How far round a box turned by `yaw` nobody plans a way, so that a body
    on its way passes it `room` metres off."""
    return HALF * (abs(math.sin(math.radians(yaw))) + abs(math.cos(math.radians(yaw)))) + room


def turned(at, by, yaw):
    s, c = math.sin(math.radians(yaw)), math.cos(math.radians(yaw))
    x, y = by[0] * c - by[1] * s, by[0] * s + by[1] * c
    return [round(at[0] + x, 3), round(at[1] + y, 3)]


def value(v):
    if isinstance(v, dict):
        return "{ " + ", ".join(f"{k} = {value(x)}" for k, x in v.items()) + " }"
    if isinstance(v, list):
        return "[" + ", ".join(map(value, v)) + "]"
    return json.dumps(v, ensure_ascii=False)


def table(head, fields):
    return "\n".join([head, *(f"{k} = {value(v)}" for k, v in fields.items()), ""])


def named(kind, tables):
    return [table(f"[{kind}.{name}]", fields) for name, fields in tables.items()]


def listed(kind, tables):
    return [table(f"[[{kind}]]", fields) for fields in tables]


def sounds(names):
    """`names` with each `[ab]` in them spelled out."""
    parts = [re.split(r"\[(\w+)\]", name) for name in names]
    return ["".join(letters) for part in parts
            for letters in itertools.product(*(list(p) if at % 2 else [p] for at, p in enumerate(part)))]


def standing(plan, models):
    """Every thing with those that stand with it."""
    for thing in plan.get("thing", []):
        if thing["model"] not in models:
            print(f"left out: {thing['id']}, for there is no model {thing['model']}")
            continue
        yield thing
        x, y, *z = thing["at"]
        yaw = thing.get("yaw", 0.0)
        for number, other in enumerate(plan["model"].get(thing["model"], {}).get("with", [])):
            if other["model"] in models:
                yield {"id": f"{thing['id']}_with{number}", "model": other["model"], "yaw": other.get("yaw", 0.0) + yaw,
                       "at": [*turned((x, y), other["at"], yaw), *z], "without": other.get("without", ["a"])}


def write(path, parts):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", newline="\n") as file:
        file.write("\n".join(parts))


def on_it(thing, floor, entries):
    """The `entries` of a thing's model, where they are in the world."""
    x, y, *z = thing["at"]
    for number, entry in enumerate(entries):
        at = [*turned((x, y), entry["at"], thing.get("yaw", 0.0)), round((z[0] if z else floor) + entry["at"][2], 3)]
        yield {**entry, "at": at}


def closed(name, middle, floor, size, yaw):
    """A box that nobody plans a way through."""
    return {"name": f"living.{name}-round", "centre": [*middle[:2], round(floor + 0.5, 3)],
            "size": [*(round(side, 3) for side in size), 2.0], "yaw": yaw, "role": "block"}


def inside(box, at):
    """Whether the ground place `at` is in a box."""
    away = turned((0.0, 0.0), [at[0] - box["centre"][0], at[1] - box["centre"][1]], -box["yaw"])
    return all(abs(far) < side / 2 for far, side in zip(away, box["size"]))


def way_in(at, boxes):
    """The nearest point that people find a way to from which one walks straight
    to a place that lies in a `closed` box, past nothing solid."""
    shut = [box for box in boxes if box["role"] == "block"]
    solid = [{**box, "size": [side + 2 * clearance(box["yaw"], 0) for side in box["size"][:2]]}
             for box in boxes if box["role"] == "solid" and box["centre"][2] - box["size"][2] / 2 < at[2] + 1.6]
    found = []
    for way in range(0, 360, 15):
        turn = math.radians(way)
        for step in range(1, 80):
            far = step * 0.05
            point = [round(at[0] + math.cos(turn) * far, 3), round(at[1] + math.sin(turn) * far, 3), at[2]]
            # Its own seat or machine is this near to a place.
            if far > 0.4 and any(inside(box, point) for box in solid):
                break
            if not any(inside(box, point) for box in shut):
                found.append((far, point))
                break
    return min(found)[1] if found else None


def read(path):
    with open(path, "rb") as file:
        return tomllib.load(file)


def played(scene, known):
    """An area's `scene` with the rest of it from the `known` ones."""
    spots = scene.get("spots", {})
    whole = {**known.get(scene.get("like", scene["id"]), {}), **scene}
    whole["beats"] = [[{**cue, "go": spots[cue["go"]]} if isinstance(cue.get("go"), str) else cue for cue in beat]
                      for beat in whole["beats"]]
    return {key: of for key, of in whole.items() if key not in ("spots", "like")}


def planned(source):
    """The plan of an area with the library's tables."""
    library, own = read(LIBRARY), read(source)
    known = library.pop("scene")
    tables = {name: {**of, **own.get(name, {})} if isinstance(of, dict) else of + own.get(name, []) for name, of in library.items()}
    return {**own, **tables, "scene": [played(scene, known) for scene in own.get("scene", [])]}


def lay_out(source, out, voices, remarks, every_light=False):
    """Writes an area's files into the mod `out`. A thing names its light
    picture where `rooms/light` has one, or always with `every_light`."""
    plan = planned(source)
    area, floor = plan["area"], plan["floor"]
    places = [dict(place) for place in plan.get("place", [])]
    for place in places:
        place["at"] = [*place["at"][:2], *(place["at"][2:] or [floor])]
    boxes = []
    extra = {kind: list(plan.get(kind, [])) for kind in ("lamp", "ember", "shimmer", "effect", "noise")}
    drawn = {room: [] for room in plan["room"]}
    shared = os.path.join(out, "shared")
    models = {name.removesuffix(".glb") for name in (os.listdir(shared) if os.path.isdir(shared) else [])}
    for thing in standing(plan, models):
        model = plan["model"].get(thing["model"], {})
        x, y, *z = thing["at"]
        z = z[0] if z else floor
        yaw = thing.get("yaw", 0.0)
        name = thing["id"]
        within = next(room for room, of in plan["room"].items()
                    if of["low"][0] <= x <= of["high"][0] and of["low"][1] <= y <= of["high"][1])
        origin = plan["room"][within]["at"]
        light = f"{area}_life_{name}"
        lit = every_light or os.path.isfile(os.path.join(out, "rooms", "light", light + ".klm"))
        drawn[within].append({"model": thing["model"], "at": [round(a - b, 3) for a, b in zip((x, y, z), origin)],
                            "turn": yaw, **({"light": light} if lit else {}), **thing.get("draw", {})})
        # A walker cuts the corner of its way. Whoever uses a thing has to get
        # near it.
        room = 0.03 if "places" in model else 0.12
        for number, (middle, size) in enumerate(model.get("solid", [])):
            centre = [*turned((x, y), middle, yaw), round(z + middle[2], 3)]
            boxes.append({"name": f"living.{name}-{number}", "centre": centre, "size": size, "yaw": yaw, "role": "solid"})
            if middle[2] - size[2] / 2 < 1.6:
                boxes.append(closed(f"{name}-{number}", centre, z, [side + 2 * clearance(yaw, room) for side in size[:2]], yaw))
        for number, (middle, size) in enumerate(model.get("closed", [])):
            boxes.append(closed(f"{name}-closed{number}", turned((x, y), middle, yaw), z, size, yaw))
        for place in model.get("places", []):
            if place["id"] in thing.get("without", []):
                continue
            own = {**place, **thing.get("places", {}), "id": f"{name}_{place['id']}"}
            own["at"] = [*turned((x, y), place["at"], yaw), z]
            def way(steps):
                return [[*turned((x, y), step, yaw), z] for step in steps]
            if "steps" in place:
                own["steps"] = way(place["steps"])
            if "out" in place:
                own["out"] = [way(steps) for steps in place["out"]]
            own["yaw"] = (place["yaw"] + yaw) % 360
            own.setdefault("group", name)
            places.append(own)
        for kind, entries in extra.items():
            entries += on_it(thing, floor, model.get(f"{kind}s", []))
    for box in plan.get("closed", []):
        boxes.append(closed(box["id"], box["at"], floor, box["size"], box.get("yaw", 0.0)))
    for place in places:
        begins = place.get("steps", [place["at"]])[0]
        # Its own thing may stand that close to it.
        own = tuple(f"living.{name}-" for name in (place.get("group"), place["id"].rsplit("_", 1)[0]))
        others = [box for box in boxes if not box["name"].startswith(own)]
        if any(box["role"] == "block" and inside(box, begins) for box in others):
            if point := way_in(begins, boxes):
                place["steps"] = [point, *place.get("steps", [])]
            else:
                print(f"{place['id']}: something is closed there, and nobody finds a way in")
    there = {place["id"] for place in places}
    for resident in plan["resident"]:
        if resident.get("home") not in there:
            print(f"{resident['template']}: no place {resident.pop('home', None)} yet")
        voice, resident["remarks"] = voices[resident["template"]](resident["temper"])
        resident["voice"] = {when: sounds(names) for when, names in voice.items()}
    living = [f"{name} = {value(plan.get(name, []))}\n" for name in ("refuges", "companions", "ignores")]
    living.append(f"remarks = {value(remarks)}\n")
    living += [table("[law]", plan["law"])] if "law" in plan else []
    for kind, of in (("activity", "activity"), ("role", "role"), ("thing", "held")):
        living += named(kind, plan.get(of, {}))
    living.append(table("[sound]", {event: sounds(names) for event, names in plan.get("sound", {}).items()}))
    living += listed("noise", [{**noise, "sounds": sounds(noise["sounds"])} for noise in extra["noise"]])
    for kind, tables in (("place", places), ("resident", plan["resident"]), ("native", plan.get("native", [])),
                         ("scene", plan.get("scene", []))):
        living += listed(kind, tables)
    write(os.path.join(out, "living", f"{area}.toml"), living)
    head = table("", {"schema_version": 1, "module": area}).lstrip("\n")
    write(os.path.join(out, "areas", f"{area}.toml"),
          [head, *listed("box", boxes), *listed("effect", [
              {"name": f"living.effect-{number}", "source": "ja", "yaw": 0.0, "pitch": 90.0, **effect}
              for number, effect in enumerate(extra["effect"])])])
    write(os.path.join(out, "fires", f"{area}.toml"),
          [*listed("light", [{"air": 0.35, **lamp, "fitted": True} for lamp in extra["lamp"]]), *listed("embers", extra["ember"]), *listed("shimmer", extra["shimmer"])])
    for room, things in drawn.items():
        if things:
            write(os.path.join(out, "rooms", room, "living.toml"), ["solid = true\n", *listed("place", things)])
    return places
