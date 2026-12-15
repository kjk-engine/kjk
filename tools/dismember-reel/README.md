# Provisional Dismemberment Reel Tool

Temporary branch-only tool for deterministic, rerunnable dismemberment visual iteration.

## Quick start

```powershell
# Run the current scenario(s) into kjk-artifacts/dismember-reel/<label>
python tools/dismember-reel/reel.py --label baseline

# Run a single scenario and verify byte-identical determinism across two runs
python tools/dismember-reel/reel.py --only horizontal_waist --label iter1 --verify-determinism

# Compare a new iteration side-by-side against an earlier baseline
python tools/dismember-reel/reel.py --label iter2 --compare kjk-artifacts/dismember-reel/baseline
```

## Outputs

Each run writes a self-contained folder under `kjk-artifacts/dismember-reel/<label>/`:

- `reel.mp4` — H.264 60 fps video of all selected scenarios (override with `--fps`)
- `contact_sheet.png` — labeled 3×2 keyframe grid (`WINDUP`, `IMPACT`, `SLICE`, `SPLIT`, `FALL`, `COOLING`)
- `<scenario_id>/clip.mp4` — per-scenario video
- `<scenario_id>/keyframes.png` — per-scenario labeled contact sheet
- `<scenario_id>/frames/0000.png`.. — every individual rendered frame
- `settings.json` — exact `KJK_SETTINGS` used
- `manifest.json` — commands, frame counts, per-scenario SHA-256 digests, and absolute paths

## Adding scenarios

Add entries to `tools/dismember-reel/scenarios.json`. Directional swings use JA input keys without `--aim` lock-on:

- Horizontal L→R: `40ms d attack`
- Horizontal R→L: `40ms a attack`
- Vertical overhead: `40ms attack`
- Diagonal TL→BR: `40ms w d attack`
- Diagonal TR→BL: `40ms w a attack`
- Diagonal BL→TR: `40ms s d attack`
- Diagonal BR→TL: `40ms s a attack`
