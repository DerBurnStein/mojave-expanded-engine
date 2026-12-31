//! Hair farther away drawn from a coarser model of its own (an NVForever design feature, not a
//! parity item; off unless `NVF_FAR_HAIR` is set).
//!
//! **Why.** Hair made of strips has many times the triangles of the game's own, and hair is
//! drawn twice, a solid core and a soft layer. The coarser meshes of `mesh_lod.rs` pass it by:
//! hair is bent to each person's face (`facegen.rs` `morph`), so its mesh belongs to one person
//! and has no levels.
//!
//! **What.** A mod may lay a coarser model beside a hair model: `x_far.nif` beside `x.nif`,
//! with rigid shapes of the same names (`NoHat`, `Hat`) at the same places, texture coordinates
//! for the same pictures, and face shape files of its own (`x_farnohat.egm`, `x_farhat.egm`).
//! From [`REACH`] on a person's hair draws its meshes with the materials it has, core and layer
//! alike. Hair without such a file is drawn as before, at every distance.
//!
//! The distance is the main view's and grows with the zoom, as in `nvf_assets::far_detail`,
//! which leaves out the soft layer farther away still; the two do not need each other. Shadows
//! are cast by the mesh that is drawn.

use crate::actors::ActorWorld;
use crate::mesh_lod::MeshLod;
use bevy::mesh::mark_3d_meshes_as_changed_if_their_assets_changed;
use bevy::prelude::*;
use fnv_actor::resolve::Appearance;
use nvf_assets::actor::{ActorCtx, PartShape, PartUse, SpawnedActor};
use nvf_assets::far_detail::{is_far, parse_reach, view_zoom};
use std::sync::OnceLock;

/// Where the coarser hair begins, game units from the camera (5 m at 70 units a metre)
/// [design: past the distance of a conversation; a strand is narrower than a pixel there].
pub const REACH: f32 = 350.0;

/// The switch: `NVF_FAR_HAIR=1` for [`REACH`], or a distance in game units; `None` (unset, 0 or
/// anything else): hair is one model at every distance, and no other is looked for.
pub fn reach() -> Option<f32> {
    static AT: OnceLock<Option<f32>> = OnceLock::new();
    *AT.get_or_init(|| {
        let at = parse_reach(std::env::var("NVF_FAR_HAIR").ok().as_deref(), REACH);
        if let Some(d) = at {
            info!("far hair: hair with a coarser model beside it draws that from {d:.0} units on (NVF_FAR_HAIR)");
        }
        at
    })
}

pub struct FarHairPlugin;

impl Plugin for FarHairPlugin {
    fn build(&self, app: &mut App) {
        if let Some(reach) = reach() {
            // Where `mesh_lod` changes meshes, for the same reasons.
            app.insert_resource(Reach(reach)).add_systems(
                PostUpdate,
                swap::<With<crate::fly::WorldCamera>>
                    .after(bevy::transform::TransformSystems::Propagate)
                    .before(bevy::camera::visibility::VisibilitySystems::CalculateBounds)
                    .before(mark_3d_meshes_as_changed_if_their_assets_changed),
            );
        }
    }
}

#[derive(Resource)]
struct Reach(f32);

/// A shape of somebody's hair that has a coarser mesh. It holds both, whichever is drawn.
#[derive(Component, Clone, Debug)]
pub struct FarHair {
    near: Handle<Mesh>,
    far: Handle<Mesh>,
}

/// The coarser model's file for a hair model.
fn far_model(model: &str) -> Option<String> {
    let at = model.len().checked_sub(4).filter(|&at| model.is_char_boundary(at))?;
    let (stem, end) = model.split_at(at);
    end.eq_ignore_ascii_case(".nif").then(|| format!("{stem}_far{end}"))
}

/// Whether `far` can stand in for `near`: the same name, both rigid and at the same place.
fn stands_in(near: &PartShape, far: &PartShape) -> bool {
    let named = near.name.as_deref().zip(far.name.as_deref()).is_some_and(|(a, b)| a.eq_ignore_ascii_case(b));
    named && near.skin.is_none() && far.skin.is_none() && !near.cap && !far.cap && near.transform.abs_diff_eq(far.transform, 1e-3)
}

