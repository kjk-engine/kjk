"""Finds the people who took a much longer way than they had to.

    kjk export-room MODULE --out ROOMS
    kjk modules tsl MODULE > MODULE.txt
    long_ways.py ROOMS MODULE.txt FLOOR MOD TRACE

FLOOR is the height of the ground (m), MOD the folder of the mod, and TRACE
what `watch.py` reads. Printed is each walk that was at least `MORE` metres
and a third longer than the shortest way on the ground round the mod's things, round the
places that are closed, and round everybody who stood there when the walk
began: the second, who it was, both lengths, and from where to where.
"""
import math
import os
import re
import sys
import tomllib

import numpy as np
from scipy import ndimage
from scipy.sparse import coo_matrix
from scipy.sparse.csgraph import dijkstra

from floor_plan import area
from ways import CELL, HALF, Ground

MORE = 3.0
THIRD = 4 / 3
# So many cells of the ground are one step of the way.
STEP = 2
# A way out of a closed place, or past somebody who stands near, begins this
# far (metres) from where the person is.
REACH = 2.6


class Ways:
    def __init__(self, ground, free):
        self.ground, self.free = ground, free

    def cell(self, at):
        column, row = self.ground.cell(at)
        return round(row / STEP), round(column / STEP)

    def between(self, here, there, people):
        """How long the shortest way is, or None."""
        free = self.ground.without(self.free, people)[::STEP, ::STEP]
        rows, columns = free.shape
        number = np.arange(rows * columns).reshape(free.shape)
        ends, lengths = [], []
        for down, across in ((0, 1), (1, 0), (1, 1), (1, -1)):
            a = (slice(0, rows - down), slice(max(0, -across), columns - max(0, across)))
            b = (slice(down, rows), slice(max(0, across), columns - max(0, -across)))
            both = free[a] & free[b]
            ends.append((number[a][both], number[b][both]))
            lengths.append(np.full(both.sum(), math.hypot(down, across) * CELL * STEP))
        a, b = (np.concatenate(side) for side in zip(*ends))
        graph = coo_matrix((np.concatenate(lengths), (a, b)), shape=(number.size,) * 2).tocsr()
        near = lambda at: self.nearest(free, at)
        (begins, off), (over, left) = near(here), near(there)
        if max(off, left) > REACH:
            return None
        way = dijkstra(graph, directed=False, indices=number[begins])[number[over]]
        return None if math.isinf(way) else way + off + left

    def nearest(self, free, at):
        row, column = self.cell(at)
        reach = round(REACH / CELL / STEP) + 1
        top, side = max(0, row - reach), max(0, column - reach)
        found = np.argwhere(free[top:row + reach, side:column + reach]) + (top, side)
        if not len(found):
            return None, math.inf
        away = np.hypot(*(found - (row, column)).T)
        return tuple(found[away.argmin()]), away.min() * CELL * STEP


def walks(trace):
    """(second, who, points of the way, where the others stand) of each walk."""
    now, at, still, going = 0, {}, {}, {}
    for line in open(trace, encoding="utf-8"):
        said = re.match(r"\S+ (\d+) life (\S+): (\w+)", line)
        if said:
            who, does = said[2], said[3]
            if does == "Walk" and who not in going and who in at:
                others = [where for other, where in at.items() if other != who and still.get(other)]
                going[who] = (int(said[1]) / 1000, [at[who]], others)
            elif does != "Walk" and who in going:
                yield who, *going.pop(who)
            continue
        found = re.match(r"\S+ (\d+) (\S+) (rest )?at (-?[\d.]+),(-?[\d.]+)", line)
        if found:
            who, where = found[2], (float(found[4]), float(found[5]))
            at[who], still[who] = where, bool(found[3])
            if who in going and math.dist(where, going[who][1][-1]) > 0.2:
                going[who][1].append(where)


def main():
    rooms, dump, floor, mod, trace = sys.argv[1:]
    module, floor = os.path.splitext(os.path.basename(dump))[0], float(floor)
    boxes = tomllib.load(open(os.path.join(mod, "areas", f"{module}.toml"), "rb")).get("box", [])
    ground = Ground(np.concatenate([walked for *_, walked in area(rooms, dump, floor)]), floor)
    body = np.ones((2 * round(HALF / CELL) + 1,) * 2, bool)
    # Where nobody plans a way: these boxes have the room of a body in them.
    shut = [{**box, "role": "solid"} for box in boxes if box["role"] == "block"]
    free = ndimage.binary_erosion(ground.walked, body) & ~ground.boxes(shut)
    ways, much = Ways(ground, free), 0
    for who, second, points, others in walks(trace):
        long = sum(map(math.dist, points, points[1:]))
        if long < MORE or long < math.dist(points[0], points[-1]) + MORE:
            continue
        short = ways.between(points[0], points[-1], others)
        if short is None or long > max(short + MORE, short * THIRD):
            much += 1
            of = "no way" if short is None else f"{short:.1f} m"
            print(f"{second:8.1f} s  {who} walked {long:.1f} m, needed {of}: from {points[0]} to {points[-1]}")
    print(much, "long ways")


if __name__ == "__main__":
    main()
