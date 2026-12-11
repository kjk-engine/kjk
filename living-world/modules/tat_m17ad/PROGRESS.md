# Progress — `tat_m17ad` (Tatooine - Hunting Lodge)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 8 |
| Active choreography assigned | 4 |
| `do_not_touch` | 4 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK tat_m17ad (8 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_tat17_03dorak_01` | Dorak Quinn | `cantina_patron` | casual | The gruff but warm hunter patron drinks beside his bench at the lodge. |
| `c02_tat17_03tanis_01` | Tanis Venn | `cantina_patron` | subdued | Tanis keeps a low profile, thanking the player for saving his sorry cat. |
| `c06_tat17_03komad_01` | Komad Fortuna | `cantina_patron` | tense | Komad broods at the lodge and tells humans to leave him to his thoughts. |
| `c07_tat17_0xpazaa_01` | Kudos | `cantina_patron` | lively | Kudos chats up every hunter beside his Pazaak cards and drink. |

The Hunting Lodge is a social hall, so all four active NPCs are patrons. Their tones differ
(casual, subdued, tense, lively) so the shared preset carries no crowd-uniformity risk. The
other four NPCs are Fazza Utral, Gurke, Narkal, and Ugzak, all non-humanoid, so they stay
`do_not_touch`.

## Flagged for Neon

- Nothing to flag.
