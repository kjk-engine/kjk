"""Finds the head model's points in pictures: `python find_landmarks.py <out.npz> <picture> [more pictures]`.

Uses the landmark model that comes with GNM (Apache 2.0). It runs on this computer. The result holds, for every picture,
729 places in pixels, their weights, and the head point that each of them belongs to.
"""
from __future__ import annotations

import ctypes
import os
import sys
from functools import lru_cache
from pathlib import Path

import numpy as np
from PIL import Image

import common as c


def graphics_library() -> bool:
    """Loads the shader compiler that the graphics route needs. It comes with the Windows SDK."""
    kits = sorted(Path("C:/Program Files (x86)/Windows Kits/10/bin").glob("10*/x64/dxcompiler.dll"))
    if not kits:
        return False
    os.add_dll_directory(str(kits[-1].parent))
    for name in ("dxil.dll", "dxcompiler.dll"):
        if (kits[-1].parent / name).is_file():
            ctypes.WinDLL(str(kits[-1].parent / name))
    return True


@lru_cache(maxsize=1)
def point_model():
    sys.path.insert(0, str(c.SOURCES / "gnm"))
    from gnm.prediction.models import catalog
    from gnm.prediction.predictors import landmarks
    from gnm.prediction.predictors.backends import tflite
    from gnm.shape import gnm_numpy

    def load(**options):
        return landmarks.LandmarkModel.from_remote(
            version=gnm_numpy.GNMMajorVersion.V4,
            variant=gnm_numpy.GNMVariant.HEAD,
            preset=catalog.LandmarkModelPreset.VIT_LARGE,
            backend_options=tflite.TFLiteOptions(**options),
        )

    # A picture takes 0.1 seconds on the graphics card and about 6 seconds on eight processor threads.
    if graphics_library():
        try:
            return load(accelerator="gpu")
        except RuntimeError as e:
            print("The graphics card cannot run the point model, so the processor does it.", str(e)[:200])
    return load(num_threads=8)


def head_points() -> np.ndarray:
    """The head point that belongs to each of the model's 729 places."""
    from gnm.prediction.fitter.processors import landmarks as dense

    return np.asarray(dense.DenseLandmarksProcessor(model=point_model(), refinement_steps=0).correspondences.indices)


def find(pictures: list, boxes: list | None = None) -> dict:
    """`boxes` are left, top, right and bottom of each head in pixels. Without them the head is searched for."""
    model = point_model()
    images = [np.asarray(Image.open(p).convert("RGB")) for p in pictures]
    from gnm.prediction.predictors.core import rectangle

    points, weights = [], []
    for k, image in enumerate(images):
        h, w = image.shape[:2]
        if boxes is None:
            roi, steps = model.find_initial_roi(image), 1
        else:
            b = np.asarray(boxes[k], np.float32)
            roi, steps = model.roi_from_box(rectangle.Rectangle(top_left=b[:2], size=b[2:] - b[:2])), 1
        r = model.predict_from_rois([image], [roi], refinement_steps=steps)
        points.append(np.asarray(r.image_coordinates)[0])
        s = np.asarray(r.image_sigmas)[0].mean(-1)
        weights.append(1 / np.maximum(s, 1e-3) ** 2)
        print(f"{k + 1} of {len(images)} pictures", flush=True)
    return {"points": np.stack(points), "weights": np.stack(weights), "index": head_points(), "size": np.array([i.shape[:2][::-1] for i in images], float)}


if __name__ == "__main__":
    np.savez(sys.argv[1], **find(sys.argv[2:]))
