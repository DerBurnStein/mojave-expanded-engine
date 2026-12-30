//! Which references may have moved: a list to walk in place of every loaded reference.
//!
//! The engine writes the poses of loose items back to the simulation, listens for their
//! knocks and keeps their drawn maps. Each such pass over all items costs the same whether
//! one of them moved or none [observed: example `resting_items`]. rapier knows the awake
//! bodies; this keeps the references they belong to until they are taken.
//!
//! - **What is noted.** At each [`PhysWorld::step`] every dynamic body that is awake at its
//!   start or its end, and those added, placed by hand or struck since the last step. A
//!   body that falls asleep in a step was awake at its start, so it is noted once more with
//!   the pose it rests at.
//! - **What is not.** A body put somewhere by hand is noted at the next step, not before
//!   it. A reference taken out of the world may still be on the list; it has no body then.
//! - **Off by default.** Nothing is kept until [`PhysWorld::follow_stirred`] asks for it,
//!   since a list nobody takes would only grow.

use crate::world::{Owner, PhysWorld};
use std::collections::BTreeSet;

impl PhysWorld {
    /// Keep the list from now on, or drop it. References already here are not on it.
    pub fn follow_stirred(&mut self, on: bool) {
        if on != self.stirred.is_some() {
            self.stirred = on.then(BTreeSet::new);
        }
    }

    /// The references (form ids, ascending) that may have moved since the last call (see
    /// the module notes); empty when they are not followed.
    pub fn take_stirred(&mut self) -> Vec<u32> {
        self.stirred.as_mut().map_or_else(Vec::new, |s| std::mem::take(s).into_iter().collect())
    }

    /// Note the bodies awake now, and those added or changed since the last step.
    pub(crate) fn note_stirred(&mut self) {
        let Some(stirred) = &mut self.stirred else { return };
        for h in self.w.islands.active_bodies().chain(self.new_bodies.iter().copied()).chain(self.struck.iter().copied()) {
            let Some(b) = self.w.bodies.get(h).filter(|b| b.is_dynamic()) else { continue };
            if let Some(Owner::Ref { form_id, .. }) = Owner::decode(b.user_data) {
                stirred.insert(form_id);
            }
        }
    }
}
