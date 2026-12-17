"""The kjk-UE skeleton's bones and its reference body (step B1).

This script holds the bone list of the kjk-UE skeleton and works out where
each bone sits on the reference body. It prints the bone table of
docs/SKELETON-KJK-UE.md as Markdown, and with --json it writes the same data
for the Blender scripts of step B2.

The reference body is the UE5 mannequin Quinn, scaled by REFERENCE_SCALE.
Quinn's joint positions come from Epic's "UE to Rigify" template
`female_mannequin_UE5` (BlenderTools, path
src/addons/ue2rigify/resources/rig_templates/b4_0/, commit 470b0218),
which is MIT-licensed, copyright Epic Games, Inc. The positions were read
from the template's text and converted to Unreal's component space.

Positions are given in two spaces.
- Unreal space: centimetres, left-handed, Z up. The character faces +Y, and
  +X is the character's left. This is the space of the mannequin's mesh asset.
- kjk space: metres, right-handed, Z up, as KOTOR's models use. The
  character faces +Y, and +X is the character's right. A point converts as
  x_kjk = -x_ue / 100, y_kjk = y_ue / 100 and z_kjk = z_ue / 100.

Usage:
    python ue_reference_body.py [--json out.json]
"""

from __future__ import annotations

import argparse
import json
import math
import sys

# The ratio of KOTOR's female body to Quinn. It is the mean of five ratios
# measured on Bastila's model (p_bastilabb): hip to knee 0.914, knee to
# ankle 0.976, shoulder to elbow 0.975, elbow to wrist 0.935, and the height
# from the hip joints to the shoulder joints 0.897. Step B2 fits every bone
# to her mesh, so this one number only sets the size of the reference body.
REFERENCE_SCALE = 0.94

# Quinn's left-side joints in Unreal space, in centimetres (see the module's
# notes for the source). The right side is the left side with x negated.
QUINN = {
    "root": (0.00, 0.00, 0.00),
    "pelvis": (0.00, 2.38, 98.69),
    "spine_01": (0.00, 2.22, 101.16),
    "spine_02": (0.00, 3.40, 106.01),
    "spine_03": (0.00, 4.31, 113.58),
    "spine_04": (0.00, 3.77, 122.41),
    "spine_05": (0.00, 0.13, 139.53),
    "neck_01": (0.00, -2.39, 151.18),
    "neck_02": (0.00, -1.09, 156.88),
    "head": (0.00, 0.14, 162.50),
    "clavicle_l": (0.93, -2.09, 145.02),
    "upperarm_l": (16.06, -2.51, 142.84),
    "lowerarm_l": (32.40, -1.76, 121.24),
    "hand_l": (45.47, 14.37, 105.44),
    "index_metacarpal_l": (45.53, 17.88, 103.48),
    "index_01_l": (47.48, 21.42, 99.94),
    "index_02_l": (48.54, 23.36, 95.94),
    "index_03_l": (48.74, 24.14, 93.59),
    "middle_metacarpal_l": (46.47, 16.44, 103.30),
    "middle_01_l": (49.13, 19.62, 99.60),
    "middle_02_l": (50.08, 21.45, 95.13),
    "middle_03_l": (49.78, 22.13, 92.32),
    "pinky_metacarpal_l": (47.45, 14.51, 102.49),
    "pinky_01_l": (49.49, 15.42, 98.33),
    "pinky_02_l": (50.18, 16.05, 95.59),
    "pinky_03_l": (49.97, 16.41, 93.85),
    "ring_metacarpal_l": (47.01, 15.50, 102.86),
    "ring_01_l": (49.64, 17.41, 99.07),
    "ring_02_l": (50.70, 18.87, 95.22),
    "ring_03_l": (50.10, 19.60, 92.13),
    "thumb_01_l": (43.83, 17.23, 103.68),
    "thumb_02_l": (42.77, 20.86, 101.01),
    "thumb_03_l": (42.82, 22.52, 98.87),
    "thigh_l": (11.15, 2.65, 95.47),
    "calf_l": (13.06, 1.70, 49.77),
    "foot_l": (14.68, 0.04, 8.13),
    "ball_l": (16.63, 13.32, 1.17),
}

