//! Normals that follow a face shape (an NVForever design feature, docs/spec-notes/actors.md
//! §4.6): an `.egm` moves a head's vertices, and the normals the model stores are those of the
//! unmoved head. Here each stored normal is turned by what the shape did to the surface at its
//! vertex: the shortest turn from the surface's normal before to the one after. So the smoothing
//! the model's maker stored stays, and a face without a shape keeps its normals to the last bit
//! [design].
//!
//! - A texture seam stores a vertex more than once. Copies at one place that move alike are one
//!   point of the surface; two points that only touch (closed lips) stay two.
//! - The longest open border keeps its normals, and the turn fades in over two rings of
//!   triangles above it: at the neck the head meets the body, whose normals do not change
//!   [design; that a head's longest border is its neck: observed, actors.md §4.6].
//! - No normal turns by more than [`LARGEST_TURN`]: thin triangles (eyelids) can turn over.
//!
//! Headless and without game data: the caller gives positions, triangles and the movement.

use std::collections::{BTreeMap, HashMap};

type V3 = [f32; 3];

/// The most a normal turns, in radians: 60° [design].
pub const LARGEST_TURN: f32 = 60.0 * std::f32::consts::PI / 180.0;

/// Rings of triangles over which the turn fades in from the held border [design].
pub const FADE_RINGS: u32 = 2;

/// Vertices nearer than this (in model units) are at one place [design: a seam's copies are
/// stored with the same numbers, so any small value does].
const SAME_PLACE: f32 = 1e-3;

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
    /// How much of its turn each point takes: 0 at the held border, 1 away from it.
    share: Vec<f32>,
}

impl FaceNormals {
    /// For a mesh as its model stores it. `alike(a, b)`: whether vertices `a` and `b`, which are
    /// at one place, move together under every shape ([`crate::facegen::Egm::alike`]).
    /// Triangles that name a vertex the mesh does not have are left out.
    pub fn new(positions: &[V3], triangles: &[[u32; 3]], alike: impl Fn(usize, usize) -> bool) -> FaceNormals {
        let (point, first) = points(positions, alike);
        let triangles: Vec<[u32; 3]> = triangles
            .iter()
            .filter_map(|t| {
                let p = |v: u32| point.get(v as usize).copied();
                let [a, b, c] = [p(t[0])?, p(t[1])?, p(t[2])?];
                (a != b && b != c && c != a).then_some([a, b, c])
            })
            .collect();
        let share = shares(first.len(), &triangles, &longest_border(positions, &first, &triangles));
        let mut out = FaceNormals { point, first, triangles, before: Vec::new(), share };
        out.before = out.surface(positions);
        out
    }

    /// The vertices the mesh had.
    pub fn vertices(&self) -> usize {
        self.point.len()
    }

    /// The surface's normal at each point: its triangles' normals, weighted by their area.
    fn surface(&self, positions: &[V3]) -> Vec<Option<V3>> {
        let mut sum = vec![[0.0f32; 3]; self.first.len()];
        let at = |q: u32| positions[self.first[q as usize] as usize];
        for &[a, b, c] in &self.triangles {
            let n = cross(sub(at(b), at(a)), sub(at(c), at(a)));
            for q in [a, b, c] {
                sum[q as usize] = add(sum[q as usize], n);
            }
        }
        sum.into_iter().map(unit).collect()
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

/// Each vertex's point, and each point's first vertex.
fn points(positions: &[V3], alike: impl Fn(usize, usize) -> bool) -> (Vec<u32>, Vec<u32>) {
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
                near(p, positions[f]) && alike(v, f)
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

/// The points of the longest open border: the edges only one triangle has, in connected
/// pieces, the piece with the greatest length. Empty for a closed surface.
fn longest_border(positions: &[V3], first: &[u32], triangles: &[[u32; 3]]) -> Vec<u32> {
    let mut uses = BTreeMap::<(u32, u32), u32>::new();
    for t in triangles {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            *uses.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    }
    let mut beside = BTreeMap::<u32, Vec<u32>>::new();
    for (&(a, b), _) in uses.iter().filter(|(_, n)| **n == 1) {
        beside.entry(a).or_default().push(b);
        beside.entry(b).or_default().push(a);
    }
    let at = |q: u32| positions[first[q as usize] as usize];
    let (mut best, mut best_length) = (Vec::new(), 0.0f32);
    while let Some((&start, _)) = beside.iter().next() {
        let (mut piece, mut open, mut twice) = (Vec::new(), vec![start], 0.0f32);
        while let Some(q) = open.pop() {
            // Taken out when visited, so each point is visited once.
            let Some(next) = beside.remove(&q) else { continue };
            twice += next.iter().map(|&r| length(sub(at(q), at(r)))).sum::<f32>();
            open.extend(next);
            piece.push(q);
        }
        if twice > best_length {
            (best, best_length) = (piece, twice);
        }
    }
    best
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
        let f = FaceNormals::new(&p, &t, |_, _| true);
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
        let f = FaceNormals::new(&p, &t, |_, _| true);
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
    fn the_longest_border_keeps_its_normals_and_the_turn_fades_in() {
        let (p, t) = tube(7);
        let f = FaceNormals::new(&p, &t, |_, _| true);
        for (v, p) in p.iter().enumerate() {
            let want = (p[2] / 3.0).min(1.0);
            assert!((f.share[f.point[v] as usize] - want).abs() < 1e-6, "ring {}", p[2]);
        }
        // Both ends are open; the wider one is held, the other turns fully.
        let shaped: Vec<V3> = p.iter().map(|p| [p[0] * (1.0 + 0.2 * p[2]), p[1] * (1.0 + 0.2 * p[2]), p[2]]).collect();
        let stored: Vec<V3> = p.iter().map(|p| unit([p[0], p[1], 0.0]).unwrap()).collect();
        let mut n = stored.clone();
        assert_eq!(f.follow(&shaped, &mut n, &mut []), p.len() - 12);
        assert_eq!(n[..12], stored[..12]);
        let turn = |r: usize| angle(n[r * 12], stored[r * 12]);
        assert!(turn(1) > 0.0 && turn(1) < turn(2) && turn(2) < turn(3), "{} {} {}", turn(1), turn(2), turn(3));
        assert!(turn(6) > 20.0 * DEGREE);
    }

    #[test]
    fn tangents_turn_with_the_normals_and_keep_their_sign() {
        // One triangle has only a border, so the rule for it is put aside here.
        let p = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let mut f = FaceNormals::new(&p, &[[0, 1, 2]], |_, _| true);
        assert_eq!(f.share, [0.0; 3]);
        f.share = vec![1.0; 3];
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
        let mut f = FaceNormals::new(&p, &[[0, 1, 2]], |_, _| true);
        f.share = vec![1.0; 3];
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
    }

    #[test]
    fn a_broken_mesh_is_left_alone() {
        let p = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let f = FaceNormals::new(&p, &[[0, 1, 9], [0, 0, 1]], |_, _| true);
        assert_eq!((f.vertices(), f.triangles.len()), (3, 0));
        let mut n = [[0.0, 0.0, 1.0]; 3];
        assert_eq!(f.follow(&p, &mut n, &mut []), 0);
        assert_eq!(f.follow(&p[..2], &mut n, &mut []), 0, "positions of another mesh");
        assert_eq!(FaceNormals::new(&[], &[], |_, _| true).follow(&[], &mut [], &mut []), 0);
    }
}
