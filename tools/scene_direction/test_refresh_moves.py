"""Tests for the places that refresh_moves.py adds to a scene."""

import unittest

import facts
import refresh_moves

ROOM = {"x": 10.0, "y": 5.0, "yaw": 0.0}
PLACE = {"spot_coords": {"owner_mark": ROOM, "far_door": {"x": 14.0, "y": 8.0, "yaw": 1.0}, "wp_end": {"x": 10.0, "y": 9.0, "yaw": 0.0}}}


def scene(names):
    points = {name: (at["x"], at["y"], at["yaw"]) for name, at in PLACE["spot_coords"].items()} | facts.invented_spots(10.0, 5.0)
    distances, detours, clocks, _ = facts.compute_distances_and_clocks({name: points[name] for name in names}, [])
    return {"spots": {name: {} for name in names}, "distances_m": distances, "detour_m": detours, "clock_from": clocks}


class Places(unittest.TestCase):
    def test_a_known_place_is_added(self):
        for names in (["owner_mark", "far_door"], ["owner_mark", "talk_mark", "near_spot"], ["far_door", "owner_mark", "talk_mark"]):
            with self.subTest(names):
                given = scene(names)
                self.assertEqual(refresh_moves.add_spots(given, PLACE, {"wp_end"}), {*names, "wp_end"})
                self.assertEqual(given["distances_m"], scene([*names, "wp_end"])["distances_m"])

    def test_a_scene_stays_as_it_is(self):
        odd = scene(["owner_mark", "talk_mark"])
        odd["distances_m"]["owner_mark|talk_mark"] = 7.0
        for name, given, wanted in (("unknown place", scene(["owner_mark"]), {"nowhere"}), ("wrong distance", odd, {"wp_end"})):
            with self.subTest(name):
                self.assertEqual(refresh_moves.add_spots(given, PLACE, wanted), set(given["spots"]))
                self.assertNotIn("nowhere", given["spots"])


if __name__ == "__main__":
    unittest.main()
