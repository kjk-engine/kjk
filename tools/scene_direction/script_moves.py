"""Follows a compiled KOTOR script step by step and tells who moves where.

A script moves somebody in two ways. It orders its owner directly, or it gives the order to somebody else with
AssignCommand. The names alone do not tell which of the two happens. So this reader keeps the stack of the script
with names in place of real objects, and follows every way through its conditions.
"""

from __future__ import annotations

import re
import struct
from dataclasses import dataclass, field
from typing import Any, Sequence

STEPS, WAYS = 200_000, 800 # a script that needs more counts as unread
ROUNDS = 2  # so often a loop is followed when nobody knows its end
MOVES = {  # routine -> whether the character is there at once
    "ActionMoveToObject": False, "ActionForceMoveToObject": False,
    "ActionMoveToLocation": False, "ActionForceMoveToLocation": False,
    "ActionJumpToObject": True, "ActionJumpToLocation": True, "JumpToObject": True, "JumpToLocation": True,
}
PLAYER, SELF = ("player", ""), ("self", "")
PLAYERS = {"GetFirstPC", "GetPCSpeaker", "GetPartyLeader"}
BY_TAG = {"GetObjectByTag", "GetWaypointByTag", "GetNearestObjectByTag"}
SLOTS = {"void": 0, "vector": 3}  # every other type takes one place on the stack
Prototype = tuple[str, str, list[str]]  # name, type of the result, types of the arguments
PROTOTYPE = re.compile(r"^\s*(\w+)\s+(\w+)\s*\((.*)\)\s*$", re.S)

COMBINE = {
    0x06: lambda a, b: int(bool(a and b)), 0x07: lambda a, b: int(bool(a or b)),
    0x08: lambda a, b: a | b, 0x09: lambda a, b: a ^ b, 0x0A: lambda a, b: a & b,
    0x0B: lambda a, b: int(a == b), 0x0C: lambda a, b: int(a != b),
    0x0D: lambda a, b: int(a >= b), 0x0E: lambda a, b: int(a > b), 0x0F: lambda a, b: int(a < b), 0x10: lambda a, b: int(a <= b),
    0x14: lambda a, b: a + b, 0x15: lambda a, b: a - b, 0x16: lambda a, b: a * b,
    0x17: lambda a, b: a / b if float in (type(a), type(b)) else int(a / b), 0x18: lambda a, b: a % b,
}


class Unknown:
    """A value that only the running game knows. Each one is a different object, so that one answer fits all its copies."""

    def __repr__(self):
        return "?"


@dataclass
class Order:
    """Commands that run later, with a copy of the stack from the moment when they were stored."""
    at: int
    stack: list
    base: int


@dataclass
class Way:
    """One way through the script."""
    at: int
    stack: list
    base: int = 0
    calls: list = field(default_factory=list)
    orders: list = field(default_factory=list)
    bases: list = field(default_factory=list)
    who: tuple = SELF
    delay: float = 0.0
    later: list = field(default_factory=list)  # (delay, number, order, who)
    moves: list = field(default_factory=list)  # (who, where, at once)
    asked: list = field(default_factory=list)  # the conditions so far that nobody knows

    def copy(self, at: int) -> "Way":
        lists = {name: list(getattr(self, name)) for name in ("stack", "calls", "orders", "bases", "later", "moves", "asked")}
        return Way(at=at, base=self.base, who=self.who, delay=self.delay, **lists)


def parse_prototype(statement: str) -> Prototype:
    """The name, the type of the result and the types of the arguments of one routine."""
    kind, name, inside = PROTOTYPE.match(statement).groups()
    depth, args, now = 0, [], ""
    for letter in inside + ",":
        depth += (letter in "[(") - (letter in "])")
        if letter == "," and depth == 0:
            args += [now.split()[0]] if now.strip() else []
            now = ""
        else:
            now += letter
    return name, kind, args


