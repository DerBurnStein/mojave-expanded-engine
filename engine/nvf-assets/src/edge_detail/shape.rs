//! Gives the edges of a building a shape that fits the material.
//!
//! Everything here is added on top; no triangle of the model is cut or moved. A piece rises out of the wall a hand's
//! width before the edge, from a hair below the surface and with the wall's own picture, colour and normal, so nobody
//! sees where it begins; at the edge it stands a little proud, and there it has its shape. This way nothing can open a
//! gap, no two faces lie in one place, and light that is traced against the original's surface starts outside of it.
//!
//! [`Limits`]: so many units beyond the original's faces where one can touch them, more above, less on thin things;
//! nothing far above the ground; and a number of triangles for each model.
//!
//! All sizes here fit walls and boards. For things the size of a hand, hand everything over enlarged (places times
//! k, limits as they are then) and make the result smaller again.

use super::courses::{joints, Picture};
use super::find::{Edge, Kind, Side};
use super::v3::V3;
use super::{lumps, wear, wood};
use std::cell::Cell;

/// What the shapes of a model must keep to. Heights count from the model's zero, or from its lowest place if that is
/// higher.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    /// The most anything stands out where one can touch it.
    pub out: f32,
    /// What nobody on the ground reaches, and the most that things stand out above it.
    pub touch: f32,
    pub out_high: f32,
    /// The most that stands into a doorway or a window, so that doors still close.
    pub in_opening: f32,
    /// Above the first there is half of the detail, above the second nothing: nobody comes near.
    pub high: [f32; 2],
    /// New triangles for one model at most. Models with more edge than that get longer steps and lose their short edges.
    pub most: usize,
    /// The model may be a piece of a kit: open ends in the upright sides of its box stay as they are ([`Leave::Joint`]).
    pub kit: bool,
    /// The model stands in the ground: its lower rim stays as it is ([`Leave::Foot`]).
    pub foot: bool,
}

impl Limits {
    /// Walls and roofs.
    pub const BUILDING: Limits = Limits { out: 3.0, touch: 170.0, out_high: 5.5, in_opening: 0.7, high: [700.0, 1400.0], most: 26_000, kit: true, foot: true };
}

/// How far below the surface a piece begins and ends.
pub(super) const UNDER: f32 = 0.12;
/// Faces narrower than this get nothing.
const THINNEST: f32 = 1.6;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Material {
    Wood,
    Brick,
    Concrete,
    Plaster,
    Metal,
    Other,
}

impl Material {
    /// By the name of the picture. The table is short on purpose: what it does not know gets a plain worn edge.
    pub fn of(picture: &str) -> Material {
        let p = picture.to_ascii_lowercase();
        let has = |w: &[&str]| w.iter().any(|w| p.contains(w));
        if has(&["wood", "plank", "goodhome", "prospectorsaloon", "barn", "shack", "timber", "lumber", "crate", "fencepick", "usohome"]) {
            Material::Wood
        } else if has(&["brick", "cinder"]) {
            Material::Brick
        } else if has(&["metal", "steel", "rust", "corrug", "iron", "pipe", "alum", "vault", "warehouse", "indext"]) {
            Material::Metal
        } else if has(&["plaster", "stucco", "adobe", "bungalow", "ranchhouse"]) {
            Material::Plaster
        } else if has(&["concrete", "cement", "quad", "pavement", "stone", "marble", "sidewalk", "apartment", "hoover", "barrier", "wall", "overpass"]) {
            Material::Concrete
        } else {
            Material::Other
        }
    }
}

/// What the maker reads from one shape of the model.
pub struct Skin<'a> {
    pub at: &'a [V3],
    /// Empty when the shape has none.
    pub uv: &'a [[f32; 2]],
    /// Empty when the shape has none.
    pub colour: &'a [[f32; 4]],
    pub triangles: &'a [[u32; 3]],
    /// As [`super::find::Part::solid`]. The others are only moved.
    pub solid: bool,
    pub material: Material,
    pub picture: Option<&'a Picture>,
}

/// New triangles for one shape; the numbers count from its own first corner.
#[derive(Default, Clone, Debug)]
pub struct Added {
    /// Triangles of the shape itself that something new replaces.
    pub gone: Vec<u32>,
    /// Corners of the shape itself that have to go to another place: dirt and paint that lie on a wall, a hair before
    /// it, would vanish behind the new shape of its edge.
    pub moved: Vec<(u32, V3)>,
    pub at: Vec<V3>,
    pub normals: Vec<V3>,
    pub uv: Vec<[f32; 2]>,
    pub colour: Vec<[f32; 4]>,
    pub triangles: Vec<[u32; 3]>,
}

