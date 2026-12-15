#!/usr/bin/env python3
"""Builds the Three Halls in kjk Studio: three new maps in one mod folder.

This is a benchmark of kjk Studio (docs/modding-sdk/studio/GUIDE.md), not a
test of the game. The Three Halls is an adventure of three new maps, a hub and
two wings, reached from Dreshdae on Korriban. All four levels live in one
Studio mod folder. The benchmark passes when:

- every command is answered ok,
- the project holds the four levels, three of them new map recipes,
- the project passes `kjk mod check` and packs into one `.kjkmod` archive,
- with --play: `kjk --profile` walks from Dreshdae into the hub, to each wing
  and back, and out to Dreshdae again, with no person at the controls.

It needs KOTOR 1 installed where kjk finds it, and built kjk and kjk Studio:

    cargo build --release -p launcher --bin kjk -p studio --bin kjk-studio
    python3 tools/kjk-studio/three-maps/build.py --headless --play

kjk Studio runs with a kjk folder of its own, made for the run and removed
after it. With --play, kjk mounts the mod through a temporary `--profile` file
so the game install is never copied or modified.

    --editor PATH    the kjk-studio program to run (default: target/release)
    --kjk PATH       the kjk program to play with (default: target/release)
    --headless       run kjk-studio without opening a window
    --play           also walk the adventure in kjk via --profile
    --keep           keep the run's folder, and say where it is
    --export-to DIR  copy the saved mod folder (without .kjk-studio/) to DIR
"""

import argparse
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
import replay  # noqa: E402  (the link and profile helpers, shared with tomb-replay)

MOD_ID = "kje_trio"
HUB = "kje_hub"
MAPS = [HUB, "kje_wing_a", "kje_wing_b"]
GAME_LEVEL = "korr_m33aa"
# The walk: into the hub, to each wing and back, and out again.
ROUTE = "exit kje_in; exit kje_to_a; exit kje_a_back; exit kje_to_b; exit kje_b_back; exit kje_hub_out"


def paragraphs():
    """commands.txt as batches and directives, in order."""
    with open(os.path.join(HERE, "commands.txt"), encoding="utf-8") as file:
        text = file.read()
    found = []
    for paragraph in text.split("\n\n"):
        lines = [line.strip() for line in paragraph.splitlines()]
        lines = [line for line in lines if line and not line.startswith("#")]
        if not lines:
            continue
        if lines[0].startswith("@"):
            if len(lines) != 1:
                raise SystemExit("a directive stands alone in its paragraph: %s" % lines[0])
            found.append(lines[0].split())
        else:
            found.append(lines)
    return found


def wait_level(link, module, seconds=180):
    """Waits until kjk Studio has switched to the level `module`."""
    began = time.time()
    while time.time() - began < seconds:
        try:
            fresh = time.time() - os.path.getmtime(link.live) < 3
            if fresh and link.read().get("module") == module:
                time.sleep(1.5)
                return
        except (OSError, SystemExit):
            pass
        time.sleep(0.4)
    raise SystemExit("kjk Studio did not open the level %s" % module)


def stop(link, editor):
    """Stops the kjk Studio process this run started."""
    try:
        fresh = os.path.join(link.folder, "inbox.tmp")
        with open(fresh, "w", encoding="utf-8", newline="\n") as file:
            file.write("ui quit\n")
        os.replace(fresh, os.path.join(link.folder, "inbox.txt"))
    except OSError:
        pass
    try:
        editor.wait(10)
    except subprocess.TimeoutExpired:
        editor.kill()
    time.sleep(1)


