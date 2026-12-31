"""Builds every garment again whose files are older than what they are made from.

    python rebuild.py                    every garment that is not up to date
    python rebuild.py --weapons          the weapons and the masks too
    python rebuild.py h_m i_f            only these garments
    python rebuild.py w_lghtsbr_001      only this weapon
    python rebuild.py --show             only tells what would run
    python rebuild.py --all              runs every step again
    python rebuild.py h_m --until check  runs the steps up to `check` only, so that the tests of many garments come first
    python rebuild.py h_m --same maps.py runs nothing. It notes that the new maps.py gives the same files for this garment as the old one
    python rebuild.py --body <body folder> --mod <character mod>
                                         takes over a new body first, and then builds everything that it changes

Use it after a change of the body, of a tool or of an outfit file. All steps of one garment take one place in the job queue of the
computer. The test alone takes no place, because it needs no graphics card. While a step runs, the list of all files that it reads is written down with their contents as numbers.
A step runs again when one of these files has changed, and all later steps of the same garment follow by themselves, because
they read what it wrote. A change of a comment does not count. A change of the looks in an outfit file only starts the painting and
the export. A change in the man's file starts the woman's garment only when her garment takes over what has changed.

A change of a shared tool makes all garments due that use it, also when it only adds a field that they do not have. `--same` then saves the
work, but only after somebody has compared the files of the old and the new tool byte for byte on garments of the same kind.
It only takes Python programs. A new `cloth-check.exe`, a new list of clips and new game files always start the test of the cloth again.

The weapons and the masks are finished, and they keep their files. The command builds them only when it is asked to, with their names or with `--weapons`.
They have their own scripts, which are not in the repository, because they are made from KOTOR's models. Their folder is
WEAPONS, with one file for each design in `designs` (the hilts) and `designs/guns` (blasters and swords).
A weapon does not depend on the designs of other weapons, and of the lists that all weapons share only its own rows count.
The masks have their scripts in MASKS, with one file for each design in `shapes`.

The command ends with an error when a step fails or when a garment or a weapon does not pass its tests.

A new body comes from the folders of the body tools, which are only read. `--body` names either their work folder or the mod of one exported
body in it, such as `motion/mod16`, with its parts beside it in `motion/mod16_tmp`. `--mod` names the character mod with the same body.
The command then makes the files again that all garments and masks share (`new_body.py`). It stops before it changes anything when the
sliders belong to another body, or when the character mod has files that `mod_remade` does not know. `--add` takes these files as well.
With `--show`, the command only tells which files are new.

The poses of the test clips are made again by themselves when `posedump.exe` is a new one (`fresh_poses`). It lies in the three folders of `POSERS`.
"""
from __future__ import annotations

import argparse
import ast
import contextlib
import faulthandler
import gc
import hashlib
import json
import msvcrt
import os
import re
import runpy
import shutil
import subprocess
import sys
import threading
import time
import traceback
import zipfile
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

# One thread for numpy, set before it is loaded. Several jobs share the processor, and the binding step then takes 65 s instead of 76 s. The steps also give
# the same files only with the same number of threads.
import one_thread  # noqa: F401
import outfit_file

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
WORK = REPO / "tools/mpfb_mannequin/work_mpfb"
EQ = WORK / "equipment"
BUILD = Path(os.environ.get("EQUIPMENT_BUILD", EQ / "build"))          # another folder for trials, as in common.py
STAMPS = BUILD.parent / "stamps"
PAINT = "paint", "maps", "game"         # the steps that depend on the looks of an outfit file; the others only read its form
QUEUE = Path.home() / "Tools/build-queue/gpuq.exe"
MOD = BUILD.parent / "mod_remade"
CLOTH = EQ / "bin/cloth-check.exe"          # the test program of the moving cloth, as in cloth_check.py
TABLE = "mpfb_gear/equipment.json"          # Every garment writes its rows into it, so a new row must not make the other garments due.
(MOD / "override").mkdir(parents=True, exist_ok=True)          # a new trial folder has no mod yet
WEAPONS = EQ / "weapons"
MASKS = EQ / "masks"
LEVELS = 0, 1, 2
ORDER = "build", "bind", "light", "folds", "guides", "check", "looks", "paint", "redraw", "maps", "game", "cloth"          # the steps of a garment
UNTIL = ORDER[-1]          # the last step that runs, from `--until`
# What belongs to a body in the work folder of the body tools. `--body` copies these files, and the body is a new one when one of them changes.
MADE, PARTS = "h4_body/mod2", "h4_body/mod2_tmp"          # the exported body, and the parts that it was packed from
NEW_BODY = ("mhr_v122/lod1.npz", "mhr_body_killtest/v2/*.npz", "mhr_body_killtest/v2/underwear/*.npz", "mannequin_build_tmp/mpfb?/*.md?", "h4_body/*.npz", f"{MADE}/**/*", f"{PARTS}/**/*", "hero/*.npz",
            "hero/build/p_bastilah/packed/*", "hero/build/p_carthh/packed/*")
# These files hold numbers that were worked out from one body, so they go when that body changes. The files `wrap_*.npz` beside them have a number of the body in their names, so they can stay.
CACHES = {"female": ("fitting/cache/**/motion_female.npz", "build/glove_f_*.npz"), "male": ("fitting/cache/**/motion_male.npz", "build/glove_m_*.npz")}
# The programs that make the stored poses: for the test, for the shape of a garment and for the fitter. `engine.json` names the poses of the test.
POSERS = EQ / "pose_play/bin/posedump.exe", EQ / "pose_play/engine.json", EQ / "pose_kit/bin/posedump.exe", WORK / "agent_kit/bin/posedump.exe"


def weapons() -> dict[str, tuple[str, str]]:
    """The scripts that make and check each design of a weapon."""
    found = {}
    for folder, scripts in (("designs", ("make.py", "check_weapon.py")), ("designs/guns", ("make_gun.py", "check_gun.py"))):
        for p in sorted((WEAPONS / folder).glob("*.py")):
            if not p.stem.startswith("_") and (folder != "designs" or p.stem.startswith("w_")):
                found[p.stem] = scripts
    for p in sorted((MASKS / "shapes").glob("i_mask_*.py")):
        found[p.stem] = str(MASKS / "make_mask.py"), str(MASKS / "check_mask.py")
    return found


