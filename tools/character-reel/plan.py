"""When everything happens. Times are in beats of 0.6 seconds, and 30 pictures make a second, so a beat has 18 pictures."""
import math
B = 18; FPS = 30
# The armor stands and turns: original, then remade. (row, look, name on the screen)
ARMOR = [('h_01', 'k1_01', 'HEAVY ARMOR'), ('g_03', 'k1_03', 'HEAVY ARMOR'), ('f_01', 'k1_01', 'MEDIUM ARMOR'), ('e_02', 'k1_02', 'MEDIUM ARMOR'), ('d_02', 'k1_02', 'LIGHT ARMOR')]
S0 = 0; S0_LEN = 6
S1 = S0 + S0_LEN; ARMOR_LEN = 6
S2 = S1 + ARMOR_LEN * len(ARMOR)
WALK = [('g_f', 'k1_01'), ('d_f', 'k1_05'), ('e_f', 'k1_03'), ('c_f', 'k1_02'), ('h_f', 'k1_01'), ('b_f', 'k1_01'), ('g_f', 'k1_06'), ('d_f', 'k1_03')]; WALK_LEN = 2
S3 = S2 + WALK_LEN * len(WALK)
ROBES = [('i_01', 'k1_01', 'JEDI ROBES', 'walk'), ('n_01', 'tsl_01', 'JEDI ROBES', 'run'), ('i2_01', 'tsl_01', 'JEDI ROBES', 'walk'), ('j_01', 'k1_01', 'REVAN\u2019S ROBES', 'walk')]; ROBE_LEN = 6
LONG = {('walk', 'f'): 1.0, ('walk', 'm'): 1.06667, ('run', 'f'): .733333, ('run', 'm'): .733333, ('pause1', 'f'): 10., ('pause1', 'm'): 6.66667}
def when(clip, side, f): return (f / 30) % LONG[clip, side]
def look(r):
    g, no = r['places'][0]; return f'{g}_{no:02d}'
# Headgear: (names for the woman and the man, beats, with the original first)
MASKS = [('012', '010', 4, 1), ('003', '006', 4, 1), ('010', '013', 1, 0), ('004', '012', 1, 0), ('013', '003', 1, 0), ('011', '001', 1, 0), ('006', '011', 1, 0), ('002', '004', 1, 0), ('001', '005', 1, 0), ('014', '002', 1, 0)]
def mask_times():
    out, at = [], 0
    for f, m, beats, old in MASKS: out.append(({'f': f'i_mask_{f}', 'm': f'i_mask_{m}'}, at * B, (at + beats) * B, old)); at += beats
    return out
WEAPON_LEN = 4; WEAPONS = [('w_lghtsbr_001', 50), ('w_blstrrfl_001', -40), ('w_vbroswrd_001', 50)]; WEAPON_NEAR = {'w_lghtsbr_001': 1.17, 'w_vbroswrd_001': 1.14}
SABER = 'w_lghtsbr_001'; FINALE = [('g_f', 'k1_03'), ('n_f', 'tsl_01'), ('h_f', 'k1_01'), ('j_f', 'k1_01'), ('i_f', 'k1_01')]; FINALE_LEN = 22
# (clip, pictures, length of the clip in seconds)
FIGHT = [('g2r1', 24, 2.0), ('c2a1', 52, 1.4667), ('ja:BOTH_BUTTERFLY_LEFT', 56, 1.5), ('g8a1', 56, 1.5), ('ja:BOTH_JUMPFLIPSLASHDOWN1', 52, 1.3), ('g2r1', 170, 2.0)]
def fight(f):
    f = min(max(f, 0), sum(x[1] for x in FIGHT) - 1)
    for clip, n, long in FIGHT:
        if f < n: return clip, (f / 30) % 1.5 if clip == 'g2r1' else f / (n - 1) * long * .99
        f -= n
def finale_cam(f):
    u = min(f / (16 * B), 1) + max(f / (16 * B) - 1, 0) * .3; e = .5 - .5 * math.cos(math.pi * min(max((u - .72) / .28, 0), 1)); return (0, 0, 1.03 + .22 * e, 5.1 - .4 * u - 1.3 * e, 66 - 50 * u, 1, 24)
