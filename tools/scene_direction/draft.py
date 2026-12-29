"""Turns the short drafts of one job (DRAFT.md) into finished scenes, checks them and prints them.

    python draft.py job.json [scene ...]

`packet.py` writes `job.json`. For each scene, this program reads `<scene>/draft.json` beside it and writes
`body.json`, `face.json`, `camera.json`, `scene.json`, `printed.txt`, `silent.txt` and `treatment.md`. It fills in
everything that the facts and the listening report already say, so a writer never copies it. It prints every fault and
every warning, and ends with 1 when there is a fault.
"""

import copy
import json
import sys
from datetime import datetime
from pathlib import Path

import check_scene
import join
import show_scene

DIRECTIONS = ("down", "away", "aside", "up", "ahead")
PLAN = {"idea", "image", "floor", "turn", "beats", "cast", "props", "new_moves", "lines"}
ANCHORS = ("at", "until", "lands_on", "hold_until", "from", "to")
TARGETS = ("to", "return_to", "target", "on", "second", "over", "faces")
MOVE = {"name", "does", "kind", "layers", "goes_on", "commit", "posture", "empty_hands", "holds", "spot", "partner_within_m", "touches", "seconds", "stand_in"}
CLIPS = json.loads(check_scene.SCHEMA.read_text("utf8"))["$defs"]["StandInClip"]["enum"]
SOUNDS = json.loads(check_scene.SCHEMA.read_text("utf8"))["$defs"]["HeardSound"]["properties"]["kind"]["enum"]
NEAREST = {"breath": "exhale", "intake": "inhale", "scoff": "snort", "choke": "gasp", "stutter": "pause", "stammer": "pause", "hesitation": "pause"}
PART_OF = {key: part for part, keys in join.LINE.items() for key in keys - {"waits"}}


