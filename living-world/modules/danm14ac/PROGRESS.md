# Progress — `danm14ac` (Dantooine - Grove)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 23 |
| Active choreography assigned | 3 |
| `do_not_touch` | 20 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK danm14ac (23 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_dan14_bolook` | Bolook | `guard_watch` | `tense` | Bolook waits posted in the grove for the Padawan's arrival and accounts for the three fallen men. |
| `c02_dan14ac_duros01` | Duros Warrior | `guard_watch` | `tense` | The Duros warrior stands armed in the grove, keeping watch over the clearing where the Mandalorians fell. |
| `c03_dan14ac_duros02` | Duros Warrior | `guard_watch` | `tense` | The second Duros warrior stands armed beside the Mandalorian at the grove's edge, keeping watch over the fight. |

## Flagged for Neon

- Bolook's exact role is unclear. He greets the Padawan and explains the fate of three men,
  which could make him a posted guard or an enclave investigator. A tense `guard_watch` was
  chosen at 0.65 confidence because he stands posted in a battle-worn grove.
- The two Mandalorian corpses (`c20_dan14_deadman`, `c21_dan14_deadman2`) carry the
  spawn-dead script and a Remains prop. They were left `do_not_touch` with an explicit
  corpse rationale instead of the formulaic one, so the engine's death pose owns them.
- The Kath Hounds and the scripted Mandalorians and Juhani stay locked; the grove's combat
  tableau is owned by the existing scripts.