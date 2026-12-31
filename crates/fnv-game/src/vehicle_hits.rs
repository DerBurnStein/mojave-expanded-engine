//! What a code mod needs to throw a person over the hood of its vehicle, asked for by name
//! through `script.call` (docs/codemods/api-0.4.md, "Bodies and vehicles"): a push on one limb
//! of a body that lies or falls, where such a body is, and the shape of a vehicle.
//!
//! `Game::knock_down` throws the whole body with one velocity. With pushes at the shins, the
//! hips and the head in the same frame the velocity changes with height. The engine takes a
//! push once the ragdoll is in the world ([`Game::take_body_pushes`]), so one that comes with
//! the knock-down itself is not lost. Nothing here is saved, and without a call nothing here
//! changes anything.

use crate::game::Game;
use fnv_sim::FormId;
use std::collections::BTreeMap;

/// The most a push may change a limb's velocity by on one axis, game units a second: as much
/// as a knock-down's shove may be (`actor-control-v04.knock-down`).
pub const MAX_PUSH: f32 = 2000.0;
/// The most pushes kept at once; more are refused.
pub const MAX_PUSHES: usize = 256;
/// Frames a push waits for its body's ragdoll. After that there is none to come (the ground
/// under it is not loaded, or it is shown dead without one).
pub const PUSH_FRAMES: u8 = 30;
/// The most boxes of one vehicle's shape, and the most vehicles with a shape.
pub const MAX_BOXES: usize = 16;
pub const MAX_SHAPED: usize = 64;

/// A push on the limb of `actor`'s ragdoll nearest to `point` (game space; `None`: the pelvis),
/// which changes its velocity by `dv`, game units a second.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BodyPush {
    pub actor: FormId,
    pub point: Option<[f32; 3]>,
    pub dv: [f32; 3],
    /// Frames it has waited for the ragdoll.
    pub waited: u8,
}

/// One box of a vehicle's shape, in the vehicle's own game units (+X right, +Y forward, +Z up).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VehicleBox {
    pub centre: [f32; 3],
    pub half_extents: [f32; 3],
    /// Quaternion (x, y, z, w).
    pub rotation: [f32; 4],
    pub friction: f32,
}

#[derive(Debug, Default)]
pub struct VehicleHits {
    pushes: Vec<BodyPush>,
    /// Somebody asked for a body's place or pushed one: the engine writes them from now on.
    pub watched: bool,
    /// Where the fallen bodies are (the middle of the trunk, game space), as of the last frame.
    pub bodies: BTreeMap<FormId, [f32; 3]>,
    /// By vehicle key, the shape its vehicles get when they are made.
    shapes: BTreeMap<String, Vec<VehicleBox>>,
}

impl VehicleHits {
    /// A push the engine could not give yet waits for the next frame, [`PUSH_FRAMES`] at most.
    pub fn keep_push(&mut self, mut p: BodyPush) {
        p.waited += 1;
        if p.waited < PUSH_FRAMES {
            self.pushes.push(p);
        }
    }

    /// Whether a push waits, for `actor` or for anybody.
    pub fn push_waits(&self, actor: Option<FormId>) -> bool {
        self.pushes.iter().any(|p| actor.is_none_or(|a| p.actor == a))
    }

    pub fn shape(&self, key: &str) -> &[VehicleBox] {
        self.shapes.get(key).map_or(&[], Vec::as_slice)
    }