class Reader:
    def __init__(self, raw: bytes, prototypes: list[Prototype], params: str = "", numbers: Sequence[int] = ()):
        self.raw, self.prototypes, self.params, self.numbers = raw, prototypes, params, numbers
        self.steps = self.count = 0
        self.whole = True  # False when a part could not be followed

    def read(self) -> list[list[tuple]]:
        """The moves of each way through the script."""
        if len(self.raw) < 13 or self.raw[:8] != b"NCS V1.0":
            return []
        todo, done, seen = [Way(at=13, stack=[])], [], set()
        while todo:
            way = todo.pop()
            same = repr((way.at, way.stack, way.calls, way.orders, way.later, way.who, way.moves, [at for at in way.asked if way.asked.count(at) >= ROUNDS]))
            if same in seen:
                continue
            seen.add(same)
            if len(seen) > WAYS or self.steps > STEPS:
                self.whole = False
                break
            try:
                more = self.follow(way)
            except (IndexError, struct.error):
                self.whole = False
                continue
            if more is None:
                done.append(way.moves)
            else:
                todo += more
        return done

    def follow(self, way: Way) -> list[Way] | None:
        """Runs until the end, or until a condition that nobody knows. Then it gives back both ways."""
        while self.steps <= STEPS:
            self.steps += 1
            op, kind = self.raw[way.at], self.raw[way.at + 1]
            at, stack = way.at + 2, way.stack
            number = lambda form, place=at: struct.unpack_from(">" + form, self.raw, place)[0]
            following = at
            if op in (0x01, 0x03, 0x26, 0x27):  # copies between the top and a place further down
                size, following = number("h", at + 4) // 4, at + 6
                start = (way.base if op > 0x25 else len(stack)) + number("i") // 4
                if start < 0:
                    raise IndexError
                if op in (0x03, 0x27):
                    stack += stack[start:start + size]
                else:
                    stack[start:start + size] = stack[-size:]
            elif op == 0x02:
                stack.append({3: 0, 4: 0.0, 5: ""}.get(kind))
            elif op == 0x04:
                if kind == 5:
                    long = number("H")
                    stack.append(self.raw[at + 2:at + 2 + long].decode("cp1252", "replace"))
                    following = at + 2 + long
                else:
                    value = number("f" if kind == 4 else "i")
                    stack.append((SELF if value == 0 else None) if kind == 6 else value)
                    following = at + 4
            elif op == 0x05:
                self.call(way, self.prototypes[number("H")], self.raw[at + 2])
                following = at + 3
            elif op in (0x19, 0x1A, 0x22):
                value = stack.pop()
                known = isinstance(value, (int, float))
                stack.append(Unknown() if not known else -value if op == 0x19 else ~value if op == 0x1A else int(not value))
            elif 0x06 <= op <= 0x18:
                following = self.combine(op, kind, stack, at)
            elif op == 0x1B:
                del stack[len(stack) + number("i") // 4:]
                following = at + 4
            elif op == 0x1D:
                following = way.at + number("i")
            elif op == 0x1E:
                way.calls.append(at + 4)
                following = way.at + number("i")
            elif op in (0x1F, 0x25):
                value, there, following = stack.pop(), way.at + number("i"), at + 4
                if not isinstance(value, (int, float)):
                    ways = [way.copy(there), way.copy(following)]
                    for new, answer in zip(ways, (0, 1) if op == 0x1F else (1, 0)):  # the same value is often asked again
                        new.stack = [answer if each is value else each for each in new.stack]
                        new.asked.append(way.at)
                    # A loop over things that nobody can count ends after a few rounds.
                    return ways[:1] if way.asked.count(way.at) >= ROUNDS else ways
                if bool(value) == (op == 0x25):
                    following = there
            elif op == 0x20:
                if way.calls:
                    following = way.calls.pop()
                elif way.later:
                    way.later.sort(key=lambda each: each[:2])
                    way.delay, _, order, way.who = way.later.pop(0)
                    way.stack, way.base, way.orders, way.bases, following = list(order.stack), order.base, [], [], order.at
                else:
                    return None
            elif op == 0x21:
                size, start, keep = (number("h", at + 2 * i) // 4 for i in range(3))
                top = stack[-size:]
                stack[-size:] = top[start:start + keep]
                following = at + 6
            elif op in (0x23, 0x24, 0x28, 0x29):
                place = (way.base if op > 0x25 else len(stack)) + number("i") // 4
                if isinstance(stack[place], int):
                    stack[place] += 1 if op in (0x24, 0x29) else -1
                following = at + 4
            elif op == 0x2A:
                way.bases.append(way.base)
                stack.append(None)
                way.base = len(stack) - 1
            elif op == 0x2B:
                stack.pop()
                way.base = way.bases.pop()
            elif op == 0x2C:
                way.orders.append(Order(way.at + kind, list(stack), way.base))
                following = at + 8
            elif op != 0x2D:
                raise IndexError
            way.at = following
        self.whole = False
        return []

    def combine(self, op: int, kind: int, stack: list, at: int) -> int:
        """Two values become one. Vectors and structures take more than one place. Gives back where the script goes on."""
        left = right = out = 1
        if kind == 0x24:
            left = right = struct.unpack_from(">H", self.raw, at)[0] // 4
            at += 2
        elif kind in (0x3A, 0x3B, 0x3C):
            left, right = {0x3A: (3, 3), 0x3B: (3, 1), 0x3C: (1, 3)}[kind]
            out = 1 if op in (0x0B, 0x0C) else 3
        both = stack[-left - right:]
        del stack[-left - right:]
        value = None
        if left == right == 1 and all(isinstance(each, (int, float, str)) for each in both):
            try:
                value = COMBINE[op](*both)
            except (KeyError, TypeError, ZeroDivisionError, ValueError):
                pass
        elif op == 0x06 and 0 in both or op == 0x07 and 1 in both:
            value = int(op == 0x07)
        stack += [Unknown() if value is None else value for _ in range(out)]
        return at

    def call(self, way: Way, prototype: Prototype, given: int):
        name, result, kinds = prototype
        args = []
        for kind in kinds[:given]:
            if kind == "action":
                args.append(way.orders.pop() if way.orders else None)
                continue
            size = SLOTS.get(kind, 1)
            values = [way.stack.pop() for _ in range(size)]
            args.append(values[0] if size == 1 else None)
        value = self.answer(way, name, args)
        way.stack += [Unknown() if value is None else value for _ in range(SLOTS.get(result, 1))]

    def answer(self, way: Way, name: str, args: list) -> Any:
        first = args[0] if args else None
        if name in MOVES:
            way.moves.append((way.who, first, MOVES[name]))
        elif name in ("AssignCommand", "DelayCommand", "ActionDoCommand") and isinstance(args[-1], Order):
            self.count += 1
            later = isinstance(first, (int, float)) and name == "DelayCommand"
            who = first if name == "AssignCommand" else way.who
            way.later.append((way.delay + (first if later else 0), self.count, args[-1], who))
        elif name in PLAYERS or (name == "GetPartyMemberByIndex" and first == 0):
            return PLAYER
        elif name in BY_TAG:
            another = name == "GetObjectByTag" and len(args) > 1 and args[1] != 0
            return ("tag", first.lower()) if isinstance(first, str) and first and not another else None
        elif name == "GetLocation":
            return first
        elif name in ("GetStringLowerCase", "GetStringUpperCase") and isinstance(first, str):
            return first.lower()
        elif name == "GetScriptStringParameter":
            return self.params or None
        elif name == "GetScriptParameter" and isinstance(first, int) and 1 <= first <= len(self.numbers):
            return self.numbers[first - 1]
        elif name == "GetIsObjectValid" and isinstance(first, tuple):
            return 1
        return None


def settle(moves: list[dict], people: dict[str, str], spots: dict[str, str], owner: str | None) -> tuple[dict[str, dict], list[str]]:
    """Where each person of the scene stands after the script, and a sentence for each move.

    `people` and `spots` lead from a tag in small letters to a name. When a script moves somebody to a place that is
    not a spot, or to different places depending on a condition, the place stays unknown and only the sentence tells it.
    """
    state, told = {}, []
    for move in moves:
        names = []
        for one in (move["who"], move["to"]):
            tag = one[4:] if one and one.startswith("tag:") else None
            names.append(people.get(tag, tag) if tag else (owner or "the owner") if one == "self" else one)
        who, to = names
        spot = None if to == "player" or to in people.values() else spots.get(to)
        how = "jumps to" if move["at_once"] else "walks to"
        told.append(f"{who or 'somebody'} {how} {spot or to or 'an unknown place'}" + ("" if move["always"] else ", but not always"))
        if who and spot and (move["always"] or state.get(who, {"spot": spot}) == {"spot": spot}):
            state[who] = {"spot": spot}
        else:
            state.pop(who, None)
    return state, list(dict.fromkeys(told))


def moves_of(raw: bytes, prototypes: list[Prototype], params: str = "", numbers: Sequence[int] = ()) -> tuple[list[dict], bool]:
    """Everybody whom a script moves, and whether the whole script could be followed.

    `params` and `numbers` are the text and the numbers that the conversation gives to the script.
    `who` and `to` are "player", "self", "tag:<tag>" or nothing when the script finds them in another way.
    `always` is False when only some ways through the conditions move them there. The order is that of the clock.
    """
    reader = Reader(raw, prototypes, params, numbers)
    ways = reader.read()
    name = lambda one: None if not isinstance(one, tuple) else f"tag:{one[1]}" if one[0] == "tag" else one[0]
    found: dict[tuple, int] = {}
    for moves in ways:
        for key in dict.fromkeys((name(who), name(to), at_once) for who, to, at_once in moves):
            found[key] = found.get(key, 0) + 1
    return [{"who": who, "to": to, "at_once": at_once, "always": reader.whole and count == len(ways)} for (who, to, at_once), count in found.items()], reader.whole
