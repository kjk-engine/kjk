#!/usr/bin/env python3
"""End-to-end Phase 3 real-MHR CLI proof + headless `kjk-studio` visual verification suite.

Produces 4 stitched proof PNGs in `/content/phase3_proof/shots/`:
  1. `p3_01_five_bodies_robe.png`   — 5-panel `slim | athletic | broad | stocky | heavy` wearing conformed Jedi Robe
  2. `p3_02_five_bodies_armor.png`  — 5-panel `slim | athletic | broad | stocky | heavy` wearing conformed Republic Armor
  3. `p3_03_heads_palette_strip.png` — 4 distinct `kjk char gen` heads sharing crowd skin palette + `under_hood` & `hidden` hair modes
  4. `p3_04_studio_builder_export.png` — live `KJK_EDITOR_LINK` `char controls` -> `char preset` -> `char set` -> `char equip` -> `char export`
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import time
import urllib.request
import zipfile

import numpy as np
from PIL import Image, ImageDraw


KJK_BIN = "/content/kjk/target/release/kjk"
STUDIO_BIN = "/content/kjk/target/release/kjk-studio"
GAME_DIR = "/content/games/steamapps/common/swkotor"
MHR_DIR = "/content/mhr_audit"
PROOF_DIR = "/content/phase3_proof"
SHOTS_DIR = os.path.join(PROOF_DIR, "shots")
PRESETS = ["slim", "athletic", "broad", "stocky", "heavy"]


def run_cmd(cmd: list[str], env_extra: dict[str, str] | None = None, check: bool = True) -> subprocess.CompletedProcess:
    env = os.environ.copy()
    env["KJK_K1_DIR"] = GAME_DIR
    if env_extra:
        env.update(env_extra)
    print(f"[cmd] {' '.join(cmd)}", flush=True)
    res = subprocess.run(cmd, env=env, capture_output=True, text=True)
    if check and res.returncode != 0:
        raise RuntimeError(f"command failed ({res.returncode}): {' '.join(cmd)}\nSTDOUT:\n{res.stdout}\nSTDERR:\n{res.stderr}")
    return res


def ensure_mhr_v122():
    lod1 = os.path.join(MHR_DIR, "lod1.npz")
    rig = os.path.join(MHR_DIR, "rig.npz")
    if os.path.exists(lod1) and os.path.exists(rig):
        print(f"[mhr] Found cached MHR v1.2.2 in {MHR_DIR}", flush=True)
    else:
        os.makedirs(MHR_DIR, exist_ok=True)
        pt_path = os.path.join(MHR_DIR, "mhr_model.pt")
        if not os.path.exists(pt_path):
            zpath = os.path.join(MHR_DIR, "assets.zip")
            if not os.path.exists(zpath):
                url = "https://github.com/facebookresearch/MHR/releases/download/v1.2.2/assets.zip"
                print(f"[mhr] Downloading MHR v1.2.2 from {url}...", flush=True)
                urllib.request.urlretrieve(url, zpath)
            with zipfile.ZipFile(zpath, "r") as zf:
                for member in zf.namelist():
                    base = os.path.basename(member)
                    if base in ("mhr_model.pt", "LICENSE.txt"):
                        with zf.open(member) as src, open(os.path.join(MHR_DIR, base), "wb") as dst:
                            shutil.copyfileobj(src, dst)

        print(f"[mhr] Exporting pickle-free lod1.npz + rig.npz from {pt_path}...", flush=True)
        import torch

        m = torch.jit.load(pt_path, map_location="cpu")
        ct = m.character_torch
        base_shape = ct.blend_shape.base_shape.cpu().numpy().astype(np.float32)
        faces = ct.mesh.faces.cpu().numpy().astype(np.int32)
        texcoords = ct.mesh.texcoords.cpu().numpy().astype(np.float32)
        texcoord_faces = ct.mesh.texcoord_faces.cpu().numpy().astype(np.int32)
        sv_id = ct.blend_shape.shape_vectors.cpu().numpy().astype(np.float32)
        sv_ex = m.face_expressions_model.shape_vectors.cpu().numpy().astype(np.float32)
        shape_vectors = np.concatenate([sv_id, sv_ex], axis=0).astype(np.float32)

        n_verts = base_shape.shape[0]
        skin_indices = np.zeros((n_verts, 8), dtype=np.int32)
        skin_weights = np.zeros((n_verts, 8), dtype=np.float32)
        v_flat = ct.linear_blend_skinning.vert_indices_flattened.cpu().numpy()
        j_flat = ct.linear_blend_skinning.skin_indices_flattened.cpu().numpy()
        w_flat = ct.linear_blend_skinning.skin_weights_flattened.cpu().numpy()
        counts = np.zeros(n_verts, dtype=np.int32)
        for vi, ji, wi in zip(v_flat, j_flat, w_flat):
            c = counts[vi]
            if c < 8:
                skin_indices[vi, c] = int(ji)
                skin_weights[vi, c] = float(wi)
                counts[vi] = c + 1

        np.savez(
            lod1,
            base_shape=base_shape,
            faces=faces,
            texcoords=texcoords,
            texcoord_faces=texcoord_faces,
            shape_vectors=shape_vectors,
            skin_indices=skin_indices,
            skin_weights=skin_weights,
        )

        sk = ct.skeleton
        jnames = np.array([str(x) for x in sk.joint_names], dtype="<U64")
        jparents = sk.joint_parents.cpu().numpy().astype(np.int32)
        joffsets = sk.joint_translation_offsets.cpu().numpy().astype(np.float32)
        jprerots = sk.joint_prerotations.cpu().numpy().astype(np.float32)
        np.savez(
            rig,
            joint_names=jnames,
            joint_parents=jparents,
            joint_offsets=joffsets,
            joint_prerotations=jprerots,
        )

    # M7: Inspect and log exact dtypes & shapes of real MHR v1.2.2 arrays with allow_pickle=False!
    for fname in ("lod1.npz", "rig.npz"):
        fpath = os.path.join(MHR_DIR, fname)
        data = np.load(fpath, allow_pickle=False)
        print(f"[mhr:audit] {fname} (allow_pickle=False):", flush=True)
        for k in data.files:
            arr = data[k]
            print(f"    {k}: shape={arr.shape}, dtype={arr.dtype}", flush=True)


def run_studio_session(
    link_name: str,
    commands: list[str],
    mod_dir: str | None = None,
    stage: str = "neutral",
    appearance: int = 4,
    size: str = "1024x1024",
    env_extra: dict[str, str] | None = None,
) -> tuple[str, dict]:
    kjk_home = f"/tmp/kjk_p3_home_{link_name}"
    shutil.rmtree(kjk_home, ignore_errors=True)
    link_dir = os.path.join(kjk_home, "studio", f"editor-link-{link_name}")
    os.makedirs(link_dir, exist_ok=True)

    env = os.environ.copy()
    env["KJK_HOME"] = kjk_home
    env["KJK_K1_DIR"] = GAME_DIR
    env["KJK_EDITOR_LINK"] = link_name
    env["RUST_LOG"] = "warn"
    env["LD_LIBRARY_PATH"] = "/content/kjk/target/release:" + env.get("LD_LIBRARY_PATH", "")
    if env_extra:
        env.update(env_extra)

    cmd = [
        STUDIO_BIN,
        "character",
        "k1",
        "--headless",
        "--size",
        size,
        "--appearance",
        str(appearance),
        "--stage",
        stage,
    ]
    if mod_dir:
        cmd += ["--mod", mod_dir]

    print(f"[studio:{link_name}] launching: {' '.join(cmd)}", flush=True)
    proc = subprocess.Popen(cmd, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)

    inbox = os.path.join(link_dir, "inbox.txt")
    live_json = os.path.join(link_dir, "live.json")

    def read_live() -> dict | None:
        if not os.path.exists(live_json):
            return None
        try:
            with open(live_json, "r", encoding="utf-8") as f:
                return json.load(f)
        except Exception:
            return None

    t0 = time.time()
    live = None
    while time.time() < t0 + 90.0:
        live = read_live()
        if live is not None:
            break
        if proc.poll() is not None:
            out = proc.stdout.read() if proc.stdout else ""
            raise RuntimeError(f"studio {link_name} exited during startup:\n{out}")
        time.sleep(0.25)
    if live is None:
        proc.kill()
        raise TimeoutError(f"studio {link_name} never wrote live.json")

    def send_and_wait(line: str, wait_s: float = 90.0) -> tuple[str, dict]:
        cur = read_live() or {}
        prev_ans = int(cur.get("answered", 0))
        with open(inbox, "a", encoding="utf-8") as f:
            f.write(line + "\n")
        deadline = time.time() + wait_s
        while time.time() < deadline:
            st = read_live()
            if st is not None and int(st.get("answered", 0)) > prev_ans:
                ans_list = st.get("answers") or []
                ans = ans_list[-1].get("answer", "") if ans_list else ""
                return ans, st
            if proc.poll() is not None:
                out = proc.stdout.read() if proc.stdout else ""
                raise RuntimeError(f"studio {link_name} exited on {line!r}:\n{out}")
            time.sleep(0.15)
        raise TimeoutError(f"timeout waiting for answer to {line!r}")

    def wait_shot(fname: str, wait_s: float = 90.0):
        fpath = os.path.join(link_dir, fname)
        deadline = time.time() + wait_s
        while time.time() < deadline:
            if os.path.exists(fpath) and os.path.getsize(fpath) > 512:
                time.sleep(0.25)
                return
            if proc.poll() is not None:
                raise RuntimeError(f"studio {link_name} exited waiting for {fname}")
            time.sleep(0.20)
        raise TimeoutError(f"timeout waiting for screenshot {fname}")

    last_live = live
    try:
        for line in commands:
            ans, last_live = send_and_wait(line)
            print(f"[studio:{link_name}] > {line}  ==>  {ans}", flush=True)
            parts = line.split()
            if parts and parts[0] == "shot":
                png = next((w for w in parts[1:] if w.endswith(".png")), "view.png")
                wait_shot(png)
            elif parts and parts[0] in ("character", "stage", "lod") or (len(parts) >= 2 and parts[0] == "char" and parts[1] == "export"):
                time.sleep(0.75)
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=8)
        except subprocess.TimeoutExpired:
            proc.kill()
    return link_dir, last_live


def stitch_strip(panel_specs: list[tuple[str, str]], out_path: str, panel_size: tuple[int, int]):
    pw, ph = panel_size
    n = len(panel_specs)
    banner_h = 34
    canvas = Image.new("RGB", (pw * n, ph + banner_h), (24, 24, 28))
    draw = ImageDraw.Draw(canvas)
    for i, (img_path, label) in enumerate(panel_specs):
        im = Image.open(img_path).convert("RGB").resize((pw, ph), Image.Resampling.LANCZOS)
        canvas.paste(im, (i * pw, banner_h))
        draw.rectangle([i * pw, 0, (i + 1) * pw - 1, banner_h - 1], fill=(32, 34, 40))
        draw.text((i * pw + 12, 10), label, fill=(235, 238, 245))
    canvas.save(out_path)
    print(f"[strip] wrote {out_path} ({canvas.size[0]}x{canvas.size[1]})", flush=True)


def main():
    os.makedirs(SHOTS_DIR, exist_ok=True)
    ensure_mhr_v122()

    # 1. Pack real MHR v1.2.2 -> .mhrpack
    mhrpack_path = os.path.join(PROOF_DIR, "mhr_v122_lod1.mhrpack")
    pack_res = run_cmd([KJK_BIN, "char", "pack-mhr", "--mhr-dir", MHR_DIR, "--out", mhrpack_path, "--json"])
    print(pack_res.stdout.strip(), flush=True)

    # 2. Extract retail reference models `p_bastilah` & `p_bastilaba`
    refs_dir = os.path.join(PROOF_DIR, "refs")
    os.makedirs(refs_dir, exist_ok=True)
    for resref in ("p_bastilah.mdl", "p_bastilah.mdx", "p_bastilaba.mdl", "p_bastilaba.mdx"):
        run_cmd([KJK_BIN, "extract", "k1", resref, "--out", refs_dir])
    ref_head = os.path.join(refs_dir, "p_bastilah.mdl")
    ref_body = os.path.join(refs_dir, "p_bastilaba.mdl")
    lic_path = os.path.join(MHR_DIR, "LICENSE.txt")

    # 3. Generate all 5 heads + 5 Jedi Robes + 5 Republic Armors into one unified Phase 3 mod dir!
    mod_p3 = os.path.join(PROOF_DIR, "mod_phase3_all")
    shutil.rmtree(mod_p3, ignore_errors=True)
    os.makedirs(mod_p3, exist_ok=True)

    metrics = {"heads": [], "robes": [], "armors": []}
    for i, preset in enumerate(PRESETS):
        head_name = f"p3h_{i:02d}"
        h_cmd = [
            KJK_BIN, "char", "gen",
            "--preset", preset,
            "--name", head_name,
            "--mhr", mhrpack_path,
            "--reference", ref_head,
            "--out", mod_p3,
            "--json",
        ]
        if os.path.exists(lic_path):
            h_cmd += ["--mhr-license", lic_path]
        h_sum = json.loads(run_cmd(h_cmd).stdout)
        metrics["heads"].append({"preset": preset, **h_sum})

        # Also validate with standalone `kjk mdl check replacement`
        run_cmd([KJK_BIN, "mdl", "check", "replacement", h_sum["mdl_path"], "--reference", ref_head, "--json"])

        robe_name = f"pfbj_p{i:02d}"
        r_sum = json.loads(
            run_cmd([
                KJK_BIN, "equip", "bind",
                "--starter", "robe",
                "--preset", preset,
                "--name", robe_name,
                "--mhr", mhrpack_path,
                "--reference", ref_body,
                "--out", mod_p3,
                "--json",
            ]).stdout
        )
        metrics["robes"].append({"preset": preset, **r_sum})
        run_cmd([KJK_BIN, "mdl", "check", "replacement", r_sum["mdl_path"], "--reference", ref_body, "--json"])

        armr_name = f"pfbm_p{i:02d}"
        a_sum = json.loads(
            run_cmd([
                KJK_BIN, "equip", "bind",
                "--starter", "armor",
                "--preset", preset,
                "--name", armr_name,
                "--mhr", mhrpack_path,
                "--reference", ref_body,
                "--out", mod_p3,
                "--json",
            ]).stdout
        )
        metrics["armors"].append({"preset": preset, **a_sum})
        run_cmd([KJK_BIN, "mdl", "check", "replacement", a_sum["mdl_path"], "--reference", ref_body, "--json"])

    # Also generate 2 extra heads proving `under_hood` and `hidden` hair modes on shared palette
    for tag, hmode, sw in [("uhood", "under_hood", "warm_tan"), ("hidn", "hidden", "chestnut")]:
        rec_path = os.path.join(PROOF_DIR, f"rec_{tag}.char.toml")
        with open(rec_path, "w", encoding="utf-8") as f:
            f.write(
                f'[character]\nname = "p3h_{tag}"\ngame = "k1"\npreset = "athletic"\n'
                f'hair_mode = "{hmode}"\nskin_swatch = "{sw}"\n'
            )
        h_sum = json.loads(
            run_cmd([
                KJK_BIN, "char", "gen", rec_path,
                "--mhr", mhrpack_path,
                "--reference", ref_head,
                "--out", mod_p3,
                "--json",
            ]).stdout
        )
        metrics["heads"].append({"preset": f"hair_{hmode}", **h_sum})

    # 4. Capture 5-body Robe strip + 5-body Armor strip + 4-head palette/hair-mode strip in ONE Studio session!
    cmds = ["lighting enhanced", "light_yaw 28"]
    for i, preset in enumerate(PRESETS):
        cmds += [
            f"character body pfbj_p{i:02d}",
            f"character head p3h_{i:02d}",
            "camera preset front",
            f"shot view robe_{i}.png 480x768",
        ]
    for i, preset in enumerate(PRESETS):
        cmds += [
            f"character body pfbm_p{i:02d}",
            f"character head p3h_{i:02d}",
            "camera preset front",
            f"shot view armor_{i}.png 480x768",
        ]
    head_panels = [
        ("p3h_00", "slim (fair_porcelain / full)"),
        ("p3h_04", "heavy (chestnut / buzz)"),
        ("p3h_uhood", "athletic (warm_tan / under_hood)"),
        ("p3h_hidn", "athletic (chestnut / hidden)"),
    ]
    cmds += ["character body pfbj_p01"]
    for idx, (hname, _) in enumerate(head_panels):
        cmds += [
            f"character head {hname}",
            "camera preset face",
            f"shot view head_{idx}.png 512x512",
        ]
    link_dir, _ = run_studio_session("p3_main", cmds, mod_dir=mod_p3, stage="neutral", size="512x768")

    stitch_strip(
        [(os.path.join(link_dir, f"robe_{i}.png"), f"{p} - Jedi Robe (pfbj_p{i:02d})") for i, p in enumerate(PRESETS)],
        os.path.join(SHOTS_DIR, "p3_01_five_bodies_robe.png"),
        (360, 576),
    )
    stitch_strip(
        [(os.path.join(link_dir, f"armor_{i}.png"), f"{p} - Republic Armor (pfbm_p{i:02d})") for i, p in enumerate(PRESETS)],
        os.path.join(SHOTS_DIR, "p3_02_five_bodies_armor.png"),
        (360, 576),
    )
    stitch_strip(
        [(os.path.join(link_dir, f"head_{i}.png"), label) for i, (_, label) in enumerate(head_panels)],
        os.path.join(SHOTS_DIR, "p3_03_heads_palette_strip.png"),
        (448, 448),
    )

    # 5. Live `KJK_EDITOR_LINK` character builder end-to-end session (`char controls|preset|set|equip|export`)!
    live_export_dir = os.path.join(PROOF_DIR, "studio_live_export")
    shutil.rmtree(live_export_dir, ignore_errors=True)
    builder_cmds = [
        "char controls",
        "char preset athletic",
        "char set build 0.35",
        "char set cheekbones 0.65",
        "char set skin_swatch golden_brown",
        "char set eye_color sith_gold",
        "char set build 99.0",  # verify guarded rejection!
        "char equip armor full",
        f"char export {live_export_dir} {mhrpack_path}",
        "camera preset front",
        "shot view builder_full.png 512x768",
        "camera preset face",
        "shot view builder_face.png 512x512",
    ]
    b_dir, b_live = run_studio_session("p3_builder", builder_cmds, mod_dir=None, stage="neutral", size="512x768")
    # Verify guarded error was actually returned for `char set build 99.0`!
    bad_ans = [a["answer"] for a in b_live.get("answers", []) if "build 99.0" in a.get("command", "")]
    print(f"[builder] guarded rejection check: {bad_ans}", flush=True)
    if not bad_ans or bad_ans[0].startswith("ok:"):
        raise RuntimeError(f"Expected guarded error for `char set build 99.0`, got: {bad_ans}")

    stitch_strip(
        [
            (os.path.join(b_dir, "builder_full.png"), "KJK_EDITOR_LINK char export - Full Body (Armor)"),
            (os.path.join(b_dir, "builder_face.png"), "KJK_EDITOR_LINK char export - Face (golden_brown / sith_gold)"),
        ],
        os.path.join(SHOTS_DIR, "p3_04_studio_builder_export.png"),
        (512, 640),
    )

    with open(os.path.join(PROOF_DIR, "phase3_metrics.json"), "w", encoding="utf-8") as f:
        json.dump(metrics, f, indent=2)
    print("[phase3] ALL CLI + STUDIO VISUAL PROOF CAPTURES COMPLETE!", flush=True)


if __name__ == "__main__":
    main()
