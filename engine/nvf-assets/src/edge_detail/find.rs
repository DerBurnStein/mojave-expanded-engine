//! Which edges of a building one sees as cut with a knife.
//!
//! In: the drawn shapes of one model, in the model's own space. Out: straight runs of edge, each with the one or two
//! faces that end there. What is left out, and why:
//! - faces that go on flat behind the edge (seams of the triangles or of the picture);
//! - inner corners, and round things whose stored normals say that they are round;
//! - edges that lie on or in another face of the model (a frame set on a wall, a post through a floor);
//! - edges of cut-out pictures: what one sees there ends at the holes of the picture, not at the edge;
//! - faces too narrow and runs too short to carry a shape.
//!
//! Whether a run is a joint to the next piece of a kit cannot be seen from one model alone; [`Edge::open`] and
//! [`Edge::end_of_model`] say what is known, and the rule is in `shape.rs`.

use super::v3::{hit, nearest, V3};
use std::collections::HashMap;

/// One drawn shape of the model.
pub struct Part<'a> {
    pub positions: &'a [V3],
    /// Empty when the file has none.
    pub normals: &'a [V3],
    pub triangles: &'a [[u32; 3]],
    /// An opaque surface. Others neither have edges here nor cover any.
    pub solid: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Two faces meet, and the edge points outwards.
    Corner,
    /// One face ends in the air.
    Free,
    /// A sheet that is drawn from both sides ends in the air.
    Sheet,
}

/// A face that ends at the edge.
#[derive(Clone, Copy, Debug)]
pub struct Side {
    pub part: usize,
    /// A triangle of the face that touches the run (index into the part's triangles).
    pub triangle: usize,
    /// Out of the face.
    pub normal: V3,
    /// Along the face, away from the edge.
    pub inward: V3,
    /// How far the face goes on from the edge, at its narrowest place; at most [`DEPTH`].
    pub depth: f32,
}

#[derive(Clone, Debug)]
pub struct Edge {
    pub a: V3,
    pub b: V3,
    pub kind: Kind,
    /// One for [`Kind::Free`], two otherwise.
    pub sides: Vec<Side>,
    /// The face goes on beyond a hole: a window, a doorway, a gap.
    pub opening: bool,
    /// Lies in one of the four upright sides of the box round the model, and a face runs up to that side: which one
    /// (0 to 3: low x, high x, low y, high y).
    pub end_of_model: Option<u8>,
}

impl Edge {
    pub fn length(&self) -> f32 {
        (self.b - self.a).len()
    }
    pub fn direction(&self) -> V3 {
        (self.b - self.a).unit().unwrap_or_default()
    }
    /// No second face closes the end.
    pub fn open(&self) -> bool {
        self.kind != Kind::Corner
    }
}

/// Places closer than this are one place. The original's own welds are exact; pieces that were set together by hand
/// miss each other by less than this.
const WELD: f32 = 0.08;
/// Another face this near covers an edge.
const TOUCH: f32 = 0.6;
/// How far a face is followed from its edge.
pub const DEPTH: f32 = 32.0;
/// Widest hole that counts as an opening.
const HOLE: f32 = 260.0;
/// Shorter runs get no shape (17 cm).
pub const SHORTEST: f32 = 12.0;
/// Two faces that turn less than this at their edge (about 25 degrees) are one bent face.
const BEND: f32 = 0.906;

struct Tri {
    at: [V3; 3],
    normal: V3,
    part: u32,
    index: u32,
}

/// Triangles by the boxes of space they cross.
struct Grid {
    size: f32,
    cells: HashMap<(i32, i32, i32), Vec<u32>>,
}

