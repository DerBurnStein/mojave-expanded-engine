//! The shapes on small made-up models with made-up pictures.

use super::courses::{joints, Picture};
use super::find::{find, Part};
use super::find_tests::Shape;
use super::shape::*;
use super::splinters::splinters;
use super::v3::V3;
use std::collections::HashMap;

/// Planks that lie: 12 units high, with a dark joint at each multiple of 12, and grain of its own for each.
fn planks() -> Picture {
    let mut light = Vec::new();
    for y in 0..256u32 {
        for x in 0..256u32 {
            // `v` runs down and is -z / 256: dot 256 - z.
            let z = 256 - y;
            let grain = (z * 37 + (x / 24) * 11) % 23;
            light.push(if z % 12 < 2 { 15 } else { 120 + grain as u8 + ((z / 12) * 17 % 40) as u8 });
        }
    }
    Picture { width: 256, height: 256, light, alpha: Vec::new() }
}

fn plain() -> Picture {
    let light = (0..256u32 * 256).map(|i| 100 + (i.wrapping_mul(2_654_435_761) >> 28) as u8).collect();
    Picture { width: 256, height: 256, light, alpha: Vec::new() }
}

fn skin<'a>(s: &'a Shape, material: Material, picture: &'a Picture, solid: bool) -> Skin<'a> {
    Skin { at: &s.at, uv: &s.uv, colour: &[], triangles: &s.tris, solid, material, picture: Some(picture) }
}

fn made(s: &Shape, material: Material, picture: &Picture, seed: u64) -> Added {
    let edges = find(&[s.part()]);
    let mut out = shape(&edges, &[skin(s, material, picture, true)], seed, &Limits::BUILDING);
    assert_eq!(out.len(), 1);
    out.remove(0)
}

const OUT: f32 = Limits::BUILDING.out;

const LO: [f32; 3] = [0.0; 3];
const HI: [f32; 3] = [240.0, 200.0, 150.0];

fn house() -> Shape {
    let mut s = Shape::default();
    s.solid(LO, HI);
    s
}

/// Whether the corners of this model have boards.
fn boards(seed: u64) -> bool {
    Dice::new(!seed, V3::default()).chance(super::wood::BOARDS)
}

const ALL: [Material; 6] = [Material::Wood, Material::Brick, Material::Concrete, Material::Plaster, Material::Metal, Material::Other];

fn sound(a: &Added) {
    let n = a.at.len();
    assert!(n == a.normals.len() && n == a.uv.len() && n == a.colour.len());
    assert!(a.triangles.iter().flatten().all(|i| (*i as usize) < n));
    assert!(a.at.iter().all(|p| p.finite()) && a.normals.iter().all(|p| (p.len() - 1.0).abs() < 1e-3));
    assert!(a.uv.iter().flatten().all(|v| v.is_finite()) && a.colour.iter().flatten().all(|v| (0.0..=1.6).contains(v)));
}

/// How far a place is outside of a box.
fn outside(p: V3, lo: [f32; 3], hi: [f32; 3]) -> f32 {
    p.array().iter().zip(lo).zip(hi).map(|((p, lo), hi)| (lo - p).max(p - hi)).fold(f32::MIN, f32::max)
}

#[test]
fn every_material_gives_a_box_a_shape_within_its_limits() {
    for (m, picture) in ALL.iter().flat_map(|m| [(m, planks()), (m, plain())]) {
        for seed in 0..12 {
            let a = made(&house(), *m, &picture, seed);
            sound(&a);
            assert!(a.triangles.len() > 60, "{m:?}: {}", a.triangles.len());
            let far = a.at.iter().map(|p| outside(*p, LO, HI)).fold(f32::MIN, f32::max);
            assert!(far > 0.3 && far <= OUT + 0.01, "{m:?} seed {seed} stands out {far}");
        }
    }
}

