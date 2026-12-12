# Progress — `605dan` (Dantooine - Enclave Courtyard)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 25 |
| Active choreography assigned | 2 |
| `do_not_touch` | 23 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 605dan (25 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c18_mand_merc` | Mandalorian | `guard_watch` | tense | The Mandalorian mercenary stands a tense watch as a warrior after the fight. |
| `c24_mand_merc2` | Mandalorian 2 | `guard_watch` | focused | The second Mandalorian mercenary keeps a focused watch beside the first warrior. |

## Flagged for Neon

- Only two NPCs are eligible. The rest are script-locked (Dopak, Nallek, the mercenaries, Esok,
  the salvagers, Taepalae, Daraala, Ralon) or non-humanoid beasts (Kinrath, Viper Kinrath, Kath
  Hound, Horn Kath Hound), so they stay `do_not_touch`. This module honestly ends with very few
  active NPCs.
- The two Mandalorian mercenaries face each other at 2.3 m, which would support a pair, but their
  dialogue is a post-fight challenge ("Any other takers?") and an exit, not a conversation. They
  were kept on guard watch rather than forced into a pair. Neon could reconsider a pair if the
  standoff reads as a conversation in game.
- The two mercenaries also stand near vehicle parts (a hover sled, a swoop bike engine, and a
  hyperdrive part), so `tinker_repair` was geometrically available, but their dialogue is about the
  fight rather than repair, so guard watch was the honest choice.
- Esok, the Mandalorian leader, is `[LOCK:SCRIPTED]` and stays `do_not_touch`.