def design_file(name: str) -> Path:
    """The file that describes the shape and the looks of a weapon or a mask."""
    return next(p for p in (WEAPONS / "designs/guns" / f"{name}.py", WEAPONS / "designs" / f"{name}.py", MASKS / "shapes" / f"{name}.py") if p.is_file())


# Lists with rows for many weapons. A stamp holds only the rows of its own weapon, as in `rows:heavy_repeater/areas.json`.
SHARED = {p.name: p for p in (*(WEAPONS / f"{x}.json" for x in ("areas", "weapons", "hilts", "tone", "painting")), EQ / "list.json")}
MODEL = re.compile(r"(?<![A-Za-z0-9])[a-z]+_\w*?_?\d{3}(?!\d)")          # the name of a model, such as w_blstrpstl_001


def own_rows(what: str):
    """The rows of a shared list that belong to one weapon, and the entries that belong to no weapon, such as `others` in tone.json."""
    name, file = what.split("/", 1)
    texts = [n.value for n in ast.walk(ast.parse(design_file(name).read_bytes())) if isinstance(n, ast.Constant) and isinstance(n.value, str)]
    mine = {name, *(t for t in texts if MODEL.fullmatch(t))}
    every = {f'"{q}"': q for q in weapons()}

    def names(x) -> set:
        text = json.dumps(x)
        return {*MODEL.findall(text), *(q for word, q in every.items() if word in text)}

    def pick(rows):
        if isinstance(rows, list):
            return [x for x in rows if names(x) & mine]
        return {k: v for k, v in rows.items() if (n := names([k, v])) & mine or not n}

    rows = json.loads(SHARED[file].read_text(encoding="utf-8"))
    return {k: pick(v) for k, v in rows.items()} if file == "painting.json" else pick(rows)


def kept_shape(p: str) -> bool:
    """Whether a file of the weapons is only kept to save time. The scripts make it again when it is missing or does not fit any more."""
    p = Path(p)
    return p.parent.name == "_strips" or p.name in ("geometry.npz", "painting.npz") or p.name.startswith("mesh_") and p.suffix == ".pkl" or p.name.startswith("places_") and p.suffix == ".npz"


def steps(name: str) -> list[tuple[str, list, int]]:
    """The steps of a garment or a weapon in their order: a name, the command, and the video memory in GB."""
    if name in weapons():
        make, check = weapons()[name]
        return [("make", [str(WEAPONS / make), name, *(["--maps"] if make == "make.py" else [])], 0), ("check", [str(WEAPONS / check), name], 0)]
    form = outfit_file.form(name)
    layers, skirt = form.get("layers", {}), "scales" in form          # `scales.py` adds a skirt of scales to what these programs do
    coat = "coat" in layers                                          # `coat.py` does the same for a coat over a robe
    gown = "gown" in form                                            # `gown.py` adds a long skirt and a cowl to plates
    costume = "costume" in form                                      # `costume.py` makes separate pieces that are worn over the underwear
    out = [("build", ["scales.py", "build", name] if skirt else ["gown.py", "build", name] if gown else ["coat.py", "build", name] if coat else ["costume.py", "build", name] if costume else ["build.py", name], 3), ("bind", ["coat.py", "bind", name] if coat else ["costume.py", "bind", name] if costume else ["bind.py", name], 3), ("light", ["light.py", name], 3)]
    if not layers and not costume:
        out.append(("folds", ["suit_folds.py", name], 2))
    moving = skirt or gown or bool(costume and form["costume"].get("panels")) or any("guide" in x for x in layers.values())
    if moving:
        out.append(("guides", ["scales.py", "guide", name] if skirt else ["gown.py", "guide", name] if gown else ["coat.py", "guide", name] if coat else ["costume.py", "guide", name] if costume else ["guides.py", name], 0))
    out.append(("check", ["check.py", name, "all", ",".join(map(str, LEVELS))], 0))
    if more_looks(name):
        out.append(("looks", ["looks.py", name], 3))
    if paintings(name):
        out.append(("paint", ["overpaint.py", "back", name], 3))
        if redrawn(name):
            out.append(("redraw", ["redraw.py", name], 0))          # takes painted seams away that some looks do not have
    out += [("maps", ["maps.py", name], 3), ("game", [*(["scales.py", "game"] if skirt else ["gown.py", "game"] if gown else ["coat.py", "game"] if coat else ["costume.py", "game"] if costume else ["to_game.py"]), str(MOD), name], 0)]
    out += [("cloth", ["cloth_check.py", name, "--mod", str(MOD)], 0)] if moving else []
    return [x for x in out if ORDER.index(x[0]) <= ORDER.index(UNTIL)]


def more_looks(name: str) -> bool:
    """Whether the list of all items has more looks of this design than somebody has written into its outfit file."""
    o = outfit_file.load(name)
    written = [i for x in o.get("looks", []) for i in x.get("items", [])]
    path = EQ / "list.json"
    every = json.loads(path.read_text(encoding="utf-8")) if path.is_file() else []
    return bool(written) and any(r["kind"] == "garment" and r["design"] == o["name"] and r["places"][0] not in written for r in every)


def paintings(name: str) -> list[Path]:
    """The painted pictures that this garment uses. They may come from the other body, and those of the first look only when the garment has
    none of its own (`overpaint.py`)."""
    other = name[:-1] + {"m": "f", "f": "m"}.get(name[-1], "")
    first = [n for n in (name, other) if any((BUILD / n / "paint").glob("*_painted.png"))][:1]
    return sorted([*(p for n in first for p in (BUILD / n / "paint").glob("*_painted.png")), *(p for n in (name, other) for p in (BUILD / n / "paint").glob("*/*_painted.png"))])


def wanted(name: str) -> list[Path]:
    """The painted pictures that the step `paint` reads. The other body can also have paintings of looks that this garment does not have."""
    try:
        looks = {x["name"] for x in outfit_file.load(name, more=True).get("looks", []) if x.get("auto")}
    except SystemExit:            # the looks have to be found again first
        return paintings(name)
    return [p for p in paintings(name) if p.parent.name == "paint" or p.parent.name in looks]


