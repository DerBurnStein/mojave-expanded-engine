//! Normals that follow a face shape (an NVForever design feature, docs/spec-notes/actors.md
//! §4.6): an `.egm` moves a head's vertices, and the normals the model stores are those of the
//! unmoved head. Here each stored normal is turned by what the shape did to the surface at its
//! vertex: the shortest turn from the surface's normal before to the one after. So the smoothing
//! the model's maker stored stays, and a face without a shape keeps its normals to the last bit
//! [design].
//!
//! - A texture seam stores a vertex more than once. Copies at one place that move alike and
//!   whose stored normals point the same way are one point of the surface. Two points that only
//!   touch (closed lips) stay two, and so do the two sides of a sheet that is stored once for
//!   each side (hair, beards, brows): together their triangles' normals would cancel out and
//!   leave a direction made of rounding [observed, actors.md §4.6].
//! - Points no shape moves keep their normals, and the turn fades in over two rings of
//!   triangles round them: on a head they are the neck ring, where it meets the body, whose
//!   normals do not change [design; observed, actors.md §4.6].
//! - No normal turns by more than [`LARGEST_TURN`]: thin triangles (eyelids) can turn over.
//!
//! Headless and without game data: the caller gives positions, triangles and the movement.

use std::collections::HashMap;

type V3 = [f32; 3];

/// The most a normal turns, in radians: 60° [design].
pub const LARGEST_TURN: f32 = 60.0 * std::f32::consts::PI / 180.0;

/// Rings of triangles over which the turn fades in from the held points [design].
pub const FADE_RINGS: u32 = 2;

/// Vertices nearer than this (in model units) are at one place [design: a seam's copies are
/// stored with the same numbers, so any small value does].
const SAME_PLACE: f32 = 1e-3;

/// The least share of its triangles' area that must be left in a point's summed normal. Below
/// it the triangles face each other (both sides of a sheet on the same vertices) and the sum
/// has no direction worth following [design].
const LEAST_LEFT: f32 = 0.02;

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale(a: V3, s: f32) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn length(a: V3) -> f32 {
    dot(a, a).sqrt()
}

/// `a` with length 1, or `None` when it has no direction.
fn unit(a: V3) -> Option<V3> {
    let l = length(a);
    (l.is_finite() && l > 1e-20).then(|| scale(a, 1.0 / l))
}

/// The angle between two unit vectors; exact for small angles, where the arc cosine is not.
fn angle(a: V3, b: V3) -> f32 {
    length(cross(a, b)).atan2(dot(a, b))
}

/// `v` turned by `angle` radians round the unit vector `axis` (Rodrigues' formula).
fn turned(v: V3, axis: V3, angle: f32) -> V3 {
    let (s, c) = angle.sin_cos();
    add(add(scale(v, c), scale(cross(axis, v), s)), scale(axis, dot(axis, v) * (1.0 - c)))
}

/// What a model's normals need to follow a shape: made once for a mesh, used for every face.
#[derive(Debug, Clone, PartialEq)]
pub struct FaceNormals {
    /// Each vertex's point of the surface.
    point: Vec<u32>,
    /// Each point's first vertex: a point's position is read there.
    first: Vec<u32>,
    /// The triangles' points, those without area left out.
    triangles: Vec<[u32; 3]>,
    /// The unmoved surface's normal at each point.
    before: Vec<Option<V3>>,
    /// How much of its turn each point takes: 0 at the held points, 1 away from them.
    share: Vec<f32>,
}

