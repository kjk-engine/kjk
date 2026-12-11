# Progress — `tar_m08aa` (Taris - Davik's Estate)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 34 |
| Active choreography assigned | 20 |
| `do_not_touch` | 14 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK tar_m08aa (34 assignments, 0 warnings)` |

### Active assignments

Davik's Estate is a guarded spice facility, so most active NPCs are posted guards. The
owner, the bounty hunter, the prisoner, and the lab techs get role-specific presets.

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c01_davik081` | Davik Kang | `merchant_attend` | focused | The estate owner hosts Canderous and weighs the intriguers' business. |
| `c00_calo081` | Calo Nord | `guard_watch` | focused | The bounty hunter stands his ground in the corridor, watchful and ready. |
| `c08_hudrow081` | Hudrow | `injured_or_exhausted` | subdued | Hudrow stands beside the torture cage that holds him, weary at the end of his endurance. |
| `c07_davikguard03` | Spice Lab Tech | `inspect_prop` | focused | Checks the plasteel spice cylinders stacked 2.9 m away. |
| `c31_davikguard03` | Spice Lab Tech | `casual_idle_variety` | focused | Works the lab floor with no prop within reach. |
| `c29_davikguard02` | Guard | `work_console` | focused | Mans the zone controller 1.4 m in front of him. |
| `c21_davikguard01` | Guard | `guard_watch` | focused | Stands his post beside the same zone controller while his fellow works the panel. |
| `c15_davikguard02` | Guard | `guard_watch` | tense | Posts near the zone controller over the spice facility. |
| `c19_davikguard02` | Guard | `guard_watch` | focused | Holds a focused watch over the guest quarters. |
| `c20_davikguard02` | Guard | `guard_watch` | casual | Stands a relaxed watch in the hall. |
| `c13_davikguard02` | Guard | `guard_watch` | tense | Posts near the security terminal over the processing floor. |
| `c14_davikguard02` | Guard | `guard_watch` | casual | Stands a relaxed watch beside the zone controller. |
| `c25_davikguard02` | Guard | `guard_watch` | focused | Holds a focused watch over the lower hall. |
| `c26_davikguard02` | Guard | `guard_watch` | tense | Stands a tense watch in the guard room. |
| `c28_davikguard02` | Guard | `guard_watch` | casual | Holds a relaxed watch beside his fellow 3.4 m away. |
| `c30_davikguard01` | Guard | `guard_watch` | focused | Stands a focused watch in the guard room. |
| `c12_davikguard01` | Guard | `guard_watch` | tense | Posts near the zone controller over the spice lab. |
| `c22_davikguard01` | Guard | `guard_watch` | casual | Stands a relaxed watch in the lab corridor. |
| `c23_davikguard01` | Guard | `guard_watch` | focused | Holds a focused watch near the first-aid cache. |
| `c24_davikguard01` | Guard | `guard_watch` | subdued | Stands a quiet watch beside the spice cylinders. |

The 14 `do_not_touch` NPCs are the slaves, guests, and bounty hunter locked by script, plus
the four non-humanoid guards and the two torture droids.

## Flagged for Neon

- Hudrow's condition is inferred from the torture cage beside him; no dialogue was available.
  Neon should confirm the exhausted prisoner pose reads correctly.
- Fifteen NPCs share the `guard_watch` preset because the estate is heavily guarded. Tones
  vary across the posts, but Neon should watch for cloned poses among the guard cluster in
  the guard room (c21, c26, c28, c29, c30 stand within 5 m of each other).
- The guard at c29 works a plain zone-controller prop (not flagged useable). Neon can confirm
  the console interaction reads correctly on that prop.
