"""What the people of the original games look like: their hair, eyes, brows, beard and skin colour.

Hair, eyes, brows and beards were read from pictures of the original heads. The skin colour is measured in those pictures.
The words for each head are: hair style, hair colour, eye colour, brow, and then stubble, makeup or wrinkles with an amount.
"""
from __future__ import annotations

import numpy as np
from PIL import Image

import common as c

HAIR = {  # The colour that `hair_color` gives to the hair. They are the hair colours of the character creator, and a few between them.
    "black": (0.055, 0.048, 0.046), "dark": (0.095, 0.070, 0.058), "brown": (0.175, 0.122, 0.092), "light": (0.330, 0.245, 0.175), "blond": (0.560, 0.455, 0.325), "pale": (0.720, 0.650, 0.540),
    "auburn": (0.235, 0.110, 0.072), "red": (0.390, 0.170, 0.088), "grey": (0.400, 0.390, 0.380), "white": (0.800, 0.795, 0.785), "salt": (0.210, 0.205, 0.200),
}
LIPS = {"rose": (0.62, 0.36, 0.34), "plum": (0.36, 0.16, 0.17), "brown": (0.42, 0.24, 0.20), "red": (0.52, 0.17, 0.16), "grey": (0.49, 0.38, 0.41), "black": (0.12, 0.11, 0.13), "pink": (0.72, 0.42, 0.45)}
LOOKS = {
    # Women
    "p_juhanih": "- black amber thin", "n_dodonnah": "bob_female light grey natural wrinkles:0.8", "n_lashoweh": "pixie_female light blue thin lips:brown:0.35 shadow:0.35",
    "n_sithofffh": "ponytail_female brown green arched lips:rose:0.3", "n_tatcoma_f": "ponytail_female black dark_brown thin lips:red:0.45 blush:0.15 shadow:0.3",
    "n_tatcomw_f": "ponytail_female dark light_brown thin", "comm_a_f": "ponytail_female black dark_brown thin lips:brown:0.4", "comm_b_f": "buzz_female black hazel natural lips:brown:0.4",
    "comm_w_f": "ponytail_female auburn dark_brown arched lips:rose:0.3", "comm_a_f2": "ponytail_female dark green arched lips:grey:0.45 shadow:0.5",
    "comm_b_f2": "buzz_female black blue thin lips:grey:0.45 shadow:0.5", "comm_w_f2": "ponytail_female blond blue thin lips:grey:0.5 shadow:0.6",
    "old_a_f": "ponytail_female grey dark_brown sparse wrinkles:1.0", "old_b_f": "afro_female salt dark_brown natural wrinkles:0.7", "old_w_f": "bob_female brown blue sparse wrinkles:1.0",
    "p_kreiah": "long_female white grey sparse lips:plum:0.7 wrinkles:1.0 socket:0.7", "p_visash": "long_female black grey thin lips:plum:0.8",
    "p_handmaidenh": "bob_female white blue_grey thin lips:brown:0.5 shadow:0.3", "p_mirah": "bob_female red green arched lips:brown:0.4 shadow:0.7 freckles:0.5",
    "p_atrish": "bob_female white blue thin lips:rose:0.3", "n_janalorsoh": "ponytail_female black blue thin lips:black:0.8", "n_terenaadareh": "ponytail_female dark grey sparse lips:rose:0.3 wrinkles:0.8",
    "n_tsfoff_fh": "ponytail_female brown hazel natural", "pfha01": "bob_female black hazel arched lips:brown:0.5", "pfha02": "ponytail_female black dark_brown arched shadow:0.6 lips:brown:0.3",
    "pfha03": "pixie_female dark dark_brown arched shadow:0.4 lips:pink:0.6", "pfha04": "ponytail_female dark dark_brown thin lips:brown:0.5 shadow:0.5",
    "pfha05": "long_female black dark_brown thin lips:rose:0.4", "pfha06": "bob_female black dark_brown thin lips:plum:0.4 shadow:0.7", "pfhb01": "buzz_female black hazel natural lips:brown:0.4",
    "pfhb02": "long_female black green thin lips:brown:0.4", "pfhb03": "braid_female black hazel arched lips:red:0.5", "pfhb04": "ponytail_female black hazel thin lips:brown:0.4 shadow:0.4",
    "pfhb05": "braid_female black light_brown arched", "pfhc01": "bob_female black blue arched lips:rose:0.3", "pfhc02": "ponytail_female brown grey thin lips:brown:0.4",
    "pfhc03": "ponytail_female brown green arched lips:pink:0.4", "pfhc04": "pixie_female blond green thin shadow:0.4 lips:rose:0.3 freckles:0.3", "pfhc05": "buzz_female dark blue_grey thin lips:rose:0.4",
    "pfhc06": "ponytail_female pale blue thin lips:brown:0.6", "pfhc07": "braid_female light green natural lips:brown:0.5", "pfhh01": "bob_female brown dark_brown natural lips:pink:0.3",
    "pfhh02": "long_female black grey thin lips:pink:0.5 shadow:0.7",
    # Men
    "p_carthh": "carth dark dark_brown male stubble:0.75", "p_candh": "short_male salt blue male_heavy stubble:0.25 wrinkles:0.5 scar:0.8", "p_joleeh": "- grey dark_brown male_heavy stubble:0.4:grey wrinkles:0.7",
    "ad_saul": "short_male dark blue_grey male wrinkles:0.6 stubble:0.2", "darthband_h": "- black dark_brown male stubble:0.5 socket:0.8", "n_traskh": "short_male blond blue_grey male stubble:0.1",
    "n_gadonh": "- black light_brown male_heavy stubble:0.4", "n_davikh": "buzz grey blue male_heavy stubble:0.5:grey wrinkles:0.8", "n_deadeyeh": "buzz salt green sparse wrinkles:0.8 socket:0.5",
    "n_brejikh": "buzz black green male stubble:0.6", "n_gendarh": "buzz black dark_brown male_heavy stubble:0.6", "n_utharh": "- black hazel male stubble:0.5 wrinkles:0.5 socket:0.6",
    "n_dorakh": "buzz black hazel male_heavy wrinkles:0.8", "n_vrookh": "buzz grey dark_brown male_heavy wrinkles:0.9", "n_dustilh": "short_male dark light_brown male",
    "n_jorakh": "- grey amber sparse wrinkles:1.0 socket:0.9", "n_mekelh": "short_male black dark_brown male stubble:0.5", "n_shaardanh": "buzz black blue male stubble:0.25",
    "n_sithoffmh": "buzz dark hazel male", "n_tatcoma_m": "short_male black dark_brown male stubble:0.2", "n_tatcomw_m": "buzz black dark_brown male stubble:0.6",
    "comm_a_m": "short_male black dark_brown male", "comm_b_m": "buzz black dark_brown male", "comm_w_m": "short_male dark blue_grey male stubble:0.3", "comm_a_m2": "short_male black dark_brown male_heavy stubble:0.8",
    "comm_b_m2": "buzz black blue male stubble:0.4", "comm_w_m2": "short_male brown hazel male stubble:0.6", "old_a_m": "buzz grey dark_brown sparse wrinkles:1.0", "old_b_m": "buzz salt dark_brown male_heavy stubble:0.5:grey wrinkles:0.8",
    "old_w_m": "buzz grey blue_grey male_heavy wrinkles:1.0", "p_attonh": "short_male dark light_brown male stubble:0.2", "p_baodurh": "- black light_brown sparse", "p_discipleh": "short_male blond blue male",
    "n_zezkaiellh": "- dark dark_brown male_heavy stubble:0.6 wrinkles:0.5", "n_mastkavarh": "short_male light blue male wrinkles:0.3", "n_genvakluh": "short_male black light_brown male_heavy stubble:0.85",
    "n_coltobinh": "short_male dark blue male", "n_dhagongh": "- dark dark_brown male", "n_correnfalth": "short_male black light_brown male", "pmha01": "short_male black dark_brown male",
    "pmha02": "buzz black dark_brown male", "pmha03": "- black dark_brown male stubble:0.5", "pmha04": "short_male dark light_brown male stubble:0.2", "pmha05": "short_male brown light_brown male stubble:0.2",
    "pmha06": "short_male black dark_brown male", "pmha07": "buzz black dark_brown male", "pmhb01": "buzz black dark_brown male stubble:0.35", "pmhb02": "buzz black dark_brown male stubble:0.35",
    "pmhb03": "- black dark_brown male stubble:0.2", "pmhb04": "buzz black hazel male", "pmhb05": "buzz black dark_brown male", "pmhb06": "afro black dark_brown male stubble:0.2", "pmhb08": "buzz black light_brown male",
    "pmhb09": "buzz black dark_brown male stubble:0.5", "pmhb10": "- black dark_brown male_heavy stubble:0.9", "pmhc01": "short_male dark blue_grey male stubble:0.3", "pmhc02": "short_male black blue_grey male stubble:0.2",
    "pmhc03": "buzz light blue male stubble:0.2", "pmhc04": "carth brown green male stubble:0.1", "pmhc05": "carth dark green male stubble:0.15", "pmhc06": "carth light blue male", "pmhc07": "short_male auburn dark_brown male",
    "pmhh01": "carth black dark_brown male stubble:0.2", "pmhh02": "short_male black light_brown male stubble:0.45",
}
# The ordinary people have no original head. Each has the looks of its group.
PEOPLE = {
    "female": {
        "Latin": ("long_female dark dark_brown natural lips:rose:0.25", "ponytail_female black dark_brown arched lips:rose:0.3", "bob_female brown hazel natural freckles:0.2"),
        "Asian": ("long_female black dark_brown natural lips:rose:0.25", "bob_female black dark_brown thin lips:pink:0.25", "ponytail_female black dark_brown natural"),
        "European": ("ponytail_female light blue_grey natural freckles:0.4", "long_female auburn green arched freckles:0.5 lips:rose:0.2", "bob_female blond blue natural lips:pink:0.2"),
        "African": ("afro_female black dark_brown natural lips:brown:0.3", "braid_female black dark_brown arched lips:brown:0.35", "buzz_female black dark_brown natural"),
    },
    "male": {
        "Latin": ("short_male black dark_brown male stubble:0.45", "carth dark dark_brown male_heavy stubble:0.3", "buzz black hazel male stubble:0.5"),
        "Asian": ("short_male black dark_brown male", "carth black dark_brown male stubble:0.1", "buzz black dark_brown male"),
        "European": ("short_male brown blue_grey male stubble:0.35", "carth light blue male stubble:0.2", "short_male auburn green male stubble:0.5"),
        "African": ("afro black dark_brown male", "buzz black dark_brown male_heavy stubble:0.4", "buzz black dark_brown male stubble:0.2"),
    },
}
# Heads that are masked, damaged or not human, or that another head already shows.
SKIP = {"p_visash", "n_saedheh", "n_handsis", "n_xorh", "n_shaleenah"}
# The skin that the pictures of the base faces have, in the colours of the original heads.
FAIR = {"female": ("pfhc01", "pfhc03", "comm_w_f", "p_bastilah"), "male": ("comm_w_m", "n_dustilh", "pmhc06", "n_mastkavarh")}
# Some original heads have bright light painted on dark skin. These are never brighter than this.
DARK = ("pfhb", "pmhb", "comm_b", "old_b", "p_joleeh", "n_gadonh", "n_gendarh", "n_brejikh", "n_dorakh")
DARK_MOST = 0.56
DARK_HUE = (1.0, 0.96, 0.945)
# The same for the four groups of ordinary people.
TONES = {
    "Latin": ((0.86, 0.80, 0.75), (0.78, 0.71, 0.66), (0.92, 0.87, 0.82)), "Asian": ((0.96, 0.92, 0.86), (1.0, 0.96, 0.92), (0.88, 0.83, 0.77)),
    "European": ((1.0, 1.0, 1.0), (1.03, 1.03, 1.04), (0.97, 0.96, 0.95)), "African": ((0.60, 0.54, 0.51), (0.52, 0.465, 0.44), (0.46, 0.42, 0.405)),
}