def redrawn(name: str) -> list[Path]:
    """The files of `overpaint.py` that the step `redraw` works on.

    Most of its rules need painted pictures of this body. `hue` needs only the paint on the dots, which can come from the other body."""
    path = HERE / "redrawn" / f"{name}.json"
    rules = json.loads(path.read_text(encoding="utf-8")) if path.is_file() else []
    looks = {l for x in rules for l in x["looks"]}
    ready = lambda l: any((BUILD / name / "paint" / l).glob("*_painted.png")) or all("hue" in x for x in rules if l in x["looks"])  # noqa: E731
    return [BUILD / name / f"detail_{l}.npz" for l in sorted(looks) if ready(l)]


def garments() -> list[str]:
    return sorted(p.stem for p in (HERE / "outfits").glob("*_[mf].json"))


# ------------------------------------------------ which files a step reads


def cloth_files(name: str) -> list[Path]:
    """What the step `cloth` reads through `cloth-check`: this program, the list of the clips, and the files of the garment and its body in the mod.

    The program opens them itself, so `Watch` does not hear of them. The clips come from the installed games, which do not count."""
    from far_cloth import of_mod

    return [p for p in (CLOTH, HERE / "cloth_clips.json", *of_mod(name, "male" if name[-1] == "m" else "female", MOD)) if p.is_file()]


ARMS = "arms_out"                       # the turn of the upper arms, which only the steps in `POSED` read
POSED = "check", "game", "cloth"
CUT = "cut"                             # the threads and the seams of the panels (`cut.py`), which only the steps in `SEWN` read
SEWN = "light", "maps"


def without_arms(o: dict) -> dict:
    return {k: v for k, v in o.items() if k not in (ARMS, CUT)}


BARE = "unpainted_in"                   # the places that stay free of paint, which only the step `maps` reads


def without_bare(o):
    """An outfit file as the step `paint` reads it."""
    if isinstance(o, dict):
        return {k: without_bare(v) for k, v in o.items() if k != BARE}
    return [without_bare(x) for x in o] if isinstance(o, list) else o


KINDS = {"painted": lambda x: without_bare(without_arms(outfit_file.load(x, more=True))), "outfit": lambda x: without_arms(outfit_file.load(x, more=True)), "form": lambda x: without_arms(outfit_file.form(x)),
         "written": lambda x: without_arms(outfit_file.load(x)), "arms": lambda x: outfit_file.load(x).get(ARMS, 0),
         "cut": lambda x: outfit_file.load(x).get(CUT, {}),
         "found": lambda x: json.loads((HERE / "outfits/looks" / f"{x}.json").read_text(encoding="utf-8")), "rows": own_rows}
# The names of files in a stamp begin with one of these places. So a stamp also holds on another computer, such as those of far.py.
PLACES = {"build": BUILD, "mod": MOD, "repo": REPO, "work": WORK}
_known: dict = {}


def place(p) -> str:
    """The name of a file in a stamp, such as `build:h_m/parts.npz` or `repo:tools/equipment/build.py`."""
    p = os.path.abspath(p)
    for kind, folder in PLACES.items():
        for top in {str(folder), str(folder.resolve())}:
            if os.path.normcase(p).startswith(os.path.normcase(top) + os.sep):
                return f"{kind}:{p[len(top) + 1:].replace(os.sep, '/')}"
    return p


def where(name: str) -> Path:
    """The file that a name in a stamp stands for. Older stamps hold whole paths."""
    kind, _, rest = name.partition(":")
    return PLACES[kind] / rest if kind in PLACES else Path(name)


def known() -> dict:
    """The numbers of files that were read before, so that a large file is not read again."""
    if not _known:
        path = STAMPS / "known.json"
        try:
            _known.update({(k, *v[:2]): v[2] for k, v in json.loads(path.read_text(encoding="utf-8")).items()} if path.is_file() else {})
        except (OSError, ValueError):
            pass
        _known["", 0, 0] = ""
    return _known


def remember() -> None:
    new = STAMPS / f"known.{os.getpid()}.new"
    new.write_text(json.dumps({k: [t, n, x] for (k, t, n), x in _known.items() if k}), encoding="utf-8")
    try:
        new.replace(STAMPS / "known.json")
    except OSError:             # another garment writes it at this moment
        new.unlink(missing_ok=True)


def number(path: str) -> str:
    """The contents of a file as a short number. A Python file counts without its comments and its texts for people.

    `outfit:h_m` stands for everything in this outfit file, `painted:h_m` for everything but the places without paint, `form:h_m` for everything but its looks, `written:h_m` for everything but the
    looks that `looks.py` has found, and `found:h_m` for these. `arms:h_m` is the turn of the arms alone, and `cut:h_m` is the cut of the panels alone. `rows:heavy_repeater/areas.json` stands for the rows of this weapon in areas.json."""
    kind, _, name = path.partition(":")
    if kind in KINDS:
        try:
            text = json.dumps(KINDS[kind](name), sort_keys=True)
        except (SystemExit, OSError) as e:            # the looks do not fit to the details any more, so they have to be found again
            text = str(e) if isinstance(e, SystemExit) else "gone"
        return hashlib.blake2b(text.encode(), digest_size=10).hexdigest()
    p, _known = where(path), known()
    try:
        s = p.stat()
    except OSError:
        return "gone"
    key = str(p), s.st_mtime_ns, s.st_size
    if key not in _known:
        data = p.read_bytes()
        if p.suffix == ".py":
            try:
                tree = ast.parse(data)
                for n in ast.walk(tree):
                    b = getattr(n, "body", None)
                    if isinstance(b, list) and b and isinstance(b[0], ast.Expr) and isinstance(b[0].value, ast.Constant) and isinstance(b[0].value.value, str):
                        n.body = b[1:] or [ast.Pass()]
                data = ast.dump(tree).encode()
            except SyntaxError:
                pass
        _known[key] = hashlib.blake2b(data, digest_size=10).hexdigest()
    return _known[key]