# The kjk-UE bones: (name, parent, kind). Sided bones are written once with
# "{s}" for the side and expanded for "l" and "r". The order is tree order.
FINGERS = ("index", "middle", "pinky", "ring")
SIDED = [
    ("clavicle_{s}", "spine_05", "arm"),
    ("upperarm_{s}", "clavicle_{s}", "arm"),
    ("lowerarm_{s}", "upperarm_{s}", "arm"),
    ("hand_{s}", "lowerarm_{s}", "arm"),
]
for finger in FINGERS:
    SIDED += [
        (f"{finger}_metacarpal_{{s}}", "hand_{s}", "finger"),
        (f"{finger}_01_{{s}}", f"{finger}_metacarpal_{{s}}", "finger"),
        (f"{finger}_02_{{s}}", f"{finger}_01_{{s}}", "finger"),
        (f"{finger}_03_{{s}}", f"{finger}_02_{{s}}", "finger"),
    ]
SIDED += [
    ("thumb_01_{s}", "hand_{s}", "finger"),
    ("thumb_02_{s}", "thumb_01_{s}", "finger"),
    ("thumb_03_{s}", "thumb_02_{s}", "finger"),
    ("lowerarm_twist_01_{s}", "lowerarm_{s}", "twist"),
    ("lowerarm_twist_02_{s}", "lowerarm_{s}", "twist"),
    ("upperarm_twist_01_{s}", "upperarm_{s}", "twist"),
    ("upperarm_twist_02_{s}", "upperarm_{s}", "twist"),
]
LEGS = [
    ("thigh_{s}", "pelvis", "leg"),
    ("calf_{s}", "thigh_{s}", "leg"),
    ("foot_{s}", "calf_{s}", "leg"),
    ("ball_{s}", "foot_{s}", "leg"),
    ("calf_twist_01_{s}", "calf_{s}", "twist"),
    ("calf_twist_02_{s}", "calf_{s}", "twist"),
    ("thigh_twist_01_{s}", "thigh_{s}", "twist"),
    ("thigh_twist_02_{s}", "thigh_{s}", "twist"),
]

# Where a twist bone sits along its segment, from the parent joint (0) to the
# child joint (1). Only lowerarm_twist_01 is measured on the mannequin (two
# thirds along). The others follow MetaHuman's layout and are to be checked.
TWIST_AT = {
    "lowerarm_twist_01": ("lowerarm", "hand", 2 / 3),
    "lowerarm_twist_02": ("lowerarm", "hand", 1 / 3),
    "upperarm_twist_01": ("upperarm", "lowerarm", 1 / 3),
    "upperarm_twist_02": ("upperarm", "lowerarm", 2 / 3),
    "thigh_twist_01": ("thigh", "calf", 1 / 3),
    "thigh_twist_02": ("thigh", "calf", 2 / 3),
    "calf_twist_01": ("calf", "foot", 2 / 3),
    "calf_twist_02": ("calf", "foot", 1 / 3),
}

# kjk's own bones. They move no vertices of the body, except the face bones,
# which move the face as they do on a KOTOR head.
KJK_FACE = [
    ("kjk_face_root", "head"),
    ("talkdummy", "kjk_face_root"),
    ("f_um_g", "talkdummy"),
    ("f_lmc_g", "talkdummy"),
    ("f_rmc_g", "talkdummy"),
    ("f_jaw_g", "talkdummy"),
    ("f_Llm_g", "f_jaw_g"),
    ("f_Rlm_g", "f_jaw_g"),
    ("f_tonguetip_g", "f_jaw_g"),
    ("f_mdbrw_g", "kjk_face_root"),
    ("f_lbrw_g", "kjk_face_root"),
    ("f_rbrw_g", "kjk_face_root"),
    ("f_lns_g", "kjk_face_root"),
    ("f_rns_g", "kjk_face_root"),
    ("f_llweye_g", "kjk_face_root"),
    ("f_rlweye_g", "kjk_face_root"),
    ("eyela", "kjk_face_root"),
    ("eyera", "kjk_face_root"),
    ("gogglehook", "kjk_face_root"),
    ("lookathook", "kjk_face_root"),
]
KJK_HOOKS = [
    ("cutscenedummy", "root"),
    ("rootdummy", "cutscenedummy"),
    ("camerahook", "root"),
    ("headconjure", "root"),
    ("handconjure", "root"),
    ("impact", "root"),
    ("headhook", "spine_05"),
    ("rhand", "hand_r"),
    ("lhand", "hand_l"),
    ("lightsaberhook", "hand_r"),
]


