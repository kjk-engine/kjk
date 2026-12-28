"""Tests the moving cloth of a garment on a Google Colab machine without a graphics card, so that nobody waits for the processor of this computer.

    python far_cloth.py i_f --json out.json                              all clips of cloth_clips.json at 30, 60 and 144 pictures per second
    python far_cloth.py i_f --mod F:/trial/mod --fps 30 --json out.json  the garment of another mod folder
    python far_cloth.py i_f --clips walk,run,ja:BOTH_ROLL_F              only these clips
    python far_cloth.py i_f --wool drag=0.6,passes=8 --slider weight=1   every other word goes to `cloth-check` as it is
    python far_cloth.py i_f --session mac-gear-cpu-2                     another machine that `far.py up <name> --gpu none` has made ready

The program is the same `cloth-check` as here, and the table and the numbers in the JSON file have the same form. The time for a picture is
left out, because its limit belongs to this computer. `cloth_check.py` measures it.

The first call sends the program, the bodies and a few files of the games. Later calls only send what has changed, which is usually the
outfit. The machine keeps each file under the number of its contents, so several trials may run at the same time. They share the cores of the machine.
While something else is built there, all trials together take at most half of the cores.

`cloth-check` reads seven models of KOTOR 2, which hold the clips, and three files of Jedi Academy. Only these files are sent, through the
same private folder on Drive as the files of `far.py`. They lie in `equipment/far_cloth/games`, which git ignores.
"""
from __future__ import annotations

import argparse
import base64
import contextlib
import importlib.util
import json
import os
import shutil
import subprocess
import sys
import threading
import time
import uuid
import zipfile
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
FPS = "30,60,144"
JOBS = 8                   # `cloth-check` plays at most this many clips at once
SELDOM = 240               # how many seconds lie between two questions to the machine, while the answer is awaited on Drive
KEEP = 3 * 86400           # after how many seconds without use the machine forgets a file
ACADEMY = "models/players/kyle/model.glm", "models/players/_humanoid/_humanoid.gla", "models/players/_humanoid/animation.cfg"


# ------------------------------------------------ the side of the Colab machine


def others() -> float:
    """How many cores the other programs on the machine use."""

    def used() -> dict:
        out = {}
        for p in Path("/proc").glob("[0-9]*/stat"):
            with contextlib.suppress(OSError, IndexError, ValueError):
                name, rest = p.read_text().split("(", 1)[1].rsplit(")", 1)
                if not name.startswith(("cloth-check", "wineserver")):
                    out[p.parent.name] = sum(map(int, rest.split()[11:13]))
        return out

    first, began = used(), time.time()
    time.sleep(1.5)
    return sum(n - first.get(p, n) for p, n in used().items()) / os.sysconf("SC_CLK_TCK") / (time.time() - began)


