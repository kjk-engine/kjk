"""Makes the library of skins in `skins.json` from the two plain skins: `python skin_library.py [names]`.

Each entry names the colour of the neck and how old, freckled, spotted, red or wrinkled the skin is (`Look` in
`textures/skin_structure.py`). A name starts with `f_` for women and `m_` for men. The skins go to `hero/textures/skins/<name>`,
and `skin_bank.py` then writes them for the character creator.

A name that ends with `.json` is a character file. Its `skin_look` describes the skin in the same way, and the skin goes to
`hero/textures/chars/<name of the file>`, where `character.py` finds it.

The work runs on the graphics card and needs 4.5 GB of its memory (`KJK_GPU_GB=4.4`). One skin takes about 35 seconds. The skins of one gender share the
places of their texels, so it is faster to make all of them in one run than one by one.
"""
from __future__ import annotations

import argparse
import json
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).with_name("textures")))
import common as c  # noqa: E402
import gpu  # noqa: E402
import skin_structure as st  # noqa: E402

LIST = Path(__file__).with_name("skins.json")


def make(name: str) -> None:
    if name.endswith(".json"):
        spec = json.loads(Path(name).read_text(encoding="utf8"))
        given, gender, folder = spec["skin_look"], spec["gender"], c.HERO / "textures/chars" / Path(name).stem
    else:
        given, gender = json.loads(LIST.read_text(encoding="utf8"))[name], {"f": "female", "m": "male"}[name[0]]
        folder = c.HERO / "textures/skins" / name
    look = st.Look(**{k: v for k, v in given.items() if k != "label"})
    st.build(folder, gender, look, c.HERO / "textures" / c.PREFIX[gender])


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("names", nargs="*")
    a = p.parse_args()
    for name in a.names or json.loads(LIST.read_text(encoding="utf8")):
        start = time.time()
        make(name)
        print(f"{Path(name).stem}: {time.time() - start:.1f} seconds", flush=True)
    gpu.finish()
