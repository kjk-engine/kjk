"""Checks a scene file of the direction (FORMAT.md) against its facts file.

    python check_scene.py scene.json facts.json [catalogue.json]

It follows every way through the conversation, also loops, and keeps track of where everyone stands and what they
hold. It prints one line for each fault and ends with 1 when there is one. A warning does not make it fail.
Needs `pip install jsonschema`.
"""

import copy
import json
import re
import sys
from pathlib import Path

from jsonschema import Draft202012Validator

SCHEMA = Path(__file__).with_name("scene.schema.json")
SPEED = {"slow": 1.0, "normal": 1.35, "fast": 2.4}  # metres in a second
SAME = 5  # so many words in a row count as a quotation
STILL = 3  # so many changes of one person are allowed in a still line, a feeling and a look can belong together
MOST = 64  # so many different situations at one line are followed
HANDS = ("left", "right")
SMILES = {"smile", "polite", "shy", "smirk", "happy", "grin", "laughing"}
ONE_SIDED = {"smirk", "contempt"}  # they lift one side of the mouth, which looks like a gimmick when it comes often
ORIGINAL_BODIES = ("animated_cut", "staged", "computer")  # here the original game moves the people and the camera
FURNITURE_AFFORDANCES = {"sit_chair", "lean_wall", "lean_rail", "work_surface", "prop_surface", "console"}
# The facts call every unknown object a prop, also these effects that nobody can touch.
AIR = re.compile(r"(^|_)(gas|smoke|steam|fog|mist|cloud)(_|$)")
STOCK_WAITS = {"stand_idle", "stand_straight"}
BEHIND = 4  # hours of the clock away from where somebody faces, from here on it needs a turn of the body
REACTS = 0.35  # seconds that a listener needs at least before anything of the line can reach them
JUMP = 1.0  # metres that nobody may jump between two lines
LEADS = 0.8  # seconds that the eyes may go before a turn of the body
HABIT = (4, 0.25)  # a look in one direction is a habit from so many lines on, and in more than this part of the lines
AT_ONCE = 0.2  # seconds in which a cut still counts as the start of the line
ARMS = {"active_arm", "left_arm", "right_arm"}
FAR = 6.0  # metres, two people in one close picture cannot be farther apart
SPINE_UNFIT_BODIES = {"droid_biped", "droid_astromech", "droid_hover", "alien_nonhuman"}
SPINE_UNFIT_LIMITS = {"no_legs", "no_hands", "no_arms", "fixed_in_place", "bound"}


WORD = re.compile(r"[^\W_]+(?:['’][^\W_]+)*")


def letters(text: str) -> list[str]:
    return WORD.findall(text.lower())


def told_runs(lines: list[dict]) -> set[tuple]:
    """Every run of SAME words in the lines of the game and in the notes of its writers."""
    texts = [text for line in lines for text in [line.get("text", "")] + [n.get("text", "") for n in line.get("notes", [])]]
    return {run for text in texts for run in runs(letters(text))}


def runs(words: list[str]) -> list[tuple]:
    return [tuple(words[i : i + SAME]) for i in range(len(words) - SAME + 1)]


def shorten_quotations(text: str, told: set[tuple]) -> str:
    """Cuts each quotation in a text down to its first two words, so that the text no longer repeats the game."""
    words = list(WORD.finditer(text))
    first = next((i for i, run in enumerate(runs(letters(text))) if run in told), None)
    if first is None:
        return text
    last = first + SAME - 1
    while last + 1 < len(words) and tuple(w.group().lower() for w in words[last + 2 - SAME : last + 2]) in told:
        last += 1
    return shorten_quotations(text[: words[first + 1].end()] + "…" + text[words[last].end() :], told)


