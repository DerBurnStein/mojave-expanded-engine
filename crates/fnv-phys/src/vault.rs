//! A way over a low obstacle, or up onto it, for a character that walks against it
//! [design: `docs/design/player-body.md` §1.4a.6; the original has no such movement].
//!
//! The search only reads the world: rays forward find the face, rays down behind it its
//! top and its depth, and the character's own shape is then tried at every station of the
//! way (up in front of the face, across at the top, down behind). What it returns is a path
//! the caller moves the character along ([`VaultWay::at`]); nothing is moved here.

use crate::character::Character;
use crate::world::{Filter, PhysWorld, Queries};

/// What may be climbed. Lengths in game units above the character's feet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VaultRules {
    /// The lowest top worth a climb: anything lower is a step or a hop.
    pub min_height: f32,
    /// The highest top: the chest of a standing person.
    pub max_height: f32,
    /// How far in front of the character's own edge the face may be.
    pub reach: f32,
    /// The deepest obstacle that is crossed in one movement; a deeper one is climbed onto.
    pub over_depth: f32,
    /// How far below the start the ground behind may lie.
    pub max_drop: f32,
}

impl Default for VaultRules {
    /// [design] 34 is the highest stair a character walks up by itself
    /// ([`crate::CharacterParams::stair_step_height`]); 92 of 128.9 is the chest.
    fn default() -> VaultRules {
        VaultRules { min_height: 34.0, max_height: 92.0, reach: 26.0, over_depth: 56.0, max_drop: 90.0 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultKind {
    /// Across, to the air just behind it: the fall to the ground is the character's own.
    Over,
    /// Up, to stand on top.
    Onto,
}

/// A way found by [`PhysWorld::find_vault`], clear for the character's own shape.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VaultWay {
    pub kind: VaultKind,
    pub from: [f32; 3],
    /// Feet at the end: on top ([`VaultKind::Onto`]), or as high as the top behind it.
    pub to: [f32; 3],
    /// The feet's height while crossing.
    pub lip: f32,
    /// Ground distance from the start to where the character touches the face.
    pub face: f32,
}

/// Rays forward every this many units of height [design: a rail of 6 is not missed].
const FACE_STEP: f32 = 6.0;
/// Rays down behind the face every this many units.
const TOP_STEP: f32 = 6.0;
/// A face leans at most this far from the character's direction (cosine of 50 degrees).
const FACING: f32 = 0.64;
/// A surface this much nearer below the face is a step in front of it: stairs, walked up.
const STEP_BEFORE: f32 = 8.0;
/// Room left between the feet and the top while crossing.
const OVER_TOP: f32 = 3.0;
/// How much higher each further try to cross is.
const HIGHER: f32 = 6.0;
/// The share of the time the body rises in front of the face.
const RISE: f32 = 0.45;

impl VaultWay {
    /// How far the top is above the start.
    pub fn height(&self) -> f32 {
        self.lip - self.from[2]
    }

    pub fn length(&self) -> f32 {
        (self.to[0] - self.from[0]).hypot(self.to[1] - self.from[1])
    }

    /// Seconds the movement takes [design: 0.45 s to be past a knee-high wall, 0.85 s to
    /// stand on a chest-high one].
    pub fn secs(&self) -> f32 {
        let h = (self.height() / 92.0).clamp(0.0, 1.0);
        match self.kind {
            VaultKind::Over => 0.38 + 0.20 * h,
            VaultKind::Onto => 0.40 + 0.45 * h,
        }
    }

    /// The ground velocity at the end, units a second: across a wall the pace is kept, on
    /// top of something the body has nearly come to rest.
    pub fn leaves_at(&self) -> [f32; 2] {
        let len = self.length().max(1e-3);
        let pace = (len - self.face.min(len)) / ((1.0 - RISE) * self.secs());
        let keep = match self.kind {
            VaultKind::Over => 1.0,
            VaultKind::Onto => 0.4,
        };
        [0, 1].map(|i| (self.to[i] - self.from[i]) / len * pace * keep)
    }

    /// The feet at the share `t` (0 to 1) of the movement. The body first rises in front of
    /// the face, so its shape meets the edge nowhere, then goes across.
    pub fn at(&self, t: f32) -> [f32; 3] {
        if t <= 0.0 {
            return self.from;
        }
        if t >= 1.0 {
            return self.to;
        }
        let len = self.length().max(1e-3);
        let ease = |x: f32| x * x * (3.0 - 2.0 * x);
        let (along, z);
        if t < RISE {
            let r = t / RISE;
            along = self.face.min(len) * r;
            z = self.from[2] + self.height() * (r * std::f32::consts::FRAC_PI_2).sin();
        } else {
            let r = (t - RISE) / (1.0 - RISE);
            along = self.face.min(len) + (len - self.face.min(len)) * r;
            z = self.lip + (self.to[2] - self.lip) * ease(r);
        }
        let share = along / len;
        [self.from[0] + (self.to[0] - self.from[0]) * share, self.from[1] + (self.to[1] - self.from[1]) * share, z]
    }
}

impl PhysWorld {
    /// The way `c` could vault in the direction `forward` (ground plane) from where it
    /// stands, or `None`: nothing there, too high or too low, a slope or stairs, no ground
    /// behind, or no room for its shape anywhere along. Loose things and actors are nothing
    /// to climb, but an actor in the way is in the way.
    pub fn find_vault(&mut self, c: &Character, forward: [f32; 2], rules: &VaultRules) -> Option<VaultWay> {
        self.find_vault_or_why(c, forward, rules).ok()
    }

    /// [`PhysWorld::find_vault`], with what there is against it when there is no way.
    pub fn find_vault_or_why(&mut self, c: &Character, forward: [f32; 2], rules: &VaultRules) -> Result<VaultWay, &'static str> {
        let len = forward[0].hypot(forward[1]);
        if !len.is_finite() || len < 1e-4 || !c.feet.iter().all(|v| v.is_finite()) || rules.max_height <= rules.min_height {
            return Err("no direction");
        }
        let dir = [forward[0] / len, forward[1] / len];
        let filter = Filter { exclude: vec![c.key()], exclude_layers: c.ignore_layers, no_dynamic: true, no_actors: true, ..Default::default() };
        Search { c, dir, rules, filter, q: self.queries() }.run()
    }
}

struct Search<'a, 'w> {
    c: &'a Character,
    dir: [f32; 2],
    rules: &'a VaultRules,
    filter: Filter,
    q: Queries<'w>,
}

impl Search<'_, '_> {
    /// The point `along` the way, `up` above the feet.
    fn point(&self, along: f32, up: f32) -> [f32; 3] {
        let f = self.c.feet;
        [f[0] + self.dir[0] * along, f[1] + self.dir[1] * along, f[2] + up]
    }

