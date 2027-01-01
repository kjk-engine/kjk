"""Finds the face that matches one or more pictures: `python likeness.py <points.npz> <out.npz> [--group 2] [--focal 1400]`.

`points.npz` comes from `find_landmarks.py` or `original_heads.py`. The result is the most likely symmetric face of the gender and group whose
points land on the picture's points. The expression and the camera are solved with it and are kept apart from the face.
"""
from __future__ import annotations

import argparse

import numpy as np

import common as c
from face_space import space


def turn(a: np.ndarray) -> np.ndarray:
    t = np.linalg.norm(a)
    if t < 1e-12:
        return np.eye(3)
    k = a / t
    m = np.array([[0, -k[2], k[1]], [k[2], 0, -k[0]], [-k[1], k[0], 0]])
    return np.eye(3) + np.sin(t) * m + (1 - np.cos(t)) * m @ m


class Likeness:
    """One face seen in one or more pictures. The cameras of several pictures must be known in relation to each other."""

    def __init__(self, points, weights, index, sizes, focal, turns=None, moves=None, gender="female", group=2, freedom=1.0) -> None:
        g, s = c.gnm(), space()
        head = g.weights[1:].sum(0)[index] > 0.95
        eye = (g.group("eye_interiors") | g.group("eye_exteriors"))[index]
        keep = head & ~eye
        n = len(points)
        self.i, self.p = index[keep], np.asarray(points)[:, keep].astype(np.float64)
        w = np.asarray(weights)[:, keep].astype(np.float64)
        self.w = w / np.median(w[w > 0])
        self.sizes, self.f = np.asarray(sizes, float).reshape(n, 2), float(focal)
        self.turns = np.broadcast_to(np.diag([1.0, -1.0, -1.0]), (n, 3, 3)) if turns is None else np.asarray(turns)
        self.moves = np.zeros((n, 3)) if moves is None else np.asarray(moves)
        self.scaled = turns is not None
        self.rest = g.template[self.i]
        flip = np.array([-1, 1, 1])
        # Left and right move together, so the face is always symmetric. Only the expression may be crooked.
        self.B = 0.5 * (g.identity[:, self.i] + g.identity[:, g.mirror[self.i]] * flip).astype(np.float64)
        self.E = g.expression[:, self.i].astype(np.float64)
        m = (s.label[:, 0] == (0 if gender == "female" else 1)) & (s.label[:, 1] == group)
        self.mean = s.z[m].mean(0)
        self.prior = s.prior / freedom
        self.z, self.e = self.mean.copy(), np.zeros(len(self.E))
        # The face's place in the shared space of all cameras.
        self.k, self.r, self.t = 1.0, np.eye(3), np.zeros(3)

    def points(self):
        return self.rest + np.tensordot(self.z, self.B, 1) + np.tensordot(self.e, self.E, 1)

    def view(self, n, v):
        q = (self.k * v @ self.r.T + self.t) @ self.turns[n].T + self.moves[n]
        return q[:, :2] / q[:, 2:] * self.f + self.sizes[n] / 2, q

    def start(self, centre=None):
        v = self.points()
        if self.scaled:
            self.t = np.asarray(centre) - self.r @ v.mean(0)
            return
        far = self.f * np.ptp(v[:, 1]) / np.ptp(self.p[0, :, 1])
        q = np.array([*((self.p[0].mean(0) - self.sizes[0] / 2) / self.f * far), far])
        self.t = self.turns[0].T @ q - v.mean(0)

    def solve(self, sigma=2.0, rounds=34, stiff=8.0, centre=None):
        """`sigma` is the picture points' error in pixels, `stiff` the strength that keeps the expression neutral."""
        self.start(centre)
        nz, ne, views = len(self.z), len(self.e), len(self.p)
        for step in range(rounds):
            free = step >= 10
            v = self.points()
            size = 7 + (nz + ne if free else 0)
            lhs, rhs = np.zeros((size, size)), np.zeros(size)
            for n in range(views):
                uv, q = self.view(n, v)
                res = self.p[n] - uv
                d = np.linalg.norm(res, axis=1)
                loose = 3 * sigma * (4 if not free else 1)
                w = self.w[n] / (1 + (d / loose) ** 2) / sigma**2
                proj = np.zeros((len(v), 2, 3))
                proj[:, 0, 0] = proj[:, 1, 1] = self.f / q[:, 2]
                proj[:, 0, 2], proj[:, 1, 2] = -self.f * q[:, 0] / q[:, 2] ** 2, -self.f * q[:, 1] / q[:, 2] ** 2
                pt = proj @ self.turns[n]
                x = self.k * v @ self.r.T
                skew = np.zeros((len(v), 3, 3))
                skew[:, 0, 1], skew[:, 0, 2], skew[:, 1, 2] = x[:, 2], -x[:, 1], x[:, 0]
                skew[:, 1, 0], skew[:, 2, 0], skew[:, 2, 1] = -x[:, 2], x[:, 1], -x[:, 0]
                cols = [pt @ skew, pt, np.einsum("nij,nj->ni", pt, x)[..., None]]
                if free:
                    pr = self.k * pt @ self.r
                    cols += [np.einsum("nij,knj->nik", pr, self.B), np.einsum("nij,knj->nik", pr, self.E)]
                a = np.concatenate(cols, 2).reshape(-1, size)
                ww = np.repeat(w, 2)
                lhs += (a.T * ww) @ a
                rhs += (a.T * ww) @ res.ravel()
            # With one picture the size and the distance cannot be told apart, so the size stays.
            lhs[range(7), range(7)] += np.array([1e-6] * 6 + [1e-6 if self.scaled else 1e15])
            if free:
                lhs[7 : 7 + nz, 7 : 7 + nz] += self.prior
                rhs[7 : 7 + nz] -= self.prior @ (self.z - self.mean)
                j = np.arange(7 + nz, size)
                lhs[j, j] += stiff
                rhs[j] -= stiff * self.e
            x = np.linalg.solve(lhs, rhs)
            self.r = turn(x[:3]) @ self.r
            self.t = self.t + x[3:6]
            self.k *= float(np.exp(x[6]))
            if free:
                self.z += x[7 : 7 + nz]
                self.e += x[7 + nz :]
        v = self.points()
        d = np.stack([np.linalg.norm(self.p[n] - self.view(n, v)[0], axis=1) for n in range(views)])
        dz = self.z - self.mean
        away = dz @ self.prior @ dz
        cost = float((self.w * np.minimum(d / sigma, 5) ** 2).sum() + away + stiff * self.e @ self.e)
        self.error = float(np.average(d, weights=self.w))
        return {"cost": cost, "error": self.error, "worst": float(np.percentile(d, 95)), "away": float(np.sqrt(away)), "face": float(np.linalg.norm(self.e)), "size": self.k}

    def save(self, out) -> None:
        """Writes the face, with the camera of the first picture for `turn`, `move` and `focal`."""
        r = self.k * self.turns[0] @ self.r
        np.savez(out, identity=self.z, expression=self.e, turn=r, move=self.turns[0] @ self.t + self.moves[0], focal=self.f, size=self.sizes[0], mean=self.mean, error=getattr(self, "error", np.nan))


