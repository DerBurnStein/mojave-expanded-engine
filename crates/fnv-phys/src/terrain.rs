//! Terrain collision: one triangle mesh per exterior cell from its landscape surface
//! (`fnv_world::land_surface`, docs/spec-notes/world.md §3): the LAND grid as stored, or
//! smoothed (#2149), the same surface the renderer draws.
//!
//! Vertices sit on the surface's grid (the 33 × 33 LAND grid, 128 units apart, or its
//! smoothed subdivision), relative to the cell's south-west corner (the collider is
//! translated there). Each grid square is split along its south-west → north-east
//! diagonal, the split the renderer uses (engine terrain, a [hypothesis] about the
//! original there too); [`height_at`] and `Surface::height_at` state the same surface
//! analytically and the tests check that the two agree. A triangle mesh rather than
//! rapier's heightfield: rapier 0.36's heightfield misses vertical rays that run exactly
//! along some grid lines [observed, physics.md §3], and ground probes at whole-grid
//! positions are common.

use fnv_world::land::{SIDE, SPACING};
use fnv_world::land_surface::{grid_height_at, grid_triangles, Surface};
use fnv_world::CELL_SIZE;
use rapier3d::geometry::{ColliderBuilder, ColliderHandle, Ray, RayIntersection, SharedShape, TriMeshFlags};
use rapier3d::math::{Pose, Rotation, Vector};
use rapier3d::parry::partitioning::BvhNode;
use rapier3d::parry::shape::{HeightField, HeightFieldCellStatus, HeightFieldFlags, Shape, TypedCompositeShape};
use rapier3d::parry::utils::Array2;
use rapier3d::pipeline::QueryPipeline;

/// Triangles of the LAND grid as stored, counter-clockwise seen from above (+z).
pub fn triangles() -> Vec<[u32; 3]> {
    grid_triangles(SIDE)
}

/// The terrain collider of the exterior cell at `grid`, placed in world space, on the LAND
/// grid as stored. `heights` is `fnv_world::Land::heights`: `SIDE * SIDE` world-unit
/// heights, row-major, rows south → north, columns west → east, from the cell's south-west
/// corner. Lengths are multiplied by `k` (rapier's internal unit per game unit, `PhysWorld`).
pub fn collider(grid: (i32, i32), heights: &[f32], k: f32) -> ColliderBuilder {
    assert_eq!(heights.len(), SIDE * SIDE, "LAND heights are {SIDE} x {SIDE}");
    collider_surface(grid, &Surface::stored(heights), k)
}

/// The terrain collider of the exterior cell at `grid` on `surface` (stored or smoothed),
/// placed in world space; lengths multiplied by `k` as in [`collider`].
pub fn collider_surface(grid: (i32, i32), surface: &Surface, k: f32) -> ColliderBuilder {
    let vertices = (0..surface.heights().len())
        .map(|i| {
            let [x, y, z] = surface.vertex(i);
            Vector::new(x, y, z) * k
        })
        .collect();
    let origin = Vector::new(grid.0 as f32 * CELL_SIZE, grid.1 as f32 * CELL_SIZE, 0.0) * k;
    ColliderBuilder::trimesh_with_flags(vertices, surface.triangles(), TriMeshFlags::FIX_INTERNAL_EDGES)
        .expect("the landscape grid is a valid mesh")
        .translation(origin)
}

/// `NVF_PHYS_TERRAIN_FIELD=1` (a test aid for comparing, read once): terrain is held as a
/// height field ([`height_field_surface`]) in place of a triangle mesh.
pub fn height_field_wanted() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("NVF_PHYS_TERRAIN_FIELD").is_ok_and(|v| v == "1"))
}