#[test]
fn above_what_one_can_touch_it_may_stand_out_more_and_far_up_there_is_nothing() {
    let (mut s, picture) = (Shape::default(), planks());
    let hi = [200.0, 200.0, 2000.0];
    s.solid(LO, hi);
    let mut high = 0.0f32;
    for seed in 0..8 {
        let a = made(&s, Material::Wood, &picture, seed);
        sound(&a);
        assert!(a.at.iter().filter(|p| p.2 < Limits::BUILDING.touch - 20.0).all(|p| outside(*p, LO, hi) <= OUT + 0.01));
        high = high.max(a.at.iter().map(|p| outside(*p, LO, hi)).fold(0.0, f32::max));
    }
    assert!(high > OUT + 0.5 && high <= Limits::BUILDING.out_high + 0.01, "{high}");
    // The top of a tower is far above the second limit.
    let mut top = Shape::default();
    top.solid([0.0, 0.0, 1500.0], [200.0, 200.0, 1700.0]).solid([400.0, 0.0, 0.0], [420.0, 20.0, 20.0]);
    assert!(made(&top, Material::Concrete, &picture, 1).at.iter().all(|p| p.2 < 100.0));
}

/// Where the new surface has a rim, that rim lies in the old wall: nobody can look behind it.
#[test]
fn no_new_piece_is_open() {
    for (m, picture) in ALL.iter().flat_map(|m| [(m, planks()), (m, plain())]) {
        for seed in 0..12 {
            let a = made(&house(), *m, &picture, seed);
            let key = |i: u32| a.at[i as usize].array().map(|v| (v * 64.0).round() as i32);
            let mut sides: HashMap<[[i32; 3]; 2], i32> = HashMap::new();
            for t in &a.triangles {
                for k in 0..3 {
                    let (p, q) = (key(t[k]), key(t[(k + 1) % 3]));
                    if p != q {
                        *sides.entry([p.min(q), p.max(q)]).or_default() += 1;
                    }
                }
            }
            let (mut open, mut all) = (0.0, 0.0);
            for (side, n) in sides {
                let [p, q] = side.map(|p| V3(p[0] as f32 / 64.0, p[1] as f32 / 64.0, p[2] as f32 / 64.0));
                all += (q - p).len();
                if n == 1 && outside(p, LO, HI).max(outside(q, LO, HI)) > 0.16 {
                    open += (q - p).len();
                }
            }
            // Nails, cracks and splinters are loose sheets on a closed surface.
            let loose = if *m == Material::Wood { 0.12 } else { 0.0 };
            assert!(open <= all * loose + 0.01, "{m:?} seed {seed}: {open} of {all} units are open");
        }
    }
}

#[test]
fn the_same_place_gets_the_same_shape_and_two_corners_do_not() {
    assert_eq!(seed_of("Architecture/A.nif"), seed_of("architecture\\a.nif"));
    assert_ne!(seed_of("architecture\\a.nif"), seed_of("architecture\\b.nif"));
    let (s, picture) = (house(), planks());
    for m in ALL {
        let (a, b) = (made(&s, m, &picture, 3), made(&s, m, &picture, 3));
        assert_eq!(a.at, b.at);
        assert_eq!(a.triangles, b.triangles);
        assert_ne!(a.at, made(&s, m, &picture, 4).at);
        // The upright corners at (0, 0) and (240, 0), the second mirrored on the first.
        let of = |x: f32, turn: f32| {
            let mut v: Vec<[i32; 3]> = a.at.iter().filter(|p| (p.0 - x).abs() < 20.0 && p.1 < 20.0 && p.2 > 20.0 && p.2 < 130.0).map(|p| [(p.0 - x) * turn, p.1, p.2].map(|v| (v * 8.0) as i32)).collect();
            v.sort();
            v
        };
        let (one, other) = (of(0.0, 1.0), of(240.0, -1.0));
        assert!(one.len() > 8 && other.len() > 8);
        assert_ne!(one, other, "{m:?}");
    }
}

/// At these heights of the corner at (240, 0), does a board cover the wall at y = 0? Its picture is turned: going up
/// one moves along the grain.
fn board_there(a: &Added) -> Vec<bool> {
    let x = 236.0;
    let mut out = vec![false; 70];
    for t in &a.triangles {
        let [p, q, r] = t.map(|i| a.at[i as usize]);
        let n = (q - p).cross(r - p).unit().unwrap();
        if n.1 > -0.9 || p.1.min(q.1).min(r.1) > -0.5 {
            continue;
        }
        let cross = |a: V3, b: V3, c: [f32; 2]| (b.0 - a.0) * (c[1] - a.2) - (b.2 - a.2) * (c[0] - a.0);
        let all = cross(p, q, [r.0, r.2]);
        // The picture's change over one unit up.
        let up = |z: f32| {
            let w = [cross(q, r, [x, z]) / all, cross(r, p, [x, z]) / all, cross(p, q, [x, z]) / all];
            (w.iter().all(|w| *w >= 0.0)).then(|| [0, 1].map(|k| (0..3).map(|i| w[i] * a.uv[t[i] as usize][k]).sum::<f32>()))
        };
        for (i, there) in out.iter_mut().enumerate() {
            let z = 5.0 + 2.0 * i as f32;
            if let (Some(a), Some(b)) = (up(z), up(z + 0.05)) {
                *there |= (b[0] - a[0]).abs() > 3.0 * (b[1] - a[1]).abs();
            }
        }
    }
    out
}

