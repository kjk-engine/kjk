# Progress — `410dxn` (Dxun - Jungle Tomb)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 38 |
| Active choreography assigned | 12 |
| `do_not_touch` | 26 |
| `pair_conversation` pairs formed | 1 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 410dxn (38 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_sith_captain` | Sith Captain | `guard_watch` | tense | The Sith Captain stands watch over the camp at the tomb and shouts at intruders. |
| `c03_sgren_run` | Sith Grenadier{run} | `pair_conversation` | focused | A Sith Grenadier talks with the Elite Trooper who faces him at the camp. |
| `c04_sgren_run` | Sith Grenadier{run} | `guard_watch` | subdued | A Sith Grenadier stands watch beside the camp's fire pit. |
| `c05_selite_run` | Sith Elite Trooper{run} | `pair_conversation` | tense | A Sith Elite Trooper talks with the Grenadier who faces him at the camp. |
| `c06_selite_run` | Sith Elite Trooper{run} | `guard_watch` | focused | A Sith Elite Trooper stands watch beside the camp's supplies. |
| `c22_g_sithcomm01` | Sith Lieutenant | `guard_watch` | tense | A Sith Lieutenant stands watch over the tomb's hall. |
| `c23_g_darkjedi04` | Sith Lord | `guard_watch` | subdued | A Sith Lord stands watch in the tomb's hall. |
| `c24_g_darkjedi04` | Sith Lord | `guard_watch` | focused | A Sith Lord stands watch beside another Sith Lord. |
| `c25_sithsoldier` | Sith Soldier | `guard_watch` | focused | A Sith Soldier stands watch beside the Lieutenant. |
| `c26_g_darkjedi01` | Dark Jedi Apprentice | `meditate` | subdued | The Dark Jedi Apprentice meditates beside the fire pit in a quiet corner of the tomb. |
| `c36_g_sithtroop02` | Sith Elite Trooper | `guard_watch` | tense | A Sith Elite Trooper stands watch beside a heavy defense turret. |
| `c37_g_sithtroop02` | Sith Elite Trooper | `guard_watch` | focused | A Sith Elite Trooper stands watch beside a heavy defense turret. |

## Flagged for Neon

- The Sith Grenadier (`c03_sgren_run`) and the Sith Elite Trooper (`c05_selite_run`) are the only two NPCs the sheet lists as mutually facing, 2.22 metres apart at the camp, so they form the module's one pair. The Sith Lieutenant and Soldier (2.18 metres) and the two Sith Lords (2.48 metres) stand close but face away, so they stay on watch rather than being forced into pairs.
- The Dark Jedi Apprentice (`c26_g_darkjedi01`) is the only Jedi in the module and stands alone beside a fire pit, so he meditates instead of standing watch. This is the one judgment call away from the guard-watch default.
- Twenty-six NPCs stay `do_not_touch`: eight Boma beasts, nine scripted turrets, six scripted Sith War Droids, two scripted patrol troopers, and the scripted Xarga. This module is Sith- and beast-heavy, so guard watches and varied tones carry the scene.