def report(k: Likeness, count: int = 24) -> None:
    m0, m1 = space().measure(k.mean), space().measure(k.z)
    s = dict(zip(space().names, space().spread))
    for n in sorted(m0, key=lambda n: -abs(m1[n] - m0[n]) / s[n])[:count]:
        print(f"  {n:18s} {float(m1[n]):7.1f} (average {float(m0[n]):6.1f}, {float(m1[n] - m0[n]) / s[n]:+.1f} spreads)")


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("points")
    p.add_argument("out")
    p.add_argument("--gender", default="female")
    p.add_argument("--group", type=int, nargs="*", default=[2], help="0 Middle Eastern, 1 Asian, 2 white, 3 black. Of several, the best match wins.")
    p.add_argument("--focal", type=float, nargs="*", default=[900, 1200, 1600, 2200, 3200, 5000])
    p.add_argument("--sigma", type=float, default=2.0)
    p.add_argument("--stiff", type=float, default=8.0)
    p.add_argument("--freedom", type=float, default=1.0)
    a = p.parse_args()
    d = np.load(a.points)
    known = "turns" in d.files
    best = None
    for group in a.group:
        for f in [float(d["focal"])] if known else a.focal:
            cams = {"turns": d["turns"], "moves": d["moves"]} if known else {}
            k = Likeness(d["points"], d["weights"], d["index"], d["size"], f, gender=a.gender, group=group, freedom=a.freedom, **cams)
            r = k.solve(a.sigma, stiff=a.stiff, centre=d["centre"] if known else None)
            print(f"group {group}, lens {f:6.0f} px:", {n: round(x, 2) for n, x in r.items()}, flush=True)
            if best is None or r["cost"] < best[0]:
                best = (r["cost"], k)
    best[1].save(a.out)
    report(best[1])


if __name__ == "__main__":
    main()
