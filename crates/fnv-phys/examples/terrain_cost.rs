//! What the collision of one exterior cell's ground costs to build, and whether parry's
//! height field could stand in for the triangle mesh (docs/spec-notes/physics.md §3).
//! Made-up heights only; no game data.
//!
//! cargo run --release -p fnv-phys --example terrain_cost
//!
//! 1. Time and kept memory of each part: the surface (smoothing), the mesh with and without
//!    its options, the height field.
//! 2. Vertical rays exactly on the grid lines, in the middle of the world and far out, in
//!    metres (as `PhysWorld` has them), against the height the drawn surface has there.
//! 3. Boxes, balls and capsules let fall on both: where they come to rest.

use fnv_phys::terrain::collider_surface;
use fnv_world::land::SIDE;
use fnv_world::land_surface::{Block, SmoothMode, SmoothParams, Surface, SurfaceSpec};
use fnv_world::CELL_SIZE;
use rapier3d::parry::shape::{HeightFieldCellStatus, HeightFieldFlags};
use rapier3d::parry::utils::Array2;
use rapier3d::prelude::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

/// Bytes allocated now, to weigh what a collider keeps.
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

/// Rapier's metres to a game unit, as `PhysParams::default`.
const K: f32 = 1.0 / 70.0;
/// Cells timed for each row.
const CELLS: usize = 24;

/// Hills, bumps and 8-unit steps, one after the other without a seam: the height at a LAND
/// vertex counted from the world's middle.
fn land(ix: i64, iy: i64) -> f32 {
    let (x, y) = (ix as f32, iy as f32);
    let h = 400.0 * (x * 0.021).sin() * (y * 0.017).cos() + 60.0 * (x * 0.31).sin() + 45.0 * (y * 0.27).cos() + 12.0 * ((x * 1.9).sin() * (y * 1.3).cos());
    (h / 8.0).round() * 8.0
}

/// The heights of a cell and its eight neighbours.
fn block_heights(grid: (i32, i32)) -> Vec<Vec<f32>> {
    let n = SIDE as i64 - 1;
    let mut out = Vec::new();
    for dy in -1..=1i64 {
        for dx in -1..=1i64 {
            let (cx, cy) = (i64::from(grid.0) + dx, i64::from(grid.1) + dy);
            out.push((0..SIDE * SIDE).map(|i| land(cx * n + (i % SIDE) as i64, cy * n + (i / SIDE) as i64)).collect());
        }
    }
    out
}

fn block(h: &[Vec<f32>]) -> Block<'_> {
    let mut b: Block = [[None; 3]; 3];
    for (i, v) in h.iter().enumerate() {
        b[i / 3][i % 3] = Some(v.as_slice());
    }
    b
}

fn spec(subdiv: usize) -> SurfaceSpec {
    if subdiv == 1 {
        SurfaceSpec::Stored
    } else {
        SurfaceSpec::Smoothed(SmoothParams { mode: SmoothMode::DETAIL, subdiv, ..SmoothParams::DEFAULT })
    }
}

/// The surface as a height field: parry's rows along world x and columns along world y
/// (parry's x, y, z are the world's y, z, x: a turn by a third about (1, 1, 1)), each square
/// split south-west to north-east as the mesh and the drawn ground are.
fn height_field(grid: (i32, i32), s: &Surface, k: f32) -> ColliderBuilder {
    let side = s.side();
    let h = s.heights();
    let mut data = Vec::with_capacity(side * side);
    for row in 0..side {
        for col in 0..side {
            data.push(h[row * side + col] * k);
        }
    }
    // Column-major: the entry (i, j) is at i + j * rows, so world x runs fastest, as in `h`.
    let heights = Array2::new(side, side, data);
    let size = CELL_SIZE * k;
    let mut f = HeightField::with_flags(heights, Vector::new(size, 1.0, size), HeightFieldFlags::FIX_INTERNAL_EDGES);
    for st in f.cells_statuses_mut().data_mut() {
        *st = HeightFieldCellStatus::ZIGZAG_SUBDIVISION;
    }
    let at = Vector::new((grid.0 as f32 + 0.5) * size, (grid.1 as f32 + 0.5) * size, 0.0);
    ColliderBuilder::new(SharedShape::new(f)).position(Pose::from_parts(at, Rotation::from_xyzw(0.5, 0.5, 0.5, 0.5)))
}

