#!/usr/bin/env python3
"""Rebuilds the Tomb of Vessk Tarn in kjk Studio and checks the result.

This is a benchmark of kjk Studio (docs/modding-sdk/studio/GUIDE.md), not a
test of the game. It starts kjk Studio on a new map, sends the commands of
commands.txt through the inbox of AI access (docs/modding-sdk/studio/AGENT.md), and
passes when:

- every command is answered ok,
- the level's facts are the ones expected.json holds,
- a trial of the terminal's quiz with the right answers opens the seal,
- the saved mod folder holds its manifest, map recipe, area file, quests,
  templates, and scripts, and passes `kjk mod check` and `kjk mod pack`.

It needs KOTOR 1 installed where kjk finds it, and built kjk and kjk Studio:

    cargo build --release -p launcher --bin kjk -p studio --bin kjk-studio
    python3 tools/kjk-studio/tomb-replay/replay.py --headless

kjk Studio runs with a kjk folder of its own, made for the run and removed
after it, so nothing of the user's projects or settings is touched. The
user's settings.json is copied into it, so the same installs are found.

    --editor PATH        the kjk-studio program to run (default: target/release)
    --kjk PATH           the kjk program for mod check/pack/verify (default: target/release)
    --headless           run kjk-studio without opening a window
    --keep               keep the run's kjk folder, and say where it is
    --write-expected     write expected.json from this run, to be reviewed
    --export-to DIR      copy the saved mod folder (without .kjk-studio/) to DIR
"""

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.normpath(os.path.join(HERE, "..", "..", ".."))
MAP = "vessk_bench"
BASE = "korr_m38ab"
BATCH = 200


def kjk_folder():
    """kjk's own folder on this machine, for its settings.json."""
    if os.environ.get("KJK_HOME"):
        return os.environ["KJK_HOME"]
    if os.name == "nt":
        return os.path.join(os.environ.get("APPDATA", ""), "kjk")
    if sys.platform == "darwin":
        return os.path.expanduser("~/Library/Application Support/kjk")
    return os.path.expanduser("~/.config/kjk")


def toml_string(value):
    """Formats a Python string as a TOML basic string."""
    escaped = value.replace("\\", "\\\\").replace('"', '\\"')
    return '"%s"' % escaped


def write_profile(path, game, mod_path, mod_id, name="studio-bench"):
    """Writes a clean-install kjk profile mounting one mod folder or .kjkmod archive."""
    abs_mod = os.path.abspath(mod_path)
    kind = "kjkmod" if os.path.isfile(abs_mod) and abs_mod.lower().endswith(".kjkmod") else "mod_folder"
    content = "\n".join([
        "schema_version = 1",
        "name = %s" % toml_string(name),
        "game = %s" % toml_string(game),
        "",
        "[[layers]]",
        'name = "install"',
        'kind = "install"',
        "enabled = true",
        "",
        "[[layers]]",
        'name = "override"',
        'kind = "override"',
        "enabled = false",
        "",
        "[[layers]]",
        'name = "workshop"',
        'kind = "workshop"',
        "enabled = false",
        "",
        "[[layers]]",
        "name = %s" % toml_string(mod_id),
        "kind = %s" % toml_string(kind),
        "path = %s" % toml_string(abs_mod),
        "enabled = true",
        "",
    ])
    os.makedirs(os.path.dirname(os.path.abspath(path)), exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="\n") as file:
        file.write(content)
    return path


def copy_mod_folder(source, destination):
    """Copies a Studio mod folder without editor-only .kjk-studio/ or *.ndb files."""
    if os.path.exists(destination):
        shutil.rmtree(destination)

    def ignore(_folder, names):
        return [
            name for name in names
            if name == ".kjk-studio" or name.lower().endswith(".ndb")
        ]

    shutil.copytree(source, destination, ignore=ignore)


