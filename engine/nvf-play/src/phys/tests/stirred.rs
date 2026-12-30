//! The settle write-backs over the items that may have moved (`crate::phys::stirred`) do
//! what the walk over all of them does: the same events in three places, one walking
//! all, one the stirred, one checking the list against all others each frame.

use super::*;
use crate::phys::stirred::Mode;
use crate::sim::placed_ref;
use fnv_sim::world::{RefState, Snapshot, SNAPSHOT_FORMAT};
use fnv_world::transform::axis;

const CLUTTER: u32 = 0x0100_0800;
const DROPPED: u32 = 0xFF00_0000;
const PLATFORM: u32 = 0x0100_0700;
/// How far above flat ground at 0 the middle of an item lies at rest, about.
const LIES: f32 = 9.5;

fn created_state(pos: [f32; 3]) -> RefState {
    serde_json::from_value(serde_json::json!({
        "base": FormId(0x100), "cell": null, "pos": pos, "rot": [0.0, 0.0, 0.0],
        "enabled": true, "deleted": false, "count": 1, "open": false,
    }))
    .expect("a whole saved state")
}

/// A place with flat ground, `placed` clutter asleep where it lies and `dropped` items.
struct Place {
    p: PhysState,
    sim: SimState,
    ix: WorldIndex,
    ids: Vec<u32>,
    /// Items the last frame wrote back.
    wrote: (Vec<u32>, Vec<u32>),
}

fn flat(at: [f32; 3], id: u32) -> RefPose {
    RefPose { form_id: id, position: at, rotation: ref_rotation([0.0; 3]), scale: 1.0 }
}

impl Place {
    fn new(mode: Mode, placed: &[[f32; 3]], dropped: &[[f32; 3]]) -> Place {
        let mut p = PhysState::default();
        p.walks.mode = mode;
        p.world.add_terrain((0, 0), &[0.0; SIDE * SIDE]);
        let mut table = RefTable::default();
        let mut ids = Vec::new();
        for (i, &at) in placed.iter().enumerate() {
            let id = CLUTTER + i as u32;
            table.refs.insert(FormId(id), fnv_sim::refs::PlacedRef { pos: at, ..placed_ref(id) });
            p.world.insert_ref(PreparedRef::new(&PhysParams::default(), &flat(at, id), &[object(6.0, Motion::Dynamic)]).asleep());
            p.placed_dynamic.insert(id, PlacedDynamic { local: Iso::IDENTITY, scale: 1.0, added: (at, ref_rotation([0.0; 3])), moved: false, rested: false });
            ids.push(id);
        }
        let mut made = BTreeMap::new();
        for (i, &at) in dropped.iter().enumerate() {
            let id = DROPPED + i as u32;
            made.insert(FormId(id), created_state(at));
            p.world.add_ref(&flat(at, id), &[object(6.0, Motion::Dynamic)]);
            p.created.insert(id, CreatedBody { local: Some(Iso::IDENTITY), dynamic: true, start: at, added_at: 0.0, settled: false, marks: 0, rested_at: None, sank: false });
            ids.push(id);
        }
        let forms: &'static FormStore = Box::leak(Box::default());
        let refs: &'static RefTable = Box::leak(Box::new(table));
        let snap = Snapshot { format: SNAPSHOT_FORMAT.into(), config: SimConfig::default(), rng_word_pos: "0".into(), next_dynamic: DROPPED + dropped.len() as u32, refs: made, ..Default::default() };
        let sim = SimState { forms, refs, world: World::restore(forms, refs, &snap).expect("a snapshot") };
        Place { p, sim, ix: WorldIndex::default(), ids, wrote: Default::default() }
    }

    /// One step and what follows it in a frame.
    fn frame(&mut self) {
        self.p.world.step();
        self.wrote = (self.p.settle_placed(&mut self.sim.world), self.p.settle_created(&self.ix, 0x3C, &mut self.sim.world));
        self.p.list_for_knocks();
        self.p.update_between();
        assert_eq!(self.p.walks.missed, 0, "missed by the list ({:?})", self.p.walks.mode);
    }

    /// Everything the passes leave behind.
    fn left(&self) -> impl PartialEq + std::fmt::Debug {
        let sim: Vec<_> = self.ids.iter().map(|&id| self.sim.world.peek(FormId(id)).map(|s| (s.pos, s.rot, s.cell))).collect();
        let placed: Vec<_> = self.p.placed_dynamic.iter().map(|(&id, p)| (id, p.moved, p.rested)).collect();
        let made: Vec<_> = self.p.created.iter().map(|(&id, c)| (id, c.settled, c.marks, c.rested_at, c.sank)).collect();
        (self.wrote.clone(), sim, placed, made, self.p.between.redraw.clone())
    }