fn mesh_parts(s: &Surface, k: f32) -> (Vec<Vector>, Vec<[u32; 3]>) {
    let v = (0..s.heights().len())
        .map(|i| {
            let [x, y, z] = s.vertex(i);
            Vector::new(x, y, z) * k
        })
        .collect();
    (v, s.triangles())
}

/// Median and largest time of `f` over the cells, ms, and the bytes one result keeps.
fn cost<T>(surfaces: &[Surface], mut f: impl FnMut(usize, &Surface) -> T) -> (f64, f64, usize) {
    let mut ms = Vec::new();
    let mut kept = 0;
    for (i, s) in surfaces.iter().enumerate() {
        let before = LIVE.load(Relaxed);
        let t = Instant::now();
        let out = black_box(f(i, s));
        ms.push(t.elapsed().as_secs_f64() * 1e3);
        kept = LIVE.load(Relaxed).saturating_sub(before);
        drop(out);
    }
    ms.sort_by(f64::total_cmp);
    (ms[ms.len() / 2], ms[ms.len() - 1], kept)
}

fn row(what: &str, (mid, most, kept): (f64, f64, usize)) {
    println!("  {what:<44} {mid:>8.3} ms  (most {most:>8.3})  keeps {:>9.1} KB", kept as f64 / 1024.0);
}

fn timing() {
    for subdiv in [1usize, 2, 4] {
        let grids: Vec<(i32, i32)> = (0..CELLS as i32).map(|i| (i * 5 - 40, 30 - i * 3)).collect();
        let heights: Vec<Vec<Vec<f32>>> = grids.iter().map(|&g| block_heights(g)).collect();
        let surfaces: Vec<Surface> = heights.iter().map(|h| Surface::new(&block(h), spec(subdiv)).unwrap()).collect();
        let side = surfaces[0].side();
        println!("{subdiv} x {subdiv}: {side} x {side} heights, {} triangles", surfaces[0].triangles().len());
        row("surface (smoothing)", cost(&surfaces, |i, _| Surface::new(&block(&heights[i]), spec(subdiv)).unwrap()));
        row("mesh as built today", cost(&surfaces, |i, s| collider_surface(grids[i], s, K)));
        let mesh = |s: &Surface, flags| {
            let (v, t) = mesh_parts(s, K);
            TriMesh::with_flags(v, t, flags).unwrap()
        };
        row("  only corner points and triangle numbers", cost(&surfaces, |_, s| mesh_parts(s, K)));
        row("  with the tree, no options", cost(&surfaces, |_, s| mesh(s, TriMeshFlags::empty())));
        row("  tree and merging of equal points", cost(&surfaces, |_, s| mesh(s, TriMeshFlags::MERGE_DUPLICATE_VERTICES)));
        row("  tree and pseudo-normals, no merging", cost(&surfaces, |_, s| mesh(s, TriMeshFlags::ORIENTED)));
        row("height field", cost(&surfaces, |i, s| height_field(grids[i], s, K)));
    }
}

/// How far a vertical ray on a grid line is put beside it, game units.
const NUDGE: f32 = 0.02;

/// `v` beside the grid line it lies on, if it lies on one.
fn off_line(v: f32, spacing: f32) -> f32 {
    if (v - (v / spacing).round() * spacing).abs() < NUDGE { v + NUDGE } else { v }
}

