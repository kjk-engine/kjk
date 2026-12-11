# Progress — `manm26ad` (Manaan - Docking Bay)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 19 |
| Active choreography assigned | 7 |
| `do_not_touch` | 12 |
| `pair_conversation` pairs formed | 1 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK manm26ad (19 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_man26_reparg` | Republic Soldier | `pair_conversation` | tense | Paired with the Sith soldier 1.3 m away; he apologizes to a Jedi while being taunted. |
| `c01_man26_sitharg` | Sith Soldier | `pair_conversation` | tense | Reciprocal partner; taunts the Republic soldier knowing the cameras record everything. |
| `c05_g_darkjedi01` | Dark Jedi Apprentice | `guard_watch` | focused | Stands post in the bay with the Sith boarding party. |
| `c15_g_sithtroop02` | Sith Elite Trooper | `guard_watch` | tense | Stands watch over the bay during the boarding. |
| `c16_g_sithtroop02` | Sith Elite Trooper | `guard_watch` | casual | Holds a relaxed watch beside his squadmates. |
| `c17_g_sithtroop06` | Sith Grenadier | `guard_watch` | focused | Stands ready with heavy ordnance in the bay. |
| `c18_g_sithtroop02` | Sith Elite Trooper | `guard_watch` | tense | Mans the bay with the boarding party. |

The other 12 NPCs are cleaning and security droids locked by script, kolto workers, and the
Nubassa, so they stay `do_not_touch`. The three Elite Troopers stand more than 5 m apart,
so their shared preset carries no crowd-uniformity risk; the tones still vary for pose
variety.

## Flagged for Neon

- Nothing to flag.