/// The same surface as [`collider_surface`] as a height field: the same triangles, without
/// the mesh's search tree, triangle numbers and edge normals, which take nearly all of the
/// mesh's build time and memory [design, physics.md §3]. Off unless [`height_field_wanted`];
/// its rays go through [`cast_ray_on`].
///
/// parry's height field stands on its local x-z plane with y up; its rows run along z and
/// its columns along x. Turned by a third about (1, 1, 1) its x, y, z are the world's y, z,
/// x, so rows run along world x and columns along world y, and parry's zig-zag split is the
/// south-west to north-east diagonal of the other surfaces here.
pub fn height_field_surface(grid: (i32, i32), surface: &Surface, k: f32) -> ColliderBuilder {
    let side = surface.side();
    // parry stores columns one after the other: world x runs fastest, as in the surface.
    let heights = Array2::new(side, side, surface.heights().iter().map(|h| h * k).collect());
    let size = CELL_SIZE * k;
    let mut field = HeightField::with_flags(heights, Vector::new(size, 1.0, size), HeightFieldFlags::FIX_INTERNAL_EDGES);
    field.cells_statuses_mut().data_mut().fill(HeightFieldCellStatus::ZIGZAG_SUBDIVISION);
    let middle = Vector::new((grid.0 as f32 + 0.5) * CELL_SIZE, (grid.1 as f32 + 0.5) * CELL_SIZE, 0.0) * k;
    ColliderBuilder::new(SharedShape::new(field)).position(Pose::from_parts(middle, Rotation::from_xyzw(0.5, 0.5, 0.5, 0.5)))
}

/// How far beside a ray [`cast_ray_on`] looks, metres [design]: over ten rounding steps of
/// a point of a cell's shape (4 µm), and less than a thousandth of a smoothed grid square.
const BESIDE: f32 = 1e-4;

/// The nearest hit of `ray` on `part`, as parry casts it; on a height field also of the ray
/// a hair beside it.
///
/// parry's height field looks for the square a ray is over by rounding and tests that
/// square's two triangles only, so a ray exactly on a grid line can miss both squares, or
/// pass between them and hit ground behind [observed: example `terrain_cost rays`; parry3d
/// 0.31.1 `query/ray/ray_heightfield.rs`]. The second ray is moved in the shape's own
/// coordinates: in the world's, far from the origin, a hair is less than a rounding step.
pub fn cast_ray_on(part: &dyn Shape, pose: &Pose, ray: &Ray, max: f32) -> Option<RayIntersection> {
    let hit = part.cast_ray_and_get_normal(pose, ray, max, true);
    if part.as_heightfield().is_none() {
        return hit;
    }
    let local = ray.inverse_transform_by(pose);
    // On no line of the grid and on no diagonal; to the other side at the field's own edge.
    let beside = [1.0, -1.0].into_iter().find_map(|side| {
        let origin = local.origin + Vector::new(side * BESIDE, 0.0, side * 0.37 * BESIDE);
        part.cast_local_ray_and_get_normal(&Ray::new(origin, local.dir), max, true)
    });
    match (hit, beside.map(|h| h.transform_by(pose))) {
        // The ray itself is as good as the one beside it: keep it.
        (Some(h), Some(b)) if b.time_of_impact < h.time_of_impact - 10.0 * BESIDE => Some(b),
        (Some(h), _) => Some(h),
        (None, b) => b,
    }
}

/// [`QueryPipeline::cast_ray_and_get_normal`] for a solid ray, with [`cast_ray_on`] for the
/// colliders.
pub(crate) fn cast_ray_in(q: &QueryPipeline, ray: &Ray, max: f32) -> Option<(ColliderHandle, RayIntersection)> {
    let (id, hit) = q.bvh.find_best(
        max,
        |node: &BvhNode, best| node.cast_ray(ray, best),
        |id, best| q.map_typed_part_at(id, |pose, part, _| cast_ray_on(part, pose.expect("a collider has a pose"), ray, best))?,
    )?;
    Some((q.colliders.get_unknown_gen(id)?.1, hit))
}

