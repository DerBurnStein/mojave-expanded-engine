//! Many dropped items given their collision at once.
//!
//! An item's lift onto what it rests on asks the physics world by a ray, and the item's new
//! body makes the queries stale: added one by one, each item has all bodies gone over again
//! (`PhysWorld::update_queries`), so a cell with a thousand dropped items costs many times a
//! cell with a hundred [observed: example `resting_items`]. And each came in awake, so all
//! of them settled anew every time the player came back. With [`TOGETHER_VAR`]:
//!
//! - **One refresh for a group** ([`PhysState::add_created_many`]): every body first, then
//!   the rays. Only an item that is moved by them makes the queries stale again.
//! - **An item that lay still when its cell went** ([`PhysState::keep_rest`]) comes back
//!   asleep where it lay, as placed clutter does, if the simulation still has it there and
//!   something is under it. Kept for the session only: after a game is loaded each item
//!   settles once.
//! - **The items of a cell** are looked up in a table made once for all cells that come
//!   while no item changes ([`ByCell`]), not looked for among all of the world's.

use super::*;

/// Any value but empty or `0`: as the module notes say. Off when unset: one by one, awake.
/// For comparing; not a test aid: it does not make the run unattended.
pub const TOGETHER_VAR: &str = "NVF_PHYS_TOGETHER";

/// A place kept for an item still counts when the simulation has it this near (game units)
/// and turned this little (largest entry of the rotation matrix) [design: the write-back
/// follows a body to 0.01 units].
const SAME_PLACE: f32 = 0.05;
const SAME_TURN: f32 = 2e-3;

/// How far under its lowest point an item that comes back asleep must find something, game
/// units [design: twice the terrain's contact shell].
const STILL_UNDER: f32 = 7.0;

/// The dropped items of each physics cell of the space being played.
#[derive(Debug, Default)]
pub(super) struct ByCell {
    key: Option<(u64, u64, u32, Space)>,
    cells: HashMap<PhysCell, Vec<u32>>,
}

/// What this place keeps for its dropped items ([module notes](self)).
#[derive(Debug)]
pub struct Together {
    pub(crate) on: bool,
    /// Where items lay still when their cell went.
    rested: HashMap<u32, ([f32; 3], [f32; 9])>,
    by_cell: ByCell,
}

impl Default for Together {
    fn default() -> Self {
        let on = std::env::var(TOGETHER_VAR).is_ok_and(|v| !matches!(v.trim(), "" | "0"));
        Together { on, rested: HashMap::new(), by_cell: ByCell::default() }
    }
}

/// A dropped item ready to be put in the world ([`PhysState::created_parts`]).
pub(super) struct CreatedParts {
    pub(super) id: u32,
    pub(super) pose: RefPose,
    pub(super) objects: Arc<Vec<fnv_collide::CollisionObject>>,
    /// How many bodies of the model were joined into the one.
    pub(super) joined: Option<usize>,
    pub(super) dropped_from: Option<[f32; 3]>,
    pub(super) path: String,
}

impl PhysState {
    /// Give each of `ids` its collision, as [`PhysState::add_created`] does for one. How
    /// many have it now.
    pub fn add_created_many(&mut self, ctx: &LoadCtx, ids: &[u32]) -> usize {
        // Before any body goes in: an ash pile looks for its ground here.
        let parts: Vec<CreatedParts> = ids.iter().filter_map(|&id| self.created_parts(ctx, id)).collect();
        self.insert_created_many(parts)
    }

    pub(super) fn insert_created_many(&mut self, parts: Vec<CreatedParts>) -> usize {
        let t = Instant::now();
        let (mut awake, mut resting) = (Vec::new(), Vec::new());
        let mut added = 0;
        for p in parts {
            let id = p.id;
            let from = p.dropped_from;
            let rests = self.rests_at(&p.pose);
            if !self.insert_created(p, rests, true) {
                continue;
            }
            added += 1;
            if self.created.get(&id).is_some_and(|c| c.dynamic) {
                if rests { resting.push(id) } else { awake.push((id, from)) }
            }
        }
        for (id, from) in &awake {
            self.settle_in(*id, *from);
        }
        // What it lay on may have gone meanwhile.
        let mut woken = 0;
        for id in &resting {
            if !self.something_under(*id) {
                self.world.wake_ref(*id);
                if let Some(c) = self.created.get_mut(id) {
                    c.settled = false;
                }
                woken += 1;
            }
        }
        if added > 0 {
            info!("collision of {added} dropped items added together: {} asleep where they lay, {} awake, in {:.1} ms", resting.len() - woken, awake.len() + woken, ms_since(t));
        }
        added
    }

    /// Whether the item placed by `pose` lay still there when its cell went.
    fn rests_at(&self, pose: &RefPose) -> bool {
        self.together.rested.get(&pose.form_id).is_some_and(|(pos, rot)| {
            let dist = (0..3).map(|i| (pos[i] - pose.position[i]).powi(2)).sum::<f32>().sqrt();
            dist < SAME_PLACE && max_diff(rot, &pose.rotation) < SAME_TURN
        })
    }

    fn something_under(&mut self, id: u32) -> bool {
        let (Some(low), Some(c)) = (self.world.ref_lowest_z(id), self.world.ref_center(id)) else { return false };
        let filter = Filter { exclude: vec![fnv_phys::Key::Ref(id)], no_actors: true, exclude_layers: fnv_phys::layers::object_ignores(), ..Default::default() };
        self.ray(c, [0.0, 0.0, -1.0], c[2] - low + STILL_UNDER, filter).is_some()
    }

    /// Dropped item `id` goes with its cell: where it lies still is kept.
    pub(super) fn keep_rest(&mut self, id: u32, c: &CreatedBody) {
        if !self.together.on {
            return;
        }
        let still = c.local.filter(|_| c.dynamic && c.settled).and_then(|l| Some((l, self.world.first_body(id).filter(|b| b.sleeping)?)));
        match still {
            Some((local, b)) => self.together.rested.insert(id, dropped::ref_pose_from_body(&b, &local, 1.0)),
            None => self.together.rested.remove(&id),
        };
    }

    /// Its number may be another item's from now on.
    pub(super) fn forget_rest(&mut self, id: u32) {
        self.together.rested.remove(&id);
    }

    /// The dropped items standing in `cell`, ascending.
    pub(super) fn created_in(&mut self, ctx: &LoadCtx, cell: PhysCell) -> Vec<u32> {
        let (space, world) = (self.space, self.worldspace);
        let w = &ctx.sim.world;
        let stands = |s: &fnv_sim::world::RefState| dropped::present(s) && !fnv_game::ai::is_actor_base(w.forms, s.base);
        if !self.together.on {
            return w.created().filter(|(_, s)| stands(s) && dropped::phys_cell(ctx.d.index, world, space, s) == Some(cell)).map(|(id, _)| id.0).collect();
        }
        let key = Some((w.created_epoch(), w.non_actor_created_gen(), world, space));
        let by = &mut self.together.by_cell;
        if by.key != key {
            by.cells.clear();
            for (id, s) in w.non_actor_created().filter(|(_, s)| stands(s)) {
                if let Some(c) = dropped::phys_cell(ctx.d.index, world, space, s) {
                    by.cells.entry(c).or_default().push(id.0);
                }
            }
            by.key = key;
        }
        by.cells.get(&cell).cloned().unwrap_or_default()
    }
}
