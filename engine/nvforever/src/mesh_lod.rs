//! Shapes far away drawn from coarser meshes (an NVForever design feature, not a parity item;
//! off unless `NVF_MESH_LEVELS` is set): which of a mesh's levels
//! (`nvf_assets::mesh_levels`) each placed shape draws.
//!
//! - [`mark`] gives every new shape of a reference whose mesh has levels a [`MeshLod`]. That
//!   holds the full mesh, so whatever counts the users of a model's meshes counts this one
//!   whichever level it draws.
//! - [`choose`] draws the coarsest level whose error covers no more than the allowed pixels in
//!   any view into the world, a scope's lens and the extra cameras included (not the water's
//!   reflection, which has the eye's distances). A shape is looked at every [`TURNS`]th frame,
//!   all of them at once when a view jumps (a door, a fast travel, a scope raised).
//! - **New shapes** begin with the right level, so a cell that loads far away is never drawn in
//!   full. After that **finer levels come at once**, as many as it takes: a level too coarse
//!   can be seen. **Coarser ones can wait**: at most [`COARSER_A_FRAME`] a frame, those that
//!   save most first, and none for a shape newer than [`SETTLED`] frames, whose levels may
//!   still be on their way to the GPU.
//!
//! A mesh may also have a **finer** one for shapes seen from near (`MeshLevels::near`): that is
//! then the first level, and the full mesh the second.
//!
//! Equal shapes at one level are drawn from one mesh, so they share their draws as before.
//! Shadows are cast by the level that is drawn.

use crate::reflection::ReflectionCamera;
use crate::world::LateMeshes;
use bevy::mesh::mark_3d_meshes_as_changed_if_their_assets_changed;
use bevy::mesh::skinning::SkinnedMesh;
use bevy::prelude::*;
use nvf_assets::mesh_levels::{allowed, pixels_a_radian, unseen_error, MeshLevels};
use nvf_assets::ModelCache;
use nvf_play::RefVisual;
use std::sync::Arc;

/// Every shape is looked at once in this many frames.
const TURNS: u32 = 8;
/// Shapes given a coarser mesh in one frame at most [design: each has its draw set up again].
const COARSER_A_FRAME: usize = 64;
/// Frames before a new shape may get a coarser mesh than it began with: as long as the late
/// uploads are watched (`world::LATE_MESH_FRAMES`).
const SETTLED: u32 = 128;
/// A view that moved farther than this in a frame, game units, has jumped.
const JUMP: f32 = 700.0;
/// So has one that enlarges this much more than on the frame before.
const ZOOM_JUMP: f32 = 1.5;

pub struct MeshLodPlugin;

impl Plugin for MeshLodPlugin {
    fn build(&self, app: &mut App) {
        let Some(pixels) = allowed() else { return };
        app.insert_resource(Lod { pixels, ..default() })
            .add_systems(
                PostUpdate,
                (mark, choose)
                    .chain()
                    .after(bevy::transform::TransformSystems::Propagate)
                    .before(bevy::camera::visibility::VisibilitySystems::CalculateBounds)
                    .before(mark_3d_meshes_as_changed_if_their_assets_changed),
            )
            .add_systems(Last, report);
    }
}

/// A view into the world: where it is from, and the pixels a radian covers in it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct View {
    eye: Vec3,
    pixels_a_radian: f32,
}

#[derive(Resource, Default)]
struct Lod {
    /// The pixels a level may be wrong by.
    pixels: f32,
    frame: u32,
    views: Vec<View>,
    /// Shapes that changed their level after their first frame, for the exit summary.
    finer: u64,
    coarser: u64,
    /// Kept for its memory: what could be drawn coarser on this frame, with the triangles saved.
    waiting: Vec<(u32, Entity, usize)>,
}

/// A shape whose mesh has levels.
#[derive(Component)]
pub struct MeshLod {
    full: Handle<Mesh>,
    levels: Arc<MeshLevels>,
    /// The level drawn, the full mesh's to begin with (`MeshLevels::full_level`).
    now: usize,
    /// The frame it came on; `None` before its first level is chosen.
    since: Option<u32>,
}

impl MeshLod {
    fn mesh(&self, level: usize) -> &Handle<Mesh> {
        self.levels.mesh(&self.full, level)
    }