/// Terrain height at (`x`, `y`) relative to the cell's south-west corner, on the surface
/// [`collider`] builds (`None` outside the cell). Independent of rapier, for checks.
pub fn height_at(heights: &[f32], x: f32, y: f32) -> Option<f32> {
    grid_height_at(heights, SIDE, SPACING, x, y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rapier3d::geometry::Ray;
    use rapier3d::prelude::*;

    /// A bumpy, asymmetric surface so that axis swaps, flips and the diagonal all show.
    pub fn bumpy() -> Vec<f32> {
        (0..SIDE * SIDE)
            .map(|k| {
                let (r, c) = ((k / SIDE) as f32, (k % SIDE) as f32);
                3.0 * r + 0.5 * c + 40.0 * ((r * 0.7).sin() * (c * 1.3).cos()) + if (r as usize + c as usize).is_multiple_of(3) { 25.0 } else { 0.0 }
            })
            .collect()
    }

    #[test]
    fn analytic_corners_and_diagonal() {
        let h = bumpy();
        assert_eq!(height_at(&h, 0.0, 0.0), Some(h[0]));
        assert_eq!(height_at(&h, CELL_SIZE, 0.0), Some(h[SIDE - 1]));
        assert_eq!(height_at(&h, 0.0, CELL_SIZE), Some(h[(SIDE - 1) * SIDE]));
        assert_eq!(height_at(&h, CELL_SIZE, CELL_SIZE), Some(h[SIDE * SIDE - 1]));
        // Midpoint of a square lies on the SW–NE diagonal: the mean of SW and NE.
        let mid = height_at(&h, SPACING * 0.5, SPACING * 0.5).unwrap();
        assert!((mid - (h[0] + h[SIDE + 1]) / 2.0).abs() < 1e-4);
        assert_eq!(height_at(&h, -1.0, 5.0), None);
    }

    #[test]
    fn heightfield_matches_analytic_surface() {
        let h = bumpy();
        let grid = (-3, 2);
        let mut world = PhysicsWorld::default();
        world.insert_collider(collider(grid, &h, 1.0), None);
        world.detect_collisions(&(), &());
        let (x0, y0) = (grid.0 as f32 * CELL_SIZE, grid.1 as f32 * CELL_SIZE);
        let mut n = 0;
        // Points inside squares (both triangles) and on vertex columns; the outer border
        // belongs to the neighbouring cell as much as to this one.
        for k in 0..400 {
            let x = 1.0 + (k as f32 * 97.31) % (CELL_SIZE - 2.0);
            let y = 1.0 + (k as f32 * 61.17 + 13.0) % (CELL_SIZE - 2.0);
            for (x, y) in [(x, y), ((k % 31 + 1) as f32 * SPACING, y)] {
                let want = height_at(&h, x, y).unwrap();
                let ray = Ray::new(Vector::new(x0 + x, y0 + y, 10_000.0), Vector::new(0.0, 0.0, -1.0));
                let (_, toi) = world.cast_ray(&ray, 20_000.0, true, QueryFilter::default()).unwrap_or_else(|| panic!("ray misses terrain at ({x}, {y})"));
                let got = 10_000.0 - toi;
                assert!((got - want).abs() < 0.05, "at ({x}, {y}): physics {got}, analytic {want}");
                n += 1;
            }
        }
        assert_eq!(n, 800);
    }

    /// The height field finds the ground on its own grid lines and corners, lengths in
    /// metres, near the origin and far out, straight down and aslant.
    #[test]
    fn the_height_field_loses_no_ray_on_its_grid_lines() {
        let k = 1.0 / 70.0;
        let h = bumpy();
        let s = Surface::stored(&h);
        for grid in [(0, 0), (3, -2), (149, 179), (-300, 359)] {
            let c = height_field_surface(grid, &s, k).build();
            let (x0, y0) = (grid.0 as f32 * CELL_SIZE, grid.1 as f32 * CELL_SIZE);
            let (mut lost, mut plain) = (0, 0);
            for i in 0..31 * 31 * 4 {
                let (x, y) = ((i / 4 % 31 + 1) as f32 * SPACING, (i / 124 + 1) as f32 * SPACING);
                let part = 13.0 + (i % 101) as f32;
                let (x, y) = [(x, y), (x + part, y), (x, y + part), (x + part, y + part)][i % 4];
                if x >= CELL_SIZE || y >= CELL_SIZE {
                    continue;
                }
                let want = s.height_at(x, y).unwrap();
                let ray = Ray::new(Vector::new(x0 + x, y0 + y, want + 500.0) * k, Vector::new(0.0, 0.0, -1.0));
                plain += usize::from(c.shape().cast_ray_and_get_normal(c.position(), &ray, 1_000.0 * k, true).is_none());
                match cast_ray_on(c.shape(), c.position(), &ray, 1_000.0 * k) {
                    // A position this far out is 0.125 units from the one meant; the
                    // surface rises by up to one unit a unit.
                    Some(hit) => assert!((want + 500.0 - hit.time_of_impact / k - want).abs() < 0.3, "{grid:?} ({x}, {y})"),
                    None => lost += 1,
                }
            }
            assert_eq!(lost, 0, "{grid:?}: rays without ground; parry alone loses {plain}");
        }
    }

    /// The smoothed surface collides where it is drawn: rays down hit its own heights,
    /// for each mode and subdivision, at arbitrary points and along the fine grid lines.
    #[test]
    fn smoothed_collider_matches_the_surface() {
        use fnv_world::land_surface::{SmoothMode, SmoothParams};
        let h = bumpy();
        let mut block: fnv_world::land_surface::Block = [[None; 3]; 3];
        block[1][1] = Some(&h);
        for mode in [SmoothMode::Interpolate, SmoothMode::Fit, SmoothMode::DETAIL] {
            for (subdiv, max_deviation) in [(2, 8.0), (4, 16.0)] {
                let p = SmoothParams { mode, subdiv, max_deviation };
                let s = Surface::smoothed(&block, p).unwrap();
                let grid = (4, -1);
                let mut world = PhysicsWorld::default();
                world.insert_collider(collider_surface(grid, &s, 1.0), None);
                world.detect_collisions(&(), &());
                let (x0, y0) = (grid.0 as f32 * CELL_SIZE, grid.1 as f32 * CELL_SIZE);
                let inner = s.side() - 2;
                for k in 0..400 {
                    let x = 1.0 + (k as f32 * 97.31) % (CELL_SIZE - 2.0);
                    let y = 1.0 + (k as f32 * 61.17 + 13.0) % (CELL_SIZE - 2.0);
                    // Arbitrary, on a fine grid line, on a stored vertex's column.
                    for (x, y) in [(x, y), ((k % inner + 1) as f32 * s.spacing(), y), ((k % 31 + 1) as f32 * SPACING, y)] {
                        let want = s.height_at(x, y).unwrap();
                        let ray = Ray::new(Vector::new(x0 + x, y0 + y, 10_000.0), Vector::new(0.0, 0.0, -1.0));
                        let (_, toi) = world.cast_ray(&ray, 20_000.0, true, QueryFilter::default()).unwrap_or_else(|| panic!("{p:?}: ray misses terrain at ({x}, {y})"));
                        let got = 10_000.0 - toi;
                        assert!((got - want).abs() < 0.05, "{p:?} at ({x}, {y}): physics {got}, surface {want}");
                    }
                }
            }
        }
    }

    /// Off: the stored surface gives the collider it always did.
    #[test]
    fn stored_surface_is_the_land_grid() {
        let h = bumpy();
        let s = Surface::stored(&h);
        assert_eq!(s.triangles(), triangles());
        for (i, &z) in h.iter().enumerate() {
            assert_eq!(s.vertex(i), [(i % SIDE) as f32 * SPACING, (i / SIDE) as f32 * SPACING, z]);
        }
    }
}
