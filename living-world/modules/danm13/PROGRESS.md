# Progress — `danm13` (Dantooine, Jedi Enclave)

Quiet enclave module: meditating Jedi masters, a Council consultation, two shop owners,
and five protocol/gate droids.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 22 |
| Active choreography assigned | 8 |
| `do_not_touch` (safety-locked or non-humanoid droids) | 14 |
| `pair_conversation` pairs formed | 1 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK danm13 (22 assignments, 0 warnings)` |

The 14 `do_not_touch` NPCs break down as 9 safety-locked NPCs (`[LOCK:*]`, existing
script animation or movement) and 5 droids (two protocol droids, two more protocol droids,
and one Jedi gate droid). The droids are non-humanoid and are already animated by the
engine's native droid set, so Living World idle does not apply to them. The 8 active
assignments are listed below.

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c03_dan13_dorak` | Council master Dorak | `pair_conversation` | focused | Paired with `c13_dan13_vandar`. The two stand about 2.3 m apart facing each other as Council masters weighing the Padawan's vision. |
| `c13_dan13_vandar` | Council master Vandar Tokare | `pair_conversation` | focused | Paired with `c03_dan13_dorak` (reciprocal). |
| `c14_dan13_vrook` | Council master Vrook Lamar | `meditate` | subdued | Stands beside the courtyard. A subdued meditation keeps him present without disturbing the Dorak–Vandar consultation 2.3 m away. |
| `c01_dan13_belaya` | Jedi master Belaya | `meditate` | subdued | Seated meditation fits the quiet Dantooine order. |
| `c21_deesra` | Jedi master Deesra | `meditate` | subdued | Counsels the Padawan; a subdued seated meditation fits his contemplative presence. |
| `c02_dan13_crattis` | Crattis Yurkal (shop owner) | `merchant_attend` | casual | Welcomes travellers to his shop among the enclave's stalls. |
| `c09_dan13_karal` | Karal Kaar (Aratech Droids outpost) | `merchant_attend` | focused | A focused merchant attend matches his formal business manner. He stands about 5.5 m from Crattis, so the two use different tones and stay clear of the crowd-uniformity warning. |
| `c16_dan13_solaa` | Sol'aa (travelling Pazaak player) | `cantina_patron` | casual | A casual patron idle fits her social enclave presence. |

The three Council masters could not form a trio: Dorak and Vrook stand 3.65 m apart, which
exceeds the validator's 3.5 m partner cap. Dorak and Vandar are 2.26 m apart and face each
other, so they form the one `pair_conversation`, and Vrook meditates nearby instead.

## Visual QA notes

- **Capture.** Ran the pre-computed Vision QA Capture command from `scene_cards.md`.
  It rendered 15 room screenshots, `shot_01.png` through `shot_15.png`, now stored in
  `living-world/modules/danm13/screenshots/`.
- **Deterministic checks.** All 15 PNGs are valid 1280×720 images and none is a black
  frame. Average brightness ranges from 18.7 to 79; the brighter shots are the sunlit
  courtyard views.
- **Silhouette inspection.** A coarse ASCII rendering of each shot confirms the enclave
  buildings and courtyard are drawn and that the Jedi, shop owners and droids are present.
  No shot is empty or fully black.
- **Pixel-level pass.** The detailed visual check — meditation posture, the Dorak–Vandar
  pair facing each other, clipping into stalls or courtyard walls, and tone mismatch —
  could not be completed in this session because no vision-capable model was reachable.
  See below.

## Flagged for Neon

- **Pixel-level visual verification of all 15 shots is pending.** This session's model
  accepts text only, the free vision-language models had exhausted their usage quota, and
  the local vision servers refused connections. Please review the screenshots in
  `living-world/modules/danm13/screenshots/` for:
  - The Dorak–Vandar pair (`c03`, `c13`) actually facing each other in consultation.
  - The three meditating masters (`c01`, `c14`, `c21`) reading as seated or standing
    meditation rather than frozen or floating figures.
  - The two shop owners (`c02`, `c09`) not clipping into their stalls, with their casual
    and focused merchant tones reading differently.
  - The five droids tracking naturally (they are engine-animated, not Living World).
- No engine or retargeting defects were observed, so nothing here requires a Rust change.