//! How long [`NavGraph::assemble`] takes for a worldspace of many navmeshes, and lookups of
//! points in it. Made-up ground, no game data.
//!
//! cargo run --release -p fnv-nav --example assemble_timings [cells to a side, 333]

use fnv_nav::graph::{NavGraph, Space};
use fnv_nav::record::{NavMeshRecord, Triangle};
use std::hint::black_box;
use std::time::Instant;

const CELL: f32 = 4096.0;
/// Squares of a cell's navmesh, each of two triangles: 264 triangles a cell.
const ACROSS: usize = 12;
const DOWN: usize = 11;

fn cell(form_id: u32, x: f32, y: f32) -> NavMeshRecord {
    let vid = |i: usize, j: usize| (j * (ACROSS + 1) + i) as u16;
    let at = |i: isize, j: isize, half: isize| {
        let inside = (0..ACROSS as isize).contains(&i) && (0..DOWN as isize).contains(&j);
        if inside { ((j * ACROSS as isize + i) * 2 + half) as i16 } else { -1 }
    };
    let (w, h) = (CELL / ACROSS as f32, CELL / DOWN as f32);
    let vertices = (0..=DOWN).flat_map(|j| (0..=ACROSS).map(move |i| [x + i as f32 * w, y + j as f32 * h, (i * j) as f32])).collect();
    let mut triangles = Vec::with_capacity(ACROSS * DOWN * 2);
    for j in 0..DOWN {
        for i in 0..ACROSS {
            let (a, b, c, d) = (vid(i, j), vid(i + 1, j), vid(i + 1, j + 1), vid(i, j + 1));
            let (i, j) = (i as isize, j as isize);
            triangles.push(Triangle { v: [a, b, c], edges: [at(i, j - 1, 1), at(i + 1, j, 1), at(i, j, 1)], flags: 0, cover: 0 });
            triangles.push(Triangle { v: [a, c, d], edges: [at(i, j, 0), at(i, j + 1, 0), at(i - 1, j, 0)], flags: 0, cover: 0 });
        }
    }
    NavMeshRecord { form_id, vertices, triangles, ..Default::default() }
}

fn main() {
    let side: usize = std::env::args().nth(1).map_or(333, |a| a.parse().expect("cells to a side"));
    let corner = -(side as f32) / 2.0 * CELL;
    let place = |n: usize| (corner + (n % side) as f32 * CELL, corner + (n / side) as f32 * CELL);
    let space = Space::World(0x3C);
    let records: Vec<NavMeshRecord> = (0..side * side).map(|n| cell(0x0100_0000 + n as u32, place(n).0, place(n).1)).collect();
    let input: Vec<_> = records.iter().map(|r| (r, None, Some(space))).collect();
    let t = Instant::now();
    let g = NavGraph::assemble(&input);
    println!("{} navmeshes, {} triangles: assembled in {:.2} s", g.meshes.len(), g.tris.len(), t.elapsed().as_secs_f64());

    // The same places every time, spread over the worldspace.
    let points: Vec<[f32; 2]> = (0..1_000_000u64)
        .map(|n| {
            let r = (n + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            [r >> 40, (r >> 16) & 0xFF_FFFF].map(|v| corner + v as f32 / 16_777_216.0 * side as f32 * CELL)
        })
        .collect();
    let t = Instant::now();
    let found: usize = points.iter().map(|p| black_box(g.candidates(space, p[0], p[1])).len()).sum();
    println!("a bucket's list: {:.0} ns, {:.1} triangles on average", t.elapsed().as_secs_f64() * 1e3, found as f64 / 1e6);
    let t = Instant::now();
    let near: usize = points[..100_000].iter().map(|p| black_box(g.triangles_near(space, p[0], p[1], 600.0)).len()).sum();
    println!("triangles within 600 units: {:.2} us, {:.1} on average", t.elapsed().as_secs_f64() * 10.0, near as f64 / 1e5);
    // For a look at the process's memory from outside.
    if let Some(s) = std::env::args().nth(2).and_then(|a| a.parse().ok()) {
        std::thread::sleep(std::time::Duration::from_secs(s));
    }
}