    fn asleep(&self, id: u32) -> bool {
        self.p.world.first_body(id).is_some_and(|b| b.sleeping)
    }

    fn at(&self, id: u32) -> [f32; 3] {
        self.sim.world.peek(FormId(id)).map(|s| s.pos).unwrap_or_else(|| self.sim.refs.get(FormId(id)).expect("placed").pos)
    }
}

/// Runs `event` before each of `frames` frames in all three places and compares what they
/// leave. Gives back the one that walks the stirred.
fn compare(placed: &[[f32; 3]], dropped: &[[f32; 3]], frames: u32, mut event: impl FnMut(&mut Place, u32)) -> Place {
    let mut places = [Mode::All, Mode::Stirred, Mode::Check].map(|m| Place::new(m, placed, dropped));
    for f in 0..frames {
        for place in &mut places {
            event(place, f);
            place.frame();
        }
        let all = places[0].left();
        assert_eq!(all, places[1].left(), "frame {f}: the stirred against all");
        assert_eq!(all, places[2].left(), "frame {f}: the check against all");
    }
    let [_, stirred, _] = places;
    stirred
}

/// A row of items lying apart, from x 400.
fn row(n: usize) -> Vec<[f32; 3]> {
    (0..n).map(|i| [400.0 + 40.0 * i as f32, 500.0, LIES]).collect()
}

/// Every frame's list is empty once all lie still: nothing is looked at for nothing.
fn nothing_named(place: &mut Place) {
    for _ in 0..700 {
        place.frame();
    }
    let named = place.p.look_placed().expect("a list").named.len() + place.p.look_created().expect("a list").named.len();
    assert_eq!(named, 0, "all at rest");
}

#[test]
fn pushed_by_an_explosion() {
    let mut p = compare(&row(24), &[[700.0, 540.0, 60.0]], 400, |p, f| {
        if f == 60 {
            assert!(p.p.world.push_dynamic([600.0, 480.0, 0.0], 150.0, 500.0) > 3);
        }
    });
    let moved = p.p.placed_dynamic.values().filter(|p| p.moved).count();
    assert!((4..20).contains(&moved), "some thrown, those far off not: {moved}");
    nothing_named(&mut p);
}

/// A platform under two items, one placed and one dropped, posed each frame as a door's or
/// an elevator's animation poses it.
fn on_a_platform(node: impl Fn(f32) -> Iso) -> Place {
    let top = [1000.0, 1000.0, 200.0];
    let (a, b) = ([980.0, 1000.0, 260.0], [1025.0, 1010.0, 260.0]);
    compare(&[a, [400.0, 400.0, LIES]], &[b], 900, |p, f| {
        if f == 0 {
            p.p.world.add_ref(&flat(top, PLATFORM), &[object(50.0, Motion::Keyframed)]);
            p.p.world.wake_ref(CLUTTER);
        }
        if (400..700).contains(&f) {
            let node = node((f - 399) as f32 / 300.0);
            assert!(p.p.world.pose_ref_object(&flat(top, PLATFORM), 0, &node, &Iso::IDENTITY));
        }
        if f == 399 {
            assert!(p.asleep(CLUTTER) && p.asleep(DROPPED), "at rest on it before it moves");
        }
    })
}

#[test]
fn carried_by_an_elevator() {
    let p = on_a_platform(|t| Iso { translation: [0.0, 0.0, 150.0 * t], ..Iso::IDENTITY });
    for id in [CLUTTER, DROPPED] {
        assert!(p.at(id)[2] > 380.0, "0x{id:08X} went up with it: {:?}", p.at(id));
    }
}

#[test]
fn lying_on_a_door_that_moves() {
    let p = on_a_platform(|t| Iso { rotation: axis(0, 1.2 * t), ..Iso::IDENTITY });
    for id in [CLUTTER, DROPPED] {
        assert!(p.at(id)[2] < 200.0, "0x{id:08X} slid off as it tilted: {:?}", p.at(id));
    }
}

#[test]
fn what_lay_on_a_thing_taken_away_falls() {
    let stack: Vec<[f32; 3]> = (0..5).map(|i| [800.0, 800.0, LIES + 12.5 * i as f32]).collect();
    let p = compare(&stack, &[], 500, |p, f| match f {
        20 => {
            p.p.world.wake_ref(CLUTTER + 4);
        }
        300 => {
            // Picked up: gone from the simulation, the world and the lists here.
            p.sim.world.set_deleted(FormId(CLUTTER), true).expect("there");
            let d = play_data();
            p.p.sync_ref(&LoadCtx { d: &d, sim: &p.sim, data: None }, CLUTTER);
            assert!(!p.p.placed_dynamic.contains_key(&CLUTTER) && !p.p.has_collision(CLUTTER));
        }
        _ => {}
    });
    assert!(p.at(CLUTTER + 4)[2] < LIES + 12.5 * 3.5, "the top one came down: {:?}", p.at(CLUTTER + 4));
}