impl FaceNormals {
    /// For a mesh as its model stores it: its positions, its normals (one for each vertex) and
    /// its triangles; those that name a vertex the mesh does not have are left out.
    /// `alike(a, b)`: whether vertices `a` and `b`, which are at one place, move together under
    /// every shape ([`crate::facegen::Egm::alike`]). `still(v)`: whether no shape moves vertex
    /// `v` ([`crate::facegen::Egm::still`]).
    pub fn new(
        positions: &[V3],
        normals: &[V3],
        triangles: &[[u32; 3]],
        alike: impl Fn(usize, usize) -> bool,
        still: impl Fn(usize) -> bool,
    ) -> FaceNormals {
        let facing = |a: usize, b: usize| match (normals.get(a), normals.get(b)) {
            (Some(&a), Some(&b)) => dot(a, b) >= 0.0,
            _ => true,
        };
        let (point, first) = points(positions, |a, b| facing(a, b) && alike(a, b));
        let triangles: Vec<[u32; 3]> = triangles
            .iter()
            .filter_map(|t| {
                let p = |v: u32| point.get(v as usize).copied();
                let [a, b, c] = [p(t[0])?, p(t[1])?, p(t[2])?];
                (a != b && b != c && c != a).then_some([a, b, c])
            })
            .collect();
        let held: Vec<u32> = (0..first.len() as u32).filter(|&q| still(first[q as usize] as usize)).collect();
        let share = shares(first.len(), &triangles, &held);
        let mut out = FaceNormals { point, first, triangles, before: Vec::new(), share };
        out.before = out.surface(positions);
        out
    }

    /// The vertices the mesh had.
    pub fn vertices(&self) -> usize {
        self.point.len()
    }

    /// The surface's normal at each point: its triangles' normals, weighted by their area.
    /// `None` where they cancel out ([`LEAST_LEFT`]) or there are none.
    fn surface(&self, positions: &[V3]) -> Vec<Option<V3>> {
        let mut sum = vec![([0.0f32; 3], 0.0f32); self.first.len()];
        let at = |q: u32| positions[self.first[q as usize] as usize];
        for &[a, b, c] in &self.triangles {
            let n = cross(sub(at(b), at(a)), sub(at(c), at(a)));
            let area = length(n);
            for q in [a, b, c] {
                let (s, all) = &mut sum[q as usize];
                *s = add(*s, n);
                *all += area;
            }
        }
        sum.into_iter().map(|(s, all)| if length(s) < LEAST_LEFT * all { None } else { unit(s) }).collect()
    }

    /// Turn the stored `normals` (and `tangents`: x, y, z and a sign that stays; may be empty)
    /// to the shape with these `positions`. Returns the vertices turned; none when the
    /// positions are not of this mesh.
    pub fn follow(&self, positions: &[V3], normals: &mut [V3], tangents: &mut [[f32; 4]]) -> usize {
        if positions.len() != self.point.len() {
            return 0;
        }
        // The turn of each point: its axis and angle.
        let turns: Vec<Option<(V3, f32)>> = self
            .surface(positions)
            .into_iter()
            .zip(&self.before)
            .zip(&self.share)
            .map(|((after, before), &share)| {
                let (from, to) = ((*before)?, after?);
                if from == to || share <= 0.0 {
                    return None;
                }
                // Opposite normals have no shortest turn: a triangle that turned over.
                Some((unit(cross(from, to))?, (angle(from, to) * share).min(LARGEST_TURN)))
            })
            .collect();
        let mut n = 0;
        for (v, &q) in self.point.iter().enumerate() {
            let Some((axis, angle)) = turns[q as usize] else { continue };
            if let Some(m) = normals.get_mut(v) {
                *m = turned(*m, axis, angle);
                n += 1;
            }
            if let Some(t) = tangents.get_mut(v) {
                let [x, y, z] = turned([t[0], t[1], t[2]], axis, angle);
                *t = [x, y, z, t[3]];
            }
        }
        n
    }
}