def cheek(name: str) -> np.ndarray:
    """The skin colour of an original head, from its drawing in even light."""
    f = c.HERO / "originals" / name
    d = np.load(f / "points.npz")
    g = c.gnm()
    at = d["index"]
    v = g.template[at]
    eye = g.joints[2:4].mean(0)
    on = g.group("skin_exterior")[at] & (np.abs(np.abs(v[:, 0]) - 0.035) < 0.014) & (np.abs(v[:, 1] - (eye[1] - 0.038)) < 0.012)
    p = np.rint(d["points"][0][on]).astype(int)
    a = np.asarray(Image.open(f / "view0.png").convert("RGB")).astype(np.float64) / 255
    return np.median(np.concatenate([a[y - 3 : y + 4, x - 3 : x + 4].reshape(-1, 3) for x, y in p]), 0)


def tone(name: str, gender: str) -> list[float]:
    """The factor from the base skin to this head's skin."""
    fair = np.median([cheek(n) for n in FAIR[gender]], 0)
    x = cheek(name) / fair
    # The old pictures are coloured strongly, so the hue counts for less than the brightness. The engine's film curve makes the
    # colours of dark skin stronger by itself, so a dark tone is almost grey.
    lum = float(x @ [0.3, 0.59, 0.11])
    if name.startswith(DARK):
        x = min(lum, DARK_MOST) * np.array(DARK_HUE)
    else:
        x = lum**0.8 * (x / lum) ** 0.35
    return [round(float(k), 3) for k in np.clip(x, 0.28, 1.12)]


