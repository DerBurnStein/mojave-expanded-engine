//! Landmarks: far buildings and lights drawn nearer and smaller, so that a city can be seen
//! across a world larger than what is drawn. What they are made of, and where they are drawn,
//! a mod says in `nvforever\landmarks\<worldspace>.json` (`fnv_world::landmark`) [design].
//! Off unless `NVF_LANDMARKS=1`: nothing of this module runs without it, and with it nothing
//! changes in a worldspace without that file.
//!
//! Every piece hangs below a holder under the world root. A landmark's models have one
//! holder, made here; each of its references has its own from [`crate::imposters`], which
//! spawns it as it does for a region that lists it.
//!
//! - [`choose`] reads the file and asks for the references of the landmarks far enough away;
//! - [`place`] sets the holders' transforms every frame, reckoned from the anchor in 64 bits;
//!   a frame's lag of the camera is under a tenth of a pixel at a landmark's distance;
//! - [`dress`] draws every shape with [`LandmarkMaterial`] (landmark.wesl) in place of its
//!   own material: a second entity below the shape, which itself goes on no layer. The shape
//!   and its material stay, as scripts, clips and emittance sources find them there and
//!   change them; what they change is taken over.
//!
//! The second entity is drawn among the transparent things, after the sky's blended parts
//! (moon, stars, clouds) and before the world's, and a solid shape writes depth there, so the
//! pieces hide one another. It stands behind the last distant ground and in front of the
//! sky's dome (`fnv_world::landmark::FARTHEST`), so hills hide it. It is in no prepass: the
//! passes that read the prepass's depth see the sky there.

use crate::imposters::Imposters;
use crate::world::{bevy_to_game, game_to_bevy, Streamer, WorldData, WorldRoot};
use bevy::asset::embedded_asset;
use bevy::camera::visibility::RenderLayers;
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::math::Affine3A;
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{ExtendedMaterial, MaterialExtension, MaterialExtensionKey, MaterialExtensionPipeline};
use bevy::prelude::*;
use bevy::render::render_resource::{AsBindGroup, DepthBiasState, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError};
use bevy::shader::ShaderRef;
use fnv_world::imposter::ImposterRegion;
use fnv_world::landmark::{self, Drawn, Landmark, Model, FARTHEST, GONE};
use fnv_world::transform::ref_rotation;
use nvf_assets::model::ModelCtx;
use nvf_assets::nif_material::SORT_FIRST_BIAS;
use nvf_assets::NifMaterial;
use std::collections::{HashMap, HashSet};

const SHADER: &str = "embedded://nvforever/landmark.wesl";

/// The place of solid pieces in the transparent draw order: with every view distance up to
/// [`FARTHEST`] in the band after the sky's parts (`nif_material::sorts_first`).
const SOLID_SORT: f32 = SORT_FIRST_BIAS + 100_000.0;
/// Lights are drawn after the pieces they hang on: later by more than those are deep.
const LIGHT_SORT: f32 = SOLID_SORT + 30_000.0;
/// Once asked for, a landmark's references are kept until the camera is this much nearer than
/// where the group has gone, so that they do not come and go with every step there.
const KEEP: f64 = 0.95;

pub struct LandmarksPlugin;

impl Plugin for LandmarksPlugin {
    fn build(&self, app: &mut App) {
        if !std::env::var("NVF_LANDMARKS").is_ok_and(|v| v.trim() == "1") {
            return;
        }
        info!("landmarks: on (NVF_LANDMARKS)");
        embedded_asset!(app, "landmark.wesl");
        app.add_plugins(MaterialPlugin::<LandmarkMaterial>::default())
            .init_resource::<Landmarks>()
            .add_systems(Update, (choose.before(crate::imposters::update), (place, dress).chain().after(crate::imposters::update)));
    }
}

pub type LandmarkMaterial = ExtendedMaterial<StandardMaterial, LandmarkSurface>;

