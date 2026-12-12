# Progress — `403dxn` (Dxun - Mandalorian Ruins)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 19 |
| Active choreography assigned | 9 |
| `do_not_touch` | 10 |
| `pair_conversation` pairs formed | 2 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 403dxn (19 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_g_gate_guard` | Mandalorian Guard Captain | `guard_watch` | focused | The Mandalorian guard captain stands watch at the gate and reports that the jungle has been quiet. |
| `c11_mandalorian` | Mandalorian Guard | `guard_watch` | tense | The Mandalorian guard stands watch at the ruins and thanks the traveler for the debt of honor. |
| `c12_mandalorian` | Mandalorian Guard | `guard_watch` | focused | The second Mandalorian guard stands watch at the ruins near the black Rakata flag. |
| `c13_man_guide` | Mandalorian Guide | `casual_idle_variety` | casual | The Mandalorian guide lingers at the ruins offering to walk travelers back to their ship. |
| `c14_trainingmandalorian` | Mandalorian Recruit | `pair_conversation` | focused | The recruit faces a fellow recruit at the training post as sparring partners drilling together. |
| `c15_trainingmandalorian` | Mandalorian Recruit | `pair_conversation` | focused | The recruit faces a fellow recruit at the training post as sparring partners drilling together. |
| `c16_trainingmandalorian` | Mandalorian Recruit | `pair_conversation` | tense | The recruit faces a fellow recruit at the training post as sparring partners drilling together. |
| `c17_trainingmandalorian` | Mandalorian Recruit | `pair_conversation` | tense | The recruit faces a fellow recruit at the training post as sparring partners drilling together. |
| `c18_tobin` | Colonel Tobin | `guard_watch` | focused | Colonel Tobin stands watch over the Republic position on Dxun. |

## Flagged for Neon

- The four Mandalorian recruits form two mutually facing pairs (`c14`+`c15` at 1.57 m and
  `c16`+`c17` at 1.55 m). They were cast as two sparring pairs with different tones so the
  tight cluster does not read as one uniform group.
- The three gate guards (`c00`, `c11`, `c12`) all stand watch but each is more than five
  metres from the others, so their tones were varied for variety rather than to avoid a
  crowd-uniformity warning.
- The Mandalorian guide (`c13`) is armed but his role is a guide rather than a posted
  guard, so he was given the safe `casual_idle_variety` default; this is a judgment call.
- All ten `do_not_touch` entries are script-locked Mandalorians (Kex, Mandalore, Zuka,
  Xarga, the battle-circle fighters, and the patrol and gate guards). No corpses among the
  eligible NPCs.