    /// Distance to what a ray forward meets `up` above the feet, and its normal.
    fn ahead(&self, up: f32, reach: f32) -> Option<(f32, [f32; 3])> {
        let hit = self.q.ray(self.point(0.0, up), [self.dir[0], self.dir[1], 0.0], reach, &self.filter)?;
        Some((hit.distance, hit.normal))
    }

    /// The first surface below `from_up`, `along` the way: its height over the feet, how
    /// far a character's feet rest above it, and whether one can stand on its slope.
    fn below(&self, along: f32, from_up: f32, to_up: f32) -> Option<(f32, f32, bool)> {
        let hit = self.q.ray(self.point(along, from_up), [0.0, 0.0, -1.0], from_up - to_up, &self.filter)?;
        let p = &self.c.params;
        let walkable = hit.normal[2] >= p.max_slope_deg.to_radians().cos();
        Some((hit.point[2] - self.c.feet[2], p.rest_gap(hit.shell), walkable))
    }

    /// Whether the character's shape has room with its feet there.
    fn room(&self, along: f32, up: f32) -> bool {
        self.q.character_overlap(self.c, self.point(along, up)).is_empty()
    }

    /// A walkable place to put the feet `along` the way, no lower than `lowest`, looked for
    /// from `from_up` down; a little above the surface where uneven ground needs it.
    fn stand(&self, along: f32, from_up: f32, lowest: f32) -> Option<f32> {
        let (up, gap, walkable) = self.below(along, from_up, lowest)?;
        if !walkable {
            return None;
        }
        [0.0, 2.0, 6.0].into_iter().map(|lift| up + gap + lift).find(|&u| self.room(along, u))
    }