#[test]
fn most_corners_have_boards_with_their_grain_along_them_and_a_third_a_gap() {
    let (s, picture) = (house(), planks());
    let (mut whole, mut broken) = (0, 0);
    for seed in 0..320 {
        let there = board_there(&made(&s, Material::Wood, &picture, seed));
        if !boards(seed) {
            assert!(there.iter().all(|t| !t), "no boards on this model");
            continue;
        }
        assert!(there.iter().filter(|t| **t).count() > 35, "{there:?}");
        // A joint between two pieces is not a gap.
        if there.windows(4).any(|w| w.iter().all(|t| !t)) { broken += 1 } else { whole += 1 }
    }
    assert!(whole + broken > 210 && whole + broken < 270, "{whole} + {broken}");
    let share = broken as f32 / (whole + broken) as f32;
    assert!((0.25..0.42).contains(&share), "{broken} of {} have a gap", whole + broken);
}

#[test]
fn neighbouring_planks_end_differently() {
    let (s, picture) = (house(), planks());
    let a = made(&s, Material::Wood, &picture, (0..).find(|s| !boards(*s)).unwrap());
    // The corner at (240, 200): how far out is each plank, on either side?
    let ends: Vec<f32> = (1..11)
        .map(|k| {
            let z = k as f32 * 12.0 + 6.0;
            a.at.iter().filter(|p| (p.2 - z).abs() < 5.0 && p.0 > 230.0 && p.1 > 190.0).map(|p| (p.0 - 240.0).max(p.1 - 200.0)).fold(0.0, f32::max)
        })
        .collect();
    let steps = ends.windows(2).map(|w| (w[0] - w[1]).abs()).sum::<f32>() / 9.0;
    assert!(steps > 0.45, "{ends:?}");
    assert!(ends.iter().copied().fold(0.0, f32::max) > 2.0, "{ends:?}");
}

#[test]
fn a_roof_edge_has_no_ends_of_planks() {
    let (s, picture) = (house(), planks());
    for seed in 0..12 {
        let a = made(&s, Material::Wood, &picture, seed);
        let most = a.at.iter().filter(|p| p.2 > 148.0 && p.0 > 40.0 && p.0 < 200.0).map(|p| outside(*p, LO, HI)).fold(0.0, f32::max);
        assert!(most > 0.3 && most < 1.6, "{most}");
    }
}

#[test]
fn nothing_grows_at_the_joint_of_two_kit_pieces() {
    // A wall of one sheet, as kits have them: its two ends meet the next piece.
    let mut wall = Shape::default();
    wall.quad([[0.0, 0.0, 0.0], [256.0, 0.0, 0.0], [256.0, 0.0, 128.0], [0.0, 0.0, 128.0]]);
    for m in ALL {
        let a = made(&wall, m, &planks(), 5);
        sound(&a);
        assert!(!a.triangles.is_empty(), "the top still has its edge");
        assert!(a.at.iter().all(|p| p.2 > 100.0), "{m:?}: something at an upright end or at the foot");
        assert!(a.at.iter().all(|p| (-0.01..=256.01).contains(&p.0)), "{m:?}: it stands into the next piece");
    }
}

