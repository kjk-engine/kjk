# Progress — `233tel` (Telos - Czerka Site)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 19 |
| Active choreography assigned | 14 |
| `do_not_touch` | 5 |
| `pair_conversation` pairs formed | 2 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 233tel (19 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c03_233_mercdm` | Mercenary Droidmaster | `guard_watch` | tense | The Mercenary Droidmaster keeps watch over the camp, trusting his warbots to hold the line. |
| `c04_233_merc01a` | Mercenary{Grunt 01 A} | `guard_watch` | tense | The mercenary grunt stands watch over the Czerka Site camp with his blaster ready. |
| `c05_233_merc03a` | Mercenary{Gunner A} | `guard_watch` | tense | The mercenary gunner keeps watch at the edge of the camp, guarding the approach. |
| `c06_233_mercc` | Mercenary Commander | `guard_watch` | subdued | The Mercenary Commander keeps watch while planning how to reach the landing pad terminal. |
| `c07_233_merc02a` | Veteran Mercenary{Grenadier A} | `guard_watch` | focused | The veteran mercenary grenadier stands watch over the camp with a focused, ready posture. |
| `c10_233_merc01` | Mercenary{Grunt 01} | `pair_conversation` | tense | The mercenary grunt and the mercenary gunner stand close together and exchange quiet words about the camp. |
| `c11_233_merc03` | Mercenary{Gunner} | `pair_conversation` | tense | The mercenary gunner talks with the grunt beside him while keeping an eye on the camp. |
| `c12_233_merc03` | Mercenary{Gunner} | `guard_watch` | focused | The mercenary gunner stands alone on watch, keeping his attention fixed on the camp perimeter. |
| `c13_233_merc01` | Mercenary{Grunt 01} | `guard_watch` | subdued | The mercenary grunt keeps quiet watch near the parked hover sled at the edge of the camp. |
| `c14_233_merc01` | Mercenary{Grunt 01} | `guard_watch` | tense | The mercenary grunt stands watch over the camp, alert for any approach. |
| `c15_233_merc02` | Veteran Mercenary{Grenadier} | `guard_watch` | focused | The veteran mercenary grenadier keeps focused watch beside the grunt posted nearby. |
| `c16_233_merc02` | Veteran Mercenary{Grenadier} | `pair_conversation` | tense | The veteran mercenary grenadier and the grunt stand close together and talk quietly about the fight ahead. |
| `c17_233_merc01` | Mercenary{Grunt 01} | `pair_conversation` | tense | The mercenary grunt answers the veteran grenadier beside him in a low, tense exchange. |
| `c18_233_merc01` | Mercenary{Grunt 01} | `guard_watch` | subdued | The mercenary grunt keeps subdued watch on his own at the far side of the camp. |

## Flagged for Neon

- Both pairs, `c10_233_merc01` with `c11_233_merc03` and `c16_233_merc02` with
  `c17_233_merc01`, are listed on the decision sheet as facing "away" from each other.
  The brief prefers pairs that face each other, but these are the closest pairs inside the
  3.5 meter rule, so the pairs were formed anyway. If the facing reads wrong in play,
  downgrade both pairs to `guard_watch`.
- `c14_233_merc01` and `c15_233_merc02` stand 4.0 meters apart, just outside the 3.5 meter
  pair distance, so they stay as individual guard watches.
- The warbots (`c01_233_warbot`, `c02_233_warbot2`), the sentry droid (`c00_233_d_sentryd`),
  and the two heavy defense turrets (`c08_g_turretbl006`, `c09_g_turretbl006`) are all
  [NON-HUMANOID] and stay `do_not_touch`.
- The Mercenary Droidmaster commands the warbots and turrets, which are all non-humanoid,
  so he cannot pair with them. He keeps a guard watch on his own.