    /// Whether the shape passes from `a` to `b` along the way at the height `up`.
    fn clear_across(&self, a: f32, b: f32, up: f32) -> bool {
        let n = ((b - a) / (self.c.params.radius * 0.7)).ceil().max(1.0) as usize;
        (0..=n).all(|i| self.room(a + (b - a) * i as f32 / n as f32, up))
    }

    /// Whether it passes from the height `a` up to `b` above the point `along`.
    fn clear_up(&self, along: f32, a: f32, b: f32) -> bool {
        let n = ((b - a) / (self.c.params.height * 0.5)).ceil().max(1.0) as usize;
        (1..=n).all(|i| self.room(along, a + (b - a) * i as f32 / n as f32))
    }

    fn run(&self) -> Result<VaultWay, &'static str> {
        let (r, radius) = (self.rules, self.c.params.radius);
        let far = radius + r.reach;
        let walkable = self.c.params.max_slope_deg.to_radians().cos();
        // The face: the nearest steep thing between the lowest and the highest top, turned
        // towards the character.
        let steps = ((r.max_height - r.min_height) / FACE_STEP).floor() as usize;
        let mut face: Option<(f32, [f32; 3])> = None;
        let mut highest = 0.0f32;
        for i in 0..=steps {
            let up = r.min_height - 2.0 + i as f32 * FACE_STEP;
            let Some((d, n)) = self.ahead(up, far) else { continue };
            if n[2] >= walkable {
                return Err("a slope");
            }
            highest = up;
            if face.is_none_or(|f| d < f.0) {
                face = Some((d, n));
            }
        }
        let (front, normal) = face.ok_or("nothing in front")?;
        let across = -(normal[0] * self.dir[0] + normal[1] * self.dir[1]);
        if across < FACING * normal[0].hypot(normal[1]) {
            return Err("not faced");
        }
        // Stairs are walked up: their lower steps stand in front of the one met.
        if self.ahead(8.0, far).is_some_and(|(d, _)| d < front - STEP_BEFORE) {
            return Err("stairs");
        }
        // Higher than the highest top just behind the face: a wall.
        if self.ahead(r.max_height + 2.0, front + radius).is_some() {
            return Err("too high");
        }
        // The top along the depth, from above. A rail or a sheet too thin for a ray down
        // still has the height the rays forward met it at.
        let sky = r.max_height + 2.0;
        let mut top = highest + FACE_STEP * 0.5;
        let mut back = front + 2.0;
        let stations = ((r.over_depth + TOP_STEP) / TOP_STEP).ceil() as usize;
        let mut deep = true;
        for i in 0..=stations {
            let along = front + 1.0 + i as f32 * TOP_STEP;
            let up = self.below(along, sky, 0.0).map_or(0.0, |b| b.0);
            if up < r.min_height * 0.5 {
                // Two in a row are the ground behind; one can be a gap between boards.
                if self.below(along + TOP_STEP, sky, 0.0).is_none_or(|b| b.0 < r.min_height * 0.5) {
                    // Its back edge lies somewhere before this station.
                    (deep, back) = (false, along);
                    break;
                }
            }
            back = along;
            top = top.max(up);
        }
        if top < r.min_height || top > r.max_height {
            return Err("its top is too low or too high");
        }
        let touch = (front - radius - self.c.params.skin).max(0.0);
        let lip = top + OVER_TOP;
        if !self.clear_up(0.0, 0.0, lip) {
            return Err("no room above");
        }
        let from = self.c.feet;
        let way = |kind, along: f32, up: f32| VaultWay { kind, from, to: self.point(along, up), lip: from[2] + lip, face: touch };
        let mut against = if deep { "no place to stand on top" } else { "no room across" };
        if !deep {
            // Past the edge with the whole body, and a little room more to come down in.
            let (end, ground) = (back + radius + 3.0, back + radius * 1.5 + 3.0);
            // As low as the body passes: a fence's posts stand higher than the rails met.
            let mut lips = (0..).map(|i| lip + HIGHER * i as f32).take_while(|&l| l <= r.max_height + OVER_TOP);
            let clear = lips.find(|&l| self.clear_up(0.0, 0.0, l) && self.clear_across(touch, ground, l));
            if let Some(lip) = clear {
                // The ground behind: not too deep, and free all the way down.
                if let Some(feet) = self.stand(ground, lip, -r.max_drop).filter(|&u| self.clear_up(ground, u, lip)) {
                    debug_assert!(feet < lip);
                    return Ok(VaultWay { lip: from[2] + lip, ..way(VaultKind::Over, end, lip) });
                }
                against = "no ground behind";
            }
        }
        // Onto it: a place to stand with the whole body behind the edge.
        let on = front + radius + 2.0;
        let up = self.stand(on, sky, r.min_height * 0.75).ok_or(against)?;
        if up > r.max_height + 8.0 || !self.clear_across(touch, on, lip.max(up)) {
            return Err("no room on top");
        }
        Ok(way(VaultKind::Onto, on, up))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CharacterParams, PhysParams, RefPose};
    use fnv_collide::{CollisionObject, Iso, Motion, Shape};