def bones() -> list[tuple[str, str | None, str]]:
    """Every bone of the kjk-UE skeleton in tree order: (name, parent, kind)."""
    out = [("root", None, "spine and head"), ("pelvis", "root", "spine and head")]
    chain = ["spine_01", "spine_02", "spine_03", "spine_04", "spine_05"]
    parent = "pelvis"
    for name in chain:
        out.append((name, parent, "spine and head"))
        parent = name
    out += [("neck_01", "spine_05", "spine and head"), ("neck_02", "neck_01", "spine and head"), ("head", "neck_02", "spine and head")]
    out += [(name, parent, "kjk face") for name, parent in KJK_FACE]
    for side in "lr":
        out += [(n.format(s=side), p.format(s=side), k) for n, p, k in SIDED]
    for side in "lr":
        out += [(n.format(s=side), p.format(s=side), k) for n, p, k in LEGS]
    out += [
        ("ik_foot_root", "root", "IK helper"),
        ("ik_foot_l", "ik_foot_root", "IK helper"),
        ("ik_foot_r", "ik_foot_root", "IK helper"),
        ("ik_hand_root", "root", "IK helper"),
        ("ik_hand_gun", "ik_hand_root", "IK helper"),
        ("ik_hand_l", "ik_hand_gun", "IK helper"),
        ("ik_hand_r", "ik_hand_gun", "IK helper"),
        ("interaction", "root", "other helper"),
        ("center_of_mass", "root", "other helper"),
    ]
    out += [(name, parent, "kjk hook") for name, parent in KJK_HOOKS]
    return out


def joint(name: str) -> tuple[float, float, float] | None:
    """A mannequin bone's joint on the reference body, in Unreal space (cm)."""
    side = name[-1] if name.endswith(("_l", "_r")) else None
    base = name[:-2] if side else name
    if base in TWIST_AT:
        start, end, share = TWIST_AT[base]
        a = joint(f"{start}_{side}")
        b = joint(f"{end}_{side}")
        return tuple(a[i] + (b[i] - a[i]) * share for i in range(3))
    key = f"{base}_l" if side else base
    if key not in QUINN:
        aliases = {
            "ik_foot_l": "foot_l", "ik_foot_r": "foot_r",
            "ik_hand_l": "hand_l", "ik_hand_r": "hand_r", "ik_hand_gun": "hand_r",
            "ik_foot_root": "root", "ik_hand_root": "root",
            "interaction": "root", "center_of_mass": "root",
        }
        return joint(aliases[name]) if name in aliases else None
    x, y, z = QUINN[key]
    if side == "r":
        x = -x
    return (x * REFERENCE_SCALE, y * REFERENCE_SCALE, z * REFERENCE_SCALE)


def main_child(name: str) -> str | None:
    """The child that a bone points at in the reference pose, if it has one."""
    side = name[-1] if name.endswith(("_l", "_r")) else None
    special = {"root": None, "pelvis": "spine_01", "spine_05": "neck_01", "head": None}
    if name in special:
        return special[name]
    if side and name[:-2] == "hand":
        return f"middle_01_{side}"
    for child, parent, kind in bones():
        if parent == name and kind not in ("twist", "kjk face", "kjk hook"):
            return child
    return None


# The draft axis rules of the sheet's section 5.2. Each frame is three unit
# vectors (local X, Y and Z) in Unreal space. Z is always X cross Y.
UP = (0.0, 0.0, 1.0)
FORWARD = (0.0, 1.0, 0.0)
IDENTITY = ((1.0, 0.0, 0.0), (0.0, 1.0, 0.0), (0.0, 0.0, 1.0))


