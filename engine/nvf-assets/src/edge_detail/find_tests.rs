//! Small made-up models: a box, a wall of one sheet, two kit pieces side by side, a wall with a window.

use super::find::*;
use super::v3::V3;

/// A mesh put together from flat four-cornered faces, each with its own corners, as building models have them.
#[derive(Default, Clone)]
pub struct Shape {
    pub at: Vec<V3>,
    pub normals: Vec<V3>,
    pub uv: Vec<[f32; 2]>,
    pub tris: Vec<[u32; 3]>,
}

impl Shape {
    /// Corners counted against the clock, seen from outside. The picture is 256 units wide, `v` down.
    pub fn quad(&mut self, q: [[f32; 3]; 4]) -> &mut Self {
        let q = q.map(V3::from);
        let n = (q[1] - q[0]).cross(q[3] - q[0]).unit().unwrap();
        let i = self.at.len() as u32;
        for p in q {
            self.at.push(p);
            self.normals.push(n);
            let u = if n.0.abs() > 0.7 { p.1 } else { p.0 };
            let v = if n.2.abs() > 0.7 { p.1 } else { -p.2 };
            self.uv.push([u / 256.0, v / 256.0]);
        }
        self.tris.push([i, i + 1, i + 2]);
        self.tris.push([i, i + 2, i + 3]);
        self
    }
    /// A box from `lo` to `hi`, all six faces.
    pub fn solid(&mut self, lo: [f32; 3], hi: [f32; 3]) -> &mut Self {
        let ([a, b, c], [x, y, z]) = (lo, hi);
        self.quad([[a, b, c], [x, b, c], [x, b, z], [a, b, z]]);
        self.quad([[x, y, c], [a, y, c], [a, y, z], [x, y, z]]);
        self.quad([[x, b, c], [x, y, c], [x, y, z], [x, b, z]]);
        self.quad([[a, y, c], [a, b, c], [a, b, z], [a, y, z]]);
        self.quad([[a, b, z], [x, b, z], [x, y, z], [a, y, z]]);
        self.quad([[a, y, c], [x, y, c], [x, b, c], [a, b, c]])
    }
    pub fn part(&self) -> Part<'_> {
        Part { positions: &self.at, normals: &self.normals, triangles: &self.tris, solid: true }
    }
}

fn found(s: &Shape) -> Vec<Edge> {
    find(&[s.part()])
}

fn upright(e: &Edge) -> bool {
    e.direction().2.abs() > 0.99
}

#[test]
fn a_box_has_twelve_corners_and_no_more() {
    let mut s = Shape::default();
    s.solid([0.0, 0.0, 0.0], [200.0, 100.0, 80.0]);
    let e = found(&s);
    assert_eq!(e.len(), 12, "{e:#?}");
    assert!(e.iter().all(|e| e.kind == Kind::Corner && e.sides.len() == 2 && !e.opening));
    let total: f32 = e.iter().map(Edge::length).sum();
    assert!((total - 4.0 * 380.0).abs() < 0.1, "the whole length: {total}");
    // Each side is as deep as the face goes, up to the limit.
    assert!(e.iter().flat_map(|e| &e.sides).all(|s| (s.depth - DEPTH).abs() < 0.1));
    // Both faces of a corner lead away from it, inside the box.
    for e in &e {
        for s in &e.sides {
            let p = e.a.lerp(e.b, 0.5) + s.inward * 5.0;
            assert!(p.0 > -0.1 && p.0 < 200.1 && p.1 > -0.1 && p.1 < 100.1 && p.2 > -0.1 && p.2 < 80.1);
        }
    }
}

#[test]
fn a_wall_of_one_sheet_ends_free_on_all_sides() {
    let mut s = Shape::default();
    s.quad([[0.0, 0.0, 0.0], [300.0, 0.0, 0.0], [300.0, 0.0, 120.0], [0.0, 0.0, 120.0]]);
    let e = found(&s);
    assert_eq!(e.len(), 4);
    assert!(e.iter().all(|e| e.kind == Kind::Free && e.sides.len() == 1 && e.open()));
    // Drawn from both sides: a sheet.
    s.quad([[300.0, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, 120.0], [300.0, 0.0, 120.0]]);
    let e = found(&s);
    assert_eq!(e.len(), 4);
    assert!(e.iter().all(|e| e.kind == Kind::Sheet && e.sides.len() == 2));
}

