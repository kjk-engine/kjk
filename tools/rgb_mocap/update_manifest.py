import json
from pathlib import Path

LIB = Path(r"C:\RGBMoCap\library")
loco_qa = json.loads((LIB / "male/locomotion/qa_report.json").read_text(encoding="utf-8"))
port_qa = json.loads((LIB / "male/portrait/qa_report.json").read_text(encoding="utf-8"))
loco_pmm = sorted((LIB / "male/locomotion/passive_marker_man").glob("*.fbx"))
port_pmm = sorted((LIB / "male/portrait/passive_marker_man").glob("*.fbx"))
pol_rm = sorted((LIB / "male/pmm_polished_v1/root_motion").glob("*.fbx"))
pol_ip = sorted((LIB / "male/pmm_polished_v1/in_place").glob("*.fbx"))
fem_files = sorted((LIB / "female/batch1").glob("*.fbx"))

manifest = {
    "library_root": str(LIB),
    "totals": {
        "male_locomotion": len(loco_qa),
        "male_portrait": len(port_qa),
        "male_passive_marker_man_raw": len(loco_pmm) + len(port_pmm),
        "male_pmm_polished_v1_rm": len(pol_rm),
        "male_pmm_polished_v1_ip": len(pol_ip),
        "female_batch1": len(fem_files),
        "total_animations": len(loco_qa) + len(port_qa) + len(fem_files),
    },
    "showcase_reels": {
        "male_all_87_pmm_polished_discord": str(LIB / "male/male_all_87_pmm_polished_discord.mp4"),
        "male_all_87_pmm_polished_master": str(LIB / "male/male_all_87_pmm_polished_master.mp4"),
        "male_all_87_pmm_raw_discord": str(LIB / "male/male_all_87_pmm_discord.mp4"),
        "male_pmm_pilot_v1_before_after": str(LIB / "male/pmm_polished_v1/pmm_pilot_v1_before_after.mp4"),
    },
    "male_locomotion": loco_qa,
    "male_portrait": port_qa,
    "female_batch1": [f.stem for f in fem_files],
}
(LIB / "manifest.json").write_text(json.dumps(manifest, indent=2), encoding="utf-8")

loco_loops = sum(1 for r in loco_qa if r["loop"])
port_loops = sum(1 for r in port_qa if r["loop"])
total = manifest["totals"]["total_animations"]

lines = [
    "# RGB MoCap Master Animation Library",
    "",
    f"- **Library root:** `C:\\RGBMoCap\\library`",
    f"- **Total tracked animations:** **{total}** (`{len(loco_qa)} male locomotion` + `{len(port_qa)} male portrait` + `{len(fem_files)} female batch1`)",
    "- **Pipeline:** FlowHMR (`SMPL-H` + Static Camera + HaMeR every-frame fingers + Flat Ground + Foot Locks) -> Blender 4.5 canonical `-Y` Blender / `+Z` FBX forward, origin `(0, 0)`, grounded floor, rotation-only non-root bones, `0.00°` cyclic loops.",
    f"- **Polished `passive_marker_man` v1 Library (`library\\male\\pmm_polished_v1\\`):** **{len(pol_rm)}** `root_motion` + **{len(pol_ip)}** `in_place` FBXs (embedded textures, per-class head gaze calibration, anatomical finger reconstruction & weapon grips, A-pose trims, half-open cyclic loops, `0.001 mm` max bone-length error, `0 / 87` finger spikes > 15°).",
    "- **Full 87-Clip Polished Showcase Reels (fixed `Z=0` floor, split-screen, plain-English descriptions):**",
    "  - **Polished v1 Discord-ready (`17.78 MB`, `<= 20 MB`, `4m 53s`):** `library\\male\\male_all_87_pmm_polished_discord.mp4`",
    "  - **Polished v1 Master (`22.38 MB`):** `library\\male\\male_all_87_pmm_polished_master.mp4`",
    "  - **8-Clip Before/After Pilot (`2.84 MB`):** `library\\male\\pmm_polished_v1\\pmm_pilot_v1_before_after.mp4`",
    "",
    "---",
    "",
    "## Summary",
    "",
    "| Batch | Folder | Clips | In-Place Loops | Root Motion | PMM Polished v1 | Status | Showcase Reel |",
    "| :--- | :--- | ---: | ---: | ---: | ---: | :--- | :--- |",
    f"| **Male Locomotion** | `library\\male\\locomotion\\` | **{len(loco_qa)}** | {loco_loops} | {len(loco_qa)} | 25 RM / 19 IP | **POLISHED v1 & Verified** | `male_all_87_pmm_polished_discord.mp4` |",
    f"| **Male Portrait** | `library\\male\\portrait\\` | **{len(port_qa)}** | {port_loops} | {len(port_qa)} | 62 RM / 29 IP | **POLISHED v1 & Verified** | `male_all_87_pmm_polished_discord.mp4` |",
    f"| **Female Batch 1** | `library\\female\\batch1\\` | **{len(fem_files)}** | — | {len(fem_files)} (raw) | 0 | **DONE (test)** | — |",
    "",
    "---",
    "",
    f"## 1. Male Locomotion ({len(loco_qa)} / {len(loco_qa)} DONE)",
    "",
    "| Clip | Type | Frames | Duration | Loop Seam | Travel `(X, Y)` | Floor `Z` |",
    "| :--- | :--- | ---: | ---: | ---: | :--- | ---: |",
]

