# Progress — `305nar` (Nar Shaddaa - Jekk'Jekk Tarr Tunnels)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 43 |
| Active choreography assigned | 35 |
| `do_not_touch` | 8 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 305nar (43 assignments, 0 warnings)` |

### Active assignments

All thirty-four Ubese Bounty Hunters are GenoHaradan assassins on watch, so they all take
`guard_watch`. Their tones are spread across tense, focused, subdued, and casual so that no
two nearby hunters share a preset and tone.

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_genodisc` | Ubese Bounty Hunter | `guard_watch` | subdued | Keeps a calm, subdued watch in the tunnels. |
| `c01_genodisc` | Ubese Bounty Hunter | `guard_watch` | tense | Stands tensely on watch, waiting for the Exile. |
| `c02_genodisc` | Ubese Bounty Hunter | `guard_watch` | focused | Watches the tunnel with a focused, disciplined stance. |
| `c03_genodisc` | Ubese Bounty Hunter | `guard_watch` | subdued | Keeps a calm, subdued watch over the tunnel. |
| `c04_genodisc` | Ubese Bounty Hunter | `guard_watch` | tense | Stands tensely near Visquis, ready for the confrontation. |
| `c05_genodisc` | Ubese Bounty Hunter | `guard_watch` | casual | Waits with a relaxed air while the ambush is set. |
| `c06_genodisc` | Ubese Bounty Hunter | `guard_watch` | tense | Keeps a tense watch, alert for movement. |
| `c07_genodisc` | Ubese Bounty Hunter | `guard_watch` | focused | Watches the junction with a focused gaze. |
| `c08_genodisc` | Ubese Bounty Hunter | `guard_watch` | casual | Stands a casual watch beside the locker. |
| `c09_genodisc` | Ubese Bounty Hunter | `guard_watch` | tense | Keeps a tense watch in the tunnel. |
| `c10_genodisc` | Ubese Bounty Hunter | `guard_watch` | focused | Watches the tunnel with a focused, ready stance. |
| `c11_genodisc` | Ubese Bounty Hunter | `guard_watch` | subdued | Keeps a subdued watch near the locker. |
| `c12_genodisc` | Ubese Bounty Hunter | `guard_watch` | tense | Covers the approach from the alarm post. |
| `c13_genodisc` | Ubese Bounty Hunter | `guard_watch` | focused | Watches the tunnel with a focused, disciplined air. |
| `c14_genodisc` | Ubese Bounty Hunter | `guard_watch` | tense | Stands tensely on watch with his partner. |
| `c15_genodisc` | Ubese Bounty Hunter | `guard_watch` | focused | Keeps a focused watch beside his fellow hunter. |
| `c16_genodisc` | Ubese Bounty Hunter | `guard_watch` | subdued | Keeps a subdued watch in the tunnel passage. |
| `c17_genodisc` | Ubese Bounty Hunter | `guard_watch` | tense | Stands tensely on watch beside the other hunter. |
| `c18_genodisc` | Ubese Bounty Hunter | `guard_watch` | focused | Watches the tunnel with a focused stance. |
| `c19_genodisc` | Ubese Bounty Hunter | `guard_watch` | casual | Waits with a casual, patient air in the tunnel. |
| `c20_genodisc` | Ubese Bounty Hunter | `guard_watch` | tense | Keeps a tense watch, alert for the Exile. |
| `c21_genodisc` | Ubese Bounty Hunter | `guard_watch` | subdued | Stands a subdued watch beside the other hunter. |
| `c22_genodisc` | Ubese Bounty Hunter | `guard_watch` | subdued | Keeps a calm, subdued watch in the tunnel. |
| `c23_genodisc` | Ubese Bounty Hunter | `guard_watch` | focused | Watches the passage with a focused, ready gaze. |
| `c24_genodisc` | Ubese Bounty Hunter | `guard_watch` | focused | Stands a focused watch with his partner. |
| `c25_genodisc` | Ubese Bounty Hunter | `guard_watch` | subdued | Keeps a subdued watch beside the other hunter. |
| `c26_genodisc` | Ubese Bounty Hunter | `guard_watch` | focused | Watches the tunnel with a focused stance. |
| `c27_genodisc` | Ubese Bounty Hunter | `guard_watch` | tense | Stands tensely on watch in the tunnel. |
| `c28_genodisc` | Ubese Bounty Hunter | `guard_watch` | tense | Keeps a tense watch near the shelf. |
| `c29_genodisc` | Ubese Bounty Hunter | `guard_watch` | focused | Watches the tunnel with a focused, disciplined air. |
| `c30_genodisc` | Ubese Bounty Hunter | `guard_watch` | focused | Stands a focused watch in the tunnel passage. |
| `c31_genodisc` | Ubese Bounty Hunter | `guard_watch` | subdued | Keeps a subdued watch beside the other hunter. |
| `c40_ubh305alarm1` | Ubese Bounty Hunter (Alarm 1) | `guard_watch` | subdued | Keeps a subdued watch covering the tunnel approach. |
| `c41_ubh305alarm2` | Ubese Bounty Hunter (Alarm 2) | `guard_watch` | tense | Stands tensely on watch at the alarm post. |
| `c42_visquis` | Visquis | `guard_watch` | focused | The GenoHaradan boss stands a focused watch over the tunnels. |

## Flagged for Neon

- This module is almost entirely one role: the GenoHaradan ambush force. Thirty-four Ubese
  Bounty Hunters and their boss Visquis all take `guard_watch`. No pairs or trios were formed
  because the hunters stand "away" from each other (facing away, not facing) and are assassins
  lying in wait rather than conversing.
- Visquis (a Quarren crime boss, not tagged armed) gets `guard_watch` as the posted leader of
  the ambush. He is a boss rather than a rank-and-file guard, so this is an edge case; the
  fallback would be `casual_idle_variety` if Neon prefers.
- The six Kath Hounds are beasts (`[NON-HUMANOID]`) and stay `do_not_touch`. They are not
  shopkeepers or hosts, so they do not earn the non-humanoid exception.
- Mira and Hanharr are `[LOCK:SCRIPTED]` (both change faction) and stay `do_not_touch`; the
  engine drives their movement and faction change.
- Tone variety across the hunters uses four tones (tense, focused, subdued, casual) so no two
  nearby hunters share the same preset and tone, keeping the crowd uniformity rule clear.
