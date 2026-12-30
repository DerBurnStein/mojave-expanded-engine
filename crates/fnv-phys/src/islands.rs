//! rapier's island bookkeeping kept whole between steps.
//!
//! rapier puts bodies to sleep by island: every body linked to another by a touching contact
//! or a joint shares its island (its *persistent island*), and an island sleeps or wakes
//! whole. The awake bodies all sit in one set, each sleeping island in a set of its own
//! [documented: rapier3d 0.36.1 `dynamics/island_manager`, `sleep.rs` `wake_up`
//! "waking any body of a sleeping island wakes the whole island"].
//!
//! A query between two steps brings the broad phase up to date first
//! ([`PhysWorld::update_queries`]) via a zero-length `PhysicsPipeline::step` (`dt = 0.0`)
//! [documented: rapier3d 0.36.1 `pipeline/physics_pipeline/substep.rs` `step_inner`], which
//! applies pending user changes to the island manager before computing contacts without
//! integrating time or forces. Historically this used `CollisionPipeline::step`, which
//! dropped pending changes without telling the island manager so a woken or fixed body could
//! split an island and crash rapier [observed: the owner's crash of 2026-11-11 after a VATS
//! kill, `extract_sleeping_sub_island`, island.rs:54; tests/islands.rs
//! `a_sleeping_corpse_struck_before_a_query_wakes_whole`]. [`PhysWorld::repair_islands`]
//! remains after every refresh as a safety net so any split island is put right immediately.

use crate::world::{Owner, PhysWorld};
use rapier3d::prelude::*;
use std::collections::{HashMap, HashSet};

impl PhysWorld {
    /// After a query's refresh (see the module notes): every island that has a body in
    /// the awake set, or a body awake but outside it, is woken whole, and a fixed body
    /// still listed in an island has its type told again, so the next step takes it out.
    /// Returns the bodies repaired.
    pub(crate) fn repair_islands(&mut self) -> usize {
        repair(&mut self.w.bodies, &mut self.w.islands)
    }

    /// rapier's island bookkeeping, checked from outside (tests and diagnostics): no fixed
    /// body is an island's member, no awake body is outside the awake set, and every island
    /// lies wholly in the awake set or wholly out of it (see the module notes). Returns the
    /// first fault found, as text; `None` when whole.
    #[doc(hidden)]
    pub fn island_split(&self) -> Option<String> {
        let (bodies, islands) = (&self.w.bodies, &self.w.islands);
        let awake: HashSet<RigidBodyHandle> = islands.active_bodies().collect();
        let owner = |h: RigidBodyHandle| bodies.get(h).and_then(|b| Owner::decode(b.user_data));
        let mut seen: HashMap<u32, (Option<RigidBodyHandle>, Option<RigidBodyHandle>)> = HashMap::new();
        for (h, b) in bodies.iter() {
            if !b.is_enabled() {
                continue;
            }
            let Some(id) = islands.persistent_island_of(bodies, h) else { continue };
            if b.is_fixed() {
                return Some(format!("island {id}: fixed body {h:?} {:?} is a member", owner(h)));
            }
            let e = seen.entry(id).or_default();
            if awake.contains(&h) {
                e.0.get_or_insert(h);
            } else if !b.is_sleeping() {
                return Some(format!("island {id}: {h:?} {:?} awake but outside the awake set, never simulated", owner(h)));
            } else {
                e.1.get_or_insert(h);
            }
            if let (Some(a), Some(s)) = *e {
                return Some(format!(
                    "island {id}: {a:?} {:?} awake, {s:?} {:?} in a sleeping set (asleep {})",
                    owner(a),
                    owner(s),
                    bodies[s].is_sleeping()
                ));
            }
        }
        None
    }
}