class Watch:
    """Knows which files this program reads and writes."""

    def __init__(self) -> None:
        self.start, self.read, self.wrote, self.before = time.time(), set(), set(), set()
        # The poses are loaded once for all steps. When another run renews them meanwhile, their numbers from before make the steps due again.
        self.poses = {place(str(p)): number(str(p)) for q in CACHES.values() for p in EQ.glob(q[0])}
        sys.addaudithook(self.note)

    def pictures(self) -> None:
        """OpenCV opens its files outside of Python, so nobody hears of them. The weapons read the pictures of their originals in this way."""
        import cv2

        read, write = cv2.imread, cv2.imwrite

        def imread(file, *a, **k):
            self.read.add(os.fspath(file))
            return read(file, *a, **k)

        def imwrite(file, *a, **k):
            self.wrote.add(os.fspath(file))
            return write(file, *a, **k)

        cv2.imread, cv2.imwrite = imread, imwrite

    def note(self, event, args) -> None:
        if event == "subprocess.Popen" and args[0]:
            self.read.add(str(args[0]))
        elif event == "open" and isinstance(args[0], (str, os.PathLike)):
            mode = args[1] or ""
            (self.wrote if any(c in mode for c in "wax+") or args[2] & (os.O_WRONLY | os.O_RDWR) else self.read).add(os.fspath(args[0]))

    def run(self, argv: list[str], stamp: Path) -> None:
        """Runs one program in this process, and writes down which of our files it read."""
        # The test of the cloth takes many minutes. When somebody puts a new `cloth-check` there meanwhile, the number from before makes the step due again.
        given = {place(p): number(str(p)) for p in cloth_files(stamp.parent.name)} if stamp.stem == "cloth" else {}
        self.read, self.wrote = set(), set()
        script = HERE / argv[0]
        sys.argv = [str(script), *argv[1:]]
        # The first entry of the search path may belong to another folder by now, because our modules put the fitting tools there.
        if str(script.parent) not in sys.path:
            sys.path.insert(0, str(script.parent))
        try:
            runpy.run_path(str(script), run_name="__main__")
        except SystemExit as e:
            if e.code:
                raise
        read, wrote = set(self.read), set(self.wrote)            # looking at a file below adds to the sets
        tidy = lambda x: str(x).replace(".new.", ".").removesuffix(".new")  # noqa: E731
        made = {os.path.normcase(os.path.abspath(tidy(p))) for p in wrote}
        self.write(stamp, read, made, given)
        # A module or a body that an earlier step has loaded is not read again. So the later steps count what the earlier steps have read.
        # The files of the garment itself are different, because each step reads them anew. A file that the step wrote does not count either.
        # `equipment.json` is one: every garment adds its rows to it, so it would make the next garment of this program due for ever.
        own = os.path.normcase(str(BUILD / stamp.parent.name)) + os.sep
        self.before |= {p for p in read if not (low := os.path.normcase(os.path.abspath(p))).startswith(own) and low not in made}

    def write(self, stamp: Path, read: set, made: set, given: dict) -> None:
        roots = tuple(os.path.normcase(str(p)) + os.sep for p in {REPO.resolve(), WORK.resolve(), EQ.resolve()})
        # The poses count, and not the program that made them (`fresh_poses`).
        read = {p for p in read | self.before if not p.lower().endswith((".program", "posedump.exe"))}
        # The outfit files are counted by their contents below, and this program changes no result.
        skip = tuple(os.path.normcase(str(p)) + os.sep for p in (EQ / "venv", EQ / "tmp", STAMPS, EQ / "lib", HERE / "outfits")) + (os.path.normcase(str(HERE / "rebuild.py")), os.path.normcase(str(MOD / TABLE)))
        files, weapon = {}, stamp.parent.name in weapons()
        shared = {os.path.normcase(p.resolve()): n for n, p in SHARED.items()} if weapon else {}
        for p in read:
            p = os.path.abspath(p)
            if p.endswith(".pyc"):
                p = os.path.join(os.path.dirname(os.path.dirname(p)), os.path.basename(p).split(".")[0] + ".py")
            low = os.path.normcase(p)
            if weapon and (kept_shape(p) or low in shared):
                if low in shared:
                    rows = f"rows:{stamp.parent.name}/{shared[low]}"
                    files[rows] = number(rows)
                continue
            if low.startswith(roots) and not low.startswith(skip) and low not in made and ".new" not in os.path.basename(p) and os.path.isfile(p):
                # A program that somebody changed after it was loaded did not run in its new form.
                files[place(p)] = "changed while it ran" if p.endswith(".py") and os.path.getmtime(p) > self.start else self.poses.get(place(p)) or number(p)
        if (HERE / "outfits" / f"{stamp.parent.name}.json").is_file():
            name = stamp.parent.name
            for p in [f"written:{name}", *([f"found:{name[:-1]}m"] if name[-1] == "f" else [])] if stamp.stem == "looks" else [f"{'painted' if stamp.stem == 'paint' else 'outfit' if stamp.stem in PAINT else 'form'}:{name}", *([f"arms:{name}"] if stamp.stem in POSED else []), *([f"cut:{name}"] if stamp.stem in SEWN else [])]:
                files[p] = number(p)
        remember()
        stamp.parent.mkdir(parents=True, exist_ok=True)
        new = stamp.with_suffix(".new")
        new.write_text(json.dumps({"files": files | given}, indent=0, sort_keys=True), encoding="utf-8")
        new.replace(stamp)


LOADERS = {"import_module", "__import__", "clothes_tools", "run_path"}         # calls that load a module by its name


def names_in(path: Path) -> set:
    """The names of the modules that a Python file loads, in all of its functions."""
    p, known = str(path), known_names
    if p not in known:
        out = set()
        try:
            tree = ast.walk(ast.parse(path.read_bytes()))
        except (OSError, SyntaxError):
            tree = ()
        for n in tree:
            if isinstance(n, ast.Import):
                out |= {x for a in n.names for x in a.name.split(".")}
            elif isinstance(n, ast.ImportFrom):
                out |= {*(n.module or "").split("."), *(a.name for a in n.names)}
            elif isinstance(n, ast.Call) and getattr(n.func, "id", getattr(n.func, "attr", "")) in LOADERS:
                out |= {x.value.removesuffix(".py") for a in n.args for x in ast.walk(a) if isinstance(x, ast.Constant) and isinstance(x.value, str)}
        known[p] = out            # only when it is full, because another garment may ask for it at the same moment
    return known[p]


