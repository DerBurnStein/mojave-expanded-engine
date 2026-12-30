//! Coarser versions of a model's meshes, and which of them to draw how far away (an NVForever
//! design feature, not a parity item; off unless `NVF_MESH_LEVELS` is set).
//!
//! **Why.** A model file holds one version of each shape, so every triangle of it is drawn
//! wherever it stands: the far half of the loaded cells costs as much as the near one, and a
//! mod's finer model costs its full count at any distance.
//!
//! **What.** When a model is prepared (`model.rs`, on the read pool's threads), each shape that
//! may have them ([`Rules::of`]) gets up to [`MOST_LEVELS`] coarser meshes, each with about half
//! the triangles of the one before. All are made from the full mesh, so their errors do not add
//! up, and each carries its error in the mesh's own units: how far its surface is from the full
//! one, more where normals, texture coordinates or vertex colours suffer too
//! (`meshoptimizer`'s measure). nvforever's `mesh_lod.rs` draws the coarsest whose error covers
//! no more than [`allowed`] pixels ([`MeshLevels::pick`]).
//!
//! The full mesh stays the shape's own: the prepared model, the cache's count of who uses it
//! and everything that asks where a mesh came from know only that one. The levels hang beside
//! it in a [`LevelTable`], by its asset id.
//!
//! Collision, picking and shots read the file's own Havok shapes and are not touched.

use crate::NifMaterial;
use bevy::asset::{AssetId, StrongHandle};
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock, Weak};

/// Levels made beside the full mesh at most.
const MOST_LEVELS: usize = 10;
/// No level has fewer triangles than this [design: a draw of its own costs more than it saves].
const FEWEST_TRIANGLES: usize = 32;
/// Meshes with fewer triangles than this get no levels.
const WORTH_TRYING: usize = 2 * FEWEST_TRIANGLES;
/// A level that keeps more than this part of the one before is not worth its memory.
const WORTH: f32 = 0.8;
/// A level is wrong by this part of the mesh's largest side at most.
const MOST_ERROR: f32 = 0.05;
/// What a wrong normal, texture coordinate and vertex colour count beside a wrong place
/// [design: with ten times these, models of a few hundred triangles keep nearly all of them].
const NORMAL_WEIGHT: f32 = 0.05;
const UV_WEIGHT: f32 = 0.05;
const COLOUR_WEIGHT: f32 = 0.025;
/// The part of its triangles a cut-out shape keeps [design: leaves, fences and grates are
/// cards; without their corners they lose what is cut out of them].
const CUT_OUT_KEEPS: f32 = 0.25;

/// A coarser level is taken only when its error is this part of what is allowed, a finer one
/// as soon as the error is over it, so that a shape at the limit does not go back and forth.
const COARSER_AT: f32 = 0.8;

/// The switch: the pixels a level may be wrong by. `NVF_MESH_LEVELS=1` for one pixel, or any
/// other number above 0; `None` (unset, 0 or anything else): only full meshes, none made.
pub fn allowed() -> Option<f32> {
    static AT: OnceLock<Option<f32>> = OnceLock::new();
    *AT.get_or_init(|| {
        let at = parse(std::env::var("NVF_MESH_LEVELS").ok().as_deref());
        if let Some(px) = at {
            info!("mesh levels: far shapes are drawn coarser, wrong by {px} pixel(s) at most (NVF_MESH_LEVELS)");
        }
        at
    })
}

fn parse(value: Option<&str>) -> Option<f32> {
    value?.trim().parse::<f32>().ok().filter(|px| px.is_finite() && *px > 0.0)
}

/// What the levels of a shape must keep to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rules {
    /// The least part of its triangles any level keeps.
    pub keeps: f32,
}

impl Rules {
    /// The rules for a shape, `None` when it gets no levels. `fixed`: its vertices are read or
    /// written elsewhere (skin, morph, segments of an LOD block). Neither get any: what is
    /// blended, refracts, lies on another surface or has a depth bias (it would part from the
    /// surface below it), and what is drawn again in a second form.
    pub(crate) fn of(material: &NifMaterial, fixed: bool) -> Option<Self> {
        let x = &material.extension;
        if fixed || x.decal || x.refract || x.first_person || x.solid_core.is_some() || material.base.depth_bias != 0.0 {
            return None;
        }
        match material.base.alpha_mode {
            AlphaMode::Opaque => Some(Self { keeps: 0.0 }),
            AlphaMode::Mask(_) => Some(Self { keeps: CUT_OUT_KEEPS }),
            _ => None,
        }
    }
}

/// The levels made of one mesh, not in the stores yet: finest first, each with its error.
pub struct Made {
    pub centre: Vec3,
    pub radius: f32,
    pub triangles: u32,
    pub coarser: Vec<(Mesh, f32)>,
}

