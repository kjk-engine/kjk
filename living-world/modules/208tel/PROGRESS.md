# Progress — `208tel` (Citadel Station - Bumani Exchange Corp.)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 12 |
| Active choreography assigned | 6 |
| `do_not_touch` | 6 |
| `pair_conversation` pairs formed | 1 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 208tel (12 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c01_203_slusk` | Loppak Slusk | `pair_conversation` | tense | Confers with his facing lieutenant Benok in the Exchange's main room. |
| `c03_exthugl1` | Benok{Exchange Lt} | `pair_conversation` | tense | Listens to orders from Slusk, the head of the Exchange. |
| `c02_exthugl2` | Nahata{Exchange Lt} | `guard_watch` | focused | Stands armed watch among the Exchange underlings. |
| `c04_exthug1` | Exchange Thug{Human} | `guard_watch` | tense | Stands armed watch near the Manaan table. |
| `c05_exthug2` | Matu{Exchange Thug} | `guard_watch` | casual | Stands armed watch near the Manaan table with the other underlings. |
| `c06_exthug3` | Exchange Thug{Aqualish} | `guard_watch` | subdued | Stands armed watch near the Manaan table with the other underlings. |

## Flagged for Neon

- The imprisoned Ithorian in room 208telt is [NON-HUMANOID] and stays `do_not_touch`. It
  is a prominent prisoner, but it is not a shopkeeper, organizer, or host, so it does not
  earn the stationary-character exception.
- The four guard-watch underlings carry four distinct tones so no cluster trips the crowd
  uniformity check.
- The two bodyguard droids and the two concealed turrets are all [NON-HUMANOID] and stay
  `do_not_touch`.