def _sub(a, b):
    return tuple(a[i] - b[i] for i in range(3))


def _dot(a, b):
    return sum(a[i] * b[i] for i in range(3))


def _cross(a, b):
    return (a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0])


def _unit(a):
    length = math.sqrt(_dot(a, a))
    return tuple(v / length for v in a)


def _frame(x, hint):
    """A frame whose X is x and whose Y is hint made square to x."""
    x = _unit(x)
    y = _unit(tuple(hint[i] - _dot(hint, x) * x[i] for i in range(3)))
    return (x, y, _cross(x, y))


def _mirror(frame):
    """The twin's frame under the mannequin's behaviour mirror (section 5.1).

    The mirror maps a vector v to -M v, where M negates Unreal's X. Every
    axis of the frame is mapped, so the result is again a proper rotation.
    """
    return tuple((v[0], -v[1], -v[2]) for v in frame)


def _toward(a: str, b: str):
    return _unit(_sub(joint(b), joint(a)))


def frames() -> dict[str, tuple]:
    """Every bone's rest frame in Unreal space, by the draft rules."""
    out: dict[str, tuple] = {}
    for name in ("root", "ik_foot_root", "ik_hand_root", "interaction", "center_of_mass"):
        out[name] = IDENTITY
    out["pelvis"] = _frame(UP, FORWARD)
    chain = ["spine_01", "spine_02", "spine_03", "spine_04", "spine_05", "neck_01", "neck_02"]
    for name in chain:
        out[name] = _frame(_toward(name, main_child(name)), FORWARD)
    out["head"] = out["neck_02"]

    # The left arm and hand set the rule, and the right side mirrors them.
    upper = _toward("upperarm_l", "lowerarm_l")
    fore = _toward("lowerarm_l", "hand_l")
    out["upperarm_l"] = _frame(upper, fore)
    out["lowerarm_l"] = _frame(fore, tuple(-v for v in upper))
    out["clavicle_l"] = _frame(_toward("clavicle_l", "upperarm_l"), out["upperarm_l"][1])
    out["hand_l"] = _frame(_toward("hand_l", "middle_01_l"), out["lowerarm_l"][1])
    palm = out["hand_l"][1]
    for finger in FINGERS:
        names = [f"{finger}_metacarpal_l", f"{finger}_01_l", f"{finger}_02_l", f"{finger}_03_l"]
        for here, there in zip(names, names[1:]):
            out[here] = _frame(_toward(here, there), palm)
        out[names[-1]] = out[names[-2]]
    thumb = ["thumb_01_l", "thumb_02_l", "thumb_03_l"]
    for here, there in zip(thumb, thumb[1:]):
        out[here] = _frame(_toward(here, there), palm)
    out[thumb[-1]] = out[thumb[-2]]
    for twist in ("upperarm_twist_01", "upperarm_twist_02", "lowerarm_twist_01", "lowerarm_twist_02"):
        out[f"{twist}_l"] = out[f"{twist.split('_twist')[0]}_l"]

    # The right leg sets the rule, and the left side mirrors it.
    backward = tuple(-v for v in FORWARD)
    out["thigh_r"] = _frame(_toward("thigh_r", "calf_r"), backward)
    out["calf_r"] = _frame(_toward("calf_r", "foot_r"), backward)
    for twist in ("thigh_twist_01", "thigh_twist_02", "calf_twist_01", "calf_twist_02"):
        out[f"{twist}_r"] = out[f"{twist.split('_twist')[0]}_r"]
    # The left foot sets the rule for the feet and balls.
    out["foot_l"] = _frame(UP, FORWARD)
    out["ball_l"] = out["foot_l"]

    for name, _, _ in bones():
        if name.endswith("_l") and name[:-2] + "_r" not in out and name in out:
            out[name[:-2] + "_r"] = _mirror(out[name])
        if name.endswith("_r") and name[:-2] + "_l" not in out and name in out:
            out[name[:-2] + "_l"] = _mirror(out[name])

    out["ik_foot_l"], out["ik_foot_r"] = out["foot_l"], out["foot_r"]
    out["ik_hand_gun"], out["ik_hand_l"], out["ik_hand_r"] = out["hand_r"], out["hand_l"], out["hand_r"]
    for name, _, kind in bones():
        if kind in ("kjk face", "kjk hook"):
            # KOTOR's frame is the identity in kjk space, and the mirror
            # conversion of section 2 keeps the identity in Unreal space.
            out[name] = IDENTITY
    return out


