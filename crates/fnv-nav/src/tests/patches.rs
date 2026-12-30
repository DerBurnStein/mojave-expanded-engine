//! Walkable ground in patches ([`crate::patches`]) against the pass over all triangles
//! ([`crate::ground`]), on synthetic navmeshes.

use super::{flat, graph, grid, link, seam, W};
use crate::graph::{EdgeKind, NavGraph, NavMesh, NavTri, NONE};
use crate::obstacles::Obstacle;
use crate::patches::{Limits, Patches};
use crate::path::PathParams;
use crate::record::{link_kind, tri_flags, NavMeshRecord};
use std::collections::HashMap;

const SLOPE: f32 = 45.0;

/// Numbers that look random and are the same every time.
struct Roll(u64);

impl Roll {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// A row of `n` navmeshes of 8 by 8 squares of 30 units, narrower than the widest actor's
/// clearance, with holes, hills, water, ground closed to large creatures, and a few drops.
fn row(roll: &mut Roll, n: usize) -> NavGraph {
    let mut meshes: Vec<NavMeshRecord> = (0..n)
        .map(|k| {
            let holes: Vec<(usize, usize)> = (0..14).map(|_| (roll.below(8), roll.below(8))).collect();
            let hills: Vec<f32> = (0..81).map(|_| if roll.below(7) == 0 { 90.0 } else { 0.0 }).collect();
            let left = k as f32 * 240.0;
            let mut m = grid(k as u32 + 1, [left, 0.0], 8, 8, 30.0, &holes, |x, y| {
                let (i, j) = (((x - left) / 30.0).round() as usize, (y / 30.0).round() as usize);
                // The outer columns are level, so that the borders meet.
                if i == 0 || i == 8 { 0.0 } else { hills[i + 9 * j] }
            });
            for t in &mut m.triangles {
                t.flags |= match roll.below(8) {
                    0 => tri_flags::WATER,
                    1 => tri_flags::NO_LARGE_CREATURES,
                    _ => 0,
                };
            }
            m
        })
        .collect();
    for k in 1..n {
        let (a, b) = meshes.split_at_mut(k);
        seam(&mut a[k - 1], &mut b[0], link_kind::PORTAL);
    }
    for _ in 0..n {
        let (a, b) = (roll.below(n), roll.below(n));
        let (t, to) = (roll.below(meshes[a].triangles.len()), roll.below(meshes[b].triangles.len()));
        let to_form = meshes[b].form_id;
        if let Some(e) = (0..3).find(|&e| meshes[a].triangles[t].edges[e] == -1) {
            link(&mut meshes[a], t, e, to_form, to, link_kind::LEDGE_DOWN);
        }
    }
    let all: Vec<_> = meshes.into_iter().map(|m| (m, W)).collect();
    graph(&all)
}

fn kinds() -> Vec<PathParams> {
    let mut out = Vec::new();
    for radius in [10.0, 24.0, 31.0, 40.0] {
        for (water, large) in [(true, false), (false, false), (true, true)] {
            for max_slope_deg in [None, Some(SLOPE)] {
                for ledges in [false, true] {
                    out.push(PathParams { radius, water, large, max_slope_deg, ledges, ..PathParams::default() });
                }
            }
        }
    }
    out
}

/// The same triangles are closed, and the same ones are on one ground, whatever the labels
/// are called. How many grounds there are.
fn same(g: &NavGraph, patches: &Patches, p: &PathParams) -> usize {
    let tris: Vec<u32> = (0..g.tris.len() as u32).collect();
    let (old, limits) = (g.ground(&tris, p), Limits::from(p));
    assert!(patches.tell(&limits));
    let joined = patches.joined(&limits);
    let (mut there, mut back) = (HashMap::new(), HashMap::new());
    for (&t, &a) in tris.iter().zip(&old.0) {
        let b = patches.label(g, &joined, t);
        assert_eq!(a == NONE, b == NONE, "triangle {t}, {p:?}");
        if a != NONE {
            assert_eq!(*there.entry(a).or_insert(b), b, "triangle {t}, {p:?}");
            assert_eq!(*back.entry(b).or_insert(a), a, "triangle {t}, {p:?}");
        }
    }
    there.len()
}

#[test]
fn patches_tell_what_the_triangles_tell() {
    let mut roll = Roll(0x2545_F491_4F6C_DD1D);
    let mut grounds = 0;
    for _ in 0..40 {
        let g = row(&mut roll, 4);
        let patches = Patches::new(&g, Some(SLOPE));
        for p in kinds() {
            grounds += same(&g, &patches, &p);
        }
    }
    assert!(grounds > 5_000, "only {grounds} grounds: the meshes say nothing");
}

#[test]
fn other_slopes_and_wider_actors_are_not_told() {
    let g = row(&mut Roll(7), 2);
    let patches = Patches::new(&g, Some(SLOPE));
    for p in [PathParams { radius: 41.0, ..PathParams::default() }, PathParams { max_slope_deg: Some(30.0), ..PathParams::default() }] {
        assert!(!patches.tell(&Limits::from(&p)), "{p:?}");
    }
}

/// After a change only the navmeshes it touches are looked at, and the patches are those a
/// fresh look at everything makes.
#[test]
fn a_change_is_worked_out_where_it_is() {
    let mut roll = Roll(0x9E37_79B9_7F4A_7C15);
    let mut looked_at = 0;
    for _ in 0..20 {
        let mut g = row(&mut roll, 12);
        let mut patches = Patches::new(&g, Some(SLOPE));
        for _ in 0..12 {
            let m = roll.below(12);
            if roll.below(4) == 0 {
                let on = g.meshes[m].enabled;
                g.meshes[m].enabled = !on;
            } else {
                g.cut.resize(g.tris.len(), 0);
                for _ in 0..6 {
                    let t = g.meshes[m].first_tri as usize + roll.below(g.meshes[m].tri_count as usize);
                    g.cut[t] = 1 - g.cut[t];
                }
            }
            looked_at += patches.redo(&g, &[m as u32]);
            assert!(patches == Patches::new(&g, Some(SLOPE)), "navmesh {m}");
        }
        for p in kinds() {
            same(&g, &patches, &p);
        }
    }
    // Itself, one on each side, and those a drop joins it to: some 5 of 12.
    assert!(looked_at < 240 * 6, "{looked_at} navmeshes for 240 changes");
}

/// `grounds_apart` by patches says what it says by triangles.
#[test]
fn apart_by_patches_is_apart_by_triangles() {
    let mut roll = Roll(0xD1B5_4A32_D192_ED03);
    let (mut apart, mut joined) = (0, 0);
    for _ in 0..10 {
        let g = row(&mut roll, 3);
        for p in kinds() {
            // Before the patches are worked out nothing is denied.
            assert_eq!(g.apart_by_patches(0, g.tris.len() as u32 - 1, &p, false), Some(false));
            for _ in 0..60 {
                let (a, b) = (roll.below(g.tris.len()) as u32, roll.below(g.tris.len()) as u32);
                let by_triangles = g.grounds_apart(a, b, W, &p, true);
                assert_eq!(g.apart_by_patches(a, b, &p, true), Some(by_triangles), "{a} to {b}, {p:?}");
                assert_eq!(g.apart_by_patches(a, b, &p, false), Some(by_triangles), "known by now");
                if by_triangles { apart += 1 } else { joined += 1 }
            }
        }
    }
    assert!(apart > 1_000 && joined > 1_000, "{apart} apart, {joined} joined");
}

/// Navmeshes switched and obstacles coming and going: the patches kept say what those worked
/// out afresh say.
#[test]
fn patches_are_kept_over_changes_of_the_ground() {
    let mut roll = Roll(0xA076_1D64_78BD_642F);
    let p = PathParams { water: false, max_slope_deg: Some(SLOPE), ..PathParams::default() };
    let mut cut = 0;
    for _ in 0..10 {
        let mut g = row(&mut roll, 8);
        g.set_obstacles((0..6).map(|k| obstacle(0x100 + k, [roll.below(8 * 240) as f32, roll.below(240) as f32])).collect(), |_| false);
        assert!(!g.obstacles.is_empty());
        g.apart_by_patches(0, 1, &p, true);
        for step in 0..12 {
            match step % 3 {
                0 => {
                    let form = 1 + roll.below(8) as u32;
                    let on = g.meshes[form as usize - 1].enabled;
                    assert!(g.set_enabled(form, !on));
                }
                1 => {
                    let switches = (0..3).map(|_| (1 + roll.below(8) as u32, roll.below(2) == 0)).collect();
                    g.apply_switches(&switches);
                }
                _ => {
                    let known: Vec<(u32, bool)> = g.obstacles.iter().map(|(&r, o)| (r, !o.enabled)).collect();
                    cut += g.sync_obstacles(known).len();
                }
            }
            let kept = g.by_patches.lock().unwrap().patches.clone();
            assert!(kept.is_some_and(|k| k == Patches::new(&g, Some(SLOPE))), "step {step}");
            for _ in 0..40 {
                let (a, b) = (roll.below(g.tris.len()) as u32, roll.below(g.tris.len()) as u32);
                assert_eq!(g.apart_by_patches(a, b, &p, true), Some(g.grounds_apart(a, b, W, &p, true)));
            }
        }
    }
    assert!(cut > 100, "only {cut} obstacles came or went");
}

/// A door's lock leaves the ground as it is: what the patches tell is still known, with
/// nothing worked out anew.
#[test]
fn a_doors_lock_leaves_the_patches() {
    let mut roll = Roll(0x8EBC_6AF0_9C88_C6E3);
    let p = PathParams { water: false, max_slope_deg: Some(SLOPE), ..PathParams::default() };
    let mut apart = 0;
    for _ in 0..10 {
        let mut g = row(&mut roll, 3);
        let pairs: Vec<(u32, u32)> = (0..60).map(|_| (roll.below(g.tris.len()) as u32, roll.below(g.tris.len()) as u32)).collect();
        let before: Vec<_> = pairs.iter().map(|&(a, b)| g.apart_by_patches(a, b, &p, true)).collect();
        let stamp = g.ways_stamp();
        g.set_door_lock(7, Some(crate::graph::DoorLock { level: 25, key: None }));
        assert_ne!(g.ways_stamp(), stamp);
        for (&(a, b), told) in pairs.iter().zip(&before) {
            assert_eq!(g.apart_by_patches(a, b, &p, false), *told, "{a} to {b}");
        }
        apart += before.iter().filter(|&&told| told == Some(true)).count();
    }
    assert!(apart > 50, "only {apart} apart");
}

/// The answers of `g` for `pairs`, then once more with nothing kept: the same.
fn as_afresh(g: &NavGraph, pairs: &[(u32, u32)], p: &PathParams) {
    let kept: Vec<_> = pairs.iter().map(|&(a, b)| g.apart_by_patches(a, b, p, true)).collect();
    *g.by_patches.lock().unwrap() = Default::default();
    for (&(a, b), told) in pairs.iter().zip(&kept) {
        assert_eq!(g.apart_by_patches(a, b, p, true), *told, "{a} to {b}");
    }
}

/// A navmesh of no space is switched without the areas being worked out again. Its patches
/// have other numbers all the same.
#[test]
fn a_navmesh_without_a_space_is_switched() {
    let mut roll = Roll(0x589A_64FD_1B2C_9A27);
    let p = PathParams { water: false, max_slope_deg: Some(SLOPE), ..PathParams::default() };
    let mut g = row(&mut roll, 3);
    g.meshes[2].space = None;
    let pairs: Vec<(u32, u32)> = (0..200).map(|_| (roll.below(g.tris.len()) as u32, roll.below(g.tris.len()) as u32)).collect();
    for on in [false, true, false, true] {
        assert!(g.set_enabled(3, on));
        as_afresh(&g, &pairs, &p);
        // Known again, for the next switch to find.
        g.apart_by_patches(0, 1, &p, true);
    }
}

/// Searches on rayon's threads: none waits for ever for the patches another one makes.
#[test]
fn patches_are_made_among_searches_on_rayons_threads() {
    use rayon::prelude::*;
    let mut roll = Roll(0xE703_7ED1_A0B4_28DB);
    let g = row(&mut roll, 3 * crate::patches::AT_ONCE);
    let far = g.tris.len() as u32 - 1;
    for _ in 0..30 {
        *g.by_patches.lock().unwrap() = Default::default();
        let told: Vec<_> = (0..256u32).into_par_iter().map(|k| g.apart_by_patches(k, far - k, &PathParams::default(), true)).collect();
        assert!(told.iter().all(Option::is_some));
    }
    assert!(g.by_patches.lock().unwrap().patches.as_ref() == Some(&Patches::new(&g, None)));
}

/// A runtime region that was taken away stays away, and nothing leads out of or into it.
#[test]
fn a_region_taken_away_leaves_nothing_behind() {
    let region = |form_id: u32, x: f32| crate::runtime_patch::RuntimeNavRegion {
        form_id,
        space: W,
        triangles: vec![[[x, 0.0, 0.0], [x + 100.0, 0.0, 0.0], [x + 100.0, 100.0, 0.0]], [[x, 0.0, 0.0], [x + 100.0, 100.0, 0.0], [x, 100.0, 0.0]]],
    };
    let mut g = graph(&[(grid(1, [0.0, 0.0], 1, 1, 100.0, &[], flat), W)]);
    let own = g.tris.len() as u32;
    let (first, second) = (0xFE7F_D001, 0xFE7F_D002);
    assert_eq!(g.upsert_runtime_region(&region(first, 100.0)), 2);
    assert_eq!(g.upsert_runtime_region(&region(second, 200.0)), 2);
    let into = |g: &NavGraph, a: std::ops::Range<u32>, b: std::ops::Range<u32>| g.tris[a.start as usize..a.end as usize].iter().any(|t| t.next.iter().any(|n| b.contains(n)));
    let (one, two) = (own..own + 2, own + 2..own + 4);
    assert!(into(&g, 0..own, one.clone()) && into(&g, one.clone(), 0..own) && into(&g, two.clone(), one.clone()) && into(&g, one.clone(), two.clone()));
    assert!(g.remove_runtime_region(first));
    assert!(!into(&g, 0..own, one.clone()) && !into(&g, one.clone(), 0..own) && !into(&g, two.clone(), one.clone()) && !into(&g, one, two));
    g.apply_switches(&Default::default());
    assert!(!g.meshes[1].enabled && g.meshes[2].enabled);
    // The patches kept over a switch of the ground beside it are those made afresh.
    let p = PathParams::default();
    g.apart_by_patches(0, own + 2, &p, true);
    for on in [false, true] {
        assert!(g.set_enabled(1, on));
        assert!(g.by_patches.lock().unwrap().patches.as_ref() == Some(&Patches::new(&g, None)));
        assert_eq!(g.apart_by_patches(0, own + 2, &p, true), Some(g.grounds_apart(0, own + 2, W, &p, true)));
    }
}

/// A box of 60 by 60 units that is not there when the game starts.
fn obstacle(reference: u32, at: [f32; 2]) -> Obstacle {
    let bounds = ([-30.0, -30.0, 0.0], [30.0, 30.0, 100.0]);
    Obstacle { reference, space: W, position: [at[0], at[1], 0.0], rotation: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0], scale: 1.0, bounds, initially_enabled: false }
}