#[test]
fn dropped_items_fall_rest_and_are_marked_as_before() {
    let heap: Vec<[f32; 3]> = (0..30).map(|i| [900.0 + 9.0 * (i % 3) as f32, 900.0 + 7.0 * (i % 4) as f32, 40.0 + 14.0 * i as f32]).collect();
    let mut p = compare(&row(6), &heap, 900, |p, f| {
        // Woken long after it came to rest.
        if f == 700 {
            p.p.world.lift_ref(DROPPED + 3, 30.0);
        }
    });
    assert!(p.p.created.values().all(|c| c.settled && c.marks == CREATED_MARKS.len()), "every mark logged");
    nothing_named(&mut p);
}

#[test]
fn a_pose_a_script_wrote_is_seen_though_no_body_moved() {
    // Pushed first, so that physics owns its pose, and at rest again.
    let p = compare(&row(8), &[[700.0, 700.0, 30.0]], 600, |p, f| {
        if f == 10 {
            p.p.world.push_ref(CLUTTER + 2, [480.0, 500.0, LIES], [900.0, 0.0, 0.0], 60.0);
        }
        // A step too small to build the collision again: the write-back puts it back.
        if f == 500 {
            let d = play_data();
            for id in [CLUTTER + 2, DROPPED] {
                assert!(p.asleep(id), "0x{id:08X} rests");
                p.sim.world.get(FormId(id)).expect("there").pos[2] += 0.5;
                p.p.repose_ref(&LoadCtx { d: &d, sim: &p.sim, data: None }, id, 0.0);
                assert!(p.asleep(id), "0x{id:08X} not built again");
            }
        }
        if f == 501 {
            assert_eq!(p.wrote, (vec![CLUTTER + 2], vec![DROPPED]), "{:?}", p.p.walks.mode);
        }
    });
    assert_eq!(p.p.reposes, 0);
}

#[test]
fn a_followed_item_is_written_back_when_it_is_this_games_again() {
    let there = [600.0, 700.0, LIES];
    compare(&row(8), &[], 700, |p, f| match f {
        10 => {
            p.p.world.push_ref(CLUTTER + 2, [480.0, 500.0, LIES], [900.0, 0.0, 0.0], 60.0);
        }
        400 => {
            assert!(p.p.placed_dynamic[&(CLUTTER + 2)].moved && p.asleep(CLUTTER + 2));
            p.p.follow_only.insert(CLUTTER + 2);
        }
        // The host puts it elsewhere: not written here.
        420 => assert!(p.p.world.place_ref_body(CLUTTER + 2, there, &ref_rotation([0.0; 3]))),
        600 => {
            assert!((p.at(CLUTTER + 2)[1] - 700.0).abs() > 100.0, "the host owns its pose");
            p.p.follow_only.clear();
        }
        601 => {
            assert_eq!(p.wrote.0, [CLUTTER + 2], "{:?}", p.p.walks.mode);
            assert!((p.at(CLUTTER + 2)[1] - 700.0).abs() < 1.0);
        }
        _ => {}
    });
}

#[test]
fn another_place_is_walked_whole_once() {
    compare(&row(12), &[[700.0, 700.0, 30.0]], 500, |p, f| {
        if f == 100 {
            p.p.world.push_ref(CLUTTER + 5, [600.0, 500.0, LIES], [900.0, 0.0, 0.0], 60.0);
        }
        if f == 103 {
            p.p.walk_all_again();
            assert!(p.p.walks.for_knocks().1.is_none(), "the knocks listen to all");
        }
    });
}

