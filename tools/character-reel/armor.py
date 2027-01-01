"""The armor of the first part: each design in the original and remade, on the man and the woman, from a camera that goes on turning."""
from shotlib import *
import math
import plan as P
D = P.ARMOR; LEN = P.ARMOR_LEN * P.B
def cam(side, f):
    """Reel picture f. The camera turns round the figure over the whole part and never jumps."""
    u = f / (LEN * len(D)); yaw = (-1 if side == 'm' else 1) * 42 * math.cos(2 * math.pi * u)
    return (0, 0, .915 if side == 'm' else .87, 5.3 if side == 'm' else 5.0, yaw, -3, 22)
def shots(side, clip, a, b, make): return [((f - a) / 30, 'repro apply ' + make(f)) for f in range(a, b)]
EXTRA = 24            # pictures beyond both ends, for the changes
def main(which):
    m = mods.garments('armor', {f'{r.split("_")[0]}_{s}': look for r, look, _ in D for s in 'mf'})
    if 'new' in which:
        with Studio(m, 4, size='1100x1080') as s:
            for side in 'fm':
                for k, (r, look, _) in enumerate(D):
                    a, b = k * LEN, (k + 1) * LEN + EXTRA; g = f'kotor_{r.split("_")[0]}_{side}'; make = lambda f: line(side, 'pause1', P.when('pause1', side, f), cam(side, f), more=f'outfit={g}')
                    s.cmd('repro apply ' + make(a)); s.calm(3 if k else 7, 60); s.film(TAKES / f'armor_{k}_{side}_new.mp4', (b - a) / 30, shots(side, 0, a, b, make)); print(k, side, flush=True)
    if 'old' in which:
        for side in 'fm':
            for game in ('k1', 'tsl'):
                rows = [(k, r) for k, (r, _, _) in enumerate(D) if original(r, side)[0] == game]
                if not rows: continue
                with Studio(None, {'k1': (4, 6), 'tsl': (92, 137)}[game][side == 'm'], size='1100x1080', game=game) as s:
                    for k, r in rows:
                        _, char, worn = original(r, side); a, b = k * LEN - EXTRA, (k + 1) * LEN; make = lambda f: line(side, 'pause1', P.when('pause1', side, f), cam(side, f), char)
                        s.cmd('repro apply ' + make(a)); [s.cmd(c) for c in worn]; s.calm(2, 60); s.film(TAKES / f'armor_{k}_{side}_old.mp4', (b - a) / 30, shots(side, 0, a, b, make)); print(k, side, 'old', flush=True)
main(sys.argv[1:] or ['new', 'old'])