/// The uniform of landmark.wesl, which says what each number is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Reflect, ShaderType)]
pub struct LandmarkParams {
    anchor: Vec4,
    reach: Vec4,
    haze: Vec4,
    surface: Vec4,
    glow: Vec4,
    added: Vec4,
    falloff: Vec4,
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
#[bind_group_data(LandmarkKey)]
pub struct LandmarkSurface {
    #[uniform(100)]
    params: LandmarkParams,
    /// Writes depth: what is behind it is hidden.
    solid: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LandmarkKey {
    solid: bool,
}

impl From<&LandmarkSurface> for LandmarkKey {
    fn from(s: &LandmarkSurface) -> Self {
        Self { solid: s.solid }
    }
}

impl MaterialExtension for LandmarkSurface {
    fn fragment_shader() -> ShaderRef {
        SHADER.into()
    }
    fn enable_prepass() -> bool {
        false
    }
    fn enable_shadows() -> bool {
        false
    }
    fn specialize(
        _: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        key: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        if let Some(depth) = descriptor.depth_stencil.as_mut() {
            // The material's depth bias is for the draw order alone.
            depth.bias = DepthBiasState::default();
            depth.depth_write_enabled = Some(key.bind_group_data.solid);
        }
        Ok(())
    }
}

/// A shape of a landmark's piece, not drawn itself: `drawn` is, below it.
#[derive(Component)]
struct Dressed {
    drawn: Option<Entity>,
    mesh: AssetId<Mesh>,
    /// What it was made for ([`Landmarks::looks`]).
    look: LookKey,
}

/// A model's material, the landmark, and whether the piece stays near the camera
/// ([`Landmarks::stays`]).
type LookKey = (AssetId<NifMaterial>, usize, bool);

/// The material a landmark's shapes are drawn with; `None` draws nothing.
struct Look {
    material: Option<Handle<LandmarkMaterial>>,
    used: u32,
}

/// The landmarks of the worldspace the camera is in.
#[derive(Resource, Default)]
struct Landmarks {
    of: Option<u32>,
    list: Vec<Landmark>,
    /// Of each landmark: whether its references are asked for, and the holder of its models.
    asked: Vec<bool>,
    built: Vec<Entity>,
    /// Reference → its landmark (an index into `list`).
    members: HashMap<u32, usize>,
    /// The regions chosen last ([`Imposters::regions`]), and the references that they list:
    /// those are drawn near the camera too, and do not fade out.
    chosen: Vec<usize>,
    stays: HashSet<u32>,
    looks: HashMap<LookKey, Look>,
    run: u32,
}

impl Landmarks {
    /// Read the file of the camera's worldspace on coming to it, and spawn its models.
    fn enter(&mut self, commands: &mut Commands, world: &WorldData, root: Entity, models: &mut ModelCtx) {
        for old in self.built.drain(..) {
            commands.entity(old).try_despawn();
        }
        *self = Self { of: Some(world.world), ..default() };
        let Some(name) = world.index.worldspaces.get(&world.world).and_then(|w| w.edid.as_deref()) else { return };
        let path = landmark::path(name);
        let Some(bytes) = models.data.read(&path) else { return };
        match landmark::parse(&bytes) {
            Ok(list) => {
                self.members = members(&list, |plugin| world.lo.plugins.iter().position(|p| p.name.eq_ignore_ascii_case(plugin)));
                self.asked = vec![false; list.len()];
                self.built = list.iter().map(|l| build(commands, root, &l.models, models)).collect();
                self.list = list;
                let shown: usize = self.list.iter().map(|l| l.models.len()).sum();
                info!("landmarks of {name}: {} with {shown} models and {} references from {path}", self.list.len(), self.members.len());
            }
            Err(e) => warn!("landmarks of {name}: {path} not used: {e}"),
        }
    }

