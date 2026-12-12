# Progress — `411dxn` (Dxun - Sith Tomb)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 49 |
| Active choreography assigned | 5 |
| `do_not_touch` | 44 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 411dxn (49 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c34_xarga` | Xarga | `casual_idle_variety` | subdued | Xarga, the Mandalorian guide, stands at the tomb entrance after escorting the party in. |
| `c45_g_sithtroop01` | Sith Trooper | `guard_watch` | tense | A Sith Trooper stands watch alone in the tomb. |
| `c46_g_sithtroop01` | Sith Trooper | `guard_watch` | focused | A Sith Trooper stands watch with his squad in the tomb. |
| `c47_g_sithtroop01` | Sith Trooper | `guard_watch` | subdued | A Sith Trooper stands watch with his squad in the tomb. |
| `c48_g_sithcomm02` | Sith Captain | `guard_watch` | tense | The Sith Captain stands watch over his two troopers in the tomb. |

## Flagged for Neon

- This module is almost entirely scripted: 43 of the 44 non-active NPCs are [LOCK:SCRIPTED] (Sith Elite Troopers, Dark Jedi Apprentices, War Droids, the ritual leaders and followers, Sith Warriors, Boma, the grenade and medical droids), and one is a [NON-HUMANOID] Broken Droid. Only five NPCs are eligible, so the module ends with few active NPCs.
- Xarga is a Mandalorian but unarmed and acting as the party's guide, so he gets `casual_idle_variety` rather than the guard watch a posted warrior would get.
- The Sith Captain and his two troopers (c46, c47, c48) stand within 1.38 to 3.12 metres of each other, which is geometrically a valid trio, but all three face the same direction (90°), so they read as a squad posted together. They got `guard_watch` with three tones instead of a `trio_huddle`. No pairs or trios were formed in this module.
