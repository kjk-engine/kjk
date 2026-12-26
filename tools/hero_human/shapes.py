"""Complete faces for the character creator: `python shapes.py <female|male>`.

A face comes from one of three places: a character that was fitted to a picture, a head of the original games that
`original_heads.py` and `likeness.py` fitted, or the model's own statistics about people. `head_bank.py` adds each one to
the slider bank as the channel `shape:<id>`, and as a preset. The faces themselves stay in the work folder, because they
are made from the games' own files.
"""
from __future__ import annotations

import argparse
import json

import numpy as np

import character
import common as c
import original_looks as looks

# Heads of the original games with the names of the people who wear them.
KOTOR = {
    "female": {
        "k1": {"p_juhanih": "Juhani", "n_dodonnah": "Admiral Dodonna", "n_lashoweh": "Lashowe", "n_sithofffh": "Sith officer",
               "n_tatcoma_f": "Tatooine settler", "n_tatcomw_f": "Tatooine farmer", "comm_a_f": "Commoner 1", "comm_b_f": "Commoner 2", "comm_w_f": "Commoner 3",
               "comm_a_f2": "Commoner 4", "comm_b_f2": "Commoner 5", "comm_w_f2": "Commoner 6", "old_a_f": "Old woman 1", "old_b_f": "Old woman 2", "old_w_f": "Old woman 3"},
        "tsl": {"p_kreiah": "Kreia", "p_handmaidenh": "Handmaiden", "p_mirah": "Mira", "p_atrish": "Atris", "n_janalorsoh": "Jana Lorso",
                "n_terenaadareh": "Terena Adare", "n_tsfoff_fh": "Telos officer", "n_lala_xuh": "Lala Xuh"},
    },
    "male": {
        "k1": {"p_carthh": "Carth Onasi", "p_candh": "Canderous Ordo", "p_joleeh": "Jolee Bindo", "ad_saul": "Saul Karath", "darthband_h": "Darth Bandon",
               "n_traskh": "Trask Ulgo", "n_gadonh": "Gadon Thek", "n_davikh": "Davik Kang", "n_deadeyeh": "Deadeye Duncan", "n_brejikh": "Brejik", "n_gendarh": "Gendar",
               "n_utharh": "Uthar Wynn", "n_dorakh": "Dorak", "n_vrookh": "Vrook Lamar", "n_dustilh": "Dustil Onasi", "n_jorakh": "Jorak Uln",
               "n_mekelh": "Mekel", "n_shaardanh": "Shaardan", "n_sithoffmh": "Sith officer", "n_tatcoma_m": "Tatooine settler", "n_tatcomw_m": "Tatooine farmer",
               "comm_a_m": "Commoner 1", "comm_b_m": "Commoner 2", "comm_w_m": "Commoner 3", "comm_a_m2": "Commoner 4", "comm_b_m2": "Commoner 5", "comm_w_m2": "Commoner 6",
               "old_a_m": "Old man 1", "old_b_m": "Old man 2", "old_w_m": "Old man 3"},
        "tsl": {"p_attonh": "Atton Rand", "p_baodurh": "Bao-Dur", "p_discipleh": "Disciple", "n_zezkaiellh": "Zez-Kai Ell", "n_mastkavarh": "Kavar", "n_genvakluh": "General Vaklu",
                "n_coltobinh": "Colonel Tobin", "n_dhagongh": "Dhagon Ghent", "n_correnfalth": "Corrun Falt"},
    },
}
# The heads of the old games have few points, so their fits lose what tells women from men. On this scale an average woman is 0.5
# and an average man is -0.5. A fitted or invented face is moved until it lies in this range. The base faces are 1.5 and -1.1.
TYPICAL = {"female": (1.3, 2.4), "male": (-2.4, -0.3)}
TYPICAL_OF = {"p_juhanih": 0.7, "old_a_f": 0.9, "old_b_f": 0.9, "old_w_f": 0.9, "n_dodonnah": 1.0}
# The share of the base woman's own features, such as larger eyes and fuller lips, that a fitted woman gets.
STYLE = 0.4
GAME = {"k1": "KOTOR", "tsl": "KOTOR II"}
# A fit with a larger error than this, in pixels of the drawings, does not look like the head it came from.
WORST = 4.0
# Ordinary people of four groups, and the heads of the games that show what is typical for each group.
PEOPLE = {
    "African": ("pfhb", "pmhb", "comm_b_f", "comm_b_m"),
    "Asian": ("pfha", "pmha", "comm_a_f", "comm_a_m"),
    "European": ("pfhc", "pmhc", "comm_w_f", "comm_w_m"),
    "Latin": ("pfhh", "pmhh"),
}