    /// The references of the landmarks far enough from the camera, in order.
    fn ask(&mut self, camera: [f64; 3]) -> Vec<u32> {
        for (l, asked) in self.list.iter().zip(&mut self.asked) {
            *asked = l.distance(camera) > l.near * GONE * if *asked { KEEP } else { 1.0 };
        }
        let mut refs: Vec<u32> = self.members.iter().filter(|(_, &i)| self.asked[i]).map(|(&r, _)| r).collect();
        refs.sort_unstable();
        refs
    }
}

/// Which landmark each reference belongs to: the first that names it. `plugin` gives a
/// plugin's place in the load order; what belongs to one that is not loaded is left out.
fn members(list: &[Landmark], plugin: impl Fn(&str) -> Option<usize>) -> HashMap<u32, usize> {
    let mut out = HashMap::new();
    for (i, l) in list.iter().enumerate() {
        for (name, id) in &l.references {
            let Some(at) = plugin(name) else { continue };
            out.entry(((at as u32) << 24) | id).or_insert(i);
        }
    }
    out
}

/// The references listed by a region of `chosen`.
fn stays(chosen: &[usize], regions: &[ImposterRegion]) -> HashSet<u32> {
    chosen.iter().filter_map(|&i| regions.get(i)).flat_map(|r| r.refs.iter().copied()).collect()
}

/// A model's place in the worldspace, in game space: as a reference's (`world::ref_affine`).
fn place_of(m: &Model) -> Affine3A {
    let turn = Mat3::from_cols_array(&ref_rotation(m.rotation)).transpose();
    Affine3A::from_mat3_translation(turn * m.scale, Vec3::from_array(m.position))
}

/// Spawn `list` below one holder, hidden until [`place`] shows it. The shapes are on no
/// layer: [`dress`] draws them.
fn build(commands: &mut Commands, root: Entity, list: &[Model], models: &mut ModelCtx) -> Entity {
    let holder = commands.spawn((Name::new("Landmark"), Transform::IDENTITY, Visibility::Hidden, ChildOf(root))).id();
    for m in list {
        let Some(model) = models.model(&m.path) else {
            warn!("landmarks: {} did not load", m.path);
            continue;
        };
        for (_, s) in model.shapes_at_rest() {
            let at = Transform::from_matrix(Mat4::from(place_of(m) * s.transform));
            commands.spawn((Mesh3d(s.mesh.clone()), MeshMaterial3d(s.material.clone()), at, Visibility::Inherited, RenderLayers::none(), ChildOf(holder)));
        }
    }
    holder
}

/// The transform of a piece's holder, in game units below the world root.
fn holder(drawn: Option<Drawn>) -> Transform {
    drawn.map_or(Transform::IDENTITY, |d| Transform::from_translation(d.offset.into()).with_scale(Vec3::splat(d.scale)))
}

/// The camera's place in game space.
fn camera_at(camera: &GlobalTransform) -> [f64; 3] {
    bevy_to_game(camera.translation()).to_array().map(f64::from)
}

#[allow(clippy::too_many_arguments)]
fn choose(
    mut commands: Commands,
    world: Res<WorldData>,
    streamer: Res<Streamer>,
    root: Query<Entity, With<WorldRoot>>,
    camera: Query<&GlobalTransform, crate::fly::WorldCamera>,
    mut models: ModelCtx,
    mut imposters: ResMut<Imposters>,
    mut marks: ResMut<Landmarks>,
) {
    let (Ok(root), Ok(camera)) = (root.single(), camera.single()) else { return };
    if marks.of != Some(world.world) {
        marks.enter(&mut commands, &world, root, &mut models);
    }
    // An interior has its own space: the camera is nowhere in the worldspace.
    let refs = if streamer.interior.is_some() { Vec::new() } else { marks.ask(camera_at(camera)) };
    if imposters.also != refs {
        imposters.also = refs;
    }
}

fn place(
    world: Res<WorldData>,
    streamer: Res<Streamer>,
    camera: Query<&GlobalTransform, crate::fly::WorldCamera>,
    imposters: Res<Imposters>,
    mut marks: ResMut<Landmarks>,
    mut holders: Query<(&mut Transform, &mut Visibility)>,
) {
    let Ok(camera) = camera.single() else { return };
    let marks = &mut *marks;
    if marks.list.is_empty() {
        return;
    }
    if marks.chosen != imposters.regions() {
        marks.chosen = imposters.regions().to_vec();
        marks.stays = stays(&marks.chosen, &world.imposters.regions);
    }
    let from = camera_at(camera);
    let outside = streamer.interior.is_none();
    let drawn: Vec<Option<Drawn>> = marks.list.iter().map(|l| l.drawn(from).filter(|_| outside)).collect();
    for (&e, d) in marks.built.iter().zip(&drawn) {
        let Ok((mut transform, mut visibility)) = holders.get_mut(e) else { continue };
        transform.set_if_neq(holder(*d));
        visibility.set_if_neq(if d.is_some() { Visibility::Inherited } else { Visibility::Hidden });
    }
    for (r, &e) in imposters.drawn() {
        let Some(&i) = marks.members.get(r) else { continue };
        let Ok((mut transform, mut visibility)) = holders.get_mut(e) else { continue };
        transform.set_if_neq(holder(drawn[i]));
        let seen = drawn[i].is_some() || marks.stays.contains(r);
        visibility.set_if_neq(if seen { Visibility::Inherited } else { Visibility::Hidden });
    }
}

/// The material that draws a shape of landmark `l` whose model gives it `source`; `None` for
/// one that only bends or darkens what is behind it.
fn landmark_material(source: &NifMaterial, l: &Landmark, stays: bool) -> Option<LandmarkMaterial> {
    let x = &source.extension;
    let mode = source.base.alpha_mode;
    if x.refract || mode == AlphaMode::Multiply {
        return None;
    }
    let added = mode == AlphaMode::Add;
    let opaque = mode == AlphaMode::Opaque;
    let cut = match mode {
        AlphaMode::Mask(cut) => cut,
        AlphaMode::AlphaToCoverage => 0.5,
        _ => x.alpha_cut,
    };
    let solid = opaque || matches!(mode, AlphaMode::Mask(_) | AlphaMode::AlphaToCoverage) || x.depth_write;
    let on = |yes: bool| if yes { 1.0 } else { 0.0 };
    let anchor = game_to_bevy().transform_point(Vec3::from_array(l.anchor.map(|v| v as f32)));
    let (gone, whole) = if stays { (0.0, 0.0) } else { (l.near * GONE, l.near) };
    let e = source.base.emissive;
    let params = LandmarkParams {
        anchor: anchor.extend(l.radius as f32),
        reach: Vec4::new(gone as f32, whole as f32, l.far as f32, l.compress as f32),
        haze: Vec4::new(l.haze as f32, l.foot as f32, FARTHEST as f32, 0.0),
        surface: Vec4::new(if opaque { 0.0 } else { cut }, on(opaque), x.emissive_rule.z, 0.0),
        glow: Vec4::new(e.red, e.green, e.blue, on(added || x.emissive_rule.x > 0.5)),
        added: Vec4::new(on(added), x.add_whole, 0.0, 0.0),
        falloff: x.falloff,
    };
    let base = StandardMaterial {
        alpha_mode: if added { AlphaMode::Add } else { AlphaMode::Blend },
        depth_bias: if solid { SOLID_SORT } else { LIGHT_SORT },
        fog_enabled: true,
        ..source.base.clone()
    };
    Some(ExtendedMaterial { base, extension: LandmarkSurface { params, solid } })
}

#[allow(clippy::too_many_arguments)]
fn dress(
    mut commands: Commands,
    mut marks: ResMut<Landmarks>,
    imposters: Res<Imposters>,
    children: Query<&Children>,
    shapes: Query<(&Mesh3d, &MeshMaterial3d<NifMaterial>, Option<&Dressed>)>,
    sources: Res<Assets<NifMaterial>>,
    mut changed: MessageReader<AssetEvent<NifMaterial>>,
    mut materials: ResMut<Assets<LandmarkMaterial>>,
) {
    let marks = &mut *marks;
    if marks.looks.is_empty() {
        changed.clear();
    }
    // What a clip or an emittance source changed in a model's material.
    for event in changed.read() {
        let AssetEvent::Modified { id } = event else { continue };
        for (i, l) in marks.list.iter().enumerate() {
            for stays in [false, true] {
                let Some(drawn) = marks.looks.get(&(*id, i, stays)).and_then(|k| k.material.as_ref()) else { continue };
                let Some(new) = sources.get(*id).and_then(|s| landmark_material(s, l, stays)) else { continue };
                if let Some(mut m) = materials.get_mut(drawn) {
                    *m = new;
                }
            }
        }
    }
    marks.run = marks.run.wrapping_add(1);
    let own = marks.built.iter().enumerate().map(|(i, &top)| (top, i, false));
    let listed = imposters.drawn().iter().filter_map(|(r, &top)| Some((top, *marks.members.get(r)?, marks.stays.contains(r))));
    let tops: Vec<(Entity, usize, bool)> = own.chain(listed).collect();
    for (top, i, stays) in tops {
        for e in children.iter_descendants(top) {
            let Ok((mesh, source, dressed)) = shapes.get(e) else { continue };
            let key = (source.0.id(), i, stays);
            if !marks.looks.contains_key(&key) {
                let Some(s) = sources.get(key.0) else { continue };
                let material = landmark_material(s, &marks.list[i], key.2).map(|m| materials.add(m));
                marks.looks.insert(key, Look { material, used: 0 });
            }
            let Some(look) = marks.looks.get_mut(&key) else { continue };
            look.used = marks.run;
            if dressed.is_some_and(|d| d.look == key && d.mesh == mesh.0.id()) {
                continue;
            }
            if let Some(old) = dressed.and_then(|d| d.drawn) {
                commands.entity(old).try_despawn();
            }
            let drawn = look.material.clone().map(|m| {
                commands.spawn((Mesh3d(mesh.0.clone()), MeshMaterial3d(m), Transform::IDENTITY, Visibility::Inherited, NotShadowCaster, NotShadowReceiver, ChildOf(e))).id()
            });
            commands.entity(e).insert((RenderLayers::none(), Dressed { drawn, mesh: mesh.0.id(), look: key }));
        }
    }
    let run = marks.run;
    marks.looks.retain(|_, l| l.used == run);
}

#[cfg(test)]
mod tests {
    use super::*;
    use nvf_assets::nif_material::{nif_material, sorts_first};