class Check:
    def __init__(self, scene: dict, facts: dict, catalogue: dict):
        self.scene, self.facts, self.faults, self.warnings = scene, facts, [], []
        self.cast, self.props, self.spots = scene["cast"], scene["props"], facts["spots"]
        self.moves = {m["name"]: m for m in catalogue.get("moves", [])}
        # An old name leads to the movement with which it was joined.
        for old, new in catalogue.get("aliases", {}).items():
            if new in self.moves:
                self.moves.setdefault(old, self.moves[new])
        for move in scene["new_moves"]:
            if move["name"] in self.moves:
                self.fault("new_moves", f"{move['name']} is in the catalogue already")
            self.moves[move["name"]] = move
        self.known = {line["node"]: line for line in facts["lines"]}
        self.lines = {line["node"]: line for line in scene["lines"]}

    def fault(self, place: str, what: str):
        if (place, what) not in self.faults:
            self.faults.append((place, what))

    def warn(self, place: str, what: str):
        if (place, what) not in self.warnings:
            self.warnings.append((place, what))

    # Time

    def time(self, line: dict, at, end: bool = False) -> float:
        """The second of an anchor. A word counts from its beginning, or to its end with `end`."""
        long, words = line["duration_s"], self.known[line["node"]]["words"]
        if at == "start":
            return 0.0
        if at == "end":
            return long
        if isinstance(at, int):
            if line["voice_kind"] != "spoken":
                self.fault(line["node"], f"word {at} is used, but this line has no words that can be timed")
            elif at >= len(words):
                self.fault(line["node"], f"word {at} does not exist, the last one is {len(words) - 1}")
            elif at in line.get("unspoken_words", []):
                self.fault(line["node"], f"word {at} is not spoken in the recording")
            else:
                return words[at][2 if end else 1]
            return long
        if "heard" in at:
            sound = next((h for h in line["heard"] if h["id"] == at["heard"]), None)
            if sound is None:
                self.fault(line["node"], f"the sound {at['heard']} is not in heard")
                return long
            return sound["second"]
        if line["voice_kind"] == "spoken":
            self.fault(line["node"], "a share of the length is only for lines without usable words")
        return at["frac"] * long

    def span(self, line: dict, act: dict) -> tuple[float, float]:
        timing = self.moves[act["move"]]["timing"] if act["move"] in self.moves else None
        if "from" in act:
            return self.time(line, act["from"]), self.time(line, act["to"], True)
        peak = self.time(line, act["lands_on"])
        if timing is None:
            return peak, peak
        hold = act.get("hold_s", timing["hold_s"][0])
        end = peak + timing["peak_s"] + hold + timing["settle_s"]
        if "hold_until" in act:
            end = self.time(line, act["hold_until"], True) + timing["settle_s"]
        return peak - timing["prepare_s"], end

    # Names

    def target(self, place: str, to: dict):
        where = {"actor": self.cast, "prop": self.props, "spot": self.spots}.get(to["kind"])
        if where is not None and to["id"] not in where:
            self.fault(place, f"the {to['kind']} {to['id']} does not exist")

    def person(self, place: str, who: str) -> bool:
        if who not in self.cast:
            self.fault(place, f"{who} is not in the cast")
        return who in self.cast

    def condition(self, line: dict, when: dict):
        place, (kind, value) = f"{line['node']} variants", next(iter(when.items()))
        if kind in ("all", "any"):
            for part in value:
                self.condition(line, part)
        elif kind == "not":
            self.condition(line, value)
        elif kind == "came_from" and value not in line["comes_from"]:
            self.fault(place, f"nothing leads here from {value}")
        elif kind == "actor_at_spot":
            self.person(place, value["actor"])
            self.target(place, {"kind": "spot", "id": value["spot"]})
        elif kind == "fact_condition" and value not in self.facts.get("conditions", {}):
            self.fault(place, f"the facts have no condition {value}")
        elif kind in ("actor_absent", "actor_present", "wearing_helmet", "wearing_heavy_armor", "holding_weapon"):
            self.person(place, value)

    def true(self, when: dict, edge: str, state: dict, extra: dict) -> bool:
        kind, value = next(iter(when.items()))
        if kind == "all":
            return all(self.true(w, edge, state, extra) for w in value)
        if kind == "any":
            return any(self.true(w, edge, state, extra) for w in value)
        if kind == "not":
            return not self.true(value, edge, state, extra)
        if kind == "came_from":
            return edge == value
        if kind == "actor_at_spot":
            return state["people"].get(value["actor"], {}).get("spot") == value["spot"]
        if kind == "actor_present":
            return extra != {"actor_absent": value}
        return extra == {kind: value}

    # A line by itself

    def facts_kept(self):
        for key, value in self.facts["meta"].items():
            if self.scene["meta"].get(key) != value:
                self.fault("meta", f"{key} is not what the facts say")
        for who, fact in self.facts["cast"].items():
            for key, value in fact.items():
                if who in self.cast and self.cast[who].get(key) != value:
                    self.fault(f"cast {who}", f"{key} is not what the facts say")
        for who in set(self.cast) - set(self.facts["cast"]):
            self.fault(f"cast {who}", "the facts do not know this person")
        for node, fact in self.known.items():
            line = self.lines.get(node)
            if line is None:
                self.fault(node, "the line is missing")
                continue
            for key in ("voice", "voice_kind", "speaker", "duration_s", "can_wait"):
                if line[key] != fact[key]:
                    self.fault(node, f"{key} is not what the facts say")
            if line["words"] != len(fact["words"]) or set(line["comes_from"]) != set(fact["comes_from"]):
                self.fault(node, "words or comes_from is not what the facts say")
            if {n["id"]: n["kind"] for n in line["writer_notes"]} != {n["id"]: n["kind"] for n in fact.get("notes", [])}:
                self.fault(node, "not every note of the writers is answered")
            if "resets" in line and not fact.get("may_reset"):
                self.fault(node, "the facts do not allow a reset here")
            if self.facts["meta"]["staging_mode"] in ORIGINAL_BODIES:
                if line["actions"] or any("add_actions" in v["override"] for v in line["variants"]):
                    self.fault(node, "the original game moves the bodies here, so direct only faces and eyes")
                if any(cue["mode"] == "cut" for cue in line["camera"]):
                    self.fault(node, "the original game places the camera here, so do not cut")
        for node in set(self.lines) - set(self.known):
            self.fault(node, "the facts do not know this line")
        if len(self.lines) != len(self.scene["lines"]):
            self.fault("lines", "a line is there twice")

    def quotations(self):
        told = told_runs(self.known.values())

        def walk(place, part):
            if isinstance(part, dict):
                for key, value in part.items():
                    walk(place + [key], value)
            elif isinstance(part, list):
                for value in part:
                    walk(place, value)
            elif isinstance(part, str):
                if any(run in told for run in runs(letters(part))):
                    self.fault(" ".join(place), "repeats the words of the game or of a note")

        walk([], {k: v for k, v in self.scene.items() if k not in ("lines", "meta")})
        for line in self.scene["lines"]:
            walk([line["node"]], line)

    def one_line(self, line: dict):
        node, long = line["node"], line["duration_s"]
        for word in line["stress"]:
            self.time(line, word)
        for sound in line["heard"]:
            if sound["second"] > long:
                self.fault(node, f"the sound {sound['id']} comes after the end of the recording")
        for cue in line["face"]:
            if not self.person(f"{node} face", cue["who"]):
                continue
            self.time(line, cue["at"])
            someone = self.cast[cue["who"]]
            if {"face_hidden", "face_does_not_move"} & set(someone["limits"]) and cue["feel"]:
                self.fault(f"{node} face", f"nobody can see the face of {cue['who']}")
            if "way" in cue and cue["who"] != line["speaker"]:
                self.fault(f"{node} face", "way is only for the speaker")
            if cue.get("way") == "formal" and SMILES & set(cue["feel"]):
                self.fault(f"{node} face", f"{cue['who']} smiles and is formal, so leave out the way when the voice is friendly, and the smile when it is not")
            if someone["binding"]["kind"] == "player" and not cue.get("optional"):
                self.fault(f"{node} face", "a face of the player has to be optional")
        for cue in line["eyes"]:
            if self.person(f"{node} eyes", cue["who"]):
                begin = self.time(line, cue["at"])
                self.target(f"{node} eyes", cue["to"])
                if "return_to" in cue:
                    self.target(f"{node} eyes", cue["return_to"])
                if "until" in cue and self.time(line, cue["until"], True) <= begin:
                    self.fault(f"{node} eyes", "until comes before at")
                if "blind" in self.cast[cue["who"]]["limits"] and cue.get("style") == "glance":
                    self.fault(f"{node} eyes", f"{cue['who']} is blind and does not glance")
        for cue in line["camera"]:
            self.time(line, cue["at"])
            for key in ("on", "second", "over"):
                if key in cue:
                    self.target(f"{node} camera", cue[key])
        for cue in line.get("world", []):
            self.time(line, cue["at"])
            if cue["prop"] not in self.props:
                self.fault(f"{node} world", f"the prop {cue['prop']} does not exist")
        if "resets" in line and not (line["camera"] and line["camera"][0]["at"] == "start" and line["camera"][0]["mode"] != "keep"):
            self.fault(node, "a reset needs a cut at the start")
        own = {a.get("id") for a in line["actions"]}
        for variant in line["variants"]:
            self.condition(line, variant["when"])
            for name in variant["override"].get("drop_action_ids", []):
                if name not in own:
                    self.fault(f"{node} variants", f"there is no action {name} to take out")
        # Everything on one word looks like a machine.
        when = {}
        for kind, cues in (("eyes", line["eyes"]), ("camera", line["camera"]), ("face", line["face"])):
            for cue in cues:
                if isinstance(cue["at"], int):
                    when.setdefault(cue["at"], set()).add(f"{kind} {cue.get('who', '')}")
        for act in line["actions"]:
            if isinstance(act.get("lands_on"), int):
                when.setdefault(act["lands_on"], set()).add(f"body {act['who']}")
        for word, what in when.items():
            if len(what) > 3:
                self.warn(node, f"{len(what)} things change on word {word}")

    # The whole conversation

    def begins(self, someone: dict) -> dict:
        hold = {hand: someone["holds"].get(hand) for hand in HANDS}
        return {"spot": someone["spot"], "posture": someone["posture"], "holds": hold, "activity": someone["activity"]}

    def opening(self) -> dict:
        state = {"people": {who: self.begins(c["begins"]) for who, c in self.cast.items()}, "props": {}}
        for who, someone in self.cast.items():
            begins = someone["begins"]
            self.place(f"cast {who}", begins["spot"])
            self.target(f"cast {who}", begins["faces"])
            if begins["activity"] and not self.moves.get(begins["activity"], {}).get("loops"):
                self.fault(f"cast {who}", f"the activity {begins['activity']} is not a movement that can go on")
            for hand, prop in begins["holds"].items():
                if prop and self.props.get(prop, {}).get("starts_at") != {"held_by": who, "hand": hand}:
                    self.fault(f"cast {who}", f"holds {prop}, but the prop does not begin there")
                if prop and f"{hand}_hand_missing" in someone["limits"]:
                    self.fault(f"cast {who}", f"has no {hand} hand to hold {prop}")
        for name, prop in self.props.items():
            at = prop["starts_at"]
            if "held_by" in at and self.cast.get(at["held_by"], {}).get("begins", {}).get("holds", {}).get(at["hand"]) != name:
                self.fault(f"props {name}", "begins in a hand that does not hold it")
            state["props"][name] = at.get("spot") or at.get("held_by") or at.get("stowed_on")
        return state

    def place(self, place: str, spot: str):
        if spot != "off_camera" and spot not in self.spots:
            self.fault(place, f"the spot {spot} does not exist")

    def far(self, a: str, b: str) -> float:
        if a == b or "off_camera" in (a, b):
            return 0.0
        far = self.facts["distances_m"]
        return far.get(f"{a}|{b}", far.get(f"{b}|{a}", 0.0))

    def layers(self, place: str, act: dict, move: dict) -> set[str]:
        found = set(move["layers"])
        if "active_arm" in found:
            found.remove("active_arm")
            if "side" not in act:
                self.fault(place, "needs a side")
            found |= {f"{hand}_arm" for hand in HANDS if act.get("side") in (hand, "both")}
        return found

    def needs(self, place: str, act: dict, move: dict, state: dict):
        me, needs = state["people"][act["who"]], move["requires"]
        used = [hand for hand in HANDS if act.get("side") in (hand, "both")]
        if "postures" in needs and me["posture"] not in needs["postures"]:
            self.fault(place, f"needs {' or '.join(needs['postures'])}, but the posture is {me['posture']}")
        if needs.get("active_activity") and not me["activity"]:
            self.fault(place, "interrupts an activity, but there is none")
        can = self.spots.get(me["spot"], {}).get("affordances", [])
        if "spot_affordances" in needs and not set(needs["spot_affordances"]) & set(can):
            self.fault(place, f"needs {' or '.join(needs['spot_affordances'])}, which {me['spot']} does not have")
        free = {"both": list(HANDS), "active": used, "left": ["left"], "right": ["right"]}.get(needs.get("free_hands"), [])
        for hand in free:
            if me["holds"][hand]:
                self.fault(place, f"needs the {hand} hand, which holds {me['holds'][hand]}")
        if "held_prop_kinds" in needs:
            # Without a side, such as in waits, any hand can hold it.
            kinds = [self.props[me["holds"][hand]]["kind"] for hand in used or HANDS if me["holds"][hand] in self.props]
            if not set(kinds) & set(needs["held_prop_kinds"]):
                self.fault(place, f"needs {' or '.join(needs['held_prop_kinds'])} in the hand")
        if move["paired"]:
            other = act.get("with")
            if other not in self.cast:
                self.fault(place, "needs a partner in with")
            elif self.far(me["spot"], state["people"][other]["spot"]) > needs["max_partner_dist_m"]:
                self.fault(place, f"is too far away from {other}")

    def change(self, place: str, act: dict, move: dict, state: dict, length: float):
        me, new = state["people"][act["who"]], act.get("state", {})
        if new and move["interruptible"] != "commit_state":
            self.fault(place, "changes the situation, so the movement has to be commit_state")
        if "spot" in new:
            self.place(place, new["spot"])
            need = self.far(me["spot"], new["spot"]) / SPEED[act.get("pace", "normal")]
            if need > length + 0.3:
                self.fault(place, f"needs {need:.1f} s to walk to {new['spot']}, but has {length:.1f} s")
            others = [w for w, p in state["people"].items() if w != act["who"] and p["spot"] == new["spot"]]
            if others and new["spot"] != "off_camera" and not self.spots.get(new["spot"], {}).get("room_for_more"):
                self.fault(place, f"walks to {new['spot']}, where {others[0]} stands")
            me["spot"] = new["spot"]
        for key in ("posture", "activity"):
            if key in new:
                me[key] = new[key]
        for key, to in (("put_down", "at_spot"), ("stow", None), ("give", "to")):
            if key in new:
                prop, me["holds"][new[key]["hand"]] = me["holds"][new[key]["hand"]], None
                if not prop:
                    self.fault(place, f"has nothing in the {new[key]['hand']} hand for {key}")
                    continue
                state["props"][prop] = new[key][to] if to else act["who"]
                if key == "give" and self.person(place, new[key]["to"]):
                    theirs = state["people"][new[key]["to"]]["holds"]
                    if theirs[new[key]["to_hand"]]:
                        self.fault(place, f"the hand of {new[key]['to']} is not empty")
                    theirs[new[key]["to_hand"]] = prop
        if "pick_up" in new:
            prop, hand = new["pick_up"]["prop"], new["pick_up"]["hand"]
            if me["holds"][hand]:
                self.fault(place, f"the {hand} hand is not empty")
            if state["props"].get(prop) not in (me["spot"], act["who"]):
                self.fault(place, f"{prop} is not here, but at {state['props'].get(prop)}")
            me["holds"][hand], state["props"][prop] = prop, act["who"]

    def play(self, line: dict, acts: list[dict], state: dict):
        busy = {}
        for act in sorted(acts, key=lambda a: self.span(line, a)[0]):
            place, move = f"{line['node']} {act['who']} {act['move']}", self.moves.get(act["move"])
            if not self.person(place, act["who"]):
                continue
            if move is None:
                self.fault(place, "this movement is not in the catalogue and not in new_moves")
                continue
            someone, (begin, end) = self.cast[act["who"]], self.span(line, act)
            if someone["body_type"] not in move["fits"]:
                self.fault(place, f"does not fit a body of the kind {someone['body_type']}")
            if someone["binding"]["kind"] == "player" and not act.get("optional"):
                self.fault(place, "a movement of the player has to be optional")
            layers = self.layers(place, act, move)
            for hand in HANDS:
                if f"{hand}_hand_missing" in someone["limits"] and f"{hand}_arm" in layers and move["kind"] != "locomotion":
                    self.fault(place, f"uses the {hand} hand, which is missing")
            if "target" in act:
                self.target(place, act["target"])
            if begin < -0.05 and line["comes_from"] == ["start"]:
                self.fault(place, f"would have to begin {-begin:.1f} s before the line")
            if end <= begin:
                self.fault(place, "ends before it begins")
            self.needs(place, act, move, state)
            for a, b, others, name in busy.get(act["who"], []):
                if begin < b and a < end and layers & others and act.get("blend", "layer") == "layer":
                    self.fault(place, f"uses {', '.join(sorted(layers & others))} at the same time as {name}")
            busy.setdefault(act["who"], []).append((begin, end, layers, act["move"]))
            self.change(place, act, move, state, end - begin)

    def rhythm(self, line: dict):
        """Warns when an arm moves in the middle of a walk, and when two people move on the same word."""
        walks, lands = [], {}
        for act in line["actions"]:
            move = self.moves.get(act["move"])
            if move and move["kind"] == "locomotion" and "spot" in act.get("state", {}):
                walks.append((act["who"], *self.span(line, act)))
        for act in line["actions"]:
            move = self.moves.get(act["move"])
            if not move or "lands_on" not in act:
                continue
            peak = self.time(line, act["lands_on"])
            if isinstance(act["lands_on"], int):
                lands.setdefault(act["lands_on"], {})[act["who"]] = act
            if not {"active_arm", "left_arm", "right_arm"} & set(move["layers"]):
                continue
            for who, begin, end in walks:
                if who == act["who"] and begin < peak < begin + 0.7 * (end - begin):
                    self.warn(f"{line['node']} {who} {act['move']}", "lands while the same person is still walking")
        for word, people in lands.items():
            if len(people) > 1 and not any("with" in act for act in people.values()):
                self.warn(line["node"], f"{' and '.join(sorted(people))} move on the same word {word}, but a reaction needs a moment")

    def waiting(self, line: dict, waits: dict, state: dict):
        for who, wait in waits.items():
            place = f"{line['node']} waits {who}"
            if not self.person(place, who):
                continue
            base, fidget = self.moves.get(wait["base"]), wait.get("fidget")
            if not base or not base["loops"]:
                self.fault(place, f"{wait['base']} is not a movement that can go on")
            else:
                self.needs(place, {"who": who}, base, state)
            if fidget:
                move = self.moves.get(fidget["move"])
                if not move or move["loops"]:
                    self.fault(place, f"{fidget['move']} is not a single movement")
                else:
                    self.needs(place, {"who": who, **fidget}, move, state)
                if fidget["every_s"][0] > fidget["every_s"][1]:
                    self.fault(place, "every_s begins with the longer time")
            for look in wait["looks"]:
                self.target(place, look)
            for name in sorted(ONE_SIDED & set(wait.get("feel") or {})):
                self.fault(place, f"holds {name} while the player chooses, but it is only for a short moment")
        for who, someone in self.cast.items():
            if someone["presence"] == "always" and who not in waits and state["people"][who]["spot"] != "off_camera":
                self.fault(f"{line['node']} waits", f"{who} has nothing to do")

    def situations(self, line: dict) -> list[dict]:
        """The things that can be different for a player and that a variant of this line asks for."""
        found = [{}]

        def walk(when):
            kind, value = next(iter(when.items()))
            for part in value if kind in ("all", "any") else [value] if kind == "not" else []:
                walk(part)
            if kind not in ("all", "any", "not", "came_from", "actor_at_spot", "actor_present") and {kind: value} not in found:
                found.append({kind: value})

        for variant in line["variants"]:
            walk(variant["when"])
        return found

    def follow(self):
        first = self.opening()
        after = {}
        for node, line in self.lines.items():
            for edge in line["comes_from"]:
                if edge != "start":
                    after.setdefault(edge.split("->")[0], []).append((edge, node))
        # A later part of a long conversation begins where the part before it ends.
        before = {edge for part in self.facts["meta"].get("continues_from", []) for edge in part["edges"]}
        todo = [(e, node, first) for node, line in self.lines.items() for e in line["comes_from"] if e == "start" or e in before]
        seen, count, reached = set(), {}, set()
        while todo:
            edge, node, came = todo.pop()
            key = (edge, node, json.dumps(came, sort_keys=True))
            if key in seen:
                continue
            seen.add(key)
            reached.add(node)
            count[node] = count.get(node, 0) + 1
            if count[node] > MOST:
                self.warn(node, f"more than {MOST} different situations lead here, the rest was not followed")
                continue
            line = self.lines[node]
            state = copy.deepcopy(came)
            for who, begins in line.get("resets", {}).items():
                self.place(f"{node} resets", begins["spot"])
                if self.person(f"{node} resets", who):
                    state["people"][who] = self.begins(begins)
            # A script of the original game can move somebody. The facts say where that person is then.
            for who, new in self.known[node].get("script_state", {}).items():
                if self.person(f"{node} script_state", who):
                    self.place(f"{node} script_state", new.get("spot", "off_camera"))
                    state["people"][who].update(new)
            for extra in self.situations(line):
                acts, waits = list(line["actions"]), line["waits"]
                for variant in line["variants"]:
                    if self.true(variant["when"], edge, state, extra):
                        gone = variant["override"].get("drop_action_ids", [])
                        acts = [a for a in acts if a.get("id") not in gone] + variant["override"].get("add_actions", [])
                        waits = {**(waits or {}), **(variant["override"].get("waits") or {})}
                ways = [acts]
                if any(a.get("optional") and a.get("state") for a in acts):
                    ways.append([a for a in acts if not a.get("optional")])
                for way in ways:
                    then = copy.deepcopy(state)
                    self.play(line, way, then)
                    if waits:
                        self.waiting(line, waits, then)
                    if not extra:
                        todo += [(e, n, then) for e, n in after.get(node, [])]
        for node in set(self.lines) - reached:
            self.fault(node, "no way leads to this line")

    def before(self, node: str, seen: tuple = ()) -> dict | None:
        """The shot with which a line begins when it does not cut, or nothing when that depends on the way."""
        found = [self.last(edge.split("->")[0], (*seen, node)) for edge in self.lines[node]["comes_from"] if edge.split("->")[0] in self.lines]
        return found[0] if found and all(shot == found[0] for shot in found) else None

    def last(self, node: str, seen: tuple) -> dict | None:
        cuts = [cue for cue in self.lines[node]["camera"] if cue["mode"] != "keep"]
        if cuts:
            return cuts[-1] if cuts[-1]["mode"] == "cut" else None
        return None if node in seen else self.before(node, seen)

    def faces_seen(self):
        """Warns when the writers asked for something in a voice, and the camera never shows the face of the speaker."""
        for node, line in self.lines.items():
            who, shots = line["speaker"], [cue for cue in line["camera"] if cue["mode"] != "keep"]
            if not any(n["kind"] in ("acting", "comparison") and n["status"] == "used" for n in line["writer_notes"]):
                continue
            if {"face_hidden", "face_does_not_move"} & set(self.cast.get(who, {"limits": ["face_hidden"]})["limits"]):
                continue
            if not shots or shots[0]["at"] != "start":
                shots.insert(0, self.before(node))
            if all(shot and self.hides(shot, who) for shot in shots):
                self.warn(node, f"a note is about the voice of {who}, but the camera never shows this face")

    @staticmethod
    def hides(shot: dict, who: str) -> bool:
        if shot["mode"] != "cut":
            return False
        shown = [shot[key] for key in ("on", "second") if key in shot and shot[key].get("id") == who]
        if shot["shot"] == "detail":
            return not any(to.get("part") in ("face", "eyes") for to in shown)
        return not shown and shot["shot"] in ("over_shoulder", "close")

    def whole(self):
        self.faces_seen()
        for beat in self.scene["beats"]:
            if beat["from"] not in self.lines:
                self.fault("beats", f"the line {beat['from']} does not exist")
            for who in [beat["leads"], *beat["does"]]:
                if who:
                    self.person("beats", who)
        if self.scene["turn"] and self.scene["turn"] not in self.lines:
            self.fault("turn", "the line does not exist")
        acted = [line for line in self.scene["lines"] if line["voice_kind"] != "not_acted"]
        large = sum(line["weight"] == "large" for line in acted)
        if len(acted) >= 10 and large > 0.2 * len(acted):
            self.warn("weight", f"{large} of {len(acted)} lines are large, and about one in ten should be")
        still = sum(line["weight"] == "still" for line in acted)
        if len(acted) >= 6 and still < 0.4 * len(acted):
            self.warn("weight", f"only {still} of {len(acted)} lines are still, and about half should be")
        used = {}
        for line in acted:
            for move in {(act["who"], act["move"]) for act in line["actions"]}:
                used[move] = used.get(move, 0) + 1
            for who in self.cast:
                acts = sum(act["who"] == who for act in line["actions"])
                cues = sum(cue["who"] == who and cue["at"] != "start" for cue in line["face"] + line["eyes"])
                if line["weight"] == "still" and acts + cues > STILL:
                    self.warn(line["node"], f"is still, but {who} changes {acts + cues} times")
        for who in self.cast:
            spoken = [line for line in acted if line["speaker"] == who]
            lifts = [sum(self.one_sided(cue) for cue in line["face"] if cue["who"] == who) for line in acted]
            for line, times in zip(acted, lifts):
                if times > 1:
                    self.warn(line["node"], f"{who} lifts one side of the mouth {times} times, but the engine shows it once")
            often = sum(map(bool, lifts))
            if often > max(1, 0.1 * len(spoken)):
                self.warn("face", f"{who} has smirk, contempt or mocks in {often} lines and speaks {len(spoken)}, and about one in ten at most should have it")
        for (who, move), often in used.items():
            if len(acted) >= 10 and often > 0.2 * len(acted):
                self.warn("moves", f"{who} does {move} in {often} of {len(acted)} lines")
        # Soft craft warnings (never faults)
        if len(acted) >= 8:
            cuts = sum(1 for line in acted for cue in line["camera"] if cue["mode"] == "cut")
            stays = sum(1 for line in acted for cue in line["camera"] if cue["mode"] == "keep") + sum(
                1 for line in acted if not line["camera"]
            )
            if cuts > stays:
                self.warn("camera", f"{cuts} cuts outnumber {stays} stays across {len(acted)} lines")
        for line in acted:
            face_counts: dict[str, int] = {}
            for cue in line["face"]:
                face_counts[cue["who"]] = face_counts.get(cue["who"], 0) + 1
            for who, count in face_counts.items():
                if count >= 4:
                    self.warn(line["node"], f"{who} has {count} face changes in one line")
            line_acts = list(line["actions"]) + [
                act for v in line["variants"] for act in v["override"].get("add_actions", [])
            ]
            for act in line_acts:
                if act.get("move") == "straightens_spine" and act.get("who") in self.cast:
                    who = act["who"]
                    someone = self.cast[who]
                    bad_body = someone.get("body_type") in SPINE_UNFIT_BODIES
                    bad_limits = sorted(SPINE_UNFIT_LIMITS & set(someone.get("limits", [])))
                    hutt_or_droid_name = any(tok in who.lower() for tok in ("hutt", "droid"))
                    if bad_body or bad_limits or hutt_or_droid_name:
                        reasons = []
                        if bad_body:
                            reasons.append(f"body_type={someone['body_type']}")
                        if bad_limits:
                            reasons.append(f"limits={','.join(bad_limits)}")
                        if hutt_or_droid_name and not (bad_body or bad_limits):
                            reasons.append("non-humanoid/droid actor")
                        self.warn(
                            f"{line['node']} {who} straightens_spine",
                            f"human spine move assigned to non-humanoid/limited actor ({'; '.join(reasons)})",
                        )
        all_acts = [act for line in acted for act in line["actions"]]
        if len(all_acts) >= 8:
            start_acts = sum(
                1
                for act in all_acts
                if any(
                    at == "start" or (isinstance(at, int) and not isinstance(at, bool) and at == 0)
                    for at in (act.get("lands_on"), act.get("from"))
                )
            )
            if start_acts > 0.25 * len(all_acts):
                self.warn("actions", f"{start_acts} of {len(all_acts)} body actions start on start/word 0 (>25%)")
        has_props_or_furniture = bool(self.props) or any(
            set(sp.get("affordances", [])) & FURNITURE_AFFORDANCES for sp in self.spots.values()
        )
        wait_entries = [wait for line in acted if line["waits"] for wait in line["waits"].values()]
        if has_props_or_furniture and len(wait_entries) >= 4:
            stock_waits = sum(1 for wait in wait_entries if wait.get("base") in STOCK_WAITS)
            if stock_waits > 0.6 * len(wait_entries):
                self.warn(
                    "waits",
                    f"{stock_waits} of {len(wait_entries)} waits use stand_idle/stand_straight despite available props or furniture",
                )

    # Where everybody faces, and what the camera can see

    def stands(self, state: dict, to: dict) -> str | None:
        """The spot of a target, or nothing when nobody knows it."""
        if to["kind"] == "actor":
            return state.get(to["id"], {}).get("spot")
        if to["kind"] == "prop":
            at = self.props.get(to["id"], {}).get("starts_at", {})
            return at.get("spot") or state.get(at.get("held_by"), {}).get("spot")
        return to["id"] if to["kind"] == "spot" else None

    def apart(self, state: dict, who: str, to: dict) -> int | None:
        """How many hours of the clock lie between what somebody faces and a target, from 0 to 6."""
        me = state.get(who)
        if not me:
            return None
        clock = self.facts.get("clock_from", {}).get(me["spot"], {})
        front, there = clock.get(self.stands(state, me["faces"])), clock.get(self.stands(state, to))
        if front is None or there is None:
            return None
        hours = abs(front - there) % 12
        return min(hours, 12 - hours)

    def geometry(self):
        """Walks through the lines once, each one after the first line that leads to it, and looks at the picture."""
        after, seen, ends = {}, {}, {}
        first = {who: {**{key: c["begins"][key] for key in ("spot", "faces", "posture")}, "looks": self.aim(c["begins"]["faces"])} for who, c in self.cast.items()}
        for node, line in self.lines.items():
            for edge in line["comes_from"]:
                after.setdefault(edge.split("->")[0], []).append(node)
        starts = [node for node, line in self.lines.items() if not any(e.split("->")[0] in self.lines for e in line["comes_from"])]
        todo = [(node, first, None) for node in starts or list(self.lines)[:1]]
        while todo:
            node, came, shot = todo.pop(0)
            if node in seen:
                continue
            line, state = self.lines[node], copy.deepcopy(came)
            for who, new in [*line.get("resets", {}).items(), *self.known[node].get("script_state", {}).items()]:
                if who in state:
                    state[who].update({key: new[key] for key in ("spot", "faces", "posture") if key in new})
                    if "faces" in new:
                        state[who]["looks"] = self.aim(new["faces"])
            seen[node] = state
            self.skipped(line, shot, [self.lines[then] for then in after.get(node, []) if then != node])
            shot = self.look_at_line(line, state, shot)
            ends[node] = state
            todo += [(then, state, shot) for then in after.get(node, [])]
        self.jumps(ends)
        self.gazes(ends)
        self.entries()
        self.standing(seen)
        self.crowded()

    @staticmethod
    def aim(to: dict) -> tuple:
        """What somebody looks at, without the part of the body."""
        return to["kind"], to.get("id") or to.get("value")

    def gazes(self, ends: dict):
        """Warns about looks that change nothing, listeners who look at the wrong person, and the same direction again and again."""
        same, wrong, often = {}, {}, {}
        for node, line in self.lines.items():
            now = {}
            for who in self.cast:
                looks = {ends.get(edge.split("->")[0], {}).get(who, {}).get("looks") for edge in line["comes_from"]}
                now[who] = looks.pop() if len(looks) == 1 else None
            now |= {who: self.aim(new["faces"]) for who, new in line.get("resets", {}).items()}
            for cue in sorted(line["eyes"], key=lambda cue: self.time(line, cue["at"])):
                who, to = cue["who"], self.aim(cue["to"])
                if now.get(who) == to and self.time(line, cue["at"]) > AT_ONCE:
                    same.setdefault((who, to[1]), {})[node] = True
                if to[0] == "dir":
                    often.setdefault((who, to[1]), {})[node] = True
                if cue.get("style") != "glance":
                    now[who] = to
            if line["voice_kind"] != "spoken" or line["duration_s"] < 2 or line["variants"]:
                continue
            meant = {line["speaker"], self.known[node].get("listener")}
            for who in set(self.cast) - meant - {cue["who"] for cue in line["eyes"]}:
                if now[who] and now[who][0] == "actor" and now[who][1] not in meant:
                    wrong.setdefault((who, now[who][1]), {})[node] = True
        for (who, to), nodes in same.items():
            self.warn(f"{', '.join(nodes)} eyes", f"{who} looks at {to}, but does that already, so nothing moves")
        for (who, to), nodes in wrong.items():
            self.warn(f"{', '.join(nodes)} eyes", f"{who} still looks at {to} while somebody else speaks")
        for (who, to), nodes in often.items():
            if len(nodes) >= HABIT[0] and len(nodes) > HABIT[1] * len(self.lines):
                self.warn("eyes", f"{who} looks {to} in {len(nodes)} of {len(self.lines)} lines")

    def entries(self):
        """Warns when a line that another scene leads to keeps a picture that nobody knows."""
        unknown = []
        for node, line in self.lines.items():
            outside = any(edge != "start" and edge.split("->")[0] not in self.lines for edge in line["comes_from"])
            if outside and not any(cue["mode"] != "keep" and self.time(line, cue["at"]) <= AT_ONCE for cue in line["camera"]):
                unknown.append(node)
        if unknown:
            self.warn(f"{', '.join(unknown)} camera", "another scene leads here too, so nobody knows which picture stays. Cut at the start")

    def jumps(self, ends: dict):
        """Warns when a reset puts somebody in another place or posture than the line before left them in."""
        for node, line in self.lines.items():
            for who, new in line.get("resets", {}).items():
                told = []
                for before in dict.fromkeys(edge.split("->")[0] for edge in line["comes_from"]):
                    old = ends.get(before, {}).get(who)
                    if not old:
                        continue
                    if old["posture"] != new["posture"]:
                        told.append(f"{before} ({old['posture']})")
                    elif old["spot"] != new["spot"] and self.far(old["spot"], new["spot"]) > JUMP:
                        told.append(f"{before} (at {old['spot']})")
                if told:
                    self.warn(f"{node} resets", f"{who} jumps to {new['posture']} at {new['spot']} after {', '.join(told)}. Play the change, or let the line before end like this")

    def skipped(self, line: dict, shot: dict | None, then: list[dict]):
        """Warns when a player who skips the line never sees the picture that the next lines keep."""
        cuts = [cue for cue in line["camera"] if cue["mode"] == "cut"]
        if not cuts or self.time(line, cuts[-1]["at"]) <= AT_ONCE:
            return
        first = cuts[-2] if len(cuts) > 1 else shot
        if not first or first["on"].get("id") == cuts[-1]["on"].get("id"):
            return
        stuck = [new["node"] for new in then if new["voice_kind"] != "not_acted" and not any(c["mode"] != "keep" and self.time(new, c["at"]) <= AT_ONCE for c in new["camera"])]
        if stuck:
            what = f"cuts to {cuts[-1]['on'].get('id')} in the middle, and {', '.join(stuck)} keeps that picture. After a skip, it would still show {first['on'].get('id')}, so cut there too"
            self.warn(f"{line['node']} camera", what)

    def crowded(self):
        """Warns when two people begin on a spot that has room for one."""
        there = {}
        for who, someone in self.cast.items():
            there.setdefault(someone["begins"]["spot"], []).append(who)
        for spot, people in there.items():
            if len(people) > 1 and spot in self.spots and not self.spots[spot].get("room_for_more"):
                self.warn(f"cast {people[1]}", f"begins at {spot}, where {people[0]} is and where there is room for one")

    def look_at_line(self, line: dict, state: dict, shot: dict | None) -> dict | None:
        """Plays one line in the order of the clock. It changes `state` and gives back the last picture."""
        steps = [(self.time(line, cue["at"]), 0, "camera", cue) for cue in line["camera"] if cue["mode"] != "keep"]
        steps += [(self.time(line, cue["at"]), 1, "eyes", cue) for cue in line["eyes"]]
        for act in line["actions"]:
            steps.append((self.span(line, act)[0], 2, "action", act))
        for _, _, kind, cue in sorted(steps, key=lambda step: step[:2]):
            if kind == "camera":
                shot = cue if cue["mode"] == "cut" else None
                self.seen_from(line, state, cue)
            elif kind == "eyes":
                self.look(line, state, cue)
                if hidden := self.outside(cue["who"], shot):
                    self.warn(f"{line['node']} eyes", f"{cue['who']} looks somewhere, but the picture shows only {hidden}")
                if cue["who"] in state and cue.get("style") != "glance":
                    state[cue["who"]]["looks"] = self.aim(cue["to"])
            else:
                self.shown(line, cue, shot)
                new = cue.get("state", {})
                if cue["who"] in state:
                    state[cue["who"]].update({key: new[key] for key in ("spot", "faces", "posture") if key in new})
                    if cue["move"] == "turns_to" and "target" in cue and "faces" not in new:
                        state[cue["who"]]["faces"] = cue["target"]
        for who, wait in (line["waits"] or {}).items():
            if who in state and wait.get("looks"):
                state[who]["looks"] = self.aim(wait["looks"][0]) if len(wait["looks"]) == 1 else None
        return shot

    def seen_from(self, line: dict, state: dict, shot: dict):
        if shot["mode"] != "cut" or shot["on"]["kind"] != "actor":
            return
        who, place = shot["on"]["id"], f"{line['node']} camera"
        front = shot["on"].get("part", "face") in ("body", "face", "eyes", "chest") and shot.get("side") != "behind"
        hours = self.apart(state, who, shot["over"]) if "over" in shot else None
        if front and hours is not None and hours >= BEHIND and shot["over"].get("id") != who:
            self.warn(place, f"stands behind the back of {who}, because {shot['over']['id']} is not where {who} faces")
        hours = self.apart(state, who, shot["second"]) if "second" in shot and shot["shot"] in ("medium", "close") else None
        if front and "over" not in shot and shot.get("second", {}).get("kind") != "actor" and hours is not None and hours <= 1:
            self.warn(place, f"{shot['second']['id']} cannot be behind {who}, because {who} faces it")
        for key in ("over", "second"):
            other = shot.get(key, {})
            if other.get("kind") != "actor" or other["id"] not in self.cast:
                continue
            here, there = self.stands(state, shot["on"]), self.stands(state, other)
            if here and there and self.far(here, there) > FAR and shot["shot"] in ("two", "over_shoulder", "close"):
                self.warn(place, f"shows {who} and {other['id']} together, but they are {self.far(here, there):.0f} m apart")
            if self.cast[other["id"]]["presence"] != "always" and not line["variants"] and not line["questions"]:
                self.warn(place, f"needs {other['id']}, who can be absent, and no variant covers that")

    def look(self, line: dict, state: dict, cue: dict):
        who, place = cue["who"], f"{line['node']} eyes"
        if who not in self.cast:
            return
        hours, at = self.apart(state, who, cue["to"]), self.time(line, cue["at"])
        turns = any(act["who"] == who and (act["move"] == "turns_to" or "faces" in act.get("state", {})) and 0 <= self.span(line, act)[0] - at <= LEADS for act in line["actions"])
        if hours is not None and hours > BEHIND and not turns:
            self.warn(place, f"{who} looks at {cue['to']['id']}, which lies behind, without a turn of the body")
        if {"blind", "face_hidden"} & set(self.cast[who]["limits"]) and cue.get("head_follow", 1) < 0.9:
            self.warn(place, f"{who} has to turn the whole head, so head_follow is 1")

    @staticmethod
    def outside(who: str, shot: dict | None) -> str:
        """The people in the picture when `who` is not one of them, and nothing when `who` can be seen."""
        if not shot or shot["shot"] in ("wide", "full"):
            return ""
        seen = {shot[key]["id"] for key in ("on", "second", "over") if shot.get(key, {}).get("kind") == "actor"}
        return "" if who in seen else ", ".join(sorted(seen))

    def shown(self, line: dict, act: dict, shot: dict | None):
        """Warns when the picture leaves out the movement."""
        move = self.moves.get(act["move"])
        if not shot or not move:
            return
        place = f"{line['node']} {act['who']} {act['move']}"
        if hidden := self.outside(act["who"], shot):
            if not (act.get("optional") and act.get("state")):
                self.warn(place, f"is outside the picture, which shows {hidden}")
        elif not act.get("optional") and shot["shot"] == "close" and ARMS & set(move["layers"]) and "head" not in move["layers"] and "face" not in move["layers"]:
            self.warn(place, "moves an arm, but the close picture shows only the face")

    def standing(self, seen: dict):
        """Warns when nobody uses the room."""
        meta, acted = self.facts["meta"], [line for line in self.scene["lines"] if line["voice_kind"] != "not_acted"]
        people = [who for who, c in self.cast.items() if c["body_type"] in ("humanoid", "wookiee") and c["binding"]["kind"] != "player" and not {"bound", "no_legs"} & set(c["limits"])]
        if meta["staging_mode"] != "anchored" or len(acted) < 5 or not people:
            return
        used = {(state[who]["spot"], state[who]["posture"]) for state in seen.values() for who in people if who in state}
        if any(posture != "stand" or set(self.spots.get(spot, {}).get("affordances", [])) & (FURNITURE_AFFORDANCES | {"doorway"}) for spot, posture in used):
            return
        near = {
            (round(self.far(spot, other), 1), other)
            for spot, _ in used
            for other, what in self.spots.items()
            if 0 < self.far(spot, other) <= 5 and not AIR.search(other) and set(what.get("affordances", [])) & (FURNITURE_AFFORDANCES | {"doorway"})
        }
        if near:
            metres, other = min(near)
            self.warn("floor", f"everybody stands on open floor for {len(acted)} lines, and {other} is {metres} m away")

    def reactions(self, line: dict):
        """Warns about a listener who reacts before the words, and about one person who changes everywhere at once."""
        if line["voice_kind"] == "spoken" and line["duration_s"] > 1.5:
            early = [("face", c, c["at"]) for c in line["face"] if c["feel"]] + [("body", a, a["lands_on"]) for a in line["actions"] if "lands_on" in a]
            for what, cue, at in early:
                if cue["who"] != line["speaker"] and at != "start" and self.time(line, at) < REACTS:
                    self.warn(line["node"], f"{cue['who']} reacts with the {what} before the words can be understood")
        when = {}
        cues = [("face", c["who"], c["at"]) for c in line["face"]] + [("eyes", c["who"], c["at"]) for c in line["eyes"]]
        for kind, who, at in [*cues, *(("body", a["who"], a["lands_on"]) for a in line["actions"] if "lands_on" in a)]:
            if isinstance(at, int) and at > 0:
                when.setdefault((who, at), set()).add(kind)
        for (who, word), kinds in when.items():
            if len(kinds) == 3:
                self.warn(line["node"], f"eyes, face and body of {who} change on the same word {word}, but the eyes go first")

    @staticmethod
    def one_sided(cue: dict) -> bool:
        return bool(ONE_SIDED & set(cue["feel"])) or cue.get("way") == "mocks"

    def run(self) -> bool:
        self.facts_kept()
        if not any("facts" in what or "missing" in what for _, what in self.faults):
            for line in self.scene["lines"]:
                self.one_line(line)
                self.rhythm(line)
                self.reactions(line)
            self.follow()
            self.whole()
            if not self.faults and self.facts["meta"]["staging_mode"] not in ORIGINAL_BODIES:
                self.geometry()
        self.quotations()
        return not self.faults


def check(scene: dict, facts: dict, catalogue: dict) -> tuple[list, list]:
    wrong = [
        (" ".join(map(str, e.path)) or "the file", e.message[:300])
        for e in sorted(Draft202012Validator(json.loads(SCHEMA.read_text("utf8"))).iter_errors(scene), key=lambda e: list(map(str, e.path)))
    ]
    if wrong:
        return wrong, []
    done = Check(scene, facts, catalogue)
    done.run()
    return done.faults, done.warnings


def main() -> int:
    scene, facts, *rest = (json.loads(Path(name).read_text("utf8")) for name in sys.argv[1:4])
    faults, warnings = check(scene, facts, rest[0] if rest else {})
    for place, what in warnings:
        print("warning:", f"{place}:", what)
    for place, what in faults:
        print("fault:", f"{place}:", what)
    print(len(faults), "faults,", len(warnings), "warnings")
    return bool(faults)


if __name__ == "__main__":
    sys.exit(main())
