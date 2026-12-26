"""Watches a living area play by itself and says what looks wrong.

    KJK_MOTION_TRACE=TEMPLATE,TEMPLATE… kjk playthrough tsl MODULE "wait 600s" --goal-seconds 9000 --profile my.toml
    watch.py MOD MODULE kjk-artifacts/runs/RUN/motion.txt

(`watch.py MOD MODULE --who` prints the names for the first line: the templates of
the residents and the tags of the area's own characters. `--diary` after the trace
prints what everybody did where, one line for each stay.) It lists what everybody
does and for how long, and every time that somebody

- stands inside something solid, or has no ground under the feet,
- goes through somebody else,
- sits, kneels or leans beside the place it was made for,
- slides over the floor with still legs, or walks on the spot,
- swings round without a step, or turns on the spot again and again,
- turns back and forth on the way, or paces up and down before something,
- treads on the spot (this one also for the area's own characters),
- walks off and comes back to the same spot without a stay in between,
- stands about for a minute, on the way or between two places.

It ends with an error when there is anything to list.
"""
import collections
import itertools
import json
import math
import os
import re
import sys
import tomllib

STEP = re.compile(r"\s*(\S+) (\d+) (\S+) (?:rest )?at ([-\d.]+),([-\d.]+)(?: z (?P<z>\S+) .*?ground (?P<ground>\S+))? .*?yaw (?P<yaw>-?\d+) legs (?P<legs>\S+) .*?acting (?:Some\((?P<clip>\d+)\)|None)")
TURNS = re.compile(r"\s*\S+\s+([\d.]+)-\S+\s+(\S+) jitters.* at (\S+)")
TREADS = re.compile(r"\s*\S+\s+([\d.]+-[\d.]+)\s+(\S+) treads in place.* at (\S+)")
# The numbers of the clips: those that play once, the loops, and what those
# over somebody's own walk add (`crates/sim_world/src/combat/idle.rs`).
ONCE, LOOP, OVER = 16_000, 26_000, 1_000
# How near a body's middle comes to a solid thing, and to another body (m).
NEAR_SOLID, NEAR_BODY = 0.15, 0.3
# How far beside its place somebody may sit or lean (m).
BESIDE = 0.03
# Who is this near to a place (m) is about to take it.
TAKES_IT = 0.3
# How far from the way it faces (degrees) somebody may walk.
ASKEW = 70
# In these clips a push moves the body, and the feet step after it.
FALLS_BACK = ("stumble", "back_off", "shove")
# A step this long (ms) or longer counts, and one shorter than this gap goes on.
LONG, GAP = 120, 200
# Nobody comes this far (m) in one step of the game (8 ms).
JUMP = 0.05
FALLS = 1000
# How far above the floor a body's origin is that stands on it, and how much
# higher nobody sees (m).
ORIGIN, ABOVE = 0.61, 0.03
# Who turns round this often on the way paces up and down: the way is looked at
# every so many metres, and two turns are not farther apart than this (s).
PACES, LEG, APART = 3, 0.5, 6
# Who stands turns no faster than this (degrees a second) without steps.
SWINGS = 200
# Who steps round for more than the first of so many seconds does not get away.
ROUND, OF = 5.0, 10.0
# Who has walked this far (m) and ends this near to where they set out has
# walked for nothing.
WALKED, BACK = 5.0, 1.0
# The longest way takes no longer than this (s).
IDLES = 90


def clip_names(path):
    """The name of each clip number, as the engine counts them."""
    text = open(path, "rb").read()
    clips = json.JSONDecoder().raw_decode(text[text.index(b"["):].decode("utf8", "ignore"))[0]
    count, names = collections.Counter(), {}
    for clip in clips:
        base = (LOOP if clip["loops"] else ONCE) + (OVER if clip.get("over") else 0)
        names[base + count[base]] = clip["name"]
        count[base] += 1
    return names


def load(path):
    with open(path, "rb") as file:
        return tomllib.load(file)


def inside(box, x, y, near):
    """Whether a body's middle is in a solid box, or `near` (m) one."""
    (cx, cy, _), (wide, deep, _) = box["centre"], box["size"]
    turn = math.radians(-box["yaw"])
    dx, dy = x - cx, y - cy
    ahead = dx * math.cos(turn) - dy * math.sin(turn)
    aside = dx * math.sin(turn) + dy * math.cos(turn)
    return abs(ahead) < wide / 2 + near and abs(aside) < deep / 2 + near


class Episodes:
    """Faults that last, one entry for each time."""

    def __init__(self):
        self.open, self.all = {}, []

    def note(self, kind, who, t, where):
        now = self.open.get((kind, who))
        if now and t - now["to"] < GAP:
            now["to"] = t
            return
        self.open[kind, who] = now = {"kind": kind, "who": who, "from": t, "to": t, "at": where}
        self.all.append(now)

    def long(self):
        return [e for e in self.all if e["to"] - e["from"] >= LONG or e["kind"].startswith(("jumps", "swings"))]