/// Even random numbers that are the same at every start.
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64, at: V3) -> Self {
        let q = |v: f32| (v * 4.0).round() as i64 as u64;
        let mut d = Dice(seed ^ q(at.0).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ q(at.1).wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ q(at.2).wrapping_mul(0x1656_67B1_9E37_79F9));
        d.roll();
        d
    }
    /// 0 to 1.
    pub fn roll(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.roll()
    }
    pub fn chance(&mut self, p: f32) -> bool {
        self.roll() < p
    }
}

/// A slow wave through random heights, one for each `step` units; -1 to 1.
pub(super) struct Wave {
    heights: Vec<f32>,
    step: f32,
}

impl Wave {
    pub fn new(dice: &mut Dice, length: f32, step: f32) -> Self {
        Wave { heights: (0..(length / step) as usize + 3).map(|_| dice.range(-1.0, 1.0)).collect(), step }
    }
    pub fn at(&self, s: f32) -> f32 {
        let x = (s / self.step).clamp(0.0, (self.heights.len() - 2) as f32);
        let i = x as usize;
        let t = x - i as f32;
        let t = t * t * (3.0 - 2.0 * t);
        self.heights[i] * (1.0 - t) + self.heights[i + 1] * t
    }
}

/// One flat face at the edge, laid out as distance along the edge and depth from it.
pub(super) struct Face<'a> {
    pub start: V3,
    pub along: V3,
    pub side: Side,
    /// Corners as (along, deep), with the picture's place and the colour there.
    pub near: Vec<Corner3>,
    length: f32,
    pub skin: &'a Skin<'a>,
    /// The triangle found last: the next question is mostly about the same one.
    last: Cell<usize>,
}

#[derive(Clone, Copy)]
pub(super) struct Corner3 {
    pub p: [[f32; 2]; 3],
    pub uv: [[f32; 2]; 3],
    pub colour: [[f32; 4]; 3],
}

impl<'a> Face<'a> {
    pub fn new(edge: &Edge, side: Side, skin: &'a Skin<'a>) -> Self {
        Self::before(edge, side, skin, 0.3)
    }
    /// The triangles that lie in the plane of the face or up to `up` units before it.
    pub fn before(edge: &Edge, side: Side, skin: &'a Skin<'a>, up: f32) -> Self {
        let along = edge.direction();
        let length = edge.length();
        let mut near = Vec::new();
        for t in skin.triangles {
            let Some(at) = corner(skin.at, t) else { continue };
            // In the plane of the face, and near the edge.
            if at.iter().any(|p| !(-0.3..=up).contains(&(*p - edge.a).dot(side.normal))) {
                continue;
            }
            let p = at.map(|p| [(p - edge.a).dot(along), (p - edge.a).dot(side.inward)]);
            let out = |k: usize, from: f32, to: f32| p.iter().all(|q| q[k] < from) || p.iter().all(|q| q[k] > to);
            if out(0, -1.0, length + 1.0) || out(1, -0.1, super::find::DEPTH) || area(p).abs() < 1e-3 {
                continue;
            }
            let uv = corner(skin.uv, t).unwrap_or_default();
            let colour = corner(skin.colour, t).unwrap_or([[1.0; 4]; 3]);
            near.push(Corner3 { p, uv, colour });
        }
        Face { start: edge.a, along, side, near, length, skin, last: Cell::new(0) }
    }
    /// The triangle at a place of the face, or the one nearest to it, and the shares of its corners.
    /// Never beyond the ends of the edge: another part of the picture may begin there.
    fn triangle(&self, q: [f32; 2]) -> Option<(&Corner3, [f32; 3])> {
        let q = [q[0].clamp(0.0, self.length), q[1]];
        let miss_of = |c: &Corner3| {
            let w = weights(c.p, q);
            ((-w[0]).max(-w[1]).max(-w[2]).max(0.0), w)
        };
        let mut c = self.near.get(self.last.get())?;
        let (mut miss, mut w) = miss_of(c);
        if miss > 1e-4 {
            for (i, other) in self.near.iter().enumerate() {
                let (m, v) = miss_of(other);
                if m < miss {
                    (miss, w, c) = (m, v, other);
                    self.last.set(i);
                    if miss <= 1e-4 {
                        break;
                    }
                }
            }
        }
        // A little beyond the last triangle: go on in its picture, but not far.
        if miss > 0.5 {
            w = w.map(|v| v.clamp(0.0, 1.0));
            let s = w[0] + w[1] + w[2];
            w = w.map(|v| v / s);
        }
        Some((c, w))
    }
    /// The picture's place at a place of the face. Beyond the edge the face is mirrored, so that a picture with several
    /// surfaces side by side is never left.
    pub fn picture(&self, along: f32, deep: f32) -> [f32; 2] {
        self.triangle([along, deep.abs()]).map_or([0.0; 2], |(c, w)| std::array::from_fn(|k| w[0] * c.uv[0][k] + w[1] * c.uv[1][k] + w[2] * c.uv[2][k]))
    }
    /// The same, and the colour there.
    pub fn sample(&self, along: f32, deep: f32) -> ([f32; 2], [f32; 4]) {
        let Some((c, w)) = self.triangle([along, deep.abs()]) else { return ([0.0; 2], [1.0; 4]) };
        let uv = std::array::from_fn(|k| w[0] * c.uv[0][k] + w[1] * c.uv[1][k] + w[2] * c.uv[2][k]);
        (uv, std::array::from_fn(|k| (w[0] * c.colour[0][k] + w[1] * c.colour[1][k] + w[2] * c.colour[2][k]).clamp(0.0, 1.0)))
    }
    /// One of the triangles covers this place.
    pub fn inside(&self, along: f32, deep: f32) -> bool {
        self.triangle([along, deep]).is_some_and(|(c, _)| weights(c.p, [along, deep]).iter().all(|w| *w > -0.02))
    }
    /// The picture goes on without a break from one place of the face to the other. Many models have several surfaces
    /// in one picture: a new piece across such a seam would show everything that lies between them.
    pub fn smooth(&self, from: [f32; 2], to: [f32; 2]) -> bool {
        let Some((c, _)) = self.triangle(from) else { return false };
        let w = weights(c.p, to);
        let go_on: [f32; 2] = std::array::from_fn(|k| w[0] * c.uv[0][k] + w[1] * c.uv[1][k] + w[2] * c.uv[2][k]);
        let there = self.picture(to[0], to[1]);
        (go_on[0] - there[0]).abs() < 0.012 && (go_on[1] - there[1]).abs() < 0.012
    }
    pub fn place(&self, along: f32, deep: f32, high: f32) -> V3 {
        self.start + self.along * along + self.side.inward * deep + self.side.normal * high
    }
}

