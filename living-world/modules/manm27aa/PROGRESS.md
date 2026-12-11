# Progress — `manm27aa` (Manaan - Sith Base)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 51 |
| Active choreography assigned | 9 |
| `do_not_touch` | 42 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK manm27aa (51 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c02_man27_sithmas` | Dark Jedi Master | `guard_watch` | `focused` | Stands posted in the base, recognizing the intruder and weighing Lord Malak's displeasure. |
| `c06_man27_sthlieu` | Sith Security Officer | `guard_watch` | `tense` | Challenges the unknown intruder at the base entrance. |
| `c14_man27_sithcap` | Sith Captain | `guard_watch` | `tense` | Commands the base hall beside his zone control. |
| `c20_g_darkjedi01` | Dark Jedi Apprentice | `guard_watch` | `focused` | Stands posted near the base's dark Jedi. |
| `c28_g_sithtroop06` | Sith Grenadier | `guard_watch` | `focused` | Holds the line beside his zone control in the base. |
| `c29_g_sithtroop06` | Sith Grenadier | `guard_watch` | `focused` | Stands armed in the base corridor. |
| `c33_g_sithtroop06` | Sith Grenadier | `guard_watch` | `focused` | Posted among the base troopers. |
| `c35_man27_sht01` | Sith Heavy Trooper | `guard_watch` | `focused` | Stands armed in the base hall. |
| `c48_man27_sht03` | Sith Heavy Trooper | `guard_watch` | `focused` | Holds the base's inner hall. |

## Flagged for Neon

- The Dark Jedi Master (`c02`) is armed and confrontational, so he gets a focused guard
  watch. If the scene reads calmer, a meditation or a taskmaster beat may suit him better.
- All nine active NPCs are armed Sith or dark-side figures standing post across the base.
  They are spread more than five metres apart, so the focused guard watch never trips the
  crowd-uniformity warning. The security officer and the captain carry a tense tone to mark
  the alerted base.
- The Selkath apprentices near the Dark Jedi Master are non-humanoid and stay `do_not_touch`,
  so there is no pair available for him.