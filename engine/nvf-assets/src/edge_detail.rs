//! Shaped edges on buildings seen from near (an NVForever design feature, not a parity item; off
//! unless `NVF_BUILDING_EDGES` is set, and it needs `NVF_MESH_LEVELS`).
//!
//! **Why.** The original's walls end in dead straight edges without any thickness. From a few
//! metres away that is the first thing that looks wrong, whatever the texture shows.
//!
//! **What.** When a building's model is prepared (`model.rs`, on the read pool's threads), its
//! finished shapes are looked at together: [`find`] tells which edges one sees, [`shape`] lays a
//! shape over each that fits the material, from the model's path and the place of the edge alone,
//! so that it is the same at every start. Nothing of the original is cut or moved but dirt cards
//! that lie on a wall; what is new rises out of the wall with the wall's own texture, colour and
//! normal, so it is part of the same mesh, material and draw.
//!
//! **Near only.** The shape's own mesh stays the original one, for the light's scene, the cache
//! and whatever asks where a mesh came from. The one with edges hangs beside it as its finest
//! level ([`Near`]), which `nvforever`'s `mesh_lod.rs` draws up to about 20 m.
//!
//! Collision, picking and shots read the file's own Havok shapes and are not touched. Models that
//! move (a rig, a skin, morphs) are left alone.

mod bc7;
mod courses;
mod find;
mod lumps;
// Which pieces belong to a rule of their own: nothing asks yet.
#[allow(dead_code)]
mod pieces;
mod shape;
mod splinters;
mod v3;
mod wear;
mod wood;

#[cfg(test)]
mod find_tests;
#[cfg(test)]
mod pieces_tests;
#[cfg(test)]
mod shape_tests;
#[cfg(test)]
mod tests;

use crate::data::GameData;
use crate::mesh_levels::{MeshLevels, Near};
use crate::model::ModelSink;
use crate::NifMaterial;
use bevy::math::{Affine3A, Vec3A};
use bevy::mesh::{Indices, MeshVertexAttribute, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;
use courses::Picture;
use find::Part;
use shape::{Added, Limits, Material, Skin};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use v3::V3;

/// How wrong the mesh without edges counts beside the one with them, in units: with one pixel
/// allowed that is seen up to 20 m away at 1440 lines and up to 15 m at 1080 [design: the change
/// then moves the outline of a wall by 3 to 4 pixels].
const ERROR: f32 = 0.85;
/// The longest side of the texture level that is read, in texels: joints between planks are 5 to
/// 10 wide in one of 1024.
const SIDE: u32 = 512;
/// Textures kept for the next model; each a quarter of a megabyte, or twice that with holes.
const KEPT: usize = 24;

/// The switch: `NVF_BUILDING_EDGES=1`; with `2` every model says in the log what it got.
fn switch() -> u8 {
    static AT: OnceLock<u8> = OnceLock::new();
    *AT.get_or_init(|| {
        let asked = parse(std::env::var("NVF_BUILDING_EDGES").ok().as_deref());
        if asked > 0 && crate::mesh_levels::allowed().is_none() {
            warn!("building edges: NVF_BUILDING_EDGES does nothing without NVF_MESH_LEVELS, which draws near shapes finer than far ones");
            return 0;
        }
        if asked > 0 {
            info!("building edges: buildings near by are drawn with shaped edges (NVF_BUILDING_EDGES)");
        }
        asked
    })
}

fn parse(value: Option<&str>) -> u8 {
    value.and_then(|v| v.trim().parse().ok()).filter(|v| *v <= 2).unwrap_or(0)
}

/// Whether the model at `path` is part of a building. Rooms (`dungeons\`) are not taken yet.
fn building(path: &str) -> bool {
    let path = inside(path);
    let mut parts = path.split('\\');
    let mut first = parts.next().unwrap_or("");
    if first.starts_with("dlc") || first.starts_with("nvdlc") {
        first = parts.next().unwrap_or("");
    }
    let wanted = matches!(first, "architecture" | "scol") || path.starts_with("clutter\\fence\\");
    wanted && !["_lod", "marker", "imposter"].iter().any(|w| path.contains(w))
}

/// The path below `meshes\`.
fn inside(path: &str) -> &str {
    path.strip_prefix("meshes\\").unwrap_or(path)
}

/// What a shape is to the edges.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Surface {
    /// A wall, a roof: it has edges.
    Solid,
    /// Something thin on a wall, with holes or see-through: it goes along with the wall's edge.
    Card,
}