/// [`PhysWorld::repair_islands`]. It runs after every refresh and looks at every body, most
/// of them asleep or fixed and in order, so the pass over them only compares numbers: marks
/// in flat lists by body and island index, and only bodies that may need a repair are noted
/// [design: with hash sets over all bodies this was most of a refresh, example
/// `resting_items`].
fn repair(bodies: &mut RigidBodySet, islands: &mut IslandManager) -> usize {
    fn mark(list: &mut Vec<bool>, i: u32) {
        let i = i as usize;
        if i >= list.len() {
            list.resize(i + 1, false);
        }
        list[i] = true;
    }
    let marked = |list: &[bool], i: u32| list.get(i as usize).copied().unwrap_or(false);
    // By body index, the generation of the awake one there; islands with an awake body.
    let mut awake: Vec<Option<u32>> = Vec::new();
    let mut lit: Vec<bool> = Vec::new();
    for h in islands.active_bodies() {
        let (i, generation) = h.into_raw_parts();
        let i = i as usize;
        if i >= awake.len() {
            awake.resize(i + 1, None);
        }
        awake[i] = Some(generation);
        if bodies.get(h).is_some_and(|b| b.is_enabled() && !b.is_fixed()) {
            if let Some(island) = islands.persistent_island_of(bodies, h) {
                mark(&mut lit, island);
            }
        }
    }
    let in_awake_set = |h: RigidBodyHandle| {
        let (i, generation) = h.into_raw_parts();
        awake.get(i as usize).copied().flatten() == Some(generation)
    };
    // Members of a lit island outside the awake set, and bodies awake outside it.
    let mut outside: Vec<(RigidBodyHandle, u32)> = Vec::new();
    let mut fixed_members: Vec<RigidBodyHandle> = Vec::new();
    let mut stray: Vec<bool> = Vec::new();
    for (h, b) in bodies.iter() {
        if !b.is_enabled() {
            continue;
        }
        // Not registered yet (added since the last step): the next step does that.
        let Some(island) = islands.persistent_island_of(bodies, h) else { continue };
        if b.is_fixed() {
            fixed_members.push(h);
        } else if !b.is_sleeping() {
            if !in_awake_set(h) {
                mark(&mut stray, island);
                outside.push((h, island));
            }
        } else if marked(&lit, island) && !in_awake_set(h) {
            outside.push((h, island));
        }
    }
    // Waking a stray body wakes its island, so the island's other members, passed over above
    // as asleep, are looked at again after it, in the order of the body set.
    if !stray.is_empty() {
        outside = bodies
            .iter()
            .filter(|(h, b)| b.is_enabled() && !b.is_fixed() && !in_awake_set(*h))
            .filter_map(|(h, _)| Some((h, islands.persistent_island_of(bodies, h)?)))
            .filter(|&(_, island)| marked(&lit, island) || marked(&stray, island))
            .collect();
    }
    let mut repaired = 0;
    for (h, island) in outside {
        let awake_body = bodies.get(h).is_some_and(|b| !b.is_sleeping());
        if awake_body || marked(&lit, island) {
            islands.wake_up(bodies, h, false);
            repaired += 1;
        }
    }
    for h in fixed_members {
        if let Some(b) = bodies.get_mut(h) {
            b.set_body_type(RigidBodyType::KinematicPositionBased, false);
            b.set_body_type(RigidBodyType::Fixed, false);
            repaired += 1;
        }
    }
    repaired
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The plain form of [`repair`], with hash sets over all bodies: what it must equal.
    fn repair_plainly(bodies: &mut RigidBodySet, islands: &mut IslandManager) -> usize {
        let awake: HashSet<RigidBodyHandle> = islands.active_bodies().collect();
        // Islands with a body in the awake set, and the members outside it.
        let mut lit: HashSet<u32> = HashSet::new();
        let mut outside: Vec<(RigidBodyHandle, u32)> = Vec::new();
        let mut fixed_members: Vec<RigidBodyHandle> = Vec::new();
        for (h, b) in bodies.iter() {
            if !b.is_enabled() {
                continue;
            }
            let island = islands.persistent_island_of(bodies, h);
            if b.is_fixed() {
                if island.is_some() {
                    fixed_members.push(h);
                }
                continue;
            }
            // Not registered yet (added since the last step): the next step does that.
            let Some(island) = island else { continue };
            if awake.contains(&h) {
                lit.insert(island);
            } else {
                outside.push((h, island));
            }
        }
        let mut repaired = 0;
        for (h, island) in outside {
            let awake_body = bodies.get(h).is_some_and(|b| !b.is_sleeping());
            if awake_body || lit.contains(&island) {
                islands.wake_up(bodies, h, false);
                repaired += 1;
            }
        }
        for h in fixed_members {
            if let Some(b) = bodies.get_mut(h) {
                b.set_body_type(RigidBodyType::KinematicPositionBased, false);
                b.set_body_type(RigidBodyType::Fixed, false);
                repaired += 1;
            }
        }
        repaired
    }

    /// What a step reads of the bodies and islands after a repair.
    fn state(bodies: &RigidBodySet, islands: &IslandManager) -> (Vec<RigidBodyHandle>, Vec<String>) {
        let one = |(h, b): (RigidBodyHandle, &RigidBody)| {
            format!("{h:?} {:?} asleep {} island {:?} {:?}", b.body_type(), b.is_sleeping(), islands.persistent_island_of(bodies, h), b.activation())
        };
        (islands.active_bodies().collect(), bodies.iter().map(one).collect())
    }

    #[test]
    fn repairs_what_the_plain_form_repairs() {
        let mut seed = 7u32;
        let mut random = |n: usize| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as usize % n
        };
        let (mut repairs, mut strays, mut fixed) = (0, 0, 0);
        for _ in 0..12 {
            let mut w = PhysicsWorld::default();
            w.insert_collider(ColliderBuilder::cuboid(50.0, 50.0, 0.5).translation(Vector::new(0.0, 0.0, -0.5)), None);
            w.gravity = Vector::new(0.0, 0.0, -9.81);
            // Stacks of one to four boxes; a stack is an island.
            let mut boxes = Vec::new();
            for stack in 0..12 {
                for level in 0..=random(4) {
                    let at = Vector::new(stack as f32 * 2.0, 0.0, 0.25 + 0.5 * level as f32);
                    boxes.push(w.insert(RigidBodyBuilder::dynamic().translation(at), ColliderBuilder::cuboid(0.25, 0.25, 0.25)).0);
                }
            }
            for _ in 0..random(240) {
                w.step();
            }
            for _ in 0..6 {
                // Changes the islands have not been told of.
                for _ in 0..random(5) {
                    let h = boxes[random(boxes.len())];
                    let b = &mut w.bodies[h];
                    match random(4) {
                        0 => b.sleep(),
                        1 => b.wake_up(true),
                        2 => b.set_body_type(RigidBodyType::Fixed, false),
                        _ => b.set_enabled(!b.is_enabled()),
                    }
                }
                let (mut bodies, mut islands) = (w.bodies.clone(), w.islands.clone());
                strays += usize::from(bodies.iter().any(|(h, b)| !b.is_fixed() && !b.is_sleeping() && !islands.active_bodies().any(|a| a == h)));
                fixed += usize::from(bodies.iter().any(|(h, b)| b.is_fixed() && islands.persistent_island_of(&bodies, h).is_some()));
                let plain = repair_plainly(&mut bodies, &mut islands);
                assert_eq!(repair(&mut w.bodies, &mut w.islands), plain);
                assert_eq!(state(&w.bodies, &w.islands), state(&bodies, &islands));
                repairs += plain;
                for _ in 0..random(90) {
                    w.step();
                }
            }
        }
        // The cases of interest did occur.
        assert!(repairs > 20 && strays > 5 && fixed > 5, "{repairs} repairs, {strays} strays, {fixed} fixed members");
    }

    /// Both forms in turn on the same world, so that a busy machine slows both:
    /// `cargo test --release -p fnv-phys --lib -- --ignored --nocapture time_of_a_repair`.
    #[test]
    #[ignore = "a measurement"]
    fn time_of_a_repair() {
        for n in [1_000usize, 5_000, 20_000] {
            let mut w = PhysicsWorld::default();
            for i in 0..n {
                let at = Vector::new((i % 150) as f32, (i / 150) as f32, 0.0);
                w.insert(RigidBodyBuilder::dynamic().translation(at).sleeping(true), ColliderBuilder::cuboid(0.1, 0.1, 0.1));
            }
            for _ in 0..5 {
                w.step();
            }
            let mut took = [Vec::new(), Vec::new()];
            for i in 0..400 {
                let t = std::time::Instant::now();
                let done = if i % 2 == 0 { repair_plainly(&mut w.bodies, &mut w.islands) } else { repair(&mut w.bodies, &mut w.islands) };
                took[i % 2].push(t.elapsed().as_secs_f64() * 1e3);
                assert_eq!(done, 0);
            }
            took.iter_mut().for_each(|t| t.sort_by(f64::total_cmp));
            let [plain, flat] = took.map(|t| (t[t.len() / 2], t[0]));
            println!("{n} asleep: plain {:.3} ms (best {:.3}), flat {:.3} ms (best {:.3})", plain.0, plain.1, flat.0, flat.1);
        }
    }
}