class Link:
    """The inbox of kjk Studio's AI access in one kjk folder."""

    def __init__(self, home):
        self.home = home
        self.candidates = [
            os.path.join(home, "studio", "editor-link"),
        ]
        self.folder = self.candidates[0]
        self.live = os.path.join(self.folder, "live.json")

    def _select_existing_folder(self):
        for candidate in self.candidates:
            live = os.path.join(candidate, "live.json")
            if os.path.exists(live):
                self.folder = candidate
                self.live = live
                return True
        return False

    def read(self):
        """Reads live.json. The texts of the mod are in a block of their own, and
        this puts them beside the other fields. A field without a value is
        missing in that block."""
        for _ in range(100):
            try:
                with open(self.live, encoding="utf-8") as file:
                    live = json.load(file)
                return {**live, **live.get("untrusted_metadata", {})}
            except (OSError, ValueError):
                time.sleep(0.05)
        raise SystemExit("live.json does not read")

    def wait(self, seconds):
        began = time.time()
        while time.time() - began < seconds:
            if self._select_existing_folder() and "answered" in self.read():
                time.sleep(1.5)
                return time.time() - began
            time.sleep(0.5)
        raise SystemExit("kjk Studio did not turn on AI access")

    def send(self, lines, seconds=60):
        """Sends one batch and returns each line's answer."""
        before = self.read().get("answered", 0)
        fresh = os.path.join(self.folder, "inbox.tmp")
        with open(fresh, "w", encoding="utf-8", newline="\n") as file:
            file.write("\n".join(lines) + "\n")
        os.replace(fresh, os.path.join(self.folder, "inbox.txt"))
        began = time.time()
        while time.time() - began < seconds:
            time.sleep(0.15)
            live = self.read()
            if live["answered"] >= before + len(lines):
                mine = [a for a in live["answers"] if before < a["n"] <= before + len(lines)]
                return [a["untrusted_metadata"]["answer"] for a in mine]
        raise SystemExit("no answers to %r" % (lines,))

    def file(self, name):
        """Reads a file that a command wrote into the link folder."""
        with open(os.path.join(self.folder, name), encoding="utf-8") as file:
            return json.load(file)["untrusted_metadata"]["answer"]


def stage_scripts_in_link(link):
    """Copies benchmark .nss scripts inside the link folder (finding 62).

    `studio_core::agent_link::check_path` allows `script text` to read only
    from the link's own folder or the open project folder. Staging the
    scripts inside `link.folder` keeps every path inside that boundary.
    """
    source = os.path.join(HERE, "scripts")
    target = os.path.join(link.folder, "scripts")
    os.makedirs(target, exist_ok=True)
    for name in sorted(os.listdir(source)):
        src_file = os.path.join(source, name)
        if os.path.isfile(src_file):
            shutil.copy2(src_file, os.path.join(target, name))
    return target


def batches(scripts):
    """commands.txt as batches: each paragraph, without its comments."""
    with open(os.path.join(HERE, "commands.txt"), encoding="utf-8") as file:
        text = file.read().replace("{scripts}", scripts)
    found = []
    for paragraph in text.split("\n\n"):
        lines = [line.strip() for line in paragraph.splitlines()]
        lines = [line for line in lines if line and not line.startswith("#")]
        if not lines:
            continue
        if len(lines) > BATCH:
            raise SystemExit("a batch of commands.txt has %d lines, more than %d" % (len(lines), BATCH))
        found.append(lines)
    return found


