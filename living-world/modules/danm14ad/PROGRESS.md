# Progress — `danm14ad` (Dantooine - Sandral Grounds)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 14 |
| Active choreography assigned | 5 |
| `do_not_touch` | 9 |
| `pair_conversation` pairs formed | 1 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK danm14ad (14 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_dan14ad_duros03` | Duros Warrior | `pair_conversation` | `focused` | Stands facing another warrior two and a half meters away, and the two talk over the watch they keep on the grounds. |
| `c01_dan14ad_duros04` | Duros Warrior | `pair_conversation` | `focused` | Faces the warrior opposite and answers him; the pair discusses their duty. |
| `c02_dan14ad_duros04` | Duros Warrior | `guard_watch` | `tense` | An armed Duros Warrior keeps a tense watch where Kath Hounds are known to roam. |
| `c03_dan14ad_duros01` | Duros Warrior | `guard_watch` | `focused` | An armed Duros Warrior holds a focused guard post at the edge of the grounds. |
| `c05_dan14ad_mand02` | Mandalorian | `guard_watch` | `subdued` | A lone armed Mandalorian stands a quiet, subdued watch over the grounds. |

The rest stay with the engine. One Mandalorian (`c04_dan14ad_mand01`) runs a ForceMove
script. Seven Kath Hounds attack on a scripted beat. The Sandral Droid is non-humanoid.

## Flagged for Neon

- Nothing to flag. The two Mandalorians carry adjacent ids (`c04_dan14ad_mand01` is
  script-locked, `c05_dan14ad_mand02` is the eligible one), and the sheet, dump, and
  template agree on both.