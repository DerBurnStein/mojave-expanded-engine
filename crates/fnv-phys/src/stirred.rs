//! Which references may have moved: a list to walk in place of every loaded reference.
//!
//! The engine writes the poses of loose items back to the simulation, listens for their
//! knocks and keeps their drawn maps. Each such pass over all items costs the same whether
//! one of them moved or none [observed: example `resting_items`]. rapier knows the awake
//! bodies; this keeps the references they belong to until they are taken.
//!
//! - **Readers.** Each system that asks has a name and a list of its own, so none takes
//!   what another still needs, in whatever order and however often they ask [design].
//! - **The first time a reader asks** it is told to walk everything (`None`): what was here
//!   before is on no list. So it is in a world that took another's place.
//! - **What is noted.** At each [`PhysWorld::step`] every dynamic body that is awake at its
//!   start or its end, and those added, placed by hand or struck since the last step. A
//!   body that falls asleep in a step was awake at its start, so it is noted once more with
//!   the pose it rests at. Asking notes them too, so a body put somewhere between two steps
//!   is told of before the next.
//! - **What is not.** A reference taken out of the world may still be on a list; it has no
//!   body then. Nothing is kept while nobody has asked.

use crate::world::{Owner, PhysWorld};
use std::collections::BTreeMap;

/// Form ids with repeats, sorted out when taken or when the repeats have doubled the list.
#[derive(Debug, Clone, Default)]
struct Names {
    ids: Vec<u32>,
    /// How many there were when the repeats were last sorted out.
    distinct: usize,
}

/// Repeats are not sorted out below this many: a list this short costs nothing [design].
const SHORT: usize = 1024;

impl Names {
    fn add(&mut self, ids: impl IntoIterator<Item = u32>) {
        self.ids.extend(ids);
        if self.ids.len() > SHORT.max(self.distinct * 2) {
            self.tidy();
        }
    }

    fn tidy(&mut self) {
        self.ids.sort_unstable();
        self.ids.dedup();
        self.distinct = self.ids.len();
    }

    fn take(&mut self) -> Vec<u32> {
        self.tidy();
        self.distinct = 0;
        std::mem::take(&mut self.ids)
    }
}

/// The lists ([module notes](self)).
#[derive(Debug, Clone, Default)]
pub(crate) struct Stirred {
    /// Noted since any reader last asked.
    fresh: Names,
    /// What each reader has not taken yet.
    readers: BTreeMap<&'static str, Names>,
}

impl Stirred {
    /// Note one reference by its number (nothing while nobody has asked).
    pub(crate) fn note(&mut self, form_id: u32) {
        if !self.readers.is_empty() {
            self.fresh.add([form_id]);
        }
    }
}

impl PhysWorld {
    /// The references (form ids, ascending) that may have moved since `reader` last asked
    /// (see the module notes). `None` the first time: walk them all.
    pub fn take_stirred(&mut self, reader: &'static str) -> Option<Vec<u32>> {
        self.note_stirred();
        let s = &mut self.stirred;
        let fresh = s.fresh.take();
        for list in s.readers.values_mut() {
            list.add(fresh.iter().copied());
        }
        match s.readers.get_mut(reader) {
            Some(list) => Some(list.take()),
            None => {
                s.readers.insert(reader, Names::default());
                None
            }
        }
    }

    /// Keep no list for `reader` any more; when it asks again it is told to walk them all.
    pub fn forget_stirred(&mut self, reader: &str) {
        self.stirred.readers.remove(reader);
    }

    /// Note the bodies awake now, and those added or changed since the last step.
    pub(crate) fn note_stirred(&mut self) {
        if self.stirred.readers.is_empty() {
            return;
        }
        let bodies = &self.w.bodies;
        let changed = self.new_bodies.iter().chain(&self.struck).copied();
        self.stirred.fresh.add(self.w.islands.active_bodies().chain(changed).filter_map(|h| {
            let b = bodies.get(h).filter(|b| b.is_dynamic())?;
            match Owner::decode(b.user_data) {
                Some(Owner::Ref { form_id, .. }) => Some(form_id),
                _ => None,
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeats_are_sorted_out_before_they_pile_up() {
        let mut n = Names::default();
        for _ in 0..100 {
            n.add((0..600).rev());
        }
        assert!(n.ids.len() <= SHORT + 600, "{}", n.ids.len());
        assert_eq!(n.take(), (0..600).collect::<Vec<_>>());
        assert!(n.take().is_empty());
    }
}