def check_frames() -> list[str]:
    """Checks the frames against the sheet's own statements."""
    problems = []
    all_frames = frames()
    for name, _, kind in bones():
        frame = all_frames.get(name)
        if frame is None:
            problems.append(f"{name} has no frame")
            continue
        x, y, z = frame
        for label, value in (("|X|", _dot(x, x)), ("|Y|", _dot(y, y)), ("|Z|", _dot(z, z))):
            if abs(value - 1) > 1e-9:
                problems.append(f"{name} {label} = {value}")
        if abs(_dot(x, y)) > 1e-9 or abs(_dot(_cross(x, y), z) - 1) > 1e-9:
            problems.append(f"{name} is not a proper rotation")
        stated = x_axis(name)
        if kind not in ("kjk face", "kjk hook") and stated in ("+X up", "+X down"):
            height = _dot(x, UP)
            if (stated == "+X up" and height < 0.99) or (stated == "+X down" and height > -0.99):
                problems.append(f"{name}: X has height {height:+.2f}, but the sheet says {stated}")
            continue
        child = main_child(name)
        if kind in ("kjk face", "kjk hook") or child is None or "parent" not in stated and "child" not in stated:
            continue
        along = _dot(x, _toward(name, child))
        if ("child" in stated) != (along > 0):
            problems.append(f"{name}: X is {along:+.2f} along the child, but the sheet says {stated}")
    return problems


def direction(name: str) -> str:
    """The bone's direction in the reference pose, as two angles in degrees.

    The first angle is the elevation above the horizontal plane. A negative
    value points down. The second angle is the heading. It is measured from
    straight ahead (the character's forward direction), and a positive value
    turns toward the character's own left.
    """
    side = name[-1] if name.endswith(("_l", "_r")) else None
    base = name[:-2] if side else name
    if base in TWIST_AT:
        start, end, _ = TWIST_AT[base]
        a, b = joint(f"{start}_{side}"), joint(f"{end}_{side}")
    else:
        child = main_child(name)
        a, b = joint(name), joint(child) if child else None
        if a is None or b is None:
            return "leaf"
    dx, dy, dz = (b[i] - a[i] for i in range(3))
    elevation = math.degrees(math.atan2(dz, math.hypot(dx, dy)))
    heading = math.degrees(math.atan2(dx, dy))
    return f"{elevation:+.1f}, {heading:+.1f}"


# How each mannequin bone's local X runs, from the research note (section 3.2
# of context/bastila-next-gen/track-b/research/ue5-mannequin-bones.md).
def x_axis(name: str) -> str:
    side = name[-1] if name.endswith(("_l", "_r")) else None
    if name in ("pelvis",):
        return "+X up"
    if name.startswith(("spine_", "neck_")) or name == "head":
        return "+X to the child"
    if name.startswith(("clavicle", "upperarm_", "lowerarm_", "hand_")) and "twist" not in name:
        return "+X to the child" if side == "l" else "+X to the parent"
    if name.startswith(("index", "middle", "ring", "pinky")):
        return "+X to the child" if side == "l" else "+X to the parent"
    if name.startswith(("thigh_", "calf_")) and "twist" not in name:
        return "+X to the parent" if side == "l" else "+X to the child"
    if name.startswith("foot_"):
        return "+X up" if side == "l" else "+X down"
    return "not known"


def clean(value: float) -> float:
    """Rounds away the sign of a negative zero."""
    return value + 0.0