impl Grid {
    fn key(&self, p: V3) -> (i32, i32, i32) {
        let f = |v: f32| (v / self.size).floor() as i32;
        (f(p.0), f(p.1), f(p.2))
    }
    fn new(size: f32) -> Self {
        Grid { size, cells: HashMap::new() }
    }
    fn triangle(&mut self, i: u32, t: &Tri) {
        let (mut lo, mut hi) = (t.at[0], t.at[0]);
        for p in &t.at[1..] {
            lo = V3(lo.0.min(p.0), lo.1.min(p.1), lo.2.min(p.2));
            hi = V3(hi.0.max(p.0), hi.1.max(p.1), hi.2.max(p.2));
        }
        let (a, b) = (self.key(lo - V3(TOUCH, TOUCH, TOUCH)), self.key(hi + V3(TOUCH, TOUCH, TOUCH)));
        let reach = self.size * 0.87 + TOUCH;
        for x in a.0..=b.0 {
            for y in a.1..=b.1 {
                for z in a.2..=b.2 {
                    let middle = V3(x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5) * self.size;
                    if (middle - t.at[0]).dot(t.normal).abs() <= reach {
                        self.cells.entry((x, y, z)).or_default().push(i);
                    }
                }
            }
        }
    }
    fn near(&self, p: V3) -> &[u32] {
        self.cells.get(&self.key(p)).map_or(&[], Vec::as_slice)
    }
    /// Everything along the way from `a` to `b`, each once.
    fn along(&self, a: V3, b: V3, out: &mut Vec<u32>) {
        out.clear();
        let steps = ((b - a).len() / (self.size * 0.5)).ceil().max(1.0) as usize;
        let mut last = None;
        for i in 0..=steps {
            let k = self.key(a.lerp(b, i as f32 / steps as f32));
            if last != Some(k) {
                last = Some(k);
                out.extend(self.cells.get(&k).into_iter().flatten());
            }
        }
        out.sort_unstable();
        out.dedup();
    }
}

/// Gives each place a number; places closer than [`WELD`] get the same one.
struct Weld {
    cells: HashMap<(i32, i32, i32), Vec<u32>>,
    places: Vec<V3>,
}

impl Weld {
    const CELL: f32 = 1.0;
    fn id(&mut self, p: V3) -> u32 {
        let f = |v: f32| (v / Self::CELL).floor() as i32;
        let (lo, hi) = (p - V3(WELD, WELD, WELD), p + V3(WELD, WELD, WELD));
        for x in f(lo.0)..=f(hi.0) {
            for y in f(lo.1)..=f(hi.1) {
                for z in f(lo.2)..=f(hi.2) {
                    for &i in self.cells.get(&(x, y, z)).into_iter().flatten() {
                        if (self.places[i as usize] - p).len() <= WELD {
                            return i;
                        }
                    }
                }
            }
        }
        let i = self.places.len() as u32;
        self.places.push(p);
        self.cells.entry((f(p.0), f(p.1), f(p.2))).or_default().push(i);
        i
    }
}

/// A triangle at a piece of edge: which one, its two corners there (in its own order).
#[derive(Clone, Copy)]
struct Use {
    tri: u32,
    corner: u8,
}

struct Piece {
    a: u32,
    b: u32,
    kind: Kind,
    sides: Vec<(u32, V3)>,
}