def facts_of(level):
    """What of the level's facts the benchmark compares."""
    lighting = level.get("lighting", {})
    nav = level.get("nav") or {}
    return {
        "counts": level.get("counts"),
        "boxes": len(level.get("boxes", [])),
        "lights_placed": len(lighting.get("placed", [])),
        "nav_faces": nav.get("faces"),
        "nav_islands": nav.get("islands"),
        "nav_faces_apart": nav.get("apart"),
        "entry_off_the_mesh": nav.get("entry_off"),
        "conversations": sorted(level.get("conversations", [])),
        "project_items": sorted(
            (item["name"], item["copied_from"], item["shown"], item["properties"])
            for item in level.get("project_items", [])
        ),
        "project_journal": level.get("project_journal"),
        "project_scripts": sorted(level.get("project_scripts", [])),
        "script_errors": level.get("script_errors"),
        "other_areas": sorted(level.get("other_areas", [])),
        "problems": level.get("problems"),
        "object_tags": sorted(
            thing["tag"] for thing in level.get("objects", []) if thing.get("tag", "").startswith("kje_vt_")
        ),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    suffix = ".exe" if os.name == "nt" else ""
    release = os.path.join(REPO, "target", "release")
    parser.add_argument("--editor", default=os.path.join(release, "kjk-studio" + suffix))
    parser.add_argument("--kjk", default=os.path.join(release, "kjk" + suffix))
    parser.add_argument("--headless", action="store_true")
    parser.add_argument("--keep", action="store_true")
    parser.add_argument("--write-expected", action="store_true")
    parser.add_argument("--export-to")
    args = parser.parse_args()
    if not os.path.isfile(args.editor):
        raise SystemExit("%s is not there: build kjk-studio first" % args.editor)

    home = tempfile.mkdtemp(prefix="kjk-tomb-replay-")
    settings = os.path.join(kjk_folder(), "settings.json")
    if os.path.isfile(settings):
        shutil.copy(settings, home)
    env = dict(os.environ, KJK_HOME=home, KJK_EDITOR_LINK="1")
    log = open(os.path.join(home, "studio.log"), "w", encoding="utf-8")
    began = time.time()
    cmd = [args.editor, "k1", MAP, "--new-map", BASE, "--title", "Tomb of Vessk Tarn"]
    if args.headless:
        cmd.append("--headless")
    editor = subprocess.Popen(cmd, env=env, stdout=log, stderr=log, cwd=REPO)
    link = Link(home)
    failed = []

    def check(name, passed, shown):
        print("%s %s: %s" % ("PASS" if passed else "FAIL", name, str(shown)[:300]))
        if not passed:
            failed.append(name)

    try:
        started = link.wait(180)
        print("kjk Studio started in %.0f s" % started)

        # Stage scripts inside the link folder so `script text` passes path checks (finding 62).
        link_scripts = stage_scripts_in_link(link)

        # The commands.
        sent, refused = 0, []
        building = time.time()
        for lines in batches(link_scripts):
            answers = link.send(lines)
            sent += len(lines)
            for line, answer in zip(lines, answers):
                if not answer.startswith("ok"):
                    refused.append((line, answer))
        built = time.time() - building
        for line, answer in refused[:12]:
            print("   refused: %s -> %s" % (line[:90], answer[:160]))
        check("every command is answered ok", not refused, "%d commands in %.0f s, %d refused" % (sent, built, len(refused)))

        # The level's facts.
        time.sleep(4)  # the scene is drawn again a moment after the last edit
        link.send(["level"])
        facts = facts_of(link.file("level.json"))
        expected_path = os.path.join(HERE, "expected.json")
        if args.write_expected:
            with open(expected_path, "w", encoding="utf-8", newline="\n") as file:
                json.dump(facts, file, indent=2, sort_keys=True)
                file.write("\n")
            print("wrote %s: review it before keeping it" % expected_path)
        with open(expected_path, encoding="utf-8") as file:
            expected = json.load(file)
        # JSON has no tuples: compare as it reads back.
        facts = json.loads(json.dumps(facts))
        differing = sorted(key for key in expected if facts.get(key) != expected[key])
        for key in differing:
            print("   %s: expected %s, found %s" % (key, json.dumps(expected[key])[:200], json.dumps(facts.get(key))[:200]))
        check("the level's facts are as expected", not differing, "%d of %d facts differ" % (len(differing), len(expected)))

        # What the link says of the level without a person looking: the
        # floor as places, a thing's details without selecting it, and the
        # quiz read back.
        answer = link.send(["floormap 2"])[0]
        floor = link.file("floor.json") if answer.startswith("ok") else {}
        check("the floor is listed as places, with the rooms' bounds",
              len(floor.get("places", [])) > 500 and len(floor.get("rooms", [])) == 17,
              (answer, len(floor.get("places", [])), len(floor.get("rooms", []))))
        before = link.read()["selected"]
        answer = link.send(["details kje_vt_seal"])[0]
        seal = link.file("details.json") if answer.startswith("ok") else {}
        check("a thing's details are read without selecting it",
              seal.get("tag") == "kje_vt_seal" and link.read()["selected"] == before, (answer, seal.get("tag")))
        answer = link.send(["conversation kje_vt_c_term show"])[0]
        quiz_read = link.file("conversation.json") if answer.startswith("ok") else {}
        shape = (len(quiz_read.get("lines", [])), len(quiz_read.get("replies", [])), quiz_read.get("screen"))
        check("the quiz reads back: 5 lines, 13 replies, on a computer's screen", shape == (5, 13, "computer"), shape)

        # The quiz, tried with the right answers and with a wrong one.
        def quiz(picks):
            link.send(["conversation try kje_vt_c_term kje_vt_term " + picks], seconds=120)
            time.sleep(1)
            waited = time.time()
            while time.time() - waited < 180:
                live = link.read()
                if live["trying"] is None and live.get("last_try"):
                    return live["last_try"]
                time.sleep(0.3)
            raise SystemExit("the quiz's trial did not end")

        right = quiz("2 3 1")
        lines = " | ".join(right["lines"])
        check("the right answers open the seal", right["ok"] and "kje_vessk at 30" in lines and "seal is open" in lines,
              [line.strip()[:90] for line in right["lines"] if "journal" in line or "E3" in line])
        unlocked = [line.strip()[:90] for line in right["lines"] if "SetLocked" in line]
        check("the trial shows the script unlocking the seal", bool(unlocked), unlocked[:2])
        check("the trial names no missing script", "missing script" not in lines,
              [line.strip()[:90] for line in right["lines"] if "missing" in line])
        wrong = quiz("1")
        lines = " | ".join(wrong["lines"])
        check("a wrong answer does not", wrong["ok"] and "kje_vessk at 30" not in lines and "not what a Sith knows" in lines,
              [line.strip()[:90] for line in wrong["lines"] if "E4" in line])

        # The saved mod folder and packed archive.
        live = link.read()
        mod_folder = live.get("folder") or os.path.join(home, "studio", "projects", MAP)
        there = [
            os.path.isfile(os.path.join(mod_folder, "mod.toml")),
            os.path.isfile(os.path.join(mod_folder, "maps", "%s.toml" % MAP)),
            os.path.isfile(os.path.join(mod_folder, "areas", "%s.toml" % MAP)),
            os.path.isfile(os.path.join(mod_folder, "records", "quests.rec.toml")),
            not os.path.exists(os.path.join(mod_folder, "override", "global.jrl")),
            os.path.isfile(os.path.join(mod_folder, "override", "kje_vt_shroud.uti")),
            os.path.isfile(os.path.join(mod_folder, "override", "m36aa.git")),
            os.path.isfile(os.path.join(mod_folder, "override", "k37_enc_dire.utc")),
            os.path.isfile(os.path.join(mod_folder, "override", "kje_vt_open.nss")),
        ]
        check("the project saves as a mod folder", all(there), (mod_folder, there))

        answer = link.send(["export"])[0]
        check("Studio exports the mod", answer.startswith("ok"), answer)

        if os.path.isfile(args.kjk):
            chk = subprocess.run([args.kjk, "mod", "check", mod_folder], env=env, capture_output=True, text=True)
            check("kjk mod check passes", chk.returncode == 0, (chk.stdout + chk.stderr).strip())
            archive = os.path.join(home, "studio", "exports", "%s.kjkmod" % MAP)
            os.makedirs(os.path.dirname(archive), exist_ok=True)
            packed = subprocess.run(
                [args.kjk, "mod", "pack", mod_folder, "--out", archive],
                env=env, capture_output=True, text=True,
            )
            verified = subprocess.run(
                [args.kjk, "mod", "verify", archive],
                env=env, capture_output=True, text=True,
            ) if packed.returncode == 0 else packed
            check("kjk mod pack and verify pass", packed.returncode == 0 and verified.returncode == 0,
                  (packed.stdout + packed.stderr + verified.stdout + verified.stderr).strip())

        if args.export_to:
            copy_mod_folder(mod_folder, args.export_to)

        live = link.read()
        check("nothing is left unsaved", live["unsaved"] is False, live["unsaved"])
        link.send(["ui quit"])
        try:
            editor.wait(20)
        except subprocess.TimeoutExpired:
            pass
    finally:
        if editor.poll() is None:
            editor.kill()
        log.close()
        if args.keep:
            print("the run's kjk folder is kept: %s" % home)
        else:
            shutil.rmtree(home, ignore_errors=True)

    print("%.0f s in all" % (time.time() - began))
    print("TOMB REPLAY PASSES" if not failed else "TOMB REPLAY FAILS: " + "; ".join(failed))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