/// Loaded from a save or unloaded and loaded again: built where the simulation has it,
/// falling from there and written back; and moved far by a script: built again.
#[test]
fn an_item_loaded_again_is_followed_from_there() {
    let d = play_data();
    let runs = [Mode::All, Mode::Stirred, Mode::Check].map(|mode| {
        let (mut sim, id, placed) = sim_with_crate();
        let cell = PhysCell::Exterior(0, 0);
        let mut p = state(true);
        p.walks.mode = mode;
        p.load(&LoadCtx { d: &d, sim: &sim, data: None }, cell);
        let mut seen = Vec::new();
        for f in 0..900 {
            match f {
                300 => {
                    p.unload(cell);
                    // Where a save has it: in the air, elsewhere.
                    sim.world.get(FormId(id)).expect("there").pos = [placed[0] - 300.0, placed[1], 260.0];
                    let job = with_poses(Job { cell, refs: vec![id], land: None, lands: Default::default(), surface: fnv_world::land_surface::SurfaceSpec::Stored, poses: Vec::new(), scales: Vec::new(), models: Vec::new() }, &sim);
                    p.insert(&LoadCtx { d: &d, sim: &sim, data: None }, fake_cell(&job));
                    assert!(p.placed_dynamic.contains_key(&id));
                    p.world.wake_ref(id);
                }
                600 => {
                    sim.world.get(FormId(id)).expect("there").pos = [placed[0], placed[1] - 200.0, 300.0];
                    p.repose_ref(&LoadCtx { d: &d, sim: &sim, data: None }, id, 0.0);
                    assert_eq!(p.reposes, 1, "built again");
                    p.world.wake_ref(id);
                }
                _ => {}
            }
            p.world.step();
            let wrote = p.settle_placed(&mut sim.world);
            assert_eq!(p.walks.missed, 0, "frame {f} ({mode:?})");
            seen.push((wrote, sim.moved_pose(id)));
        }
        let last = sim.moved_pose(id).expect("written back").0;
        assert!((last[1] - (placed[1] - 200.0)).abs() < 40.0 && last[2] < 100.0, "fell where it was put: {last:?}");
        seen
    });
    assert_eq!(runs[0], runs[1], "the stirred against all");
    assert_eq!(runs[0], runs[2], "the check against all");
}

/// The net finds an item nobody named, and says so.
#[test]
fn an_item_that_was_missed_is_put_right_by_the_net() {
    let mut p = Place::new(Mode::Stirred, &row(100), &[]);
    p.p.world.push_ref(CLUTTER + 40, [2000.0, 500.0, LIES], [900.0, 0.0, 0.0], 60.0);
    for _ in 0..400 {
        p.frame();
    }
    assert!(p.p.placed_dynamic[&(CLUTTER + 40)].moved);
    let was = p.at(CLUTTER + 40);
    // Changed behind everyone's back.
    p.sim.world.get(FormId(CLUTTER + 40)).expect("there").pos[2] += 5.0;
    let frames = (0..10).position(|_| {
        p.p.world.step();
        !p.p.settle_placed(&mut p.sim.world).is_empty()
    });
    assert!(frames.is_some_and(|f| f <= 100 / crate::phys::stirred::NET + 1), "{frames:?}");
    // To what the write-back follows a body by.
    assert!((0..3).all(|k| (p.at(CLUTTER + 40)[k] - was[k]).abs() < 0.01), "{:?} {was:?}", p.at(CLUTTER + 40));
    assert_eq!(p.p.walks.missed, 1);
}

/// With the moved listed for those who draw them, the same is written, and the created
/// items count as changed only when one came to another square: the one it is drawn under.
#[test]
fn a_listed_item_is_counted_only_over_the_edge_of_a_square() {
    // No cell for the square to the east: the reference keeps its own there.
    let mut ix = WorldIndex::default();
    ix.cells.insert(0x200, fnv_world::Cell { form_id: 0x200, world: Some(0x3C), grid: Some((0, 0)), ..Default::default() });
    let mut ws = fnv_world::Worldspace { form_id: 0x3C, ..Default::default() };
    ws.grid.insert((0, 0), 0x200);
    ix.worldspaces.insert(0x3C, ws);
    let start = [CELL_SIZE - 90.0, 500.0, 200.0];
    let place = |mode| {
        let mut p = Place::new(mode, &[], &[start]);
        p.sim.world.get(FormId(DROPPED)).expect("made").cell = Some(FormId(0x200));
        assert_eq!(p.p.world.set_ref_velocity_vec(DROPPED, [300.0, 0.0, 0.0]), 1);
        p
    };
    let (mut all, mut listed) = (place(Mode::All), place(Mode::Stirred));
    let drawn = |p: &Place| crate::dropped::Placed::wanted(&ix, p.sim.world.non_actor_created())[&DROPPED].cell;
    let (mut counted, mut crossed) = (0, 0);
    for f in 0..50 {
        let (gen, cell) = (listed.sim.world.non_actor_created_gen(), drawn(&listed));
        for (p, l) in [(&mut all, false), (&mut listed, true)] {
            p.p.world.step();
            assert_eq!(p.p.settle_created_as(&ix, 0x3C, &mut p.sim.world, l), [DROPPED], "frame {f}");
        }
        let of = |p: &Place| p.sim.world.peek(FormId(DROPPED)).map(|s| (s.pos, s.rot, s.cell, s.dropped_from));
        assert_eq!(of(&all), of(&listed), "frame {f}");
        let (now, over) = (listed.sim.world.non_actor_created_gen() != gen, drawn(&listed) != cell);
        assert_eq!(now, over, "frame {f}");
        counted += now as u32;
        crossed += over as u32;
    }
    assert_eq!((counted, crossed), (1, 1));
}