class Draft:
    def __init__(self, draft: dict, facts: dict, heard: dict):
        self.draft, self.facts, self.heard = copy.deepcopy(draft), facts, heard
        self.faults, self.warnings = [], []
        self.known = {line["node"]: line for line in facts["lines"]}
        self.told = check_scene.told_runs(facts["lines"])
        self.cast = facts["cast"]
        self.props = self.draft.get("props") or {}
        self.player = next((who for who, c in self.cast.items() if c["binding"]["kind"] == "player"), None)

    def fault(self, place: str, what: str):
        self.faults.append((place, what))

    # Short forms

    def target(self, place: str, given):
        """`kreia.face`, `winch` and `aside` stand for the long form of a target."""
        if not isinstance(given, str):
            return given
        name, _, part = given.partition(".")
        if name in self.cast:
            return {"kind": "actor", "id": name, **({"part": part} if part else {})}
        if name in self.props:
            return {"kind": "prop", "id": name}
        if name in self.facts["spots"]:
            return {"kind": "spot", "id": name}
        if name in DIRECTIONS:
            return {"kind": "dir", "value": name}
        self.fault(place, f"{given} is no person, prop, spot or direction of this scene")
        return {"kind": "dir", "value": "ahead"}

    @staticmethod
    def anchor(given):
        """`h1` stands for a sound of the report, and `40%` for a share of the length."""
        if isinstance(given, str) and given not in ("start", "end"):
            if given.endswith("%"):
                return {"frac": round(float(given[:-1]) / 100, 3)}
            return {"heard": given}
        return given

    def begins(self, place: str, given: dict) -> dict:
        given = {"posture": "stand", "holds": {}, "activity": None, **given}
        given["faces"] = self.target(place, given.get("faces", "ahead"))
        return given

    def cue(self, place: str, given: dict, speaker: str, kind: str) -> dict:
        """One entry of face, eyes, actions, camera or world."""
        cue = dict(given)
        # In `eyes`, `to` is what somebody looks at. In an action, it is the end, and in `world` it is the name of a spot.
        for key in ANCHORS:
            if key in cue and (key != "to" or kind == "actions"):
                cue[key] = self.anchor(cue[key])
        for key in TARGETS:
            if key in cue and (key != "to" or kind == "eyes"):
                cue[key] = self.target(place, cue[key])
        if "faces" in cue.get("state", {}):
            cue["state"] = {**cue["state"], "faces": self.target(place, cue["state"]["faces"])}
        cue.setdefault("who", speaker)
        if cue["who"] == self.player:
            cue["optional"] = True
        return cue

    def cues(self, place: str, key: str, given: list, speaker: str) -> list:
        found = []
        for one in given:
            cue = self.cue(f"{place} {key}", one, speaker, key)
            if key in ("camera", "world"):
                cue.pop("who", None)
                cue.pop("optional", None)
                if key == "camera":
                    cue.setdefault("mode", "cut" if "shot" in cue else "keep")
            if key == "actions":
                cue.setdefault("size", 0.3)
            if key != "actions":
                cue.setdefault("at", "start")
            found.append(cue)
        return found

    def wait(self, place: str, given: dict) -> dict:
        wait = dict(given)
        if "looks" in wait:
            looks = wait["looks"] if isinstance(wait["looks"], list) else [wait["looks"]]
            wait["looks"] = [self.target(place, look) for look in looks]
        return wait

    def users(self, name: str) -> list[str]:
        """The body types of everybody who does a movement in this draft."""
        found = set()

        def walk(part, who):
            if isinstance(part, dict):
                who = part.get("who", who)
                if name in (part.get(key) for key in ("move", "base", "rest", "activity")):
                    found.add(who)
                for key, value in part.items():
                    walk(value, key if key in self.cast else who)
            elif isinstance(part, list):
                for value in part:
                    walk(value, who)

        walk(self.draft.get("cast") or {}, None)
        for node, line in (self.draft.get("lines") or {}).items():
            walk(line, self.known.get(node, {}).get("speaker"))
        return sorted({self.cast[who]["body_type"] for who in found if who in self.cast}) or ["humanoid"]

    def movement(self, given: dict) -> dict:
        """The long form of a new movement. The short form uses the words that the catalogue in the packet uses."""
        if "timing" in given:
            return given
        name, some = given.get("name", "?"), lambda value: [value] if isinstance(value, str) else value
        for key in sorted(set(given) - MOVE):
            self.fault(f"new_moves {name}", f"{key} does not belong here")
        layers, on, partner = some(given["layers"]), bool(given.get("goes_on")), given.get("partner_within_m")
        long = given.get("seconds", 1.0)
        needs = {"postures": some(given.get("posture")), "free_hands": given.get("empty_hands"), "held_prop_kinds": some(given.get("holds"))}
        needs |= {"spot_affordances": some(given.get("spot")), "max_partner_dist_m": partner}
        clip = given.get("stand_in", "none")
        return {
            "name": name,
            "does": given["does"],
            "kind": given.get("kind", "paired" if partner else "activity" if on else "gesture"),
            "layers": layers,
            "loops": on,
            "paired": bool(partner),
            "contact": "hand_to_body" if partner else "none",
            **({"contact_bone": given.get("touches", "shoulder")} if partner else {}),
            "timing": {"prepare_s": 0.3, "peak_s": 1.0, "hold_s": [0, 0], "settle_s": 0.3}
            if on
            else {"prepare_s": round(0.3 * long, 2), "peak_s": round(0.4 * long, 2), "hold_s": [0, 3], "settle_s": round(0.3 * long, 2)},
            "requires": {key: value for key, value in needs.items() if value},
            "fits": self.users(name),
            "params": ["size", "quality", "target", *(["side"] if "active_arm" in layers else [])],
            "interruptible": "commit_state" if given.get("commit") else "blend_out",
            "stand_in": clip if clip in CLIPS else "none",
        }

    # A line

    def sound(self, told: dict) -> dict:
        """Older reports name more kinds of sounds, such as a growl. The nearest kind stands for them, with the name in the note.
        A note may quote the line, but the scene may not, so a quotation keeps only its first two words."""
        sound = {k: told[k] for k in ("id", "second", "kind", "strength", "note") if k in told}
        if sound["kind"] not in SOUNDS:
            sound |= {"kind": NEAREST.get(told["kind"], "groan"), "note": f"{told['kind']}. {told.get('note') or ''}".strip()}
        if sound.get("note"):
            sound["note"] = check_scene.shorten_quotations(sound["note"], self.told)
        return sound

    def report(self, node: str) -> dict:
        """What the listener heard. The writer gets it for nothing and can still overrule it."""
        told = self.heard.get(self.known[node].get("voice")) or {}
        if told.get("heard") is False:
            return {}
        long = self.known[node]["duration_s"]
        words = len(self.known[node]["words"])
        silent = [w for w in told.get("unspoken_words") or [] if w < words]
        found = {
            "heard": [self.sound(s) for s in told.get("sounds") or [] if s["second"] <= long],
            "unspoken_words": silent,
            "stress": [w for w in told.get("stress") or [] if w < words and w not in silent][:3],
        }
        return {key: value for key, value in found.items() if value}

    def line(self, node: str, given: dict, rest: dict) -> dict:
        fact, line = self.known[node], dict(given)
        speaker = fact["speaker"]
        for key, value in self.report(node).items():
            line.setdefault(key, value)
        for key in ("face", "eyes", "actions", "camera", "world"):
            if key in line:
                line[key] = self.cues(node, key, line[key], speaker)
        if isinstance(line.get("writer_notes"), dict):
            line["writer_notes"] = [{"id": name, **({"how": how} if isinstance(how, str) else how)} for name, how in line["writer_notes"].items()]
        if "resets" in line:
            line["resets"] = {who: self.begins(f"{node} resets", b) for who, b in line["resets"].items()}
        waits = {who: self.wait(f"{node} waits", wait) for who, wait in (line.pop("waits", None) or {}).items()}
        if fact["can_wait"]:
            for who, someone in self.cast.items():
                usual = rest.get(who)
                if who in waits or usual or someone["presence"] == "always":
                    waits[who] = {**({"base": usual} if usual else {}), **waits.get(who, {})}
            line["waits"] = waits
        elif waits:
            self.fault(node, "nobody waits here, because the player has no choice")
        for variant in line.get("variants", []):
            new = variant["override"]
            for key, name in (("add_actions", "actions"), ("face", "face"), ("eyes", "eyes"), ("camera", "camera")):
                if key in new:
                    new[key] = self.cues(f"{node} variants", name, new[key], speaker)
            if new.get("waits"):
                new["waits"] = {who: self.wait(f"{node} variants", wait) for who, wait in new["waits"].items()}
        return line

    def first_faces(self):
        """Warns when the face of an earlier line would stay by accident."""
        bare = []
        for node, fact in self.known.items():
            who, line = fact["speaker"], (self.draft.get("lines") or {}).get(node) or {}
            someone = self.cast.get(who)
            if not fact.get("voice") or not someone or someone["body_type"] != "humanoid" or {"face_hidden", "face_does_not_move"} & set(someone["limits"]):
                continue
            if not any(cue.get("who", who) == who and cue.get("at", "start") in ("start", 0) for cue in line.get("face", [])):
                bare.append(node)
        if bare:
            self.warnings.append((", ".join(bare), "the speaker has no face at the start, so the face of the line before stays"))

    # The scene

    def parts(self) -> dict[str, dict]:
        """The three parts that `join.py` takes."""
        for key in sorted(set(self.draft) - PLAN):
            self.fault("draft", f"{key} does not belong here")
        body = {key: self.draft[key] for key in ("idea", "image", "turn", "beats") if key in self.draft}
        body["new_moves"] = [self.movement(move) for move in self.draft.get("new_moves") or []]
        body["props"] = {name: {**prop, "label": prop.get("label", "")} for name, prop in self.props.items()}
        rest, body["cast"] = {}, {}
        for who, own in (self.draft.get("cast") or {}).items():
            own = dict(own)
            rest[who] = own.pop("rest", None)
            own["begins"] = self.begins(f"cast {who}", own.get("begins") or {})
            body["cast"][who] = own
        parts = {"body": {**body, "lines": {}}, "face": {"lines": {}}, "camera": {"lines": {}}}
        lines = self.draft.get("lines") or {}
        for node in sorted(set(lines) - set(self.known)):
            self.fault(node, "the facts do not know this line")
        for node in self.known:
            for key, value in self.line(node, lines.get(node) or {}, rest).items():
                self.sort_in(node, key, value, {name: part["lines"].setdefault(node, {}) for name, part in parts.items()})
        return parts

    def sort_in(self, node: str, key: str, value, into: dict[str, dict]):
        if key in PART_OF:
            into[PART_OF[key]][key] = value
        elif key == "waits":
            for name, keys in join.WAITS.items():
                into[name]["waits"] = {who: {k: v for k, v in wait.items() if k in keys} for who, wait in value.items()}
        elif key == "variants":
            split = {"body": ("drop_action_ids", "add_actions"), "face": ("face", "eyes"), "camera": ("camera",)}
            for name, keys in split.items():
                for variant in value:
                    new = {k: v for k, v in variant["override"].items() if k in keys}
                    if name in join.WAITS and variant["override"].get("waits"):
                        waits = {w: {k: v for k, v in wait.items() if k in join.WAITS[name]} for w, wait in variant["override"]["waits"].items()}
                        if any(waits.values()):
                            new["waits"] = waits
                    if new:
                        into[name].setdefault("variants", []).append({**variant, "override": new})
        elif key == "why_original":
            into["body"]["original_overrides"] = {"why": value}
        elif key in ("sure", "questions"):
            into["body"][key] = value
        else:
            self.fault(node, f"{key} does not belong here")

    def treatment(self) -> str:
        """The plan of the scene as text, for people and for critics."""
        told = self.draft
        out = [f"# {self.facts['meta']['scene']}", ""]
        out += [f"**{name}.** {told.get(key) or 'none'}" for name, key in (("Idea", "idea"), ("Picture", "image"), ("Turn", "turn"), ("Floor", "floor"))]
        out += ["**Beats.**"]
        for beat in told.get("beats") or []:
            out.append(f"- {beat['from']}, {beat.get('leads') or 'nobody'} leads. " + " ".join(f"{who} {does}." for who, does in beat["does"].items()))
        return "\n".join(out) + "\n"