known_names: dict = {}


def reached(script: Path, files: dict) -> set:
    """Which Python files of a stamp the program of a step can load.

    One run builds several garments. The first step of the second garment then notes all programs that the steps of the first garment have
    loaded. Without this rule, a change in the last step of a garment would start the first step of the next one."""
    by = {}
    for p in files:
        if p.endswith(".py"):
            by.setdefault(where(p).stem, set()).add(p)
    todo, found = {p for p in by.get(script.stem, ()) if os.path.normcase(where(p)) == os.path.normcase(script)}, set()
    while todo:
        p = todo.pop()
        found.add(p)
        todo |= {q for n in names_in(where(p)) for q in by.get(n, ())} - found
    return found


def changed(stamp: Path, maybe: list, script: Path | None = None, own: Path | None = None) -> str:
    """Why a step has to run again, or nothing. `maybe` are files that the step reads when they are there, and `script` is its program.

    `own` is the design of a weapon. The scripts of the weapons load all designs to find the looks, but only this one counts."""
    if not stamp.is_file():
        return "it never ran"
    files = json.loads(stamp.read_text(encoding="utf-8"))["files"]
    if script and (able := reached(script, files) | (reached(own, files) if own else set())):
        files = {p: n for p, n in files.items() if p in able or not p.endswith(".py")}
    read = {os.path.normcase(where(p)) for p in files}
    for p in maybe:
        if p.is_file() and os.path.normcase(p) not in read:
            return f"{p.name} is new"
    for p, n in files.items():
        # What the owner accepts changes no measured number. `cloth_faults` and `over` read this list when the numbers are judged.
        if p != f"mod:{TABLE}" and not p.endswith("/cloth_accepted.json") and number(p) != n:
            if p.startswith("rows:"):
                return f"its rows in {p.rpartition('/')[2]} changed"
            return f"the {p.partition(':')[0]} in {p.partition(':')[2]}.json changed" if p.partition(":")[0] in KINDS else f"{where(p).name} changed"
    return ""


def same(names: list, programs: list) -> None:
    """Notes that the new form of some programs gives the same files as the old one for these garments."""
    if other := [p for p in programs if not p.endswith(".py")]:
        raise SystemExit(f"--same only takes Python programs, and not {', '.join(other)}")
    for name in names:
        done = []
        for step, _, _ in steps(name):
            stamp = STAMPS / name / f"{step.replace(' ', '_')}.json"
            if not stamp.is_file():
                continue
            files = json.loads(stamp.read_text(encoding="utf-8"))["files"]
            new = {p: number(p) for p, n in files.items() if p.endswith(".py") and where(p).name in programs and n not in (number(p), "changed while it ran")}
            if new:
                part = stamp.with_suffix(".new")
                part.write_text(json.dumps({"files": files | new}, indent=0, sort_keys=True), encoding="utf-8")
                part.replace(stamp)
                done.append(step)
        remember()
        left = [f"{step} ({why})" for step, _, _ in steps(name) if (why := due(name, step))]
        print(f"{name}: noted for {', '.join(done) or 'no step'}. " + (f"Still due: {', '.join(left)}" if left else "Nothing is due"))


# ------------------------------------------------ the work


def differs(new: Path, old: Path) -> bool:
    return not (old.is_file() and old.stat().st_size == new.stat().st_size and number(str(old)) == number(str(new)))


def swap(new: Path, old: Path) -> None:
    """Puts a copy of `new` in the place of `old`, which may be a link that others use. So it is never written over."""
    old.parent.mkdir(parents=True, exist_ok=True)
    part = old.with_name(old.name + ".new")
    shutil.copyfile(new, part)
    os.replace(part, old)


def body_files(source: Path) -> tuple[Path, dict[str, Path]]:
    """The work folder that `source` belongs to, and the files of its body with their places in our own work folder."""
    work = next((p for p in (source, *source.parents) if (p / "h4_body").is_dir() and (p / "mhr_body_killtest/v2").is_dir()), None)
    if not work or work == WORK.resolve():
        raise SystemExit(f"{source} is not a body in the work folder of another checkout")
    files = {p.relative_to(work).as_posix(): p for q in NEW_BODY for p in work.glob(q) if p.is_file()}
    if source != work:          # one exported body, which stands in for the one in `h4_body`
        files = {r: p for r, p in files.items() if not r.startswith((f"{MADE}/", f"{PARTS}/"))}
        for top, place in ((source, MADE), (source.with_name(source.name + "_tmp"), PARTS)):
            files |= {f"{place}/{p.relative_to(top).as_posix()}": p for p in top.rglob("*") if p.is_file()}
    for part in (f"{MADE}/override/p_bastilaba.mdl", f"{MADE}/override/p_carthba.mdl", f"{PARTS}/female/mpfbf/p_bastilaba_mhr.glb", f"{PARTS}/male/mpfbm/p_carthba_mhr.glb"):
        if part not in files:
            raise SystemExit(f"{source} has no {part.partition('/')[2]}, so it is not a whole body")
    return work, files


