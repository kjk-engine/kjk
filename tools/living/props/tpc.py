"""Writes a picture as a TPC texture with DXT1 blocks and all its mip levels.

A picture is an array of rows from the bottom to the top, as the rows of a TPC
are stored, with three numbers from 0 to 1 for each texel."""
import struct

import numpy as np

HEADER = 128
DXT1 = 2


def halved(picture):
    """The next mip level: the mean of each 2 x 2 texels."""
    rows, columns = picture.shape[:2]
    if rows > 1:
        picture = (picture[0::2] + picture[1::2]) / 2
    if columns > 1:
        picture = (picture[:, 0::2] + picture[:, 1::2]) / 2
    return picture


def packed(colours):
    """Colours (n, 3) from 0 to 1 as 5:6:5 numbers, and what those stand for."""
    whole = np.round(np.clip(colours, 0, 1) * [31, 63, 31]).astype(np.uint32)
    return whole[:, 0] << 11 | whole[:, 1] << 5 | whole[:, 2], whole / [31, 63, 31]


def ends_along_axis(texels):
    """The two ends of the line through each block's 16 texels (n, 16, 3)."""
    middle = texels.mean(1, keepdims=True)
    off = texels - middle
    spread = np.einsum("nki,nkj->nij", off, off)
    axis = np.ones((len(texels), 3)) / 3 ** 0.5
    for _ in range(6):
        axis = np.einsum("nij,nj->ni", spread, axis) + 1e-9
        axis /= np.linalg.norm(axis, axis=1, keepdims=True)
    along = np.einsum("nki,ni->nk", off, axis)
    low, high = along.min(1, keepdims=True), along.max(1, keepdims=True)
    inset = (high - low) / 32
    return middle[:, 0] + axis * (high - inset), middle[:, 0] + axis * (low + inset)


STEPS = np.array([1, 0, 2 / 3, 1 / 3])


def nearest(texels, first, second):
    """Which of the four colours between two ends each texel takes."""
    four = first[:, None] * STEPS[None, :, None] + second[:, None] * (1 - STEPS)[None, :, None]
    gaps = ((texels[:, :, None] - four[:, None]) ** 2).sum(3)
    pick = gaps.argmin(2)
    return pick, np.take_along_axis(gaps, pick[:, :, None], 2)[:, :, 0].sum(1)


def better_ends(texels, pick):
    """The ends that fit the texels best for the steps they took."""
    share = STEPS[pick]
    aa, bb, ab = (share ** 2).sum(1), ((1 - share) ** 2).sum(1), (share * (1 - share)).sum(1)
    ax = np.einsum("nk,nki->ni", share, texels)
    bx = np.einsum("nk,nki->ni", 1 - share, texels)
    det = aa * bb - ab ** 2
    sound = np.abs(det) > 1e-6
    det = np.where(sound, det, 1)[:, None]
    return (ax * bb[:, None] - bx * ab[:, None]) / det, (bx * aa[:, None] - ax * ab[:, None]) / det, sound


def blocks_of(texels):
    """DXT1 blocks of `texels` (n, 16, 3), as bytes."""
    first, second = ends_along_axis(texels)
    a, first = packed(first)
    b, second = packed(second)
    pick, error = nearest(texels, first, second)
    for _ in range(2):
        better, other, sound = better_ends(texels, pick)
        a2, better = packed(better)
        b2, other = packed(other)
        pick2, error2 = nearest(texels, better, other)
        won = sound & (error2 < error)
        a, b = np.where(won, a2, a), np.where(won, b2, b)
        pick, error = np.where(won[:, None], pick2, pick), np.where(won, error2, error)
    # The first number must be the larger one, or the block has three colours.
    turned = a < b
    a, b = np.where(turned, b, a), np.where(turned, a, b)
    pick = np.where(turned[:, None], np.array([1, 0, 3, 2])[pick], pick)
    pick = np.where((a == b)[:, None], 0, pick)
    bits = (pick.astype(np.uint32) << (2 * np.arange(16, dtype=np.uint32))).sum(1).astype(np.uint32)
    return np.stack([a.astype(np.uint32) | b.astype(np.uint32) << 16, bits], 1).astype("<u4").tobytes()


def compressed(picture):
    rows, columns = picture.shape[:2]
    picture = np.pad(picture, ((0, -rows % 4), (0, -columns % 4), (0, 0)), mode="edge")
    rows, columns = picture.shape[:2]
    texels = picture.reshape(rows // 4, 4, columns // 4, 4, 3).transpose(0, 2, 1, 3, 4).reshape(-1, 16, 3)
    step = 1 << 15
    return b"".join(blocks_of(texels[at:at + step]) for at in range(0, len(texels), step))


def write(path, picture, txi="", settle=lambda level: level):
    """Writes `picture`. `settle` puts each smaller level right, such as the
    length of its normals."""
    picture = np.asarray(picture, dtype=np.float64)
    rows, columns = picture.shape[:2]
    levels = [compressed(picture)]
    while max(picture.shape[:2]) > 1:
        picture = settle(halved(picture))
        levels.append(compressed(picture))
    head = struct.pack("<IfHHBB", len(levels[0]), 0.0, columns, rows, DXT1, len(levels))
    with open(path, "wb") as out:
        out.write(head.ljust(HEADER, b"\0") + b"".join(levels) + txi.replace("\n", "\r\n").encode())