impl Surface {
    /// `fixed`: its vertices are written elsewhere (as for [`crate::mesh_levels::Rules::of`]).
    pub(crate) fn of(material: &NifMaterial, fixed: bool) -> Option<Self> {
        let x = &material.extension;
        if fixed || x.refract || x.first_person || x.solid_core.is_some() {
            return None;
        }
        match material.base.alpha_mode {
            // One that lies on another surface would part from it.
            AlphaMode::Opaque if x.decal || material.base.depth_bias != 0.0 => None,
            AlphaMode::Opaque => Some(Self::Solid),
            _ => Some(Self::Card),
        }
    }
}

/// A finished shape of the model.
struct Taken {
    full: Handle<Mesh>,
    mesh: Mesh,
    /// To the space below the model's root, in which its shapes stand together.
    to_root: Affine3A,
    texture: String,
    surface: Surface,
}

/// The shapes of one building while it is prepared.
pub(crate) struct Collector {
    path: String,
    shapes: Vec<Taken>,
    /// A shape was made here and not taken from a sibling, which has its edges already.
    fresh: bool,
}

impl Collector {
    /// `None` when the switch is off or `path` (normalised) is no building.
    pub(crate) fn new(path: &str) -> Option<Self> {
        (switch() > 0 && building(path)).then(|| Self { path: inside(path).to_string(), shapes: Vec::new(), fresh: false })
    }

    /// `mesh`: a copy of the finished mesh behind `full`; `shared`: that is a cached sibling's.
    pub(crate) fn take(&mut self, full: &Handle<Mesh>, mesh: Mesh, surface: Surface, to_root: Affine3A, texture: Option<&String>, shared: bool) {
        self.fresh |= !shared;
        self.shapes.push(Taken { full: full.clone(), mesh, to_root, texture: texture.cloned().unwrap_or_default(), surface });
    }

    /// Make the edges and hand the finer meshes to `sink`. Whatever goes wrong here costs the
    /// model its edges and nothing else.
    pub(crate) fn finish(self, sink: &mut impl ModelSink) {
        if !self.fresh {
            return;
        }
        let begun = std::time::Instant::now();
        let data = sink.data().clone();
        let made = crate::guard::guarded(|| Ok(self.make(|texture| picture(&data, texture))));
        let made = made.unwrap_or_else(|e| {
            warn!("building edges: {}: none, {e}", self.path);
            Vec::new()
        });
        let ball = ball(&self.shapes);
        let mut added = 0;
        for (shape, near) in self.shapes.iter().zip(made) {
            let Some(mesh) = near else { continue };
            let count = |m: &Mesh| m.indices().map_or(0, |i| i.len() as u32 / 3);
            let (triangles, full) = (count(&mesh), count(&shape.mesh));
            added += u64::from(triangles.saturating_sub(full));
            // A card has no levels of its own: the whole model's ball makes it change with the walls.
            let back = shape.to_root.inverse();
            let plain = MeshLevels {
                centre: back.transform_point3(ball.0),
                radius: ball.1 * back.matrix3.x_axis.length(),
                triangles: full,
                ..default()
            };
            let mesh = sink.mesh(mesh);
            sink.near(&shape.full, Near { mesh, error: ERROR, triangles }, plain);
        }
        TALLY.add(added, begun.elapsed());
        if switch() > 1 {
            info!("building edges: {}: {added} triangles in {:.1} ms", self.path, begun.elapsed().as_secs_f32() * 1000.0);
        }
    }

    /// For each shape the mesh with edges, `None` for one that has no new part.
    fn make(&self, picture: impl Fn(&str) -> Option<Arc<Picture>>) -> Vec<Option<Mesh>> {
        let raw: Vec<Option<Raw>> = self.shapes.iter().map(Raw::of).collect();
        // A corner between two shapes is of both: with one unreadable there would be half of it.
        if self.shapes.iter().zip(&raw).any(|(s, r)| s.surface == Surface::Solid && r.is_none()) {
            return Vec::new();
        }
        let empty = Raw::default();
        let raw: Vec<&Raw> = raw.iter().map(|r| r.as_ref().unwrap_or(&empty)).collect();
        let solid = |i: usize| self.shapes[i].surface == Surface::Solid;
        let parts: Vec<Part> = raw.iter().enumerate().map(|(i, r)| Part { positions: &r.at, normals: &r.normals, triangles: &r.triangles, solid: solid(i) }).collect();
        let edges = find::find(&parts);
        if edges.is_empty() {
            return Vec::new();
        }
        let materials: Vec<Material> = self.shapes.iter().map(|s| Material::of(&s.texture)).collect();
        // Only where joints or holes are looked for.
        let looked_at = |i: usize| !solid(i) || matches!(materials[i], Material::Wood | Material::Brick);
        let pictures: Vec<Option<Arc<Picture>>> = self.shapes.iter().enumerate().map(|(i, s)| looked_at(i).then(|| picture(&s.texture)).flatten()).collect();
        let skins: Vec<Skin> = raw
            .iter()
            .enumerate()
            .map(|(i, r)| Skin { at: &r.at, uv: &r.uv, colour: &r.colour, triangles: &r.triangles, solid: solid(i), material: materials[i], picture: pictures[i].as_deref() })
            .collect();
        let added = shape::shape(&edges, &skins, shape::seed_of(&self.path), &Limits::BUILDING);
        self.shapes.iter().zip(added).map(|(s, a)| grown(&s.mesh, s.to_root, &a)).collect()
    }
}