    fn city(references: &[(&str, u32)]) -> Landmark {
        let references = references.iter().map(|&(plugin, id)| (plugin.to_string(), id)).collect();
        Landmark { anchor: [1000.0, 2000.0, 300.0], radius: 20_000.0, near: 100_000.0, far: 150_000.0, compress: 0.03, haze: 100_000.0, foot: 800.0, models: Vec::new(), references }
    }

    fn with(alpha_mode: AlphaMode) -> NifMaterial {
        nif_material(StandardMaterial { alpha_mode, ..default() })
    }

    #[test]
    fn a_reference_belongs_to_the_first_landmark_that_names_it() {
        let list = [city(&[("Old.esm", 1), ("City.esp", 2)]), city(&[("City.esp", 2), ("City.esp", 3), ("Not loaded.esp", 4)])];
        let at = |name: &str| ["Old.esm", "Other.esp", "City.esp"].iter().position(|p| *p == name);
        assert_eq!(members(&list, at), HashMap::from([(0x0000_0001, 0), (0x0200_0002, 0), (0x0200_0003, 1)]));
        // What a region lists is drawn near the camera too.
        let regions = [&[1, 2][..], &[2, 5], &[7]].map(|refs| ImposterRegion { refs: refs.to_vec(), ..default() });
        assert_eq!(stays(&[], &regions), HashSet::new());
        assert_eq!(stays(&[0, 1], &regions), HashSet::from([1, 2, 5]));
    }

