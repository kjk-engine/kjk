"""Fits the weights of tight clothes to the skin under them.

Underwear that has weights of its own leaves the skin when a leg swings: it sinks into the hip in front and hangs down
between the legs. `fit` gives each point of the cloth the weights of the skin under it. The skin has up to four bones at
each point and cloth between two such points needs more, so `fit` poses the cloth in some hundred moments of real clips
and searches for the four bones that come nearest. Points beside each other share their bones, so a hem stays smooth.

Cloth and skin still differ by a few millimetres in a deep bend. `sink` moves the skin that nobody sees inward by as
much.

Everything here is in MHR's space (x left, y up, z ahead, metres) and in the pose of the mesh, as in `joint_skin.py`.
"""
from __future__ import annotations

from pathlib import Path

import numpy as np
from scipy import sparse
from scipy.sparse import csgraph
from scipy.spatial import cKDTree

import joint_skin

# Cloth that spans a cleft follows the skin on both sides of it: the skin counts by how far away it is, against this
# share of the distance of the nearest skin, or against the least distance (metres).
SPAN, LEAST = 0.6, 0.006
# How far the skin that belongs to a cloth point goes along the surface (metres).
AROUND = 0.045
# Cloth this near to the skin has the weights of the skin right under it, and cloth farther away than the second value has
# those of all the skin round it (metres).
CLOSE = 0.0032, 0.0062
# Weights that differ from the neighbours' by all of their share cost as much as this distance (metres). Cloth stays taut
# over a fold of the skin this way.
TAUT = 0.006
# How far the skin under the cloth moves inward: this share of its distance from the hem, less the first value, and no
# more than the last one (metres).
SINK = 0.001, 0.6, 0.010
# How much higher a strap lies on top of the shoulder on the side of the arm, between which heights that begins, and
# between which distances from the middle of the body (metres). A raised arm folds the skin beside the strap over its
# edge. On the side of the neck the skin does not fold, and a raised edge would show a gap there.
STRAP = 0.003, (1.36, 1.41), (0.080, 0.100)
# How deep the inner edge of a hem lies in the skin, and how much farther under the cloth than it was made (metres). The
# cloth is a shell without an inner side, so a gap under a hem would show the background.
TUCK = 0.003, 0.003


def pose(V: np.ndarray, W: np.ndarray, turn: np.ndarray, shift: np.ndarray) -> np.ndarray:
    """The points (moments, points, 3) that weights (points, bones) give."""
    out = np.zeros((len(turn), len(V), 3))
    for b in range(W.shape[1]):
        use = np.nonzero(W[:, b] > 0)[0]
        if len(use):
            out[:, use] += W[use, b][None, :, None] * (V[use] @ np.swapaxes(turn[:, b], 1, 2) + shift[:, b][:, None])
    return out


def nearest(P: np.ndarray, V: np.ndarray, F: np.ndarray, tries: int = 24, may: sparse.csr_matrix | None = None) -> tuple[np.ndarray, np.ndarray]:
    """The triangle that is nearest to each point, and where on it (barycentric). `may` says which corners each point may
    take (points, corners)."""
    _, near = cKDTree(V[F].mean(1)).query(P, k=min(tries, len(F)))
    best, tri, bary = np.full(len(P), np.inf), np.zeros(len(P), int), np.zeros((len(P), 3))
    for k in range(near.shape[1]):
        f = F[near[:, k]]
        a, ab, ac = V[f[:, 0]], V[f[:, 1]] - V[f[:, 0]], V[f[:, 2]] - V[f[:, 0]]
        ap = P - a
        d1, d2, bb, cc, bc = ((x * y).sum(1) for x, y in ((ab, ap), (ac, ap), (ab, ab), (ac, ac), (ab, ac)))
        size = np.maximum(bb * cc - bc * bc, 1e-18)
        v, w = (cc * d1 - bc * d2) / size, (bb * d2 - bc * d1) / size
        B = np.clip(np.stack([1 - v - w, v, w], 1), 0.0, None)
        B /= B.sum(1, keepdims=True)
        far = np.linalg.norm(P - (V[f] * B[:, :, None]).sum(1), axis=1)
        if may is not None:
            far[~np.asarray(may[np.arange(len(P)), f[:, 0]]).ravel().astype(bool)] += 1.0
        nearer = far < best
        best[nearer], tri[nearer], bary[nearer] = far[nearer], near[nearer, k], B[nearer]
    return tri, bary