/// A ball around all shapes, in the space below the root.
fn ball(shapes: &[Taken]) -> (Vec3, f32) {
    let points = || {
        shapes.iter().flat_map(|s| {
            let at: &[[f32; 3]] = match s.mesh.attribute(Mesh::ATTRIBUTE_POSITION) {
                Some(VertexAttributeValues::Float32x3(at)) => at,
                _ => &[],
            };
            at.iter().map(|p| s.to_root.transform_point3(Vec3::from(*p)))
        })
    };
    let (lo, hi) = points().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), p| (lo.min(p), hi.max(p)));
    let centre = (lo + hi) * 0.5;
    if !centre.is_finite() {
        return (Vec3::ZERO, 0.0);
    }
    (centre, points().map(|p| p.distance_squared(centre)).fold(0.0, f32::max).sqrt())
}

/// A shape's mesh as the finder and the maker read it, in the space below the root.
#[derive(Default)]
struct Raw {
    at: Vec<V3>,
    normals: Vec<V3>,
    uv: Vec<[f32; 2]>,
    colour: Vec<[f32; 4]>,
    triangles: Vec<[u32; 3]>,
}

/// What a mesh with edges is written in; one with anything else beside it is left alone.
const ATTRIBUTES: [MeshVertexAttribute; 5] =
    [Mesh::ATTRIBUTE_POSITION, Mesh::ATTRIBUTE_NORMAL, Mesh::ATTRIBUTE_UV_0, Mesh::ATTRIBUTE_COLOR, Mesh::ATTRIBUTE_TANGENT];

