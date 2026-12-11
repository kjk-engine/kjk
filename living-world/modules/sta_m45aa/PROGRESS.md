# Progress — `sta_m45aa` (Star Forge - Deck 1)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 25 |
| Active choreography assigned | 6 |
| `do_not_touch` | 19 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 1 |
| Validator result | `OK sta_m45aa (25 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| c04_sta45a_malak | Darth Malak | guard_watch | tense | Darth Malak, the Sith Dark Lord, stands armed on the Star Forge deck as the Sith commander in the final confrontation. |
| c05_sithmaster | Sith Master | guard_watch | focused | A Sith Master holds a post on the Star Forge deck as one of the Sith enforcers. |
| c07_sta45a_sith01 | Dark Jedi | trio_huddle | tense | Three Dark Jedi gather in a tense huddle to coordinate before the fight. |
| c08_sta45a_sith02 | Dark Jedi | trio_huddle | tense | A Dark Jedi joins the huddle with two other Dark Jedi. |
| c09_sta45a_sith03 | Dark Jedi | guard_watch | focused | An armed Dark Jedi stands guard apart from the huddling Dark Jedi. |
| c10_sta45a_sith04 | Dark Jedi | trio_huddle | tense | A Dark Jedi joins the huddle with two other Dark Jedi. |

## Flagged for Neon

- The six assault droids are non-humanoid, so they stay do_not_touch and keep their engine behavior.
- The four Jedi Knights in room m45aa_02a and the scripted Dark and Light Jedi in rooms m45aa_04a and m45aa_04b are locked by scripts, so they stay do_not_touch.
- Darth Malak is the final boss but the sheet lists him as eligible. He was given guard_watch because he stands armed on the deck, but a scripted boss treatment may suit him better.
- The trio huddle (c07, c08, c10) satisfies the 3.5 m mutual distance rule. The fourth Dark Jedi, c09, stands 4.3 m from the huddle and keeps guard_watch so the room has two distinct behaviors.
