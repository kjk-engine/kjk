# Progress — `kas_m25aa` (Kashyyyk - Lower Shadowlands)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 16 |
| Active choreography assigned | 5 |
| `do_not_touch` | 11 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK kas_m25aa (16 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c11_kas25_mandalor05` | Mandalorian | `guard_watch` | tense | Holds ground beside the wounded Grrrwahrr and the fallen Wookiees. |
| `c12_kas25_mandalor06` | Mandalorian | `guard_watch` | focused | Stands watch over the Shadowlands with his fellow 1.6 m away. |
| `c13_kas25_mandalor07` | Mandalorian | `guard_watch` | casual | Holds the same sector in a relaxed stance beside his fellow. |
| `c01_kas25_freyyr_01` | Freyyr | `guard_watch` | tense | The Wookiee chieftain stands his ground against the Czerka defiantly. |
| `c00_kas24_computer` | Computer | `casual_idle_variety` | focused | The district computer keeps its starmap feed and neural scan running. |

The other 11 NPCs are Tach (script walkers), the wounded Grrrwahrr, and Viper Kinrath, all
locked by script, so they stay `do_not_touch`.

## Flagged for Neon

- Freyyr's dialogue includes "I am beaten. Take my head, Czerka filth," which could read as
  defeat. I staged him as a tense guard watch because he stands armed and defiant. Neon can
  confirm the standoff reading.
- The district computer is tagged [ELIGIBLE] on a humanoid rig. I gave it a subtle focused
  idle; Neon should confirm that reads better than leaving it to the engine.
