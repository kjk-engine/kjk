"""Finds the people who walked through something that an area's rooms draw.

    kjk export-room MODULE --out ROOMS
    kjk modules tsl MODULE > MODULE.txt
    through.py ROOMS MODULE.txt FLOOR TRACE

FLOOR is the height of the ground (m), and TRACE what `watch.py` reads. The
game's own rooms have rails and posts that people can walk through, because
the ground goes on behind them. Printed is each time that the middle of a body
was in such a thing, with the seconds, who it was and where. A `[[closed]]`
box in the area's file keeps everybody away from there.
"""
import re
import sys

import numpy as np
from PIL import Image, ImageDraw
from scipy import ndimage

from floor_plan import area, cut

CELL = 0.05
# What is drawn between these heights (metres over the ground) is in the way.
LOW, HIGH = 0.35, 1.4
# How near (metres) the middle of a body has to be to be in it.
NEAR = 0.12
# Shorter times apart (milliseconds) are one time.
ONCE = 400


def main():
    rooms, dump, floor, trace = sys.argv[1:]
    floor = float(floor)
    lines = np.concatenate([cut(faces, floor + height) for _, _, faces, _ in area(rooms, dump, floor)
                            for height in np.arange(LOW, HIGH, CELL)])
    first = lines.min((0, 1)) - 1
    size = np.ceil((lines.max((0, 1)) + 1 - first) / CELL).astype(int)
    picture = Image.new("1", tuple(map(int, size)))
    pen = ImageDraw.Draw(picture)
    for line in lines:
        pen.line([tuple(map(float, (end - first) / CELL)) for end in line], fill=1)
    away = ndimage.distance_transform_edt(~np.array(picture)) * CELL
    last, times = {}, []
    for line in open(trace, encoding="utf-8"):
        found = re.match(r"\S+ (\d+) (\S+) (?:rest )?at (-?[\d.]+),(-?[\d.]+)", line)
        if not found:
            continue
        now, who, at = int(found[1]), found[2], (float(found[3]), float(found[4]))
        x, y = ((np.array(at) - first) / CELL).astype(int)
        if not (0 <= x < size[0] and 0 <= y < size[1]) or away[y, x] > NEAR:
            continue
        if who not in last or now - last[who]["to"] > ONCE:
            last[who] = {"who": who, "from": now, "at": at}
            times.append(last[who])
        last[who]["to"] = now
    for time in times:
        print(f"{time['from'] / 1000:8.1f} s  {time['who']} is in something for "
              f"{(time['to'] - time['from']) / 1000:.2f} s at {time['at'][0]:.1f}, {time['at'][1]:.1f}")
    print(len(times), "times")


if __name__ == "__main__":
    main()
