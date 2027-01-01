"""Builds garments and takes pictures of them on a Google Colab machine with a graphics card, so that nobody waits for the graphics card of
this computer.

    python far.py up mac-gear-1-gpu                     starts a session and gives it the shared files
    python far.py rebuild h_m h_f g_m                   builds these garments on the session that `up` has started
    python far.py rebuild h_m --session mac-gear-1-gpu  builds on this session only
    python far.py rebuild h_m --all                     runs every step again
    python far.py up mac-gear-1-gpu --pictures          starts a session that only takes pictures
    python far.py pictures h_02 h_03 g --original       takes the pictures of `finish.py <row> --original` for many rows. `g` means all rows of g
    python far.py pictures h_01 g_01                    does the work of `finish.py <row>`, with the pictures from Colab
    python far.py pictures --list mod female shots.lst out      does the work of `shoot3.py mod female shots.lst out`
    python far.py try job.sh --send a.py b.json --out x  runs a small job of your own there, see `attempt`
    python far.py up mac-gear-cpu --gpu none            starts a session without a graphics card, for `try` and for the steps up to `check`
    python far.py give e_m e_f --session mac-gear-cpu   sends the files of these garments for `try`, and builds nothing
    python far.py down mac-gear-1-gpu                   stops a session. A session costs compute units until it is stopped
    python far.py status                                shows the sessions and the compute units

`rebuild` sends the files that have changed, runs `rebuild.py` there, shows its output and brings the results back. After that
`rebuild.py --show` finds nothing to do on this computer. A session builds several garments at the same time. Several sessions share the garments, but
the owner's account allows only one session with a graphics card at the moment.

The files travel through the private folder `kjk-colab/gear` on the owner's Google Drive, because a direct transfer is many times slower.
One packed copy of the shared files stays there for new sessions. All other files there are deleted as soon as they have arrived.
The `kjk-colab` skill holds the sign-ins that this program uses. README.md tells what a session costs and how long the steps take.
"""
from __future__ import annotations

import argparse
import base64
import contextlib
import hashlib
import http.client
import importlib
import json
import os
import queue
import re
import shutil
import subprocess
import sys
import tarfile
import threading
import time
import urllib.error
import urllib.request
import uuid
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

E = "tools/mpfb_mannequin/work_mpfb/equipment"           # the data folder of the equipment tools, seen from the repository
W = "tools/mpfb_mannequin/work_mpfb"
TABLE = f"{E}/mod_remade/mpfb_gear/equipment.json"          # which item of the games is which garment. All garments share it
GAMES = {"k1": "swkotor", "tsl": "Knights of the Old Republic II"}
API = "https://www.googleapis.com"
PART = 64 << 20
PAUSE = 4                  # how many seconds a run waits before it asks the Colab machine for news again
QUIET = 60                 # after how many seconds without an answer a connection counts as broken
TRIES = 3                  # how many small jobs of `try` run on a Colab machine at the same time
WAIT = 900                 # how many seconds a request to Drive is tried again
ROOM = 4e9                 # the free space in bytes that a run needs on the disk of this computer


def number(path: Path) -> str:
    """The contents of a file as a short number. For everything but Python files this is the number that `rebuild.py` uses."""
    with open(path, "rb") as f:
        return hashlib.file_digest(f, lambda: hashlib.blake2b(digest_size=10)).hexdigest()


class Numbers:
    """The numbers of files. A file with the same time and size as before is not read again."""

    def __init__(self, path: Path) -> None:
        self.path, self.known = path, {}
        if path.is_file():
            self.known = json.loads(path.read_text(encoding="utf-8"))

    def of(self, path: Path) -> str:
        s = path.stat()
        at = [s.st_mtime_ns, s.st_size]
        old = self.known.get(str(path))
        if old and old[:2] == at:
            return old[2]
        self.known[str(path)] = [*at, number(path)]
        return self.known[str(path)][2]

    def save(self) -> None:
        self.path.parent.mkdir(parents=True, exist_ok=True)
        new = self.path.with_name(f"{self.path.name}.{os.getpid()}.new")
        new.write_text(json.dumps(self.known), encoding="utf-8")
        new.replace(self.path)


def override(game: Path) -> dict:
    """The files that patches and mods have put into an installed game, with the number of their contents."""
    return {p.name.lower(): number(p) for top in game.iterdir() if top.name.lower() == "override" for p in top.rglob("*") if p.is_file()}


def owner(rel: str, garments: list[str]) -> str:
    """The garment that a file belongs to, or nothing for a shared file. `rel` is the place of the file in the repository."""
    name = ""
    for start in (f"{E}/build/", f"{E}/stamps/"):
        if rel.startswith(start):
            name = rel[len(start):].split("/")[0]
    if rel.startswith("tools/equipment/outfits/looks/"):
        name = Path(rel).stem
    if rel.startswith(f"{E}/mod_remade/"):
        # The names of these files are given by `names` in to_game.py.
        m = re.match(r"(?:kotor_([a-z0-9]+)_([mf])\.|kotor([a-z0-9]+?)([mf])(?:_lod\d|\d)?(?:_[a-z]+)?\.|k([a-z0-9]+?)([mf])_\w+\.)", Path(rel).name)
        name = "_".join(x for x in m.groups() if x) if m else ""
    return name if name in garments else ""


# ------------------------------------------------ Google Drive, used on both sides


def drive(token: str, method: str, url: str, data=None, wait: float = WAIT, **headers):
    """One request. Google often refuses all requests for a part of a minute, because all users of rclone share one limit. A new try each second
    gets through sooner than a longer wait."""
    began = time.time()
    while True:
        try:
            return urllib.request.urlopen(urllib.request.Request(url if url.startswith("http") else API + url, data=data, method=method, headers={"Authorization": f"Bearer {token}", **headers}), timeout=120)
        except urllib.error.HTTPError as e:
            text = e.read().decode("utf-8", "replace")
            if e.code not in (403, 429, 500, 502, 503, 504) or "storageQuota" in text or time.time() - began >= wait:
                raise RuntimeError(f"Google Drive answered {e.code}: {text[:300]}") from e
        except (urllib.error.URLError, ConnectionError, TimeoutError):
            if time.time() - began >= wait:
                raise
        time.sleep(1)


def put(token: str, folder: str, path: Path) -> list[str]:
    """Sends a file to Drive as several files and gives their numbers there. Google often refuses an upload at its end, and then never takes
    this upload any more. So the parts are small, and a refused part begins again as a new upload."""

    def part(at: int) -> str:
        with open(path, "rb") as f:
            f.seek(at)
            data = f.read(PART)
        began = time.time()
        while True:
            r = drive(token, "POST", "/upload/drive/v3/files?uploadType=resumable&fields=id", json.dumps({"name": f"{path.name}.{at // PART}", "parents": [folder]}).encode(), **{"Content-Type": "application/json", "X-Upload-Content-Length": str(len(data))})
            try:
                return json.load(drive(token, "PUT", r.headers["Location"], data, 0))["id"]
            except (RuntimeError, OSError, ValueError):
                if time.time() - began > WAIT:
                    raise

    with ThreadPoolExecutor(4) as pool:
        return list(pool.map(part, range(0, path.stat().st_size, PART)))


def get(token: str, files: list[str], path: Path) -> None:
    """Fetches the parts of a file."""

    def part(i: int) -> None:
        for _ in range(4):
            try:
                with drive(token, "GET", f"/drive/v3/files/{files[i]}?alt=media") as r, open(path, "r+b") as f:
                    f.seek(i * PART)
                    shutil.copyfileobj(r, f, 1 << 20)
                    if f.tell() - i * PART == int(r.headers.get("Content-Length", -1)):
                        return
            except (OSError, http.client.HTTPException) as e:
                print(f"The download broke off and starts again: {e}", flush=True)
        raise RuntimeError(f"{path.name} did not arrive complete")

    path.write_bytes(b"")
    with ThreadPoolExecutor(4) as pool:
        list(pool.map(part, range(len(files))))


def drop(token: str, files: list[str]) -> None:
    """Deletes our own files on Drive."""
    for file in files:
        try:
            drive(token, "DELETE", f"/drive/v3/files/{file}")
        except RuntimeError as e:
            print(f"A file stayed on Drive in kjk-colab/gear: {str(e)[:100]}", flush=True)


# ------------------------------------------------ the side of the Colab machine

ROOT = Path("/content/gear")
HOME, PYTHON = ROOT / "kjk", ROOT / "venv/bin/python"
STORE, STUDIO = ROOT / "store", ROOT / "studio"          # the files of mods, each under the number of its contents, and the Studio program
WINE = "/usr/lib/wine/wine64"
CARD = Path("/usr/lib64-nvidia/libEGL_nvidia.so.0").exists()          # a machine without a graphics card does the same work on its processor
# The same versions as in the environment on the PC.
PACKAGES = ["numpy==2.5.5", "scipy==1.18.1", "pillow==13.0.0", "opencv-python-headless==5.1.0.95", "scikit-image==0.26.0", "trimesh==5.2.6", "shapely==2.2.0", "rtree==1.4.1", "xatlas==0.0.11",
            "meshoptimizer==0.2.30a0", "moderngl==5.13.0", "mapbox_earcut==2.1.0", "networkx==3.7", "cupy-cuda12x==14.3.0", "numba==0.68.1"]
TORCH = "torch==2.14.1"
REMESHER = "gpytoolbox==0.3.8"           # sheets.py finds it in a folder of its own
# The test of moving cloth plays clips out of the installed games. The games are not sent, so this step runs on the PC.
AT_HOME = "cloth",
# These steps take very long without a graphics card. A machine that has none leaves them out. The test draws on processor cores, so it runs everywhere.
DRAWING = "looks", "paint", "maps", "game"
# These steps need up to 7 GB of video memory. Two of them fit on a card with 15 GB, three on one with 22 GB, and the others wait for their turn.
HUNGRY = "overpaint.py", "maps.py"
# Starts rebuild.py on Linux without a change in the garment tools: file locks, OpenGL without a screen, and Windows programs through wine.
INSIDE = f"""
import fcntl, subprocess, sys, types
import moderngl
new, start = moderngl.create_standalone_context, subprocess.Popen.__init__
moderngl.create_standalone_context = lambda *a, **k: new(*a, **{{"backend": "egl", **k}})
def run(self, args, *a, **k):
    start(self, ["{WINE}", *map(str, args)] if isinstance(args, (list, tuple)) and str(args[0]).endswith(".exe") else args, *a, **k)
subprocess.Popen.__init__ = run
sys.modules["msvcrt"] = types.SimpleNamespace(LK_NBLCK=2, locking=lambda file, mode, count: fcntl.lockf(file, fcntl.LOCK_EX | fcntl.LOCK_NB, count))
import rebuild
del sys.modules["msvcrt"]          # other libraries take this module for a sign of Windows
steps = rebuild.steps
import os
rebuild.steps = lambda name: [x for x in steps(name) if x[0] not in {AT_HOME if CARD else AT_HOME + DRAWING} and x[0] not in os.environ.get("WITHOUT", "").split()]
alone = rebuild.run_here
def shared(argv, stamp, log):
    if argv[0] not in {HUNGRY}:
        return alone(argv, stamp, log)
    import os, torch
    if not torch.cuda.is_available():
        return alone(argv, stamp, log)
    sys.path.append("{ROOT.as_posix()}")
    import far
    fit = max(1, int(torch.cuda.mem_get_info()[1] / 7.3e9))
    with far.place(fit, "hungry"):
        # With a limit, PyTorch gives unused memory back before it asks for more. A second try goes without the limit.
        torch.cuda.set_per_process_memory_fraction(0.92 / fit if os.environ.get("TRY", "1") == "1" else 1.0)
        try:
            return alone(argv, stamp, log)
        finally:
            torch.cuda.set_per_process_memory_fraction(1.0)
rebuild.run_here = shared
sys.exit(rebuild.main())
"""