/// The sharp edges of a model.
pub fn find(parts: &[Part]) -> Vec<Edge> {
    let mut weld = Weld { cells: HashMap::new(), places: Vec::new() };
    let mut tris: Vec<Tri> = Vec::new();
    let mut ids: Vec<[u32; 3]> = Vec::new();
    for (k, part) in parts.iter().enumerate().filter(|(_, p)| p.solid) {
        for (i, t) in part.triangles.iter().enumerate() {
            let Some(at) = corners(part, t) else { continue };
            let Some(normal) = (at[1] - at[0]).cross(at[2] - at[0]).unit() else { continue };
            let id = at.map(|p| weld.id(p));
            if id[0] == id[1] || id[1] == id[2] || id[2] == id[0] {
                continue;
            }
            tris.push(Tri { at, normal, part: k as u32, index: i as u32 });
            ids.push(id);
        }
    }
    if tris.is_empty() {
        return Vec::new();
    }
    let (mut lo, mut hi) = (tris[0].at[0], tris[0].at[0]);
    for p in tris.iter().flat_map(|t| t.at) {
        lo = V3(lo.0.min(p.0), lo.1.min(p.1), lo.2.min(p.2));
        hi = V3(hi.0.max(p.0), hi.1.max(p.1), hi.2.max(p.2));
    }
    let widest = (hi.0 - lo.0).max(hi.1 - lo.1).max(hi.2 - lo.2);
    let mut grid = Grid::new((widest / 64.0).max(32.0));
    for (i, t) in tris.iter().enumerate() {
        grid.triangle(i as u32, t);
    }

    let pieces = pieces(parts, &tris, &ids, &weld.places);
    let mut out = Vec::new();
    let mut near = Vec::new();
    for run in join(pieces, &tris, &weld.places) {
        let (a, b) = (weld.places[run.a as usize], weld.places[run.b as usize]);
        let Some(along) = (b - a).unit() else { continue };
        if (b - a).len() < SHORTEST {
            continue;
        }
        // Three places of the run: covered by another face at two of them means covered.
        let samples = [0.5, 0.12, 0.88].map(|t| a.lerp(b, t));
        let outward = run.sides.iter().fold(V3::default(), |s, (_, m)| s - *m).unit().unwrap_or_default();
        let covered = samples.iter().filter(|p| covered(**p, along, outward, &run.sides, &tris, &grid, &mut near)).count();
        if covered >= 2 {
            continue;
        }
        let mut opening = false;
        let mut sides: Vec<Side> = Vec::new();
        for (t, m) in &run.sides {
            let t = &tris[*t as usize];
            let mut depths = samples.map(|p| depth(p, *m, t.normal, &tris, &grid, &mut near));
            depths.sort_by(f32::total_cmp);
            opening |= samples.iter().filter(|p| goes_on(**p, *m, t.normal, &tris, &grid, &mut near)).count() >= 2;
            sides.push(Side { part: t.part as usize, triangle: t.index as usize, normal: t.normal, inward: *m, depth: depths[0] });
        }
        let side = |v: f32, w: f32, end: f32| (v - end).abs() < 0.5 && (w - end).abs() < 0.5;
// Only where a face runs up to that side: the top of a wall that is one sheet lies in it all the way.
        let into = |v: fn(V3) -> f32, way: f32| sides.iter().any(|s| v(s.inward) * way > 0.5);
        let ends = [
            side(a.0, b.0, lo.0) && into(|v| v.0, 1.0),
            side(a.0, b.0, hi.0) && into(|v| v.0, -1.0),
            side(a.1, b.1, lo.1) && into(|v| v.1, 1.0),
            side(a.1, b.1, hi.1) && into(|v| v.1, -1.0),
        ];
        let end_of_model = ends.iter().position(|x| *x).map(|i| i as u8);
        out.push(Edge { a, b, kind: run.kind, sides, opening, end_of_model });
    }
    out
}

fn corners(part: &Part, t: &[u32; 3]) -> Option<[V3; 3]> {
    let get = |i: u32| part.positions.get(i as usize).copied().filter(|p| p.finite());
    Some([get(t[0])?, get(t[1])?, get(t[2])?])
}

