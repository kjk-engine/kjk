# Progress — `tat_m17ab` (Tatooine - Docking Bay)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 9 |
| Active choreography assigned | 5 |
| `do_not_touch` | 4 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK tat_m17ab (9 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_tat17_01cust_01` | Customs Officer | `merchant_attend` | casual | The Czerka Customs Officer attends the customs post, welcoming arriving customers and collecting the docking fee. |
| `c01_tat17_01mech_01` | Docking Bay Mechanic | `casual_idle_variety` | tense | The Docking Bay Mechanic stresses over the converters he must repair to keep his job. |
| `c02_tat17_jorul` | Jor Ul Kurax | `merchant_attend` | focused | Jor Ul Kurax is a docking bay clerk who attends his post, checking arrival forms and datapads. |
| `c03_tat17_twohead` | Mic'Tunan'Jus Orgu | `casual_idle_variety` | lively | Mic'Tunan'Jus is a two-headed shopkeeper who works his market stall at the docking bay, hawking goods to customers. |
| `c07_tat17_01guard_01` | Docking Bay Guard | `guard_watch` | focused | The Docking Bay Guard keeps a focused watch over the landing bay. |

## Flagged for Neon

- Mic'Tunan'Jus Orgu (`c03_tat17_twohead`) is a non-humanoid two-headed shopkeeper, but he
  is a prominent stationary character working a kiosk stall, so the brief's shopkeeper
  exception applies and he gets `casual_idle_variety` with a lively tone. The validator
  accepted this.
- The Customs Officer and Jor Ul Kurax both attend official posts at the docking bay, so
  they get `merchant_attend` with different tones (casual and focused). They stand about
  18 metres apart, so there is no crowd-uniformity risk.
- The Docking Bay Mechanic has no machinery or console within range (his converters are not
  placeables), so he gets `casual_idle_variety` with a tense tone rather than `tinker_repair`.
- The three ion and blaster turrets and the second Docking Bay Guard are locked scripted or
  non-humanoid without a shopkeeper role, all left `do_not_touch`.
