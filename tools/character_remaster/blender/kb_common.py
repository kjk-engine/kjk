"""Shared setup for the Blender scripts of the character remaster.

Every script runs inside `blender --background --factory-startup`. Each one
calls `enable_kotorblender()` first. KotorBlender is not installed into the
user's Blender profile. The runner passes the folder that holds
`addons/io_scene_kotor` in the BLENDER_USER_SCRIPTS environment variable
(run_blender.py does this).
"""

from __future__ import annotations

import sys

import addon_utils
import bpy

ADDON = "io_scene_kotor"


def script_args() -> list[str]:
    """The arguments after `--` on Blender's command line."""
    argv = sys.argv
    return argv[argv.index("--") + 1 :] if "--" in argv else []


def enable_kotorblender() -> str:
    """Enable KotorBlender and return its version as text."""
    loaded_default, loaded_state = addon_utils.check(ADDON)
    if not loaded_state:
        module = addon_utils.enable(ADDON, default_set=True, persistent=True)
        if module is None:
            raise RuntimeError(
                "KotorBlender could not be enabled. BLENDER_USER_SCRIPTS must name the folder that holds addons/io_scene_kotor."
            )
    for module in addon_utils.modules():
        if module.__name__ == ADDON:
            info = getattr(module, "bl_info", {})
            return ".".join(str(v) for v in info.get("version", ()))
    return "unknown"


def empty_scene() -> None:
    """Start from an empty scene, with KotorBlender still enabled."""
    bpy.ops.wm.read_factory_settings(use_empty=True)
    enable_kotorblender()