/// `times` copies of `base` one after the other, the east end of each joined to the west end
/// of the next. All lie at the same place: the grounds do not ask where a triangle is. Only
/// what the grounds need is there (no buckets, no areas), to keep the memory small.
fn many(base: &NavGraph, times: usize) -> NavGraph {
    let (nt, nv, nm) = (base.tris.len() as u32, base.vertices.len() as u32, base.meshes.len() as u32);
    let x = |t: u32, e: usize| {
        let tri = &base.tris[t as usize];
        let (a, b) = (base.vertices[tri.v[e] as usize], base.vertices[tri.v[(e + 1) % 3] as usize]);
        (tri.kind[e] == EdgeKind::Boundary && a[0] == b[0]).then_some((a[0], (a[1] + b[1]) / 2.0))
    };
    let (low, high) = base.vertices.iter().fold((f32::MAX, f32::MIN), |r, v| (r.0.min(v[0]), r.1.max(v[0])));
    let ends = |at: f32| -> Vec<(u32, usize, f32)> {
        let all = (0..nt).flat_map(|t| (0..3).map(move |e| (t, e)));
        all.filter_map(|(t, e)| x(t, e).filter(|p| p.0 == at).map(|p| (t, e, p.1))).collect()
    };
    let (west, east) = (ends(low), ends(high));
    let pairs: Vec<_> = east.iter().filter_map(|a| west.iter().find(|b| b.2 == a.2).map(|b| (a.0, a.1, b.0, b.1))).collect();
    assert!(!pairs.is_empty());
    let mut g = NavGraph::default();
    g.tris = Vec::with_capacity(nt as usize * times);
    g.vertices = Vec::with_capacity(nv as usize * times);
    g.boundary_vertex = Vec::with_capacity(nv as usize * times);
    g.up = Vec::with_capacity(nt as usize * times);
    for k in 0..times as u32 {
        g.tris.extend(base.tris.iter().map(|t| NavTri { mesh: t.mesh + k * nm, v: t.v.map(|v| v + k * nv), next: t.next.map(|n| if n == NONE { NONE } else { n + k * nt }), ..*t }));
        g.vertices.extend_from_slice(&base.vertices);
        g.boundary_vertex.extend_from_slice(&base.boundary_vertex);
        g.up.extend_from_slice(&base.up);
        g.meshes.extend(base.meshes.iter().map(|m| NavMesh { form_id: m.form_id + k * nm, first_tri: m.first_tri + k * nt, first_vertex: m.first_vertex + k * nv, ..m.clone() }));
        if k > 0 {
            for &(a, e, b, f) in &pairs {
                let (a, b) = (a + (k - 1) * nt, b + k * nt);
                (g.tris[a as usize].next[e], g.tris[a as usize].kind[e]) = (b, EdgeKind::Portal);
                (g.tris[b as usize].next[f], g.tris[b as usize].kind[f]) = (a, EdgeKind::Portal);
            }
        }
    }
    g.area_triangles.insert(W, (0..g.tris.len() as u32).collect());
    g
}

