import json, sys
import time
from pathlib import Path
from places import TAKES, WORK
from studio import Studio
import mods
EQ = mods.EQ; T = WORK
PY = str(EQ / 'venv/Scripts/python.exe')
ROWS = {r['row']: r for r in json.loads((EQ / 'list.json').read_text(encoding='utf8'))}
WHO = {'f': ('k1:p_bastilaba', 4, 'f'), 'm': ('k1:p_carthba', 6, 'm')}


def line(side, clip, t, cam, char=None, more="", light=0, rig='reel'):
    c, app, sex = char or WHO[side]
    x, y, z, d, yaw, pitch, fov = cam
    return (f'KJK-REPRO/1 clip={clip} t={t:.4f}/1.0 f=1 spd=1.00 play=0 | char={c} app={app} sex={sex} fit=supported uw=athletic{" " + more if more else ""} | '
            f'cam=t[{x:.4f},{y:.4f},{z:.4f}] d={d:.4f} y={yaw:.3f} p={pitch:.3f} fov={fov:.2f} | light={light} rig={rig} lod=high dbg=off')


def original(row, side):
    """The game, the character of the line and the commands that put the original garment on KOTOR's own body."""
    r = ROWS[row]; game = r['places'][0][0]; i = 'mf'.index(side); model = r['models'][min(i, len(r['models']) - 1)]
    of = [t.split(':')[1] for t in r['textures'] if t.startswith(game + ':')]
    return game, (f'{game}:{model}', {'k1': (4, 6), 'tsl': (92, 137)}[game][side == 'm'], side), [f'character body {model}', f'character body_tex {of[min(i, len(of) - 1)]}']