def game_folder(kjk):
    """Where kjk finds KOTOR 1, as `kjk games` reports it."""
    done = subprocess.run([kjk, "games"], capture_output=True, text=True, errors="replace")
    for line in (done.stdout + done.stderr).splitlines():
        found = re.search(r"k1\b.*?([A-Za-z]:\\[^\r\n]*|/[^\r\n]*)$", line.strip())
        if found and os.path.isdir(found.group(1).strip()):
            return found.group(1).strip()
    raise SystemExit("kjk games names no folder for k1")


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    suffix = ".exe" if os.name == "nt" else ""
    release = os.path.join(REPO, "target", "release")
    parser.add_argument("--editor", default=os.path.join(release, "kjk-studio" + suffix))
    parser.add_argument("--kjk", default=os.path.join(release, "kjk" + suffix))
    parser.add_argument("--headless", action="store_true")
    parser.add_argument("--play", action="store_true")
    parser.add_argument("--keep", action="store_true")
    parser.add_argument("--export-to")
    args = parser.parse_args()
    if not os.path.isfile(args.editor):
        raise SystemExit("%s is not there: build kjk-studio first" % args.editor)

    run = tempfile.mkdtemp(prefix="kjk-three-maps-")
    home = os.path.join(run, "kjk")
    os.makedirs(home)
    settings = os.path.join(replay.kjk_folder(), "settings.json")
    if os.path.isfile(settings):
        shutil.copy(settings, home)
    mod_folder = os.path.join(home, "studio", "projects", MOD_ID)
    env = dict(os.environ, KJK_HOME=home, KJK_EDITOR_LINK="1")
    log = open(os.path.join(run, "studio.log"), "w", encoding="utf-8")
    began = time.time()
    cmd = [args.editor, "k1", HUB, "--mod-dir", mod_folder, "--new-map", "korr_m38ab", "--title", "The Three Halls"]
    if args.headless:
        cmd.append("--headless")
    editor = subprocess.Popen(cmd, env=env, stdout=log, stderr=log, cwd=REPO)
    link = replay.Link(home)
    failed = []

    def check(name, passed, shown):
        print("%s %s: %s" % ("PASS" if passed else "FAIL", name, str(shown)[:400]))
        if not passed:
            failed.append(name)

    try:
        link.wait(180)
        sent, refused, switches = 0, [], 0
        for step in paragraphs():
            if step[0] == "@settle":
                # The rooms' floor is built a moment after they are added.
                time.sleep(5)
                continue
            if step[0] in ("@new", "@level"):
                verb = "new" if step[0] == "@new" else "level"
                answers = link.send(["save", "ui file %s %s" % (verb, step[1])])
                sent += 2
                refused += [(line, answer) for line, answer in zip(("save", step[0]), answers) if not answer.startswith("ok")]
                wait_level(link, step[1])
                switches += 1
                continue
            lines = step
            if any("{entry}" in line for line in lines):
                # A walkable place 3 metres from where the level's camera starts.
                camera = link.read()["camera"]["at"]
                at = "%.2f %.2f" % (camera[0] + 3.0, camera[1])
                floor = link.send(["floor " + at])[0]
                if not floor.startswith("ok"):
                    raise SystemExit("no floor near the level's start: %s" % floor)
                place = "%s %s" % (at, floor.split(":")[1].split()[0])
                lines = [line.replace("{entry}", place) for line in lines]
            answers = link.send(lines)
            sent += len(lines)
            refused += [(line, answer) for line, answer in zip(lines, answers) if not answer.startswith("ok")]
        for line, answer in refused[:12]:
            print("   refused: %s -> %s" % (line[:90], answer[:200]))
        check("every command is answered ok", not refused,
              "%d commands, %d level switches, %d refused" % (sent, switches, len(refused)))

        # The project's levels and map recipes.
        link.send(["save", "level"])
        level = link.file("level.json")
        levels = sorted(module for module, _ in level.get("levels_of_the_project", []))
        check("the project holds the four levels", levels == sorted(MAPS + [GAME_LEVEL]), levels)
        folder = link.read().get("folder") or mod_folder
        maps_dir = os.path.join(folder, "maps")
        maps = sorted(name[:-5] for name in os.listdir(maps_dir) if name.endswith(".toml")) if os.path.isdir(maps_dir) else []
        check("three of them are new map recipes", maps == sorted(MAPS), maps)

        # Mod folder layout and export.
        answer = link.send(["export"])[0]
        there = [os.path.isfile(os.path.join(folder, "maps", name + ".toml")) for name in MAPS]
        there += [
            os.path.isfile(os.path.join(folder, "mod.toml")),
            os.path.isfile(os.path.join(folder, "records", "quests.rec.toml")),
            os.path.isfile(os.path.join(folder, "override", "kje_trio_seal.uti")),
            os.path.isfile(os.path.join(folder, "override", "m33aa.git")),
        ]
        check("the project exports as one mod", answer.startswith("ok") and all(there), (answer[:80], there))
        check("the mod brings no copy of the game's journal",
              not os.path.exists(os.path.join(folder, "override", "global.jrl")), "")

        archive = os.path.join(run, "%s.kjkmod" % MOD_ID)
        if os.path.isfile(args.kjk):
            chk = subprocess.run([args.kjk, "mod", "check", folder], env=env, capture_output=True, text=True)
            check("kjk mod check passes", chk.returncode == 0, (chk.stdout + chk.stderr).strip())
            packed = subprocess.run(
                [args.kjk, "mod", "pack", folder, "--out", archive],
                env=env, capture_output=True, text=True,
            )
            verified = subprocess.run(
                [args.kjk, "mod", "verify", archive],
                env=env, capture_output=True, text=True,
            ) if packed.returncode == 0 else packed
            check("kjk mod pack and verify pass", packed.returncode == 0 and verified.returncode == 0,
                  (packed.stdout + packed.stderr + verified.stdout + verified.stderr).strip())

        link.send(["ui quit"])
        time.sleep(2)
        if args.export_to:
            replay.copy_mod_folder(folder, args.export_to)

        # The walk, mounted via --profile (never mutating the game install).
        if args.play:
            real = game_folder(args.kjk)
            before = sum(len(files) for _, _, files in os.walk(real))
            play_home = os.path.join(run, "play-home")
            os.makedirs(play_home)
            if os.path.isfile(settings):
                shutil.copy(settings, play_home)
            mount_target = archive if os.path.isfile(archive) else folder
            profile_path = replay.write_profile(
                os.path.join(run, "three-maps.toml"), "k1", mount_target, MOD_ID, name="three-maps-bench",
            )
            play_env = dict(os.environ, KJK_HOME=play_home)
            done = subprocess.run(
                [args.kjk, "--profile", profile_path, "playthrough", "k1", GAME_LEVEL, ROUTE,
                 "--god", "--goal-seconds", "120"],
                env=play_env, capture_output=True, text=True, errors="replace", cwd=run, timeout=1500,
            )
            out = [re.sub(r"\x1b\[[0-9;]*m", "", line) for line in (done.stdout + done.stderr).splitlines()]
            with open(os.path.join(run, "walk.log"), "w", encoding="utf-8") as file:
                file.write("\n".join(out))
            shown = [line.strip()[:160] for line in out if "goal" in line.lower() or "block" in line.lower() or "exit" in line.lower()]
            check("kjk walks hub, wing A, hub, wing B, hub and out", done.returncode == 0, shown[-8:])
            after = sum(len(files) for _, _, files in os.walk(real))
            check("the game's own folder is untouched", before == after, (before, after))
    finally:
        stop(link, editor)
        log.close()
        if args.keep:
            print("the run's folder is kept: %s" % run)
        else:
            time.sleep(1)
            shutil.rmtree(run, ignore_errors=True)

    print("%.0f s in all" % (time.time() - began))
    print("THREE MAPS PASSES" if not failed else "THREE MAPS FAILS: " + "; ".join(failed))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
