"""Joins the whole reel: equipment_reel.py part A B ... | join OUT.mp4. Join writes the pictures, the sound and the film below 20 MB."""
import json, math
from cut import *
import plan as P
X = 12
def take(name): return _take(name)
@lru_cache(14)
def _take(name): return Take(TAKES / f'{name}.mp4')
smooth = lambda f, at, n: ease((f - at + n / 2) / n)

E = 860
def intro(f):
    im = take('hilt')[f + X]; h = im.astype(np.float32); lum = h.max(2); lum[:350] = 0; lum[730:] = 0; col = np.where((lum > 45).sum(0) > 12)[0]; right = int(col.max()) if len(col) else 1200
    rows = np.where((lum[:, right - 26:right - 4] > 45).any(1))[0]; mid = int(rows.mean()) if len(rows) else 540; half = max(len(rows) * .27, 8)
    shift = E - right; h = cv2.warpAffine(h, np.float32([[1, 0, shift], [0, 1, 0]]), (W, H), borderMode=cv2.BORDER_REPLICATE); at = 36; tip = E + (W + 200 - E) * ease((f - at) / 9) ** 1.0
    h *= .12 + .88 * ease((f - 2) / 30) if f < at else 1.
    if f >= at:
        y, x = GRID; flick = 1 + .035 * math.sin(f * 1.9) + .025 * math.sin(f * 3.3); dx = np.maximum(np.maximum(E - 30 - x, x - tip), 0); r = np.sqrt((y - mid) ** 2 + dx ** 2)
        core = np.clip((half * .70 - r) / 5 + .5, 0, 1); g = np.exp(-np.maximum(r - half * .6, 0) / 13) * .95 + np.exp(-r / 60) * .42 + np.exp(-r / 210) * .15 * flick; g *= .35 + .65 * np.clip((x - E + 90) / 180, 0, 1); core *= x > E - 5
        h = h + g[..., None] * np.array((255, 120, 40), np.float32) * flick; h = h * (1 - core[..., None]) + core[..., None] * np.array((255, 250, 244), np.float32)
    im = np.clip(h, 0, 255).astype(np.uint8); s = ease((f - 48) / 14)
    im = write(im, 'KNIGHTS OF THE OLD REPUBLIC', W / 2, 742 - 8 * (1 - s), 30, s, 14, (150, 190, 235), True); s = ease((f - 56) / 14)
    return write(im, 'EQUIPMENT REMASTER', W / 2, 792 - 10 * (1 - s), 84, s, 16, centre=True)
GRID = tuple(np.mgrid[0:H, 0:W].astype(np.float32))

def pair(kind, k, new, f, a):
    """Woman and man beside each other. a is the number of the picture of the film."""
    return beside(take(f'{kind}_{k}_f_{new}')[a], take(f'{kind}_{k}_m_{new}')[a])

def before_after(kind, count, beats, change, names, xo, xn):
    """Each design in the original and then remade. xo and xn are the extra pictures at the beginning of the two kinds of films."""
    n = beats * B
    def frame(f):
        g = min(max(f, 0), n * count - 1); k = g // n; j = f - k * n; p = smooth(j, change * B, 20)
        old = lambda k, j: pair(kind, k, 'old', f, j + xo); new = lambda k, j: pair(kind, k, 'new', f, j + xn)
        im = new(k, j) if p >= 1 else old(k, j) if p <= 0 else sweep(old(k, j), new(k, j), p); seen, q = 1., p; name = names[k]
        if j > n - 9 and k + 1 < count: im = sweep(im, old(k + 1, j - n), smooth(j, n, 18), back=True); 
        if j < 9 and k > 0: im = sweep(new(k - 1, j + n), im, smooth(j, 0, 18), back=True)
        if j < 9 and k > 0: q = max(q, 1 - ease((j + 9) / 14)); 
        if j > n - 9 and k + 1 < count: q = 1 - ease((j - n + 9) / 14); name = names[k] if j < n - 2 else names[k + 1]
        if f < 14: seen = ease((f - 2) / 12)
        if f > n * count - 10: seen = ease((n * count - f) / 10)
        return label(finish(im), name, q, seen)
    return frame

