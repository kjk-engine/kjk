# MPFB2 Naked Mannequin Pipeline (`kjk-studio`)

Builds clean, clothes-free KOTOR-rigged MPFB2 mannequins (Female `1.70 m` on `--appearance 4` Bastila `p_bastilah`/`p_bastilaba`, Male `1.78 m` on `--appearance 6` Carth `p_carthh`/`p_carthba`) with 2K Lee Perry-Smith scanned skin (`odyssey_skin.wesl` SSS + LEADR pores + sebum oil), single-shell wet eyeballs, and 1:1 KOTOR `appearance.2da` body texture mapping.

## Fixes already applied (from the first local Studio test)
1. **Invisible head (`odyssey_skin.wesl` pipeline stall):** Make sure `main_shader` and `game_render` are freshly built on this branch (`cargo build --release -p studio --bin kjk-studio -p launcher --bin kjk`). If reusing an older `target/`, run `cargo clean --release -p main_shader -p game_render` first.
2. **Body texture mismatch (`viewer::retexture`):** KOTOR overwrites body mesh bitmaps with `appearance.2da`'s `texa` (`p_bastilaba01` / `p_carthba01`). Clothes are ditched and `build_mpfb_mannequin_mod.py` writes the 2K skin TPC triplet (diffuse, `_n`, `_rm`) directly to both `mpfbf_skin`/`mpfbm_skin` AND `p_bastilaba01`/`p_carthba01`.
3. **Black eyeballs:** Switched from double-shell `eyes/high-poly` to single-shell `eyes/low-poly`, auto-discovers the eye `.mhmat` in `mpfb_user_data/eyes` (hard error if missing), and composites over warm sclera white (`flatten_white_bg=True`).

## Windows 10 Quickstart (PowerShell)

1. **Build `kjk` and `kjk-studio`:**
```powershell
cargo build --release -p launcher --bin kjk -p studio --bin kjk-studio
```

2. **Install Pillow into Blender 4.2 LTS's Python:**
```powershell
$BLENDER = "C:\Program Files\Blender Foundation\Blender 4.2\blender.exe"
$BPY     = "C:\Program Files\Blender Foundation\Blender 4.2\4.2\python\bin\python.exe"
& $BPY -m pip install pillow
```

3. **Fetch MPFB2, CC0 packs, and Lee Perry-Smith 4K scan (CC-BY 3.0):**
```powershell
$WORK = "$PWD\tools\mpfb_mannequin\work_mpfb"
New-Item -ItemType Directory -Force "$WORK\mpfb_user_data", "$WORK\scan_lps_4k", "$WORK\scan_lps" | Out-Null

git clone --depth 1 https://github.com/makehumancommunity/mpfb2.git "$WORK\mpfb2"

foreach ($p in @("makehuman_system_assets", "skins01", "eyebrows01", "eyelashes01", "hair01")) {
    $zip = "$env:TEMP\$p.zip"
    Invoke-WebRequest "https://files2.makehumancommunity.org/asset_packs/$p/${p}_cc0.zip" -OutFile $zip
    Expand-Archive -Force $zip "$WORK\mpfb_user_data"
    Remove-Item $zip
}

Invoke-WebRequest "https://casual-effects.com/g3d/data10/research/model/lpshead/lpshead.zip" -OutFile "$env:TEMP\lpshead.zip"
Expand-Archive -Force "$env:TEMP\lpshead.zip" "$WORK\scan_lps_4k"
Remove-Item "$env:TEMP\lpshead.zip"
Invoke-WebRequest "https://raw.githubusercontent.com/mrdoob/three.js/dev/examples/models/gltf/LeePerrySmith/Map-SPEC.jpg" -OutFile "$WORK\scan_lps\Map-SPEC.jpg"
```

4. **Bake skin maps & build the mannequin mod:**
```powershell
$env:MPFB_WORK_DIR = $WORK
# Optional if KOTOR 1 isn't auto-detected from Steam:
# $env:KJK_K1_DIR = "C:\Program Files (x86)\Steam\steamapps\common\swkotor"

& $BLENDER -b --python tools\mpfb_mannequin\bake_lps_skin.py
& $BPY tools\mpfb_mannequin\postprocess_lps_skin.py
& $BLENDER -b --python tools\mpfb_mannequin\build_mpfb_mannequin_mod.py
```

5. **Inspect live in `kjk-studio`:**
```powershell
# Female mannequin (Bastila slot)
.\target\release\kjk-studio.exe character k1 --appearance 4 --mod "$WORK\mod_mpfb_mannequin" --lighting enhanced

# Male mannequin (Carth slot)
.\target\release\kjk-studio.exe character k1 --appearance 6 --mod "$WORK\mod_mpfb_mannequin" --lighting enhanced
```