def take_body(source: Path, mod: Path | None, add: bool, show: bool) -> None:
    """Copies a new body from the folders of the body tools, and its finished files from the mod of the characters. Nothing changes before all questions are answered."""
    if BUILD != EQ / "build":
        raise SystemExit("EQUIPMENT_BUILD only moves the garments. A trial with another body needs a copy of the whole work folder")
    start = time.time()
    work, files = body_files(source.resolve())
    new = {r: p for r, p in files.items() if differs(p, WORK / r)}
    print(f"{len(new)} of {len(files)} files of the body are new", flush=True)
    if "hero/build/p_bastilah/packed/p_bastilah.glb" not in files:
        print(f"{work} has no packed heads (hero/build), so ours stay", flush=True)
    if any(r.startswith(f"{MADE}/override/") and r.endswith((".mdl", ".mdx")) for r in new) and not mod:
        raise SystemExit("The models of the body are new. Name the character mod with this body as well (--mod)")
    pairs = {WORK / r: p for r, p in new.items()}
    if mod:
        theirs = {p.relative_to(mod).as_posix(): p for p in sorted(mod.rglob("*")) if p.is_file() and p.name not in ("mod.toml", "equipment.json")}
        if "override/p_bastilaba.mdl" not in theirs:
            raise SystemExit(f"{mod} is not a mod with the new characters")
        extra = [r for r in theirs if not (MOD / r).is_file()]
        if extra and not add:
            groups = Counter(f"{r.partition('/')[0]}/*{Path(r).suffix}" for r in extra)
            raise SystemExit(f"The character mod has {len(extra)} files that mod_remade does not know, so nothing was copied:\n" + "\n".join(f"  {n:4} {k}" for k, n in groups.most_common())
                             + "\nUse --add to take them as well")
        ours = {MOD / r: p for r, p in theirs.items() if differs(p, MOD / r)}
        print(f"{len(ours)} of {len(theirs)} files of the characters are new", flush=True)
        pairs |= ours
    if show:
        return
    if pairs and subprocess.run([sys.executable, str(HERE / "new_body.py"), "fits"], env=os.environ | {"MPFB_WORK_DIR": str(work), "PYTHONUTF8": "1"}).returncode:
        raise SystemExit("The sliders in this folder belong to another body, so nothing was copied")
    for old, p in pairs.items():
        swap(p, old)
    if late := [p for p in pairs.values() if p.stat().st_mtime > start]:
        raise SystemExit(f"{late[0]} changed while it was copied. Run the command again when the body is finished")


def whose(file: str) -> set[str]:
    """The bodies that a file belongs to. A file whose path names none of them, or both of them, counts for both."""
    name = file.lower().removesuffix(".mpfbm").replace("female", "woman")
    found = {g for g, words in {"female": ("woman", "mpfbf", "bastila"), "male": ("male", "mpfbm", "carth")}.items() if any(w in name for w in words)}
    return found or set(CACHES)


def fresh_body(show: bool) -> None:
    """Throws the caches of a body away when it is a new one, and makes the files again that all garments and masks share."""
    now = {p.relative_to(WORK).as_posix(): number(str(p)) for q in NEW_BODY for p in sorted(WORK.glob(q)) if p.is_file()}
    path = STAMPS / "body.json"
    path.parent.mkdir(parents=True, exist_ok=True)
    remember()
    was = held = json.loads(path.read_text(encoding="utf-8")) if path.is_file() else None
    if was and (old := {k: v for k, v in was.items() if "\\" in k}):          # an older list, which held only a few of the files
        was = now | {k.replace("\\", "/"): v for k, v in old.items()}
    if was != now:
        print("The body is a new one." if was else "The body was not known yet.", flush=True)
        if show:
            return
        if was and BUILD == EQ / "build":
            sides = set().union(*(whose(k) for k in was.keys() | now.keys() if was.get(k) != now.get(k)))
            print(f"The stored poses and gloves of the {' and the '.join(sorted(sides))} body are thrown away", flush=True)
            for p in [p for g in sides for q in CACHES[g] for p in EQ.glob(q)]:
                p.unlink()
            command = [sys.executable, str(HERE / "new_body.py")]
            if "GPUQ_HELD" not in os.environ:
                command = [str(QUEUE), "--gb", "0", "--ram", "6", "--", *command]
            if subprocess.run(command, env=os.environ | {"PYTHONUTF8": "1"}).returncode:
                raise SystemExit("The files that all garments share were not made. The next run makes them again")
    if held != now and not show:
        path.write_text(json.dumps(now, indent=1), encoding="utf-8")


def fresh_poses(names: list, show: bool) -> None:
    """Makes the stored poses again when a program that makes them is a new one. This comes before all steps, because their stamps hold the poses and
    not the program. A garment only becomes due when its poses are different afterwards."""
    now, path = [number(str(p)) for p in POSERS], STAMPS / "poses.json"
    was = json.loads(path.read_text(encoding="utf-8")) if path.is_file() else {}
    old = [side for side in "fm" if was.get(side) != now and any(n.endswith(f"_{side}") for n in names if n in garments())]
    if not old:
        return
    print(f"The program for the poses of the {' and the '.join({'f': 'woman', 'm': 'man'}[side] for side in old)} is a new one, or it was not known yet", flush=True)
    if show:
        return
    queue = [] if "GPUQ_HELD" in os.environ else [str(QUEUE), "--gb", "0", "--ram", "3", "--"]
    runs = [subprocess.Popen([*queue, sys.executable, str(HERE / "new_body.py"), "poses", side], env=os.environ | {"PYTHONUTF8": "1"}) for side in old]
    if any([r.wait() for r in runs]):
        raise SystemExit("The poses were not made. The next run makes them again")
    path.write_text(json.dumps(was | {side: now for side in old}, indent=1), encoding="utf-8")


_print, _watch = threading.Lock(), None


def tell(text: str) -> None:
    with _print:
        print(text, flush=True)


def queued(name: str, show: bool, always: bool) -> int:
    """Takes a place in the job queue for the steps of a garment.

    The steps up to `check`, the painting and the steps after it take separate places. A test of the cloth takes 20 minutes and needs little
    memory, and another garment can paint during that time."""
    if show or "GPUQ_HELD" in os.environ or not (always or any(due(name, step) for step, _, _ in steps(name))):
        return bool(one(name, show, always))
    if always:
        return in_queue(name, UNTIL, True)
    code = 0
    for last in [x for x in ("check", "maps") if ORDER.index(x) < ORDER.index(UNTIL)] + [UNTIL]:
        part = [step for step, _, _ in steps(name) if ORDER.index(step) <= ORDER.index(last)]
        if not any(due(name, step) for step in part):
            continue
        code = in_queue(name, last, False)
        if code and any(due(name, step) for step in part):         # a step failed, and not only a limit
            return code
    return code


