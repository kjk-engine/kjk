"""Lists the sliders and looks, and takes pictures of the plain heads with presets and skins."""
from studio import *
T = WORK
CAM = 't[0,0,1.585] d=1.5 y=18 p=0 fov=16'
def line(char='k1:p_bastilaba app=4 sex=f', cam=CAM, rig='portrait', more=''): return f'KJK-REPRO/1 clip=rest t=0.0/1.0 f=1 spd=0.10 play=0 | char={char} fit=supported uw=athletic{more} | cam={cam} | light=0 rig={rig} lod=high dbg=off'
if __name__ == '__main__':
    from places import place
    with Studio(place('equipment') / 'mod_remade', 4, size='900x900') as s:
        for c in ('sliders face', 'sliders body', 'looks', 'clothes'): (T / f'{c.replace(" ", "_")}.txt').write_text(s.cmd('character ' + c, True), encoding='utf8')
        s.cmd('repro apply ' + line()); s.calm(6); s.picture(T / 'p_plain.png')
        for b, h in (('f_olive', 'long_female'), ('f_deep', 'afro_female'), ('f_old', 'bob_female'), ('f_freckled', 'braid_female')):
            s.cmd(f'character base {b}'); s.cmd(f'character hair {h}'); s.calm(3, 40); s.picture(T / f'p_{b}.png')
        for n in (3, 11, 27, 42): s.cmd(f'character random {n} 0.8 face'); s.calm(2, 20); s.picture(T / f'p_random{n}.png')
