# Progress — `261tel` (Telos - Polar Plateau)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 4 |
| Active choreography assigned | 4 |
| `do_not_touch` | 0 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 261tel (4 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_hk501` | HK-50 (1) | `guard_watch` | tense | The HK-50 assassin droid stands watch, irritated at the Exile's escape. |
| `c01_hk502` | HK-50 (2) | `guard_watch` | focused | The second HK-50 droid keeps watch, focused on the hunt. |
| `c02_hk503` | HK-50 (3) | `guard_watch` | tense | The third HK-50 droid stands watch beside the others. |
| `c03_baodur` | Bao-Dur (Fake) | `casual_idle_variety` | subdued | Bao-Dur's stand-in idles quietly; he has no dialogue and no clear prop anchor. |

## Flagged for Neon

- The three HK-50 droids carry the `[ELIGIBLE]` tag rather than `[NON-HUMANOID]`, so they count as humanoid biped rigs and earn `guard_watch` as posted enforcers. Their dialogue is an irritated declaration, which supports the tense tones.
- "Bao-Dur{Fake}" has no dialogue, and the only placeable within range is another Bao-Dur replica (`p001_baodur2`, useable, 0.3 m). There is no clear business post, console, or seat, so he gets the safe default `casual_idle_variety`. This is an ambiguous call worth a second look.
