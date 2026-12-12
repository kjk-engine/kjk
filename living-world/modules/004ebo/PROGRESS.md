# Progress — `004ebo` (Ebon Hawk - Interior)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 27 |
| Active choreography assigned | 27 |
| `do_not_touch` | 0 |
| `pair_conversation` pairs formed | 1 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 004ebo (27 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_recapt` | Cahhmakt | `guard_watch` | `tense` | Cahhmakt is the Trandoshan captain of the Red Eclipse who seized the Ebon Hawk, and he stands watch over the hold. |
| `c01_rethug5` | Red Eclipse Slaver{Blaster} | `guard_watch` | `tense` | A Red Eclipse slaver stands watch near the captain in the captured ship's hold. |
| `c02_rethug5` | Red Eclipse Slaver{Blaster} | `pair_conversation` | `tense` | One Red Eclipse slaver exchanges words with the blade-wielding slaver beside him while guarding the hold. |
| `c03_rethug4` | Red Eclipse Slaver{Blade} | `pair_conversation` | `tense` | The blade-wielding Red Eclipse slaver answers the blaster slaver standing close by while keeping watch. |
| `c04_rethug4` | Red Eclipse Slaver{Blade} | `guard_watch` | `subdued` | A Red Eclipse slaver keeps watch over the aft section of the captured ship. |
| `c05_rethug5` | Red Eclipse Slaver{Blaster} | `guard_watch` | `casual` | A Red Eclipse slaver stands guard near the ship's aft hold. |
| `c06_rethug5` | Red Eclipse Slaver{Blaster} | `guard_watch` | `focused` | A Red Eclipse slaver keeps watch over the aft compartment of the captured ship. |
| `c07_rethug5` | Red Eclipse Slaver{Blaster} | `guard_watch` | `subdued` | A Red Eclipse slaver stands watch along the corridor forward of the hold. |
| `c08_rethug5` | Red Eclipse Slaver{Blaster} | `guard_watch` | `casual` | A Red Eclipse slaver keeps watch in the forward section of the ship. |
| `c09_rethug4` | Red Eclipse Slaver{Blade} | `guard_watch` | `tense` | A lone Red Eclipse slaver stands watch in a sealed compartment of the ship. |
| `c10_rethug4` | Red Eclipse Slaver{Blade} | `guard_watch` | `tense` | A Red Eclipse slaver keeps watch near the ship's midsection. |
| `c11_rethug4` | Red Eclipse Slaver{Blade} | `guard_watch` | `tense` | A Red Eclipse slaver stands watch in the forward crew section. |
| `c12_rethug4` | Red Eclipse Slaver{Blade} | `guard_watch` | `focused` | A Red Eclipse slaver keeps watch beside the lab station in the ship's medical bay. |
| `c13_rethug4` | Red Eclipse Slaver{Blade} | `guard_watch` | `subdued` | A blade-wielding Red Eclipse slaver keeps watch in a lower deck compartment. |
| `c14_rethug4` | Red Eclipse Slaver{Blade} | `guard_watch` | `focused` | A blade-wielding Red Eclipse slaver stands watch in the lower deck of the ship. |
| `c15_rethug5` | Red Eclipse Slaver{Blaster} | `guard_watch` | `focused` | A Red Eclipse slaver stands watch near the midsection bulkhead. |
| `c16_rethug5` | Red Eclipse Slaver{Blaster} | `guard_watch` | `subdued` | A Red Eclipse slaver keeps watch near the lab station in the medical bay. |
| `c17_rethug5` | Red Eclipse Slaver{Blaster} | `guard_watch` | `casual` | A Red Eclipse slaver stands watch in the forward compartment of the ship. |
| `c18_rethug5` | Red Eclipse Slaver{Blaster} | `guard_watch` | `tense` | A Red Eclipse slaver keeps watch near the forward airlock of the ship. |
| `c19_rethug5` | Red Eclipse Slaver{Blaster} | `guard_watch` | `focused` | A Red Eclipse slaver stands watch in the lower deck passage. |
| `c20_rethug5` | Red Eclipse Slaver{Blaster} | `guard_watch` | `tense` | A Red Eclipse slaver keeps watch in the lower deck passage of the ship. |
| `c21_rethug5` | Red Eclipse Slaver{Blaster} | `guard_watch` | `subdued` | A Red Eclipse slaver stands watch in the forward section of the ship. |
| `c22_rethug5` | Red Eclipse Slaver{Blaster} | `guard_watch` | `casual` | A Red Eclipse slaver keeps watch near the forward bulkhead. |
| `c23_rethug5` | Red Eclipse Slaver{Blaster} | `guard_watch` | `focused` | A Red Eclipse slaver stands watch in the forward compartment of the ship. |
| `c24_rethug5` | Red Eclipse Slaver{Blaster} | `guard_watch` | `tense` | A Red Eclipse slaver stands watch near the workbench in the ship's repair bay. |
| `c25_rethug5` | Red Eclipse Slaver{Blaster} | `guard_watch` | `casual` | A Red Eclipse slaver stands watch in the forward crew section of the ship. |
| `c26_ratrin` | {CA}Ratrin Vhek | `injured_or_exhausted` | `subdued` | The captured smuggler Ratrin Vhek speaks weakly while surrendering the ship to his slaver captors. |

## Flagged for Neon

- Ratrin Vhek's dialogue samples are contradictory: one line reads "killed by the slavers
  while attempting to take the ship," while the next line has him speaking weakly and a
  gameplay note describes him walking aboard. I treated him as a wounded captive
  (`injured_or_exhausted`) rather than a corpse. If the engine runs him as dead in this
  module, Neon should switch him to `do_not_touch`.
- The slaver pair `c02_rethug5` and `c03_rethug4` are the only mutually facing pair in the
  module, so the single `pair_conversation` sits there. Every other slaver is a lone watch,
  with tones varied across the hold so no cluster of three shares one preset and tone.