for r in loco_qa:
    seam = f"{r['final_seam_max_deg']:.2f}°" if r["loop"] else "one-shot"
    tx, ty = r["travel_xy_m"]
    lines.append(
        f"| `{r['clip']}` | {r['mode']} | {r['out_frames']} | {r['duration_s']:.2f}s | {seam} | `({tx:+.2f}, {ty:+.2f}) m` | `{r['min_toe_z_m']:.3f} m` |"
    )

lines += [
    "",
    "---",
    "",
    f"## 2. Male Portrait ({len(port_qa)} / {len(port_qa)} DONE)",
    "",
    "| Clip | Type | Frames | Duration | Loop Seam | Floor `Z` |",
    "| :--- | :--- | ---: | ---: | ---: | ---: |",
]

for r in port_qa:
    kind = "Loop (IP + RM)" if r["loop"] else "One-Shot (RM)"
    seam = f"{r['final_seam_max_deg']:.2f}°" if r["loop"] else "—"
    lines.append(
        f"| `{r['clip']}` | {kind} | {r['out_frames']} | {r['duration_s']:.2f}s | {seam} | `{r['min_floor_z_m']:.3f} m` |"
    )

lines += [
    "",
    "---",
    "",
    f"## 3. Female Batch 1 ({len(fem_files)} clips)",
    "",
    "- " + ", ".join(f"`{f.stem}`" for f in fem_files) + " (in `library\\female\\batch1\\`)",
    "",
    "---",
    "",
    "## 4. Still Remaining From Shot List (Next Filming Batches)",
    "",
    "- **Male Locomotion transitions:** `start_to_run`, `stop_to_run`",
    "- **Portrait leftovers (optional P2):** `tlklaugh`, `dance`, `dance1`, `downpoint`, `activate`, `animloop04`, `animloop05`",
    "- **Part 2B–2D — Saber / Melee Combat (Landscape):**",
    "  - Single saber (`g2`): `walkss`, `runss`, `g2a1`/`g2a2`, directional slashes, parries, deflects, flourishes",
    "  - Dual sabers (`g4`): `walkds`, `runds`, dual attacks & blocks",
    "  - Double-bladed / staff (`g3`): `g3r1`, `g3w1`, `walkst`, `runst`, staff sweeps & blocks",
    "- **Part 2E — Blasters & Unarmed Combat (Landscape):** `b5a1`, `b6a1`, `g7r1`/`g7w1`/`walkrf`/`runrf`/`b7a1`, `g9r1`/`g9w1`/`b9a1`, `g8a1`/`g8a2`, KOTOR 2 unarmed finishers & kicks",
    "- **Part 2F — Wide Force Casts, Throws & Low Interactions (Landscape):** `castout1–3` (+ loops), `throwsab` (+ loop), `throwgren`/`throwgren1`, `getfromgnd`, `unlockcntr`, `disablemine`, `setmine`, `treatinj`/`treatinjlp`",
    "- **Part 2G — Floor Work & Rolls (Landscape):** hit flinches, `kdbck`/`kdbckloop`, `collapselp`/`collapsestand`, `die`, `talkprone`/`talkpronedie`, `diveroll` / combat rolls (`GVHMR`)",
]

(LIB / "MANIFEST.md").write_text("\n".join(lines) + "\n", encoding="utf-8")
print(f"Updated MANIFEST.md and manifest.json ({total} total animations)")