/// Each vertex's point, and each point's first vertex: vertices at one place are one point when
/// they are the `same` as its first.
fn points(positions: &[V3], same: impl Fn(usize, usize) -> bool) -> (Vec<u32>, Vec<u32>) {
    // Cells twice as wide as the tolerance: a vertex's place is in its cell or one beside it.
    let cell = |p: V3| p.map(|v| (f64::from(v) / f64::from(2.0 * SAME_PLACE)).floor() as i64);
    let near = |a: V3, b: V3| (0..3).all(|k| (a[k] - b[k]).abs() <= SAME_PLACE);
    let mut cells: HashMap<[i64; 3], Vec<u32>> = HashMap::new();
    let (mut point, mut first) = (Vec::with_capacity(positions.len()), Vec::<u32>::new());
    for (v, &p) in positions.iter().enumerate() {
        let [x, y, z] = cell(p);
        let found = (0..27)
            .filter_map(|i| cells.get(&[x + i % 3 - 1, y + i / 3 % 3 - 1, z + i / 9 - 1]))
            .flatten()
            .copied()
            .find(|&q| {
                let f = first[q as usize] as usize;
                near(p, positions[f]) && same(v, f)
            });
        point.push(found.unwrap_or_else(|| {
            let q = first.len() as u32;
            first.push(v as u32);
            cells.entry([x, y, z]).or_default().push(q);
            q
        }));
    }
    (point, first)
}

