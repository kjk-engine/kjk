"""Films the other parts: parts.py walk|robes|masks|weapons|hilt|wall|finale. Every film has 12 extra pictures before and after its place, for the changes."""
from shotlib import *
import math, os
import plan as P
X = 12; W = T / 'mods/weapons/mod'
FULL = (0, 0, .92, 4.9, 22)
def hilts(m, rows):
    ix = json.loads((T / 'mods/weapons/index.json').read_text(encoding='utf8'))
    for r in rows:
        for p in (W / 'override').glob(f'r{ix[r]:03d}*'): mods.link(p, m / 'override' / p.name)
        for p in (W / 'override').glob('*'):
            if not p.name.startswith('r0') and not p.name.startswith('r1') and not (m / 'override' / p.name).exists(): mods.link(p, m / 'override' / p.name)
    return ix
def roll(s, name, make, a, b, before=(), rest=1.5, x=X):
    """Films the pictures a - x to b + x of the function `make`, which gives the line of a picture."""
    s.cmd('repro apply ' + make(a - x)); [s.cmd(c) for c in before]; s.calm(rest, 60)
    s.film(TAKES / f'{name}.mp4', (b - a + 2 * x) / 30, [((f - a + x) / 30, 'repro apply ' + make(f)) for f in range(a - x, b + x)]); print(name, flush=True)

def walk():
    """The woman walks towards us while her clothes change. The camera goes slowly from the legs to the face and round her."""
    n = P.WALK_LEN * P.B; todo = list(enumerate(P.WALK))
    for turn in range(3):
        now, rest = {}, []
        for k, (g, look) in todo:
            if now.setdefault(g, (look, []))[0] == look: now[g][1].append(k)
            else: rest.append((k, (g, look)))
        if not now: break
        m = mods.garments(f'walk{turn}', {g: v[0] for g, v in now.items()})
        with Studio(m, 4) as s:
            for i, (g, (_, ks)) in enumerate(now.items()):
                for k in ks:
                    def make(f):
                        u = f / (n * len(P.WALK)); e = .5 - .5 * math.cos(math.pi * min(max(u, 0), 1))
                        return line('f', 'walk', P.when('walk', 'f', f), (0, 0, .90 + .28 * e, 4.3 - 1.75 * e, -50 + 95 * u, -4 + 2 * e, 24), more=f'outfit=kotor_{g}')
                    roll(s, f'walk_{k}', make, k * n, (k + 1) * n, rest=1.5 if i else 6)
        todo = rest

def rcam(side, f, n):
    u = f / n; return (0, 0, .915 if side == 'm' else .87, 5.3 if side == 'm' else 5.0, (-1 if side == 'm' else 1) * (48 * math.cos(2 * math.pi * u * 1.0)), -3, 22)
def robes(which='new old'):
    n = P.ROBE_LEN * P.B; N = n * len(P.ROBES)
    if 'new' in which:
        m = mods.garments('robes', {f'{r.split("_")[0]}_{s}': look for r, look, _, _ in P.ROBES for s in 'mf'})
        with Studio(m, 4, size='1100x1080') as s:
            for side in 'fm':
                for k, (r, look, _, clip) in enumerate(P.ROBES):
                    g = f'kotor_{r.split("_")[0]}_{side}'
                    roll(s, f'robe_{k}_{side}_new', lambda f: line(side, clip, P.when(clip, side, f), rcam(side, f, N), more=f'outfit={g}'), k * n, (k + 1) * n, rest=2 if k else 6)
    if 'old' in which:
        for side in 'fm':
            for game in ('k1', 'tsl'):
                rows = [(k, r, c) for k, (r, _, _, c) in enumerate(P.ROBES) if original(r, side)[0] == game]
                with Studio(None, {'k1': (4, 6), 'tsl': (92, 137)}[game][side == 'm'], size='1100x1080', game=game) as s:
                    for k, r, clip in rows:
                        _, char, worn = original(r, side); roll(s, f'robe_{k}_{side}_old', lambda f: line(side, clip, P.when(clip, side, f), rcam(side, f, N), char), k * n, (k + 1) * n, worn, rest=3)

def mcam(side, f, n):
    u = f / n; return (0, 0, 1.655 if side == 'm' else 1.545, 1.45, (-1 if side == 'm' else 1) * (34 * math.cos(2 * math.pi * u)), -2, 22)
def masks(which='new old'):
    N = 16 * P.B; at = P.mask_times()
    if 'new' in which:
        m = mods.garments('masks', {'g_f': 'k1_03', 'e_m': 'k1_02'}, masks=True)
        with Studio(m, 4, size='1100x1080') as s:
            for side, g in (('f', 'g_f'), ('m', 'e_m')):
                for k, (mask, a, b, _) in enumerate(at): roll(s, f'mask_{k}_{side}_new', lambda f: line(side, 'pause1', P.when('pause1', side, f), mcam(side, f, N), more=f'outfit=kotor_{g}'), a, b, [f'character headgear {mask[side]}'], rest=1.5 if k else 5)
    if 'old' in which:
        for side, r in (('f', 'g_03'), ('m', 'e_02')):
            with Studio(None, (4, 6)[side == 'm'], size='1100x1080') as s:
                for k, (mask, a, b, old) in enumerate(at):
                    if old: _, char, worn = original(r, side); roll(s, f'mask_{k}_{side}_old', lambda f: line(side, 'pause1', P.when('pause1', side, f), mcam(side, f, N), char), a, b, [*worn, f'character headgear {mask[side]}'], rest=3)