impl Raw {
    fn of(shape: &Taken) -> Option<Self> {
        let (mesh, m) = (&shape.mesh, shape.to_root.matrix3);
        if mesh.primitive_topology() != PrimitiveTopology::TriangleList || m.determinant().is_nan() || m.determinant() <= 1e-9 {
            return None;
        }
        if mesh.try_attributes().ok()?.any(|(a, _)| ATTRIBUTES.iter().all(|k| k.id != a.id)) {
            return None;
        }
        let Some(VertexAttributeValues::Float32x3(at)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else { return None };
        let Some(VertexAttributeValues::Float32x3(normals)) = mesh.attribute(Mesh::ATTRIBUTE_NORMAL) else { return None };
        let Some(VertexAttributeValues::Float32x2(uv)) = mesh.attribute(Mesh::ATTRIBUTE_UV_0) else { return None };
        let colour = match mesh.attribute(Mesh::ATTRIBUTE_COLOR) {
            Some(VertexAttributeValues::Float32x4(c)) => c.clone(),
            None => Vec::new(),
            _ => return None,
        };
        if !matches!(mesh.attribute(Mesh::ATTRIBUTE_TANGENT), None | Some(VertexAttributeValues::Float32x4(_))) {
            return None;
        }
        let of_normals = m.inverse().transpose();
        let v = |p: Vec3A| V3(p.x, p.y, p.z);
        Some(Self {
            at: at.iter().map(|p| v(shape.to_root.transform_point3a(Vec3A::from(*p)))).collect(),
            normals: normals.iter().map(|n| v((of_normals * Vec3A::from(*n)).normalize_or_zero())).collect(),
            uv: uv.clone(),
            colour,
            triangles: triangles(mesh)?,
        })
    }
}

fn triangles(mesh: &Mesh) -> Option<Vec<[u32; 3]>> {
    let n = mesh.count_vertices() as u32;
    let all: Vec<u32> = match mesh.try_indices().ok()? {
        Indices::U16(i) => i.iter().map(|&i| i.into()).collect(),
        Indices::U32(i) => i.clone(),
    };
    all.iter().all(|i| *i < n).then(|| all.as_chunks::<3>().0.to_vec())
}

/// `mesh` with its new parts; `None` when it has none.
fn grown(mesh: &Mesh, to_root: Affine3A, added: &Added) -> Option<Mesh> {
    if added.moved.is_empty() && added.gone.is_empty() && added.triangles.is_empty() {
        return None;
    }
    let (back, of_normals) = (to_root.inverse(), to_root.matrix3.transpose());
    let place = |p: V3| back.transform_point3(Vec3::from(p.array())).to_array();
    let Some(VertexAttributeValues::Float32x3(at)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) else { return None };
    let Some(VertexAttributeValues::Float32x3(normals)) = mesh.attribute(Mesh::ATTRIBUTE_NORMAL) else { return None };
    let Some(VertexAttributeValues::Float32x2(uv)) = mesh.attribute(Mesh::ATTRIBUTE_UV_0) else { return None };
    let n = at.len();
    let (mut at, mut normals, mut uv) = (at.clone(), normals.clone(), uv.clone());
    for (i, p) in &added.moved {
        *at.get_mut(*i as usize)? = place(*p);
    }
    at.extend(added.at.iter().map(|p| place(*p)));
    normals.extend(added.normals.iter().map(|n| (of_normals * Vec3A::from(n.array())).normalize_or(Vec3A::Z).to_array()));
    uv.extend(&added.uv);
    let mut colour = match mesh.attribute(Mesh::ATTRIBUTE_COLOR) {
        Some(VertexAttributeValues::Float32x4(c)) => c.clone(),
        _ => vec![[1.0; 4]; n],
    };
    colour.extend(&added.colour);
    let gone: std::collections::HashSet<u32> = added.gone.iter().copied().collect();
    let mut indices: Vec<u32> = (0..).zip(triangles(mesh)?).filter(|(i, _)| !gone.contains(i)).flat_map(|(_, t)| t).collect();
    indices.extend(added.triangles.iter().flatten().map(|i| i + n as u32));

    let mut out = Mesh::new(PrimitiveTopology::TriangleList, mesh.asset_usage);
    out.enable_raytracing = mesh.enable_raytracing;
    if let Some(VertexAttributeValues::Float32x4(t)) = mesh.attribute(Mesh::ATTRIBUTE_TANGENT) {
        let mut t = t.clone();
        t.extend(tangents(&at[n..], &normals[n..], &uv[n..], &added.triangles));
        out.insert_attribute(Mesh::ATTRIBUTE_TANGENT, t);
    }
    out.insert_attribute(Mesh::ATTRIBUTE_POSITION, at);
    out.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    out.insert_attribute(Mesh::ATTRIBUTE_UV_0, uv);
    out.insert_attribute(Mesh::ATTRIBUTE_COLOR, colour);
    out.insert_indices(Indices::U32(indices));
    Some(out)
}

/// Bevy's tangents (`crate::tangents`): along increasing u and at right angles to the normal, with
/// the sign that turns `sign * cross(normal, tangent)` towards decreasing v. The generator would
/// need half a second for a house; these are the plain mean over a vertex's triangles.
fn tangents(at: &[[f32; 3]], normals: &[[f32; 3]], uv: &[[f32; 2]], triangles: &[[u32; 3]]) -> Vec<[f32; 4]> {
    let mut sums = vec![(Vec3::ZERO, Vec3::ZERO); at.len()];
    for t in triangles {
        let [a, b, c] = t.map(|i| Vec3::from(at[i as usize]));
        let [p, q, r] = t.map(|i| Vec2::from(uv[i as usize]));
        let (e, f, d, g) = (b - a, c - a, q - p, r - p);
        let k = d.perp_dot(g);
        if k.abs() < 1e-12 {
            continue;
        }
        let area = e.cross(f).length();
        let (along_u, along_v) = ((e * g.y - f * d.y) / k, (f * d.x - e * g.x) / k);
        for i in t {
            let s = &mut sums[*i as usize];
            s.0 += along_u.normalize_or_zero() * area;
            s.1 += along_v.normalize_or_zero() * area;
        }
    }
    sums.iter()
        .zip(normals)
        .map(|((u, v), n)| {
            let n = Vec3::from(*n);
            let t = (*u - n * n.dot(*u)).try_normalize().unwrap_or_else(|| n.any_orthonormal_vector());
            t.extend(if n.cross(t).dot(*v) > 0.0 { -1.0 } else { 1.0 }).to_array()
        })
        .collect()
}

/// The brightness and the holes of a texture, small; `None` where they cannot be read, which
/// leaves the model without planks or bricks at its edges but not without edges.
fn picture(data: &GameData, raw: &str) -> Option<Arc<Picture>> {
    static HELD: Mutex<Vec<(String, Option<Arc<Picture>>)>> = Mutex::new(Vec::new());
    if raw.is_empty() {
        return None;
    }
    let path = crate::texture::resolved_path(raw, |p| data.vfs.exists(p));
    let held = || HELD.lock().unwrap_or_else(|e| e.into_inner());
    {
        let mut held = held();
        if let Some(i) = held.iter().position(|h| h.0 == path) {
            // The one asked for last stays longest.
            let hit = held.remove(i);
            held.push(hit.clone());
            return hit.1;
        }
    }
    let made = data.read(&path).and_then(|bytes| read_picture(&bytes)).map(Arc::new);
    let mut held = held();
    if held.iter().all(|h| h.0 != path) {
        if held.len() >= KEPT {
            held.remove(0);
        }
        held.push((path, made.clone()));
    }
    made
}

/// The largest level of a DDS file that is no longer than [`SIDE`]; of BC7, which is not decoded
/// here, one dot for each block of the largest level no longer than twice that.
fn read_picture(bytes: &[u8]) -> Option<Picture> {
    let bytes = fnv_dds::normalize_dds(bytes).ok()?;
    let dds = fnv_dds::Dds::parse(&bytes).ok()?;
    let levels = dds.levels.first()?;
    let most = if dds.format == fnv_dds::Format::Bc7 { SIDE * 2 } else { SIDE };
    let fits = |i: &usize| {
        let (w, h) = dds.header.level_dims(*i as u32);
        w.max(h) <= most
    };
    let level = (0..levels.len()).find(fits).unwrap_or(levels.len().checked_sub(1)?);
    let (w, h) = dds.header.level_dims(level as u32);
    // Without smaller levels a very large one would have to be read whole.
    if w.max(h) > 4 * most {
        return None;
    }
    let (width, height, dots) = if dds.format == fnv_dds::Format::Bc7 {
        bc7::means(levels[level], w as usize, h as usize)?
    } else {
        let rgba = fnv_dds::decode_blocks(dds.format, w, h, levels[level]).or_else(|| fnv_dds::to_rgba8(dds.format, levels[level]))?;
        (w as usize, h as usize, rgba.as_chunks::<4>().0.to_vec())
    };
    if dots.len() < width * height || dots.is_empty() {
        return None;
    }
    let light = dots.iter().map(|c| ((u32::from(c[0]) * 54 + u32::from(c[1]) * 183 + u32::from(c[2]) * 19) >> 8) as u8).collect();
    let holes = dots.iter().any(|c| c[3] < 255);
    Some(Picture { width, height, light, alpha: if holes { dots.iter().map(|c| c[3]).collect() } else { Vec::new() } })
}

/// What the edges cost, for the exit's summary.
struct Tally {
    models: AtomicU64,
    triangles: AtomicU64,
    micros: AtomicU64,
    longest: AtomicU64,
    /// Made on the main thread, inside a frame.
    main: AtomicU64,
    main_micros: AtomicU64,
}

static TALLY: Tally = Tally {
    models: AtomicU64::new(0),
    triangles: AtomicU64::new(0),
    micros: AtomicU64::new(0),
    longest: AtomicU64::new(0),
    main: AtomicU64::new(0),
    main_micros: AtomicU64::new(0),
};

impl Tally {
    fn add(&self, triangles: u64, took: std::time::Duration) {
        let micros = took.as_micros() as u64;
        self.models.fetch_add(1, Ordering::Relaxed);
        self.triangles.fetch_add(triangles, Ordering::Relaxed);
        self.micros.fetch_add(micros, Ordering::Relaxed);
        self.longest.fetch_max(micros, Ordering::Relaxed);
        if std::thread::current().name() == Some("main") {
            self.main.fetch_add(1, Ordering::Relaxed);
            self.main_micros.fetch_add(micros, Ordering::Relaxed);
        }
    }
}

/// The run's line for the log, `None` when nothing was made.
pub fn summary() -> Option<String> {
    let get = |a: &AtomicU64| a.load(Ordering::Relaxed);
    let ms = |a: &AtomicU64| get(a) as f64 / 1000.0;
    (get(&TALLY.models) > 0).then(|| {
        format!(
            "building edges: {} models looked at, {} new triangles in their near meshes; {:.0} ms in all, {:.1} at most for one; {} of them on the main thread, {:.0} ms",
            get(&TALLY.models), get(&TALLY.triangles), ms(&TALLY.micros), ms(&TALLY.longest), get(&TALLY.main), ms(&TALLY.main_micros)
        )
    })
}
