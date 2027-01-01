"""The rough cut of the character reel.   edit.py part NAME ...   edit.py join OUT.mp4   edit.py list
Times are in beats of 0.6 seconds (18 pictures). Sections named `old` use takes of the equipment reel as placeholders."""
import sys, json, subprocess, math
from pathlib import Path
import numpy as np, cv2, equipment_reel as R, plan as P
from cut import *
from cut import Take
from places import HERE, place
S = WORK; X = 12
@lru_cache(8)
def mine(name): return Take(S / 'takes' / f'{name}.mp4')
@lru_cache(3)
def talk(path): return Take(path)
smooth = lambda f, at, n: ease((f - at + n / 2) / n)
def full(im):
    h, w = im.shape[:2]
    if (w, h) == (W, H): return im
    k = max(W / w, H / h); im = cv2.resize(im, None, fx=k, fy=k, interpolation=cv2.INTER_CUBIC); y, x = (im.shape[0] - H) // 2, (im.shape[1] - W) // 2; return im[y:y + H, x:x + W]
def bar(im, name, v, y, seen=1.):
    """A slider on the screen. v goes from -1 to 1."""
    im = write(im, name, 90, y - 44, 30, seen, 6, (150, 190, 235)); x0, x1 = 90, 470; c = im[y - 2:y + 2, x0:x1].astype(np.float32); im[y - 2:y + 2, x0:x1] = (c * (1 - .5 * seen) + 127 * seen).clip(0, 255).astype(np.uint8)
    cv2.circle(im, (int((x0 + x1) / 2 + v * (x1 - x0) / 2), y), 11, tuple(int(255 * seen) for _ in range(3)), -1, cv2.LINE_AA); return im

def opening(f):
    """The hilt ignites. Its light finds her face in the dark."""
    a = R.intro(min(f, 47)); cutat = 66
    if f < cutat - 9: return a
    b = finish(mine('bastila_open')[f - cutat + X]); u = ease((f - cutat) / 120); y, x = R.GRID
    edge_ = np.clip((x / W - 1.15 + 1.5 * u) / .35, 0, 1)[..., None]; blue = b.astype(np.float32) * np.array((1.25, .75, .5), np.float32) * .55; t = ease((f - cutat - 90) / 60)
    b = np.clip(blue * edge_ * (1 - t) + b * t, 0, 255).astype(np.uint8)
    if f < cutat + 9: k = ease((f - cutat + 9) / 18); b = (hide(R.take('hilt')[min(f, 100) + X], f) * (1 - k) + b * k).astype(np.uint8)
    s = ease((f - 190) / 14) * ease((252 - f) / 12); b = write(b, 'KNIGHTS OF THE OLD REPUBLIC', W / 2, 842 - 8 * (1 - s), 30, s, 14, (150, 190, 235), True); return write(b, 'CHARACTER REMASTER', W / 2, 890, 84, s, 16, centre=True)
def hide(_, f): return R.intro(min(f, 47))

from film import FEATURES, STEP, BODY, ALONE, body_at
WHO = ['f2', 'm1', 'f3', 'm2', 'f4', 'm3']; F1, EACH = 13 * B, 3 * B
def faces(f):
    def one(k, j):
        if k == 0:
            j = j * STEP * len(FEATURES) / F1; im = finish(mine('face_f1')[j + X])
            for i, (name, _) in enumerate(FEATURES):
                u = (j - i * STEP) / STEP
                if 0 <= u < 1: im = bar(im, name.upper(), math.sin(math.pi * u) ** 2, 960, min(ease(u * 8), ease((1 - u) * 8)))
            return im
        return finish(mine('bastila_last' if k == len(WHO) + 1 else f'face_{WHO[k - 1]}')[j + X])
    starts = [0] + [F1 + i * EACH for i in range(len(WHO) + 1)] + [F1 + EACH * (len(WHO) + 1)]; k = max(i for i, a in enumerate(starts[:-1]) if a <= max(f, 0)); j = f - starts[k]; im = one(k, j); c = 14
    if k < len(WHO) + 1 and f > starts[k + 1] - c / 2: im = sweep(im, one(k + 1, f - starts[k + 1]), smooth(f, starts[k + 1], c), back=k % 2 == 1)
    if k and j < c / 2: im = sweep(one(k - 1, f - starts[k - 1]), im, smooth(j, 0, c), back=k % 2 == 0)
    return im