def weapons():
    plan = json.loads((T / 'mods/weapons/plan.json').read_text(encoding='utf8')); n = P.WEAPON_LEN * P.B
    with Studio(W, 6, size='1920x1080') as s:
        for k, (row, turn) in enumerate(P.WEAPONS):
            for q in plan:
                if q['row'] != row or q['set'] != 'alone': continue
                num = lambda t: [float(v) for v in __import__('re').findall(r'-?\d+\.?\d*', t.split('cam=')[1].split('|')[0])]
                base = [x for x in q['pictures'] if x[0] == 'both'][0]; (x, y, _), z = num(base[1])[:3], num([x for x in q['pictures'] if x[0] == 'close0'][0][1])[2]
                w, h = (int(v) for v in base[2].split('x')); d = num(base[1])[3] * P.WEAPON_NEAR.get(row, 1.02) * (w / h) / (16 / 9)
                def make(f):
                    u = (f - k * n) / n; return base[1].split(' | cam=')[0] + f' | cam=t[{x},{y},{z}] d={d * (1.04 - .08 * u):.4f} y={180 + turn * (.5 - u):.3f} p={-14 + 18 * u:.3f} fov=26 | light=230 rig=reel lod=high dbg=off'
                roll(s, f'weapon_{k}_{"new" if q["which"] == "new" else "old"}', make, k * n, (k + 1) * n, [q['commands'][0], 'character hook freelookhook none'], rest=2)

def hilt():
    """The hilt of the opening, which lies still while the camera comes a little nearer."""
    plan = json.loads((T / 'mods/weapons/plan.json').read_text(encoding='utf8')); q = next(q for q in plan if q['row'] == P.SABER and q['set'] == 'alone' and q['which'] == 'new')
    line_ = next(x for x in q['pictures'] if x[0] == 'close0')[1]; x, y, z, d = [float(v) for v in __import__('re').findall(r'-?\d+\.?\d*', line_.split('cam=')[1].split('|')[0])][:4]
    with Studio(W, 6) as s: roll(s, 'hilt', lambda f: line_.split(' | cam=')[0] + f' | cam=t[{x},{y},{z}] d={.60 - .06 * f / 108:.4f} y=180 p=0 fov=26 | light=230 rig=reel lod=high dbg=off', 0, 6 * P.B, [q['commands'][0], 'character hook freelookhook none'], rest=6)

def wallw():
    """One picture of each remade weapon."""
    plan = json.loads((T / 'mods/weapons/plan.json').read_text(encoding='utf8')); O = T / 'wallw'; O.mkdir(exist_ok=True)
    with Studio(W, 6, size='900x600') as s:
        for q in plan:
            if q['which'] == 'original' or q['set'] != 'alone' or (O / f'{q["row"]}.png').exists(): continue
            base = [x for x in q['pictures'] if x[0] == 'both'][0]; s.cmd('repro apply ' + base[1].replace('light=230', 'light=230 rig=reel')); [s.cmd(c) for c in q['commands']]; s.calm(.8, 15); s.picture(O / f'{q["row"]}.png', base[2]); print(q['row'], flush=True)

def wallg():
    """One picture of each finished outfit and of all robes, on the woman and the man in turn."""
    O = T / 'wallg'; O.mkdir(exist_ok=True); todo = [r for r in ROWS.values() if r['kind'] == 'garment' and r['design'] not in ('l', 'bl', 'bm', 'bs')]
    seen = {}
    for r in todo:
        look = P.look(r)
        for s in 'fm': seen.setdefault((r['design'], s), []).append((r['row'], look))
    for turn in range(max(len(v) for v in seen.values())):
        now = {(d, s): v[turn] for (d, s), v in seen.items() if len(v) > turn and not (O / f'{v[turn][0]}_{s}.png').exists()}
        if not now: continue
        ok = {}
        for (d, s), (row, look) in now.items():
            if (EQ / f'mod_remade/override/k{d}{s}_{look.replace("_", "")}_0.tpc').is_file(): ok[f'{d}_{s}'] = look
            else: print('no look', row, s, look, flush=True)
        m = mods.garments('wallg', ok)
        with Studio(m, 4, size='600x1000') as st:
            for i, g in enumerate(ok):
                d, s = g.split('_'); st.cmd('repro apply ' + line(s, 'pause1', 0, (0, 0, .93 if s == 'm' else .88, 5.0 if s == 'm' else 4.75, 24, -3, 22), more=f'outfit=kotor_{g}')); st.calm(1.2 if i else 5, 30); st.picture(O / f'{now[d, s][0]}_{s}.png'); print(now[d, s][0], s, flush=True)

def finale():
    """One lightsaber attack, filmed in different clothes with the same movement and camera."""
    turn = {g: look for g, look in P.FINALE}; m = mods.garments('finale', turn); ix = hilts(m, [P.SABER]); n = P.FINALE_LEN * P.B
    with Studio(m, 4) as s:
        for k, (g, _) in enumerate(P.FINALE): roll(s, f'finale_{k}', lambda f: line('f', *P.fight(f), P.finale_cam(f), more=f'outfit=kotor_{g} rhand=r{ix[P.SABER]:03d}nh'), 0, n, rest=2 if k else 6)
if __name__ == '__main__':
    for x in sys.argv[1:]: x, _, w = x.partition(':'); globals()[x](*([w] if w else []))
