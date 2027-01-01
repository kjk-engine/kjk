"""film.py women|men|bastila|body_f|body_m ...   Films the new shots of the reel. Each name is a job of its own, so several can run at once.
Every film has X extra pictures before and after its place, for the changes between shots."""
import math, re, sys, shutil
from studio import *; from people import *; from face_probe import line
from places import TAKES, WORK, place
T = WORK; MOD = place('equipment') / 'mod_remade'; HEAD = place('head'); X = 12
ease = lambda x: (lambda x: x * x * (3 - 2 * x))(min(max(x, 0.), 1.))
def now(s):
    """The line of the person that Studio shows, with everything that the creator changed."""
    a = s.cmd('repro', True); d = s.live(); c = d.get('character') or (d.get('untrusted_metadata') or {}).get('character') or {}
    a = a if 'KJK-REPRO' in a else str(c.get('repro')); assert 'KJK-REPRO' in a, a[:200]
    return a[a.index('KJK-REPRO'):].strip()
def put(text, cam, morph=None, clip=None):
    text = re.sub(r'cam=t\[[^\]]*\][^|]*', f'cam={cam} ', text)
    if morph is not None:
        m = 'morph=' + ','.join(f'{k}:{v:.4f}' for k, v in morph.items()); text = re.sub(r'morph=[^|]*', m + ' ', text) if 'morph=' in text else text.replace('| cam=', f'| {m} | cam=', 1)
    if clip: text = re.sub(r'clip=\S+ t=\S+', f'clip={clip[0]} t={clip[1]:.4f}/1.0', text)
    return text
def roll(s, name, make, n, more=()):
    s.cmd('repro apply ' + make(-X)); s.calm(2, 30)
    s.film(TAKES / f'{name}.mp4', (n + 2 * X) / 30, sorted([((f + X) / 30, 'repro apply ' + make(f)) for f in range(-X, n + X)] + list(more), key=lambda c: c[0])); print(name, flush=True)
FEATURES = [('nose', dict(nose_length=.7, nose_width=.6, nose_bump=.5)), ('jaw', dict(jaw_width=.9, chin_projection=.4, chin_width=.5)), ('cheeks', dict(cheekbone_width=.8, face_fat=.6)), ('eyes', dict(eye_size=-.5, eye_tilt=-.5, brow_height=-.5)), ('lips', dict(upper_lip=-.6, lower_lip=-.5, mouth_width=.6))]
STEP = 48                                  # pictures for each feature of the first face
def features(f):
    """The sliders of the first person: one group after another goes out and comes back."""
    out = dict(PEOPLE['f1'][1])
    for i, (_, far) in enumerate(FEATURES):
        u = min(max((f - i * STEP) / STEP, 0), 1); w = math.sin(math.pi * u) ** 2
        for k, v in far.items(): out[k] = out.get(k, 0) * (1 - w) + v * w
    return out
def faces(side):
    who = [w for w in PEOPLE if w[0] == side]; z = 1.57 if side == 'f' else 1.655
    with Studio(MOD, 4 if side == 'f' else 6) as s:
        for i, w in enumerate(who):
            s.cmd('repro apply ' + line(PEOPLE[w][0], f't[0,0,{z}] d=1.6 y=18 p=0 fov=17', 'reel')); dress(s, w); s.calm(1.5 if i else 5, 30); text = now(s)
            n = STEP * len(FEATURES) if w == 'f1' else 66
            roll(s, f'face_{w}', lambda f: put(text, f't[0,0,{z}] d=1.55 y={(26 - 44 * f / n) if w == "f1" else 22 - 20 * f / n:.3f} p=0 fov=17', features(f) if w == 'f1' else None), n)
BODY = ('height', 'weight', 'muscle'); ALONE = 72     # pictures for each slider, which moves alone: up, down and back
def body_at(f):
    """The three sliders of the body at a picture."""
    out = {}
    for i, k in enumerate(BODY): u = min(max((f - i * ALONE) / ALONE, 0), 1); out[k] = math.sin(2 * math.pi * ease(u))
    return out
def body(side):
    """The figure stands while the camera goes slowly round it. KOTOR's walk has few poses for each step and jumps where it starts again, so nobody walks here."""
    n = 3 * ALONE; who = {'f': 'f4', 'm': 'm1'}[side]
    with Studio(MOD, 4 if side == 'f' else 6, size='1100x1080') as s:
        s.cmd('repro apply ' + line(PEOPLE[who][0], 't[0,0,.9] d=5 y=18 p=0 fov=22', 'reel')); dress(s, who); s.cmd('character wear kotor_c_' + side); s.calm(4, 30); text = now(s); base = PEOPLE[who][1]
        make = lambda f: put(text, f't[0,0,.95] d=5.0 y={(-1 if side == "m" else 1) * (38 - 46 * f / n):.3f} p=-3 fov=23', {**base, **body_at(f)}, ('pause1', .2 + (f + X) / 30 * .75))
        roll(s, f'body_{side}', make, n)
def bastila():
    """Her face from near, for the opening and the end."""
    m = T / 'mods/bastila'; shutil.rmtree(m, ignore_errors=True)
    for src in (MOD, HEAD):
        for p in src.rglob('*'):
            if p.is_file() and p.name != 'mod.toml': q = m / p.relative_to(src); q.parent.mkdir(parents=True, exist_ok=True); q.unlink(missing_ok=True); os.link(p, q)
    with Studio(m, 4) as s:
        for name, n, a, b in (('open', 240, (1.55, 30), (1.15, 8)), ('last', 66, (1.7, 12), (1.6, 4))):
            make = lambda f: line('k1:p_bastilaba app=4 sex=f', f't[0,0,1.585] d={a[0] + (b[0] - a[0]) * f / n:.4f} y={a[1] + (b[1] - a[1]) * f / n:.3f} p=0 fov=14', 'reel', ' outfit=kotor_i_f')
            s.cmd('repro apply ' + make(0)); s.calm(6 if name == 'open' else 2, 60); (T / 'face_list.txt').write_text(s.cmd('face list', True)); roll(s, f'bastila_{name}', make, n, [(0, 'face look viewer 0.0')] + ([(0, f'face control eyes_closed_{e} 1') for e in 'lr'] + [(3.6 + k / 30, f'face control eyes_closed_{e} {1 - ease((k + 1) / 14):.3f}') for k in range(14) for e in 'lr'] if name == 'open' else [(0, 'face clear')]))
if __name__ == '__main__':
    for x in sys.argv[1:]: {'women': lambda: faces('f'), 'men': lambda: faces('m'), 'body_f': lambda: body('f'), 'body_m': lambda: body('m'), 'bastila': bastila}[x]()
