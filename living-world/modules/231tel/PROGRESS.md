# Progress — `231tel` (Telos - Restoration Zone)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 30 |
| Active choreography assigned | 11 |
| `do_not_touch` | 19 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 231tel (30 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_231_merc01` | Mercenary{Grunt 01} | `guard_watch` | tense | A mercenary stands watch at the crash site. |
| `c04_231_merce03` | Veteran Mercenary{Assault} | `guard_watch` | focused | A veteran mercenary stands watch beside two fellow mercenaries at the crash site. |
| `c08_231_merc01` | Mercenary{Grunt 01} | `guard_watch` | tense | A mercenary stands watch on the beach below the crash site. |
| `c09_231_merc01` | Mercenary{Grunt 01} | `guard_watch` | focused | A mercenary stands watch on the beach below the crash site. |
| `c10_231_cmerc03` | Mercenary{Gunner} | `guard_watch` | subdued | A mercenary gunner stands watch on the beach below the crash site. |
| `c11_231_merce02` | Veteran Mercenary{Grenadier} | `guard_watch` | tense | A veteran mercenary grenadier stands watch on the beach below the crash site. |
| `c18_231_merc01` | Mercenary{Grunt 01} | `guard_watch` | subdued | A mercenary stands watch at the crash site. |
| `c19_231_cmerc03` | Mercenary{Gunner} | `guard_watch` | focused | A mercenary gunner stands watch on the beach below the crash site. |
| `c20_merc_rep1` | Mercenary{Replacement 1} | `guard_watch` | tense | A replacement mercenary stands watch near the beach path. |
| `c21_merc_rep2` | Mercenary{Replacement 2} | `guard_watch` | focused | A replacement mercenary stands watch near the beach path. |
| `c22_merc_rep3` | Mercenary{Replacement 3} | `guard_watch` | subdued | A replacement mercenary stands watch near the beach path. |

## Flagged for Neon

- This module is the Ebon Hawk crash site: the party is shot down by Czerka and fights down through Cannoks, mercenaries, sentry droids, and minefield turrets to the beach and the Czerka site. The eleven active NPCs are all humanoid mercenaries on watch, so every one got `guard_watch` with three tones spread across each cluster.
- No pairs or trios were formed. The mercenaries are posted enemies in a combat module, and the brief prefers guard watches over forcing pairs there. The closest mercenary pairs sit 2.0 to 3.1 metres apart, so pairs were geometrically possible but were left as watch.
- Nineteen NPCs stay `do_not_touch`: eleven Cannoks (beasts), two Sentry Droids, two dead Ithorians (corpses), two Heavy Defense Turrets, and the scripted Bao-Dur and Remote of the crash cutscene. None of the non-humanoids is a shopkeeper or host, so the prominent-stationary exception does not apply.
