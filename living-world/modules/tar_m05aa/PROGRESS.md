# Progress — `tar_m05aa` (Taris - Lower Sewers)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 29 |
| Active choreography assigned | 1 |
| `do_not_touch` | 28 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK tar_m05aa (29 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_tar05_zaalbar` | Zaalbar | `casual_idle_variety` | `tense` | A Wookiee warrior stands alone in the Lower Sewers, keeping a tense idle in the dangerous underground. |

## Flagged for Neon

- Zaalbar is placed silently and alone with no dialogue, no conversation, and no nearby
  props. If he is meant to stand watch over the sewers, `guard_watch` may suit him better; if
  he is a rescue target or a companion beat, he may need a different staging.
- The Gamorreans (raiders, chief, elites, patrols) and the Rakghouls (fiends and standard)
  are locked by movement or combat scripts, and the Gamorrean chief and elites are
  non-humanoid, so all of them stay `do_not_touch`.