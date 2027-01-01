"""Compares every slider end with bodies sampled from the shape space.

  python ranges.py <female|male> [bodies]

The sampled bodies vary around the base body. For every slider end this prints the measure that sits furthest out
compared with the samples, how many standard deviations that is, and how many samples go further.
"""
import sys

import numpy as np

import bank
import base as B
from measures import Measures


def main():
    g, n = sys.argv[1], int(sys.argv[2]) if len(sys.argv) > 2 else 20000
    m = Measures(g)
    v = m.b["v"].astype(np.float32)
    s = np.load(B.OUT / f"shape_space_{g}.npz")
    k = (np.concatenate([s["gnm"], s["mhr"]]) / np.sqrt(2)).astype(np.float32)
    start = m.value(v)
    z = np.random.default_rng(5).standard_normal((n, len(k)), np.float32)
    got = np.concatenate([m.value(v + (q @ k.reshape(len(k), -1)).reshape(-1, *v.shape)) for q in np.array_split(z, max(1, n // 100))]) - start
    std, low, high = got.std(0), got.min(0), got.max(0)
    skin = bank.load(g, m.b["v"])[0]
    over = 0
    for name, d in skin.items():
        if name.startswith("corr:"):
            continue
        c = m.value(m.b["v"] + d) - start
        i = int(np.argmax(np.abs(c) / np.maximum(std, 0.4)))
        beyond = ((got[:, i] > c[i]) if c[i] > 0 else (got[:, i] < c[i])).mean()
        out = [m.names[j] for j in range(len(c)) if c[j] > high[j] + 0.05 or c[j] < low[j] - 0.05]
        over += bool(out)
        print(f"  {name:32s} {m.names[i]:16s} {c[i]:+6.1f} cm {c[i]/std[i]:+5.1f} deviations, {100*beyond:7.3f}% go further" + (f"   OUTSIDE ALL SAMPLES: {', '.join(out)}" if out else ""))
    print(f"{g}: {over} slider ends have a measure outside all {n} samples")


if __name__ == "__main__":
    main()