pub(super) fn corner<T: Copy>(from: &[T], t: &[u32; 3]) -> Option<[T; 3]> {
    Some([*from.get(t[0] as usize)?, *from.get(t[1] as usize)?, *from.get(t[2] as usize)?])
}
fn area([a, b, c]: [[f32; 2]; 3]) -> f32 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}
fn weights(p: [[f32; 2]; 3], q: [f32; 2]) -> [f32; 3] {
    let k = 1.0 / area(p);
    let (u, v) = (area([q, p[1], p[2]]) * k, area([p[0], q, p[2]]) * k);
    [u, v, 1.0 - u - v]
}

impl Added {
    pub(super) fn put(&mut self, at: V3, normal: V3, uv: [f32; 2], colour: [f32; 4]) -> u32 {
        self.at.push(at);
        self.normals.push(normal.unit().unwrap_or(V3(0.0, 0.0, 1.0)));
        self.uv.push(uv);
        self.colour.push(colour);
        self.at.len() as u32 - 1
    }
    /// One corner; its picture and colour are those of the face at (`along`, `deep`), the colour times `shade`.
    pub(super) fn corner(&mut self, face: &Face, at: V3, normal: V3, along: f32, deep: f32, shade: f32) -> u32 {
        let (uv, c) = face.sample(along, deep);
        self.put(at, normal, uv, [c[0] * shade, c[1] * shade, c[2] * shade, c[3]])
    }
    /// Two triangles, turned so that they face the way their normals point.
    pub(super) fn quad(&mut self, q: [u32; 4]) {
        self.triangle([q[0], q[1], q[2]]);
        self.triangle([q[0], q[2], q[3]]);
    }
    pub(super) fn triangle(&mut self, t: [u32; 3]) {
        let [a, b, c] = t.map(|i| self.at[i as usize]);
        let n = (b - a).cross(c - a);
        if n.len() < 1e-5 {
            return;
        }
        let want = t.iter().fold(V3::default(), |s, i| s + self.normals[*i as usize]);
        self.triangles.push(if n.dot(want) >= 0.0 { t } else { [t[0], t[2], t[1]] });
    }
    /// A sheet of `columns` corners a row.
    pub(super) fn sheet(&mut self, corners: &[u32], columns: usize) {
        for r in 1..corners.len() / columns {
            for c in 1..columns {
                let (i, j) = ((r - 1) * columns + c, r * columns + c);
                self.quad([corners[i - 1], corners[i], corners[j], corners[j - 1]]);
            }
        }
    }
}

