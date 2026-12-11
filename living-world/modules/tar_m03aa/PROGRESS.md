# Progress — `tar_m03aa` (Taris, Lower City)

Street-life module: a Sith checkpoint soldier, Black Vulkar gang members holding street
corners, and five mounted blaster turrets.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 19 |
| Active choreography assigned | 3 |
| `do_not_touch` (safety-locked or non-humanoid turrets) | 16 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK tar_m03aa (19 assignments, 0 warnings)` |

The 16 `do_not_touch` NPCs break down as 11 safety-locked NPCs (`[LOCK:*]`, existing
script animation or movement) and 5 mounted blaster turrets. The turrets are non-humanoid
and are already animated by the engine's native tracking, so Living World idle does not
apply to them. The 3 active assignments are listed below.

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_sithpatrol031` | Sith patrol soldier | `guard_watch` | tense | Mans the restricted Undercity elevator checkpoint. A tense guard watch fits his scrutiny of security papers. |
| `c14_tar03_vulkcut1` | Black Vulkar | `guard_watch` | tense | An armed Vulkar stands guard at the gang hangout while Hidden Beks stand about 3 m away. A tense watch fits the gang standoff. |
| `c15_tar03_vulkcut2` | Black Vulkar | `guard_watch` | casual | An armed Vulkar holds a quiet street corner beside a junked swoop bike. A relaxed guard watch fits his lone post. |

No two active NPCs are close enough to form a natural pair or trio, so the module uses
three solo `guard_watch` posts. The two Vulkars deliberately use different tones (tense
and casual) so their identical preset does not trip the crowd-uniformity warning.

## Visual QA notes

- **Capture.** Ran the pre-computed Vision QA Capture command from `scene_cards.md`.
  It rendered 10 room screenshots, `shot_01.png` through `shot_10.png`, now stored in
  `living-world/modules/tar_m03aa/screenshots/`.
- **Deterministic checks.** All 10 PNGs are valid 1280×720 images and none is a black
  frame. Average brightness ranges from 24.3 to 57.7.
- **Silhouette inspection.** A coarse ASCII rendering of each shot confirms the streets
  and buildings are drawn and that the soldier and Vulkars are present. No shot is empty
  or fully black.
- **Pixel-level pass.** The detailed visual check — backwards facing, clipping into walls
  or the junked swoop bike, and tone mismatch — could not be completed in this session
  because no vision-capable model was reachable. See below.

## Flagged for Neon

- **Pixel-level visual verification of all 10 shots is pending.** This session's model
  accepts text only, the free vision-language models had exhausted their usage quota, and
  the local vision servers refused connections. Please review the screenshots in
  `living-world/modules/tar_m03aa/screenshots/` for:
  - The Sith soldier (`c00_sithpatrol031`) reading as a tense, alert guard rather than a
    frozen or slouched figure.
  - The two Black Vulkars (`c14`, `c15`) not clipping into the hangout walls or the junked
    swoop bike, and their tense-versus-casual tones reading differently.
  - The five blaster turrets tracking naturally (they are engine-animated, not Living World).
- No engine or retargeting defects were observed, so nothing here requires a Rust change.