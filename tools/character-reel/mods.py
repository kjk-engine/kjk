"""The mod folders of the reel. All files are links or copies, so no other work is touched."""
import os, shutil, sys
from pathlib import Path
from places import WORK, place
EQ = place('equipment'); HEAD = place('head'); OUT = WORK / 'mods'


def link(a, b):
    b.parent.mkdir(parents=True, exist_ok=True); b.unlink(missing_ok=True); os.link(a, b)


def lay(src, to, skip=()):
    for p in src.rglob('*'):
        if p.is_file() and p.name not in ('mod.toml', *skip): link(p, to / p.relative_to(src))


def garments(name, looks, masks=()):
    """looks: {'h_f': 'k1_01', ...}. The usual textures of a garment are replaced by those of the look."""
    to = OUT / name; shutil.rmtree(to, ignore_errors=True); lay(EQ / 'mod_remade', to); lay(HEAD, to); plain_heads(to); canderous(to); over = EQ / 'mod_remade/override'
    for g, look in looks.items():
        letter, side = g.split('_'); n = 0
        for lev in range(3):
            for end in ('', '_n', '_rm', '_e'):
                src = over / f'k{letter}{side}_{look.replace("_", "")}_{lev}{end}.tpc'
                if src.is_file(): link(src, to / 'override' / f'kotor{letter}{side}{lev}{end}.tpc'); n += 1
        assert n, f'{g} has no look {look}'
    for p in (EQ / 'masks/mod').rglob('*') if masks else ():
        if p.is_file() and p.name != 'mod.toml': link(p, to / p.relative_to(EQ / 'masks/mod'))
    return to


CAND = place('canderous')


def canderous(to):
    """Canderous' finished head on our man. The files are copies with Carth's names, because Studio loads our man under them."""
    for end in ('', '_lod1', '_lod2'):
        a = bytearray((CAND / f'override/p_candh{end}.mdl').read_bytes()); name = f'p_carthh{end}'.encode()
        a[20:52] = name.ljust(32, b'\0'); q = to / f'override/p_carthh{end}'
        for e, data in (('.mdl', bytes(a)), ('.mdx', (CAND / f'override/p_candh{end}.mdx').read_bytes())): q.with_suffix(e).unlink(missing_ok=True); q.with_suffix(e).write_bytes(data)
    for p in (CAND / 'override').glob('canderous_*.tpc'): link(p, to / 'override' / p.name)
    for e in ('', '_n', '_rm'): link(CAND / f'override/p_candba01{e}.tpc', to / f'override/p_carthba01{e}.tpc')
    for e in ('kjkface', 'toml'):
        q = to / f'models/p_carthh.{e}'; q.unlink(missing_ok=True); q.write_bytes((CAND / f'models/p_candh.{e}').read_bytes().replace(b'p_candh', b'p_carthh'))


def plain_heads(to):
    """The plain heads of the bodies under names of their own. Studio's sliders need them beside a head like Bastila's."""
    for side, name in (('f', 'p_bastilah'), ('m', 'p_carthh')):
        for end in ('mdl', 'mdx'):
            src = EQ / 'mod_remade/override' / f'{name}.{end}'
            if src.is_file(): link(src, to / 'override' / f'std_head_{side}.{end}')