def in_queue(name: str, last: str, always: bool) -> int:
    """Runs the steps of a garment up to the step `last` in one place of the job queue."""
    todo = [x for x in steps(name) if ORDER.index(x[0]) <= ORDER.index(last)]
    run = [sys.executable, str(HERE / "rebuild.py"), name, "--inside", "--until", last]
    if last == "check" and not always and name not in weapons() and all(step == "check" or not due(name, step) for step, _, _ in todo):
        # The test alone needs 1 GB of memory and no graphics card, so it takes no place in the queue. `check.py` lets two run at once.
        return subprocess.run(run, env=os.environ | {"PYTHONUTF8": "1", "CUDA_VISIBLE_DEVICES": "-1"}).returncode
    hung = STAMPS / name / "opening"
    for _ in range(3):
        hung.unlink(missing_ok=True)
        # The queue would guess the memory from the last run of the garment, and that run may have ended before the painting. The steps
        # `paint` and `maps` take up to 11 GB, and all others need 3 GB. Two garments that painted at once with a guess of 5 GB filled
        # the memory of the PC, and one texture then took 25 minutes in place of half a minute. The same happens when the memory of the
        # graphics card is full. These two steps use up to 8.5 GB of it, so only one garment may paint at a time.
        paints = always or any(due(name, step) for step, _, _ in todo if step not in ("game", "cloth"))
        ram = "11" if paints and ORDER.index(last) > ORDER.index("check") else "3"
        video = 8.5 if ram == "11" else max(v for step, _, v in todo if paints or step in ("game", "cloth"))
        # The job gets a hidden console of its own. When somebody stops this program, the job goes on, but on Windows the console of this
        # program is gone then, and every program that the job starts after that would end at once with the exit code 0xc0000142.
        code = subprocess.run([str(QUEUE), "--gb", str(video), "--ram", ram, "--", *run, *(["--all"] if always else [])],
                              env=os.environ | {"PYTHONUTF8": "1"}, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0)).returncode
        if not (code and hung.is_file()):
            break
        tell(f"{name}: the graphics driver hung, so the run starts again")
    return code


def no_hang(name: str) -> None:
    """Ends this program when the graphics driver hangs for two minutes while it opens a drawing surface. That happens when the card is full of other jobs.

    `queued` finds the file that stays behind, and starts the garment again. The steps that were finished do not run a second time."""
    import moderngl

    made, sign = moderngl.create_standalone_context, STAMPS / name / "opening"

    def quick(*a, **k):
        sign.touch()
        faulthandler.dump_traceback_later(120, exit=True)
        try:
            return made(*a, **k)
        finally:
            faulthandler.cancel_dump_traceback_later()
            sign.unlink(missing_ok=True)

    moderngl.create_standalone_context = quick


def due(name: str, step: str) -> str:
    # Files that somebody else puts there: the paintings, what the tools have read from them, and what `cloth-check` opens.
    new = {"maps": lambda: sorted((BUILD / name).glob("detail*.npz")), "game": lambda: [BUILD / name / "maps" / x["name"] / f"0_{k}.png" for x in outfit_file.ready(name)["looks"] for k in ("colour", "normal")], "paint": lambda: wanted(name), "cloth": lambda: cloth_files(name)}.get(step)
    script = next((HERE / argv[0] for x, argv, _ in steps(name) if x == step), None)
    stamp = STAMPS / name / f"{step.replace(' ', '_')}.json"
    if step in POSED and stamp.is_file() and name in garments() and outfit_file.load(name).get(ARMS) and f"arms:{name}" not in json.loads(stamp.read_text(encoding="utf-8"))["files"]:
        return "the turn of the arms is new"
    if step in SEWN and stamp.is_file() and name in garments() and outfit_file.load(name).get(CUT) and f"cut:{name}" not in json.loads(stamp.read_text(encoding="utf-8"))["files"]:
        return "the cut of the panels is new"
    if step == "redraw":          # It writes into the files of the step `paint`, so its stamp cannot tell when these are new.
        for p in redrawn(name):
            if not p.is_file():
                return f"{p.name} is missing"
            with zipfile.ZipFile(p) as z:
                if "redrawn.npy" not in z.namelist():
                    return f"{p.name} is new"
    return changed(stamp, new() if new else [], script, design_file(name) if name in weapons() else None)


def alone(name: str):
    """Waits until no other run works on this garment. The lock ends with this program."""
    path = STAMPS / name / "lock"
    path.parent.mkdir(parents=True, exist_ok=True)
    f, told = open(path, "a+"), False
    while True:
        try:
            f.seek(0)
            msvcrt.locking(f.fileno(), msvcrt.LK_NBLCK, 1)
            return f
        except OSError:
            if not told:
                tell(f"{name}: another run works on it, so this one waits")
            told = True
            time.sleep(2)


def one(name: str, show: bool, always: bool) -> str:
    """All steps of one garment. Gives the reason when it fails."""
    held = None if show else alone(name)
    try:
        why = run_steps(name, show, always)
    finally:
        # A library can keep an error of a step, and with it this function and its open file. A second round would then wait for itself.
        if held:
            held.close()
    if why:
        tell(f"{name}: NOT FINISHED. {why}")
    return why


def run_here(argv: list, stamp: Path, log) -> int:
    """Runs a step in this process, so that the libraries and the graphics card are only opened once for a garment."""
    global _watch
    _watch = _watch or Watch()
    try:
        with contextlib.redirect_stdout(log), contextlib.redirect_stderr(log):
            _watch.run(argv, stamp)
        return 0
    except BaseException as e:  # noqa: BLE001
        if isinstance(e, KeyboardInterrupt):
            raise
        traceback.print_exc(file=log)
        return 1
    finally:
        gc.collect()
        if "torch" in sys.modules and sys.modules["torch"].cuda.is_initialized():
            sys.modules["torch"].cuda.empty_cache()


