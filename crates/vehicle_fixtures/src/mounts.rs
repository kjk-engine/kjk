//! What the checks in `vehicle_probes::mounts` and in other crates begin with.

use super::*;
use vehicle_api::Riding;

impl Drive {
    pub fn pace(&mut self) -> Result<f32, String> {
        let body = self.body()?.body;
        Ok(length([body.vel[0], body.vel[1], 0.0]))
    }

    pub fn breath(&mut self) -> Result<Riding, String> {
        Ok(Riding::read(&self.body()?.model))
    }
}
