"""Tests for people who share a name but have bodies of their own."""

import unittest

import facts

PLACE = {"creatures": [{"tag": "HK50M1"}, {"tag": "HK50Vic"}]}


class OwnBody(unittest.TestCase):
    def test_who_has_an_own_body(self):
        for tag, first, wanted in (
            ("HK50Vic", "HK50M1", True),  # both stand in the area
            ("zhugcut2", "zhugcut1", True),  # a script brings them, and only the number differs
            ("HK50M1", "hk50m1", False),
            ("carth_window", "carth", False),  # a target for a look
            ("kreiainvis", "kreia", False),
            ("owner", "jorran", False),
            ("", "HK50M1", False),
        ):
            with self.subTest(tag):
                self.assertEqual(facts.has_own_body(tag, first, PLACE), wanted)


if __name__ == "__main__":
    unittest.main()