def by_voice(report) -> dict:
    """The listening report by the name of the recording. It comes as a list or inside an object."""
    if isinstance(report, dict):
        report = report.get("recordings") or list(report.values())
    return {entry["voice"]: entry for entry in report or [] if isinstance(entry, dict) and entry.get("voice")}


def make(folder: Path, facts: dict, catalogue: dict, heard: dict) -> tuple[list, list]:
    """All files of one scene. A fault in the form of the draft stops before the scene is made."""
    given = json.loads((folder / "draft.json").read_text("utf8"))
    try:
        draft = Draft(given, facts, heard)
        parts = draft.parts()
        draft.first_faces()
        if draft.faults:
            return draft.faults, draft.warnings
        scene = join.join(facts, parts, catalogue["version"])
    except join.Wrong as wrong:
        return [("draft", str(wrong))], []
    except (KeyError, TypeError, AttributeError, ValueError) as wrong:
        return [("draft", f"has the wrong form, {type(wrong).__name__}: {wrong}")], []
    write = lambda name, data: (folder / name).write_text(data if isinstance(data, str) else json.dumps(data, ensure_ascii=False, indent=1) + "\n", "utf8")
    for name, part in parts.items():
        write(f"{name}.json", part)
    write("scene.json", scene)
    write("treatment.md", draft.treatment())
    faults, warnings = check_scene.check(scene, facts, catalogue)
    if not faults:
        for name, silent in (("printed.txt", False), ("silent.txt", True)):
            write(name, show_scene.Script(scene, facts, catalogue, silent).whole() + "\n")
    return faults, draft.warnings + warnings


