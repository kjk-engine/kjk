# Progress — `stunt_19` (Untitled)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 9 |
| Active choreography assigned | 4 |
| `do_not_touch` | 5 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK stunt_19 (9 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| c00_darthmalak | Darth Malak | guard_watch | tense | Darth Malak stands at his post while the fleet preparations are reported to him. |
| c01_admrlsaulkar | Admiral Varko | guard_watch | focused | Admiral Varko stands at his post reporting the Star Forge fleet preparations to Lord Malak. |
| c02_sc2 | SC2 | guard_watch | subdued | An armed Sith comm officer holds a quiet post in the stunt room. |
| c06_sc1 | SC1 | guard_watch | focused | An armed Sith comm officer stands at attention in the stunt room. |

## Flagged for Neon

- The module is named Untitled and is a stunt room, so the scene has no settled area identity. The choreography treats it as a posted Sith guard scene.
- The probe droid c08_g_probedroid01 is non-humanoid, so it stays do_not_touch.
- SC1, SC3, SC5, and SC7 are the Sith comm officers used in cutscene movement. SC3, SC5, and SC7 are scripted, so they stay do_not_touch. SC1 and SC2 are eligible and stand at attention.
- Darth Malak and Admiral Varko are named characters from the Leviathan bridge scene. They were given guard_watch because they stand posted in this room, but a scripted treatment may suit them better.