def shell(text: str) -> None:
    r = subprocess.run(["bash", "-c", text], capture_output=True, text=True)
    if r.returncode:
        raise SystemExit(f"A command failed on the Colab machine: {text[:200]}\n{(r.stdout + r.stderr)[-1500:]}")


def unpack(token: str, files: list[str], to: Path = HOME, leave=lambda rel: False) -> None:
    """Fetches a pack and puts its files in their places. A file stays as it is when `leave` says so."""
    part = ROOT / f"{files[0]}.tar"
    get(token, files, part)
    with tarfile.open(part) as t:
        t.extractall(to, [m for m in t if not leave(m.name)], filter="tar")
    part.unlink()


def busy() -> set:
    """The garments that other runs on this machine are working on. Nobody may put older files in the places of theirs."""
    out = set()
    for p in (ROOT / "busy").glob("*"):
        try:
            pid = p.read_text()
        except OSError:
            continue
        if pid != str(os.getpid()) and Path(f"/proc/{pid}").exists():
            out.add(p.name)
    return out


def swap_studio(tar: Path) -> None:
    """Puts a new Studio program in the place of the old one. A run that takes pictures at this moment keeps the old program until its end, and
    no run finds half a file. Linux does not let anyone write into a program that runs."""
    new = ROOT / f"new-{uuid.uuid4().hex[:8]}"
    with tarfile.open(tar) as t:
        t.extractall(new, filter="tar")
    STUDIO.mkdir(exist_ok=True)
    os.replace(new / "studio/kjk-studio.exe", STUDIO / "kjk-studio.exe")
    shutil.rmtree(new)


def machine() -> dict:
    card, video = "", 0
    if CARD:
        card, video = subprocess.run(["nvidia-smi", "--query-gpu=name,memory.total", "--format=csv,noheader,nounits"], capture_output=True, text=True).stdout.strip().split(", ")
    return {"card": card, "video": round(int(video) / 1024), "cores": os.cpu_count(), "memory": round(os.sysconf("SC_PAGE_SIZE") * os.sysconf("SC_PHYS_PAGES") / 2**30)}


@contextlib.contextmanager
def place(places: int, kind: str = "places"):
    """Holds one of the places on the graphics card. All runs of this program on the machine share them."""
    import fcntl

    (ROOT / kind).mkdir(parents=True, exist_ok=True)
    time.sleep(1.5)            # whoever has just given a place back comes after the ones that already wait
    while True:
        for i in range(places):
            with open(ROOT / kind / str(i), "w") as f:
                try:
                    fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
                except BlockingIOError:
                    continue
                yield
                return
        time.sleep(0.5)


def there_up(spec: dict) -> dict:
    """Makes a new machine ready. All parts run at the same time."""
    HOME.mkdir(parents=True, exist_ok=True)
    began, wrong = time.time(), []

    def part(name: str, go) -> None:
        try:
            go()
            print(f"  {name} ready after {time.time() - began:.0f} s", flush=True)
        except BaseException as e:  # noqa: BLE001
            wrong.append(f"{name}: {e}")

    def packages() -> None:
        shell(f"uv venv -q --allow-existing --python 3.12 {ROOT}/venv && export UV_HTTP_TIMEOUT=200 && uv pip install -q --python {PYTHON} {TORCH} --index-url https://download.pytorch.org/whl/{'cu126' if CARD else 'cpu'}"
              f" && uv pip install -q --python {PYTHON} {' '.join(PACKAGES)} && uv pip install -q --python {PYTHON} --no-deps --target {HOME / E / 'lib'} {REMESHER}")

    def programs() -> None:
        shell("export DEBIAN_FRONTEND=noninteractive; apt-get update -qq; apt-get install -y -qq --no-install-recommends wine64" + ("" if CARD else " libegl1 libegl-mesa0 libgl1-mesa-dri libgles2"))
        shell(f"export WINEDEBUG=-all WINEPREFIX={ROOT}/wine; {WINE} wineboot -i")
        if not CARD:
            return
        folder = Path("/usr/share/glvnd/egl_vendor.d")
        folder.mkdir(parents=True, exist_ok=True)
        (folder / "10_nvidia.json").write_text('{"file_format_version":"1.0.0","ICD":{"library_path":"/usr/lib64-nvidia/libEGL_nvidia.so.0"}}')

    jobs = [threading.Thread(target=part, args=a) for a in (("Python packages", packages), ("wine and OpenGL", programs), ("shared files", lambda: unpack(spec["token"], spec["pack"])))]
    for j in jobs:
        j.start()
    for j in jobs:
        j.join()
    if wrong:
        raise SystemExit("\n".join(wrong))
    return machine()


def tree(numbers: Numbers) -> dict:
    """All data files on this machine that a step may have made."""
    found = {}
    for top in (HOME / E, HOME / "tools/equipment/outfits/looks"):
        for p in top.rglob("*"):
            rel = p.relative_to(HOME).as_posix()
            if p.is_file() and p.name not in ("lock", "opening", "known.json") and ".new" not in p.name and "__pycache__" not in rel:
                found[rel] = numbers.of(p)
    return found


def there_rebuild(spec: dict) -> dict:
    """Takes the new files and runs rebuild.py for several garments at the same time. Everything that a garment has changed is sent back as
    soon as the garment is finished."""
    began = time.time()
    garments = sorted({p.stem for p in (HOME / "tools/equipment/outfits").glob("*_[mf].json")} | set(spec["names"]))
    # Another run may have found new looks for its garment just now. This computer sent its older ones along, because it does not know them yet.
    others = lambda rel: (HOME / rel).is_file() and owner(rel, garments) in busy() - set(spec["names"])  # noqa: E731
    if spec["send"]:
        unpack(spec["token"], spec["send"], leave=others)
    for rel in spec["gone"]:
        if not others(rel):
            (HOME / rel).unlink(missing_ok=True)
    numbers = Numbers(ROOT / "numbers.json")
    # Many runs write files at the same time. A file of a design that this run has nothing to do with may be a little older or newer, and so
    # may the table that all garments share. The run of the other garment sends its own files again.
    designs = {n.rpartition("_")[0] for n in spec["names"]}

    def strange(rel: str) -> bool:
        p = Path(rel)
        whose = owner(rel, garments) or (p.stem if p.parent.name == "outfits" and p.stem in garments else "")
        return rel == TABLE or bool(whose) and whose.rpartition("_")[0] not in designs

    lost = [rel for rel, n in spec["want"].items() if not (HOME / rel).is_file() or numbers.of(HOME / rel) != n and not others(rel) and not strange(rel)]
    if lost:
        return {"lost": lost}
    (ROOT / "busy").mkdir(exist_ok=True)
    for name in spec["names"]:
        (ROOT / "busy" / name).write_text(str(os.getpid()))
    before, told, lock = tree(numbers), set(), threading.Lock()
    # A run that was stopped may have left files here that never reached the other computer. A new run would take them for known ones and
    # leave them out of its results.
    for rel in [rel for rel in before if rel not in spec["want"] and owner(rel, garments) in spec["names"]]:
        (HOME / rel).unlink()
        del before[rel]
    print(f"  files ready after {time.time() - began:.0f} s", flush=True)
    env = os.environ | {"GPUQ_HELD": "1", "PYTHONUTF8": "1", "WINEDEBUG": "-all", "WINEPREFIX": str(ROOT / "wine"), "LD_LIBRARY_PATH": "/usr/lib64-nvidia", "PYTHONPATH": str(HOME / "tools/equipment")}
    env.pop("MPLBACKEND", None)
    env["WITHOUT"] = " ".join(spec.get("without", ()))

    def run(name: str) -> None:
        with place(spec["at_once"]):
            steps(name)

    def steps(name: str) -> None:
        t = time.time()
        cmd, more = [str(PYTHON), "-u", "-c", INSIDE, name, "--inside"], ["--all"] if name in spec["all"] else []
        for n in range(1, 9):
            code = subprocess.run([*cmd, *more], cwd=HOME / "tools/equipment", env=env | {"TRY": str(n)}, stderr=subprocess.STDOUT).returncode
            logs = sorted((HOME / E / "stamps" / name).glob("*.log"), key=os.path.getmtime)
            if not code or not logs or "OutOfMemoryError" not in logs[-1].read_text(encoding="utf-8", errors="replace"):
                break
            # Another garment holds the memory for the length of one step, which is up to a few minutes.
            print(f"{name}: the graphics card was full, so this step runs again in {20 * n} s", flush=True)
            time.sleep(20 * n)
            more = []
        got = {"name": name, "code": code, "seconds": round(time.time() - t), "files": [], "tar": str(ROOT / f"back-{name}-{spec['id']}.tar")}
        out = Path(got["tar"])
        with lock:
            after = tree(numbers)
            new = {rel: n for rel, n in after.items() if before.get(rel) != n and (owner(rel, garments) == name or not owner(rel, garments) and (rel, n) not in told)}
            told.update(x for x in new.items() if x[0] != TABLE)
            got["shared"] = {rel: n for rel, n in after.items() if before.get(rel) != n and rel != TABLE and not owner(rel, garments)}
            got["gone"] = [rel for rel in before if owner(rel, garments) == name and rel not in after]
            with tarfile.open(out, "w") as t:
                for rel in new:
                    t.add(HOME / rel, rel)
            (ROOT / "busy" / name).unlink(missing_ok=True)
        got |= {"new": new, "bytes": out.stat().st_size}
        try:
            got["files"] = put(spec["token"], spec["folder"], out)
            out.unlink()
        except RuntimeError as e:            # the key to Drive lasts for an hour, and this computer cannot make a new one
            print(f"{name}: the results wait for a new key to Drive. {str(e)[:100]}", flush=True)
        with lock:
            print("@@" + json.dumps(got), flush=True)

    with ThreadPoolExecutor(spec["at_once"]) as pool:
        list(pool.map(run, spec["names"]))
    numbers.save()
    return {}