    #[test]
    fn references_are_asked_for_far_away_and_kept_a_little_nearer() {
        let mut marks = Landmarks { list: vec![city(&[])], asked: vec![false], members: HashMap::from([(9, 0), (4, 0)]), ..default() };
        let mut at = |x: f64| marks.ask([1000.0 + x, 2000.0, 300.0]);
        assert!(at(84_000.0).is_empty());
        assert_eq!(at(86_000.0), [4, 9], "in order, so that an unchanged list is seen as such");
        assert_eq!(at(84_000.0), [4, 9]);
        assert!(at(80_000.0).is_empty());
        assert!(at(84_000.0).is_empty());
    }

    #[test]
    fn a_model_stands_as_a_reference_does() {
        // A quarter turn about the vertical, clockwise from above as the game turns.
        let m = Model { path: String::new(), position: [100.0, 200.0, 300.0], rotation: [0.0, 0.0, std::f32::consts::FRAC_PI_2], scale: 2.0 };
        let north = place_of(&m).transform_point3(Vec3::Y);
        assert!(north.abs_diff_eq(Vec3::new(102.0, 200.0, 300.0), 1e-4), "{north}");
    }

    #[test]
    fn a_piece_that_is_not_moved_keeps_its_place() {
        assert_eq!(holder(None), Transform::IDENTITY);
        let moved = holder(Some(Drawn { scale: 1.5, offset: [1.0, 2.0, 3.0] }));
        assert_eq!(moved.transform_point(Vec3::new(10.0, 0.0, -10.0)), Vec3::new(16.0, 2.0, -12.0));
    }