/// Misses and the largest error of vertical rays on and between the grid lines; with
/// `nudge` a ray on a line is cast a hair beside it.
fn rays(grid: (i32, i32), s: &Surface, c: ColliderBuilder, k: f32, nudge: bool) -> (usize, usize, f32) {
    let mut world = PhysicsWorld::default();
    world.insert_collider(c, None);
    world.detect_collisions(&(), &());
    let (x0, y0) = (grid.0 as f32 * CELL_SIZE, grid.1 as f32 * CELL_SIZE);
    let (mut n, mut missed, mut worst) = (0, 0, 0.0f32);
    let last = s.side() - 1;
    // The cell's own border is left out: it is the neighbour's too.
    for r in 1..last {
        for c in 1..last {
            let (gx, gy) = (c as f32 * s.spacing(), r as f32 * s.spacing());
            let part = s.spacing() * (0.1 + 0.8 * ((r * 7 + c * 13) % 17) as f32 / 17.0);
            // On a corner, on a line of each direction, inside a square, on its diagonal.
            for (x, y) in [(gx, gy), (gx, gy + part), (gx + part, gy), (gx + part, gy + s.spacing() * 0.37), (gx + part, gy + part)] {
                if x >= CELL_SIZE || y >= CELL_SIZE {
                    continue;
                }
                n += 1;
                let (wx, wy) = (x0 + x, y0 + y);
                // The drawn height at the place the 32-bit position really names.
                let want = s.height_at(wx - x0, wy - y0).unwrap();
                let from = want + 1000.0;
                let (rx, ry) = if nudge { (off_line(wx, s.spacing()), off_line(wy, s.spacing())) } else { (wx, wy) };
                let ray = Ray::new(Vector::new(rx, ry, from) * k, Vector::new(0.0, 0.0, -1.0));
                match world.cast_ray(&ray, 2000.0 * k, true, QueryFilter::default()) {
                    Some((_, toi)) => worst = worst.max((from - toi / k - want).abs()),
                    None => missed += 1,
                }
            }
        }
    }
    (n, missed, worst)
}

/// Rays aimed from all sides at corners, lines and squares of the ground: how many find no
/// ground, and how many find it more than 0.5 units from where they were aimed at though
/// nothing stands before it (the ground there is a plane).
fn slanted() {
    use fnv_phys::{Filter, PhysParams, PhysWorld, PreparedTerrain};
    println!("\nslanted rays through PhysWorld at a sloping plane, aimed at corners, lines, diagonals, squares; of 40,000 each, without ground / beside the aim, and µs a ray");
    let plane = vec![(0..33 * 33).map(|i| (i % 33) as f32 * 24.0 + (i / 33) as f32 * 8.0).collect::<Vec<f32>>(); 9];
    for grid in [(0, 0), (3, -2), (149, 179), (299, 359)] {
        for field in [false, true] {
            let s = Surface::new(&block(&plane), spec(4)).unwrap();
            let mut w = PhysWorld::new(PhysParams::default());
            let make = if field { PreparedTerrain::height_field } else { PreparedTerrain::from_surface };
            w.insert_terrain(make(&PhysParams::default(), grid, &s));
            let (x0, y0) = (grid.0 as f32 * CELL_SIZE, grid.1 as f32 * CELL_SIZE);
            let q = w.queries();
            let mut seen = [[0usize; 2]; 4];
            let mut took = 0.0;
            for i in 0..160_000usize {
                let (c, r) = (20 + i * 7 % 89, 20 + i * 13 % 83);
                let part = s.spacing() * (0.1 + 0.8 * (i % 17) as f32 / 17.0);
                let place = i % 4;
                let (dx, dy) = [(0.0, 0.0), if i % 8 == 1 { (part, 0.0) } else { (0.0, part) }, (part, part), (part, s.spacing() * 0.37)][place];
                let (x, y) = (x0 + c as f32 * s.spacing() + dx, y0 + r as f32 * s.spacing() + dy);
                let aim = [x, y, s.height_at(x - x0, y - y0).unwrap()];
                // Along the lines of both directions, along the diagonal, and any way.
                let a = [0.0, std::f32::consts::FRAC_PI_2, std::f32::consts::FRAC_PI_4, i as f32 * 0.37][i / 4 % 4];
                let (side, up) = (300.0 * (1.0 + (i % 5) as f32), 400.0);
                let from = [aim[0] + side * a.cos(), aim[1] + side * a.sin(), aim[2] + up + side * 0.3];
                let d = [aim[0] - from[0], aim[1] - from[1], aim[2] - from[2]];
                let t = Instant::now();
                let hit = q.ray(from, d, 4000.0, &Filter::default());
                took += t.elapsed().as_secs_f64();
                match hit {
                    None => seen[place][0] += 1,
                    Some(h) => seen[place][1] += usize::from((0..3).any(|k| (h.point[k] - aim[k]).abs() > 0.5)),
                }
            }
            println!("  cell {grid:?} {:<12}: {seen:?}, {:.2} µs", if field { "height field" } else { "mesh" }, took / 160_000.0 * 1e6);
        }
    }
}