def person(label: str, gender: str) -> tuple[dict, dict]:
    """`look` and `skin` of one of the ordinary people, such as "Latin 2"."""
    group, number = label.rsplit(" ", 1)
    k = (int(number) - 1) % 3
    out, layers = recipe(PEOPLE[gender][group][k], gender)
    return out, finished(list(TONES[group][k]), layers, gender)


def finished(tone: list[float], layers: dict, gender: str) -> dict:
    """The skin recipe, with the skin from `skins.json` that fits the person's colour and age. Dark skin shows much less redness than fair skin."""
    light = float(np.dot(tone, [0.3, 0.59, 0.11]))
    layers["redness"] = round(0.12 * min(1.0, light) ** 2.5, 3)
    old = layers.get("wrinkles_eyes", {"amount": 0.0})["amount"]
    if light < 0.68:
        base = "mature_dark" if old >= 0.45 else "deep" if light < 0.50 else "brown"
    elif old >= 0.85:
        base = "old"
    elif old >= 0.3:
        base = "mature" if gender == "female" else "weathered"
    elif light < 0.88:
        base = "olive"
    elif layers.get("freckles", 0) >= 0.3:
        base = "freckled" if gender == "female" else "ruddy"
    else:
        return {"tone": tone, "layers": layers}
    # These skins have wrinkles and freckles of their own, so the layers add only the rest.
    has = {"mature_dark": 0.5, "mature": 0.5, "weathered": 0.65, "old": 0.9}.get(base, 0.0)
    for k in ("forehead", "eyes", "mouth"):
        if has and f"wrinkles_{k}" in layers:
            layers[f"wrinkles_{k}"] = {"amount": round(max(old - has, 0.0), 2)}
    if base == "freckled":
        layers["freckles"] = round(0.4 * layers["freckles"], 2)
    return {"base": f"{gender[0]}_{base}", "tone": tone, "layers": layers}