class Ways:
    """Where everybody walks, to find who paces up and down."""

    def __init__(self):
        self.legs, self.turns, self.rounds = {}, collections.defaultdict(list), []

    def stands(self, who):
        legs = self.legs.pop(who, None) or [(0, 0, 0)]
        far = sum(math.dist(one[1:], other[1:]) for one, other in itertools.pairwise(legs))
        if far > WALKED and math.dist(legs[0][1:], legs[-1][1:]) < BACK:
            self.rounds.append((who, legs[0], legs[-1][0], far))

    def walks(self, who, t, x, y):
        legs = self.legs.setdefault(who, [(t, x, y)])
        if math.dist(legs[-1][1:], (x, y)) < LEG:
            return
        legs.append((t, x, y))
        if len(legs) < 3:
            return
        (_, ax, ay), (at, bx, by), _ = legs[-3:]
        if off(math.degrees(math.atan2(by - ay, bx - ax)), math.degrees(math.atan2(y - by, x - bx))) > 115:
            self.turns[who].append((at / 1000, bx, by))

    def paces(self):
        """Who, from when to when, how often and where."""
        for who, turns in self.turns.items():
            groups = [[turns[0]]]
            for one, other in itertools.pairwise(turns):
                if other[0] - one[0] > APART:
                    groups.append([])
                groups[-1].append(other)
            for group in groups:
                if len(group) >= PACES:
                    yield who, group[0][0], group[-1][0], len(group), group[0][1:]


class Diary:
    """Where everybody was, what they did there and for how long."""

    def idles(self):
        """Who did nothing for how long, from when on."""
        for who, day in self.days.items():
            for stay in day:
                if stay["to"] - stay["from"] > IDLES * 1000 and not stay["clips"]:
                    yield who, stay

    def __init__(self, places):
        self.places, self.days = places, collections.defaultdict(list)

    def note(self, who, t, x, y, clip):
        far, place = min((math.dist((x, y), place["at"][:2]), place["id"]) for place in self.places)
        moves = not clip or "carry" in clip
        where = place if far < 0.3 and not moves else "on the way" if moves else f"{x:.0f},{y:.0f}"
        day = self.days[who]
        if not day or day[-1]["where"] != where:
            day.append({"where": where, "from": t, "clips": []})
        day[-1]["to"] = t
        family = re.sub("_(loop|start|end)$", "", clip or "")
        if family and family not in day[-1]["clips"]:
            day[-1]["clips"].append(family)

    def show(self):
        for who, day in self.days.items():
            print(who)
            for stay in day:
                long = (stay["to"] - stay["from"]) / 1000
                if stay["clips"] or long > 5:
                    print(f"  {stay['from'] / 1000:7.1f} s  {long:6.1f} s  {stay['where']:14} {', '.join(stay['clips'])}")


def off(yaw, other):
    """How far round `other` is from `yaw`, in degrees."""
    return abs((other - yaw + 180) % 360 - 180)


def sideways(yaw, dx, dy):
    """Whether somebody who faces `yaw` moves another way."""
    return off(yaw, math.degrees(math.atan2(dy, dx))) > ASKEW