/// The rays the raw test loses on the mesh, by place on the grid, and again through `PhysWorld`.
fn lost_twice() {
    use fnv_phys::{Filter, PhysParams, PhysWorld, PreparedTerrain};
    let grid = (3, -2);
    let h = block_heights(grid);
    let s = Surface::new(&block(&h), spec(4)).unwrap();
    let mut raw = PhysicsWorld::default();
    raw.insert_collider(collider_surface(grid, &s, K), None);
    raw.detect_collisions(&(), &());
    let mut w = PhysWorld::new(PhysParams::default());
    w.insert_terrain(PreparedTerrain::from_surface(&PhysParams::default(), grid, &s));
    let q = w.queries();
    let (x0, y0) = (grid.0 as f32 * CELL_SIZE, grid.1 as f32 * CELL_SIZE);
    let mut shown = 0;
    for up in [100.0f32, 1000.0] {
        let mut n = [[0usize; 5]; 3];
        for r in 1..128 {
            for c in 1..128 {
                let (gx, gy) = (c as f32 * s.spacing(), r as f32 * s.spacing());
                let part = s.spacing() * (0.1 + 0.8 * ((r * 7 + c * 13) % 17) as f32 / 17.0);
                for (i, (x, y)) in [(gx, gy), (gx, gy + part), (gx + part, gy), (gx + part, gy + s.spacing() * 0.37), (gx + part, gy + part)].into_iter().enumerate() {
                    let (wx, wy) = (x0 + x, y0 + y);
                    let from = s.height_at(wx - x0, wy - y0).unwrap() + up;
                    let a = raw.cast_ray(&Ray::new(Vector::new(wx, wy, from) * K, Vector::new(0.0, 0.0, -1.0)), 2.0 * up * K, true, QueryFilter::default());
                    let b = q.ray([wx, wy, from], [0.0, 0.0, -1.0], 2.0 * up, &Filter::default());
                    // The same ray through the call that also returns the normal, which `PhysWorld` uses.
                    let d = raw.cast_ray_and_get_normal(&Ray::new(Vector::new(wx, wy, from) * K, Vector::new(0.0, 0.0, -1.0)), 2.0 * up * K, true, QueryFilter::default());
                    n[0][i] += usize::from(a.is_none());
                    n[1][i] += usize::from(b.is_none());
                    n[2][i] += usize::from(d.is_none());
                    if a.is_none() && shown < 5 {
                        shown += 1;
                        println!("  raw misses at x {gx} + {}, y {gy} + {}, from {from}; PhysWorld {:?}", x - gx, y - gy, b.map(|h| h.point));
                    }
                }
            }
        }
        println!("  from {up} above: raw {:?}, PhysWorld {:?}, raw with normal {:?} (corner, two lines, inside, diagonal)", n[0], n[1], n[2]);
    }
}