    /// The level to draw at `place`, seen in `views`.
    fn wanted(&self, place: &GlobalTransform, views: &[View], pixels: f32) -> usize {
        let at = place.affine();
        let centre = at.transform_point3(self.levels.centre);
        let m = at.matrix3;
        let scale = m.x_axis.length().max(m.y_axis.length()).max(m.z_axis.length());
        let radius = self.levels.radius * scale;
        let unseen = |v: &View| unseen_error(pixels, v.eye.distance(centre) - radius, scale, v.pixels_a_radian);
        // Without a view nothing is known: the full mesh.
        let Some(allowed) = views.iter().map(unseen).reduce(f32::min) else { return self.levels.full_level() };
        self.levels.pick(allowed, self.since.map(|_| self.now))
    }
}

/// New shapes with a mesh that has levels. Skinned ones never have: their vertices move.
type NewShape = (Added<Mesh3d>, With<RefVisual>, Without<SkinnedMesh>, Without<MeshLod>);

fn mark(mut commands: Commands, models: Res<ModelCache>, new: Query<(Entity, &Mesh3d), NewShape>) {
    if models.levels.is_empty() {
        return;
    }
    for (e, mesh) in &new {
        if let Some(levels) = models.levels.get(mesh.id()) {
            commands.entity(e).try_insert(MeshLod { full: mesh.0.clone(), levels: levels.clone(), now: levels.full_level(), since: None });
        }
    }
}

/// Whether a view of `now` jumped since the last frame's.
fn jumped(before: &[View], now: &[View]) -> bool {
    before.len() != now.len()
        || before.iter().zip(now).any(|(b, n)| b.eye.distance(n.eye) > JUMP || n.pixels_a_radian > b.pixels_a_radian * ZOOM_JUMP)
}

#[allow(clippy::type_complexity)]
fn choose(
    mut commands: Commands,
    lod: ResMut<Lod>,
    cameras: Query<(&Camera, &Projection, &GlobalTransform), (With<Camera3d>, Without<ReflectionCamera>)>,
    mut shapes: Query<(Entity, &GlobalTransform, &mut MeshLod, &mut Mesh3d)>,
    mut late: Option<ResMut<LateMeshes>>,
) {
    let lod = lod.into_inner();
    lod.frame = lod.frame.wrapping_add(1);
    let views: Vec<View> = cameras
        .iter()
        .filter(|(c, ..)| c.is_active)
        .filter_map(|(c, p, at)| match p {
            Projection::Perspective(p) => Some(View { eye: at.translation(), pixels_a_radian: pixels_a_radian(c.physical_viewport_size()?.y as f32, p.fov) }),
            _ => None,
        })
        .collect();
    let all = jumped(&lod.views, &views);
    lod.views = views;
    lod.waiting.clear();
    let turn = lod.frame % TURNS;
    for (e, place, mut shape, mut mesh) in &mut shapes {
        if !all && shape.since.is_some() && e.index_u32() % TURNS != turn {
            continue;
        }
        // Something else gave the shape another mesh: it is not ours to change any more.
        if mesh.id() != shape.mesh(shape.now).id() {
            commands.entity(e).try_remove::<MeshLod>();
            continue;
        }
        let wanted = shape.wanted(place, &lod.views, lod.pixels);
        let first = shape.since.is_none();
        if first {
            shape.since = Some(lod.frame);
        }
        if wanted == shape.now {
            continue;
        }
        if first || wanted < shape.now {
            let handle = shape.mesh(wanted).clone();
            mesh.0 = handle;
            shape.now = wanted;
            if !first {
                lod.finer += 1;
                if let Some(late) = &mut late {
                    late.replaced(e);
                }
            }
        } else if shape.since.is_some_and(|since| lod.frame.wrapping_sub(since) >= SETTLED) {
            let saved = shape.levels.triangles_of(shape.now).saturating_sub(shape.levels.triangles_of(wanted));
            lod.waiting.push((saved, e, wanted));
        }
    }
    lod.waiting.sort_unstable_by_key(|(saved, e, _)| (std::cmp::Reverse(*saved), *e));
    for &(_, e, wanted) in lod.waiting.iter().take(COARSER_A_FRAME) {
        let Ok((_, _, mut shape, mut mesh)) = shapes.get_mut(e) else { continue };
        let handle = shape.mesh(wanted).clone();
        mesh.0 = handle;
        shape.now = wanted;
        lod.coarser += 1;
        if let Some(late) = &mut late {
            late.replaced(e);
        }
    }
}