/// Each point's share of its turn: 0 at the points of `held`, rising in equal steps over
/// [`FADE_RINGS`] rings of neighbours, 1 beyond them.
fn shares(points: usize, triangles: &[[u32; 3]], held: &[u32]) -> Vec<f32> {
    let mut ring = vec![u32::MAX; points];
    for &q in held {
        ring[q as usize] = 0;
    }
    for step in 1..=FADE_RINGS {
        let reached: Vec<u32> =
            triangles.iter().filter(|t| t.iter().any(|&q| ring[q as usize] == step - 1)).flatten().copied().collect();
        for q in reached {
            let r = &mut ring[q as usize];
            *r = (*r).min(step);
        }
    }
    ring.into_iter().map(|r| if r > FADE_RINGS { 1.0 } else { r as f32 / (FADE_RINGS + 1) as f32 }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEGREE: f32 = std::f32::consts::PI / 180.0;

    /// A ball of radius 1 from rings of 24 vertices and two poles, with a seam: the first
    /// column of vertices is stored twice. A unit ball's normal is its position.
    fn ball() -> (Vec<V3>, Vec<[u32; 3]>) {
        const ROUND: u32 = 24;
        const RINGS: u32 = 15;
        let mut p = vec![[0.0, 0.0, 1.0], [0.0, 0.0, -1.0]];
        for r in 1..=RINGS {
            let (s, c) = (std::f32::consts::PI * r as f32 / (RINGS + 1) as f32).sin_cos();
            for k in 0..=ROUND {
                let (y, x) = (std::f32::consts::TAU * (k % ROUND) as f32 / ROUND as f32).sin_cos();
                p.push([s * x, s * y, c]);
            }
        }
        let at = |r: u32, k: u32| 2 + (r - 1) * (ROUND + 1) + k;
        let mut t = Vec::new();
        for k in 0..ROUND {
            t.push([0, at(1, k), at(1, k + 1)]);
            t.push([1, at(RINGS, k + 1), at(RINGS, k)]);
            for r in 1..RINGS {
                t.push([at(r, k), at(r + 1, k), at(r + 1, k + 1)]);
                t.push([at(r, k), at(r + 1, k + 1), at(r, k + 1)]);
            }
        }
        (p, t)
    }

    /// An open tube round z: rings of 12 vertices at height 0, 1, 2 …, narrower towards the top.
    fn tube(rings: u32) -> (Vec<V3>, Vec<[u32; 3]>) {
        let mut p = Vec::new();
        for r in 0..rings {
            for k in 0..12 {
                let (y, x) = (std::f32::consts::TAU * k as f32 / 12.0).sin_cos();
                let wide = 3.0 - 0.1 * r as f32;
                p.push([wide * x, wide * y, r as f32]);
            }
        }
        let at = |r: u32, k: u32| r * 12 + k % 12;
        let t = (0..rings - 1)
            .flat_map(|r| (0..12).flat_map(move |k| [[at(r, k), at(r, k + 1), at(r + 1, k + 1)], [at(r, k), at(r + 1, k + 1), at(r + 1, k)]]))
            .collect();
        (p, t)
    }

    #[test]
    fn without_a_shape_the_stored_normals_stay_to_the_last_bit() {
        let (p, t) = ball();
        let f = FaceNormals::new(&p, &p, &t, |_, _| true, |_| false);
        assert_eq!(f.first.len(), p.len() - 15, "the seam's copies are one point each");
        // Not the surface's own normals: a maker's smoothing.
        let stored: Vec<V3> = p.iter().map(|p| unit([p[0], p[1] + 0.2, p[2]]).unwrap()).collect();
        let along: Vec<[f32; 4]> = stored.iter().map(|s| [s[1], s[2], s[0], -1.0]).collect();
        let (mut n, mut a) = (stored.clone(), along.clone());
        assert_eq!(f.follow(&p, &mut n, &mut a), 0);
        assert_eq!((n, a), (stored, along));
    }

    #[test]
    fn a_stretched_ball_gets_the_normals_of_an_ellipsoid_and_no_seam() {
        let (p, t) = ball();
        let stretch = [1.0, 1.3, 0.85];
        let shaped: Vec<V3> = p.iter().map(|p| [0, 1, 2].map(|k| p[k] * stretch[k])).collect();
        let exact: Vec<V3> = p.iter().map(|p| unit([0, 1, 2].map(|k| p[k] / stretch[k])).unwrap()).collect();
        let worst = |n: &[V3]| n.iter().zip(&exact).map(|(a, b)| angle(*a, *b)).fold(0.0, f32::max);
        let f = FaceNormals::new(&p, &p, &t, |_, _| true, |_| false);
        let mut n = p.clone();
        assert!(worst(&n) > 10.0 * DEGREE, "the stored ones are wrong by {} degrees", worst(&n) / DEGREE);
        assert!(f.follow(&shaped, &mut n, &mut []) > p.len() * 9 / 10);
        assert!(worst(&n) < 3.0 * DEGREE, "still wrong by {} degrees", worst(&n) / DEGREE);
        for (v, &q) in f.point.iter().enumerate() {
            assert!((length(n[v]) - 1.0).abs() < 1e-5);
            assert_eq!(n[v], n[f.first[q as usize] as usize], "both sides of the seam alike");
        }
    }

    #[test]
    fn points_that_never_move_keep_their_normals_and_the_turn_fades_in() {
        let (p, t) = tube(7);
        let stored: Vec<V3> = p.iter().map(|p| unit([p[0], p[1], 0.0]).unwrap()).collect();
        // Both ends are open; only the lower one stands still.
        let f = FaceNormals::new(&p, &stored, &t, |_, _| true, |v| p[v][2] == 0.0);
        for (v, p) in p.iter().enumerate() {
            let want = (p[2] / 3.0).min(1.0);
            assert!((f.share[f.point[v] as usize] - want).abs() < 1e-6, "ring {}", p[2]);
        }
        let shaped: Vec<V3> = p.iter().map(|p| [p[0] * (1.0 + 0.2 * p[2]), p[1] * (1.0 + 0.2 * p[2]), p[2]]).collect();
        let mut n = stored.clone();
        assert_eq!(f.follow(&shaped, &mut n, &mut []), p.len() - 12);
        assert_eq!(n[..12], stored[..12]);
        let turn = |r: usize| angle(n[r * 12], stored[r * 12]);
        assert!(turn(1) > 0.0 && turn(1) < turn(2) && turn(2) < turn(3), "{} {} {}", turn(1), turn(2), turn(3));
        assert!(turn(6) > 20.0 * DEGREE);
    }

    #[test]
    fn tangents_turn_with_the_normals_and_keep_their_sign() {
        let p = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let f = FaceNormals::new(&p, &[[0.0, 0.0, 1.0]; 3], &[[0, 1, 2]], |_, _| true, |_| false);
        assert_eq!(f.share, [1.0; 3], "an open border that moves is not held");
        // The triangle leans by 45° round y.
        let shaped = [[0.0, 0.0, 0.0], [1.0, 0.0, -1.0], [0.0, 1.0, 0.0]];
        let (mut n, mut t) = ([[0.0, 0.0, 1.0]; 3], [[1.0, 0.0, 0.0, -1.0]; 3]);
        assert_eq!(f.follow(&shaped, &mut n, &mut t), 3);
        let r = 0.5f32.sqrt();
        assert!(length(sub(n[0], [r, 0.0, r])) < 1e-6, "{n:?}");
        assert!(length(sub([t[0][0], t[0][1], t[0][2]], [r, 0.0, -r])) < 1e-6 && t[0][3] == -1.0, "{t:?}");
    }

    #[test]
    fn no_normal_turns_past_the_limit_or_with_a_triangle_that_turned_over() {
        let p = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let f = FaceNormals::new(&p, &[[0.0, 0.0, 1.0]; 3], &[[0, 1, 2]], |_, _| true, |_| false);
        let mut n = [[0.0, 0.0, 1.0]; 3];
        // Leaning by 80°.
        let (s, c) = (80.0 * DEGREE).sin_cos();
        f.follow(&[[0.0, 0.0, 0.0], [c, 0.0, -s], [0.0, 1.0, 0.0]], &mut n, &mut []);
        assert!((angle(n[0], [0.0, 0.0, 1.0]) - LARGEST_TURN).abs() < 1e-5);
        // Turned over.
        let mut n = [[0.0, 0.0, 1.0]; 3];
        assert_eq!(f.follow(&[[0.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]], &mut n, &mut []), 0);
        assert_eq!(n, [[0.0, 0.0, 1.0]; 3]);
    }

    /// A strand of hair as a bent strip, 2 wide and 8 long, stored once for each side as game
    /// hair is: the second half of the vertices are copies with the opposite normal, and their
    /// triangles run the other way round. Bent like a roof gutter, so that the triangles' normals
    /// differ from one another and the sum of both sides is not exactly nothing.
    fn strand() -> (Vec<V3>, Vec<V3>, Vec<[u32; 3]>) {
        let (mut p, mut n) = (Vec::new(), Vec::new());
        for k in 0..9 {
            let (s, c) = (k as f32 * 0.13).sin_cos();
            for side in [-1.0f32, 0.0, 1.0] {
                p.push([side, 7.3 * s, 7.3 * c - 0.21 * side * side]);
                n.push(unit([0.42 * side, s, c]).unwrap());
            }
        }
        let front: Vec<[u32; 3]> = (0..8u32)
            .flat_map(|k| (0..2).flat_map(move |i| {
                let a = 3 * k + i;
                [[a, a + 1, a + 4], [a, a + 4, a + 3]]
            }))
            .collect();
        let half = p.len() as u32;
        let back = front.iter().map(|t| [t[0] + half, t[2] + half, t[1] + half]);
        let t = front.iter().copied().chain(back).collect();
        p.extend_from_within(..);
        n.extend(n.clone().into_iter().map(|n| scale(n, -1.0)));
        (p, n, t)
    }

    #[test]
    fn both_sides_of_a_strand_of_hair_turn_with_it() {
        let (p, stored, t) = strand();
        let half = p.len() / 2;
        let f = FaceNormals::new(&p, &stored, &t, |_, _| true, |_| false);
        assert_eq!(f.first.len(), p.len(), "the two sides are not one surface");
        for (v, before) in f.before.iter().enumerate() {
            let off = angle(before.expect("a side has a direction"), stored[v]);
            assert!(off < 25.0 * DEGREE, "vertex {v}: the surface is {} degrees from its normal", off / DEGREE);
        }
        // A wider head: the strand leans over by 10° and grows a little.
        let (s, c) = (10.0 * DEGREE).sin_cos();
        let lean = |a: V3| [a[0] * c + a[2] * s, a[1], a[2] * c - a[0] * s];
        let shaped: Vec<V3> = p.iter().map(|&a| scale(lean(a), 1.05)).collect();
        let mut n = stored.clone();
        assert_eq!(f.follow(&shaped, &mut n, &mut []), p.len());
        for v in 0..half {
            // The shortest turn is not the lean itself but takes the surface to the same place.
            let off = angle(n[v], lean(stored[v]));
            assert!(off < 3.0 * DEGREE, "vertex {v} is {} degrees off", off / DEGREE);
            assert!(length(add(n[v], n[v + half])) < 1e-5, "vertex {v}: the back is not opposite the front");
        }
    }

    #[test]
    fn a_sheet_with_both_sides_on_the_same_vertices_keeps_its_normals() {
        let (p, stored, t) = strand();
        let half = p.len() / 2;
        // The same triangles twice, once round each way, on the front's vertices.
        let front = &t[..t.len() / 2];
        let both: Vec<[u32; 3]> = front.iter().copied().chain(front.iter().map(|t| [t[0], t[2], t[1]])).collect();
        let f = FaceNormals::new(&p[..half], &stored[..half], &both, |_, _| true, |_| false);
        let shaped: Vec<V3> = p[..half].iter().map(|p| [1.07 * p[0], 0.93 * p[1] + 0.11 * p[2], 1.03 * p[2]]).collect();
        let mut n = stored[..half].to_vec();
        assert_eq!(f.follow(&shaped, &mut n, &mut []), 0, "the triangles have no side to follow");
        assert_eq!(n, stored[..half]);
    }

    #[test]
    fn points_that_only_touch_stay_apart() {
        let p = [[0.0; 3], [0.0; 3], [0.0; 3], [0.001_999, 0.0, 0.0], [0.002_001, 0.0, 0.0]];
        // Vertex 1 is the lower lip, 0 and 2 the upper one; 3 and 4 lie across a cell's edge.
        let (point, first) = points(&p, |a, b| (a == 1) == (b == 1));
        assert_eq!((point, first), (vec![0, 1, 0, 2, 2], vec![0, 1, 3]));
    }

    #[test]
    fn vertices_are_alike_when_every_mode_moves_them_the_same() {
        let modes = vec![(1.0, vec![[1, 2, 3], [1, 2, 3], [1, 2, 3]]), (0.5, vec![[4, 0, 0], [4, 0, 0], [-4, 0, 0]])];
        let egm = crate::facegen::Egm { vertices: 3, symmetric: 1, asymmetric: 1, basis_version: 0, modes };
        assert!(egm.alike(0, 1) && !egm.alike(0, 2));
        assert!(!egm.alike(0, 3), "a vertex the file does not have");
        assert!(!egm.still(0));
        let modes = vec![(1.0, vec![[0, 0, 0], [0, 0, 1], [0, 0, 0]]), (0.5, vec![[0, 0, 0], [0, 0, 0], [2, 0, 0]])];
        let egm = crate::facegen::Egm { vertices: 3, symmetric: 1, asymmetric: 1, basis_version: 0, modes };
        assert!(egm.still(0) && !egm.still(1) && !egm.still(2));
        assert!(!egm.still(3), "a vertex the file does not have");
    }

    #[test]
    fn a_broken_mesh_is_left_alone() {
        let p = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let f = FaceNormals::new(&p, &p, &[[0, 1, 9], [0, 0, 1]], |_, _| true, |_| false);
        assert_eq!((f.vertices(), f.triangles.len()), (3, 0));
        let mut n = [[0.0, 0.0, 1.0]; 3];
        assert_eq!(f.follow(&p, &mut n, &mut []), 0);
        assert_eq!(f.follow(&p[..2], &mut n, &mut []), 0, "positions of another mesh");
        assert_eq!(FaceNormals::new(&[], &[], &[], |_, _| true, |_| false).follow(&[], &mut [], &mut []), 0);
    }
}
