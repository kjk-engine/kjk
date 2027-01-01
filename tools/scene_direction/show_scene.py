"""Prints a scene file (FORMAT.md) as a script that people and agents can read.

    python show_scene.py scene.json facts.json [catalogue.json] [--silent]

With `--silent` it leaves out the names, the words, the reasons and everything that explains the scene. What is left
is what a viewer sees with the sound turned off.
"""

import json
import sys
from pathlib import Path

HOW = {"cut": "The camera cuts to", "keep": "The camera stays", "original": "The camera of the original game"}


class Script:
    def __init__(self, scene: dict, facts: dict, catalogue: dict, silent: bool):
        self.scene, self.silent = scene, silent
        self.known = {line["node"]: line for line in facts["lines"]}
        self.moves = {m["name"]: m["does"] for m in [*catalogue.get("moves", []), *scene["new_moves"]]}
        for old, new in catalogue.get("aliases", {}).items():
            self.moves.setdefault(old, self.moves.get(new, new))
        # Person A is never the player, because nobody decides who the player is.
        order = sorted(scene["cast"], key=lambda who: scene["cast"][who]["binding"]["kind"] == "player")
        self.names = {who: f"Person {chr(65 + i)}" if silent else who for i, who in enumerate(order)}

    def thing(self, to: dict) -> str:
        if to["kind"] == "dir":
            return to["value"]
        name = self.names.get(to["id"], to["id"]) if to["kind"] == "actor" else to["id"].replace("_", " ")
        return f"{name} ({to['part'].replace('_', ' ')})" if "part" in to else name

    def time(self, line: dict, at) -> tuple[float, str]:
        """When it happens, for sorting and for reading."""
        words, long = self.known[line["node"]]["words"], line["duration_s"]
        if isinstance(at, int):
            second = words[at][1]
            return second, f"{second:.1f} s" if self.silent else f"{second:.1f} s, on {at} \"{words[at][0]}\""
        if isinstance(at, str):
            return (0.0, "at the start") if at == "start" else (long, "at the end")
        if "frac" in at:
            return at["frac"] * long, f"{at['frac'] * long:.1f} s"
        second = next(h["second"] for h in line["heard"] if h["id"] == at["heard"])
        return second, f"{second:.1f} s, on a sound"

    def why(self, cue: dict, key: str = "why") -> str:
        return f" [{cue[key]}]" if cue.get(key) and not self.silent else ""

    def move(self, act: dict) -> str:
        parts = [f"size {act['size']}"] if "size" in act else []
        parts += [act[key] for key in ("side", "pace") if key in act] + act.get("quality", [])
        if "to" in act and not self.silent:
            parts.append(f"until {act['to']}")
        if act.get("optional") and not self.silent:
            parts.append("optional")
        if "target" in act:
            parts.append(f"toward {self.thing(act['target'])}")
        if "with" in act:
            parts.append(f"with {self.names[act['with']]}")
        name = "" if self.silent else f"{act['move']}: "
        return f"{name}{self.moves.get(act['move'], act['move'])} ({', '.join(parts)}){self.after(act.get('state', {}))}"

    def after(self, state: dict) -> str:
        """What is different after a movement."""
        told = []
        for key, value in state.items():
            if isinstance(value, dict):
                value = " ".join(self.names.get(v, str(v).replace("_", " ")) for v in value.values())
            told.append(f"{key.replace('_', ' ')} {str(value or 'nothing').replace('_', ' ')}")
        return f" Then: {', '.join(told)}." if told else ""

    def act(self, line: dict, act: dict) -> tuple[float, str, str]:
        at, text = self.time(line, act.get("lands_on", act.get("from")))
        return at, text, f"{self.names[act['who']]}. {self.move(act)}{self.why(act)}"

    def wait(self, who: str, wait: dict) -> str:
        looks = ", ".join(self.thing(look) for look in wait["looks"])
        feel = f" Looks {', '.join(f'{k} {v}' for k, v in wait['feel'].items())}." if wait.get("feel") else ""
        fidget = wait.get("fidget")
        now = f" Now and then: {self.moves.get(fidget['move'], fidget['move'])}" if fidget else ""
        return f"while the player chooses: {self.names[who]}. {self.moves.get(wait['base'], wait['base'])} Looks at {looks}.{feel}{now}"

    def case(self, when: dict) -> str:
        """The condition of a variant as words."""
        kind, value = next(iter(when.items()))
        if kind in ("all", "any"):
            return f" {'and' if kind == 'all' else 'or'} ".join(self.case(part) for part in value)
        if kind == "not":
            return f"not {self.case(value)}"
        return f"{kind.replace('_', ' ')} {' '.join(value.values()) if isinstance(value, dict) else value}"

    def variant(self, line: dict, variant: dict) -> list[str]:
        new = variant["override"]
        out = [f"  or, when {self.case(variant['when'])}.{self.why(variant)}"]
        out += [f"    without {name}" for name in new.get("drop_action_ids", [])]
        out += ["    {1}: {2}".format(*self.act(line, act)) for act in new.get("add_actions", [])]
        out += [f"    {self.wait(who, wait)}" for who, wait in (new.get("waits") or {}).items()]
        rest = sorted(set(new) - {"drop_action_ids", "add_actions", "waits"})
        return out + ([f"    other {', '.join(rest)}"] if rest else [])

    def line(self, line: dict) -> list[str]:
        fact, found = self.known[line["node"]], []
        for cue in line["camera"]:
            shot = f" {cue['shot'].replace('_', ' ')} of {self.thing(cue['on'])}" if cue["mode"] == "cut" else ""
            shot += "".join(f", {word} {self.thing(cue[key])}" for key, word in (("second", "with"), ("over", "over")) if key in cue)
            found.append((*self.time(line, cue["at"]), f"{HOW[cue['mode']]}{shot}.{self.why(cue)}"))
        for cue in line.get("world", []):
            found.append((*self.time(line, cue["at"]), f"{cue['prop'].replace('_', ' ')} {cue['does'].replace('_', ' ')}.{self.why(cue)}"))
        for cue in line["eyes"]:
            style = {"glance": "glances at", "avert": "looks away to"}.get(cue.get("style"), "looks at")
            found.append((*self.time(line, cue["at"]), f"{self.names[cue['who']]} {style} {self.thing(cue['to'])}."))
        for cue in line["face"]:
            feel = ", ".join(f"{name} {strength}" for name, strength in cue["feel"].items()) or "calm"
            way = f" and {cue['way']}" if cue.get("way") and not self.silent else ""
            found.append((*self.time(line, cue["at"]), f"{self.names[cue['who']]} looks {feel}{way}.{self.why(cue, 'nuance')}"))
        for act in line["actions"]:
            found.append(self.act(line, act))
        head = f"{line['node']}  {self.names.get(line['speaker'], line['speaker'])}, {line['duration_s']} s, {line['weight']}"
        if self.silent:
            head = f"{line['node']}  {self.names.get(line['speaker'], '')} {'speaks' if line['voice'] else 'is silent'}, {line['duration_s']} s"
        out = [head]
        if not self.silent:
            out += [f"  \"{fact['text']}\""] if fact.get("text") else []
            out += [f"  note {n['id']} ({n['kind']}): {n['text']}" for n in fact.get("notes", [])]
            for n in line["writer_notes"]:
                doubt = " The voice disagrees." if n.get("voice_disagrees") else ""
                out.append(f"  {n['status']} {n['id']}: {n.get('how', '')} {n.get('omit_reason', '')}".rstrip() + doubt)
            out += [f"  comes from {', '.join(line['comes_from'])}"]
            for reply in fact.get("replies", []):
                out.append(f"  reply {reply.get('edge', '')}: {reply.get('text', '')}" if isinstance(reply, dict) else f"  reply {reply}")
            out += [f"  {key}: {line[key]}" for key in ("mode", "pacing") if line.get(key)]
            out += [f"  sure {line['sure']}" + "".join(f" Question: {q}" for q in line["questions"])]
            for who, begins in line.get("resets", {}).items():
                out.append(f"  {who} is back at {begins['spot'].replace('_', ' ')}, {begins['posture'].replace('_', ' ')}")
            out += [f"  rule {line['rule']}"] if "rule" in line else []
        out += [f"  {when}: {what}" for _, when, what in sorted(found, key=lambda x: x[0])]
        for who, wait in (line["waits"] or {}).items():
            out.append(f"  {self.wait(who, wait)}")
        if not self.silent:
            for variant in line["variants"]:
                out += self.variant(line, variant)
        return out

    def whole(self) -> str:
        scene, out = self.scene, []
        if not self.silent:
            out += [scene["idea"], f"The picture to remember: {scene['image']}", f"The scene turns on {scene['turn']}.", ""]
        for who, someone in scene["cast"].items():
            begins = someone["begins"]
            hands = [f"{prop} in the {hand} hand" for hand, prop in begins["holds"].items() if prop]
            doing = self.moves.get(begins["activity"], "") if begins["activity"] else ""
            wants = "" if self.silent else f" Wants: {someone['wants']} Hides: {someone['hides'] or 'nothing'}"
            place = f"{begins['spot'].replace('_', ' ')}, {begins['posture'].replace('_', ' ')}"
            out.append(f"{self.names[who]} begins at {', '.join([place, *hands])}. {doing}{wants}".rstrip())
        for line in scene["lines"]:
            out += ["", *self.line(line)]
        return "\n".join(out)


def main():
    sys.stdout.reconfigure(encoding="utf8")
    names = [name for name in sys.argv[1:] if name != "--silent"]
    scene, facts, *rest = (json.loads(Path(name).read_text("utf8")) for name in names[:3])
    print(Script(scene, facts, rest[0] if rest else {}, "--silent" in sys.argv).whole())


if __name__ == "__main__":
    main()