/// Give the hair just spawned for `uses` its coarser meshes, bent to the same face.
pub fn mark(commands: &mut Commands, world: &ActorWorld, ctx: &mut ActorCtx, a: &Appearance, part_index: &[usize], uses: &[PartUse], spawned: &SpawnedActor) {
    if reach().is_none() {
        return;
    }
    for (u, (used, &pi)) in uses.iter().zip(part_index).enumerate() {
        let p = &a.parts[pi];
        if p.role != "hair" {
            continue;
        }
        let Some(model) = far_model(&p.model).filter(|m| ctx.models.data.vfs.exists(m)) else { continue };
        let Some(part) = ctx.part(&model).filter(|part| part.root.abs_diff_eq(used.part.root, 1e-3)) else { continue };
        let shape = a.shape_facegen(world.race_facegen).filter(|_| world.facegen_enabled);
        let bent = shape.map(|shape| world.facegen.lock().expect("facegen cache").morph(ctx, &part, &model, &shape, false));
        for (k, &e) in spawned.drawn.iter().enumerate().filter(|(k, _)| spawned.part_of[*k] == u) {
            let i = spawned.shape_of[k];
            let Some(s) = used.part.shapes.get(i) else { continue };
            let Some(j) = part.shapes.iter().position(|f| stands_in(s, f)) else { continue };
            // Bent on one side only, the two would not be the same hair.
            let bent_far = bent.as_ref().and_then(|b| b[j].as_ref()).map(|(mesh, _)| mesh.clone());
            let bent_near = used.meshes.get(i).cloned().flatten();
            if bent_far.is_some() != bent_near.is_some() {
                continue;
            }
            let near = bent_near.unwrap_or_else(|| s.mesh.clone());
            let far = bent_far.unwrap_or_else(|| part.shapes[j].mesh.clone());
            commands.entity(e).insert(FarHair { near, far });
        }
    }
}

/// Give each marked shape the mesh for its distance from the nearest camera `C`. One that
/// something else has given a third mesh (a lost limb) is left alone, and so is one that
/// `mesh_lod` looks after.
fn swap<C: bevy::ecs::query::QueryFilter>(
    reach: Res<Reach>,
    eyes: Query<&GlobalTransform, C>,
    cameras: Query<(&Camera, &Projection), With<Camera3d>>,
    mut shapes: Query<(&GlobalTransform, &FarHair, &mut Mesh3d), Without<MeshLod>>,
) {
    let reach = reach.0 * view_zoom(cameras.iter());
    for (at, hair, mut drawn) in &mut shapes {
        let Some(distance) = eyes.iter().map(|e| e.translation().distance(at.translation())).reduce(f32::min) else { return };
        let before = drawn.0 == hair.far;
        let far = is_far(before, distance, reach);
        if far != before && (before || drawn.0 == hair.near) {
            drawn.0 = if far { hair.far.clone() } else { hair.near.clone() };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Component)]
    struct Eye;

    #[test]
    fn the_coarser_model_lies_beside_the_other() {
        assert_eq!(far_model(r"meshes\characters\hair\a.nif").as_deref(), Some(r"meshes\characters\hair\a_far.nif"));
        assert_eq!(far_model("A.NIF").as_deref(), Some("A_far.NIF"));
        assert_eq!([far_model(""), far_model("nif"), far_model("a.egm"), far_model("aä€")], [None, None, None, None]);
    }

    fn stage() -> (App, Handle<Mesh>, Handle<Mesh>, Entity) {
        let mut app = App::new();
        app.insert_resource(Reach(400.0)).init_resource::<Assets<Mesh>>().add_systems(Update, swap::<With<Eye>>);
        let mesh = || Mesh::new(bevy::mesh::PrimitiveTopology::TriangleList, bevy::asset::RenderAssetUsages::default());
        let (near, far) = {
            let mut m = app.world_mut().resource_mut::<Assets<Mesh>>();
            (m.add(mesh()), m.add(mesh()))
        };
        let shape = app.world_mut().spawn((GlobalTransform::IDENTITY, FarHair { near: near.clone(), far: far.clone() }, Mesh3d(near.clone()))).id();
        app.world_mut().spawn((Eye, GlobalTransform::IDENTITY));
        (app, near, far, shape)
    }

    fn drawn_at(app: &mut App, shape: Entity, z: f32) -> Handle<Mesh> {
        app.world_mut().entity_mut(shape).insert(GlobalTransform::from_xyz(0.0, 0.0, z));
        app.update();
        app.world().get::<Mesh3d>(shape).unwrap().0.clone()
    }

    #[test]
    fn hair_takes_the_coarser_mesh_far_away_and_its_own_again() {
        let (mut app, near, far, shape) = stage();
        assert_eq!(drawn_at(&mut app, shape, 100.0), near);
        assert_eq!(drawn_at(&mut app, shape, 450.0), far);
        assert_eq!(drawn_at(&mut app, shape, 390.0), far, "it stays a little longer");
        assert_eq!(drawn_at(&mut app, shape, 300.0), near);
        // A second view close by: the nearest one counts.
        app.world_mut().spawn((Eye, GlobalTransform::from_xyz(0.0, 0.0, 900.0)));
        assert_eq!(drawn_at(&mut app, shape, 1000.0), near);
    }

    #[test]
    fn a_mesh_from_elsewhere_is_left_alone() {
        let (mut app, _, _, shape) = stage();
        let other = app.world_mut().resource_mut::<Assets<Mesh>>().reserve_handle();
        app.world_mut().entity_mut(shape).insert(Mesh3d(other.clone()));
        assert_eq!(drawn_at(&mut app, shape, 1000.0), other);
        assert_eq!(drawn_at(&mut app, shape, 10.0), other);
    }
}
