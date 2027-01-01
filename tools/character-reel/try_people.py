"""try_people.py f|m   Pictures of every person of people.py and of three bodies, to look at before the filming."""
import sys
from studio import *; from people import *; from face_probe import line
from places import place
T = WORK / 'people'; T.mkdir(parents=True, exist_ok=True); MOD = place('equipment') / 'mod_remade'; side = sys.argv[1]
with Studio(MOD, 4 if side == 'f' else 6, size='800x800') as s:
    z = 1.57 if side == 'f' else 1.66
    for i, who in enumerate(w for w in PEOPLE if w[0] == side):
        s.cmd('repro apply ' + line(PEOPLE[who][0], f't[0,0,{z}] d=1.6 y=18 p=0 fov=17', 'reel')); dress(s, who); s.calm(2 if i else 4, 25); s.picture(T / f't_{who}.png')
        if not i: (T / f'repro_{who}.txt').write_text(json.dumps(s.live().get('character') or s.live(), indent=1)[:6000])
    for k, (h, w, m) in enumerate(((-.8, -.5, -.4), (.8, .1, .9), (.1, 1, 0))):
        for a, b in (('height', h), ('weight', w), ('muscle', m)): s.cmd(f'character slider {a} {b}')
        s.cmd('character wear kotor_g_' + side); s.cmd('character camera full'); s.calm(1.5, 15); s.picture(T / f'b_{side}{k}.png')