/// Why an edge gets nothing. The first two are the rule for joints.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Leave {
    /// An open end in one of the upright sides of the box round the model: that is how a kit piece ends where the
    /// next one begins. In the original's towns and rooms four of five such ends go on flat in a neighbour, and one in
    /// a hundred of all others.
    Joint,
    /// The lower rim of the model: in the ground.
    Foot,
    Thin,
}

/// Whether an edge gets a shape. `lowest` is the lowest place of the model.
pub fn leave(edge: &Edge, lowest: f32, limits: &Limits) -> Option<Leave> {
    if limits.kit && edge.open() && edge.end_of_model.is_some() {
        return Some(Leave::Joint);
    }
    let level = edge.direction().2.abs() < 0.5;
    if limits.foot && level && edge.a.2.max(edge.b.2) < lowest + 10.0 && edge.sides.iter().all(|s| s.normal.2 < 0.5) {
        return Some(Leave::Foot);
    }
    if edge.sides.iter().any(|s| s.depth < THINNEST) {
        return Some(Leave::Thin);
    }
    None
}

/// One edge and all that its shape depends on.
pub(super) struct Site<'a> {
    pub edge: &'a Edge,
    pub faces: Vec<Face<'a>>,
    pub length: f32,
    /// Joints between planks or bricks that end here, for each face.
    pub rows: Vec<Vec<f32>>,
    pub limits: &'a Limits,
    /// The height that the limits count from.
    pub ground: f32,
    /// 1, or more where detail has to be saved: steps are longer by this.
    pub spare: f32,
}

impl Site<'_> {
    /// How far things may stand out at this place of the edge.
    pub fn most(&self, along: f32) -> f32 {
        match self.edge.a.2 + self.edge.direction().2 * along {
            _ if self.edge.opening => self.limits.in_opening,
            z if z > self.ground + self.limits.touch => self.limits.out_high,
            _ => self.limits.out,
        }
    }
}

/// What a finished edge tells the dirt that lies on it.
#[derive(Default)]
pub(super) struct Cover {
    /// How far the wall itself now stands out.
    pub high: f32,
    /// Where a board covers it, for each side: from, to, and how wide.
    pub boards: [Vec<[f32; 3]>; 2],
    /// Where single planks stand out, for each side: from, to, how far right at the corner and how far beside it.
    pub planks: [Vec<[f32; 4]>; 2],
}

/// The seed for a model: from its path, so that a model looks the same at every start.
pub fn seed_of(path: &str) -> u64 {
    path.bytes().fold(SALT, |h, b| (h ^ if b == b'/' { b'\\' } else { b.to_ascii_lowercase() } as u64).wrapping_mul(0x100_0000_01b3))
}
const SALT: u64 = 0xcbf2_9ce4_8422_2320;

/// The shapes for all edges, one entry for each of the model's shapes. `seed`: the same for all copies of a model.
pub fn shape(edges: &[Edge], skins: &[Skin], seed: u64, limits: &Limits) -> Vec<Added> {
    let all = || skins.iter().flat_map(|s| s.at).map(|p| p.2).filter(|z| z.is_finite());
    let lowest = all().fold(f32::INFINITY, f32::min);
    // Models stand with their zero on the ground; what is lower is their foundation.
    let ground = lowest.max(0.0);
    let standing: Vec<Edge> = edges.iter().filter(|e| leave(e, lowest, limits).is_none() && e.a.2.min(e.b.2) < ground + limits.high[1]).flat_map(|e| covered(e, skins)).collect();
    let mut sites = Vec::new();
    for edge in &standing {
        let faces: Vec<Face> = edge.sides.iter().map(|s| Face::new(edge, *s, &skins[s.part])).collect();
        let length = edge.length();
        let courses = faces.iter().all(|f| matches!(f.skin.material, Material::Wood | Material::Brick));
        // Boards, posts and frames have no ends of planks on them.
        let deep = |i: usize| faces[i].side.depth > 6.0 && faces.get(1 - i).is_some_and(|f| f.side.depth > 4.0);
        let rows = (0..faces.len()).map(|i| if courses && deep(i) { rows(&faces[i], length) } else { Vec::new() }).collect();
        let far = if edge.a.2.min(edge.b.2) > ground + limits.high[0] { 2.0 } else { 1.0 };
        sites.push((far, Site { edge, faces, length, rows, limits, ground, spare: far }));
    }
    let mut spare = 1.0;
    for _ in 0..4 {
        let mut out = vec![Added::default(); skins.len()];
        for (far, site) in &mut sites {
            site.spare = *far * spare;
            // Where much has to be saved, the short ones go first.
            if spare > 1.5 && site.length < 14.0 * spare {
                continue;
            }
            one(site, skins, seed, &mut out);
        }
        let n: usize = out.iter().map(|a| a.triangles.len()).sum();
        if n <= limits.most {
            return out;
        }
        spare *= (n as f32 / limits.most as f32 * 1.15).max(1.5);
    }
    // More edge than this can carry: better none than a stall.
    vec![Added::default(); skins.len()]
}

