//! What thousands of loose items cost the physics while they lie still, and what adding many
//! at run time costs (docs/spec-notes/physics.md §4.3). Made-up boxes on flat ground; no
//! game data.
//!
//! cargo run --release -p fnv-phys --example resting_items
//!
//! 1. For 0 to 20,000 sleeping boxes: adding them, a step, a look at each one's body (what
//!    the game does for every loose item in every frame), a query after one of them moved.
//! 2. Boxes added at run time one after the other, each with the ray that looks for what is
//!    under it, against the whole group added first and the queries brought up to date once.

use fnv_collide::{CollisionObject, Iso, Motion, Shape};
use fnv_phys::{layers, Filter, Key, PhysParams, PhysWorld, PreparedRef, RefPose};
use fnv_world::land::SIDE;
use fnv_world::CELL_SIZE;
use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::{HashMap, HashSet};
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

/// Bytes allocated now, to weigh what an item keeps in the world.
struct Counting;
static LIVE: AtomicUsize = AtomicUsize::new(0);

// SAFETY: every call goes to the system's allocator unchanged; only a counter is added.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        LIVE.fetch_add(l.size(), Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size(), Relaxed);
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static ALLOC: Counting = Counting;

const ID: [f32; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
/// Between two items, game units: they do not touch.
const APART: f32 = 60.0;
/// Items in a row over the three cells.
const ROW: usize = 200;
/// The box's half height and the ground's shell it rests on.
const LIES_AT: f32 = 5.0 + fnv_phys::world::TERRAIN_SHELL;
const FIRST: u32 = 0x0100_0000;

fn item() -> CollisionObject {
    CollisionObject {
        node: None,
        node_block: 0,
        node_transform: Iso::IDENTITY,
        body_transform: Iso::IDENTITY,
        motion: Motion::Dynamic,
        layer: 4,
        mass: 1.0,
        friction: 0.5,
        restitution: 0.0,
        shape: Shape::Box { half_extents: [5.0, 5.0, 5.0] }.into(),
        shell: 0.0,
        material: None,
        wind: false,
    }
}

fn pose(i: usize) -> RefPose {
    let at = |n: usize| (n as f32 + 0.5) * APART - CELL_SIZE;
    RefPose { form_id: FIRST + i as u32, position: [at(i % ROW), at(i / ROW), LIES_AT], rotation: ID, scale: 1.0 }
}

/// Flat ground over the three by three cells a player has loaded.
fn ground() -> PhysWorld {
    let mut w = PhysWorld::new(PhysParams::default());
    for x in -1..=1 {
        for y in -1..=1 {
            w.add_terrain((x, y), &vec![0.0; SIDE * SIDE]);
        }
    }
    w.update_queries();
    w
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// The ray the game sends down for an item just added.
fn look_under(w: &mut PhysWorld, id: u32, at: [f32; 3]) {
    let filter = Filter { exclude: vec![Key::Ref(id)], no_actors: true, exclude_layers: layers::object_ignores(), ..Default::default() };
    black_box(w.queries_no_hitvol().ray([at[0], at[1], at[2] + 100.0], [0.0, 0.0, -1.0], 120.0, &filter));
}

/// A world with `n` items asleep, and what it took: ms to add, ms for the first query.
fn resting(n: usize, one: &[CollisionObject]) -> (PhysWorld, f64, f64) {
    let mut w = ground();
    let t = Instant::now();
    for i in 0..n {
        let p = PreparedRef::new(&w.params, &pose(i), one).asleep();
        w.insert_ref(p);
    }
    let add = ms(t);
    let t = Instant::now();
    w.update_queries();
    (w, add, ms(t))
}

/// As [`resting`], after some steps: only a step moves the sleepers out of the awake set.
fn settled(n: usize, one: &[CollisionObject]) -> PhysWorld {
    let (mut w, ..) = resting(n, one);
    for _ in 0..30 {
        w.step();
    }
    w
}

fn lying_still() {
    println!("items asleep; ms, the middle of 60 tries where repeated");
    println!("{:>7} {:>9} {:>11} {:>8} {:>10} {:>12} {:>12} {:>12} {:>12} {:>7}", "items", "add all", "first query", "step", "look", "look+track", "query 1 mvd", "step 1 mvd", "KB an item", "awake");
    let one = [item()];
    for n in [0usize, 1_000, 5_000, 20_000] {
        let before = LIVE.load(Relaxed);
        let (mut w, add, first) = resting(n, &one);
        for _ in 0..30 {
            w.step();
        }
        let awake = (0..n).filter(|&i| w.ref_bodies(FIRST + i as u32).first().is_some_and(|b| !b.sleeping)).count();
        let kept = LIVE.load(Relaxed).saturating_sub(before);
        let step = median((0..60).map(|_| { let t = Instant::now(); w.step(); ms(t) }).collect());
        let ids: Vec<u32> = (0..n).map(|i| FIRST + i as u32).collect();
        // `settle_placed` for items at rest.
        let look = median(
            (0..60)
                .map(|_| {
                    let t = Instant::now();
                    for &id in &ids {
                        let b = w.ref_bodies(id).first().copied();
                        black_box(b.is_some_and(|b| b.sleeping));
                    }
                    ms(t)
                })
                .collect(),
        );
        // `knocks`: the same look, with its set and map.
        let mut seen: HashSet<u32> = HashSet::new();
        let mut tracked: HashMap<u32, [f32; 3]> = HashMap::new();
        let track = median(
            (0..60)
                .map(|_| {
                    let t = Instant::now();
                    seen.clear();
                    for &id in &ids {
                        let Some(b) = w.ref_bodies(id).first().copied() else { continue };
                        seen.insert(id);
                        *tracked.entry(id).or_default() = if b.sleeping { [0.0; 3] } else { b.linvel };
                    }
                    tracked.retain(|id, _| seen.contains(id));
                    ms(t)
                })
                .collect(),
        );
        // One item put a little higher makes the queries out of date.
        let query = if n == 0 {
            0.0
        } else {
            median(
                (0..60)
                    .map(|i| {
                        w.lift_ref(ids[(i * 97) % n], 0.01);
                        let t = Instant::now();
                        look_under(&mut w, ids[0], pose(0).position);
                        ms(t)
                    })
                    .collect(),
            )
        };
        // A step while one item is moved in every step and all others sleep.
        let one_awake = if n == 0 {
            0.0
        } else {
            median((0..60).map(|_| { w.lift_ref(ids[0], 0.5); let t = Instant::now(); w.step(); ms(t) }).collect())
        };
        println!("{n:>7} {add:>9.2} {first:>11.2} {step:>8.3} {look:>10.3} {track:>12.3} {query:>12.3} {one_awake:>12.3} {:>12.2} {awake:>7}", if n == 0 { 0.0 } else { kept as f64 / 1024.0 / n as f64 });
    }
}

/// The walk over all items beside the walk over those that may have moved, 10 of them awake.
fn only_what_moves() {
    println!("\n10 of them kept awake: ms for the walk over all, for the walk over the list, and for a step with the list kept");
    let one = [item()];
    for n in [1_000usize, 5_000, 20_000] {
        let mut w = settled(n, &one);
        w.take_stirred("example");
        let ids: Vec<u32> = (0..n).map(|i| FIRST + i as u32).collect();
        let look = |w: &PhysWorld, ids: &[u32]| ids.iter().filter(|&&id| w.ref_bodies(id).first().is_some_and(|b| !b.sleeping)).count();
        let (mut all, mut list, mut step, mut named) = (Vec::new(), Vec::new(), Vec::new(), 0);
        for i in 0..120 {
            if i % 20 == 0 {
                for k in 0..10 {
                    w.lift_ref(ids[k * n / 10], 5.0);
                }
            }
            let t = Instant::now();
            w.step();
            step.push(ms(t));
            let t = Instant::now();
            let a = black_box(look(&w, &ids));
            all.push(ms(t));
            let t = Instant::now();
            let stirred = w.take_stirred("example").unwrap_or_default();
            let b = black_box(look(&w, &stirred));
            list.push(ms(t));
            named = named.max(stirred.len());
            assert_eq!(a, b);
        }
        println!("{n:>7} items: all {:>7.3}, list {:>7.4} (at most {named} named), step {:.3}", median(all), median(list), median(step));
    }
}

fn adding() {
    println!("\nadded at run time, awake, each with its ray; whole time in ms");
    println!("{:>9} {:>7} {:>14} {:>12} {:>16}", "there", "added", "one by one", "each", "together, 1 query");
    let one = [item()];
    for (there, n) in [(0usize, 500usize), (0, 1_000), (0, 2_000), (0, 4_000), (5_000, 500), (20_000, 500)] {
        let mut w = settled(there, &one);
        let t = Instant::now();
        for i in there..there + n {
            let p = pose(i);
            w.add_ref(&p, &one);
            look_under(&mut w, p.form_id, p.position);
        }
        let single = ms(t);
        let mut w = settled(there, &one);
        let t = Instant::now();
        for i in there..there + n {
            w.add_ref(&pose(i), &one);
        }
        for i in there..there + n {
            let p = pose(i);
            look_under(&mut w, p.form_id, p.position);
        }
        let group = ms(t);
        println!("{there:>9} {n:>7} {single:>14.1} {:>12.3} {group:>16.1}", single / n as f64);
    }
}

/// Whether items let fall on a slope still fall asleep far from the world's middle, where a
/// 32-bit position moves in larger steps, and with more steps a second.
fn far_out() {
    println!("\n100 boxes let fall from 20 units on a slope of 1 in 5; asleep after 10 s, and how far they slid");
    let one = [item()];
    for grid in [(0, 0), (149, 179), (299, 359)] {
        for hz in [60.0f32, 150.0, 240.0] {
            let mut w = PhysWorld::new(PhysParams { dt: 1.0 / hz, ..PhysParams::default() });
            let slope: Vec<f32> = (0..SIDE * SIDE).map(|i| (i % SIDE) as f32 * 128.0 * 0.2).collect();
            w.add_terrain(grid, &slope);
            let start = |i: usize| {
                let (x, y) = (300.0 + (i % 10) as f32 * 350.0, 300.0 + (i / 10) as f32 * 350.0);
                [grid.0 as f32 * CELL_SIZE + x, grid.1 as f32 * CELL_SIZE + y, x * 0.2 + 25.0]
            };
            for i in 0..100 {
                w.add_ref(&RefPose { form_id: FIRST + i as u32, position: start(i), rotation: ID, scale: 1.0 }, &one);
            }
            for _ in 0..(10.0 * hz) as usize {
                w.step();
            }
            let ends: Vec<_> = (0..100).filter_map(|i| w.ref_bodies(FIRST + i as u32).first().copied().map(|b| (i, b))).collect();
            let asleep = ends.iter().filter(|(_, b)| b.sleeping).count();
            let slid = ends.iter().map(|(i, b)| (b.translation[0] - start(*i)[0]).hypot(b.translation[1] - start(*i)[1])).fold(0.0f32, f32::max);
            println!("  cell {grid:?} at {hz:>3} steps a second: {asleep}/100 asleep, farthest {slid:.2} units");
        }
    }
}

fn main() {
    let only = std::env::args().nth(1).unwrap_or_default();
    if only == "list" {
        return only_what_moves();
    }
    if only != "far" {
        lying_still();
        only_what_moves();
        adding();
    }
    if only != "items" {
        far_out();
    }
}