def around(V: np.ndarray, F: np.ndarray, normal: np.ndarray, under: tuple[np.ndarray, np.ndarray, np.ndarray]) -> sparse.csr_matrix:
    """Which skin points belong to each cloth point (cloth points, skin points).

    `under` is the place on the skin that the cloth was made over: two points, and how far it is from the first to the
    second. Only skin near to it along the surface counts. Between the legs the nearest skin in space can be the other thigh.
    """
    a, b, t = under
    e = np.unique(np.sort(np.concatenate([F[:, [0, 1]], F[:, [1, 2]], F[:, [2, 0]]]), 1), axis=0)
    long = np.linalg.norm(V[e[:, 0]] - V[e[:, 1]], axis=1) + 1e-7
    graph = sparse.csr_matrix((long, (e[:, 0], e[:, 1])), shape=(len(V),) * 2)
    from_, place = np.unique(np.where(t < 0.5, a, b), return_inverse=True)
    rows = []
    for part in np.array_split(from_, max(len(from_) // 400, 1)):
        far = csgraph.dijkstra(graph, directed=False, indices=part, limit=AROUND)
        rows.append(sparse.csr_matrix(np.isfinite(far) & (normal[part] @ normal.T > 0.0)))
    return sparse.vstack(rows).tocsr()[place.ravel()]


def normals(X: np.ndarray, F: np.ndarray) -> np.ndarray:
    """The smooth normals of posed points (moments, points, 3)."""
    N = np.zeros_like(X)
    face = np.cross(X[:, F[:, 1]] - X[:, F[:, 0]], X[:, F[:, 2]] - X[:, F[:, 0]])
    for k in range(len(X)):
        for c in range(3):
            np.add.at(N[k], F[:, c], face[k])
    return N / np.maximum(np.linalg.norm(N, axis=2, keepdims=True), 1e-12)


def solve(
    P: np.ndarray, want: np.ndarray, start: np.ndarray, most: np.ndarray, near: sparse.spmatrix, turn: np.ndarray, shift: np.ndarray,
) -> np.ndarray:
    """The weights that take each point to `want` (moments, points, 3). `most` says how much each bone may count at each
    point, and more than nothing only for the four that count most. `near` is the mean over the neighbours."""
    slot = np.argsort(-most, axis=1, kind="stable")[:, :4]
    most = np.take_along_axis(most, slot, 1)
    flat = np.stack([
        np.swapaxes(np.einsum("kpij,pj->kpi", turn[:, slot[:, i]], P) + shift[:, slot[:, i]] - want, 0, 1) for i in range(4)
    ], 1).reshape(len(P), 4, -1) / np.sqrt(len(turn))
    tie = TAUT**2
    H = flat @ np.swapaxes(flat, 1, 2) + tie * np.eye(4)
    step = 1.0 / np.linalg.eigvalsh(H)[:, -1:]

    def spread(x: np.ndarray) -> np.ndarray:
        out = np.zeros_like(start)
        np.put_along_axis(out, slot, x, 1)
        return out

    x = joint_skin.capped(np.take_along_axis(start, slot, 1), most)
    for _ in range(5):
        W = spread(x)
        toward = np.take_along_axis(0.5 * W + 0.5 * (near @ W), slot, 1)
        y, t = x.copy(), 1.0
        for _ in range(150):
            new = joint_skin.capped(y - step * (np.einsum("nij,nj->ni", H, y) - tie * toward), most)
            t2 = (1 + np.sqrt(1 + 4 * t * t)) / 2
            y = new + (t - 1) / t2 * (new - x)
            x, t = new, t2
    return spread(x)


class Poser:
    """The skin transforms of `bones` in any moments of the clips."""

    def __init__(self, bones: list[str], places: dict, poses: list[Path]):
        self.names, self.turn, self.shift, self.rest = joint_skin.load_poses(poses)
        self.index = {n: i for i, n in enumerate(self.names)}
        self.bones, self.places = bones, places

    def __len__(self) -> int:
        return len(self.turn)

    def choose(self, spread: int, usual: int) -> np.ndarray:
        def under(a, b):
            return joint_skin.matrix_quat(np.swapaxes(self.turn[:, self.index[a]], 1, 2) @ self.turn[:, self.index[b]])

        pairs = [(a, s + b) for s in "lr" for a, b in (("torsoupr_g", "collar_g"), (s + "collar_g", "bicepl_g"), ("pelvis_g", "thigh_g"), (s + "thigh_g", "shin_g"))]
        pairs += [("torso_g", "pelvis_g"), ("torsoupr_g", "torso_g")]
        return joint_skin.choose(np.concatenate([under(a, b) for a, b in pairs], 1), spread, usual, seed=11)

    def at(self, pick) -> tuple[np.ndarray, np.ndarray]:
        rig = joint_skin.Rig(self.places, {n: self.turn[pick, i] for n, i in self.index.items()},
                             {n: self.shift[pick, i] for n, i in self.index.items()}, {n: self.rest[i] for n, i in self.index.items()})

        def carrier(bone: str) -> str:
            bone = bone[0] + "foot_g" if bone.endswith("foott_g") else bone
            return bone if bone in rig.turn else "torsoupr_g"

        return np.stack([rig.turn[carrier(b)] for b in self.bones], 1), np.stack([rig.shift[carrier(b)] for b in self.bones], 1)


def between(X: np.ndarray, tri: np.ndarray, bary: np.ndarray, F: np.ndarray) -> np.ndarray:
    """The places on triangles (`nearest`) of points in one moment or in many."""
    return (X[..., F[tri], :] * bary[:, :, None]).sum(-2)


def unit(X: np.ndarray) -> np.ndarray:
    return X / np.maximum(np.linalg.norm(X, axis=-1, keepdims=True), 1e-9)


class Layers:
    """Which skin lies under each cloth point, and which cloth over each skin point that can be seen."""

    def __init__(self, V, faces, W, cloth, cloth_faces, drawn, under):
        self.V, self.faces, self.W, self.cloth, self.cloth_faces = V, faces, W, cloth, cloth_faces
        self.normal = normals(V[None], faces)[0]
        self.may = around(V, faces, self.normal, under)
        self.tri, self.bary = nearest(cloth, V, faces, 60, self.may)
        up = unit(between(self.normal, self.tri, self.bary, faces))
        self.height = ((cloth - between(V, self.tri, self.bary, faces)) * up).sum(1)
        self.outer = normals(cloth[None], cloth_faces)[0]
        # Points on each other are one here, or the cloth would tear at the seams of its texture.
        _, self.one, self.same = np.unique(np.round(cloth * 20000).astype(int), axis=0, return_index=True, return_inverse=True)
        self.same = self.same.ravel()
        a, b = (self.same[cloth_faces[:, k]].ravel() for k in ([0, 1, 2], [1, 2, 0]))
        a, b = np.concatenate([a, b]), np.concatenate([b, a])
        beside = sparse.csr_matrix((np.ones(len(a)), (a, b)), shape=(len(self.one),) * 2)
        beside.data[:] = 1.0
        self.beside = sparse.diags(1.0 / np.maximum(np.asarray(beside.sum(1)).ravel(), 1)) @ beside
        c_tri, c_bary = nearest(V[drawn], cloth, cloth_faces)
        over = between(cloth, c_tri, c_bary, cloth_faces) - V[drawn]
        far = np.linalg.norm(over, axis=1)
        covered = (far < 0.02) & ((over * between(self.outer, c_tri, c_bary, cloth_faces)).sum(1) > 0.6 * far)
        covered &= (over * self.normal[drawn]).sum(1) > 0.6 * far
        self.seen, self.c_tri, self.c_bary = np.nonzero(drawn)[0][covered], c_tri[covered], c_bary[covered]

    def faults(self, x: np.ndarray, poser: Poser, step: int = 300) -> tuple[np.ndarray, np.ndarray]:
        """How far cloth hangs off the skin and how far seen skin comes out, for every moment and its worst point."""
        hangs, comes = [], []
        near = self.faces[self.tri, self.bary.argmax(1)]
        rest = ((self.cloth - self.V[near]) * self.normal[near]).sum(1)
        for first in range(0, len(poser), step):
            turns, shifts = poser.at(np.arange(first, min(len(poser), first + step)))
            now, still = pose(self.cloth, x, turns, shifts), np.zeros_like(shifts)
            up = unit(pose(self.normal[near], self.W[near], turns, still))
            off = ((now - pose(self.V[near], self.W[near], turns, shifts)) * up).sum(2) - rest
            out = unit(between(pose(self.outer, x, turns, still), self.c_tri, self.c_bary, self.cloth_faces))
            skin = pose(self.V[self.seen], self.W[self.seen], turns, shifts)
            bare = ((skin - between(now, self.c_tri, self.c_bary, self.cloth_faces)) * out).sum(2)
            hangs.append(np.stack([off.max(1), off.argmax(1)], 1))
            comes.append(np.stack([bare.max(1), bare.argmax(1)], 1))
        return np.concatenate(hangs), np.concatenate(comes)


def fit(
    V: np.ndarray, faces: np.ndarray, W: np.ndarray, cloth: np.ndarray, cloth_faces: np.ndarray, drawn: np.ndarray,
    under: tuple[np.ndarray, np.ndarray, np.ndarray], bones: list[str], glb_bones: list[str], joints: np.ndarray, poses: list[Path],
    spread: int = 160, usual: int = 140, tell=print,
) -> np.ndarray:
    """The weights (cloth points, bones). `W` are the skin's, `drawn` says which skin points can be seen, and `under` is
    the skin that each cloth point was made over (`around`)."""
    poser = Poser(bones, joint_skin.places(glb_bones, joints), poses)
    layers = Layers(V, faces, W, cloth, cloth_faces, drawn, under)
    one, near = layers.one, layers.beside
    want = weights_under(layers)
    smooth = want
    for _ in range(3):
        smooth = 0.5 * smooth + 0.5 * (near @ smooth)
    most = joint_skin.shared(want, near, 3, 4.0)
    turns, shifts = poser.at(poser.choose(spread, usual))
    x = solve(cloth[one], pose(cloth[one], want, turns, shifts), smooth, most, near, turns, shifts)
    # The inner edge of a hem goes with the skin that it lies in, wherever the cloth goes.
    tri, bary = nearest(cloth[one], V, faces, 60)
    held = np.einsum("nk,nkb->nb", bary, W[faces[tri]])
    held[held < -np.sort(-held, axis=1)[:, 3:4]] = 0.0
    edge = inner_edge(cloth, cloth_faces)[one]
    x[edge] = (held / held.sum(1, keepdims=True))[edge]
    x = x[layers.same]
    hangs, comes = (f[:, 0] for f in layers.faults(x, poser))
    tell(f"  {len(poser)} moments: cloth hangs over 15 mm in {(hangs > 0.015).sum()} (worst {hangs.max() * 1000:.1f} mm), "
         f"skin is out over 2 mm in {(comes > 0.002).sum()} (worst {comes.max() * 1000:.1f} mm) before it is sunk")
    return x


def weights_under(layers: Layers) -> np.ndarray:
    """The skin's weights for each separate cloth point (`Layers.one`)."""
    far, close = cKDTree(layers.V).query(layers.cloth, k=60)
    far[~np.asarray(layers.may[np.arange(len(far))[:, None], close].todense()).astype(bool)] = 1.0
    share = np.exp(-(far / np.maximum(SPAN * far.min(1, keepdims=True), LEAST)) ** 2)
    share /= share.sum(1, keepdims=True)
    round_ = np.einsum("nk,nkb->nb", share, layers.W[close])
    right = np.einsum("nk,nkb->nb", layers.bary, layers.W[layers.faces[layers.tri]])
    part = np.clip((np.abs(layers.height) - CLOSE[0]) / (CLOSE[1] - CLOSE[0]), 0.0, 1.0)
    part = (part * part * (3.0 - 2.0 * part))[layers.one, None]
    for _ in range(3):
        part = 0.5 * part + 0.5 * (layers.beside @ part)
    return (1.0 - part) * right[layers.one] + part * round_[layers.one]


def raise_strap(cloth: np.ndarray, V: np.ndarray, faces: np.ndarray) -> np.ndarray:
    """The bra with its straps a little higher beside the arm where they go over the shoulders."""

    def begins(at: np.ndarray, span: tuple[float, float]) -> np.ndarray:
        part = np.clip((at - span[0]) / (span[1] - span[0]), 0.0, 1.0)
        return part * part * (3.0 - 2.0 * part)

    tri, bary = nearest(cloth, V, faces, 60)
    up = unit(between(normals(V[None], faces)[0], tri, bary, faces))
    return cloth + (STRAP[0] * begins(cloth[:, 1], STRAP[1]) * begins(np.abs(cloth[:, 0]), STRAP[2]))[:, None] * up


def inner_edge(cloth: np.ndarray, cloth_faces: np.ndarray) -> np.ndarray:
    """Which cloth points lie on the inner edge of a rolled hem: the open edges of the cloth."""
    _, same = np.unique(np.round(cloth * 20000).astype(int), axis=0, return_inverse=True)
    f = same.ravel()[cloth_faces]
    sides, count = np.unique(np.sort(np.concatenate([f[:, [0, 1]], f[:, [1, 2]], f[:, [2, 0]]]), 1), axis=0, return_counts=True)
    return np.isin(same.ravel(), sides[(count == 1) & (sides[:, 0] != sides[:, 1])])


def tuck(
    V: np.ndarray, faces: np.ndarray, cloth: np.ndarray, made: np.ndarray, cloth_faces: np.ndarray,
    under: tuple[np.ndarray, np.ndarray, np.ndarray],
) -> np.ndarray:
    """The cloth with the inner edges of its hems in the skin.

    `made` is the cloth as it was made, before any strap was raised. Its inner edges lie on the skin in a smooth line.
    """
    layers = Layers(V, faces, np.zeros((len(V), 1)), made, cloth_faces, np.ones(len(V), bool), under)
    P, edge, near = made[layers.one], inner_edge(made, cloth_faces)[layers.one], layers.beside
    tri, bary = nearest(P, V, faces, 60)
    up = unit(between(layers.normal, tri, bary, faces))
    # The cloth begins two rows of points behind the edge. The row between them is the hem's outer edge.
    behind = sparse.diags((~edge & (near @ edge.astype(float) == 0)).astype(float))
    reach = near @ near @ near @ behind
    inward = reach @ P / np.maximum(np.asarray(reach.sum(1)), 1e-9) - P
    along = sparse.diags(edge.astype(float)) @ near @ sparse.diags(edge.astype(float))
    for _ in range(5):
        inward = unit(inward - (inward * up).sum(1, keepdims=True) * up)
        inward = inward + along @ inward
    inward = unit(inward - (inward * up).sum(1, keepdims=True) * up)
    place = (between(V, tri, bary, faces) + TUCK[1] * inward - TUCK[0] * up)[layers.same]
    return np.where(inner_edge(made, cloth_faces)[:, None], place, cloth)


def sink(
    V: np.ndarray, faces: np.ndarray, cloth: np.ndarray, cloth_faces: np.ndarray, drawn: np.ndarray,
    under: tuple[np.ndarray, np.ndarray, np.ndarray],
) -> np.ndarray:
    """How far each point of the skin moves inward under the cloth (metres). Skin at a hem and beside it stays."""
    layers = Layers(V, faces, np.zeros((len(V), 1)), cloth, cloth_faces, drawn, under)
    face = np.cross(cloth[cloth_faces[:, 1]] - cloth[cloth_faces[:, 0]], cloth[cloth_faces[:, 2]] - cloth[cloth_faces[:, 0]])
    skin = unit(between(layers.normal, layers.tri, layers.bary, faces))
    outer = layers.same[cloth_faces[(unit(face) * unit(skin[cloth_faces].mean(1))).sum(1) > 0.6]]
    edges, count = np.unique(np.sort(np.concatenate([outer[:, [0, 1]], outer[:, [1, 2]], outer[:, [2, 0]]]), 1), axis=0, return_counts=True)
    a, b = (cloth[layers.one][edges[count == 1, k]] for k in (0, 1))
    hem = np.concatenate([a + (b - a) * part for part in (0.0, 0.25, 0.5, 0.75)])
    far, _ = cKDTree(hem).query(between(cloth, layers.c_tri, layers.c_bary, cloth_faces))
    out = np.zeros(len(V))
    out[layers.seen] = np.clip((far - SINK[0]) * SINK[1], 0.0, SINK[2])
    return out