    /// A world with a floor at 0 and boxes of (centre, half size).
    fn world(boxes: &[([f32; 3], [f32; 3])]) -> (PhysWorld, Character) {
        let mut w = PhysWorld::new(PhysParams::default());
        let solid = |half_extents| CollisionObject {
            node: None,
            node_block: 0,
            node_transform: Iso::IDENTITY,
            body_transform: Iso::IDENTITY,
            motion: Motion::Static,
            layer: 1,
            mass: 0.0,
            friction: 0.5,
            restitution: 0.0,
            shape: Shape::Box { half_extents }.into(),
            shell: 0.0,
            material: None,
            wind: false,
        };
        let floor = ([0.0, 0.0, -50.0], [1000.0, 1000.0, 50.0]);
        for (i, (position, half)) in std::iter::once(&floor).chain(boxes).enumerate() {
            let pose = RefPose { form_id: 10 + i as u32, position: *position, rotation: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0], scale: 1.0 };
            w.add_ref(&pose, &[solid(*half)]);
        }
        let params = CharacterParams::default();
        let c = w.add_character(1, params, [0.0, 0.0, params.skin]);
        (w, c)
    }

    /// A wall across the way: its face at y 40, `depth` deep and `height` high.
    fn wall(depth: f32, height: f32) -> ([f32; 3], [f32; 3]) {
        ([0.0, 40.0 + depth / 2.0, height / 2.0], [300.0, depth / 2.0, height / 2.0])
    }

    fn north(boxes: &[([f32; 3], [f32; 3])]) -> Option<VaultWay> {
        let (mut w, c) = world(boxes);
        w.find_vault(&c, [0.0, 1.0], &VaultRules::default())
    }

    #[test]
    fn a_low_wall_is_crossed_to_the_ground_behind() {
        for (depth, height) in [(10.0, 40.0), (10.0, 88.0), (1.0, 60.0), (50.0, 60.0)] {
            let way = north(&[wall(depth, height)]).unwrap_or_else(|| panic!("no way over {depth} deep, {height} high"));
            assert_eq!(way.kind, VaultKind::Over, "{depth} deep, {height} high");
            assert!(way.to[1] > 40.0 + depth + 22.0, "the end is behind the wall: {way:?}");
            assert!((height..height + 10.0).contains(&way.to[2]), "in the air as high as the wall: {way:?}");
            assert!(way.leaves_at()[1] > 100.0, "going on: {way:?}");
        }
    }

    #[test]
    fn a_fence_is_crossed_over_the_posts_beside_the_way() {
        let rail = wall(4.0, 50.0);
        let post = |x: f32, high: f32| ([x, 42.0, high / 2.0], [4.0, 4.0, high / 2.0]);
        let low = north(&[rail]).expect("a way over the rail");
        // Close enough to the middle that the body, which tapers to the feet, meets the post.
        let over = north(&[rail, post(-10.0, 75.0), post(60.0, 75.0)]).expect("a way over the fence");
        assert_eq!(over.kind, VaultKind::Over);
        assert!(over.height() > low.height() && over.height() <= 95.0, "{over:?} and {low:?}");
        assert_eq!(north(&[rail, post(-10.0, 130.0)]), None, "a post as high as a person");
    }

    #[test]
    fn a_deep_one_is_climbed_onto() {
        let way = north(&[wall(300.0, 70.0)]).expect("a way up");
        assert_eq!(way.kind, VaultKind::Onto);
        assert!((way.to[2] - 70.0).abs() < 8.0, "{way:?}");
        assert!(way.to[1] > 62.0, "{way:?}");
    }

    #[test]
    fn what_is_too_high_too_low_or_too_far_is_left_alone() {
        assert_eq!(north(&[]), None, "nothing there");
        assert_eq!(north(&[wall(10.0, 20.0)]), None, "a kerb");
        assert_eq!(north(&[wall(10.0, 110.0)]), None, "a wall");
        assert_eq!(north(&[wall(300.0, 400.0)]), None, "a house");
        assert_eq!(north(&[([0.0, 100.0, 30.0], [300.0, 10.0, 30.0])]), None, "out of reach");
    }

    #[test]
    fn stairs_are_walked_up() {
        let steps: Vec<_> = (0..8).map(|i| ([0.0, 124.0 + 11.0 * i as f32, 8.0 * (i + 1) as f32], [300.0, 100.0, 8.0 * (i + 1) as f32])).collect();
        assert_eq!(north(&steps), None);
    }

    #[test]
    fn there_must_be_room_above_and_behind() {
        let low = wall(10.0, 60.0);
        assert_eq!(north(&[low, ([0.0, 40.0, 150.0], [300.0, 300.0, 10.0])]), None, "a ceiling just above the head");
        assert_eq!(north(&[low, ([0.0, 90.0, 200.0], [300.0, 20.0, 200.0])]), None, "a house wall close behind");
        // An opening like a window: the wall goes on above the sill.
        assert_eq!(north(&[low, ([0.0, 45.0, 220.0], [300.0, 5.0, 60.0])]), None, "a window");
    }

    #[test]
    fn the_way_must_be_faced() {
        let (mut w, c) = world(&[wall(10.0, 60.0)]);
        let r = VaultRules::default();
        assert!(w.find_vault(&c, [0.3, 1.0], &r).is_some());
        assert_eq!(w.find_vault(&c, [1.0, 0.5], &r), None, "walking along the wall");
        assert_eq!(w.find_vault(&c, [0.0, -1.0], &r), None, "walking away");
        assert_eq!(w.find_vault(&c, [0.0, 0.0], &r), None);
        assert_eq!(w.find_vault(&c, [f32::NAN, 1.0], &r), None);
    }

    #[test]
    fn a_person_behind_is_not_jumped_into() {
        let (mut w, c) = world(&[wall(10.0, 60.0)]);
        let r = VaultRules::default();
        let end = w.find_vault(&c, [0.0, 1.0], &r).expect("free").to;
        let _other = w.add_character(2, CharacterParams::default(), [end[0], end[1], 1.0]);
        assert_eq!(w.find_vault(&c, [0.0, 1.0], &r), None);
    }

    #[test]
    fn the_path_starts_and_ends_where_it_says_and_never_enters_the_wall() {
        for boxes in [wall(10.0, 80.0), wall(300.0, 80.0)] {
            let (mut w, c) = world(&[boxes]);
            let way = w.find_vault(&c, [0.0, 1.0], &VaultRules::default()).expect("a way");
            assert_eq!(way.at(0.0), way.from);
            assert_eq!(way.at(1.0), way.to);
            let mut last = way.from;
            for i in 1..=60 {
                let at = way.at(i as f32 / 60.0);
                assert!(at[1] >= last[1] - 1e-3, "never backwards");
                assert!((at[2] - last[2]).abs() < 12.0 && (at[1] - last[1]).abs() < 12.0, "no jumps: {last:?} to {at:?}");
                assert!(w.queries().character_overlap(&c, at).is_empty(), "{:?} at {i}/60: {at:?}", way.kind);
                last = at;
            }
        }
    }
}