/// The coarser versions of `mesh`; `None` when it has none worth drawing.
pub fn make(mesh: &Mesh, rules: Rules) -> Option<Made> {
    if mesh.primitive_topology() != PrimitiveTopology::TriangleList || mesh.skinned_mesh_bounds().is_some() {
        return None;
    }
    let indices: Vec<u32> = match mesh.try_indices().ok()? {
        Indices::U16(i) => i.iter().map(|&i| i.into()).collect(),
        Indices::U32(i) => i.clone(),
    };
    let triangles = indices.len() / 3;
    if triangles < WORTH_TRYING || indices.len() % 3 != 0 {
        return None;
    }
    let mut parts = Vec::new();
    for (attribute, values) in mesh.try_attributes().ok()? {
        parts.push((*attribute, values));
    }
    let find = |id| parts.iter().find(|(a, _)| a.id == id).map(|(_, v)| *v);
    let positions = find(Mesh::ATTRIBUTE_POSITION.id)?.as_float3()?;
    let n = positions.len();
    if indices.iter().any(|&i| i as usize >= n) || parts.iter().any(|(_, v)| v.len() != n) {
        return None;
    }
    let mut beside: Vec<(&[f32], usize, f32)> = Vec::new();
    if let Some(VertexAttributeValues::Float32x3(v)) = find(Mesh::ATTRIBUTE_NORMAL.id) {
        beside.push((v.as_flattened(), 3, NORMAL_WEIGHT));
    }
    if let Some(VertexAttributeValues::Float32x2(v)) = find(Mesh::ATTRIBUTE_UV_0.id) {
        beside.push((v.as_flattened(), 2, UV_WEIGHT));
    }
    if let Some(VertexAttributeValues::Float32x4(v)) = find(Mesh::ATTRIBUTE_COLOR.id) {
        beside.push((v.as_flattened(), 4, COLOUR_WEIGHT));
    }
    if !positions.as_flattened().iter().chain(beside.iter().flat_map(|(v, ..)| v.iter())).all(|v| v.is_finite()) {
        return None;
    }
    let (lo, hi) = positions.iter().map(|p| Vec3::from(*p)).fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), p| (lo.min(p), hi.max(p)));
    let centre = (lo + hi) * 0.5;
    let radius = positions.iter().map(|p| centre.distance_squared(Vec3::from(*p))).fold(0.0, f32::max).sqrt();
    if radius <= 0.0 {
        return None;
    }

    let mut coarser: Vec<(Mesh, f32)> = Vec::new();
    let (mut target, mut before, mut last_error) = (triangles, indices.len(), 0.0f32);
    for _ in 0..MOST_LEVELS {
        target /= 2;
        if target < FEWEST_TRIANGLES || (target as f32) < rules.keeps * triangles as f32 {
            break;
        }
        let Some((level, error)) = simplified(&indices, positions, &beside, target * 3) else { break };
        if level.is_empty() || level.len() as f32 > before as f32 * WORTH {
            break;
        }
        before = level.len();
        last_error = last_error.max(error);
        coarser.push((compact(mesh, &parts, &level, n), last_error));
    }
    (!coarser.is_empty()).then_some(Made { centre, radius, triangles: triangles as u32, coarser })
}

/// `indices` with about `target` of them left, in an order kind to the vertex cache, and the
/// error in the mesh's units. `beside`: normals, coordinates and colours, each with its numbers
/// a vertex and their weight.
#[cfg(not(target_os = "android"))]
fn simplified(indices: &[u32], positions: &[[f32; 3]], beside: &[(&[f32], usize, f32)], target: usize) -> Option<(Vec<u32>, f32)> {
    let n = positions.len();
    let bytes: Vec<u8> = positions.as_flattened().iter().flat_map(|v| v.to_ne_bytes()).collect();
    let vertices = meshopt::VertexDataAdapter::new(&bytes, 12, 0).ok()?;
    let mut relative = 0.0f32;
    let options = meshopt::SimplifyOptions::None;
    let level = if beside.is_empty() {
        meshopt::simplify(indices, &vertices, target, MOST_ERROR, options, Some(&mut relative))
    } else {
        let weights: Vec<f32> = beside.iter().flat_map(|&(_, numbers, w)| std::iter::repeat_n(w, numbers)).collect();
        let mut attributes = Vec::with_capacity(n * weights.len());
        for i in 0..n {
            for &(values, numbers, _) in beside {
                attributes.extend_from_slice(&values[i * numbers..(i + 1) * numbers]);
            }
        }
        let locks = vec![false; n];
        meshopt::simplify_with_attributes_and_locks(indices, &vertices, &attributes, &weights, weights.len() * 4, &locks, target, MOST_ERROR, options, Some(&mut relative))
    };
    let error = relative * meshopt::simplify_scale(&vertices);
    Some((meshopt::optimize_vertex_cache(&level, n), error))
}