fn ray_check() {
    println!("\nvertical rays on corners, lines, diagonals and inside squares, lengths in metres:");
    for grid in [(0, 0), (3, -2), (75, 90), (149, 179), (-150, -180), (299, 359)] {
        for subdiv in [1usize, 2, 4] {
            let h = block_heights(grid);
            let s = Surface::new(&block(&h), spec(subdiv)).unwrap();
            let (n, m0, e0) = rays(grid, &s, collider_surface(grid, &s, K), K, false);
            let (_, m1, e1) = rays(grid, &s, height_field(grid, &s, K), K, false);
            let (_, m2, e2) = rays(grid, &s, height_field(grid, &s, K), K, true);
            println!("  cell {grid:?} {subdiv} x {subdiv}: {n} rays; missed / worst error in units: mesh {m0} / {e0:.3}; height field {m1} / {e1:.3}; beside the line {m2} / {e2:.3}");
        }
    }
}

/// Rays straight down through `PhysWorld`, as the game sends them, over many cells: how many
/// find no ground, by where on the grid they stand.
fn as_the_game_asks() {
    use fnv_phys::{Filter, PhysParams, PhysWorld, PreparedTerrain};
    println!("\nstraight down through PhysWorld, 17 x 17 cells round two places: rays without ground, of all, and the largest error in units");
    for (far, subdiv, field) in [(0, 1usize, false), (0, 1, true), (0, 4, false), (0, 4, true), (1, 4, false), (1, 4, true), (2, 4, false), (2, 4, true)] {
        let centre = [(0, 0), (141, 171), (291, 351)][far];
        let (mut corner, mut line, mut diagonal, mut inside) = ((0, 0), (0, 0), (0, 0), (0, 0));
        let (mut cells, mut worst) = (0, 0.0f32);
        for gy in -8..=8 {
            for gx in -8..=8 {
                let grid = (centre.0 + gx, centre.1 + gy);
                let h = block_heights(grid);
                let s = Surface::new(&block(&h), spec(subdiv)).unwrap();
                let mut w = PhysWorld::new(PhysParams::default());
                let make = if field { PreparedTerrain::height_field } else { PreparedTerrain::from_surface };
                w.insert_terrain(make(&PhysParams::default(), grid, &s));
                let (x0, y0) = (grid.0 as f32 * CELL_SIZE, grid.1 as f32 * CELL_SIZE);
                let q = w.queries();
                let mut ask = |x: f32, y: f32, n: &mut (usize, usize)| {
                    let want = s.height_at(x0 + x - x0, y0 + y - y0).unwrap();
                    let hit = q.ray([x0 + x, y0 + y, want + 100.0], [0.0, 0.0, -1.0], 200.0, &Filter::default());
                    let miss = hit.is_none();
                    if let Some(h) = hit {
                        worst = worst.max((h.point[2] - want).abs());
                    }
                    n.0 += usize::from(miss);
                    n.1 += 1;
                    miss
                };
                let mut any = false;
                let step = s.spacing();
                for r in 1..s.side() - 1 {
                    for c in 1..s.side() - 1 {
                        let (x, y) = (c as f32 * step, r as f32 * step);
                        any |= ask(x, y, &mut corner);
                        any |= ask(x + step * 0.25, y, &mut line);
                        any |= ask(x + step * 0.25, y + step * 0.25, &mut diagonal);
                        any |= ask(x + step * 0.25, y + step * 0.625, &mut inside);
                    }
                }
                cells += usize::from(any);
            }
        }
        let what = if field { "height field" } else { "mesh" };
        println!("  round {centre:?}, {subdiv} x {subdiv}, {what:<12}: corners {}/{}, lines {}/{}, diagonals {}/{}, inside {}/{}; cells with a miss {cells}/289; worst {worst:.3}", corner.0, corner.1, line.0, line.1, diagonal.0, diagonal.1, inside.0, inside.1);
    }
}

