//! A mod for the probes' crowded sessions. It has one component of 32 bytes
//! that all players see, and it changes every character's bytes at every
//! tick. With many characters each snapshot takes several datagrams.

use sim::hooks::{
    ComponentDescriptor, ComponentRowMut, ComponentSize, ComponentSync, ComponentTick, HookKey,
    Hooks, ModHooks, StatDelta,
};
use sim::{SimRng, SimWorld};

/// The bytes the mod keeps of each character.
const ROW: usize = 32;
const KEY: HookKey = HookKey {
    priority: 0,
    mod_index: 0,
    entry: 0,
};

/// The crowd's mod.
pub struct ChurnMod([ComponentDescriptor; 1]);

impl Default for ChurnMod {
    fn default() -> Self {
        ChurnMod([ComponentDescriptor {
            mod_id: "probe-churn".into(),
            component_id: "state".into(),
            size: ComponentSize::Fixed(ROW as u16),
            sync: ComponentSync::AllPeers,
            mod_index: KEY.mod_index,
            local_index: 0,
        }])
    }
}

impl ChurnMod {
    /// Gives every character in `world` its row.
    pub fn seed(world: &mut SimWorld) {
        for entity in &world.snapshot().entities {
            world
                .mod_components_mut()
                .set(0, entity.id, vec![entity.id.0 as u8; ROW]);
        }
    }
}

impl ModHooks for ChurnMod {
    fn hooks(&self) -> Hooks {
        let mut hooks = Hooks {
            components: self.0.to_vec(),
            ..Hooks::default()
        };
        // The list is empty, so the key is free.
        let _ = hooks.component_tick.insert(KEY, Box::new(Churn));
        hooks
    }

    fn digest(&self) -> [u8; 32] {
        [0x43; 32]
    }

    fn components(&self) -> &[ComponentDescriptor] {
        &self.0
    }
}

struct Churn;

impl ComponentTick for Churn {
    fn tick_component(
        &self,
        now_ms: u64,
        _dt_ms: u32,
        _comp_index: u16,
        _stride: u16,
        rows: &mut [ComponentRowMut],
        _deltas: &mut [StatDelta],
    ) {
        for row in rows {
            let mut rng = SimRng::new(now_ms, u64::from(row.entity));
            for byte in &mut row.bytes {
                *byte = rng.below(256) as u8;
            }
        }
    }
}