    /// Add a box to the shape of the vehicles `key`; how many it has now.
    pub fn add_box(&mut self, key: &str, b: VehicleBox) -> Result<usize, String> {
        if key.is_empty() || key.len() > 128 {
            return Err("the vehicle key must be 1 to 128 bytes".into());
        }
        if self.shapes.len() >= MAX_SHAPED && !self.shapes.contains_key(key) {
            return Err(format!("at most {MAX_SHAPED} vehicles can have a shape"));
        }
        let finite = |v: &[f32]| v.iter().all(|x| x.is_finite());
        if !finite(&b.centre) || !finite(&b.half_extents) || b.half_extents.iter().any(|h| *h <= 0.0) {
            return Err("the centre must be finite and the half extents above 0".into());
        }
        if !(0.0..=2.0).contains(&b.friction) {
            return Err("the friction must be in 0..=2".into());
        }
        if !finite(&b.rotation) || b.rotation.iter().map(|q| q * q).sum::<f32>() < 1e-6 {
            return Err("the rotation is no quaternion".into());
        }
        let shape = self.shapes.entry(key.to_string()).or_default();
        if shape.len() >= MAX_BOXES {
            return Err(format!("a vehicle's shape has at most {MAX_BOXES} boxes"));
        }
        shape.push(b);
        Ok(shape.len())
    }

    pub fn clear_shape(&mut self, key: &str) -> bool {
        self.shapes.remove(key).is_some()
    }
}

impl Game<'_> {
    /// Push one limb of `actor`'s body, if it is dead or lies knocked out, as it does from the
    /// call that knocks it down on. Whether the push was taken.
    pub fn push_body(&mut self, actor: FormId, point: Option<[f32; 3]>, dv: [f32; 3]) -> bool {
        self.other.vehicle_hits.watched = true;
        let lies = self.is_dead(actor) || self.knockout(actor).is_some_and(|k| k.lying());
        let hits = &mut self.other.vehicle_hits;
        if !lies || hits.pushes.len() >= MAX_PUSHES {
            return false;
        }
        hits.pushes.push(BodyPush { actor, point, dv, waited: 0 });
        true
    }

    /// The pushes that wait, for the engine; what it cannot give yet it hands back
    /// ([`VehicleHits::keep_push`]).
    pub fn take_body_pushes(&mut self) -> Vec<BodyPush> {
        std::mem::take(&mut self.other.vehicle_hits.pushes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_push_waits_for_its_ragdoll_for_a_while_only() {
        let mut hits = VehicleHits::default();
        let mut p = BodyPush { actor: FormId(0x10), point: None, dv: [0.0, 100.0, 0.0], waited: 0 };
        for _ in 1..PUSH_FRAMES {
            hits.keep_push(p);
            assert!(hits.push_waits(None) && hits.push_waits(Some(FormId(0x10))) && !hits.push_waits(Some(FormId(0x11))));
            p = hits.pushes.pop().unwrap();
        }
        hits.keep_push(p);
        assert!(!hits.push_waits(None));
    }

    #[test]
    fn a_shape_has_so_many_boxes_and_belongs_to_its_key() {
        let mut hits = VehicleHits::default();
        let b = VehicleBox { centre: [0.0; 3], half_extents: [10.0; 3], rotation: [0.0, 0.0, 0.0, 1.0], friction: 0.35 };
        for n in 1..=MAX_BOXES {
            assert_eq!(hits.add_box("jeep", b), Ok(n));
        }
        assert!(hits.add_box("jeep", b).is_err());
        for bad in [
            VehicleBox { half_extents: [1.0, -1.0, 1.0], ..b },
            VehicleBox { centre: [f32::INFINITY, 0.0, 0.0], ..b },
            VehicleBox { rotation: [0.0; 4], ..b },
            VehicleBox { friction: -0.1, ..b },
        ] {
            assert!(hits.add_box("truck", bad).is_err(), "{bad:?}");
        }
        assert!(hits.shape("truck").is_empty() && hits.add_box("", b).is_err());
        assert_eq!(hits.shape("jeep").len(), MAX_BOXES);
        assert!(hits.clear_shape("jeep") && !hits.clear_shape("jeep") && hits.shape("jeep").is_empty());
        for i in 0..MAX_SHAPED {
            hits.add_box(&format!("car{i}"), b).unwrap();
        }
        assert!(hits.add_box("one more", b).is_err() && hits.add_box("car0", b).is_ok());
    }
}