/// The stretches of an edge at which both faces are really there and their pictures have no seam. An edge goes on where
/// a rail or a beam stands before one of its faces, and the picture of that face says nothing about such a place.
fn covered(edge: &Edge, skins: &[Skin]) -> Vec<Edge> {
    const STEP: f32 = 2.0;
    const SHORTEST: f32 = 8.0;
    let faces: Vec<Face> = edge.sides.iter().map(|s| Face::new(edge, *s, &skins[s.part])).collect();
    let length = edge.length();
    let n = (length / STEP).ceil().max(1.0) as usize;
    let depths = |f: &Face| [(f.side.depth * 0.3).min(1.0), f.side.depth * 0.3, f.side.depth * 0.6];
    let there = |s: f32| faces.iter().all(|f| depths(f).iter().step_by(2).all(|d| f.inside(s, *d)));
    let goes_on = |a: f32, b: f32| faces.iter().all(|f| depths(f).iter().take(2).all(|d| f.smooth([a, *d], [b, *d])));
    let middle = |i: usize| length * (i as f32 + 0.5) / n as f32;
    // Stretches as places along the edge.
    let mut runs: Vec<[f32; 2]> = Vec::new();
    let mut from: Option<f32> = None;
    for i in 0..n {
        let on = there(middle(i));
        if let (true, Some(f)) = (on && i > 0, from) {
            if !goes_on(middle(i - 1), middle(i)) {
                // Where exactly?
                let (mut a, mut b) = (middle(i - 1), middle(i));
                for _ in 0..6 {
                    let m = (a + b) * 0.5;
                    if goes_on(middle(i - 1), m) { a = m } else { b = m }
                }
                runs.push([f, a - 0.05]);
                from = Some(b + 0.05);
            }
        }
        match (on, from) {
            (true, None) => from = Some(if i == 0 { 0.0 } else { middle(i) - 0.5 * STEP.min(length / n as f32) }),
            (false, Some(f)) => {
                runs.push([f, middle(i - 1)]);
                from = None;
            }
            _ => {}
        }
    }
    if let Some(f) = from {
        runs.push([f, length]);
    }
    let whole = runs.len() == 1 && runs[0] == [0.0, length];
    runs.retain(|r| r[1] - r[0] > SHORTEST || whole);
    let mut out = Vec::new();
    for [a, b] in runs {
        let mut part = edge.clone();
        (part.a, part.b) = (edge.a + faces[0].along * a, if b == length { edge.b } else { edge.a + faces[0].along * b });
        // Into the wall as well: only as deep as the picture goes on.
        for (f, side) in faces.iter().zip(&mut part.sides) {
            let looks = ((b - a) / 12.0).ceil().clamp(1.0, 24.0) as usize;
            for i in 0..looks {
                let s = a + (b - a) * (i as f32 + 0.5) / looks as f32;
                let start = (side.depth * 0.3).min(0.5);
                let mut d = start;
                while d < side.depth && f.smooth([s, start], [s, d]) {
                    d += 1.0;
                }
                side.depth = side.depth.min(d);
            }
        }
        out.push(part);
    }
    out.retain(|e| e.sides.iter().all(|s| s.depth >= THINNEST));
    out
}

/// The joints between planks that end at this edge.
fn rows(face: &Face, length: f32) -> Vec<f32> {
    let Some(picture) = face.skin.picture else { return Vec::new() };
    joints(length, face.side.depth.min(26.0), |s, d| picture.at(face.picture(s, d)))
}

fn one(site: &Site, skins: &[Skin], seed: u64, out: &mut [Added]) {
    let mut dice = Dice::new(seed, site.edge.a.lerp(site.edge.b, 0.5));
    let woody = site.edge.kind == Kind::Corner && site.faces.iter().all(|f| f.skin.material == Material::Wood);
    let cover = if woody { wood::corner(site, seed, &mut dice, out) } else { None };
    let cover = cover.unwrap_or_else(|| Cover { high: wear::bead(site, &mut dice, out), ..Default::default() });
    if cover.high > 0.0 {
        lumps::lumps(site, skins, &cover, &mut dice, out);
        lumps::carry(site.edge, skins, &cover, out);
    }
}