def there_put(spec: dict) -> dict:
    """Sends results back that could not be sent before."""
    out = Path(spec["tar"])
    files = put(spec["token"], spec["folder"], out)
    out.unlink()
    return {"files": files}


def there_compile(spec: dict) -> dict:
    """Builds Studio from the code that `kjk-colab sync` has put on this machine. Drive keeps the program for the next machines."""
    log, began = ROOT / "compile.txt", time.time()
    with open(log, "w") as f:
        code = subprocess.run(["bash", "-c", "source /content/env.sh && cd /content/kjk && kjk-apply-gpu-patch && cargo build --release -p studio"], stdout=f, stderr=subprocess.STDOUT).returncode
    if code:
        raise SystemExit("Studio was not built.\n" + "\n".join(log.read_text(encoding="utf-8", errors="replace").splitlines()[-30:]))
    print(f"  Studio is built after {time.time() - began:.0f} s", flush=True)
    out = ROOT / f"studio-{spec['id']}.tar"
    with tarfile.open(out, "w") as t:
        # shoot3.py starts a program with this name on every computer.
        t.add("/content/kjk/target/release/kjk-studio", "studio/kjk-studio.exe")
    files = put(spec["token"], spec["folder"], out)
    swap_studio(out)
    out.unlink()
    return {"files": files} | there_studio(spec)


def there_studio(spec: dict) -> dict:
    """Fetches the Studio program, if this machine does not have it, and looks whether the machine can take pictures."""
    if spec.get("program"):
        part = ROOT / f"studio-{uuid.uuid4().hex[:8]}.tar"
        get(spec["token"], spec["program"], part)
        swap_studio(part)
        part.unlink()
    wrong = [p for p in ("/content/env.sh", "/etc/vulkan/icd.d/nvidia_icd.json", "/content/games/steamapps/common", STUDIO / "kjk-studio.exe") if not Path(p).exists()]
    if wrong:
        raise SystemExit(f"This machine cannot take pictures, because this is missing: {', '.join(map(str, wrong))}")
    games = Path("/content/games/steamapps/common")
    return machine() | {"games": {game: override(games / name) for game, name in GAMES.items()}}


def there_pictures(spec: dict) -> dict:
    """Takes pictures with Studio. Each job is one run of Studio, and several of them work at the same time."""
    from PIL import Image

    if spec["send"]:
        unpack(spec["token"], spec["send"], ROOT)
    lost = sorted({n for j in spec["jobs"] for n in [spec["shoot"], *j["mod"].values()] if not (STORE / n).is_file()})
    if lost:
        return {"lost": lost}
    top, done = ROOT / "pictures" / spec["id"], queue.Queue()
    top.mkdir(parents=True)
    os.link(STORE / spec["shoot"], top / "shoot3.py")

    def run(at: int) -> None:
        job, box = spec["jobs"][at], top / str(at)
        try:
            with place(spec["at_once"]):
                why, seconds = take(job, box)
        except Exception as e:  # noqa: BLE001
            why, seconds = repr(e), 0
        print(f"  {job['name']}: " + ("NOT TAKEN" if why else f"{len(job['pictures'])} pictures in {seconds:.0f} s"), flush=True)
        done.put({"at": at, "why": why})

    def take(job: dict, box: Path) -> tuple[str, float]:
        for rel, n in job["mod"].items():
            to = box / "mod" / rel
            to.parent.mkdir(parents=True, exist_ok=True)
            os.link(STORE / n, to)
        out, lst = box / "out", box / "list.lst"
        out.mkdir(parents=True, exist_ok=True)
        lst.write_text(job["list"], encoding="utf-8")
        text = f'source /content/env.sh; exec python3 {top}/shoot3.py "$@"'
        for _ in range(3):           # Studio sometimes closes by itself
            began = time.time()
            r = subprocess.run(["bash", "-c", text, "shoot", str(box / "mod") if job["mod"] else "-", job["sex"], str(lst), str(out), "--game", job["game"], "--bin", str(STUDIO)], env=os.environ | {"SHOT_SIZE": job["size"]}, capture_output=True, text=True)
            missing = [n for n in job["pictures"] if not (out / f"{n}.png").is_file()]
            refused = [x for x in r.stdout.splitlines() if x.startswith("NOT OK")]
            if refused or not (r.returncode or missing):
                break
        if not job["row"]:           # somebody who gives a list reads the answers of its commands, and decides whether a refused one matters
            print(f"{job['name']}:\n{r.stdout[-6000:].rstrip()}", flush=True)
            refused = []
        if refused or r.returncode or missing:
            logs = [re.sub(r"\x1b\[[0-9;]*m", "", p.read_text(encoding="utf-8", errors="replace")) for p in out.glob("_*/log.txt")]
            cause = [x[x.rindex("panicked at"):][:300] if "panicked at" in x else x[-600:] for x in logs[-1:]]
            return "\n    ".join([*refused, *(["missing: " + ", ".join(missing)] if missing else []), *r.stderr.strip().splitlines()[-1:], *cause]), 0
        # Studio does not compress its pictures. This makes them seven times smaller and changes no point of them.
        for n in job["pictures"]:
            Image.open(out / f"{n}.png").save(box / f"{n}.png", compress_level=6)
        return "", time.time() - began

    def ship() -> None:
        """Sends everything back that is finished, again and again."""
        left = len(spec["jobs"])
        while left:
            ready = [done.get()]
            while not done.empty():
                ready.append(done.get())
            left -= len(ready)
            tar, good = ROOT / f"pictures-{spec['id']}-{left}.tar", [x["at"] for x in ready if not x["why"]]
            files = []
            try:
                if good:
                    with tarfile.open(tar, "w") as t:
                        for at in good:
                            for n in spec["jobs"][at]["pictures"]:
                                t.add(top / str(at) / f"{n}.png", f"{at}/{n}.png")
                    files = put(spec["token"], spec["folder"], tar)
                    tar.unlink()
            except (OSError, RuntimeError) as e:
                ready = [{"at": x["at"], "why": x["why"] or f"the pictures could not be sent back: {str(e)[:200]}"} for x in ready]
            print("@@" + json.dumps({"ready": ready, "files": files}), flush=True)

    with ThreadPoolExecutor(spec["at_once"] + 1) as pool:
        back = pool.submit(ship)
        list(pool.map(run, range(len(spec["jobs"]))))
        back.result()
    shutil.rmtree(top, ignore_errors=True)
    return {}


def there_try(spec: dict) -> dict:
    """Runs a small job in a folder of its own. It sees the files of the last `rebuild`, and only the files in `out` are sent back."""
    box, tools = ROOT / "trials" / spec["id"], HOME / "tools" / f"try-{spec['id']}"
    (box / "out").mkdir(parents=True)
    # The job gets a copy of the tools. It lies beside the real ones, because the tools find all their data from the place where they lie.
    shutil.copytree(HOME / "tools/equipment", tools, ignore=shutil.ignore_patterns("__pycache__"))
    for name, data in spec["tools"].items():
        (tools / name).parent.mkdir(parents=True, exist_ok=True)
        (tools / name).write_bytes(base64.b64decode(data))
    for name, data in spec["files"].items():
        for path in [box / name] + [x / name for x in (tools, tools / "outfits") if (x / name).is_file()]:
            path.write_bytes(base64.b64decode(data))
    env = os.environ | {"PYTHONUTF8": "1", "WINEDEBUG": "-all", "WINEPREFIX": str(ROOT / "wine"), "LD_LIBRARY_PATH": "/usr/lib64-nvidia", "TOOLS": str(tools), "EQ": str(HOME / E), "PYTHONPATH": str(tools), "PATH": f"{PYTHON.parent}:{os.environ['PATH']}", "EQUIPMENT_BUILD": str(box / "build"), "OMP_NUM_THREADS": "1", "OPENBLAS_NUM_THREADS": "1"}
    env.pop("MPLBACKEND", None)
    with place(TRIES if CARD else 5, "try"):          # the larger number is for a machine that does nothing else
        code = subprocess.run(["bash", spec["job"]], cwd=box, env=env, stderr=subprocess.STDOUT).returncode
    tar, some = ROOT / f"try-{spec['id']}.tar", any((box / "out").iterdir())
    if some:
        with tarfile.open(tar, "w") as t:
            t.add(box / "out", ".")
    shutil.rmtree(box)
    shutil.rmtree(tools)
    if not some:
        return {"code": code, "files": []}
    try:
        files = put(spec["token"], spec["folder"], tar)
        tar.unlink()
        return {"code": code, "files": files}
    except RuntimeError as e:                 # the key to Drive lasts for an hour, and a job may wait longer for its place
        print(f"The results wait for a new key to Drive. {str(e)[:100]}", flush=True)
        return {"code": code, "files": [], "tar": str(tar)}


def there(what: str, job: str) -> None:
    """The part of this program that runs on the Colab machine. The answer is the last line of the output."""
    path = ROOT / f"{job}.json"
    spec = json.loads(path.read_text(encoding="utf-8"))
    path.unlink()               # it holds the key to Drive
    print("@@" + json.dumps({"last": True} | {"up": there_up, "rebuild": there_rebuild, "put": there_put, "compile": there_compile, "studio": there_studio, "pictures": there_pictures, "try": there_try}[what](spec)), flush=True)


# What the kernel of the Colab machine runs. The work goes on by itself, and each turn only fetches the new lines of its log. Our lines begin
# with a stroke. The kernel runs one text at a time, so a turn has to be short: other runs of this program want to ask too. When a connection
# breaks before the first answer, the same text runs again. It does not start the work a second time.
START = """
import base64, os, subprocess
log = '/content/gear/{job}.log'
os.makedirs('/content/gear', exist_ok=True)
if not os.path.exists(log):
    open(log, 'w').close()
    open('/content/gear/far-{job}.py', 'wb').write(base64.b64decode('{me}'))
    with open('/content/gear/{job}.json', 'w', opener=lambda p, f: os.open(p, f, 0o600)) as f:
        f.write(base64.b64decode('{spec}').decode())
    subprocess.Popen(['bash', '-c', 'python3 -u /content/gear/far-{job}.py there {what} {job} >> ' + log + ' 2>&1; rm /content/gear/far-{job}.py; touch ' + log + '.done'], start_new_session=True, stdin=subprocess.DEVNULL)
"""
NEWS = """
import os
log = '/content/gear/{job}.log'
end = os.path.exists(log + '.done')
lines = open(log, encoding='utf-8', errors='replace').read().split('\\n')
last = lines.pop()
for x in lines[{seen}:] + ([last] if end and last else []):
    print('|' + x.rstrip(), flush=True)
print('|@@{{"end": true}}' if end else '|@@{{"more": true}}', flush=True)
"""


# ------------------------------------------------ the side of this computer

if os.name == "nt":
    import msvcrt

