//! Dropped items given their collision at once (`crate::phys::together`).

use super::*;
use crate::phys::together::CreatedParts;
use fnv_world::{Cell, Worldspace};

const FIRST: u32 = 0xFF00_0000;
const HERE: PhysCell = PhysCell::Exterior(0, 0);

fn cap(i: u32, at: [f32; 3], rot: [f32; 9]) -> CreatedParts {
    let id = FIRST + i;
    CreatedParts { id, pose: RefPose { form_id: id, position: at, rotation: rot, scale: 1.0 }, objects: Arc::new(vec![object(3.0, Motion::Dynamic)]), joined: None, dropped_from: None, path: "made up".into() }
}

fn ground() -> PhysState {
    let mut p = PhysState::default();
    p.together.on = true;
    p.world.add_terrain((0, 0), &[0.0; SIDE * SIDE]);
    p.world.step();
    p
}

/// `n` caps in the air, none touching another.
fn heap(n: u32) -> Vec<CreatedParts> {
    (0..n).map(|i| cap(i, [1000.0 + 9.0 * (i % 7) as f32, 1000.0 + 9.0 * (i / 7 % 7) as f32, 30.0 + 9.0 * (i / 49) as f32], ref_rotation([0.0; 3]))).collect()
}

fn one_by_one(p: &mut PhysState, parts: Vec<CreatedParts>) {
    for part in parts {
        let id = part.id;
        assert!(p.insert_created(part, false, false));
        p.settle_in(id, None);
    }
}

/// A simulation that has the items of `p`, which the write-back asks for.
fn sim_of(p: &PhysState) -> SimState {
    use fnv_sim::world::{Snapshot, SNAPSHOT_FORMAT};
    let refs = p.created.iter().map(|(&id, c)| {
        let state = serde_json::json!({ "base": FormId(0x100), "cell": null, "pos": c.start, "rot": [0.0, 0.0, 0.0], "enabled": true, "deleted": false, "count": 1, "open": false });
        (FormId(id), serde_json::from_value(state).expect("a whole saved state"))
    });
    let snap = Snapshot { format: SNAPSHOT_FORMAT.into(), config: SimConfig::default(), rng_word_pos: "0".into(), next_dynamic: FIRST + 0x1000, refs: refs.collect(), ..Default::default() };
    let mut s = sim();
    s.world = World::restore(s.forms, s.refs, &snap).expect("a snapshot");
    s
}

fn poses(p: &PhysState) -> Vec<([f32; 3], [f32; 9], bool)> {
    p.created.keys().map(|&id| p.world.first_body(id).expect("a body")).map(|b| (b.translation, b.rotation, b.sleeping)).collect()
}

/// The cell goes and comes again with its ground; the items as the simulation has them.
fn away_and_back(p: &mut PhysState, under: impl Fn(&mut PhysState)) {
    let at: Vec<_> = p.created.keys().copied().zip(poses(p)).collect();
    p.cells.insert(HERE, LoadedCell { refs: at.iter().map(|a| a.0).collect(), ..Default::default() });
    p.unload(HERE);
    assert!(p.created.is_empty() && at.iter().all(|a| !p.has_collision(a.0)));
    p.world.step();
    p.world.add_terrain((0, 0), &[0.0; SIDE * SIDE]);
    under(p);
    let n = at.len();
    assert_eq!(p.insert_created_many(at.into_iter().map(|(id, (t, r, _))| cap(id - FIRST, t, r)).collect()), n);
}

#[test]
fn five_hundred_caps_go_in_with_one_refresh_and_come_to_rest() {
    let refreshes = |p: &PhysState| p.world.refresh_stats().refreshes;
    let mut p = ground();
    let before = refreshes(&p);
    assert_eq!(p.insert_created_many(heap(500)), 500);
    assert!(refreshes(&p) - before <= 2, "{} refreshes", refreshes(&p) - before);
    let mut q = ground();
    let before = refreshes(&q);
    one_by_one(&mut q, heap(500));
    assert!(refreshes(&q) - before >= 500, "each had its own before");
    for _ in 0..1_800 {
        p.world.step();
    }
    let at = poses(&p);
    assert!(at.iter().all(|a| a.0[2] > 2.0), "none under the ground");
    assert!(at.iter().filter(|a| a.2).count() > 480, "at rest: {} of 500", at.iter().filter(|a| a.2).count());
}

#[test]
fn a_group_of_one_is_the_single_item() {
    // Made reaching into the ground, so that it is lifted.
    let part = || vec![cap(0, [1000.0, 1000.0, 1.0], ref_rotation([0.2, 0.1, 0.0]))];
    let (mut p, mut q) = (ground(), ground());
    p.insert_created_many(part());
    one_by_one(&mut q, part());
    for step in 0..400 {
        assert_eq!(p.world.state_digest(), q.world.state_digest(), "step {step}");
        p.world.step();
        q.world.step();
    }
}

