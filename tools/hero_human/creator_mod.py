"""Builds the whole mod of the character creator: `python creator_mod.py <mod folder> [step ...]`.

The steps are `shapes` (the faces of the ready-made people), `stage` (bodies, heads and slider banks), `skins` and `hair`. Without
names, all of them run. The last three share no files, so they run at the same time. Results that did not change come from the disk.
The log of each step goes to `hero/logs/creator_<step>.log`.
"""
from __future__ import annotations

import argparse
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import common as c

HERE = Path(__file__).parent
STEPS = {
    "shapes": [["shapes.py", g] for g in c.GENDERS],
    "stage": [["stage.py", "MOD", "--body", "BODY"]],
    "skins": [["skin_bank.py", "MOD", "--jobs", "3"]],
    "hair": [["hair_bank.py", "MOD"]],
}


def run(step: str, mod: Path, body: Path) -> None:
    start = time.time()
    log = c.HERO / "logs" / f"creator_{step}.log"
    log.parent.mkdir(parents=True, exist_ok=True)
    with log.open("w", encoding="utf8") as out:
        given = {"MOD": str(mod), "BODY": str(body)}
        jobs = [subprocess.Popen([sys.executable, *(given.get(x, x) for x in args)], cwd=HERE, stdout=out, stderr=out) for args in STEPS[step]]
        bad = [j for j in jobs if j.wait()]
    if bad:
        raise SystemExit(f"{step} failed:\n" + "\n".join(log.read_text(encoding="utf8").splitlines()[-25:]))
    print(f"{step}: {time.time() - start:.0f} seconds", flush=True)


def main() -> None:
    import stage

    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("mod", type=Path)
    p.add_argument("steps", nargs="*")
    p.add_argument("--body", type=Path, default=stage.BODIES)
    a = p.parse_args()
    mod, steps, start = a.mod.resolve(), a.steps or list(STEPS), time.time()
    if unknown := set(steps) - set(STEPS):
        p.error(f"unknown steps: {sorted(unknown)}")
    if mod == stage.LIVE.resolve():
        raise SystemExit("The live mod is not a stage.")
    (mod / "override").mkdir(parents=True, exist_ok=True)
    if "shapes" in steps:
        run("shapes", mod, a.body.resolve())
    rest = [s for s in steps if s != "shapes"]
    with ThreadPoolExecutor(max(len(rest), 1)) as pool:
        for w in [pool.submit(run, s, mod, a.body.resolve()) for s in rest]:
            w.result()
    print(f"all: {time.time() - start:.0f} seconds")


if __name__ == "__main__":
    main()
