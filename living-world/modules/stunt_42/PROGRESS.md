# Progress — `stunt_42` (M12aa)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 2 |
| Active choreography assigned | 2 |
| `do_not_touch` | 0 |
| `pair_conversation` pairs formed | 1 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK stunt_42 (2 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_admiraldodonna` | Admiral Dodonna | `pair_conversation` | tense | Admiral Dodonna speaks urgently to Master Vandar about disabling the temple shield and acting quickly against Malak. |
| `c01_yoda` | Vandar | `pair_conversation` | subdued | Vandar listens to Admiral Dodonna and answers the war talk in a calm, subdued manner. |

## Flagged for Neon

- The two figures stand side by side facing the same way (0.56 m apart, not mutually
  facing), so the pair was formed on dialogue grounds: Admiral Dodonna's lines address
  "Master", which is Vandar. The pair preset will turn them toward each other.
- Both figures use hologram-style body models (c_holododonna and c_holovandar), but the scene
  dump flags them as `is_hologram=false`, so they were choreographed as ordinary characters.
- This module exists for a cutscene (a conversation script and a CutStart trigger are
  attached). The idle choreography may compete with the cutscene staging and should be
  reviewed when the scene plays.