def main():
    mod, module, *rest = sys.argv[1:]
    area = load(os.path.join(mod, "living", f"{module}.toml"))
    people = [resident["template"] for resident in area["resident"]]
    if rest == ["--who"]:
        print(",".join(dict.fromkeys(people + [native["tag"].lower() for native in area.get("native", [])])))
        return
    names = clip_names(os.path.join(mod, "living", "clips.bin"))
    floor = area["place"][0]["at"][2]
    boxes = [box for box in load(os.path.join(mod, "areas", f"{module}.toml"))["box"]
             if box["role"] == "solid" and box["centre"][2] - box["size"][2] / 2 < floor + 1.6]
    still = {clip + part for activity in area["activity"].values() if activity.get("seated")
             for clip in activity["clips"] for part in ("_loop", "")}
    spots = [place["at"] for place in area["place"]]
    faults, doing, last = Episodes(), collections.defaultdict(collections.Counter), {}
    turned, treads, now, together, ways = collections.Counter(), [], None, {}, Ways()
    diary, faced, steps_round = Diary(area["place"]), {}, collections.defaultdict(collections.deque)
    for line in open(rest[0], errors="ignore"):
        if turn := TURNS.match(line):
            turned[turn[2], turn[3]] += 1
        if tread := TREADS.match(line):
            treads.append(tread.groups())
        step = STEP.match(line)
        if not step or step[1] != module or step[3] not in people:
            continue
        t, who, x, y = int(step[2]), step[3], float(step[4]), float(step[5])
        if t != now:
            for (one, a), (other, b) in itertools.combinations(together.items(), 2):
                if math.dist(a, b) < NEAR_BODY:
                    faults.note("goes through somebody", f"{one} and {other}", now, a)
            now, together = t, {}
        together[who] = (x, y)
        number = int(step["clip"] or 0)
        clip = names.get(number, step["clip"])
        walks = "WALK" in step["legs"] or "RUN" in step["legs"]
        doing[who][clip or ("walks" if walks else "nothing")] += 1
        if t % 96 == 0:
            diary.note(who, t, x, y, clip)
        if clip and number % 10_000 - 6000 < OVER:
            ways.stands(who)
        elif t % 96 == 0:
            ways.walks(who, t, x, y)
        beside = min(math.dist((x, y), spot[:2]) for spot in spots)
        # A place may be near a solid thing: the knees are under the table.
        near = 0 if beside < TAKES_IT else NEAR_SOLID
        if any(inside(box, x, y, near) for box in boxes):
            faults.note("stands in something solid", who, t, (x, y))
        above = float(step["z"] or 0) - floor - ORIGIN > ABOVE
        if step["ground"] == "None" and t > FALLS and above:
            faults.note("has no ground", who, t, (x, y))
        if clip in still and beside > BESIDE:
            faults.note(f"is beside its place ({clip})", who, t, (x, y))
        yaw = int(step["yaw"])
        if t % 96 == 0:
            since, before = faced.get(who, (t, yaw))
            if not walks and off(yaw, before) * 1000 > SWINGS * max(1, t - since) and "turn_" not in (clip or ""):
                faults.note(f"swings round ({clip})", who, t, (x, y))
            faced[who] = (t, yaw)
            if "turn_" in (clip or ""):
                rounds = steps_round[who]
                rounds.append(t)
                while rounds[0] < t - OF * 1000:
                    rounds.popleft()
                if len(rounds) * 0.096 > ROUND:
                    faults.note("turns on the spot", who, t, (x, y))
        if who in last:
            before, bx, by, was = last[who]
            if (far := math.dist((x, y), (bx, by))) > JUMP and t - before <= 8 and before > 0:
                faults.note(f"jumps {100 * far:.0f} cm ({clip})", who, t, (x, y))
            fast = math.dist((x, y), (bx, by)) / max(1, t - before) * 1000
            if fast > 0.15 and not walks and not (clip or "").startswith(FALLS_BACK):
                faults.note(f"slides ({clip})", who, t, (x, y))
            elif walks and fast > 0.4 and sideways(yaw, x - bx, y - by):
                faults.note("walks backwards or sideways", who, t, (x, y))
            elif walks and fast < 0.1 and not clip and off(yaw, was) < 1:  # who turns round steps on the spot
                faults.note("walks on the spot", who, t, (x, y))
        last[who] = (t, x, y, yaw)
    if "--diary" in rest:
        return diary.show()
    total = collections.Counter()
    for of in doing.values():
        total.update(of)
    whole = max(1, sum(total.values()))
    print("  ".join(f"{name} {100 * count / whole:.1f}%" for name, count in total.most_common()))
    for who in people:
        steps = max(1, sum(doing[who].values()))
        print(f"{who:18}", "  ".join(f"{name} {100 * count / steps:.0f}%" for name, count in doing[who].most_common(8)))
    wrong = faults.long()
    for fault in wrong:
        (x, y), long = fault["at"], (fault["to"] - fault["from"]) / 1000
        print(f"{fault['from'] / 1000:8.1f} s  {fault['who']} {fault['kind']} for {long:.2f} s at {x:.1f}, {y:.1f}")
    paces = list(ways.paces())
    for who, begins, ends, count, (x, y) in paces:
        print(f"{begins:8.1f} s  {who} turns round {count} times until {ends:.1f} s at {x:.1f}, {y:.1f}")
    for who, (began, x, y), ends, far in ways.rounds:
        print(f"{began / 1000:8.1f} s  {who} walks {far:.0f} m and is back at {ends / 1000:.1f} s at {x:.1f}, {y:.1f}")
    for (who, where), count in turned.items():
        if who in people:
            print(f"{who} turns back and forth {count} times at {where}")
    for when, who, where in treads:
        print(f"{when} s  {who} treads on the spot at {where}")
    idles = list(diary.idles())
    for who, stay in idles:
        print(f"{stay['from'] / 1000:8.1f} s  {who} does nothing for {(stay['to'] - stay['from']) / 1000:.0f} s, {stay['where']}")
    count = len(wrong) + len(paces) + len(ways.rounds) + len(idles) + len(treads)
    print(f"{count} faults")
    raise SystemExit(count > 0)


if __name__ == "__main__":
    main()
