#!/usr/bin/env python3
"""Plays the Tomb of Vessk Tarn from the valley to its reward, with no person at the controls.

This is a benchmark of kjk Studio (docs/modding-sdk/studio/GUIDE.md): it shows
that a level built in Studio can be played through. It builds the tomb
(tomb-replay), mounts the mod folder or `.kjkmod` archive through a temporary
`--profile` file, and has `kjk --profile <file> playthrough` walk tomb.route:
into the tomb from the Valley of the Dark Lords, the datapad, the carvings,
the terminal's quiz, the guardian and the reward. It passes when:

- every goal of the route is met,
- the tomb's quest is closed (its entry 40),
- the party carries the reward and the datapad.

It needs KOTOR 1 installed where kjk finds it, and built kjk and kjk Studio:

    cargo build --release -p launcher --bin kjk -p studio --bin kjk-studio
    python3 tools/kjk-studio/tomb-speedrun/run.py --headless

It never writes into or clones the game's own folder. The mod is mounted
through a clean-install `--profile` file.

    --mod PATH     play this mod folder or .kjkmod archive instead of building the tomb first
    --editor PATH  the kjk-studio program to build with (default: target/release)
    --kjk PATH     the kjk program to play with (default: target/release)
    --headless     run kjk-studio without opening a window when building the tomb
    --keep         keep the run's folder, and say where it is
"""

import argparse
import glob
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, "..", "..", ".."))
sys.path.insert(0, os.path.join(HERE, "..", "tomb-replay"))
sys.path.insert(0, os.path.join(HERE, "..", "three-maps"))
import build  # noqa: E402
import replay  # noqa: E402

START = "korr_m36aa"
QUEST, CLOSED = "kje_vessk", 40
CARRIED = ("kje_vt_shroud", "kje_vt_datapad")


def journals(node):
    """Every journal the run's facts hold: each a list of [quest, entry]."""
    if isinstance(node, dict):
        for key, value in node.items():
            if key == "journal" and isinstance(value, list):
                yield value
            else:
                yield from journals(value)
    elif isinstance(node, list):
        for value in node:
            yield from journals(value)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    suffix = ".exe" if os.name == "nt" else ""
    release = os.path.join(REPO, "target", "release")
    parser.add_argument("--mod")
    parser.add_argument("--editor", default=os.path.join(release, "kjk-studio" + suffix))
    parser.add_argument("--kjk", default=os.path.join(release, "kjk" + suffix))
    parser.add_argument("--headless", action="store_true")
    parser.add_argument("--keep", action="store_true")
    args = parser.parse_args()
    kjk = args.kjk
    run = tempfile.mkdtemp(prefix="kjk-tomb-speedrun-")
    began = time.time()
    failed = []

    def check(name, passed, shown):
        print("%s %s: %s" % ("PASS" if passed else "FAIL", name, str(shown)[:400]))
        if not passed:
            failed.append(name)

    try:
        mod = args.mod
        if not mod:
            mod = os.path.join(run, "tomb")
            replay_cmd = [
                sys.executable,
                os.path.join(HERE, "..", "tomb-replay", "replay.py"),
                "--editor", args.editor,
                "--kjk", kjk,
                "--export-to", mod,
            ]
            if args.headless:
                replay_cmd.append("--headless")
            done = subprocess.run(replay_cmd, capture_output=True, text=True, errors="replace")
            built = done.returncode == 0 and os.path.isfile(os.path.join(mod, "mod.toml"))
            check("the tomb builds", built, done.stdout.strip().splitlines()[-1:])
            if not built:
                raise SystemExit(done.stdout[-2000:])

        real = build.game_folder(kjk)
        before = sum(len(files) for _, _, files in os.walk(real))
        home = os.path.join(run, "play-home")
        os.makedirs(home)
        settings = os.path.join(replay.kjk_folder(), "settings.json")
        if os.path.isfile(settings):
            shutil.copy(settings, home)
        profile_path = replay.write_profile(
            os.path.join(run, "tomb-speedrun.toml"), "k1", mod, replay.MAP, name="tomb-speedrun",
        )
        env = dict(os.environ, KJK_HOME=home)
        done = subprocess.run(
            [kjk, "--profile", profile_path, "playthrough", "k1", START, os.path.join(HERE, "tomb.route"),
             "--god", "--mighty", "--class", "jedi", "--goal-seconds", "150"],
            env=env, capture_output=True, text=True, errors="replace", cwd=run, timeout=1800,
        )
        lines = [re.sub(r"\x1b\[[0-9;]*m", "", line) for line in (done.stdout + done.stderr).splitlines()]
        with open(os.path.join(run, "walk.log"), "w", encoding="utf-8") as file:
            file.write("\n".join(lines))
        blocked = [line.strip()[:160] for line in lines if "BLOCKED" in line]
        summary = [line.strip()[:160] for line in lines if line.startswith("playthrough:")]
        check("every goal of the route is met", done.returncode == 0 and not blocked, blocked or summary)

        found = sorted(glob.glob(os.path.join(run, "kjk-artifacts", "runs", "*", "facts.json")))
        facts = {}
        if found:
            with open(found[-1], encoding="utf-8") as file:
                facts = json.load(file)
        entries = [entry for journal in journals(facts) for entry in journal if entry and entry[0] == QUEST]
        check("the tomb's quest is closed", [QUEST, CLOSED] in entries, entries)
        carried = (facts.get("party") or {}).get("carried", [])
        has = [name for name in CARRIED if any(item.startswith(name + " ") for item in carried)]
        check("the party carries the reward and the datapad", len(has) == len(CARRIED), carried)
        after = sum(len(files) for _, _, files in os.walk(real))
        check("the game's own folder is untouched", before == after, (before, after))
    finally:
        if args.keep:
            print("the run's folder is kept: %s" % run)
        else:
            shutil.rmtree(run, ignore_errors=True)

    print("%.0f s in all" % (time.time() - began))
    print("TOMB SPEEDRUN PASSES" if not failed else "TOMB SPEEDRUN FAILS: " + "; ".join(failed))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