def identities(gender: str) -> dict[str, np.ndarray]:
    """The faces of all fitted heads of the original games."""
    from base_faces import symmetric

    out = {}
    names = [n for heads in KOTOR[gender].values() for n in heads] + [f.name for f in (c.HERO / "originals").glob("pfh*" if gender == "female" else "pmh*")]
    for n in names:
        f = c.HERO / "originals" / n / "face.npz"
        if f.is_file() and n not in looks.SKIP:
            out[n] = symmetric(np.load(f)["identity"])
    return out


class Gender:
    """How much a face looks like a woman's or a man's, and the way from one to the other."""

    def __init__(self) -> None:
        from base_faces import symmetric
        from face_space import space

        s = space()
        women, men = (symmetric(s.z[s.label[:, 0] == k].mean(0)) for k in (0, 1))
        self.basis, self.way = s.place_basis, women - men
        self.middle = self.places(0.5 * (women + men))
        self.along = self.places(self.way)

    def places(self, z: np.ndarray) -> np.ndarray:
        return np.tensordot(z, self.basis, 1).ravel()

    def measure(self, z: np.ndarray) -> float:
        return float((self.places(z) - self.middle) @ self.along / (self.along @ self.along))

    def typical(self, z: np.ndarray, gender: str, name: str = "") -> np.ndarray:
        """The face, moved into the range that is typical for its gender."""
        low, high = TYPICAL[gender]
        now = self.measure(z)
        return z + (float(np.clip(now, TYPICAL_OF.get(name, low), high)) - now) * self.way


def style(gender: str, kind: Gender) -> np.ndarray:
    """What `base_faces.WANTED` changes on a mean face that is as typical for its gender."""
    z = np.load(c.HERO / f"average_{gender}.npz")["identity"]
    from base_faces import symmetric
    from face_space import space

    s = space()
    mean = symmetric(s.z[s.label[:, 0] == (0 if gender == "female" else 1)].mean(0))
    return z - mean - (kind.measure(z) - kind.measure(mean)) * kind.way


def people(gender: str, each: int = 3) -> list[tuple[str, str, np.ndarray]]:
    """Ordinary people: the base face, moved toward what is typical for the group, and then toward one person.

    The groups come from the games' heads, because the head model's own sampler makes them almost equal. The persons are
    the middles of clusters of the sampler's faces, so that no two look alike.
    """
    from base_faces import symmetric
    from face_space import space

    s = space()
    base = np.load(c.HERO / f"base_{gender}.npz")["identity"]
    heads = identities(gender)
    middle = np.mean(list(heads.values()), 0)
    z = s.z[(s.label[:, 0] == (0 if gender == "female" else 1))]
    z = z - z.mean(0)
    # Faces are compared by what one sees: the places on the face, not the model's numbers.
    x = np.tensordot(z, s.place_basis, 1).reshape(len(z), -1)
    count = each * len(PEOPLE)
    at = x[np.random.default_rng(11).choice(len(x), count, replace=False)]
    for _ in range(40):
        near = ((x**2).sum(1)[:, None] + (at**2).sum(1)[None] - 2 * x @ at.T).argmin(1)
        at = np.stack([x[near == k].mean(0) if (near == k).any() else at[k] for k in range(count)])
    out = []
    for i, (label, starts) in enumerate(PEOPLE.items()):
        mine = [v for n, v in heads.items() if n.startswith(starts)]
        group = np.mean(mine, 0) - middle
        for k in range(each):
            # The middle of a cluster is a mild face. A longer step away from the average gives it more character.
            person = z[near == i + k * len(PEOPLE)].mean(0)
            out.append((f"people_{label.lower()}_{k + 1}", f"{label} {k + 1}", symmetric(base + 0.9 * group + 1.5 * person)))
    return out