    #[test]
    fn solid_shapes_hide_what_is_behind_and_lights_come_after_them() {
        let l = city(&[]);
        for (mode, solid, added) in [(AlphaMode::Opaque, true, 0.0), (AlphaMode::Mask(0.4), true, 0.0), (AlphaMode::Blend, false, 0.0), (AlphaMode::Add, false, 1.0)] {
            let m = landmark_material(&with(mode), &l, false).unwrap();
            assert_eq!((m.extension.solid, m.extension.params.added.x), (solid, added), "{mode:?}");
            assert_eq!(m.base.alpha_mode, if added > 0.0 { AlphaMode::Add } else { AlphaMode::Blend }, "all in the transparent pass");
            // The sort key is the view's depth, below 0 and growing towards the camera, plus the bias.
            for depth in [0.0, -(FARTHEST as f32)] {
                assert!(sorts_first(m.base.depth_bias + depth), "{mode:?} at {depth}");
            }
        }
        const { assert!(LIGHT_SORT > SOLID_SORT) };
        assert!(landmark_material(&with(AlphaMode::Multiply), &l, false).is_none(), "nothing to darken there");
        let cut = landmark_material(&with(AlphaMode::Mask(0.4)), &l, false).unwrap().extension.params;
        assert_eq!((cut.surface.x, cut.surface.y), (0.4, 0.0));
        let opaque = landmark_material(&with(AlphaMode::Opaque), &l, false).unwrap().extension.params;
        assert_eq!((opaque.surface.x, opaque.surface.y), (0.0, 1.0));
    }

    #[test]
    fn the_shader_gets_the_landmark_s_numbers() {
        let l = city(&[]);
        let p = landmark_material(&with(AlphaMode::Opaque), &l, false).unwrap().extension.params;
        // Bevy's space: y is up, z is south.
        assert!(p.anchor.distance(Vec4::new(1000.0, 300.0, -2000.0, 20_000.0)) < 0.01, "{}", p.anchor);
        assert_eq!(p.reach, Vec4::new(85_000.0, 100_000.0, 150_000.0, 0.03));
        assert_eq!(p.haze, Vec4::new(100_000.0, 800.0, 325_000.0, 0.0));
        let stays = landmark_material(&with(AlphaMode::Opaque), &l, true).unwrap().extension.params;
        assert_eq!((stays.reach.x, stays.reach.y), (0.0, 0.0), "an ordinary region draws it: it does not go");
    }
}