/// Where shapes let fall come to rest: the height of each and whether it sleeps.
fn rest(c: ColliderBuilder, s: &Surface, grid: (i32, i32)) -> Vec<([f32; 3], bool)> {
    let mut world = PhysicsWorld { gravity: Vector::new(0.0, 0.0, -9.81), ..Default::default() };
    world.integration_parameters.dt = 1.0 / 60.0;
    world.insert_collider(c.contact_skin(fnv_phys::world::TERRAIN_SHELL * K), None);
    let (x0, y0) = (grid.0 as f32 * CELL_SIZE, grid.1 as f32 * CELL_SIZE);
    let mut bodies = Vec::new();
    for i in 0..60 {
        let (x, y) = (300.0 + (i % 10) as f32 * 380.0, 300.0 + (i / 10) as f32 * 620.0);
        let z = s.height_at(x, y).unwrap() + 40.0;
        let shape = match i % 3 {
            0 => ColliderBuilder::cuboid(10.0 * K, 6.0 * K, 4.0 * K),
            1 => ColliderBuilder::cuboid(5.0 * K, 5.0 * K, 5.0 * K),
            _ => ColliderBuilder::capsule_x(8.0 * K, 3.0 * K),
        };
        let b = RigidBodyBuilder::dynamic().translation(Vector::new(x0 + x, y0 + y, z) * K);
        bodies.push(world.insert(b, shape.friction(0.7)).0);
    }
    for _ in 0..600 {
        world.step();
    }
    bodies
        .iter()
        .map(|&b| {
            let b = &world.bodies[b];
            let t = b.translation() / K;
            ([t.x - x0, t.y - y0, t.z], b.is_sleeping())
        })
        .collect()
}

fn rest_check() {
    println!("\n60 boxes and capsules let fall from 40 units, after 10 s:");
    for grid in [(0, 0), (149, 179)] {
        let h = block_heights(grid);
        let s = Surface::new(&block(&h), spec(4)).unwrap();
        let mesh = rest(collider_surface(grid, &s, K), &s, grid);
        let field = rest(height_field(grid, &s, K), &s, grid);
        // How high each lies over the drawn ground at its own place.
        let over = |v: &[([f32; 3], bool)]| -> Vec<f32> { v.iter().filter_map(|(p, _)| s.height_at(p[0], p[1]).map(|g| p[2] - g)).collect() };
        let say = |name: &str, v: &[([f32; 3], bool)]| {
            let mut o = over(v);
            o.sort_by(f32::total_cmp);
            let asleep = v.iter().filter(|b| b.1).count();
            println!("  cell {grid:?} {name:<12} asleep {asleep}/60, over the drawn ground: least {:.2}, middle {:.2}, most {:.2} units", o[0], o[o.len() / 2], o[o.len() - 1]);
        };
        say("mesh", &mesh);
        say("height field", &field);
        let mut apart: Vec<f32> = mesh.iter().zip(&field).map(|(a, b)| (0..3).map(|i| (a.0[i] - b.0[i]).powi(2)).sum::<f32>().sqrt()).collect();
        apart.sort_by(f32::total_cmp);
        println!("  cell {grid:?} the same shape on both: middle {:.2}, most {:.2} units apart", apart[apart.len() / 2], apart[apart.len() - 1]);
    }
}

fn main() {
    let only = std::env::args().nth(1).unwrap_or_default();
    if only.is_empty() || only == "time" {
        timing();
    }
    if only.is_empty() || only == "slanted" {
        slanted();
    }
    if only == "lost" {
        lost_twice();
    }
    if only.is_empty() || only == "rays" {
        ray_check();
        as_the_game_asks();
    }
    if only.is_empty() || only == "rest" {
        rest_check();
    }
}
