//! Which pieces of a model are loose thin things set on it or standing before it: boards, frames, sills, shutters,
//! doors, posts, rails. What is left is the shell: walls, roofs, floors and the blocks they are made of. The two get
//! their shapes from different rules, and every edge belongs to exactly one of them.

use super::find::{Edge, Part};
use super::v3::V3;
use std::collections::HashMap;

/// A loose piece is thinner than this (23 cm).
pub const THIN: f32 = 16.0;
/// Up to this width a thin piece is a board, a post or a leaf of a door; what is wider is a wall or a roof (1 m), ...
pub const WIDE: f32 = 72.0;
/// ... unless it is mostly holes, as a frame or a railing: the share of its box that its faces fill.
const HOLLOW: f32 = 0.45;

/// The finder's edges, taken apart: those of the shell, and those of loose thin pieces.
pub fn split(edges: Vec<Edge>, parts: &[Part]) -> (Vec<Edge>, Vec<Edge>) {
    let loose = loose(parts);
    edges.into_iter().partition(|e| !e.sides.iter().any(|s| loose[s.part].get(s.triangle).copied().unwrap_or(false)))
}

/// For each triangle of each part: it belongs to a loose thin piece. A piece is what hangs together within one part.
pub fn loose(parts: &[Part]) -> Vec<Vec<bool>> {
    parts.iter().map(of_part).collect()
}

fn of_part(part: &Part) -> Vec<bool> {
    // Places a twentieth of a unit apart are one.
    let mut places: HashMap<[i32; 3], u32> = HashMap::new();
    let ids: Vec<u32> = part
        .positions
        .iter()
        .map(|p| {
            let n = places.len() as u32;
            *places.entry(p.array().map(|v| (v * 20.0).round() as i32)).or_insert(n)
        })
        .collect();
    let mut up: Vec<u32> = (0..places.len() as u32).collect();
    fn top(up: &mut [u32], mut i: u32) -> u32 {
        while up[i as usize] != i {
            up[i as usize] = up[up[i as usize] as usize];
            i = up[i as usize];
        }
        i
    }
    let sound = |t: &[u32; 3]| t.iter().all(|i| part.positions.get(*i as usize).is_some_and(|p| p.finite()));
    for t in part.triangles.iter().filter(|t| sound(t)) {
        let [a, b, c] = t.map(|i| ids[i as usize]);
        for (x, y) in [(a, b), (b, c)] {
            let (x, y) = (top(&mut up, x), top(&mut up, y));
            up[x.max(y) as usize] = x.min(y);
        }
    }
    let mut pieces: HashMap<u32, Vec<usize>> = HashMap::new();
    for (i, t) in part.triangles.iter().enumerate().filter(|(_, t)| sound(t)) {
        pieces.entry(top(&mut up, ids[t[0] as usize])).or_default().push(i);
    }
    let mut out = vec![false; part.triangles.len()];
    for piece in pieces.values().filter(|p| thin(part, p)) {
        piece.iter().for_each(|i| out[*i] = true);
    }
    out
}

fn thin(part: &Part, piece: &[usize]) -> bool {
    let corners = || piece.iter().map(|i| part.triangles[*i].map(|i| part.positions[i as usize]));
    let area = |[a, b, c]: [V3; 3]| (b - a).cross(c - a) * 0.5;
    // The piece's own axes: out of its largest triangle, and along that one's longest side.
    let Some(largest) = corners().max_by(|a, b| area(*a).len().total_cmp(&area(*b).len())) else { return false };
    let Some(out) = area(largest).unit() else { return false };
    let [a, b, c] = largest;
    let sides = [b - a, c - b, a - c];
    // Of a right-angled triangle the longest side is the slanted one: the longer of the other two runs with the piece.
    let square = sides.iter().enumerate().find(|(i, s)| s.unit().unwrap_or_default().dot(sides[(i + 1) % 3].unit().unwrap_or_default()).abs() < 0.05);
    let along = match square {
        Some((i, s)) if s.len() >= sides[(i + 1) % 3].len() => *s,
        Some((i, _)) => sides[(i + 1) % 3],
        None => sides.into_iter().fold(V3::default(), |m, s| if s.len() > m.len() { s } else { m }),
    };
    let Some(along) = along.unit() else { return false };
    let axes = [out, along, out.cross(along)];
    let size = axes.map(|x| {
        let (lo, hi) = corners().flatten().map(|p| p.dot(x)).fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
        hi - lo
    });
    let mut sorted = size;
    sorted.sort_by(f32::total_cmp);
    if sorted[0] >= THIN {
        return false;
    }
    // The faces that look along the thinnest axis, front and back, against the box's.
    let k = (0..3).min_by(|a, b| size[*a].total_cmp(&size[*b])).unwrap_or(0);
    let (front, back) = corners().map(|t| area(t).dot(axes[k])).fold((0.0f32, 0.0f32), |(f, b), v| if v > 0.0 { (f + v, b) } else { (f, b - v) });
    sorted[1] < WIDE || front.max(back) < HOLLOW * sorted[1] * sorted[2]
}
