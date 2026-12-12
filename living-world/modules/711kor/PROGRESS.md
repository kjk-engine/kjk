# Progress — `711kor` (Korriban - Secret Tomb)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 38 |
| Active choreography assigned | 0 |
| `do_not_touch` | 38 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 711kor (38 assignments, 0 warnings)` |

### Active assignments

None. The single eligible NPC is a corpse, so the module honestly ends with zero active
choreography. Every other NPC is script-locked or a non-humanoid beast.

## Flagged for Neon

- The only eligible NPC is `c12_jedicounm` "Dead Jedi Onasi". He is a corpse: his dialogue says
  "This Jedi died recently. He appears to have succumbed to starvation," and a "Dead Jedi" loot
  container sits 0.3 m away. Per the brief a corpse stays `do_not_touch`, so he was left to the
  engine and the module ends with zero active NPCs.
- One caveat on that call: unlike the Batch 2 corpses, this one carries a dialogue line, including
  a rambling reference to Dustil being "stark, raving mad." If Neon decides he is meant to read as
  a living or dying Jedi rather than a plain corpse, `injured_or_exhausted` would be the
  alternative. The name and the loot container pointed to a corpse, so `do_not_touch` was chosen.
- Fifteen NPCs are script-locked cutscene figures: the fake Darth Revan, Evil Kreia, the Hssiss,
  six Republic soldiers and their captain, Malak, and five Jedi visions (Cariaga Sin, Talvon Esan,
  Nisotsa, Xaset Terep, Bastila). All stay `do_not_touch`.
- Twenty-two NPCs are non-humanoid Shyrack (Wyrm and Brood) filling the tomb tunnels. They stay
  `do_not_touch`; none is a prominent stationary character, so none earns the idle exception.
