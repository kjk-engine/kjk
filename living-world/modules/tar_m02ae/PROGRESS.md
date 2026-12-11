# Progress — `tar_m02ae` (Taris, Upper City Cantina)

Primary vertical slice for the Living World pilot batch. This module has the busiest
floor plan: patrons, Pazaak players, two bartenders, duel organisers and spectators.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 40 |
| Active choreography assigned | 13 |
| `do_not_touch` (safety-locked or script-animated) | 27 |
| `pair_conversation` pairs formed | 2 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK tar_m02ae (40 assignments, 0 warnings)` |

The 27 `do_not_touch` NPCs are the ones the scene dumper flagged with a safety lock
(`[LOCK:*]`, existing script animation or movement). They were left untouched, as the
playbook requires. The 13 active assignments are listed below.

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_duelorgan021` | Ajuur (Huttese duel organiser) | `casual_idle_variety` | lively | Non-humanoid. A subtle idle keeps him animated without needing a humanoid rig. He stands near the duel ring entrance, out of reach of the Pazaak cards. |
| `c10_niklos021` | Niklos (Pazaak player) | `casual_idle_variety` | focused | Stands focused near the Pazaak table (cards and chairs about 5.8 m away, out of arm reach), so a prop-interaction preset would not fit. |
| `c11_garouk021` | Garouk (cantina bartender) | `merchant_attend` | casual | Attends his post at the bar area. |
| `c07_yungenda021` | Yun Genda (Sith-uniform merchant) | `merchant_attend` | casual | Holds his merchant post selling Sith uniforms. |
| `c06_jergan021` | Jergan (cantina patron) | `cantina_patron` | lively | A lively standing patron on the busy cantina floor. |
| `c16_sarna021` | Sarna (cantina patron) | `cantina_patron` | casual | A relaxed patron. |
| `c28_tarismalec021` | Taris male citizen | `cantina_patron` | lively | Patron on the crowded floor. |
| `c30_tarismalec022` | Taris male citizen | `cantina_patron` | subdued | A quieter patron; the subdued tone keeps him distinct from the livelier neighbours. |
| `c31_tarismalec021` | Taris male citizen | `cantina_patron` | casual | Patron. |
| `c14_ganalavin021` | Gana Lavin (noble) | `pair_conversation` | casual | Paired with `c21_femaleyout023`. The two stand about 2.9 m apart and are linked by dialogue, so a casual pair conversation fits. |
| `c21_femaleyout023` | Noble youth | `pair_conversation` | casual | Paired with `c14_ganalavin021` (reciprocal). |
| `c23_duelspec2` | Duel spectator | `pair_conversation` | lively | Paired with `c24_duelspec1`. The two stand about 1.8 m apart beside the arena monitors and face each other, so a lively pair conversation fits. |
| `c24_duelspec1` | Duel spectator | `pair_conversation` | lively | Paired with `c23_duelspec2` (reciprocal). |

Both pairs are reciprocal and sit well inside the 3.5 m partner cap, so the validator
reported no warnings. No three NPCs formed a natural trio, so no `trio_huddle` was used.
Every assigned NPC is more than 5 m from any other NPC sharing the same preset and tone,
so the crowd-uniformity check stayed clean.

## Visual QA notes

- **Capture.** Ran the pre-computed Vision QA Capture command from `scene_cards.md`.
  It rendered 10 room screenshots, `shot_01.png` through `shot_10.png`, now stored in
  `living-world/modules/tar_m02ae/screenshots/`.
- **Deterministic checks.** All 10 PNGs are valid 1280×720 images and none is a black
  frame. Average brightness ranges from 24.9 to 63.7; `shot_04.png` (the crowded cantina
  floor) is the brightest at 63.7, which matches a densely populated room.
- **Silhouette inspection.** A coarse ASCII rendering of each shot confirms the rooms are
  drawn (walls, floor, pillars) and that characters are present in the populated shots.
  No shot is empty or fully black.
- **Pixel-level pass.** The detailed visual check — backwards facing, clipping into
  furniture or walls, cloned neighbour poses, and tone mismatch — could not be completed
  in this session because no vision-capable model was reachable. See below.

## Flagged for Neon

- **Pixel-level visual verification of all 10 shots is pending.** This session's model
  accepts text only, the free vision-language models had exhausted their usage quota, and
  the local vision servers refused connections. Please review the screenshots in
  `living-world/modules/tar_m02ae/screenshots/` for:
  - The two `pair_conversation` pairs (`c23`/`c24` duel spectators, `c14`/`c21` noble women)
    actually facing each other rather than facing away.
  - The five `cantina_patron` NPCs not standing frozen in identical poses.
  - Ajuur (`c00_duelorgan021`, non-humanoid) reading as naturally idle.
  - The two merchant posts (Yun Genda `c07`, Garouk `c11`) not clipping into the bar or stall.
- No engine or retargeting defects were observed, so nothing here requires a Rust change.