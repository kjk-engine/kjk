# Progress — `danm14ab` (Dantooine - Matale Grounds)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 15 |
| Active choreography assigned | 4 |
| `do_not_touch` | 11 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK danm14ab (15 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c01_dan14ab_duros01` | Duros Warrior | `guard_watch` | tense | An armed estate guard keeps watch over the Matale grounds. |
| `c02_dan14ab_duros02` | Duros Warrior | `guard_watch` | focused | Stands armed near the estate vehicles and watches for trouble. |
| `c03_dan14ab_duros03` | Duros Warrior | `guard_watch` | tense | Guards the estate beside his swoop bike with a tense watch. |
| `c05_dan14_victim` | Farmer | `casual_idle_variety` | subdued | The Farmer stands wearily near his landspeeder while the scripted Mandalorian questions him. |

## Flagged for Neon

- The Farmer (`c05_dan14_victim`) faces the scripted Mandalorian at 2.54 m, but the
  Mandalorian's scripted routine was left untouched, so the Farmer keeps a plain idle
  rather than a paired conversation with him.
- The Farmer's name suggests a wounded victim, but no dialogue sample confirms it, so he
  gets the safe idle with a subdued tone instead of `injured_or_exhausted`.