def main() -> int:
    path = Path(sys.argv[1])
    job, read = json.loads(path.read_text("utf8")), lambda name: json.loads(Path(name).read_text("utf8"))
    catalogue, wrong, lines = read(job["catalogue"]), 0, 0
    heard = by_voice(read(job["heard"])) if job.get("heard") else {}
    for scene, facts_path in job["scenes"].items():
        if sys.argv[2:] and scene not in sys.argv[2:]:
            continue
        folder, facts = path.parent / scene, read(facts_path)
        try:
            faults, warnings = make(folder, facts, catalogue, heard)
        except FileNotFoundError:
            faults, warnings = [("draft", "is missing")], []
        except json.JSONDecodeError as bad:
            faults, warnings = [("draft", f"is not JSON: {bad}")], []
        for kind, found in (("warning", warnings), ("fault", faults)):
            for place, what in found:
                print(f"{scene} {kind}: {place}: {what}")
        print(f"{scene}: {len(faults)} faults, {len(warnings)} warnings")
        wrong += len(faults)
        lines += len(facts["lines"])
    with (path.parent / "log.md").open("a", encoding="utf8") as log:
        log.write(f"- {datetime.now():%Y-%m-%d %H:%M:%S}: checked {lines} lines, {wrong} faults\n")
    return bool(wrong)


if __name__ == "__main__":
    sys.exit(main())
