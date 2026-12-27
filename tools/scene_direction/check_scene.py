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


def letters(text: str) -> list[str]:
    return re.findall(r"[^\W_]+(?:['’][^\W_]+)*", text.lower())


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
        told = set()
        for fact in self.known.values():
            for text in [fact.get("text", "")] + [n.get("text", "") for n in fact.get("notes", [])]:
                w = letters(text)
                told |= {tuple(w[i : i + SAME]) for i in range(len(w) - SAME + 1)}

        def walk(place, part):
            if isinstance(part, dict):
                for key, value in part.items():
                    walk(place + [key], value)
            elif isinstance(part, list):
                for value in part:
                    walk(place, value)
            elif isinstance(part, str):
                w = letters(part)
                if any(tuple(w[i : i + SAME]) in told for i in range(len(w) - SAME + 1)):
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

    @staticmethod
    def one_sided(cue: dict) -> bool:
        return bool(ONE_SIDED & set(cue["feel"])) or cue.get("way") == "mocks"

    def run(self) -> bool:
        self.facts_kept()
        if not any("facts" in what or "missing" in what for _, what in self.faults):
            for line in self.scene["lines"]:
                self.one_line(line)
                self.rhythm(line)
            self.follow()
            self.whole()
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
