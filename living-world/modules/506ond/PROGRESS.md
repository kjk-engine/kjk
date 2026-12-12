# Progress — `506ond` (Onderon - Royal Palace)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 24 |
| Active choreography assigned | 7 |
| `do_not_touch` | 17 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 506ond (24 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c01_tobin` | Colonel Tobin | `guard_watch` | tense | Commands the palace defense as the beasts and Sith close in, barking orders to shut the outer door. |
| `c21_v_troop` | Vaklu Soldier | `guard_watch` | tense | Stands armed watch over the throne room approach with his partner. |
| `c23_v_troop` | Vaklu Soldier | `guard_watch` | tense | Stands armed watch beside his partner at the throne room approach. |
| `c20_v_troop` | Vaklu Soldier | `guard_watch` | subdued | Stands armed watch over the second throne room approach, quieter than his partner. |
| `c22_v_troop` | Vaklu Soldier | `guard_watch` | subdued | Stands armed watch beside his partner at the throne room approach. |
| `c05_kadron` | Captain Kadron | `inspect_prop` | focused | Examines the north security terminal for intercepted comm chatter while rushing the Jedi to the south hall. |
| `c06_royal_corporal` | Royalist Corporal | `guard_watch` | casual | Stands armed watch near the security terminal and offers to guide travelers through the palace. |

The 17 `do_not_touch` NPCs are six corpses (dead Vaklu soldiers c13–c15, dead royalist
soldiers c16–c18), the scripted General Vaklu (c00), Queen Talia (c04), Drexl Larva (c02),
the Sith Drexl Trainer (c19), Kiph (c07), Master Kavar (c03), and the four scripted Military
Droids Mk II (c09–c12) plus the non-humanoid Military Droid Mk I (c08).

## Flagged for Neon

- The six eligible corpses stay `do_not_touch` as bodies with no dialogue, exactly as in
  Batch 2. They are flagged here for Neon.
- The four Vaklu soldiers stand in two pairs about 1.8–1.9 m apart, with the pairs more than
  5 m from each other. The pairs use `tense` and `subdued` tones so no group of four shares
  one preset and tone within 5 m.
- Captain Kadron's `inspect_prop` is a judgment call. He is an officer giving orders, but he
  stands 3.2 m from the security terminal whose intercepted comm chatter he quotes, so
  examining the terminal fits his dialogue. Confidence is set to 0.75.
- No pairs or trios were formed. The Vaklu soldiers and the royalist pair all face away from
  each other, and the corpses have no dialogue to anchor a social grouping.