@contextlib.contextmanager
def cores(folder: Path, wish: int):
    """Holds some cores of the machine and tells how many. Who comes first gets them first, and the next one waits until enough are free."""
    import fcntl

    folder.mkdir(parents=True, exist_ok=True)
    total, held = os.cpu_count(), []
    with open(folder / "door", "w") as door:
        fcntl.flock(door, fcntl.LOCK_EX)
        while True:
            limit = total if others() < 0.5 else max(1, total // 2)
            for i in range(limit):
                f = open(folder / str(i), "w")
                try:
                    fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
                    held.append(f)
                except BlockingIOError:
                    f.close()
            if len(held) >= min(wish, (limit + 1) // 2):
                break
            while held:
                held.pop().close()
            time.sleep(1)
    while len(held) > wish:
        held.pop().close()
    try:
        yield len(held)
    finally:
        for f in held:
            f.close()


def there(job: str) -> dict:
    """Reads what a call wants, runs it, and puts the answer on Drive."""
    spec = importlib.util.spec_from_file_location("far", f"/content/gear/far-{job}.py")
    far = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(far)
    path = far.ROOT / f"{job}.json"
    spec = json.loads(path.read_text(encoding="utf-8"))
    path.unlink()               # it holds the key to Drive
    try:
        answer = test(far, spec, job)
    except Exception as e:  # noqa: BLE001
        answer = {"broken": f"{type(e).__name__}: {e}"}
    path = far.ROOT / "cloth" / spec["answer"]
    path.write_text(json.dumps(answer), encoding="utf-8")
    try:
        far.put(spec["token"], spec["folder"], path)
    except (RuntimeError, OSError) as e:          # the key to Drive lasts for an hour, and a test may wait longer. The answer is in the log too
        print(f"The answer does not go through Drive. {str(e)[:100]}", flush=True)
    path.unlink()
    return answer


def test(far, spec: dict, job: str) -> dict:
    """Runs `cloth-check` in a folder of its own. The answer names the files that are missing here, or it holds the numbers."""
    top = far.ROOT / "cloth"
    store, box = top / "store", top / "runs" / job
    store.mkdir(parents=True, exist_ok=True)
    for old in [*top.glob("new-*"), *top.glob("runs/*")]:          # a run that broke off leaves its folder behind
        if time.time() - old.stat().st_mtime > KEEP:
            shutil.rmtree(old, ignore_errors=True)
    if spec["send"]:
        new = top / f"new-{job}"
        far.unpack(spec["token"], spec["send"], new)
        for p in new.iterdir():
            if far.number(p) == p.name:          # a file that changed while it was sent has another number, and then it is sent again
                p.replace(store / p.name)
        shutil.rmtree(new)
    lost = [n for n in spec["want"].values() if not (store / n).is_file()]
    if lost:
        return {"lost": lost}
    for rel, n in spec["want"].items():
        (box / rel).parent.mkdir(parents=True, exist_ok=True)
        os.utime(store / n)
        os.link(store / n, box / rel)
    for p in store.iterdir():
        with contextlib.suppress(OSError):
            if time.time() - p.stat().st_mtime > KEEP:
                p.unlink()
    program = box / spec["program"]
    program.chmod(0o755)
    windows = program.read_bytes()[:2] == b"MZ"
    at = lambda rel: ("Z:" if windows else "") + str(box / rel)  # noqa: E731
    env = os.environ | {"WINEDEBUG": "-all", "WINEPREFIX": str(far.ROOT / "wine"), "KJK_KOTOR2": at("games/tsl"), "KJK_JA": at("games/ja"), "KJK_WORKSHOP": "off"}
    began = time.time()
    with cores(top / "cores", spec["jobs"]) as n:
        waited, began = time.time() - began, time.time()
        print(f"{n} of {os.cpu_count()} cores, after {waited:.0f} s of waiting", flush=True)
        r = subprocess.run([*([far.WINE] if windows else []), str(program), *spec["words"], "--jobs", str(n), "--no-time", "--json", "out.json"], cwd=box, env=env, capture_output=True, text=True, encoding="utf-8", errors="replace", preexec_fn=lambda: os.nice(10))
    out = box / "out.json"
    got = {"code": r.returncode, "seconds": round(time.time() - began, 1), "waited": round(waited, 1), "jobs": n, "said": r.stdout, "error": r.stderr[-3000:], "json": out.read_text(encoding="utf-8") if out.is_file() else ""}
    shutil.rmtree(box)
    return {"packed": base64.b64encode(zlib.compress(json.dumps(got).encode())).decode()}


# ------------------------------------------------ the side of this computer


def about(gear: Path) -> dict:
    """The description at the beginning of a .kjkgear file."""
    b = gear.read_bytes()
    return json.loads(b[12 : 12 + int.from_bytes(b[8:12], "little")])


def parent(mdl: Path) -> str:
    """The name of the model that a model takes more clips from."""
    name = mdl.read_bytes()[148:180].split(b"\0")[0].decode("latin1").strip().lower()
    return "" if name == "null" else name


def whole(path: Path, make) -> Path:
    """Makes a file when it is missing. Another run may make the same one at this moment, so it gets its place only when it is ready."""
    if not path.is_file():
        path.parent.mkdir(parents=True, exist_ok=True)
        new = path.with_name(f"{path.name}.{uuid.uuid4().hex[:8]}.new")
        make(new)
        os.replace(new, path)
    return path


def games(folder: Path, body: Path) -> dict:
    """The few files of the games that hold the clips for this body, in folders that `cloth-check` takes for installed games."""
    from common import run

    def model(file: str):
        def make(new: Path) -> None:
            box = new.with_suffix(".box")
            run("extract", "tsl", file, "--out", box)
            next(p for p in box.iterdir() if p.name.lower() == file).replace(new)
            shutil.rmtree(box)
        return make

    def academy(new: Path) -> None:
        # Only the folder `base` counts. `kjk extract` would also look into mods such as Movie Duels, and their figures have other clips.
        base = Path(os.environ.get("KJK_JA") or "C:/Program Files (x86)/Steam/steamapps/common/Jedi Academy") / "GameData/base"
        found = {}
        for p in sorted(base.glob("*.pk3")):
            with zipfile.ZipFile(p) as z:
                found |= {i.filename.lower(): z.read(i) for i in z.infolist() if i.filename.lower() in ACADEMY}
        if len(found) < len(ACADEMY):
            raise SystemExit(f"Jedi Academy was not found in {base}. The variable KJK_JA names its folder.")
        with zipfile.ZipFile(new, "w", zipfile.ZIP_DEFLATED) as z:
            for name, data in found.items():
                z.writestr(name, data)

    out, name, seen = {}, parent(body), set()
    while name and name not in seen:
        seen.add(name)
        for e in ("mdl", "mdx"):
            out[f"tsl/override/{name}.{e}"] = whole(folder / f"tsl/override/{name}.{e}", model(f"{name}.{e}"))
        name = parent(out[f"tsl/override/{name}.mdl"])
    # `cloth-check` asks for these names before it believes that a folder holds a game. The index lists no archives.
    names = {"tsl/chitin.key": b"KEY V1  " + b"".join(n.to_bytes(4, "little") for n in (0, 0, 64, 64)) + bytes(40), "tsl/dialog.tlk": b"", "tsl/modules/none.txt": b"", "tsl/streamvoice/none.txt": b"", "ja/base/ext_data/sabers/none.txt": b""}
    for rel, data in names.items():
        out[rel] = whole(folder / rel, lambda new, data=data: new.write_bytes(data))
    out["ja/base/assets0.pk3"] = whole(folder / "ja/base/assets0.pk3", academy)
    return {f"games/{rel}": p for rel, p in out.items()}


def of_mod(name: str, gender: str, mod: Path) -> list[Path]:
    """What `cloth-check` opens in the mod for this garment. `rebuild.py` also asks for this list. The models are left out while the files that name them are missing."""
    body, outfit = (mod / "mpfb_gear" / f"{x}.kjkgear" for x in (f"body_{gender}", f"kotor_{name}"))
    models = [about(p)["model"] for p in (body, outfit) if p.is_file()]
    return [body, outfit, outfit.with_suffix(".mpfbm"), mod / "mpfb_morphs" / ("mpfbm.mpfbm" if gender == "male" else "mpfbf.mpfbm"),
            *(mod / f"override/{m}.{e}" for m in models for e in ("mdl", "mdx"))]


def files(name: str, gender: str, mod: Path, program: Path, folder: Path) -> dict:
    """What `cloth-check` opens for this garment: the name on the Colab machine and the file here."""
    out = {f"mod/{p.relative_to(mod).as_posix()}": p for p in of_mod(name, gender, mod)}
    missing = [p for p in out.values() if not p.is_file()]
    if missing:
        raise SystemExit(f"{missing[0]} is missing.")
    body = about(mod / f"mpfb_gear/body_{gender}.kjkgear")["model"]
    return out | games(folder / "games", mod / f"override/{body}.mdl") | {program.name: program, "clips.json": HERE / "cloth_clips.json"}


def noted(path: Path, data=None):
    """Reads or writes a small note that several calls use at the same time. Windows refuses a file for the moment in which another call
    replaces it. A note that is not there only means that some files are sent again."""
    for _ in range(20):
        try:
            if data is None:
                return json.loads(path.read_text(encoding="utf-8")) if path.is_file() else {}
            new = path.with_name(f"{path.name}.{os.getpid()}.new")
            new.write_text(json.dumps(data), encoding="utf-8")
            os.replace(new, path)
            return data
        except (PermissionError, ValueError):
            time.sleep(0.1)
    return {}


def ask(side, session: str, spec: dict) -> dict:
    """Runs `there` on the Colab machine and gives its answer. Only one call at a time can talk to a machine, and each turn takes some seconds.
    So one turn starts the test, and the answer comes through Drive, where many calls can look at the same time. Should it not arrive there,
    `side.ask` still finds it in the log of the machine, where it looks every few minutes."""
    import far

    # The machine shall run this program and not far.py, which only gives its functions.
    mine, start = base64.b64encode(Path(__file__).read_bytes().replace(b"\r\n", b"\n")).decode(), far.START
    if "far_cloth-" not in start:
        for old, new in (("'wb').write(base64.b64decode('{me}'))\n", "'wb').write(base64.b64decode('{me}'))\n    open('/content/gear/far_cloth-{job}.py', 'wb').write(base64.b64decode('" + mine + "'))\n"),
                         ("/content/gear/far-{job}.py there {what} {job}", "/content/gear/far_cloth-{job}.py there {job}"), ("rm /content/gear/far-{job}.py", "rm /content/gear/far-{job}.py /content/gear/far_cloth-{job}.py")):
            if start.count(old) != 1:
                raise SystemExit("far.py has changed, and far_cloth.py does not fit to it any more.")
            start = start.replace(old, new)
        far.START, far.PAUSE = start, SELDOM
    token, folder = side.token()
    name, heard = f"cloth-{uuid.uuid4().hex[:12]}.json", {}

    def talk() -> None:
        try:
            heard["answer"] = side.ask(session, "cloth", spec | {"token": token, "folder": folder, "answer": name})
        except BaseException as e:  # noqa: BLE001
            heard["wrong"] = e

    threading.Thread(target=talk, daemon=True).start()
    q = far.urllib.request.quote(f"name='{name}.0' and '{folder}' in parents and trashed=false")
    while not heard:
        time.sleep(3)
        with contextlib.suppress(OSError, ValueError, RuntimeError):
            found = json.load(far.drive(side.token()[0], "GET", f"/drive/v3/files?q={q}&fields=files(id)", wait=20))["files"]
            if found:
                answer = json.load(far.drive(side.token()[0], "GET", f"/drive/v3/files/{found[0]['id']}?alt=media", wait=20))
                side.sweep([found[0]["id"]])
                return answer
    if "wrong" in heard:
        raise heard["wrong"]
    return heard["answer"]


def play(session: str, want: dict, words: list[str], program: str, jobs: int, folder: Path) -> dict:
    """Sends what the machine does not have yet, runs the test there and gives its answer."""
    import far

    side = far.Side()
    if not side.known(session):
        raise SystemExit(f"{session} is not ready. `python far.py up {session} --gpu none` starts it.")
    machine, path = side.endpoint(session), folder / f"{session}.json"
    numbers = far.Numbers(folder / "none")
    numbers.known = noted(folder / "numbers.json")
    for _ in range(4):
        old = noted(path)
        have = set(old["files"]) if old.get("machine") == machine else set()
        at = {rel: numbers.of(p) for rel, p in want.items()}
        new = {n: want[rel] for rel, n in at.items() if n not in have}
        if new:
            far.say(f"{session}: {len(new)} files with {sum(p.stat().st_size for p in new.values()) / 1e6:.0f} MB are sent")
        sent = side.send(new, f"cloth-{uuid.uuid4().hex[:6]}") if new else []
        try:
            got = ask(side, session, {"send": sent, "want": at, "words": words, "program": program, "jobs": jobs})
        finally:
            side.sweep(sent)
        old = noted(path)          # other calls may have sent more files meanwhile
        have = (set(old["files"]) if old.get("machine") == machine else set()) | set(at.values())
        noted(path, {"machine": machine, "files": sorted(have - set(got.get("lost", [])))})
        noted(folder / "numbers.json", noted(folder / "numbers.json") | numbers.known)
        if "broken" in got:
            raise RuntimeError(f"{session}: the test of the cloth failed. {got['broken']}")
        if "lost" not in got:
            return json.loads(zlib.decompress(base64.b64decode(got["packed"])))
    raise RuntimeError(f"{session}: some files changed each time while they were sent.")


def main() -> int:
    from common import BUILD, EQ, GENDER, REPO

    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter, allow_abbrev=False)
    p.add_argument("outfit", help="the garment, such as i_f")
    p.add_argument("--mod", type=Path, default=BUILD.parent / "mod_remade")
    p.add_argument("--clips", default="", help="names of clips with commas between them. Without it, all clips of cloth_clips.json are played")
    p.add_argument("--fps", default=FPS)
    p.add_argument("--json", type=Path)
    p.add_argument("--session", default="mac-gear-cpu")
    p.add_argument("--jobs", type=int, default=JOBS, help="how many clips play at once, when so many cores are free")
    p.add_argument("--program", type=Path, default=REPO / "tools/mpfb_mannequin/work_mpfb/equipment/bin/cloth-check.exe")
    a, more = p.parse_known_args()
    for word in ("--pictures", "--time", "--alone", "--record", "--game", "--outfit", "--body", "--clip"):
        if word in more:
            raise SystemExit(f"{word} does not work on Colab. Use cloth-check on this computer.")
    began, folder = time.time(), EQ / "far_cloth"
    want = files(a.outfit, GENDER[a.outfit[-1]], a.mod, a.program, folder)
    for i, word in enumerate(more):          # such as the model of a head
        if (path := Path(word)).is_file():
            for q in {path, path.with_suffix(".mdx") if path.suffix == ".mdl" else path}:
                want[f"files/{q.name}"] = q
            more[i] = f"files/{path.name}"
    names = [c for c in a.clips.split(",") if c]
    clips = [w for c in names for w in ("--clip", c)] or ["--clips", "clips.json"]
    runs = len(names or json.loads(want["clips.json"].read_text(encoding="utf-8"))["clips"]) * len(a.fps.split(","))          # each of them uses one core
    got = play(a.session, want, ["--mod", "mod", "--body", GENDER[a.outfit[-1]], "--outfit", f"kotor_{a.outfit}", *clips, "--fps", a.fps, *more], a.program.name, max(1, min(a.jobs, JOBS, runs)), folder)
    print(got["said"])
    if got["code"] or not got["json"]:
        print(got["error"], file=sys.stderr)
        return got["code"] or 1
    if a.json:
        a.json.parent.mkdir(parents=True, exist_ok=True)
        a.json.write_text(got["json"], encoding="utf-8")
    print(f"{a.outfit}: the clips took {got['seconds']:.0f} s on {got['jobs']} cores of {a.session}. The whole call took {time.time() - began:.0f} s, with {got['waited']:.0f} s of waiting for free cores.")
    print("The time for a picture was not measured, and all its numbers are 0. Its limit belongs to this computer, and `cloth_check.py` measures it here.")
    return 0


if __name__ == "__main__":
    if sys.argv[1:2] == ["there"]:
        print("@@" + json.dumps({"last": True} | there(sys.argv[2])), flush=True)
        sys.exit()
    import far  # noqa: F401  (its imports show early when a file of the tools is broken)

    mine = HERE.parents[1] / far.E / "venv/Scripts/python.exe"
    if Path(sys.prefix).resolve() != mine.parents[1].resolve():
        sys.exit(subprocess.run([str(mine), __file__, *sys.argv[1:]], env=os.environ | {"PYTHONUTF8": "1"}).returncode)
    try:
        sys.exit(main())
    except RuntimeError as e:
        sys.exit(str(e))