def bodies(f):
    im = finish(beside(mine('body_f')[f + X], mine('body_m')[f + X])); v = body_at(f); i = min(max(f, 0) // ALONE, 2); s = min(ease((f - 2) / 12), ease((3 * ALONE - f) / 10))
    for q, k in enumerate(BODY): im = bar(im, k.upper(), v[k], 790 + 90 * q, s * (1 if q == i else .4))
    return im
NEW = list(range(len(P.MASKS)))
def masks(f):
    at = P.mask_times(); g = min(max(f, 0), len(NEW) * B - 1); k = g // B; j = f - k * B
    def one(k, j): a = at[k][1]; old = at[k][3]; return R.pair('mask', k, 'new', j + a, j + X + (40 if old else 0))
    im = one(k, j); c = 10
    if j > B - c / 2 and k + 1 < len(NEW): im = sweep(im, one(k + 1, j - B), smooth(j, B, c), back=k % 2 == 1)
    if j < c / 2 and k: im = sweep(one(k - 1, j + B), im, smooth(j, 0, c), back=k % 2 == 0)
    return finish(im)
RL = 5 * B
def robes(f):
    g = min(max(f, 0), 4 * RL - 1); k = g // RL; j = f - k * RL; one = lambda k, j: R.pair('robe', k, 'new', j, j + X); im = one(k, j); c = 18
    if j > RL - c / 2 and k < 3: im = sweep(im, one(k + 1, j - RL), smooth(j, RL, c), back=k % 2 == 1)
    if j < c / 2 and k: im = sweep(one(k - 1, j + RL), im, smooth(j, 0, c), back=k % 2 == 0)
    return finish(im)
SPOKEN = place('speech')
CUT = [(0.25, 3.337), (0.25, 4.558), (0.27, 5.282)]
# (film, first and last second): only the strongest sentences. The plain version for judging will have the whole lines.
LINES = [(SPOKEN / 'calm_near.mp4', *CUT[0]), (SPOKEN / 'angry.mp4', *CUT[1]), (SPOKEN / 'man/proud.mp4', *CUT[2])]
def long(q): return round((q[2] - q[1]) * 30)
def speech(f):
    for q in LINES:
        n = long(q)
        if f < n or q == LINES[-1]: break
        f -= n
    return (full(talk(q[0])[f + round(q[1] * 30)]) * min(ease((f + 4) / 8), ease((n - f + 2) / 8))).astype(np.uint8)
WL = 45
def weapons(f):
    g = min(max(f, 0), 3 * WL - 1); k = g // WL; j = f - k * WL; one = lambda k, j: R.level(R.take(f'weapon_{k}_new')[j + X + 14]); im = one(k, j); c = 14
    if f >= 3 * WL: return R.wallw(f - 3 * WL)
    if j > WL - c / 2: im = sweep(im, one(k + 1, j - WL) if k < 2 else one(k, j), smooth(j, WL, c), back=True)
    if j < c / 2 and k: im = sweep(one(k - 1, j + WL), im, smooth(j, 0, c), back=True)
    return finish(im)
def ending(f):
    im = R.finale(16 * B + f); s = ease((f - 14) / 26); im = (im * (1 - .55 * s)).astype(np.uint8); off = 1 - ease((f - 112) / 10)
    im = write(im, 'KNIGHTS OF THE OLD REPUBLIC', W / 2, 742, 30, s, 14, (150, 190, 235), True); im = write(im, 'CHARACTER REMASTER', W / 2, 792, 84, s, 16, centre=True); return (im * off).astype(np.uint8)
TALK = sum(map(long, LINES)) 
SECTIONS = [('opening', opening, 14 * B, 'placeholder: she will open her eyes, wear the robe and hold the blade'), ('faces', faces, 34 * B, ''), ('bodies', bodies, 12 * B, ''), ('wardrobe', lambda f: R.walk(f), 16 * B, 'placeholder: older take, will be filmed again with the repaired armor'),
 ('headgear', masks, 10 * B, 'placeholder: older take'), ('robes', robes, 4 * RL, 'placeholder: will turn, run and kneel in slow motion'), ('speech', speech, TALK, 'will be filmed wider and sharper'), ('weapons', weapons, 3 * WL + 8 * B, 'placeholder: hand and belt shots to be filmed'),
 ('fight', lambda f: R.finale(f), 16 * B, 'placeholder: will be filmed in the real game, with a block, a roll and a Force power'), ('ending', ending, 8 * B, 'placeholder: group shot to be filmed')]
def notes(im, k, f):
    """The number of the shot and what is missing. Only the rough cut shows them."""
    name, _, n, note = SECTIONS[k]; at = sum(x[2] for x in SECTIONS[:k]) + f; im = im.copy(); im[:58] = (im[:58] * .35).astype(np.uint8)
    im = write(im, f'{k + 1}  {name.upper()}   {at // 1800}:{at // 30 % 60:02d}', 30, 8, 28, 1., 3); return write(im, note, 620, 10, 26, .85, 1, (255, 205, 120)) if note else im
def part(name):
    k = [x[0] for x in SECTIONS].index(name); _, s, n, _ = SECTIONS[k]; J = 16; cuts = {'opening', 'speech', 'ending', 'weapons', 'fight'}
    def frames():
        for f in range(n):
            im = s(f)
            if f < J / 2 and k and name not in cuts and SECTIONS[k - 1][0] != 'speech': q = SECTIONS[k - 1]; im = sweep(q[1](f + q[2]), im, smooth(f, 0, J), back=k % 2 == 0)
            if f > n - J / 2 and k + 1 < len(SECTIONS) and SECTIONS[k + 1][0] not in cuts and name != 'speech': im = sweep(im, SECTIONS[k + 1][1](f - n), smooth(f, n, J), back=k % 2 == 1)
            yield notes(im, k, f)
    save(frames(), S / f'part_{name}.mp4', n); print(name, n / 30, flush=True)
def sound(out):
    import wave; at = {}; t = 0
    for name, _, n, _ in SECTIONS: at[name] = t / 30; t += n
    total = t / 30; b = .6; sp, we = at['speech'], at['weapons']
    ev = [[1.2, 'ignite', 3.2]] + [[at[x], w] for x in ('faces', 'bodies', 'wardrobe', 'headgear', 'robes', 'weapons', 'fight') for w in ('whoosh', 'hit')]
    ev += [[at['faces'] + (13 + 3 * i) * b, 'whoosh'] for i in range(7)] + [[at['wardrobe'] + 2 * b * k, 'whoosh'] for k in range(1, 8)] + [[at['headgear'] + b * k, 'tick'] for k in range(10)] + [[at['robes'] + 3. * k, 'whoosh'] for k in range(1, 4)] + [[we + 1.5 * k, 'whoosh'] for k in (1, 2, 3)]
    ev += [[at['fight'] + c / 30, 'whoosh'] for c in R.CUTS] + [[at['fight'], 'ignite', 9.6], [at['ending'], 'hit']]
    en = [[0, .05], [at['faces'] - .1, .2], [at['faces'], .5], [at['bodies'], .62], [at['wardrobe'], .85], [at['headgear'], .8], [at['robes'] - .1, .8], [at['robes'], .5], [sp - 1, .3], [sp, 0], [we - .05, 0], [we, .95], [at['fight'], 1.], [at['ending'] - .1, 1.], [at['ending'] + .3, .2], [total, 0]]
    (S / 'events.json').write_text(json.dumps(dict(events=ev, energy=en))); subprocess.run([sys.executable, str(HERE / 'music.py'), str(S / 'music.wav'), str(total), str(S / 'events.json')], check=True)
    from scipy.io import wavfile; r, a = wavfile.read(S / 'music.wav'); a = a.astype(np.float32) / 32768; tt = np.arange(len(a)) / r
    a *= (1 - np.clip((tt - sp + .8) / .8, 0, 1) * np.clip((we - tt) / .05, 0, 1))[:, None] * .6; t = sp
    for p in LINES:
        raw = subprocess.run(['ffmpeg', '-v', 'error', '-ss', f'{p[1]:.3f}', '-t', f'{p[2] - p[1]:.3f}', '-i', str(p[0]), '-f', 'f32le', '-ac', '2', '-ar', str(r), '-'], capture_output=True, check=True).stdout; v = np.frombuffer(raw, np.float32).reshape(-1, 2); i = int(t * r); m = min(len(v), len(a) - i); v = v[:m].copy(); z = min(1200, m // 2); v[:z] *= np.linspace(0, 1, z)[:, None]; v[-z:] *= np.linspace(1, 0, z)[:, None]; a[i:i + m] += v * (.75 / max(np.abs(v).max(), .05)); t += long(p) / 30
    wavfile.write(out, r, (np.clip(a, -1, 1) * 32767).astype(np.int16))
if __name__ == '__main__':
    if sys.argv[1] == 'list':
        t = 0
        for name, _, n, note in SECTIONS: print(f'{t / 30:6.1f} s  {n / 30:5.1f} s  {name:10} {note}'); t += n
        print(f'{t / 30:.1f} s')
    if sys.argv[1] == 'part': [part(x) for x in sys.argv[2:]]
    if sys.argv[1] == 'join':
        (S / 'sound.wav').is_file() or sound(S / 'sound.wav'); (S / 'parts.txt').write_text(''.join(f"file 'part_{x[0]}.mp4'\n" for x in SECTIONS))
        subprocess.run(['ffmpeg', '-y', '-loglevel', 'error', '-f', 'concat', '-safe', '0', '-i', str(S / 'parts.txt'), '-i', str(S / 'sound.wav'), '-vf', 'scale=1280:720', '-c:v', 'libx264', '-preset', 'fast', '-crf', '21', '-maxrate', '1500k', '-bufsize', '4000k', '-pix_fmt', 'yuv420p', '-c:a', 'aac', '-b:a', '160k', '-shortest', '-movflags', '+faststart', sys.argv[2]], check=True); print(sys.argv[2], Path(sys.argv[2]).stat().st_size / 1e6, 'MB')
