# Progress — `tat_m17ac` (Tatooine - Droid Shop)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 5 |
| Active choreography assigned | 3 |
| `do_not_touch` | 2 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK tat_m17ac (5 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_tat17_08yuka_01` | Yuka Laka | `casual_idle_variety` | subdued | Yuka Laka is an Ithorian droid shopkeeper who attends his shop in Anchorhead, though trade is slow. |
| `c01_tat17_08hk47_01` | HK-47 | `merchant_attend` | casual | HK-47 is a droid for sale who attends the shop post, greeting prospective purchasers and promoting himself. |
| `c04_tat17_g_droid_02` | Utility Droid | `casual_idle_variety` | lively | The Utility Droid beeps and idles about the droid shop as a small astromech droid. |

## Flagged for Neon

- Yuka Laka (`c00_tat17_08yuka_01`) is a non-humanoid Ithorian, but he is the prominent
  stationary droid shopkeeper, so the brief's shopkeeper exception applies and he gets
  `casual_idle_variety` with a subdued tone (business is slow). The validator accepted this.
- HK-47 (`c01_tat17_08hk47_01`) is a droid for sale rather than a true merchant, but he
  actively attends the shop post and pitches himself to prospective purchasers, so he gets
  `merchant_attend`. Neon may prefer `casual_idle_variety` if the sales pitch reads as a stretch.
- The Utility Droid is an astromech that the tooling marks eligible (humanoid rig), so he
  gets `casual_idle_variety` with a lively tone to match his beeping.
- The Defense Turret and the Inoperative Droid are non-humanoid without a shopkeeper role,
  so they stay `do_not_touch`.
