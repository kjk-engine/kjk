"""Tests for the reader of compiled scripts, with small scripts that are put together here."""

import struct
import unittest

import script_moves

ROUTINES = [script_moves.parse_prototype(each) for each in (
    "object GetObjectByTag(string sTag, int nNth=0)", "void JumpToObject(object oTo, int bWalkStraight=TRUE)",
    "void AssignCommand(object oActor, action aCommand)", "void DelayCommand(float fSeconds, action aCommand)",
    "object GetFirstPC()", "int GetGlobalBoolean(string sName)", "void ActionMoveToObject(object oTo, int bRun=FALSE, float fRange=1.0f)",
    "vector GetPosition(object oTarget)",
    "int GetScriptParameter(int nIndex)",
)]
NUMBERS = {name: number for number, (name, _, _) in enumerate(ROUTINES)}
PEOPLE, SPOTS = {"bastila": "bastila", "darthmalak": "malak"}, {"wp_door": "door", "wp_hall": "hall"}
RETURN = b"\x20\x00"


def script(*parts: bytes) -> bytes:
    code = b"".join(parts) + RETURN
    return b"NCS V1.0B" + struct.pack(">I", 13 + len(code)) + code


def number(value: int) -> bytes:
    return b"\x04\x03" + struct.pack(">i", value)


def seconds(value: float) -> bytes:
    return b"\x04\x04" + struct.pack(">f", value)


def text(value: str) -> bytes:
    return b"\x04\x05" + struct.pack(">H", len(value)) + value.encode()


def call(name: str, given: int) -> bytes:
    return b"\x05\x00" + struct.pack(">HB", NUMBERS[name], given)


def jump(op: int, over: bytes) -> bytes:
    return bytes([op, 0]) + struct.pack(">i", 6 + len(over)) + over


def later(code: bytes) -> bytes:
    return b"\x2c\x10" + struct.pack(">ii", 0, 0) + jump(0x1D, code + RETURN)


def thing(tag: str) -> bytes:
    return text(tag) + call("GetObjectByTag", 1)


def jumps(tag: str) -> bytes:
    return thing(tag) + call("JumpToObject", 1)


def order(who: bytes, code: bytes) -> bytes:
    return later(code) + who + call("AssignCommand", 2)


def when(name: str, code: bytes) -> bytes:
    return text(name) + call("GetGlobalBoolean", 1) + jump(0x1F, code)


PLAYER = call("GetFirstPC", 0)
IF_EITHER = (  # "A || B" as the compiler of the games writes it, which asks the same value twice
    text("A") + call("GetGlobalBoolean", 1) + b"\x03\x01" + struct.pack(">ih", -4, 4)
    + jump(0x1F, b"\x03\x01" + struct.pack(">ih", -4, 4) + b"\x1f\x00" + struct.pack(">i", 6 + len(text("B")) + 5))
    + text("B") + call("GetGlobalBoolean", 1) + b"\x07\x20"
)
CASES = {
    "the owner": (jumps("wp_door"), {"owner": "door"}, ["owner jumps to door"]),
    "each order to its own person": (
        order(thing("DarthMalak"), jumps("wp_door")) + order(PLAYER, jumps("wp_hall")) + thing("bastila") + b"\x1b\x00" + struct.pack(">i", -4),
        {"malak": "door", "player": "hall"},
        ["malak jumps to door", "player jumps to hall"],
    ),
    "the later order counts": (
        later(jumps("wp_hall")) + seconds(2.0) + call("DelayCommand", 2) + jumps("wp_door"),
        {"owner": "hall"},
        ["owner jumps to door", "owner jumps to hall"],
    ),
    "one condition": (when("A", jumps("wp_door")), {"owner": "door"}, ["owner jumps to door, but not always"]),
    "two places": (
        when("A", jumps("wp_door")) + when("B", jumps("wp_hall")),
        {},
        None,
    ),
    "to a person": (
        order(thing("bastila"), seconds(1.0) + number(0) + PLAYER + call("ActionMoveToObject", 3)),
        {},
        ["bastila walks to player"],
    ),
    "a condition with two parts": (IF_EITHER + jump(0x1F, jumps("wp_door")), {"owner": "door"}, ["owner jumps to door, but not always"]),
    "a vector takes three places": (
        thing("bastila") + call("GetPosition", 1) + b"\x1b\x00" + struct.pack(">i", -12) + jumps("wp_door"),
        {"owner": "door"},
        ["owner jumps to door"],
    ),
}


class ScriptMovesTest(unittest.TestCase):
    def test_who_moves_where(self):
        for name, (code, state, told) in CASES.items():
            with self.subTest(name):
                moves, whole = script_moves.moves_of(script(code), ROUTINES)
                self.assertTrue(whole)
                found, sentences = script_moves.settle(moves, PEOPLE, SPOTS, "owner")
                self.assertEqual({who: place["spot"] for who, place in found.items()}, state)
                if told is not None:
                    self.assertEqual(sentences, told)

    def test_the_numbers_of_the_conversation(self):
        ask = number(2) + call("GetScriptParameter", 1) + number(11) + b"\x0b\x20" + jump(0x1F, jumps("wp_door"))
        for numbers, wanted in (([0, 11], [True]), ([0, 3], []), ([], [False])):
            with self.subTest(numbers):
                moves, whole = script_moves.moves_of(script(ask), ROUTINES, numbers=numbers)
                self.assertTrue(whole)
                self.assertEqual([move["always"] for move in moves], wanted)

    def test_a_loop_without_a_known_end(self):
        body = jumps("wp_door")
        ask = text("A") + call("GetGlobalBoolean", 1)
        back = b"\x1d\x00" + struct.pack(">i", -(len(ask) + 6 + len(body)))
        moves, whole = script_moves.moves_of(script(ask + jump(0x1F, body + back)), ROUTINES)
        self.assertTrue(whole)
        self.assertEqual([move["always"] for move in moves], [False])

    def test_a_broken_script_is_not_whole(self):
        self.assertEqual(script_moves.moves_of(script(call("JumpToObject", 1)), ROUTINES), ([], False))


if __name__ == "__main__":
    unittest.main()