/// The Android build has no C++ library to link the simplifier with: no levels there.
#[cfg(target_os = "android")]
fn simplified(_: &[u32], _: &[[f32; 3]], _: &[(&[f32], usize, f32)], _: usize) -> Option<(Vec<u32>, f32)> {
    None
}

/// A mesh like `mesh` with the triangles of `level` and only the vertices they use, in the
/// order of their use: the same attributes in the same formats, so the same pipeline draws it.
fn compact(mesh: &Mesh, parts: &[(bevy::mesh::MeshVertexAttribute, &VertexAttributeValues)], level: &[u32], vertices: usize) -> Mesh {
    let mut place = vec![u32::MAX; vertices];
    let mut used: Vec<u32> = Vec::new();
    let indices: Vec<u32> = level
        .iter()
        .map(|&i| {
            let p = &mut place[i as usize];
            if *p == u32::MAX {
                *p = used.len() as u32;
                used.push(i);
            }
            *p
        })
        .collect();
    let mut out = Mesh::new(PrimitiveTopology::TriangleList, mesh.asset_usage);
    out.enable_raytracing = mesh.enable_raytracing;
    for (attribute, values) in parts {
        out.insert_attribute(*attribute, gathered(values, &used));
    }
    // The same width of indices as the full mesh has: it is part of what a draw is batched by.
    out.insert_indices(match mesh.try_indices() {
        Ok(Indices::U16(_)) => Indices::U16(indices.into_iter().map(|i| i as u16).collect()),
        _ => Indices::U32(indices),
    });
    out
}

/// The values of the vertices `used`, in that order.
fn gathered(values: &VertexAttributeValues, used: &[u32]) -> VertexAttributeValues {
    macro_rules! each {
        ($($kind:ident)*) => {
            match values {
                $(VertexAttributeValues::$kind(v) => VertexAttributeValues::$kind(used.iter().map(|&i| v[i as usize]).collect()),)*
            }
        };
    }
    each!(Uint8 Uint8x2 Uint8x4 Sint8 Sint8x2 Sint8x4 Unorm8 Unorm8x2 Unorm8x4 Snorm8 Snorm8x2 Snorm8x4
        Uint16 Uint16x2 Uint16x4 Sint16 Sint16x2 Sint16x4 Unorm16 Unorm16x2 Unorm16x4 Snorm16 Snorm16x2 Snorm16x4
        Float16 Float16x2 Float16x4 Float32 Float32x2 Float32x3 Float32x4
        Uint32 Uint32x2 Uint32x3 Uint32x4 Sint32 Sint32x2 Sint32x3 Sint32x4
        Float64 Float64x2 Float64x3 Float64x4 Unorm10_10_10_2 Unorm8x4Bgra)
}

/// One coarser mesh.
#[derive(Clone, Debug)]
pub struct Coarser {
    pub mesh: Handle<Mesh>,
    /// How wrong it is, in the mesh's own units.
    pub error: f32,
    pub triangles: u32,
}

/// A finer mesh than the full one, for a shape seen from near (`edge_detail.rs`). The full mesh
/// stays the shape's own all the same.
#[derive(Clone, Debug)]
pub struct Near {
    pub mesh: Handle<Mesh>,
    /// How wrong the full mesh counts beside it, in the mesh's own units.
    pub error: f32,
    pub triangles: u32,
}

/// The levels of one mesh. Level 0 is the full mesh, level `i` is `coarser[i - 1]`; with a
/// finer mesh than the full one that is level 0, and all the others count on by one
/// ([`Self::full_level`]).
#[derive(Clone, Debug, Default)]
pub struct MeshLevels {
    pub near: Option<Near>,
    /// A ball around the full mesh, in its own space.
    pub centre: Vec3,
    pub radius: f32,
    /// The triangles of the full mesh.
    pub triangles: u32,
    pub coarser: Vec<Coarser>,
}

impl MeshLevels {
    /// `made` with its meshes put away by `store`.
    pub(crate) fn stored(made: Made, mut store: impl FnMut(Mesh) -> Handle<Mesh>) -> Self {
        let coarser = made
            .coarser
            .into_iter()
            .map(|(mesh, error)| {
                let triangles = mesh.indices().map_or(0, |i| i.len() as u32 / 3);
                Coarser { mesh: store(mesh), error, triangles }
            })
            .collect();
        Self { near: None, centre: made.centre, radius: made.radius, triangles: made.triangles, coarser }
    }

    /// The level that is the full mesh.
    pub fn full_level(&self) -> usize {
        usize::from(self.near.is_some())
    }

    fn coarser(&self, level: usize) -> Option<&Coarser> {
        level.checked_sub(self.full_level() + 1).and_then(|i| self.coarser.get(i))
    }

