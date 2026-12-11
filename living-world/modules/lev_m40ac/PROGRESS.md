# Progress — `lev_m40ac` (Leviathan - Hangar)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 16 |
| Active choreography assigned | 16 |
| `do_not_touch` | 0 |
| `pair_conversation` pairs formed | 1 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK lev_m40ac (16 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_lev40_sithtroopa` | Sith Trooper | `guard_watch` | tense | This Sith trooper stands watch over the hangar bay as part of the Leviathan's guard detail. |
| `c01_lev40_sithtroopa` | Sith Trooper | `guard_watch` | focused | This Sith trooper keeps a focused watch over the hangar where the ship's fighters are staged. |
| `c02_lev40_sithtroopa` | Sith Trooper | `guard_watch` | casual | This Sith trooper stands a relaxed guard post near the hangar entrance. |
| `c03_lev40_sithtroopa` | Sith Trooper | `guard_watch` | subdued | This Sith trooper stands a quiet guard post among the other troopers in the hangar. |
| `c04_lev40_sithtroopa` | Sith Trooper | `guard_watch` | tense | This Sith trooper guards the hangar with a tense, alert posture. |
| `c05_lev40_sithtroopa` | Sith Trooper | `guard_watch` | focused | This Sith trooper watches the hangar floor with focused attention. |
| `c06_g_sithcomm02` | Sith Captain | `guard_watch` | focused | The Sith captain oversees the hangar deck with a focused, commanding presence. |
| `c07_g_darkjedi02` | Dark Jedi | `meditate` | subdued | This Dark Jedi meditates in a quiet corner of the hangar. |
| `c08_darkjedim` | Dark Jedi | `meditate` | subdued | This Dark Jedi meditates in the hangar's still corner. |
| `c09_g_darkjedi03` | Dark Jedi Master | `pair_conversation` | subdued | The Dark Jedi Master speaks quietly with a fellow Dark Jedi in the hangar. |
| `c10_darkjedim` | Dark Jedi | `pair_conversation` | subdued | This Dark Jedi answers the Dark Jedi Master in a low, subdued conversation. |
| `c11_g_darkjedi02` | Dark Jedi | `meditate` | subdued | This Dark Jedi meditates apart from the other two Dark Jedi in the hangar. |
| `c12_g_sithtroop03` | Sith Heavy Trooper | `guard_watch` | tense | This Sith Heavy Trooper stands a tense guard post in the hangar. |
| `c13_g_sithtroop03` | Sith Heavy Trooper | `guard_watch` | focused | This Sith Heavy Trooper watches the hangar with focused attention. |
| `c14_g_sithtroop03` | Sith Heavy Trooper | `guard_watch` | focused | This Sith Heavy Trooper stands a focused guard post near the hangar's far end. |
| `c15_g_sithtroop03` | Sith Heavy Trooper | `guard_watch` | subdued | This Sith Heavy Trooper keeps a quiet, steady guard watch. |

## Flagged for Neon

- The Dark Jedi Master (c09) and the Dark Jedi (c10) stand 2.8 m apart but the sheet lists
  them as facing away from each other, so the pair conversation is a judgment call rather
  than a facing match.
- The four Sith Heavy Troopers are split across two rooms (c12 and c13 in one, c14 and c15 in
  the other) and the sheet lists no neighbours for any of them, so their guard tones were
  varied without a measured crowd check.
