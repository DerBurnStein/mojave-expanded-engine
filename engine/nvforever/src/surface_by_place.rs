//! Which placed things have their surface laid by place (nvf_assets `surface_place`;
//! docs/design/graphics-enhanced.md §3.31) [design]: only what never moves, or its picture would
//! swim over it. A shape is drawn so when its instance carries a [`MeshTag`] with its kind and
//! tint; this module gives it, in the frame a shape is spawned.
//!
//! - **Who gets it**: a shape whose material has a listed surface, directly under a drawn cell (a
//!   loaded one or one of the full-detail ring), of a static (`STAT`) or a static collection
//!   (`SCOL`). Doors, activators, loose things and moveable statics are other record types, and
//!   what an idle or a script animates hangs below its model's nodes, not below the cell.
//! - **Who loses it**: a shape whose place is changed after that (a script or a code mod moves the
//!   static). From then on it keeps the model's own coordinates.
//!
//! The plugin is added only in a run with the setting on.

use bevy::mesh::MeshTag;
use bevy::prelude::*;
use nvf_assets::NifMaterial;
use nvf_play::RefVisual;

use crate::world::{CellEntity, WorldData};

/// Where a shape laid by place stood when it got its tag.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
struct LaidByPlace(Transform);

pub struct SurfaceByPlacePlugin;

impl Plugin for SurfaceByPlacePlugin {
    fn build(&self, app: &mut App) {
        // Before the landscape blend puts a copy of the material on a shape: the copy draws with
        // the same tag.
        app.add_systems(PostUpdate, (release_moved, mark_spawned).chain().before(crate::mesh_terrain_blend::BlendConversion).run_if(resource_exists::<WorldData>));
    }
}

type Spawned<'w, 's> = Query<'w, 's, (Entity, &'static RefVisual, &'static MeshMaterial3d<NifMaterial>, &'static Transform, &'static ChildOf), (Added<RefVisual>, With<Mesh3d>, Without<MeshTag>)>;
type Cells<'w, 's> = Query<'w, 's, (), Or<(With<CellEntity>, With<crate::full_detail::RingCell>)>>;

/// Whether a base record of this type stands still for as long as it is drawn.
fn is_still(sig: [u8; 4]) -> bool {
    matches!(&sig, b"STAT" | b"SCOL")
}

fn mark_spawned(commands: Commands, spawned: Spawned, cells: Cells, materials: Res<Assets<NifMaterial>>, world: Res<WorldData>) {
    let sig = |r: u32| {
        let base = world.index.placement(world.lo, world.schema, r)?.base?;
        Some(fnv_world::placed::base_object(world.lo, world.schema, base)?.sig)
    };
    mark(commands, &spawned, &cells, &materials, sig);
}

/// [`mark_spawned`] with the base record's type of a reference given.
fn mark(mut commands: Commands, spawned: &Spawned, cells: &Cells, materials: &Assets<NifMaterial>, sig: impl Fn(u32) -> Option<[u8; 4]>) {
    for (e, r, material, at, parent) in spawned {
        // The cheap questions first: few shapes have a listed surface.
        let Some(tag) = materials.get(&material.0).and_then(|m| m.extension.place) else { continue };
        if cells.contains(parent.parent()) && sig(r.0).is_some_and(is_still) {
            commands.entity(e).try_insert((MeshTag::new(tag), LaidByPlace(*at)));
        }
    }
}

fn release_moved(mut commands: Commands, moved: Query<(Entity, &Transform, &LaidByPlace), Changed<Transform>>) {
    for (e, at, laid) in &moved {
        if *at != laid.0 {
            commands.entity(e).try_remove::<(MeshTag, LaidByPlace)>();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nvf_assets::surface_place::tag;

    fn app() -> App {
        let mut app = App::new();
        app.insert_resource(Assets::<NifMaterial>::default());
        // References 1 and 2 are a static and a collection, 3 a door, 4 a moveable static.
        let sig = |r: u32| [None, Some(*b"STAT"), Some(*b"SCOL"), Some(*b"DOOR"), Some(*b"MSTT")].get(r as usize).copied().flatten();
        let marked = move |commands: Commands, spawned: Spawned, cells: Cells, materials: Res<Assets<NifMaterial>>| mark(commands, &spawned, &cells, &materials, sig);
        app.add_systems(PostUpdate, (release_moved, marked).chain());
        app
    }

    fn material(app: &mut App, place: Option<u32>) -> Handle<NifMaterial> {
        let mut m = NifMaterial { base: default(), extension: default() };
        m.extension.place = place;
        app.world_mut().resource_mut::<Assets<NifMaterial>>().add(m)
    }

    fn shape(app: &mut App, r: u32, material: &Handle<NifMaterial>, parent: Entity) -> Entity {
        app.world_mut().spawn((Mesh3d(default()), MeshMaterial3d(material.clone()), Transform::from_xyz(r as f32, 2.0, 3.0), RefVisual(r), ChildOf(parent))).id()
    }

    fn tag_of(app: &App, e: Entity) -> Option<u32> {
        app.world().get::<MeshTag>(e).map(|t| t.value)
    }

    #[test]
    fn statics_with_a_listed_surface_directly_in_a_cell_are_laid_by_place() {
        let mut app = app();
        let listed = tag(2, [1.0, 0.5, 1.0]);
        let (rock, other) = (material(&mut app, Some(listed)), material(&mut app, None));
        let cell = app.world_mut().spawn((CellEntity, Transform::default())).id();
        let ring = app.world_mut().spawn((crate::full_detail::RingCell { grid: default() }, Transform::default())).id();
        let node = app.world_mut().spawn((Transform::default(), ChildOf(cell))).id();
        let (stat, scol, far) = (shape(&mut app, 1, &rock, cell), shape(&mut app, 2, &rock, cell), shape(&mut app, 1, &rock, ring));
        let without = [shape(&mut app, 3, &rock, cell), shape(&mut app, 4, &rock, cell), shape(&mut app, 0, &rock, cell), shape(&mut app, 1, &other, cell), shape(&mut app, 1, &rock, node)];
        app.update();
        for e in [stat, scol, far] {
            assert_eq!(tag_of(&app, e), Some(listed));
        }
        for (i, e) in without.into_iter().enumerate() {
            assert_eq!(tag_of(&app, e), None, "{i}: a door, a moveable static, no record, another surface, below a node");
        }
    }

    #[test]
    fn a_shape_that_is_moved_goes_back_to_its_own_coordinates_and_stays_so() {
        let mut app = app();
        let rock = material(&mut app, Some(tag(1, [1.0; 3])));
        let cell = app.world_mut().spawn((CellEntity, Transform::default())).id();
        let (moved, stays) = (shape(&mut app, 1, &rock, cell), shape(&mut app, 1, &rock, cell));
        app.update();
        app.update();
        // Written with the same value is not moved.
        app.world_mut().get_mut::<Transform>(stays).unwrap().set_changed();
        app.world_mut().get_mut::<Transform>(moved).unwrap().translation.y += 0.5;
        app.update();
        assert_eq!((tag_of(&app, moved), app.world().get::<LaidByPlace>(moved)), (None, None));
        assert!(tag_of(&app, stays).is_some());
        app.world_mut().get_mut::<Transform>(moved).unwrap().translation.y -= 0.5;
        app.update();
        assert_eq!(tag_of(&app, moved), None);
    }
}