/// Every piece of edge between two neighbouring places on it, with the faces that end there, already judged.
fn pieces(parts: &[Part], tris: &[Tri], ids: &[[u32; 3]], places: &[V3]) -> Vec<Piece> {
    let mut uses: HashMap<(u32, u32), Vec<Use>> = HashMap::new();
    for (i, id) in ids.iter().enumerate() {
        for c in 0..3 {
            let (a, b) = (id[c], id[(c + 1) % 3]);
            uses.entry((a.min(b), a.max(b))).or_default().push(Use { tri: i as u32, corner: c as u8 });
        }
    }
    // A long edge beside several short ones (a wall beside its plinth): cut it at the places that lie on it.
    let mut spots = Grid::new(24.0);
    for (i, p) in places.iter().enumerate() {
        spots.cells.entry(spots.key(*p)).or_default().push(i as u32);
    }
    let mut open: Vec<(u32, u32)> = uses.iter().filter(|(_, u)| u.len() == 1).map(|(k, _)| *k).collect();
    open.sort_unstable();
    let mut on = Vec::new();
    for (a, b) in open {
        let (pa, pb) = (places[a as usize], places[b as usize]);
        let length = (pb - pa).len();
        let Some(d) = (pb - pa).unit() else { continue };
        on.clear();
        let steps = (length / 12.0).ceil().max(1.0) as usize;
        let mut seen: Vec<(i32, i32, i32)> = Vec::new();
        for i in 0..=steps {
            let p = pa.lerp(pb, i as f32 / steps as f32);
            for (x, y, z) in [(0.0, 0.0, 0.0), (WELD, WELD, WELD), (-WELD, -WELD, -WELD)] {
                let k = spots.key(p + V3(x, y, z));
                if !seen.contains(&k) {
                    seen.push(k);
                    for &v in spots.cells.get(&k).into_iter().flatten() {
                        let q = places[v as usize] - pa;
                        let t = q.dot(d);
                        if t > WELD && t < length - WELD && (q - d * t).len() < WELD {
                            on.push((t, v));
                        }
                    }
                }
            }
        }
        if on.is_empty() {
            continue;
        }
        on.sort_by(|x, y| x.0.total_cmp(&y.0));
        on.dedup_by_key(|x| x.1);
        let Some(whole) = uses.remove(&(a, b)) else { continue };
        let mut from = a;
        for to in on.iter().map(|x| x.1).chain([b]) {
            uses.entry((from.min(to), from.max(to))).or_default().extend(&whole);
            from = to;
        }
    }

    let mut keys: Vec<(u32, u32)> = uses.keys().copied().collect();
    keys.sort_unstable();
    let mut out = Vec::new();
    for key in keys {
        let along = (places[key.1 as usize] - places[key.0 as usize]).unit();
        let Some(along) = along else { continue };
        // The faces at this piece, a face that is there twice counted once.
        let mut faces: Vec<(u32, V3, Use)> = Vec::new();
        for u in &uses[&key] {
            let t = &tris[u.tri as usize];
            let far = t.at[(u.corner as usize + 2) % 3];
            let m = far - places[key.0 as usize];
            let Some(m) = (m - along * m.dot(along)).unit() else { continue };
            if !faces.iter().any(|(o, n, _)| tris[*o as usize].normal.dot(t.normal) > 0.98 && n.dot(m) > 0.98) {
                faces.push((u.tri, m, *u));
            }
        }
        let kind = match faces.as_slice() {
            [_] => Kind::Free,
            [(s, m, u), (t, n, w)] => {
                let (sn, tn) = (tris[*s as usize].normal, tris[*t as usize].normal);
                if m.dot(*n) > 0.98 && sn.dot(tn) < -0.98 {
                    Kind::Sheet
                } else if sn.dot(tn) < BEND && n.dot(sn) < -0.05 && m.dot(tn) < -0.05 {
                    // Round by its stored normals: a pillar with few sides, not a corner.
                    if sn.dot(tn) > 0.5 && soft(parts, tris, *u, *w) {
                        continue;
                    }
                    Kind::Corner
                } else {
                    continue;
                }
            }
            _ => continue,
        };
        out.push(Piece { a: key.0, b: key.1, kind, sides: faces.iter().map(|(t, m, _)| (*t, *m)).collect() });
    }
    out
}

/// The stored normals of both faces agree at the edge.
fn soft(parts: &[Part], tris: &[Tri], u: Use, w: Use) -> bool {
    let normals = |x: Use| {
        let t = &tris[x.tri as usize];
        let part = &parts[t.part as usize];
        let id = part.triangles[t.index as usize];
        let c = x.corner as usize;
        [part.normals.get(id[c] as usize).copied(), part.normals.get(id[(c + 1) % 3] as usize).copied()]
    };
    // Neighbours run along their common edge in opposite ways.
    let ([a, b], [d, c]) = (normals(u), normals(w));
    let same = |x: Option<V3>, y: Option<V3>| x.zip(y).is_some_and(|(x, y)| x.dot(y) > 0.95);
    same(a, c) && same(b, d)
}

/// Pieces of one straight line between the same faces become one run.
fn join(pieces: Vec<Piece>, tris: &[Tri], places: &[V3]) -> Vec<Piece> {
    let mut at: HashMap<u32, Vec<usize>> = HashMap::new();
    for (i, p) in pieces.iter().enumerate() {
        at.entry(p.a).or_default().push(i);
        at.entry(p.b).or_default().push(i);
    }
    let direction = |p: &Piece| (places[p.b as usize] - places[p.a as usize]).unit().unwrap_or_default();
    let fits = |p: &Piece, q: &Piece| {
        p.kind == q.kind
            && direction(p).dot(direction(q)).abs() > 0.9995
            && p.sides.iter().all(|(s, m)| q.sides.iter().any(|(t, n)| tris[*s as usize].part == tris[*t as usize].part && tris[*s as usize].normal.dot(tris[*t as usize].normal) > 0.995 && m.dot(*n) > 0.99))
    };
    let mut used = vec![false; pieces.len()];
    let mut out = Vec::new();
    for i in 0..pieces.len() {
        if used[i] {
            continue;
        }
        used[i] = true;
        let mut ends = [pieces[i].a, pieces[i].b];
        for end in &mut ends {
            let mut last = i;
            while let Some(&n) = at[end].iter().find(|&&n| !used[n] && n != last && fits(&pieces[i], &pieces[n])) {
                used[n] = true;
                *end = if pieces[n].a == *end { pieces[n].b } else { pieces[n].a };
                last = n;
            }
        }
        out.push(Piece { a: ends[0], b: ends[1], kind: pieces[i].kind, sides: pieces[i].sides.clone() });
    }
    out
}