def look(name: str, gender: str) -> tuple[dict, dict]:
    """`look` and `skin` of a character file for an original head."""
    out, layers = recipe(LOOKS[name], gender)
    return out, finished(tone(name, gender), layers, gender)


def scalp(hair) -> list[float]:
    """The colour of the paint on the scalp below hair of this colour, as Studio picks it."""
    return [round(0.9 * x, 3) for x in hair]


def recipe(words: str, gender: str) -> tuple[dict, dict]:
    """The parts of the look and the layers of the skin that the words stand for."""
    style, hair, eye, brow, *rest = words.split()
    color = HAIR[hair]
    # Brows are darker than the hair, and brows of fair people much more so.
    dark = [round(min(0.8 * x, 0.5 * x + 0.11), 3) for x in color]
    out = {"eye": f"eye_{eye}_color", "brow": f"brow_{brow}", "lash": "lash_long_dark" if any(w.startswith("shadow") for w in rest) else "lash_natural" if gender == "female" else "lash_short", "brow_keys": {"hair_color": dark, "hair_tint": [1.0, 1.0, 1.0]}}
    layers: dict = {"redness": 0.12}
    if style != "-":
        out |= {"hair": style, "hair_keys": {"hair_color": list(color), "hair_tint": [1.0, 1.0, 1.0]}}
        layers["scalp_hair"] = {"color": scalp(color), "amount": 0.85}
    for w in rest:
        kind, *more = w.split(":")
        if kind == "lips":
            layers["lipstick"] = {"color": list(LIPS[more[0]]), "amount": float(more[1])}
        elif kind == "stubble":
            layers["stubble"] = {"color": [0.55, 0.54, 0.53] if len(more) > 1 else [round(min(0.05 + 0.9 * x, 0.5), 3) for x in color], "amount": float(more[0])}
        elif kind == "wrinkles":
            layers |= {f"wrinkles_{k}": {"amount": float(more[0])} for k in ("forehead", "eyes", "mouth")}
        else:
            layers[{"shadow": "eyeshadow", "blush": "blush", "freckles": "freckles", "socket": "eye_socket_dark", "scar": "scar_brow"}[kind]] = float(more[0])
    return out, layers