def own_skin(name: str, spec: dict) -> dict:
    """The skin recipe of a finished character in the creator, where the skin is stored without its tone (`skin_bank.py`)."""
    from skin_bank import natural_tone

    recipe, folder = dict(spec.get("skin", {})), c.HERO / "textures/chars" / name
    if (folder / "face_color.png").is_file():
        k = natural_tone(folder, spec["gender"]) * recipe.get("tone", (1, 1, 1))
        recipe |= {"base": name, "tone": [round(float(x), 4) for x in k]}
    return recipe


def table(gender: str) -> list[dict]:
    """All faces of a gender, in the order of the list in Studio."""
    from base_faces import symmetric

    rows, kind = [], Gender()
    more = STYLE * style(gender, kind) if gender == "female" else 0.0
    for path in sorted((c.HERO / "characters").glob("*.json")):
        spec = json.loads(path.read_text(encoding="utf8"))
        if spec["gender"] == gender:
            rows.append({"id": path.stem, "label": spec.get("label", path.stem.capitalize()), "group": "KOTOR", "spec": spec, "folder": path.parent, "look": spec.get("look", {}), "skin": own_skin(path.stem, spec)})
    have = {r["id"] for r in rows} | {r["spec"].get("original") for r in rows}
    folder = c.HERO / "originals"

    def fitted(name, label, group):
        f = folder / name / "face.npz"
        if name in have or name in looks.SKIP or not f.is_file():
            return
        d = np.load(f)
        if "error" in d and float(d["error"]) > WORST:
            print(f"{label} is left out, because its fit is off by {float(d['error']):.1f} px")
            return
        look, skin = looks.look(name, gender)
        rows.append({"id": name, "label": label, "group": group, "identity": kind.typical(symmetric(d["identity"]) + more, gender, name), "look": look, "skin": skin})

    for game, heads in KOTOR[gender].items():
        for name, label in heads.items():
            fitted(name, label, GAME[game])
    prefix = "pfh" if gender == "female" else "pmh"
    for k, f in enumerate(sorted(folder.glob(f"{prefix}*"))):
        fitted(f.name, f"Player {k + 1}", "Player faces")
    for i, label, z in people(gender):
        look, skin = looks.person(label, gender)
        rows.append({"id": i, "label": label, "group": "People", "identity": kind.typical(z, gender), "look": look, "skin": skin})
    return rows


def build(gender: str) -> None:
    """Writes `hero/shapes_<gender>.npz`: how each face differs from the base face, on the body."""
    g = c.gnm()
    b = np.load(c.HERO / f"base_{gender}.npz")
    put = lambda p: float(b["scale"]) * p @ b["turn"].T + b["move"]  # noqa: E731
    rows, moves, eyes = table(gender), [], []
    skin, joints = put(g.shape(b["identity"])), put(g.joint_places(b["identity"]))
    for r in rows:
        z, extra, more = r.get("identity"), 0.0, 0.0
        if "spec" in r:
            z, extra, more = character.face(r["spec"], r["folder"])
        moves.append((put(g.shape(z) + extra) - skin).astype(np.float32))
        eyes.append(((put(g.joint_places(z)) - joints)[2:4] + more).astype(np.float32))
    np.savez(c.HERO / f"shapes_{gender}.npz", ids=[r["id"] for r in rows], labels=[r["label"] for r in rows], groups=[r["group"] for r in rows], looks=[json.dumps({"look": r["look"], "skin": r["skin"]}) for r in rows], moves=np.stack(moves), eyes=np.stack(eyes))
    print(gender, len(rows), "faces")


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("genders", nargs="*", default=c.GENDERS)
    for g in p.parse_args().genders:
        build(g)