armor = before_after('armor', len(P.ARMOR), P.ARMOR_LEN, 2.5, [x[2] for x in P.ARMOR], 24, 0)
robes = before_after('robe', len(P.ROBES), P.ROBE_LEN, 2, [x[2] for x in P.ROBES], X, X)

def walk(f):
    n = P.WALK_LEN * B; g = min(max(f, 0), n * len(P.WALK) - 1); k = g // n; j = f - k * n; im = take(f'walk_{k}')[j + X]; c = 14; down = k % 2
    if j > n - c / 2 and k + 1 < len(P.WALK): im = wipe(im, take(f'walk_{k + 1}')[j - n + X], smooth(j, n, c), (k + 1) % 2)
    if j < c / 2 and k > 0: im = wipe(take(f'walk_{k - 1}')[j + n + X], im, smooth(j, 0, c), k % 2)
    return finish(im)

@lru_cache(None)
def high(up):
    y, x = GRID; d = (H - y if up else y) + .16 * x; return (d - d.min()) / (d.max() - d.min())
def wipe(a, b, p, up):
    """b runs over the figure from the feet to the head, or down again."""
    if p <= 0: return a
    if p >= 1: return b
    d = (high(up) - (-.06 + 1.12 * p)) * H; m = np.clip(.5 - d / 8, 0, 1)[..., None]; body = np.maximum(a, b).max(2).astype(np.float32); body = np.clip((cv2.GaussianBlur(body, (0, 0), 6) - 14) / 50, .10, 1)
    g = (np.exp(-np.abs(d) / 5) + np.exp(-np.abs(d) / 40) * .35) * body; return np.clip(a * (1 - m) + b * m + g[..., None] * np.array((255, 215, 170), np.float32), 0, 255).astype(np.uint8)

def masks(f):
    at = P.mask_times(); N = at[-1][2]; g = min(max(f, 0), N - 1); k = next(i for i, x in enumerate(at) if x[1] <= g < x[2])
    def one(k, f):
        _, a, b, old = at[k]; j = f - a + X; new = pair('mask', k, 'new', f, j)
        if not old: return new, 1.
        p = smooth(f, a + 1.75 * B, 18); return (new if p >= 1 else sweep(pair('mask', k, 'old', f, j), new, p)), p
    im, p = one(k, f); a, b = at[k][1:3]; c = 12
    if f > b - c / 2 and k + 1 < len(at): im2, q = one(k + 1, f); im = sweep(im, im2, smooth(f, b, c), back=k % 2 == 0); p = p + (q - p) * smooth(f, b, c)
    if f < a + c / 2 and k > 0: im2, q = one(k - 1, f); s = smooth(f, a, c); im = sweep(im2, im, s, back=(k - 1) % 2 == 0); p = q + (p - q) * s
    im = finish(im); return label((im * (1 - ease((f + 6) / 12) * (1 - corner() ** .6))).astype(np.uint8), 'HEADGEAR', p, min(ease((f - 2) / 12), ease((N - f) / 10)))

def level(im): return np.clip((im.astype(np.float32) - 16) * 1.10, 0, 255).astype(np.uint8)
def weapons(f):
    n = P.WEAPON_LEN * B; N = n * len(P.WEAPONS); g = min(max(f, 0), N - 1); k = g // n; j = f - k * n
    def one(k, j): p = smooth(j, 1.5 * B, 18); a = lambda w: level(take(f'weapon_{k}_{w}')[j + X]); return (a('new') if p >= 1 else sweep(a('old'), a('new'), p)), p
    im, p = one(k, j)
    if j > n - 8 and k + 1 < len(P.WEAPONS): im = sweep(im, one(k + 1, j - n)[0], smooth(j, n, 16), back=True); p = 1 - ease((j - n + 8) / 14)
    if j < 8 and k > 0: im = sweep(one(k - 1, j + n)[0], im, smooth(j, 0, 16), back=True); p = max(p, 1 - ease((j + 8) / 14))
    return label(finish(im), ['LIGHTSABERS', 'BLASTERS', 'MELEE WEAPONS'][min(k + (j > n - 2), 2)], p, min(ease((f - 2) / 12), ease((N - f) / 10)))