#[test]
fn doors_still_close() {
    // A thick wall with a doorway, 60 to 120 wide and 100 high.
    let mut s = Shape::default();
    for y in [0.0, 24.0] {
        let mut q = |x0: f32, x1: f32, z0: f32, z1: f32| {
            let (a, b) = if y == 0.0 { (x0, x1) } else { (x1, x0) };
            s.quad([[a, y, z0], [b, y, z0], [b, y, z1], [a, y, z1]]);
        };
        q(0.0, 60.0, 0.0, 160.0);
        q(120.0, 180.0, 0.0, 160.0);
        q(60.0, 120.0, 100.0, 160.0);
    }
    s.quad([[60.0, 0.0, 0.0], [60.0, 24.0, 0.0], [60.0, 24.0, 100.0], [60.0, 0.0, 100.0]]);
    s.quad([[120.0, 24.0, 0.0], [120.0, 0.0, 0.0], [120.0, 0.0, 100.0], [120.0, 24.0, 100.0]]);
    s.quad([[60.0, 24.0, 100.0], [120.0, 24.0, 100.0], [120.0, 0.0, 100.0], [60.0, 0.0, 100.0]]);
    assert!(find(&[s.part()]).iter().filter(|e| e.opening).count() >= 4, "the doorway is known as one");
    for (m, seed) in ALL.iter().flat_map(|m| (0..6).map(move |s| (*m, s))) {
        let a = made(&s, m, &planks(), seed);
        let mut seen = 0;
        for p in a.at.iter().filter(|p| p.2 < 97.0 && p.2 > 3.0 && p.0 > 60.0 && p.0 < 120.0) {
            let into = (p.0 - 60.0).min(120.0 - p.0);
            assert!(into <= Limits::BUILDING.in_opening + 0.01, "{m:?} stands {into} into the doorway at {p:?}");
            seen += 1;
        }
        assert!(seen > 0, "{m:?}: the doorway has a shape too");
    }
}

#[test]
fn a_seam_of_the_picture_is_never_crossed() {
    // The upper part of all faces shows another part of the picture.
    let mut s = Shape::default();
    for (z0, z1, shift) in [(0.0, 100.0, 0.0), (100.0, 150.0, 5.0)] {
        for [a, b] in [[[0.0, 0.0], [240.0, 0.0]], [[240.0, 0.0], [240.0, 200.0]], [[240.0, 200.0], [0.0, 200.0]], [[0.0, 200.0], [0.0, 0.0f32]]] {
            s.quad([[a[0], a[1], z0], [b[0], b[1], z0], [b[0], b[1], z1], [a[0], a[1], z1]]);
            let n = s.uv.len();
            s.uv[n - 4..].iter_mut().for_each(|uv| uv[0] += shift);
        }
    }
    for (m, seed) in ALL.iter().flat_map(|m| (0..6).map(move |s| (*m, s))) {
        let a = made(&s, m, &planks(), seed);
        assert!(!a.triangles.is_empty());
        for t in &a.triangles {
            let u = t.map(|i| a.uv[i as usize][0]);
            assert!((u[0] - u[1]).abs() < 1.5 && (u[1] - u[2]).abs() < 1.5, "{m:?}: {u:?} at {:?}", a.at[t[0] as usize]);
        }
    }
}

#[test]
fn a_model_with_very_many_edges_stays_within_its_share() {
    let mut s = Shape::default();
    for i in 0..600 {
        let (x, y) = ((i % 40) as f32 * 100.0, (i / 40) as f32 * 100.0);
        s.solid([x, y, 0.0], [x + 50.0, y + 50.0, 90.0]);
    }
    for m in [Material::Wood, Material::Concrete] {
        let a = made(&s, m, &planks(), 1);
        sound(&a);
        assert!(a.triangles.len() <= Limits::BUILDING.most, "{}", a.triangles.len());
    }
}