def table() -> str:
    rows = [
        "| # | Bone | Parent | Kind | Local X | Direction (elevation, heading) | Unreal space (cm) | kjk space (m) |",
        "|---|---|---|---|---|---|---|---|",
    ]
    for number, (name, parent, kind) in enumerate(bones(), start=1):
        at = joint(name)
        if at is None:
            ue = kjk = "set in step B2"
        else:
            ue = "({:.2f}, {:.2f}, {:.2f})".format(*(clean(round(v, 2)) for v in at))
            kjk = "({:.4f}, {:.4f}, {:.4f})".format(
                clean(round(-at[0] / 100, 4)), clean(round(at[1] / 100, 4)), clean(round(at[2] / 100, 4))
            )
        own = kind in ("kjk face", "kjk hook")
        axis = "KOTOR's frame" if own else x_axis(name)
        way = "not used" if own or kind in ("IK helper", "other helper") or name == "root" else direction(name)
        rows.append(
            f"| {number} | `{name}` | {f'`{parent}`' if parent else '(none)'} | {kind} | {axis} | {way} | {ue} | {kjk} |"
        )
    return "\n".join(rows)


def angles() -> dict:
    """The reference pose's main angles, which a uniform scale keeps."""
    def vec(a, b):
        pa, pb = joint(a), joint(b)
        return tuple(pb[i] - pa[i] for i in range(3))

    def below_horizontal(v):
        return math.degrees(math.atan2(-v[2], math.hypot(v[0], v[1])))

    def between(u, v):
        dot = sum(u[i] * v[i] for i in range(3))
        return math.degrees(math.acos(dot / (math.dist(u, (0, 0, 0)) * math.dist(v, (0, 0, 0)))))

    upper = vec("upperarm_l", "lowerarm_l")
    fore = vec("lowerarm_l", "hand_l")
    thigh = vec("thigh_l", "calf_l")
    shin = vec("calf_l", "foot_l")
    return {
        "upper_arm_below_horizontal_deg": round(below_horizontal(upper), 1),
        "elbow_bend_deg": round(between(upper, fore), 1),
        "knee_bend_deg": round(between(thigh, shin), 1),
        "foot_below_horizontal_deg": round(below_horizontal(vec("foot_l", "ball_l")), 1),
        "head_joint_height_cm": round(joint("head")[2], 2),
        "pelvis_height_cm": round(joint("pelvis")[2], 2),
    }


TABLE_START = "<!-- bone table start: made by tools/character_remaster/ue_reference_body.py --update-doc -->"
TABLE_END = "<!-- bone table end -->"


def update_doc(path: str) -> None:
    """Replaces the bone table in the sheet with a freshly made one."""
    with open(path, encoding="utf-8") as handle:
        text = handle.read()
    start = text.index(TABLE_START) + len(TABLE_START)
    end = text.index(TABLE_END)
    text = text[:start] + "\n" + table() + "\n" + text[end:]
    with open(path, "w", encoding="utf-8", newline="\n") as handle:
        handle.write(text)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--json", help="write the bones, positions and frames to this file")
    parser.add_argument("--update-doc", help="replace the bone table in this copy of the sheet")
    args = parser.parse_args()
    problems = check_frames()
    for problem in problems:
        print("problem:", problem)
    all_frames = frames()
    if args.json:
        data = {
            "reference_scale": REFERENCE_SCALE,
            "angles": angles(),
            "bones": [
                {
                    "name": n,
                    "parent": p,
                    "kind": k,
                    "unreal_cm": joint(n),
                    "x_axis": "KOTOR's frame" if k in ("kjk face", "kjk hook") else x_axis(n),
                    "main_child": main_child(n),
                    "frame_unreal": all_frames[n],
                }
                for n, p, k in bones()
            ],
        }
        with open(args.json, "w", encoding="utf-8") as handle:
            json.dump(data, handle, indent=2)
    if args.update_doc:
        update_doc(args.update_doc)
    print(table())
    print()
    print(json.dumps(angles(), indent=2))
    print(f"{len(bones())} bones, {len(problems)} problems")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