#[test]
fn a_heap_comes_back_asleep_where_it_lay_ten_times() {
    let mut p = ground();
    p.insert_created_many(heap(120));
    let mut sim = sim_of(&p);
    let mut steps = 0;
    while !poses(&p).iter().all(|a| a.2) {
        p.world.step();
        steps += 1;
        assert!(steps < 6_000, "comes to rest");
    }
    let ix = WorldIndex::default();
    p.settle_created(&ix, 0x3C, &mut sim.world);
    assert!(p.created.values().all(|c| c.settled));
    let lay = poses(&p);
    for round in 0..10 {
        away_and_back(&mut p, |_| ());
        for _ in 0..30 {
            p.world.step();
        }
        let now = poses(&p);
        assert!(now.iter().all(|a| a.2), "round {round}: {} woke", now.iter().filter(|a| !a.2).count());
        for (i, (a, b)) in lay.iter().zip(&now).enumerate() {
            assert!((0..3).all(|k| (a.0[k] - b.0[k]).abs() < 0.1), "round {round}, cap {i}: {:?} {:?}", a.0, b.0);
        }
    }
}

#[test]
fn an_item_whose_support_went_meanwhile_falls() {
    let mut p = ground();
    let table = |p: &mut PhysState| {
        p.world.add_ref(&RefPose { form_id: 0x700, position: [2000.0, 2000.0, 60.0], rotation: ref_rotation([0.0; 3]), scale: 1.0 }, &[object(20.0, Motion::Static)]);
    };
    table(&mut p);
    p.insert_created_many(vec![cap(0, [2000.0, 2000.0, 90.0], ref_rotation([0.0; 3])), cap(1, [2100.0, 2000.0, 20.0], ref_rotation([0.0; 3]))]);
    let mut sim = sim_of(&p);
    let ix = WorldIndex::default();
    for _ in 0..600 {
        p.world.step();
        p.settle_created(&ix, 0x3C, &mut sim.world);
    }
    assert!(p.created.values().all(|c| c.settled));
    let lay = poses(&p);
    assert!(lay[0].0[2] > 80.0, "on the table: {lay:?}");
    p.world.remove_ref(0x700);
    // Taken away and put there again in the same moment: it stays.
    table(&mut p);
    away_and_back(&mut p, table);
    p.world.step();
    assert!(poses(&p).iter().all(|a| a.2), "both lie as they lay");
    away_and_back(&mut p, |p| {
        p.world.remove_ref(0x700);
    });
    for _ in 0..600 {
        p.world.step();
    }
    let now = poses(&p);
    assert!(now[0].0[2] < 20.0, "fell to the ground: {now:?}");
    assert_eq!(now[1], lay[1], "the other lies as it lay");
}

/// The table of dropped items by cell gives each cell what a walk over all of them gives.
#[test]
fn the_items_of_a_cell_are_those_among_all() {
    const WORLD: u32 = 0x3C;
    let index: &'static WorldIndex = Box::leak(Box::new({
        let mut ix = WorldIndex::default();
        for (id, world, grid) in [(0x200, Some(WORLD), Some((0, 0))), (0x201, Some(WORLD), Some((1, 0))), (0x202, None, None), (0x203, Some(0x99), Some((0, 0)))] {
            ix.cells.insert(id, Cell { form_id: id, world, grid, ..Default::default() });
        }
        let mut ws = Worldspace { form_id: WORLD, ..Default::default() };
        ws.grid.extend([((0, 0), 0x200), ((1, 0), 0x201)]);
        ix.worldspaces.insert(WORLD, ws);
        ix
    }));
    let d = PlayData { index, ..play_data() };
    let mut store = FormStore::default();
    store.sigs.extend([(FormId(0x100), *b"MISC"), (FormId(0x101), *b"NPC_")]);
    let forms: &'static FormStore = Box::leak(Box::new(store));
    let refs: &'static RefTable = Box::leak(Box::default());
    let mut sim = SimState { forms, refs, world: World::new(forms, refs, SimConfig::default()) };
    let mut ids = Vec::new();
    for i in 0..200u32 {
        let cell = [0x200, 0x201, 0x202, 0x203, 0x999][i as usize % 5];
        let at = [CELL_SIZE * (i % 7) as f32 * 0.4, 100.0, 0.0];
        ids.push(sim.world.place(FormId(0x100 + (i % 11 == 0) as u32), Some(FormId(cell)), at, [0.0; 3], 1).expect("placed"));
    }
    let (mut on, mut off) = (PhysState::default(), PhysState::default());
    (on.together.on, off.together.on) = (true, false);
    let mut seen = 0;
    for round in 0..6 {
        match round {
            1 => sim.world.set_deleted(ids[5], true).expect("there"),
            2 => sim.world.set_enabled(ids[10], false).expect("there"),
            3 => sim.world.get(ids[15]).expect("there").pos[0] += CELL_SIZE,
            _ => {}
        }
        for (space, world) in [(Space::Exterior, WORLD), (Space::Exterior, 0x99), (Space::Interior(0x202), WORLD)] {
            for p in [&mut on, &mut off] {
                (p.space, p.worldspace) = (space, world);
            }
            let ctx = LoadCtx { d: &d, sim: &sim, data: None };
            for cell in [HERE, PhysCell::Exterior(1, 0), PhysCell::Exterior(2, 0), PhysCell::Interior(0x202)] {
                let found = on.created_in(&ctx, cell);
                assert_eq!(found, off.created_in(&ctx, cell), "round {round}, {space:?} {world:X} {cell:?}");
                seen += found.len();
            }
        }
    }
    assert!(seen > 100, "{seen}");
}