#[test]
fn two_pieces_side_by_side_have_no_edge_at_their_joint() {
    let mut s = Shape::default();
    s.quad([[0.0, 0.0, 0.0], [128.0, 0.0, 0.0], [128.0, 0.0, 120.0], [0.0, 0.0, 120.0]]);
    // The second piece is cut into other triangles, and is higher: only the part above the first one ends there.
    s.quad([[128.0, 0.0, 0.0], [256.0, 0.0, 0.0], [256.0, 0.0, 60.0], [128.0, 0.0, 60.0]]);
    s.quad([[128.0, 0.0, 60.0], [256.0, 0.0, 60.0], [256.0, 0.0, 200.0], [128.0, 0.0, 200.0]]);
    let at_joint: Vec<Edge> = found(&s).into_iter().filter(|e| upright(e) && (e.a.0 - 128.0).abs() < 0.1).collect();
    assert_eq!(at_joint.len(), 1, "{at_joint:#?}");
    let (lo, hi) = (at_joint[0].a.2.min(at_joint[0].b.2), at_joint[0].a.2.max(at_joint[0].b.2));
    assert!((lo - 120.0).abs() < 0.1 && (hi - 200.0).abs() < 0.1, "only above the lower wall: {lo} to {hi}");
}

#[test]
fn a_window_is_an_opening_and_the_outline_of_the_wall_is_not() {
    let mut s = Shape::default();
    // A wall from 0 to 300, 0 to 200 high, with a window from 100 to 180, 60 to 140 high.
    s.quad([[0.0, 0.0, 0.0], [100.0, 0.0, 0.0], [100.0, 0.0, 200.0], [0.0, 0.0, 200.0]]);
    s.quad([[180.0, 0.0, 0.0], [300.0, 0.0, 0.0], [300.0, 0.0, 200.0], [180.0, 0.0, 200.0]]);
    s.quad([[100.0, 0.0, 0.0], [180.0, 0.0, 0.0], [180.0, 0.0, 60.0], [100.0, 0.0, 60.0]]);
    s.quad([[100.0, 0.0, 140.0], [180.0, 0.0, 140.0], [180.0, 0.0, 200.0], [100.0, 0.0, 200.0]]);
    let e = found(&s);
    let (holes, rest): (Vec<Edge>, Vec<Edge>) = e.into_iter().partition(|e| e.opening);
    assert_eq!(holes.len(), 4, "{holes:#?}");
    assert!(holes.iter().all(|e| (e.length() - 80.0).abs() < 0.1));
    assert_eq!(rest.len(), 4, "{rest:#?}");
    assert_eq!(rest.iter().filter(|e| upright(e)).count(), 2);
}

#[test]
fn inner_corners_joined_things_and_round_things_get_nothing() {
    // An inner corner: a wall on a floor.
    let mut s = Shape::default();
    s.quad([[0.0, 0.0, 0.0], [200.0, 0.0, 0.0], [200.0, 200.0, 0.0], [0.0, 200.0, 0.0]]);
    s.quad([[0.0, 200.0, 0.0], [200.0, 200.0, 0.0], [200.0, 200.0, 100.0], [0.0, 200.0, 100.0]]);
    assert!(!found(&s).iter().any(|e| (e.a.1 - 200.0).abs() < 0.1 && (e.b.1 - 200.0).abs() < 0.1 && e.a.2.abs() < 0.1 && e.b.2.abs() < 0.1));

    // A post that stands on the floor away from its edges: nothing at its foot.
    let mut s = Shape::default();
    s.quad([[0.0, 0.0, 0.0], [200.0, 0.0, 0.0], [200.0, 200.0, 0.0], [0.0, 200.0, 0.0]]);
    s.solid([80.0, 80.0, 0.0], [120.0, 120.0, 100.0]);
    let e = found(&s);
    assert_eq!(e.iter().filter(|e| (e.a.0 - 100.0).abs() < 21.0 && (e.a.1 - 100.0).abs() < 21.0 && e.a.2 < 0.1 && e.b.2 < 0.1).count(), 0);
    assert_eq!(e.iter().filter(|e| upright(e)).count(), 4);

    // A pillar of 16 sides, its normals as a round thing has them.
    let mut s = Shape::default();
    let at = |i: usize, z: f32| {
        let a = i as f32 / 16.0 * std::f32::consts::TAU;
        [40.0 * a.cos(), 40.0 * a.sin(), z]
    };
    for i in 0..16 {
        s.quad([at(i, 0.0), at(i + 1, 0.0), at(i + 1, 150.0), at(i, 150.0)]);
    }
    for (n, p) in s.normals.iter_mut().zip(&s.at) {
        *n = V3(p.0, p.1, 0.0).unit().unwrap();
    }
    assert_eq!(found(&s).iter().filter(|e| upright(e)).count(), 0);
}

#[test]
fn broken_numbers_and_empty_shapes_are_harmless() {
    assert!(find(&[]).is_empty());
    let mut s = Shape::default();
    s.solid([0.0, 0.0, 0.0], [100.0, 100.0, 100.0]);
    s.at[3].0 = f32::NAN;
    s.tris.push([0, 1, 9999]);
    s.tris.push([5, 5, 5]);
    let _ = found(&s);
    let glass = Part { solid: false, ..s.part() };
    assert!(find(&[glass]).is_empty(), "cut-out pictures have no edges here");
}
