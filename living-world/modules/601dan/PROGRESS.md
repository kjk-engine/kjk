# Progress — `601dan` (Dantooine - Khoonda Plains)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 24 |
| Active choreography assigned | 3 |
| `do_not_touch` | 21 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 601dan (24 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_npc_dillan` | Dillan | `casual_idle_variety` | casual | Dillan, a Khoonda survivor, stands easy on the plains and recovers from the intense fighting. |
| `c03_mechanic` | Tarn | `tinker_repair` | focused | Tarn the mechanic works over the hyperdrive parts scattered on the plains floor. |
| `c04_g_militia3` | Militia{Main Door Guard} | `guard_watch` | tense | The militia guard keeps watch over the Khoonda main door, wary of more trouble for Dantooine. |

## Flagged for Neon

- Tarn (`c03_mechanic`) earns `tinker_repair` on the hyperdrive parts, which sit 1.5 meters
  from him. His mechanic role and the repairable gear make this an obvious assignment.
- Dillan (`c00_npc_dillan`) is a survivor who recovers from the fighting. She earns
  `casual_idle_variety`, since no preset fits a plains survivor more tightly.
- The militia guard (`c04_g_militia3`) earns `guard_watch` at the Khoonda main door.
- No pairs or trios were formed. The three eligible NPCs each stand more than five meters
  apart, so every one of them is on its own on the plains.
- The 21 `do_not_touch` NPCs are the eleven Kinrath, the three Viper Kinrath, and the three
  defense turrets (all [NON-HUMANOID]), plus the four scripted NPCs (Saedhe, the Battered
  Protocol Droid, Akkere, and Pato Ado).