/// What the levels did, at the exit.
fn report(mut exit: MessageReader<AppExit>, lod: Res<Lod>, models: Res<ModelCache>, shapes: Query<&MeshLod>) {
    if exit.read().last().is_none() {
        return;
    }
    let (mut n, mut fine, mut coarse, mut full, mut drawn) = (0u64, 0u64, 0u64, 0u64, 0u64);
    for s in &shapes {
        n += 1;
        fine += u64::from(s.now < s.levels.full_level());
        coarse += u64::from(s.now > s.levels.full_level());
        full += u64::from(s.levels.triangles);
        drawn += u64::from(s.levels.triangles_of(s.now));
    }
    info!(
        "mesh levels: {} meshes with levels in the cache; {n} placed shapes have them, {coarse} drawn coarser and {fine} finer now: {drawn} triangles in place of {full}; {} changes to finer, {} to coarser",
        models.levels.len(), lod.finer, lod.coarser
    );
    if let Some(edges) = nvf_assets::edge_detail::summary() {
        info!("{edges}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::camera::{ComputedCameraValues, RenderTargetInfo};
    use bevy::ecs::system::RunSystemOnce;
    use nvf_assets::mesh_levels::{Coarser, Near};

    /// A world with one mesh whose three levels are wrong by 1, 2 and 4 units, and a view from
    /// the origin in which a radian is 1000 pixels: 1 pixel is 1 unit at a distance of 1000.
    struct Scene {
        world: World,
        full: Handle<Mesh>,
        camera: Entity,
    }

    impl Scene {
        fn new() -> Self {
            let mut world = World::new();
            let mut meshes = Assets::<Mesh>::default();
            let mut add = || meshes.add(Mesh::from(Cuboid::default()));
            let full = add();
            let coarser = [(1.0, 500), (2.0, 250), (4.0, 125)].map(|(error, triangles)| Coarser { mesh: add(), error, triangles }).to_vec();
            let mut models = ModelCache::default();
            models.levels.add(&full, Arc::new(MeshLevels { near: None, centre: Vec3::ZERO, radius: 10.0, triangles: 1000, coarser }));
            world.insert_resource(meshes);
            world.insert_resource(models);
            world.insert_resource(Lod { pixels: 1.0, ..default() });
            let camera = world.spawn((camera(), projection(1.0), GlobalTransform::IDENTITY, Camera3d::default())).id();
            Self { world, full, camera }
        }

        fn shape(&mut self, distance: f32) -> Entity {
            self.world.spawn((Mesh3d(self.full.clone()), RefVisual(1), GlobalTransform::from_xyz(distance, 0.0, 0.0))).id()
        }

        fn frames(&mut self, n: u32) {
            for _ in 0..n {
                self.world.run_system_once(mark).unwrap();
                self.world.run_system_once(choose).unwrap();
            }
        }

        /// The level a shape draws, by its mesh.
        fn level(&self, e: Entity) -> usize {
            let id = self.world.get::<Mesh3d>(e).unwrap().id();
            let levels = self.world.resource::<ModelCache>().levels.get(self.full.id()).unwrap().clone();
            if id == self.full.id() { 0 } else { 1 + levels.coarser.iter().position(|l| l.mesh.id() == id).unwrap() }
        }

        fn put(&mut self, e: Entity, distance: f32) {
            *self.world.get_mut::<GlobalTransform>(e).unwrap() = GlobalTransform::from_xyz(distance, 0.0, 0.0);
        }
    }

    fn camera() -> Camera {
        let info = RenderTargetInfo { physical_size: UVec2::new(1000, 1000), scale_factor: 1.0 };
        Camera { computed: ComputedCameraValues { target_info: Some(info), ..default() }, ..default() }
    }

    /// The field in which a view 1000 pixels high has 1000 * `zoom` pixels a radian.
    fn projection(zoom: f32) -> Projection {
        Projection::Perspective(PerspectiveProjection { fov: 2.0 * (0.5 / zoom).atan(), ..default() })
    }

    #[test]
    fn a_new_shape_begins_with_the_level_of_its_distance() {
        let mut s = Scene::new();
        let shapes = [20.0, 900.0, 1100.0, 2100.0, 9000.0].map(|d| s.shape(d));
        s.frames(1);
        assert_eq!(shapes.map(|e| s.level(e)), [0, 0, 1, 2, 3]);
    }

    #[test]
    fn a_shape_come_near_is_whole_within_its_turn_and_one_gone_far_waits() {
        let mut s = Scene::new();
        let (near, far) = (s.shape(9000.0), s.shape(20.0));
        s.frames(1);
        s.put(near, 20.0);
        s.put(far, 9000.0);
        s.frames(TURNS);
        assert_eq!((s.level(near), s.level(far)), (0, 0));
        s.frames(SETTLED);
        assert_eq!((s.level(near), s.level(far)), (0, 3));
        let lod = s.world.resource::<Lod>();
        assert_eq!((lod.finer, lod.coarser), (1, 1));
    }

    #[test]
    fn a_view_that_jumps_finds_everything_right_on_that_frame() {
        let mut s = Scene::new();
        let shapes: Vec<Entity> = (0..20).map(|_| s.shape(9000.0)).collect();
        s.frames(1);
        assert!(shapes.iter().all(|&e| s.level(e) == 3));
        *s.world.get_mut::<GlobalTransform>(s.camera).unwrap() = GlobalTransform::from_xyz(8900.0, 0.0, 0.0);
        s.frames(1);
        assert!(shapes.iter().all(|&e| s.level(e) == 0));
    }

    /// A scope's lens beside the eye enlarges what the eye sees small.
    #[test]
    fn the_most_demanding_view_decides() {
        let mut s = Scene::new();
        let shape = s.shape(3000.0);
        s.frames(1);
        assert_eq!(s.level(shape), 2);
        let lens = s.world.spawn((camera(), projection(8.0), GlobalTransform::IDENTITY, Camera3d::default())).id();
        s.frames(1);
        assert_eq!(s.level(shape), 0);
        s.world.get_mut::<Camera>(lens).unwrap().is_active = false;
        s.frames(SETTLED + TURNS);
        assert_eq!(s.level(shape), 2);
    }

    #[test]
    fn coarser_meshes_come_a_few_at_a_time() {
        let mut s = Scene::new();
        let shapes: Vec<Entity> = (0..3 * COARSER_A_FRAME).map(|_| s.shape(20.0)).collect();
        s.frames(SETTLED + 1);
        *s.world.get_mut::<GlobalTransform>(s.camera).unwrap() = GlobalTransform::from_xyz(0.0, 9000.0, 0.0);
        s.frames(1);
        assert_eq!(shapes.iter().filter(|&&e| s.level(e) == 3).count(), COARSER_A_FRAME);
        s.frames(4 * TURNS);
        assert!(shapes.iter().all(|&e| s.level(e) == 3));
    }

    /// Another system's mesh is left alone, and the full one is held all the while.
    #[test]
    fn a_shape_given_another_mesh_is_let_go() {
        let mut s = Scene::new();
        let shape = s.shape(9000.0);
        s.frames(1);
        assert_eq!(s.world.get::<MeshLod>(shape).unwrap().full, s.full);
        let other = s.world.resource_mut::<Assets<Mesh>>().add(Mesh::from(Cuboid::default()));
        s.world.get_mut::<Mesh3d>(shape).unwrap().0 = other.clone();
        s.frames(TURNS);
        assert!(s.world.get::<MeshLod>(shape).is_none());
        assert_eq!(s.world.get::<Mesh3d>(shape).unwrap().0, other);
    }

    /// A finer mesh than the full one (`MeshLevels::near`) is drawn from near only, and the shape
    /// holds its own all the while.
    #[test]
    fn a_finer_mesh_is_drawn_from_near() {
        let mut s = Scene::new();
        let mesh = s.world.resource_mut::<Assets<Mesh>>().add(Mesh::from(Cuboid::default()));
        let near = Near { mesh: mesh.clone(), error: 0.5, triangles: 4000 };
        let full = s.full.clone();
        s.world.resource_mut::<ModelCache>().levels.add_near(&full, near, MeshLevels::default());
        let (close, middle, far) = (s.shape(300.0), s.shape(700.0), s.shape(1100.0));
        s.frames(1);
        let drawn = |s: &Scene, e| s.world.get::<Mesh3d>(e).unwrap().0.clone();
        assert_eq!((drawn(&s, close), drawn(&s, middle)), (mesh.clone(), full.clone()));
        assert_eq!(s.level(far), 1);
        assert_eq!(s.world.get::<MeshLod>(close).unwrap().full, full);
        s.put(middle, 200.0);
        s.frames(TURNS);
        assert_eq!(drawn(&s, middle), mesh);
        s.put(middle, 900.0);
        s.frames(SETTLED + TURNS);
        assert_eq!(drawn(&s, middle), full);
        s.world.despawn(s.camera);
        s.frames(SETTLED + TURNS);
        assert_eq!(drawn(&s, close), full);
    }

    #[test]
    fn without_a_view_everything_is_whole() {
        let mut s = Scene::new();
        s.world.despawn(s.camera);
        let shape = s.shape(9000.0);
        s.frames(1);
        assert_eq!(s.level(shape), 0);
    }
}