/// What it costs, by hand: `cargo test --release -p fnv-nav --lib -- --ignored --nocapture
/// patch_timings`. `NAV_PATCH_MTRIS`: how many million triangles (28 need about 2 GB).
#[test]
#[ignore = "prints timings"]
fn patch_timings() {
    let millions = std::env::var("NAV_PATCH_MTRIS").unwrap_or_else(|_| "1".into());
    let mut roll = Roll(0x2545_F491_4F6C_DD1D);
    // A hundred navmeshes of a cell each, about 280 triangles, with things standing on them.
    let mut meshes: Vec<NavMeshRecord> = (0..100)
        .map(|k| {
            let holes: Vec<(usize, usize)> = (0..6).map(|_| (1 + roll.below(10), roll.below(12))).collect();
            let mut m = grid(k as u32 + 1, [k as f32 * 4080.0, 0.0], 12, 12, 340.0, &holes, flat);
            // Some water in every eighth navmesh, and ground that is patches of its own.
            if k % 8 == 0 {
                m.triangles.iter_mut().take(24).for_each(|t| t.flags |= tri_flags::WATER);
            }
            for _ in 0..8 {
                let t = roll.below(m.triangles.len());
                m.triangles[t].flags |= tri_flags::NO_LARGE_CREATURES;
            }
            m
        })
        .collect();
    for k in 1..meshes.len() {
        let (a, b) = meshes.split_at_mut(k);
        seam(&mut a[k - 1], &mut b[0], link_kind::PORTAL);
    }
    let base = graph(&meshes.into_iter().map(|m| (m, W)).collect::<Vec<_>>());
    let ms = |t: std::time::Instant| t.elapsed().as_secs_f64() * 1e3;
    for n in millions.split(',').map(|n| n.trim().parse::<f64>().expect("a number") * 1e6) {
        let g = many(&base, (n / base.tris.len() as f64).ceil() as usize);
        println!("{} navmeshes, {} triangles", g.meshes.len(), g.tris.len());
        let p = PathParams { water: false, max_slope_deg: Some(SLOPE), ..PathParams::default() };
        let t = std::time::Instant::now();
        let old = g.ground(&g.area_triangles[&W], &p);
        println!("  before: one pass over the triangles, for each kind of actor: {:.1} ms", ms(t));
        let t = std::time::Instant::now();
        let mut patches = Patches::new(&g, Some(SLOPE));
        println!("  after: dividing everything once: {:.1} ms, {:?} patches and links", ms(t), patches.size());
        let limits = Limits::from(&p);
        let t = std::time::Instant::now();
        let joined = patches.joined(&limits);
        println!("  after: joining for each kind of actor: {:.2} ms", ms(t));
        let t = std::time::Instant::now();
        let last = g.tris.len() as u64;
        let ask = |i: u64| ((i * 7_919) % last, (i * 104_729) % last);
        let apart = (0..100_000u64).filter(|&i| patches.label(&g, &joined, ask(i).0 as u32) != patches.label(&g, &joined, ask(i).1 as u32)).count();
        println!("  after: a question: {:.5} ms", ms(t) / 1e5);
        let by_triangles = (0..100_000u64).filter(|&i| old.0[ask(i).0 as usize] != old.0[ask(i).1 as usize]).count();
        assert_eq!(apart, by_triangles);
        let t = std::time::Instant::now();
        let looked_at = patches.redo(&g, &[g.meshes.len() as u32 / 2]);
        println!("  after: one navmesh changed: {:.3} ms, {looked_at} navmeshes looked at", ms(t));
    }
}