def run_steps(name: str, show: bool, always: bool) -> str:
    for step, argv, _ in steps(name):
        stamp = STAMPS / name / f"{step.replace(' ', '_')}.json"
        why = "all steps were asked for" if always else due(name, step)
        if not why:
            continue
        if show:
            tell(f"{name}: {step} has to run, because {why}. The later steps may follow.")
            return ""
        t = time.time()
        log = stamp.with_suffix(".log")
        log.parent.mkdir(parents=True, exist_ok=True)
        # The last step writes a table that all garments share.
        with alone("game") if step == "game" else open(os.devnull), open(log, "w", encoding="utf-8") as f:
            if name in weapons():       # they have their own folder and modules
                code = subprocess.run([sys.executable, str(HERE / "rebuild.py"), "--step", str(stamp), *argv], cwd=(HERE / argv[0]).parent, stdout=f, stderr=subprocess.STDOUT,
                                      env=os.environ | {"PYTHONUTF8": "1"}).returncode
            else:
                code = run_here(argv, stamp, f)
        if code:
            stamp.unlink(missing_ok=True)
            tell(f"{name}: {step} FAILED. The end of {log}:\n" + "\n".join(log.read_text(encoding="utf-8", errors="replace").splitlines()[-6:]))
            return f"{step} failed"
        tell(f"{name}: {step} took {time.time() - t:.0f} s, because {why}")
    # The check of a weapon is a step that fails when a limit is broken.
    if show or name in weapons() or "check" not in [step for step, _, _ in steps(name)]:
        return ""
    check = json.loads((BUILD / name / "check.json").read_text(encoding="utf-8"))
    bad = [f"{a} {b}: {over(name, a, check[f'{a} {b}'])} of {check[f'{a} {b}']['of']} over the limit" for b in LEVELS for a in ("bodies", "clips") if over(name, a, check[f"{a} {b}"])]
    bad += [f"{k}: an inner layer comes through in {x['layers_over']} of {x['of']}" for k, x in check.items() if x.get("layers_over")]
    bad += [f"{check['leaves']['over']} parts float in front of the part that they sit on"] if check.get("leaves", {}).get("over") else []
    bad += [f"{check['plates']['over']} stiff plates stand off the body or grow too much"] if check.get("plates", {}).get("over") else []
    if any(step == "cloth" for step, _, _ in steps(name)):
        cloth = json.loads((BUILD / name / "cloth_check.json").read_text(encoding="utf-8"))
        left = cloth_faults(name, cloth)
        bad += [f"cloth: {len(left)} numbers over the limit"] if left else []
    return "; ".join(bad)


def over(name: str, what: str, c: dict) -> int:
    """How many frames of the test `check` are over the limit, without those that the owner accepted for a clip (`cloth_accepted.json`)."""
    fine = json.loads((HERE / "cloth_accepted.json").read_text(encoding="utf-8")).get(name, {}) if what == "clips" else {}
    # A row has the name of the clip with the time, the skin that shows and the holes, as parts of the picture.
    return c["over"] - sum(0.001 < r[1] + r[2] <= fine.get(r[0].rsplit(" ", 1)[0], 0) / 100 for r in c["rows"])


def cloth_faults(name: str, cloth: dict) -> list:
    """What the test of the moving cloth found over its limits, without what the owner accepted since the test (`cloth_accepted.json`)."""
    fine = json.loads((HERE / "cloth_accepted.json").read_text(encoding="utf-8")).get(name, {})

    def accepted(words: str) -> bool:
        seen = re.match(r"(.+) at \d+: ([\d.]+) % of the picture shows ", words)
        slow = re.match(r".+: ([\d.]+) ms for a picture$", words)
        return bool(seen and float(seen[2]) <= fine.get(seen[1], 0) or slow and float(slow[1]) <= fine.get("ms", 0))

    return [w for w in cloth["wrong"] if not accepted(w)]


def main() -> int:
    if len(sys.argv) > 1 and sys.argv[1] == "--step":
        watch = Watch()
        watch.pictures()
        watch.run(sys.argv[3:], Path(sys.argv[2]))
        return 0
    global UNTIL
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("names", nargs="*")
    p.add_argument("--show", action="store_true")
    p.add_argument("--all", action="store_true")
    p.add_argument("--weapons", action="store_true")
    p.add_argument("--same", nargs="+", metavar="PROGRAM")
    p.add_argument("--body", type=Path)
    p.add_argument("--mod", type=Path)
    p.add_argument("--add", action="store_true")
    p.add_argument("--jobs", type=int, default=2)
    p.add_argument("--inside", action="store_true", help=argparse.SUPPRESS)
    p.add_argument("--until", default=UNTIL, choices=ORDER)
    a = p.parse_args()
    UNTIL = a.until
    if a.inside:
        if a.names[0] not in weapons():
            no_hang(a.names[0])
        return bool(one(a.names[0], False, a.all))
    names = a.names or [*garments(), *(weapons() if a.weapons else ())]
    if not a.names and not a.weapons:
        print(f"{len(weapons())} weapons and masks are finished and keep their files. `--weapons` builds them too.")
    if a.same:
        same([n for n in names if n not in weapons()], a.same)
        return 0
    if a.body:
        take_body(a.body, a.mod, a.add, a.show)
    fresh_body(a.show)
    fresh_poses(names, a.show)
    with ThreadPoolExecutor(a.jobs) as pool:
        wrong = [n for n, bad in zip(names, pool.map(lambda n: queued(n, a.show, a.all), names)) if bad]
        # A woman's garment takes colours from the man's one. When both ran at the same time, she may have read his old ones, or failed because
        # his looks were not ready.
        again = [n for n in names if n not in wrong or n.endswith("_f") and f"{n[:-2]}_m" in names]
        late = [] if a.show else [n for n in again if any(due(n, step) for step, _, _ in steps(n))]
        wrong = [n for n in wrong if n not in late] + [n for n, bad in zip(late, pool.map(lambda n: queued(n, False, False), late)) if bad]
    if not a.show:
        print(f"{len(names) - len(wrong)} of {len(names)} designs are up to date and pass their tests{f', up to the step `{UNTIL}`' if UNTIL != ORDER[-1] else ''}")
    return bool(wrong)


if __name__ == "__main__":
    sys.exit(main())