HERE = Path(__file__).resolve().parent
_say = threading.Lock()


def say(text: str) -> None:
    with _say:
        print(text, flush=True)


class Side:
    """Everything that this computer knows about the garments and the sessions."""

    def __init__(self) -> None:
        import rebuild

        self.r = rebuild
        self.folder = rebuild.EQ / "far"
        self.folder.mkdir(exist_ok=True)
        self.tmp = rebuild.BUILD.parent / "far/tmp"
        self.tmp.mkdir(parents=True, exist_ok=True)
        self.numbers = Numbers(self.folder / "numbers.json")
        # Another build folder for trials (EQUIPMENT_BUILD) has its own place here, but not on the Colab machine.
        self.spots = ((f"{E}/build/", rebuild.BUILD), (f"{E}/stamps/", rebuild.STAMPS), (f"{E}/mod_remade/", rebuild.MOD))
        # The data folder of a checkout may be a link to that of another one.
        self.tops = [(start, top) for start, folder in (*self.spots, (f"{W}/", rebuild.WORK), ("", rebuild.REPO)) for top in dict.fromkeys((folder, folder.resolve()))]
        self.lock = threading.RLock()
        self._drive = None
        self._sweep = ThreadPoolExecutor(8)

    # ---- names of files

    def here(self, rel: str) -> Path:
        for start, folder in self.spots:
            if rel.startswith(start):
                return folder / rel[len(start):]
        return self.r.REPO / rel

    def rel(self, p) -> str:
        """The name of a file on the Colab machine, or nothing for a file outside of the repository."""
        p = Path(os.path.abspath(p))
        return next((start + p.relative_to(top).as_posix() for start, top in self.tops if p.is_relative_to(top)), "")

    def owner(self, rel: str) -> str:
        return owner(rel, self.r.garments())

    def due(self, name: str) -> dict:
        """The steps that have to run, and why."""
        try:
            return {step: why for step, _, _ in self.r.steps(name) if (why := self.r.due(name, step))}
        except SystemExit as e:             # nobody can read the outfit until its looks are found again
            return {"looks": str(e)}

    # ---- which files a garment needs

    def listed(self, stamps: Path) -> set:
        """The files that the steps of a garment have read."""
        out = set()
        for s in stamps.glob("*.json"):
            if s.stem in AT_HOME:          # Colab does not run this step, so it does not need the test program of the cloth
                continue
            for key in json.loads(s.read_text(encoding="utf-8")).get("files", {}):
                if key.partition(":")[0] not in self.r.KINDS:
                    out.add(self.r.where(key))
        return out

    def shared(self) -> dict:
        """The tools, and the data that all garments are made from."""
        r, found = self.r, set()
        for q in ("equipment/*.py", "equipment/*.json", "equipment/outfits/**/*.json", "hero_human/*.py", "hero_human/fitting/**/*.py", "hero_human/fitting/**/*.json", "mpfb_mannequin/*.py", "mpfb_mannequin/*.json",
                  "mpfb_mannequin/body_shape/**/*.py"):
            found |= set((r.REPO / "tools").glob(q))
        names = set(r.garments())
        for stamps in {r.EQ / "stamps", r.STAMPS}:
            for name in names:
                found |= {p for p in self.listed(stamps / name) if self.rel(p) and not self.owner(self.rel(p))}
        # These files are read by kjk.exe and posedump.exe, or only their time is looked at. So no stamp lists them.
        for q in (f"{W}/mannequin_build_tmp/**/*", f"{W}/h4_body/mod2/override/p_bastilaba.md?", f"{W}/h4_body/mod2/override/p_carthba.md?", f"{E}/bin/*", f"{E}/list.json", f"{E}/pose_kit/**/*", f"{E}/pose_play/engine.json", f"{E}/fitting/cache/play_*/*", f"{E}/fitting/cache/**/*.program", f"{E}/pose/*", f"{E}/originals/tsl/s_male02/model.glb",
                  f"{E}/originals/tsl/s_female03/model.glb"):
            found |= set(r.REPO.glob(q))
        skip = self.rel(r.MOD / "mpfb_gear/equipment.json")
        return self.numbered(p for p in found if self.rel(p) != skip)

    def numbered(self, paths) -> dict:
        with self.lock:
            out = {}
            for p in sorted(set(map(Path, paths))):
                rel = self.rel(p)
                if rel and p.is_file() and "__pycache__" not in rel and p.name not in ("lock", "opening", "known.json", "Thumbs.db") and ".new" not in p.name and not rel.startswith(f"{E}/far/"):
                    out[rel] = self.numbers.of(p)
            return out

    def originals(self, name: str) -> set:
        """The unpacked model and textures of the original of this garment. Only these single files leave this computer, never a game."""
        import outfit_file

        o = outfit_file.load(name)
        from originals import NAKED, model, texture

        wanted = [("k1", NAKED[name[-1]], model), (o["game"], o["model"], model)] if "model" in o else []
        steps = {s for s, _, _ in self.r.steps(name)}
        if "looks" in steps:
            wanted += [(x.get("game", o["game"]), x["texture"], texture) for x in o.get("looks", []) if "texture" in x]
            from looks import of_side, side_of

            for row in json.loads((self.r.EQ / "list.json").read_text(encoding="utf-8")):
                if row["kind"] == "garment" and row["design"] == o["name"]:
                    game = row["places"][0][0]
                    wanted += [(game, t.split(":")[1], texture) for t in row["textures"] if t.startswith(game + ":") and of_side(t.split(":")[1], side_of(o))]
        return {go(game, x) for game, x, go in wanted}

    def own(self, name: str) -> dict:
        """The files of one garment. Pictures at the top of its folder are only made for people to look at."""
        r = self.r
        found = {p for p in (r.BUILD / name).rglob("*") if p.suffix != ".png" or p.parent != r.BUILD / name}
        painted = set(r.paintings(name))
        # Pictures that the other body lends come with the garment as their painter saw it.
        views = {x for p in painted for x in (p.parent / "dots.npz", p.with_name(p.name.replace("_painted", ""))) if x.is_file()}
        # The painting step also lays the lender's own colours on its canvas, to see what the painter has changed.
        lent = {r.BUILD / p.relative_to(r.BUILD).parts[0] for p in painted}
        found |= painted | views | {x for d in lent for x in (d / f"{k}.npz" for k in ("light", "folds", "cloth", "parts", "plain")) if x.is_file()}
        found |= set((r.STAMPS / name).glob("*.json")) | self.listed(r.STAMPS / name) | self.originals(name)
        found |= {p for p in r.MOD.rglob("*") if self.owner(self.rel(p)) == name}
        table = r.MOD / "mpfb_gear/equipment.json"
        return self.numbered([*found, table])

    # ---- Drive and Colab

    def token(self) -> tuple[str, str]:
        """A key to Drive that lasts for at least 50 minutes, and the number of our folder."""
        with self.lock:
            if self._drive is None:
                sys.path.append(str(Path.home() / ".claude/skills/kjk-colab/scripts"))
                self._drive = importlib.import_module("drive-helper")
            d = self._drive
            for again in range(10):
                try:
                    token = d.get_access_token("gdrive", force_refresh=d._needs_refresh(d._read_token_dict("gdrive"), 3000))
                    break
                except ValueError:        # another program writes the key at this moment
                    if again == 9:
                        raise
                    time.sleep(1)
            path = self.folder / "drive.json"
            if not path.is_file():
                root = json.loads((Path(d.__file__).parent / "drive-ids.json").read_text(encoding="utf-8"))["root_id"]
                q = urllib.request.quote(f"'{root}' in parents and name='gear' and trashed=false")
                old = json.load(drive(token, "GET", f"/drive/v3/files?q={q}&fields=files(id)"))["files"]
                made = old[0] if old else json.load(drive(token, "POST", "/drive/v3/files?fields=id", json.dumps({"name": "gear", "mimeType": "application/vnd.google-apps.folder", "parents": [root]}).encode(), **{"Content-Type": "application/json"}))
                path.write_text(json.dumps({"folder": made["id"]}), encoding="utf-8")
            return token, json.loads(path.read_text(encoding="utf-8"))["folder"]

    def sweep(self, files: list[str]) -> None:
        """Deletes our own files on Drive while the work goes on. The program ends when all are gone."""
        for file in files:
            self._sweep.submit(lambda file=file: drop(self.token()[0], [file]))

    def send(self, files: dict, name: str) -> list[str]:
        """Packs files and puts them on Drive. `files` holds the name on the Colab machine and the file here."""
        path = self.tmp / f"{name}.tar"
        try:
            with tarfile.open(path, "w") as t:
                for rel, file in files.items():
                    t.add(file, rel)
            token, folder = self.token()
            return put(token, folder, path)
        finally:
            path.unlink(missing_ok=True)

    def colab(self, *a, **k):
        return subprocess.run(["colab", *a], env=os.environ | {"PYTHONUTF8": "1"}, **k)

    def endpoint(self, session: str) -> str:
        """The machine behind the name of a session, or nothing."""
        path = Path.home() / ".config/colab-cli/sessions.json"
        for again in range(10):
            try:
                return json.loads(path.read_text(encoding="utf-8")).get(session, {}).get("endpoint", "") if path.is_file() else ""
            except (ValueError, PermissionError):        # another program writes the file at this moment
                if again == 9:
                    raise
                time.sleep(1)
        return ""

    def turn(self, session: str):
        """Waits until no other run on this computer talks to the machine. A second request would stay in the line over there, also when its
        sender has given up, and the line would grow. The turn ends when the file is closed.

        Who came first goes first. Every waiting run keeps a small file with the time of its arrival. A file that nobody has touched for some
        seconds belongs to a run that was stopped, and the others do not wait for it."""
        line = self.folder / f"{session}.line"
        line.mkdir(exist_ok=True)
        mine = line / f"{time.time():017.6f}-{uuid.uuid4().hex[:8]}"
        f = open(self.folder / f"{session}.turn", "a+b")

        def waits(p: Path) -> bool:
            try:
                return time.time() - p.stat().st_mtime < 5
            except OSError:
                return False

        while True:
            mine.touch()
            if not any(p.name < mine.name and waits(p) for p in line.iterdir()):
                try:
                    f.seek(0)
                    msvcrt.locking(f.fileno(), msvcrt.LK_NBLCK, 1)
                    mine.unlink(missing_ok=True)
                    return f
                except OSError:
                    pass
            time.sleep(0.3)

    def ask(self, session: str, what: str, spec: dict, each=None) -> dict:
        """Runs one part of this program on a Colab machine and gives its last answer. `each` gets the answers before it."""
        job = uuid.uuid4().hex[:8]
        b64 = lambda x: base64.b64encode(x).decode()  # noqa: E731
        me, spec = b64(Path(__file__).read_bytes()), b64(json.dumps(spec | {"id": job}).encode())
        start = START.format(me=me, spec=spec, job=job, what=what)
        seen, last, other, answer, lost = 0, "", "", None, 0
        while lost < 12:
            turn = self.turn(session)
            p = subprocess.Popen(["colab", "exec", "-s", session, "--timeout", "0"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, env=os.environ | {"PYTHONUTF8": "1"})
            # The first message of `colab exec` sometimes gets lost, and then it waits forever.
            heard = [time.time()]

            def watch(p=p, heard=heard) -> None:
                while p.poll() is None:
                    if time.time() - heard[0] > QUIET:
                        subprocess.run(["taskkill", "/PID", str(p.pid), "/T", "/F"], capture_output=True)
                        return
                    time.sleep(1)

            threading.Thread(target=watch, daemon=True).start()
            more, news = None, []
            try:
                p.stdin.write((start + NEWS.format(job=job, seen=seen)).encode())
                p.stdin.close()
            except OSError:
                pass
            for raw in p.stdout:
                line = raw.decode("utf-8", "replace").rstrip()
                if not line.startswith("|"):
                    other = line or other
                    continue
                heard[0] = time.time()
                line = line[1:]
                if line.startswith('@@{"end"') or line.startswith('@@{"more"'):
                    more, start = "more" in line, ""
                    continue
                seen += 1
                if not line.startswith("@@"):
                    last = line or last
                    say(line if re.match(r"\w+_[mf]: ", line) else f"{session}: {line}")
                    continue
                try:
                    got = json.loads(line[2:])
                except ValueError:        # the connection broke in the middle of this line, so the next one gives it again
                    seen -= 1
                    p.kill()
                    break
                if "last" in got:
                    answer = got
                else:
                    news.append(got)
            p.wait()
            turn.close()
            for got in news:          # this can take a while, so it comes after the turn
                each(got)
            if more is False:
                if answer is None:
                    raise RuntimeError(f"{session}: {what} failed. {last}")
                return answer
            if more:
                lost = 0
                time.sleep(PAUSE)
                continue
            if not self.endpoint(session):
                break
            lost += 1
            say(f"{session}: no sign of life from the machine. This program connects again. Work that has begun there goes on.")
            time.sleep(2 * lost)
        raise RuntimeError(f"{session}: {what} failed. {other}")

    # ---- what a session has

    def known(self, session: str) -> dict:
        path = self.folder / f"{session}.json"
        old = json.loads(path.read_text(encoding="utf-8")) if path.is_file() else {}
        return old if old and old["machine"] == self.endpoint(session) else {}

    def memory(self, session: str, new: dict | None = None, fits: int = 0) -> dict:
        """The files that a session has. `fits` is the number of garments that it can build at the same time."""
        if new is not None:
            self.remember(session, files=new, **({"fits": fits} if fits else {}))
            return new
        old = self.known(session)
        if "files" not in old:
            raise SystemExit(f"{session} is not ready to build garments. Run `python far.py up {session}` first.")
        return old["files"]

    def remember(self, session: str, **new) -> None:
        """Writes down something about a session."""
        with self.lock:
            path = self.folder / f"{session}.json"
            q = path.with_name(f"{path.name}.{os.getpid()}.new")
            q.write_text(json.dumps(self.known(session) | new | {"machine": self.endpoint(session)}), encoding="utf-8")
            os.replace(q, path)

    def sessions(self) -> list[str]:
        """The sessions that this program has started and that still run."""
        return [p.stem for p in sorted(self.folder.glob("*.json")) if p.stem not in ("pack", "drive", "numbers", "studio") and self.known(p.stem)]


def start(side: Side, session: str, card: str, small: bool) -> None:
    """Starts a session, if it does not run."""
    if side.endpoint(session) and f"[{session}]" in side.colab("sessions", capture_output=True, text=True).stdout:
        return
    r = side.colab("new", "-s", session, *(["--gpu", card] if card != "none" else []), *([] if small else ["--high-mem"]), capture_output=True, text=True)
    if r.returncode:
        raise RuntimeError(f"{session} did not start. {(r.stdout + r.stderr).strip()[-600:]}")


def up(side: Side, sessions: list[str], card: str, small: bool) -> int:
    """Starts sessions. The shared files are packed once, and every new session takes the packed copy."""
    want = side.shared()
    side.numbers.save()
    path = side.folder / "pack.json"
    old = json.loads(path.read_text(encoding="utf-8")) if path.is_file() else {"files": {}}
    other = sum(side.here(rel).stat().st_size for rel, n in want.items() if old["files"].get(rel) != n)
    if other > 100e6:
        t = time.time()
        say(f"The shared files are packed again, because {other / 1e6:.0f} MB of them are new.")
        new = {"id": side.send({rel: side.here(rel) for rel in want}, "shared"), "files": want}
        path.write_text(json.dumps(new), encoding="utf-8")
        if "id" in old:
            side.sweep(old["id"])
        old = new
        say(f"The packed copy is on Drive after {time.time() - t:.0f} s.")
    wrong = []

    def one(session: str) -> None:
        t = time.time()
        try:
            start(side, session, card, small)
            got = side.ask(session, "up", {"token": side.token()[0], "pack": old["id"]})
            fits = room(got)
            side.remember(session, card=got["card"])
            side.memory(session, dict(old["files"]), fits)
            say(f"{session}: ready after {time.time() - t:.0f} s. It has {'a ' + got['card'] + ' with ' + str(got['video']) + ' GB' if got['card'] else 'no graphics card'}, {got['cores']} processor cores and {got['memory']} GB of memory, so it builds {fits} garments at the same time.")
        except Exception as e:  # noqa: BLE001
            wrong.append(session)
            say(str(e))

    jobs = [threading.Thread(target=one, args=(s,)) for s in sessions]
    for j in jobs:
        j.start()
    for j in jobs:
        j.join()
    return bool(wrong)


def room(got: dict) -> int:
    """How many garments a machine builds at the same time. A garment uses one processor core, up to 4 GB of memory and up to
    3.5 GB of video memory. Without a graphics card, the steps that would use it need two cores."""
    return max(1, min(got["cores"], got["memory"] // 4, int(got["video"] / 3.5)) if got["card"] else min(got["cores"] // 2, got["memory"] // 6))


def views(got: dict) -> int:
    """How many runs of Studio a machine takes at the same time. Each uses one processor core and up to 2 GB of video memory."""
    return max(2, min(got["cores"] - 2, got["video"] // 2))


def take(side: Side, name: str, got: dict) -> None:
    """Puts the results of a garment in their places on this computer."""
    r, token = side.r, side.token()[0]
    path, began = side.tmp / f"{got['files'][0]}.tar", time.time()
    while shutil.disk_usage(side.tmp).free < 2 * got["bytes"] + 1e9:          # the packed and the unpacked files, and room for the others
        if time.time() - began < 1:
            say(f"{name}: the disk of this computer is full. The results wait until {2 * got['bytes'] / 1e9 + 1:.0f} GB are free.")
        if time.time() - began > 1800:
            raise RuntimeError(f"There was no room for {name}")
        time.sleep(5)
    get(token, got["files"], path)
    side.sweep(got["files"])
    try:
        with tarfile.open(path) as t:
            members = {m.name: m for m in t.getmembers()}

            def place(rel: str, data: bytes | None = None) -> None:
                to = side.here(rel)
                if rel.startswith("tools/equipment/outfits/") and r.BUILD != r.EQ / "build":
                    to = r.BUILD.parent / Path(rel).relative_to("tools/equipment")          # a trial never changes the outfit files
                to.parent.mkdir(parents=True, exist_ok=True)
                new = to.with_name(to.name + ".new")
                with open(new, "wb") as f:
                    f.write(data) if data is not None else shutil.copyfileobj(t.extractfile(members[rel]), f, 1 << 20)
                os.utime(new, (members[rel].mtime, members[rel].mtime))
                os.replace(new, to)

            stamps = [rel for rel in members if side.owner(rel) == name and rel.startswith(f"{E}/stamps/") and rel.endswith(".json")]
            for rel in members:
                if side.owner(rel):
                    if rel not in stamps:
                        place(rel)
                elif rel != TABLE and not side.here(rel).is_file():
                    place(rel)
            for rel in got["gone"]:
                side.here(rel).unlink(missing_ok=True)
            if TABLE in members:             # all garments share this table, so only the rows of this garment are taken over
                with r.alone("game"):
                    merge(side.here(TABLE), json.loads(t.extractfile(members[TABLE]).read()), name)
            # The stamps come last, because they say that everything else is there. A shared file that this computer has made itself in the
            # meantime differs in its last digits. The stamps then get the number of the file that is here.
            for rel in stamps:
                stamp = json.loads(t.extractfile(members[rel]).read())
                for key, n in stamp["files"].items():
                    file = side.rel(r.where(key)) if key.partition(":")[0] not in r.KINDS else ""
                    if file and side.here(file).is_file() and (file == TABLE or got["shared"].get(file) == n):
                        stamp["files"][key] = number(side.here(file))
                place(rel, json.dumps(stamp, indent=0, sort_keys=True).encode())
    finally:
        path.unlink(missing_ok=True)


def merge(path: Path, theirs: dict, name: str) -> None:
    """Takes the rows of a garment over into the table of the items."""
    from only_one import only_one

    path.parent.mkdir(parents=True, exist_ok=True)
    with only_one(path):
        old = json.loads(path.read_text(encoding="utf-8")) if path.is_file() else {"version": theirs["version"], "outfits": []}
        old["outfits"] = [x for x in old["outfits"] if x["outfit"] != f"kotor_{name}"] + [x for x in theirs["outfits"] if x["outfit"] == f"kotor_{name}"]
        new = path.with_name(path.name + ".new")
        new.write_bytes(json.dumps(old, indent=1).encode("utf-8"))
        os.replace(new, path)


def build(side: Side, session: str, names: list[str], always: bool, at_once: int, without: tuple = ()) -> dict:
    """Builds garments on one session. Gives for each garment whether it passes its tests. The steps in `without` are left out."""
    r, label, began = side.r, f"{session} ({' '.join(names)})", time.time()
    locks = {n: r.alone(n) for n in names}           # a run on this computer waits until the results are back
    short(side, names)
    want = side.shared()
    for n in names:
        want |= side.own(n)
    side.numbers.save()
    have = side.memory(session)
    # When a garment is built from the start, the large files that its steps make are not sent. That saves about 900 MB.
    fresh = set(names) if always else set()
    for n in names:
        made = [rel for rel in want if re.fullmatch(rf"{E}/build/{n}/[^/]+\.npz", rel)]
        if always or (r.due(n, "build") and any(have.get(rel) != want[rel] for rel in made)):
            fresh.add(n)
            want = {rel: x for rel, x in want.items() if rel not in made and not rel.startswith(f"{E}/stamps/{n}/")}
    passed, takers, jobs, over = {}, ThreadPoolExecutor(1), [], threading.Event()

    def fetch(got: dict) -> None:
        """Brings the results of a garment back, while the others are still at work."""
        n, t = got["name"], time.time()
        for _ in range(3):
            if got["files"]:
                break
            over.wait()                 # the machine answers one question at a time
            token, folder = side.token()
            try:
                got["files"] = side.ask(session, "put", {"token": token, "folder": folder, "tar": got["tar"]})["files"]
            except RuntimeError as e:
                say(f"{n}: the results are still on {session}. {e}")
        take(side, n, got)
        locks.pop(n).close()
        with side.lock:
            have.update(got["new"])
            for rel in got["gone"]:
                have.pop(rel, None)
            side.memory(session, have)
        passed[n] = got["code"] == 0
        say(f"{n}: {'NOT FINISHED' if not passed[n] else f"is ready without {' and '.join(without)}" if without else 'passes its tests'} on {session}. The steps took {got['seconds']} s, and {got['bytes'] / 1e6:.0f} MB of results came back in {time.time() - t:.0f} s.")

    for again in range(4):
        send = [rel for rel, n in want.items() if have.get(rel) != n]
        # A file that was deleted here must not stay there, because some steps look which files there are.
        gone = [rel for rel in have if rel not in want and (side.owner(rel) in names or not side.here(rel).is_file())]
        t = time.time()
        files = side.send({rel: side.here(rel) for rel in send}, f"to-{session}-{uuid.uuid4().hex[:6]}") if send else []
        say(f"{label}: {len(send)} files with {sum(side.here(rel).stat().st_size for rel in send) / 1e6:.0f} MB are on Drive after {time.time() - t:.0f} s")
        token, folder = side.token()
        for rel in gone:
            del have[rel]
        have.update(want)
        try:
            got = side.ask(session, "rebuild", {"token": token, "folder": folder, "send": files, "gone": gone, "want": want, "names": names, "all": sorted(fresh), "at_once": at_once, "without": without}, lambda got: jobs.append(takers.submit(fetch, got)))
        finally:
            over.set()
            takers.shutdown()               # waits for the results
            side.sweep(files)
        if "lost" not in got:
            break
        takers = ThreadPoolExecutor(1)
        # Another run can write a file while this one sends it, such as the results of another garment. The file then gets a new number.
        now = side.shared()
        for n in names:
            now |= side.own(n)
        for rel in got["lost"]:
            have.pop(rel, None)
            want[rel] = now.get(rel)
        want = {rel: n for rel, n in want.items() if n}
        if again == 3:
            raise RuntimeError(f"{session}: files are missing there: {', '.join(got['lost'][:5])}")
        say(f"{label}: {len(got['lost'])} files have changed on the way, so they are sent again")
    side.memory(session, have)
    for j in jobs:
        if j.exception():
            say(f"{session}: the results of a garment did not arrive. {j.exception()}")
    for n in passed:
        due = side.due(n)
        if due and not set(due) <= set(AT_HOME):
            say(f"{n}: these steps are due here: {', '.join(f'{step} ({why})' for step, why in due.items())}")
    say(f"{label}: everything took {time.time() - began:.0f} s")
    return passed


def at_home(side: Side, name: str) -> bool:
    """Runs the steps that need the installed games on this computer."""
    say(f"{name}: the moving cloth is tested on this computer")
    return not subprocess.run([str(side.r.QUEUE), "--gb", "0", "--", sys.executable, str(HERE / "rebuild.py"), name, "--inside"]).returncode


def short(side: Side, names: list[str]) -> None:
    """Writes the older stamps of these garments again with names that hold on every computer."""
    r = side.r
    for p in (p for n in names for p in (r.STAMPS / n).glob("*.json")):
        stamp = json.loads(p.read_text(encoding="utf-8"))
        files = {k if k.partition(":")[0] in r.KINDS else r.place(r.where(k)): n for k, n in stamp.get("files", {}).items()}
        if files != stamp.get("files"):
            new = p.with_suffix(".new")
            new.write_text(json.dumps({"files": files}, indent=0, sort_keys=True), encoding="utf-8")
            new.replace(p)


def rebuild(side: Side, names: list[str], sessions: list[str], always: bool, at_once: int, home: bool = False, without: tuple = ()) -> int:
    """`without` names steps that wait for a later run, such as the test when new poses are on their way. They stay due."""
    r = side.r
    unknown = [n for n in names if n not in r.garments()]
    if unknown:
        raise SystemExit(f"These are not garments: {', '.join(unknown)}. Weapons are only built on this computer.")
    if not sessions:
        sessions = [s for s in side.sessions() if "files" in side.known(s)]
    if not sessions:
        raise SystemExit("No session is ready. Run `python far.py up <session>` first.")
    for s in sessions:
        side.memory(s)
    fits = {s: at_once or side.known(s)["fits"] for s in sessions}
    free = shutil.disk_usage(side.tmp).free
    if free < ROOM:
        raise SystemExit(f"Only {free / 1e9:.1f} GB are free on the disk of {side.tmp}. A run needs {ROOM / 1e9:.0f} GB.")
    r.fresh_body(False)
    passed: dict = {}
    later = set(AT_HOME) if any(side.known(s).get("card", "yes") for s in sessions) else set(AT_HOME + DRAWING)
    later |= set(without)
    # A second round is for the woman's garment when the man's garment has changed after she had started.
    for turn in range(2):
        todo = [n for n in names if (always and not turn) or (passed.get(n, not turn) and set(side.due(n)) - later)]
        for n in names:
            if n not in todo and not turn:
                why = "" if side.due(n) else r.run_steps(n, False, False)          # nothing runs, but it looks at the last tests
                passed[n] = not why
                say(f"{n}: has nothing to do on Colab{', but its tests failed. ' + why if why else ''}")
        lock = threading.Lock()

        each = -(-len(todo) // len(sessions))          # every session gets the same number of garments

        def work(session: str) -> None:
            many = fits[session]
            while True:
                with lock:
                    mine, todo[:] = todo[:max(many, each)], todo[max(many, each):]
                if not mine:
                    return
                passed.update(dict.fromkeys(mine, False))
                try:
                    passed.update(build(side, session, mine, always and not turn, many, without))
                except (Exception, SystemExit) as e:  # noqa: BLE001
                    say(f"{session} ({' '.join(mine)}): NOT FINISHED. {e}")

        jobs = [threading.Thread(target=work, args=(s,)) for s in sessions]
        for j in jobs:
            j.start()
        for j in jobs:
            j.join()
        for n in names if later - set(without) == set(AT_HOME) else ():
            if (due := side.due(n)) and set(due) <= set(AT_HOME):
                passed[n] = at_home(side, n) if home else False
    left = [n for n in names if (due := side.due(n)) and set(due) <= set(AT_HOME)]
    if left:
        say(f"The moving cloth of these garments still has to be tested on this computer: rebuild.py {' '.join(left)}")
    if later - set(without) > set(AT_HOME):
        say(f"These machines have no graphics card. `rebuild.py {' '.join(names)}` does the rest here, from `check` on.")
    good = [n for n in names if passed.get(n)]
    say(f"{len(good)} of {len(names)} garments {f'are ready, and {chr(32).join(without)} is still due' if without else 'pass their tests'}")
    return len(good) < len(names)


# ---- pictures


def code(side: Side) -> str:
    """The state of the game's code in this checkout as a short number."""
    git = lambda *a: subprocess.run(["git", "-C", str(side.r.REPO), *a], capture_output=True).stdout  # noqa: E731
    parts = ("crates", "third_party", "Cargo.toml", "Cargo.lock")
    h = hashlib.blake2b(git("rev-parse", *(f"HEAD:{x}" for x in parts)) + git("diff", "--binary", "HEAD", "--", *parts), digest_size=10)
    for rel in git("ls-files", "--others", "--exclude-standard", "--", *parts).decode().splitlines():
        h.update(f"{rel} {number(side.r.REPO / rel)}".encode())
    return h.hexdigest()


def studio(side: Side, session: str, new: bool) -> None:
    """Makes a session ready for pictures. The `kjk-colab` skill brings the installed games and the Vulkan driver there. The Studio program is
    built once from the code of this checkout, and Drive keeps it for the next sessions."""

    def skill(*a) -> None:
        r = subprocess.run([sys.executable, str(Path.home() / ".claude/skills/kjk-colab/scripts/kjk-colab.py"), *a, "-s", session], cwd=side.r.REPO, env=os.environ | {"PYTHONUTF8": "1"}, capture_output=True, text=True, encoding="utf-8", errors="replace")
        if r.returncode:
            raise SystemExit(f"{session}: `kjk-colab {a[0]}` failed.\n{(r.stdout + r.stderr)[-1500:]}")

    if not side.endpoint(session):
        raise SystemExit(f"{session} does not run. Run `python far.py up {session} --pictures` first.")
    path, t = side.folder / "studio.json", time.time()
    kept = json.loads(path.read_text(encoding="utf-8")) if path.is_file() else {}
    here, now = side.known(session).get("studio"), code(side)
    if not new and kept and here == kept["id"] and "overrides" in side.known(session):
        if kept["code"] != now:
            say(f"Studio on Colab was built from the code of {kept['date']}. The code has changed since then. `--build` builds Studio again.")
        return
    if not side.known(session).get("games"):
        say(f"{session}: the installed games and the driver of the graphics card are prepared. This takes about five minutes.")
        skill("up", "--gpu")
        side.remember(session, games=True)
    if new or not kept:
        say(f"{session}: Studio is built from the code of this checkout. On a new machine this takes about 20 minutes.")
        for _ in range(3):
            now = code(side)
            skill("sync", "--repo", str(side.r.REPO))
            if code(side) == now:         # an edit or a commit in the meantime can tear the copy apart
                break
        token, folder = side.token()
        got = side.ask(session, "compile", {"token": token, "folder": folder})
        side.sweep(kept.get("id", []))
        kept = {"id": got["files"], "code": now, "date": time.strftime("%Y-%m-%d %H:%M")}
        path.write_text(json.dumps(kept), encoding="utf-8")
    else:
        got = side.ask(session, "studio", {"token": side.token()[0], "program": kept["id"]})
        if kept["code"] != now:
            say(f"Studio on Colab was built from the code of {kept['date']}. The code has changed since then. `--build` builds Studio again.")
    side.remember(session, studio=kept["id"], fits=room(got), views=views(got), overrides=got["games"])
    say(f"{session}: ready for pictures after {time.time() - t:.0f} s")


def read(text: str) -> list[list[str]]:
    """The pictures of a list for shoot3.py. Each has its name, the line for Studio and its commands."""
    pics: list = []
    for line in text.splitlines():
        if line.startswith("> "):
            pics[-1].append(line)
        elif line.strip() and pics and len(pics[-1]) == 1:
            pics[-1].append(line)
        elif line.strip():
            pics.append([line])
    return pics


def areas(text: str) -> list[tuple[list[str], str]]:
    """The names and the lines of the pictures in a list. A list is divided where a command changes the area, because Studio sometimes closes then."""
    runs, last = [], "neutral"
    for pic in read(text):
        area = next((x.split()[2].lower() for x in reversed(pic) if x.startswith("> stage ")), last)
        if not runs or area != last:
            runs.append([])
        last = area
        runs[-1].append(pic)
    return [([p[0] for p in r], "\n".join(x for p in r for x in p) + "\n") for r in runs]


def job(side: Side, name: str, mod: Path | None, sex: str, text: str, out: Path, game: str, garments: set | None = None) -> list[dict]:
    """The runs of Studio for a list of pictures. With `garments`, the files of all other garments in the mod stay here."""
    files = {}
    for p in sorted(mod.rglob("*")) if mod else ():
        rel = p.relative_to(mod).as_posix()
        if p.is_file() and (garments is None or side.owner(f"{E}/mod_remade/{rel}") in {"", *garments}):
            files[rel] = p
    numbers = {rel: side.numbers.of(p) for rel, p in files.items()}
    runs = areas(text)
    return [{"name": name + (f" ({i + 1} of {len(runs)})" if len(runs) > 1 else ""), "mod": numbers, "sex": sex, "game": game, "size": os.environ.get("SHOT_SIZE", "900x900"), "list": t, "pictures": names,
             "row": garments is not None, "folder": mod, "out": out, "whole": text, "files": {numbers[rel]: p for rel, p in files.items()}} for i, (names, t) in enumerate(runs)]


def other(side: Side, session: str, jobs: list[dict]) -> list[dict]:
    """The jobs that show a model or a texture which the game on this computer has in another form than the game on Colab. A patch may be
    installed on one of them only, and the games are never sent."""
    from odyssey import ROOTS

    theirs, differ = side.known(session)["overrides"], {}
    for game, folder in ROOTS.items():
        mine = {p.name.lower(): side.numbers.of(p) for p in (folder / "Override").rglob("*") if p.is_file()}
        differ[game] = {Path(n).stem for n in {*mine, *theirs[game]} if mine.get(n) != theirs[game].get(n)}
    out = []
    for j in jobs:
        j["differ"] = sorted(set(re.findall(r"\w+", j["list"].lower())) & differ[j["game"]] - {Path(rel).stem.lower() for rel in j["mod"]})
        if j["differ"]:
            out.append(j)
        elif "> stage " in j["list"]:
            say(f"{j['name']}: the game on Colab has fewer patches than the one on this computer, so an area can look a little different.")
    return out


def at_hand(j: dict, finished: Path) -> bool:
    """Looks for the pictures of a job among the ones that are there already, and copies them."""
    for folder in (j["out"], finished / j["name"].split()[0] / f"original_{j['sex'][0]}"):
        lst = folder / "list.lst"
        if lst.is_file():
            old, new = ({pic[0]: pic for pic in read(x)} for x in (lst.read_text(encoding="utf-8"), j["list"]))
            if all(old.get(n) == pic and (folder / f"{n}.png").is_file() for n, pic in new.items()):
                if folder != j["out"]:
                    j["out"].mkdir(parents=True, exist_ok=True)
                    for n in new:
                        shutil.copyfile(folder / f"{n}.png", j["out"] / f"{n}.png")
                    (j["out"] / "list.lst").write_text(j["whole"], encoding="utf-8")
                return True
    return False


def on_this_computer(side: Side, jobs: list[dict]) -> list[str]:
    """Takes pictures on this computer. Jobs with the same mod and the same body share one run of Studio, so they wait only once in the job queue."""
    wrong, groups = [], {}
    for j in jobs:
        groups.setdefault((j["folder"], j["sex"], j["game"], j["size"], j["name"] if "> stage " in j["list"] else ""), []).append(j)

    def go(key: tuple, group: list) -> None:
        mod, sex, game, size, _ = key
        box = side.tmp / f"pictures-{uuid.uuid4().hex[:8]}"
        box.mkdir()
        try:
            (box / "all.lst").write_text("".join(f"{i}-{line}\n" for i, j in enumerate(group) for pic in read(j["list"]) for line in ["\n".join(pic)]), encoding="utf-8")
            r = subprocess.run([str(side.r.QUEUE), "--gb", "3", "--", sys.executable, str(side.r.WORK / "agent_kit/shoot3.py"), str(mod or "-"), sex, str(box / "all.lst"), str(box), "--game", game], env=os.environ | {"SHOT_SIZE": size}, capture_output=True, text=True)
            for i, j in enumerate(group):
                if r.returncode or (j["row"] and "NOT OK" in r.stdout) or not all((box / f"{i}-{n}.png").is_file() for n in j["pictures"]):
                    wrong.append(j["name"])
                    say(f"{j['name']}: NOT TAKEN on this computer. {(r.stdout + r.stderr)[-600:]}")
                    continue
                j["out"].mkdir(parents=True, exist_ok=True)
                for n in j["pictures"]:
                    shutil.move(box / f"{i}-{n}.png", j["out"] / f"{n}.png")
                (j["out"] / "list.lst").write_text(j["whole"], encoding="utf-8")
                say(f"{j['name']}: {len(j['pictures'])} pictures from this computer")
        finally:
            shutil.rmtree(box, ignore_errors=True)

    for key, group in groups.items():
        go(key, group)
    return wrong


def shots(side: Side, session: str, jobs: list[dict]) -> list[str]:
    """Takes the pictures of all jobs on a session, and gives the names of the jobs that have failed."""
    script, wrong, began = side.r.WORK / "agent_kit/shoot3.py", [], time.time()
    shoot, fits = side.numbers.of(script), side.known(session)["views"]
    side.numbers.save()
    # The key to Drive lasts for less than an hour, so many pictures are taken in several rounds.
    for at in range(0, len(jobs), 12 * fits):
        turn = jobs[at:at + 12 * fits]
        files = {shoot: script} | {n: p for j in turn for n, p in j["files"].items()}
        have, fetch, back = set(side.known(session).get("store", [])), ThreadPoolExecutor(1), []

        def arrive(got: dict, turn=turn) -> None:
            path = side.tmp / f"{uuid.uuid4().hex}.tar"
            try:
                if got["files"]:
                    get(side.token()[0], got["files"], path)
                    side.sweep(got["files"])
                    with tarfile.open(path) as t:
                        for m in t.getmembers():
                            i, _, name = m.name.partition("/")
                            to = turn[int(i)]["out"] / name
                            to.parent.mkdir(parents=True, exist_ok=True)
                            new = to.with_name(to.name + ".new")
                            new.write_bytes(t.extractfile(m).read())
                            os.replace(new, to)
                for x in got["ready"]:
                    j = turn[x["at"]]
                    if x["why"]:
                        say(f"{j['name']}: NOT TAKEN. {x['why']}")
                    else:
                        (j["out"] / "list.lst").write_text(j["whole"], encoding="utf-8")
                        j["taken"] = True
            finally:
                path.unlink(missing_ok=True)

        for again in range(2):
            t, send = time.time(), {n: p for n, p in files.items() if n not in have}
            sent = side.send({f"store/{n}": p for n, p in send.items()}, f"to-{session}-{uuid.uuid4().hex[:6]}") if send else []
            if send:
                say(f"{session}: {len(send)} files with {sum(p.stat().st_size for p in send.values()) / 1e6:.0f} MB are on Drive after {time.time() - t:.0f} s")
            token, folder = side.token()
            spec = {"token": token, "folder": folder, "send": sent, "shoot": shoot, "at_once": fits, "jobs": [{k: j[k] for k in ("name", "row", "mod", "sex", "game", "size", "list", "pictures")} for j in turn]}
            try:
                got = side.ask(session, "pictures", spec, lambda got: back.append(fetch.submit(arrive, got)))
            except RuntimeError as e:
                say(str(e))
                break
            finally:
                side.sweep(sent)
            if "lost" not in got:
                side.remember(session, store=sorted(have | set(files)))
                break
            have -= set(got["lost"])
        fetch.shutdown()
        for b in back:
            if b.exception():
                say(f"{session}: pictures did not arrive. {b.exception()}")
        wrong += [j["name"] for j in turn if not j.get("taken")]
    if jobs:
        say(f"{session}: {sum(len(j['pictures']) for j in jobs if j.get('taken'))} pictures in {time.time() - began:.0f} s")
    return wrong


def pictures(side: Side, words: list[str], lists: list, original: bool, again: bool, new: bool, session: str, game: str, to: str, skip: bool) -> int:
    """Takes the pictures of `finish.py` for rows of garments, or the pictures of lists."""
    import finish

    session = session or next(iter(side.sessions()), "")
    if not session:
        raise SystemExit("No session is ready. Run `python far.py up <session> --pictures` first.")
    rows = [r for r in json.loads((side.r.EQ / "list.json").read_text(encoding="utf-8")) if r["kind"] == "garment"]
    names = list(dict.fromkeys(r["row"] for w in words for r in rows if w in (r["row"], r["design"])))
    unknown = [w for w in words if not any(w in (r["row"], r["design"]) for r in rows)]
    if unknown or not (names or lists):
        raise SystemExit(f"These are not rows of garments: {', '.join(unknown)}" if unknown else "Name rows, or give a list with --list")
    if to:
        finish.DONE, finish.TMP = Path(to).resolve(), Path(to).resolve() / "tmp"
    jobs, wrong, open_rows, of_row, there = [], [], [], [], finish.shoot

    def collect(mod, s, shown, out, game="k1") -> None:
        text = "\n".join(x for name, (l, more) in shown.items() for x in (name, l, *(f"> {c}" for c in more))) + "\n"
        old = out / "list.lst"
        if original and not again and old.is_file() and old.read_text(encoding="utf-8") == text and all((out / f"{n}.png").is_file() for n in shown):
            say(f"{of_row[-1]}: {out.name} is already there. `--again` takes its pictures again.")
            return
        design = next(r["design"] for r in rows if r["row"] == of_row[-1])
        jobs.extend(job(side, f"{of_row[-1]} {out.name}", mod, finish.GENDER[s], text, out, game, {f"{design}_{x}" for x in "mf"}))

    finish.shoot = collect
    loud, finish.say = finish.say, lambda *a: None
    for name in names:
        of_row.append(name)
        try:
            if original:
                finish.main([name, "--original"])
            else:
                row = next(r for r in rows if r["row"] == name)
                for s, garment, look in finish.wanted(row):
                    finish.both(row, s, garment, look, finish.TMP / name)
        except (Exception, SystemExit) as e:  # noqa: BLE001
            open_rows.append(name)
            jobs = [j for j in jobs if j["name"].split()[0] != name]
            say(f"{name}: NOT TAKEN. {e}")
    finish.shoot, finish.say = there, loud
    for mod, sex, lst, out in lists:
        jobs += job(side, Path(lst).stem, None if mod == "-" else Path(mod).resolve(strict=True), sex, Path(lst).read_text(encoding="utf-8"), Path(out).resolve(), game)
    if jobs:
        studio(side, session, new)
        mine = other(side, session, jobs)
        far, left = [j for j in jobs if j not in mine], []
        for j in mine:
            if not again and at_hand(j, side.r.EQ / "finished"):
                say(f"{j['name']}: uses the pictures that this computer has taken before. The game here has a patch for {', '.join(j['differ'])}, and the one on Colab does not.")
            else:
                left.append(j)
        if left:
            say(f"The game on this computer has a patch for {', '.join(sorted({x for j in left for x in j['differ']}))}, and the one on Colab does not. " + ("These pictures are not taken: " if skip else "These pictures are taken on this computer, through the job queue: ") + ", ".join(j["name"] for j in left))
        with ThreadPoolExecutor(1) as pool:
            local = pool.submit(on_this_computer, side, [] if skip else left)
            wrong = shots(side, session, far)
            wrong += [j["name"] for j in left] if skip else local.result()
    if names and not original:
        def check(mod, s, shown, out, game="k1") -> None:
            """The pictures of this row are here already."""

        finish.shoot = check
        for name in names:
            if name in open_rows or name in {w.split()[0] for w in wrong}:
                continue
            try:
                finish.main([name])
            except (Exception, SystemExit) as e:  # noqa: BLE001
                open_rows.append(name)
                say(f"{name}: NOT FINISHED. {e}")
    say(f"{len(jobs) - len(wrong)} of {len(jobs)} runs of Studio are finished" + (f". These are missing: {', '.join(wrong)}" if wrong else ""))
    if open_rows:
        say(f"These rows have an error: {', '.join(open_rows)}")
    return bool(wrong or open_rows)


def give(side: Side, session: str, names: list[str]) -> int:
    """Sends the newest tools and what `build` reads for these garments, and builds nothing. After that a small job of `try` finds it in $EQ.
    The files that the steps make are left out, because they take about 1 GB for each garment."""
    want, have = side.shared(), side.memory(session)
    for n in names:
        path = side.r.STAMPS / n / "build.json"
        read = json.loads(path.read_text(encoding="utf-8"))["files"] if path.is_file() else {}
        want |= side.numbered([*(side.r.where(key) for key in read if key.partition(":")[0] not in side.r.KINDS), *side.originals(n)])
    size = sum(side.here(rel).stat().st_size for rel, n in want.items() if have.get(rel) != n)
    if size > 4e9:
        raise SystemExit(f"{size / 1e9:.0f} GB are too much for this command.")
    side.numbers.save()
    for again in range(2):
        send = [rel for rel, n in want.items() if have.get(rel) != n]
        if not send:
            say(f"{session} has all files already")
            return 0
        files = side.send({rel: side.here(rel) for rel in send}, f"to-{session}-{uuid.uuid4().hex[:6]}")
        try:
            got = side.ask(session, "rebuild", {"token": side.token()[0], "folder": side.token()[1], "send": files, "gone": [], "want": want, "names": [], "all": [], "at_once": 1})
        finally:
            side.sweep(files)
        for rel in got.get("lost", []):
            have.pop(rel, None)
        if "lost" not in got:
            side.memory(session, have | want)
            say(f"{session}: {len(send)} files have arrived")
            return 0
        side.memory(session, have)
    raise RuntimeError(f"{session}: files are missing there: {', '.join(got['lost'][:5])}")


def attempt(side: Side, session: str, job: Path, send: list[Path], out: Path | None) -> int:
    """Runs a small job of your own on a session, for trials that would wait for hours in the queue of this computer.

    `job` is a bash script. It starts in an empty folder with the files of `--send` beside it. `python` is the environment of the tools, and
    $EQ is the data folder there, as the last `rebuild` has left it. $TOOLS is a copy of tools/equipment that belongs to this job alone. A file
    in `--send` replaces the tool or the outfit file of the same name in it. The build folder of the tools is the empty folder `build` of the job, so copy what you need from
    $EQ/build and never write there. What the job puts into `out` arrives in the folder `--out`. The graphics card is shared with the
    garments that are built at the time, so a job should need less than 3 GB of its memory and only a few minutes."""
    # The tools and outfit files that have changed since the machine got them come along by themselves.
    have, given, tools = side.memory(session), {p.name for p in (job, *send)}, {}
    for q in ("*.py", "*.json", "outfits/*.json", "outfits/looks/*.json"):
        for p in HERE.glob(q):
            if p.name not in given and have.get(side.rel(p)) != side.numbers.of(p):
                tools[p.relative_to(HERE).as_posix()] = base64.b64encode(p.read_bytes()).decode()
    names = [p.name for p in (job, *send)]
    if len(set(names)) < len(names):
        raise SystemExit("Two of the files have the same name.")
    if sum(p.stat().st_size for p in (job, *send)) > 4 << 20:
        raise SystemExit("A job and its files may have 4 MB together. Everything larger has to come from $EQ over there.")
    token, folder = side.token()
    files = {p.name: base64.b64encode(p.read_bytes().replace(b"\r\n", b"\n") if p.suffix in (".sh", ".py") else p.read_bytes()).decode() for p in (job, *send)}
    got = side.ask(session, "try", {"token": token, "folder": folder, "job": job.name, "files": files, "tools": tools})
    if got.get("tar"):
        token, folder = side.token()
        got["files"] = side.ask(session, "put", {"token": token, "folder": folder, "tar": got["tar"]})["files"]
    if got["files"]:
        path = side.tmp / f"{got['files'][0]}.tar"
        get(side.token()[0], got["files"], path)
        side.sweep(got["files"])
        try:
            if out:
                out.mkdir(parents=True, exist_ok=True)
                with tarfile.open(path) as t:
                    t.extractall(out, filter="data")
        finally:
            path.unlink(missing_ok=True)
    return got["code"]


def down(side: Side, sessions: list[str]) -> int:
    """Stops sessions, and deletes the files in our folder on Drive that a broken run has left there for more than a day."""
    wrong = 0
    for s in sessions:
        wrong |= side.colab("stop", "-s", s).returncode
        (side.folder / f"{s}.json").unlink(missing_ok=True)
    side.colab("usage")
    token, folder = side.token()
    keep = [x for name in ("pack", "studio") if (path := side.folder / f"{name}.json").is_file() for x in json.loads(path.read_text(encoding="utf-8"))["id"]]
    day = time.strftime("%Y-%m-%dT%H:%M:%S", time.gmtime(time.time() - 86400))
    q = urllib.request.quote(f"'{folder}' in parents and trashed=false and createdTime < '{day}'")
    side.sweep([x["id"] for x in json.load(drive(token, "GET", f"/drive/v3/files?q={q}&fields=files(id)&pageSize=500"))["files"] if x["id"] not in keep])
    return wrong


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    s = p.add_subparsers(dest="what", required=True)
    q = s.add_parser("up")
    q.add_argument("sessions", nargs="+")
    q.add_argument("--gpu", default="T4", help="the graphics card, or `none` for a machine that has only processor cores. Such a machine costs an eighth, and it can run beside the one with a graphics card")
    q.add_argument("--small", action="store_true", help="a machine with 2 processor cores instead of 8. It costs less for an hour, but more for each garment")
    q.add_argument("--pictures", action="store_true", help="only makes the session ready for pictures, not for garments")
    q = s.add_parser("pictures")
    q.add_argument("rows", nargs="*", help="rows of the list, such as h_02, or designs, such as h")
    q.add_argument("--original", action="store_true", help="only the original, as `finish.py <row> --original` does")
    q.add_argument("--again", action="store_true", help="also takes pictures of originals that are already there")
    q.add_argument("--list", nargs=4, action="append", default=[], metavar=("MOD", "SEX", "LIST", "OUT"), help="the words of shoot3.py. This may be given several times")
    q.add_argument("--game", default="k1", choices=("k1", "tsl"), help="the game for --list")
    q.add_argument("--to", default="", help="another folder instead of equipment/finished, for trials")
    q.add_argument("--build", action="store_true", help="builds Studio again from the code of this checkout")
    q.add_argument("--only-colab", action="store_true", help="leaves out the pictures that only this computer can take")
    q.add_argument("--session", default="")
    q = s.add_parser("rebuild")
    q.add_argument("names", nargs="+")
    q.add_argument("--session", action="append", default=[])
    q.add_argument("--all", action="store_true")
    q.add_argument("--at-once", type=int, default=0, help="how many garments one session builds at the same time. All rounds on a machine share these places, and a round with 1 only takes the first one, so use the same number for rounds that run together")
    q.add_argument("--without", nargs="+", default=[], metavar="STEP", help="leaves out these steps, such as `check`. They stay due for a later run")
    q.add_argument("--cloth", action="store_true", help="also waits for the test of moving cloth, which runs in the job queue of this computer")
    q = s.add_parser("give")
    q.add_argument("names", nargs="*")
    q.add_argument("--session", default="mac-gear-1-gpu")
    q = s.add_parser("try")
    q.add_argument("job", type=Path, help="a bash script")
    q.add_argument("--send", nargs="+", type=Path, default=[], help="more files for the folder of the job")
    q.add_argument("--out", type=Path, help="the folder for what the job has put into `out`")
    q.add_argument("--session", default="mac-gear-1-gpu")
    q = s.add_parser("down")
    q.add_argument("sessions", nargs="+")
    s.add_parser("status")
    a = p.parse_args()
    side = Side()
    if a.what == "up" and a.pictures:
        for session in a.sessions:
            try:
                start(side, session, a.gpu, a.small)
                studio(side, session, False)
            except RuntimeError as e:
                raise SystemExit(str(e)) from e
        return 0
    if a.what == "pictures":
        return pictures(side, a.rows, a.list, a.original, a.again, a.build, a.session, a.game, a.to, a.only_colab)
    if a.what == "up":
        return up(side, a.sessions, a.gpu, a.small)
    if a.what == "rebuild":
        return rebuild(side, a.names, a.session, a.all, a.at_once, a.cloth, tuple(a.without))
    if a.what == "give":
        return give(side, a.session, a.names)
    if a.what == "try":
        return attempt(side, a.session, a.job, a.send, a.out)
    if a.what == "down":
        return down(side, a.sessions)
    return side.colab("sessions").returncode or side.colab("usage").returncode


if __name__ == "__main__":
    if sys.argv[1:2] == ["there"]:
        there(*sys.argv[2:4])
        sys.exit()
    # The numbers of Python files depend on the version of Python, so this program always runs in the environment of the tools.
    mine = HERE.parents[1] / E / "venv/Scripts/python.exe"
    if Path(sys.prefix).resolve() != mine.parents[1].resolve():
        sys.exit(subprocess.run([str(mine), __file__, *sys.argv[1:]], env=os.environ | {"PYTHONUTF8": "1"}).returncode)
    try:
        sys.exit(main())
    except RuntimeError as e:
        sys.exit(str(e))
