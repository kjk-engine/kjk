"""look.py OUT.jpg COLUMNS film.mp4@0.5 ...: one picture of each film, at a part of its length."""
import cv2, sys, numpy as np
from pathlib import Path
out, cols, *n = sys.argv[1:]; cols = int(cols); p = []; Path(out).unlink(missing_ok=True)
for x in n:
    x, _, at = x.partition('@'); c = cv2.VideoCapture(x); k = int(c.get(7)); c.set(1, int(float(at or .5) * max(k - 1, 0))); i = c.read()[1]
    if i is None: i = np.zeros((500, 500, 3), np.uint8)
    h, w = i.shape[:2]; m = min(w, int(h * (1.78 if cols < 5 else 1.0))); i = i[:, (w - m) // 2:(w + m) // 2]; b = np.zeros((480, int(480 * (1.78 if cols < 5 else 1.0)), 3), np.uint8); i = cv2.resize(i, (min(int(m * 480 / h), b.shape[1]), 480)); b[:, :i.shape[1]] = i; p.append(b)
while len(p) % cols: p.append(p[0] * 0)
cv2.imwrite(out, np.vstack([np.hstack(p[i:i + cols]) for i in range(0, len(p), cols)]))