    /// The mesh of a level; `full`: the full mesh.
    pub fn mesh<'a>(&'a self, full: &'a Handle<Mesh>, level: usize) -> &'a Handle<Mesh> {
        match &self.near {
            Some(near) if level == 0 => &near.mesh,
            _ => self.coarser(level).map_or(full, |l| &l.mesh),
        }
    }

    /// The level to draw where an error of `allowed` (in the mesh's units) cannot be seen;
    /// `now`: the level drawn now, `None` for a shape not drawn before.
    pub fn pick(&self, allowed: f32, now: Option<usize>) -> usize {
        // The errors never fall from one level to the next.
        let coarsest = |allowed: f32| match &self.near {
            Some(near) if near.error > allowed => 0,
            _ => self.full_level() + self.coarser.iter().take_while(|l| l.error <= allowed).count(),
        };
        let most = coarsest(allowed);
        match now {
            Some(now) if now < most => coarsest(allowed * COARSER_AT).max(now),
            _ => most,
        }
    }

    pub fn triangles_of(&self, level: usize) -> u32 {
        match &self.near {
            Some(near) if level == 0 => near.triangles,
            _ => self.coarser(level).map_or(self.triangles, |l| l.triangles),
        }
    }

    /// The meshes that are drawn in place of the full one.
    fn others(&self) -> impl Iterator<Item = AssetId<Mesh>> + '_ {
        self.coarser.iter().map(|l| l.mesh.id()).chain(self.near.iter().map(|n| n.mesh.id()))
    }
}

/// The error, in the units of a mesh drawn `scale` times as large, that covers `pixels` at
/// `distance`; `pixels_a_radian`: of the view ([`pixels_a_radian`]).
pub fn unseen_error(pixels: f32, distance: f32, scale: f32, pixels_a_radian: f32) -> f32 {
    let per_unit = scale * pixels_a_radian;
    if per_unit.is_nan() || per_unit <= 0.0 {
        return 0.0;
    }
    pixels * distance.max(1.0) / per_unit
}

/// The pixels a radian covers in the middle of a view `height` pixels high with the vertical
/// field `fov` (radians).
pub fn pixels_a_radian(height: f32, fov: f32) -> f32 {
    height / (2.0 * (fov * 0.5).tan())
}

/// The levels of the meshes in the store, by the full mesh's id. An entry holds its coarser
/// meshes and not the full one: once that is gone, the next [`Self::sweep`] lets it go.
#[derive(Default)]
pub struct LevelTable {
    by_full: HashMap<AssetId<Mesh>, (Weak<StrongHandle>, Arc<MeshLevels>)>,
    full_of: HashMap<AssetId<Mesh>, AssetId<Mesh>>,
}

impl LevelTable {
    pub fn add(&mut self, full: &Handle<Mesh>, levels: Arc<MeshLevels>) {
        let Handle::Strong(strong) = full else { return };
        for id in levels.others() {
            self.full_of.insert(id, full.id());
        }
        self.by_full.insert(full.id(), (Arc::downgrade(strong), levels));
    }

    /// Hang a finer mesh beside `full`, with the coarser ones it may have; `plain`: the ball and
    /// the triangles of one that has none. A full mesh that variants of a model share keeps the
    /// first it got.
    pub fn add_near(&mut self, full: &Handle<Mesh>, near: Near, plain: MeshLevels) {
        let held = self.get(full.id()).map(|l| MeshLevels::clone(l));
        if held.as_ref().is_some_and(|l| l.near.is_some()) {
            return;
        }
        self.add(full, Arc::new(MeshLevels { near: Some(near), ..held.unwrap_or(plain) }));
    }

    pub fn is_empty(&self) -> bool {
        self.by_full.is_empty()
    }

    pub fn len(&self) -> usize {
        self.by_full.len()
    }

    pub fn get(&self, full: AssetId<Mesh>) -> Option<&Arc<MeshLevels>> {
        self.by_full.get(&full).map(|(_, l)| l)
    }

    /// The full mesh `drawn` is a level of, or `drawn` itself: for whatever asks what a shape
    /// is and not how it is drawn just now.
    pub fn full(&self, drawn: AssetId<Mesh>) -> AssetId<Mesh> {
        self.full_of.get(&drawn).copied().unwrap_or(drawn)
    }

    /// Forget the levels of meshes nothing holds any more.
    pub(crate) fn sweep(&mut self) {
        let full_of = &mut self.full_of;
        self.by_full.retain(|_, (full, levels)| {
            let held = full.strong_count() > 0;
            if !held {
                for id in levels.others() {
                    full_of.remove(&id);
                }
            }
            held
        });
    }
}

#[cfg(test)]
pub(crate) mod tests;