@lru_cache(None)
def corner():
    y, x = GRID; return (1 - .88 * np.exp(-(np.maximum(np.abs(x - 420) - 330, 0) / 170) ** 2 - (np.maximum(np.abs(y - 998) - 30, 0) / 62) ** 2))[..., None]
def shade(im): return (im * corner()).astype(np.uint8)

@lru_cache(None)
def strips():
    """The remade weapons in six long rows."""
    h = 176; cells = []
    for n, p in enumerate(sorted((T / 'wallw').glob('*.png'))):
        hilt = 'sbr' in p.stem
        if hilt and n % 3: continue
        im = cv2.imread(str(p)); im = im[:im.shape[0] // 2]; im = np.clip(255 * (np.clip(im.astype(np.float32) - 11, 0, 255) / 244) ** .8 * 1.05, 0, 255).astype(np.uint8); m = im.max(2) > 34; ys, xs = np.where(m)
        if len(ys) < 50: continue
        im = im[max(ys.min() - 4, 0):ys.max() + 5, max(xs.min() - 4, 0):xs.max() + 5]; s = min((h - 30) / im.shape[0], (300 if hilt else 460) / im.shape[1]); cells.append(cv2.resize(im, None, fx=s, fy=s, interpolation=cv2.INTER_AREA))
    np.random.default_rng(3).shuffle(cells) if False else None; order = np.random.default_rng(3).permutation(len(cells)); rows = [[] for _ in range(6)]; long = [0] * 6
    for i in order: r = int(np.argmin(long)); rows[r].append(cells[i]); long[r] += cells[i].shape[1] + 70
    out = []
    for r in rows:
        s = np.zeros((h, sum(c.shape[1] + 70 for c in r), 3), np.uint8); x = 0
        for c in r: y = (h - c.shape[0]) // 2; s[y:y + c.shape[0], x + 35:x + 35 + c.shape[1]] = c; x += c.shape[1] + 70
        out.append(s)
    return out
def wallw(f):
    """The rows glide against each other, leaning a little, and light up one after another."""
    N = 8 * B; big = np.zeros((H, W, 3), np.uint8); s = strips()
    for i, r in enumerate(s):
        L = r.shape[1]; go = (260 + 7.2 * f + 40 * i) * (1 if i % 2 else -1); x = go % L; k = int(x); need = np.arange(k, k + W + 2) % L; part = r[:, need]; part = cv2.warpAffine(part, np.float32([[1, 0, -(x - k)], [0, 1, 0]]), (W, r.shape[0]))
        y = 12 + i * 176; big[y:y + 176] = (part * (.15 + .85 * ease((f + 8 - 3 * i) / 14))).astype(np.uint8)
    z = 1.10 - .05 * f / N; M = cv2.getRotationMatrix2D((W / 2, H / 2), -4, z * 1.06); big = cv2.warpAffine(big, M, (W, H), flags=cv2.INTER_LINEAR)
    return write(shade(finish(big)), '154 WEAPONS', 90, 968, 50, min(ease((f - 8) / 12), ease((N - f) / 10)), 6)

@lru_cache(None)
def wall():
    """All outfits in a field of 24 x 9 cells, with the first picture in the middle."""
    order = [p for p in sorted((T / 'wallg').glob('*.png'))]; cw, ch = 330, 560; cols = 20; rows = 9; rng = np.random.default_rng(7); order = [order[i] for i in rng.permutation(len(order))]; front = [p for p in order if p.stem == 'i_01_f']; order = [p for p in order if p.stem != 'i_01_f']; order.sort(key=lambda p: p.stem.split('_')[0] in ('n', 'i2', 'j'))
    big = np.zeros((rows * ch, cols * cw, 3), np.uint8); spots = sorted(((r, c) for r in range(rows) for c in range(cols)), key=lambda q: ((q[0] - rows // 2) * ch / 1080) ** 2 + ((q[1] - cols // 2) * cw / 1920) ** 2)
    for (r, c), p in zip(spots, (front + order) * 3): im = cv2.imread(str(p)); im = cv2.resize(im, (int(im.shape[1] * ch / im.shape[0]), ch), interpolation=cv2.INTER_AREA); x = (im.shape[1] - cw) // 2; big[r * ch:(r + 1) * ch, c * cw:(c + 1) * cw] = im[:, max(x, 0):max(x, 0) + cw]
    levels = [big]
    for _ in range(3): levels.append(cv2.resize(levels[-1], None, fx=.5, fy=.5, interpolation=cv2.INTER_AREA))
    return levels, ((cols // 2 + .5) * cw, (rows // 2 + .5) * ch), cw * cols, ch * rows
def wallg(f):
    N = 8 * B; lev, (cx, cy), bw, bh = wall(); u = ease((f + 6) / (N * .86)); z0, z1 = 1.7, max(W / bw, H / bh) * 1.03; z = z0 * (z1 / z0) ** u + (1 - 0) * 0; z *= 1 - .0002 * max(f - N * .8, 0)
    tx, ty = cx + (bw / 2 - cx) * u, cy + (bh / 2 - cy) * u; i = min(max(int(math.log2(1 / z)), 0), 3); s = z * 2 ** i
    M = np.float32([[s, 0, W / 2 - tx * z], [0, s, H / 2 - ty * z]]); im = cv2.warpAffine(lev[i], M, (W, H), flags=cv2.INTER_LINEAR if s < .8 else cv2.INTER_CUBIC)
    return write(shade(finish(im)), '102 OUTFITS', 90, 968, 50, min(ease((f - 24) / 12), ease((N - f) / 10)), 6)

CUTS = [48, 100, 150, 206]
def finale(f):
    k = sum(f >= c for c in CUTS); a = lambda k: take(f'finale_{k}')[f + X]; im = a(k); c = 10
    for i, at in enumerate(CUTS):
        if abs(f - at) < c / 2: im = sweep(a(i), a(i + 1), smooth(f, at, c), back=i % 2 == 1, tint=(255, 190, 120)); flash = 1 - abs(f - at) / (c / 2); im = np.clip(im * (1 + .22 * flash), 0, 255).astype(np.uint8)
    return finish(im)
def end(f):
    g = f; im = finale(16 * B + f) if f >= 0 else finale(16 * B + f); s = ease((f - 8) / 26); im = (im * (1 - .55 * s)).astype(np.uint8) if s else im
    im = write(im, 'KNIGHTS OF THE OLD REPUBLIC', W / 2, 742, 30, s, 14, (150, 190, 235), True); im = write(im, 'EQUIPMENT REMASTER', W / 2, 792, 84, s, 16, centre=True)
    return (im * ease((6 * B - f) / 22)).astype(np.uint8)

SECTIONS = [(intro, 6), (armor, P.ARMOR_LEN * len(P.ARMOR)), (walk, P.WALK_LEN * len(P.WALK)), (robes, P.ROBE_LEN * len(P.ROBES)), (masks, 16), (weapons, P.WEAPON_LEN * len(P.WEAPONS)), (wallw, 8), (wallg, 8), (finale, 16), (end, 6)]
JOIN = 16
def frames(first=0, last=None):
    at = 0; starts = []
    for s, n in SECTIONS: starts.append(at); at += n * B
    for f in range(first * B, (last * B) if last else at):
        k = max(i for i, a in enumerate(starts) if a <= f); s, n = SECTIONS[k]; j = f - starts[k]; im = s(j)
        if j > n * B - JOIN / 2 and k + 1 < len(SECTIONS) - 1: im = sweep(im, SECTIONS[k + 1][0](j - n * B), smooth(j, n * B, JOIN), back=k % 2 == 1)
        if j < JOIN / 2 and 0 < k < len(SECTIONS) - 1: p = SECTIONS[k - 1]; im = sweep(p[0](j + p[1] * B), im, smooth(j, 0, JOIN), back=k % 2 == 0)
        yield im
def sound(out):
    b = .6; ev = [[1.2, 'ignite', 3.2]]; at = 0; st = []
    for s, n in SECTIONS: st.append(at); at += n
    for x in st[1:-1]: ev += [[x * b, 'whoosh'], [x * b, 'hit']]
    for start, count, n, ch in ((st[1], len(P.ARMOR), P.ARMOR_LEN, 2.5), (st[3], len(P.ROBES), P.ROBE_LEN, 2), (st[5], len(P.WEAPONS), P.WEAPON_LEN, 1.5)): ev += [[(start + k * n + ch) * b, 'whoosh'] for k in range(count)] + [[(start + k * n) * b, 'whoosh'] for k in range(1, count)]
    ev += [[(st[2] + k * P.WALK_LEN) * b, 'whoosh'] for k in range(1, len(P.WALK))]
    for _, a, e, old in P.mask_times(): ev += [[st[4] * b + a / 30, 'tick']] + ([[st[4] * b + a / 30 + 1.75 * b, 'whoosh']] if old else [])
    ev += [[st[8] * b + c / 30, 'whoosh'] for c in CUTS] + [[st[8] * b, 'ignite', 9.6]] + [[st[8] * b + CUTS[-1] / 30, 'hit']]
    total = at * b; en = [[0, .05], [1.2, .15], [st[1] * b, .5], [st[2] * b - .1, .6], [st[2] * b, .85], [st[3] * b - .1, .85], [st[3] * b, .5], [st[4] * b - .2, .62], [st[4] * b, .8], [st[5] * b, .65], [st[6] * b, .95], [st[7] * b, .95], [st[8] * b - .1, .6], [st[8] * b, 1.], [st[9] * b - .1, 1.], [st[9] * b + .3, .2], [total, .0]]
    (T / 'events.json').write_text(json.dumps(dict(events=ev, energy=en))); subprocess.run([sys.executable, str(Path(__file__).with_name('music.py')), str(out), str(total), str(T / 'events.json')], check=True)
PARTS = [(0, 20), (20, 40), (40, 58), (58, 76), (76, 92), (92, 104), (104, 112), (112, 120), (120, 142)]
def part(a, b): save(frames(a, b), T / f'raw_{a}_{b}.mp4', (b - a) * B); print(a, b, flush=True)
if __name__ == '__main__':
    # equipment_reel.py part A B ...     equipment_reel.py join OUT.mp4
    if sys.argv[1] == 'part':
        n = [int(x) for x in sys.argv[2:]]
        for a, b in zip(n[::2], n[1::2]): part(a, b)
        sys.exit()
    out = sys.argv[2]; total = sum(n for _, n in SECTIONS); assert PARTS[-1][1] == total; sound(T / 'reel.wav')
    (T / 'parts.txt').write_text(''.join(f"file 'raw_{a}_{b}.mp4'\n" for a, b in PARTS)); common = ['ffmpeg', '-y', '-loglevel', 'error', '-f', 'concat', '-safe', '0', '-i', str(T / 'parts.txt')]
    v = ['-c:v', 'libx264', '-preset', 'veryslow', '-b:v', str(int(19.4e6 * 8 / (total * .6) - 164000)), '-pix_fmt', 'yuv420p', '-passlogfile', str(T / 'pass')]
    subprocess.run(common + v + ['-pass', '1', '-an', '-f', 'null', 'NUL'], check=True)
    subprocess.run(common + ['-i', str(T / 'reel.wav')] + v + ['-pass', '2', '-c:a', 'aac', '-b:a', '160k', '-movflags', '+faststart', out], check=True); print(out, Path(out).stat().st_size / 1e6, 'MB')