/// A card with a lump, folded round the corner at (240, 0), a hair before the wall.
#[test]
fn lumps_get_a_body_that_comes_down_to_the_wall() {
    let (wall, picture) = (house(), planks());
    let (mut card, f) = (Shape::default(), 0.25);
    card.quad([[227.0, -f, 40.0], [240.0 + f, -f, 40.0], [240.0 + f, -f, 100.0], [227.0, -f, 100.0]]);
    card.quad([[240.0 + f, -f, 40.0], [240.0 + f, 13.0, 40.0], [240.0 + f, 13.0, 100.0], [240.0 + f, -f, 100.0]]);
    card.uv = vec![[0.0, 1.0], [0.5, 1.0], [0.5, 0.0], [0.0, 0.0], [0.5, 1.0], [1.0, 1.0], [1.0, 0.0], [0.5, 0.0]];
    // One round lump in the middle, 21 units wide and 26 high.
    let there = |i: usize| ((i % 64) as f32 - 31.5).powi(2) / 676.0 + ((i / 64) as f32 - 31.5).powi(2) / 196.0 < 1.0;
    let dirt = Picture { width: 64, height: 64, light: vec![90; 64 * 64], alpha: (0..64 * 64).map(|i| if there(i) { 255 } else { 0 }).collect() };
    let edges = find(&[wall.part(), Part { solid: false, ..card.part() }]);
    let far = |p: &V3| outside(*p, LO, HI);
    let mut best = 0.0f32;
    for seed in 0..10 {
        let out = shape(&edges, &[skin(&wall, Material::Concrete, &picture, true), skin(&card, Material::Other, &dirt, false)], seed, &Limits::BUILDING);
        let lump = &out[1];
        sound(lump);
        assert!(!lump.triangles.is_empty() && lump.at.iter().all(|p| far(p) <= OUT + 0.01));
        best = best.max(lump.at.iter().map(far).fold(0.0, f32::max));
        // Above and below the lump there is nothing.
        assert!(lump.at.iter().all(|p| p.2 > 48.0 && p.2 < 92.0), "triangles without a picture");
        // At its rim it lies on the wall.
        assert!(lump.at.iter().filter(|p| p.2 < 56.0 || p.2 > 84.0).all(|p| far(p) < 1.0));
        // The flat card is behind the wall now.
        assert_eq!(lump.moved.len(), 8);
        assert!(lump.moved.iter().all(|(_, p)| far(p) < -0.1));
    }
    assert!(best > 1.8, "{best}");
}

#[test]
fn joints_are_read_from_the_picture() {
    let picture = planks();
    let found = joints(150.0, 26.0, |s, d| picture.at([d / 256.0, -s / 256.0]));
    let want: Vec<f32> = (1..=12).map(|k| k as f32 * 12.0).collect();
    assert_eq!(found.len(), want.len(), "{found:?}");
    assert!(found.iter().zip(&want).all(|(a, b)| (a - b).abs() < 0.6), "{found:?}");
    let noise = plain();
    assert!(joints(150.0, 26.0, |s, d| noise.at([d / 256.0, -s / 256.0])).is_empty());
    assert!(joints(150.0, 26.0, |_, _| f32::NAN).is_empty());
    assert!(joints(2.0, 26.0, |_, _| 1.0).is_empty());
}

#[test]
fn a_model_without_a_picture_or_with_nothing_in_it_is_harmless() {
    let s = house();
    let bare = Skin { at: &s.at, uv: &[], colour: &[], triangles: &s.tris, solid: true, material: Material::Wood, picture: None };
    let out = shape(&find(&[s.part()]), &[bare], 1, &Limits::BUILDING);
    sound(&out[0]);
    assert!(!out[0].triangles.is_empty());
    assert!(shape(&[], &[], 1, &Limits::BUILDING).is_empty());
}

/// A broken board is no comb: a few long splinters among short ones, uneven, side by side without a hole, and the long
/// ones mostly on one side.
#[test]
fn wood_breaks_in_few_uneven_splinters() {
    let mut one_sided = 0;
    for seed in 0..200 {
        let (wide, longest) = (8.6, 8.0);
        let all = splinters(wide, longest, if seed % 2 == 0 { 1.0 } else { -1.0 }, &mut Dice::new(seed, V3::default()));
        assert!((4..=14).contains(&all.len()), "{}", all.len());
        assert!(all[0].foot[0] == 0.0 && (all[all.len() - 1].foot[1] - wide).abs() < 1e-3);
        assert!(all.windows(2).all(|w| w[0].foot[1] == w[1].foot[0]));
        assert!(all.iter().all(|x| x.tip[1] <= longest && x.shoulder[2] < x.tip[1] && x.shoulder[0] <= x.shoulder[1] + 1e-3 && (0.0..=wide).contains(&x.tip[0])));
        let long: Vec<_> = all.iter().filter(|x| x.tip[1] > 0.3 * longest).collect();
        assert!(long.len() <= 3 && all.len() - long.len() >= 1, "{} of {}", long.len(), all.len());
        let mut widths: Vec<f32> = all.iter().map(|x| x.foot[1] - x.foot[0]).collect();
        widths.sort_by(f32::total_cmp);
        assert!(widths[widths.len() - 1] > 1.5 * widths[0]);
        one_sided += usize::from(long.iter().all(|x| ((x.foot[0] + x.foot[1]) * 0.5 > wide * 0.5) == (seed % 2 == 0)));
    }
    assert!(one_sided > 80, "{one_sided} of 200");
}
