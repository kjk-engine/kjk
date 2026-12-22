"""Checks the joint tables of a version 2 bank against the model file they belong to.

  python check_bank.py <female|male> <mod folder>

The changes in the `bones` block are applied to the resting bones of the exported model. Every bone must then have moved
exactly as the `bind` block says, and no bone may have turned.
"""
import json
import struct
import sys
from pathlib import Path

import numpy as np

import bank
from posed import Posed


def table(file: Path) -> tuple[dict, bytes]:
    """The JSON at the end of a version 2 bank, and the bytes before it."""
    b = file.read_bytes()
    assert b[:8] == b"MPFBM002", f"{file} is not a version 2 bank"
    at = b.rfind(b"{", 0, b.find(b'"sliders"'))
    n = struct.unpack_from("<I", b, at - 4)[0]
    assert at + n == len(b), "the table does not end where the file ends"
    return json.loads(b[at:]), b[:at - 4]


def main():
    g, mod = sys.argv[1], Path(sys.argv[2])
    t, raw = table(mod / "mpfb_morphs" / ("mpfbf.mpfbm" if g == "female" else "mpfbm.mpfbm"))
    p = Posed(g, mod)
    par, rest = p.par, p.rest
    local = [np.linalg.inv(rest[par[i]]) @ rest[i] if par[i] >= 0 else rest[i] for i in range(len(rest))]
    worst = 0.0
    for name, rows in t["bones"].items():
        step = {n: np.array(x) for m, n, *x in rows if m == "body"}
        want = {n: np.array(x) for m, n, *x in t["bind"][name] if m == "body"}
        world = []
        for i, n in enumerate(p.names):
            m = local[i].copy()
            m[:3, 3] += step.get(n, 0)
            world.append(world[par[i]] @ m if par[i] >= 0 else m)
            worst = max(worst, float(np.abs(world[i][:3, 3] - rest[i][:3, 3] - want.get(n, 0)).max()))
    print(f"  joints: {len(t['bones'])} channels, the bones block and the bind block agree within {1000 * worst:.3f} mm")
    assert worst < 1e-4
    missing = [c for s in t["sliders"] for c in (s["neg"], s["pos"]) if c and c.encode() not in raw]
    missing += [c for n, (a, b) in t["corrections"].items() for c in (n, a, b) if c.encode() not in raw]
    print(f"  sliders: {len(t['sliders'])}, corrections: {len(t['corrections'])}, named channels that are not in the file: {len(missing)}")
    assert not missing and all(bank.corr_name(a, b) == n for n, (a, b) in t["corrections"].items())


if __name__ == "__main__":
    main()
