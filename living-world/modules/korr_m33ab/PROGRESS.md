# Progress — `korr_m33ab` (Korriban - Sith Academy Entrance)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 7 |
| Active choreography assigned | 2 |
| `do_not_touch` | 5 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK korr_m33ab (7 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c05_kor33b_astromech` | Utility Droid | `casual_idle_variety` | subdued | The utility droid beeps quietly outside the academy entrance, so a subtle idle keeps it present without a full humanoid performance. |
| `c00_kor33_mekel` | Mekel | `casual_idle_variety` | tense | Mekel is busy and irritable at the academy entrance and shooes away interrupters, so a tense idle fits his impatience. |

The five `do_not_touch` NPCs are the three prospective Sith students and the academy guard,
all locked by script routines, plus the protocol droid, which is non-humanoid.

## Flagged for Neon

- The utility droid is tagged [ELIGIBLE] because its rig is marked humanoid, even though it
  is an astromech. I gave it a subtle idle rather than leaving it to the engine. Neon should
  confirm the idle reads correctly on an astromech rig once screenshots exist.