/// Another face of the model lies on the edge or close in front of it.
fn covered(p: V3, along: V3, outward: V3, sides: &[(u32, V3)], tris: &[Tri], grid: &Grid, near: &mut Vec<u32>) -> bool {
    // The faces that end here, and those that go on from them, do not cover their own edge.
    let own = |t: &Tri| {
        sides.iter().any(|(s, _)| {
            let s = &tris[*s as usize];
            t.normal.dot(s.normal).abs() > 0.98 && (t.at[0] - p).dot(s.normal).abs() < 0.05
        })
    };
    for &i in grid.near(p) {
        let t = &tris[i as usize];
        let q = nearest(p, t.at);
        if (q - p).len() < TOUCH {
            if !own(t) {
                return true;
            }
            // In the face's own plane, but beyond the edge: the wall goes on there in another piece.
            if beyond(p, outward, sides, t, tris) {
                return true;
            }
        }
    }
    grid.along(p, p + outward * 3.0, near);
    near.iter().any(|&i| {
        let t = &tris[i as usize];
        !own(t) && hit(p + outward * 0.02 + along * 0.013, outward, t.at).is_some_and(|k| k > 0.0 && k < 3.0)
    })
}

fn beyond(p: V3, outward: V3, sides: &[(u32, V3)], t: &Tri, tris: &[Tri]) -> bool {
    sides.iter().any(|(s, m)| {
        let s = &tris[*s as usize];
        let q = p - *m * 1.0;
        t.normal.dot(s.normal).abs() > 0.98 && outward.dot(*m) < 0.0 && (nearest(q, t.at) - q).len() < 0.2
    })
}

/// How far the flat face goes on from its edge.
fn depth(p: V3, inward: V3, normal: V3, tris: &[Tri], grid: &Grid, near: &mut Vec<u32>) -> f32 {
    grid.along(p, p + inward * DEPTH, near);
    let mut spans: Vec<(f32, f32)> = near
        .iter()
        .filter_map(|&i| {
            let t = &tris[i as usize];
            (t.normal.dot(normal) > 0.98 && (t.at[0] - p).dot(normal).abs() < 0.25).then(|| span(p, inward, normal, t))?
        })
        .collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut end = 0.0f32;
    for (from, to) in spans {
        if from > end + 0.2 {
            break;
        }
        end = end.max(to);
    }
    end.min(DEPTH)
}

/// The face goes on in its own plane beyond the edge, behind a hole.
fn goes_on(p: V3, inward: V3, normal: V3, tris: &[Tri], grid: &Grid, near: &mut Vec<u32>) -> bool {
    let from = p - inward * 2.0;
    grid.along(from, p - inward * HOLE, near);
    near.iter().any(|&i| {
        let t = &tris[i as usize];
        t.normal.dot(normal) > 0.98 && (t.at[0] - p).dot(normal).abs() < 0.5 && span(p, -inward, normal, t).is_some_and(|(a, _)| a > 2.0 && a < HOLE)
    })
}

/// Where the line from `p` along `d`, in the plane of `t`, runs inside the triangle.
fn span(p: V3, d: V3, normal: V3, t: &Tri) -> Option<(f32, f32)> {
    let (mut lo, mut hi) = (-1e9f32, 1e9f32);
    for i in 0..3 {
        let (a, b) = (t.at[i], t.at[(i + 1) % 3]);
        let inside = normal.cross(b - a);
        let (at, slope) = ((p - a).dot(inside), d.dot(inside));
        let l = inside.len().max(1e-9);
        if slope.abs() < 1e-6 * l {
            if at < -0.02 * l {
                return None;
            }
        } else if slope > 0.0 {
            lo = lo.max(-at / slope);
        } else {
            hi = hi.min(-at / slope);
        }
    }
    (hi > lo + 1e-3 && hi > 0.0).then_some((lo, hi))
}
