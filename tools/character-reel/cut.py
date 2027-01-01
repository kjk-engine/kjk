"""Joins the takes. Every section is a function that answers with one picture for each frame."""
import subprocess, sys
from functools import lru_cache
from pathlib import Path
import cv2, numpy as np
from PIL import Image, ImageDraw, ImageFont
from places import TAKES, WORK
W, H, FPS, B = 1920, 1080, 30, 18
T = WORK


class Take:
    """The pictures of one film. A picture after its end is the last one."""
    def __init__(self, path):
        c = cv2.VideoCapture(str(path)); self.p = []
        while (r := c.read())[0]: self.p.append(cv2.imencode('.jpg', r[1], [1, 97])[1])
        assert self.p, path
    def __getitem__(self, i): return cv2.imdecode(self.p[min(max(int(i), 0), len(self.p) - 1)], 1)


ease = lambda x: (lambda x: x * x * (3 - 2 * x))(min(max(x, 0.), 1.))


@lru_cache(None)
def ramp(w, h, lean):
    y, x = np.mgrid[0:h, 0:w].astype(np.float32); d = x + lean * (h - y); return (d - d.min()) / (d.max() - d.min())


def sweep(a, b, p, lean=.28, back=False, tint=(255, 205, 150)):
    """b comes over a behind a line of light. p goes from 0 to 1, and the colour is blue, green, red."""
    if p <= 0: return a
    if p >= 1: return b
    h, w = a.shape[:2]; r = ramp(w, h, lean); r = 1 - r if back else r; at = -.06 + 1.12 * p; d = (r - at) * w
    m = np.clip(.5 - d / 6, 0, 1)[..., None]; glow = np.exp(-np.abs(d) / 5) * 1.0 + np.exp(-np.abs(d) / 42) * .34 + np.where(d < 0, np.exp(d / 170), 0) * .10
    out = a * (1 - m) + b * m; g = (glow * np.sin(np.pi * min(max(p, .04), .96)) ** .5)[..., None] * np.array(tint, np.float32)
    return np.clip(out + g, 0, 255).astype(np.uint8)


@lru_cache(None)
def font(size, kind='bahnschrift'):
    return ImageFont.truetype(f'{kind}.ttf', size)


@lru_cache(300)
def words(text, size, gap, colour):
    """Text with wide gaps between the letters, as colour and cover."""
    f = font(size); xs, x = [], 0
    for ch in text: xs.append(x); x += f.getlength(ch) + gap
    im = Image.new('L', (int(x - gap) + 8, int(size * 1.5)), 0); d = ImageDraw.Draw(im)
    for ch, at in zip(text, xs): d.text((4 + at, size * .1), ch, fill=255, font=f)
    return np.asarray(im, np.float32) / 255


def write(img, text, x, y, size, alpha=1., gap=4, colour=(255, 255, 255), centre=False):
    if alpha <= .003: return img
    m = words(text, size, gap, colour); h, w = m.shape; x = int(x - w / 2 if centre else x); y = int(y); x0, y0, x1, y1 = max(x, 0), max(y, 0), min(x + w, img.shape[1]), min(y + h, img.shape[0])
    if x1 <= x0 or y1 <= y0: return img
    m = (m[y0 - y:y1 - y, x0 - x:x1 - x] * alpha)[..., None]; img = img.copy(); img[y0:y1, x0:x1] = (img[y0:y1, x0:x1] * (1 - m) + np.array(colour[::-1], np.float32) * m).astype(np.uint8); return img


@lru_cache(None)
def edge():
    y, x = np.mgrid[-1:1:H * 1j, -1:1:W * 1j].astype(np.float32); return (1 - .42 * np.clip((x * x * .75 + y * y * .6) - .35, 0, 1))[..., None]


def finish(img, light=1.16): return np.clip(255 * (np.clip(img * edge() * light, 0, 255) / 255) ** .93, 0, 255).astype(np.uint8)


@lru_cache(None)
def seam(n=260): return np.concatenate([np.zeros(W // 2 - n // 2), .5 - .5 * np.cos(np.linspace(0, np.pi, n)), np.ones(W - W // 2 - (n - n // 2))]).astype(np.float32)[None, :, None]


def beside(l, r):
    """Two takes of 1100 x 1080 pictures, with a soft seam in the middle of the dark ground."""
    w = l.shape[1]; a = np.zeros((H, W, 3), np.float32); b = a.copy(); a[:, :w] = l; a[:, w:] = l[:, -1:]; b[:, W - w:] = r; b[:, :W - w] = r[:, :1]
    return (a * (1 - seam()) + b * seam()).astype(np.uint8)


def label(img, name, p, seen):
    """The name of the kind, and the words ORIGINAL and REMADE, which change with the sweep."""
    img = write(img, name, 90, 930, 30, seen, 7, (150, 190, 235)); img = write(img, 'ORIGINAL', 90, 968, 50, seen * (1 - ease(p * 2)), 6, (214, 200, 180)); return write(img, 'REMADE', 90, 968, 50, seen * ease(p * 2 - 1), 6)


def save(frames, out, count):
    out = Path(out); out.parent.mkdir(parents=True, exist_ok=True)
    f = subprocess.Popen(['ffmpeg', '-y', '-loglevel', 'error', '-f', 'rawvideo', '-pix_fmt', 'bgr24', '-s', f'{W}x{H}', '-r', str(FPS), '-i', '-', '-c:v', 'libx264', '-preset', 'veryfast', '-crf', '10', '-pix_fmt', 'yuv420p', str(out)], stdin=subprocess.PIPE)
    n = 0
    for img in frames: f.stdin.write(img.tobytes()); n += 1
    f.stdin.close(); assert f.wait() == 0 and n == count, (n, count)
