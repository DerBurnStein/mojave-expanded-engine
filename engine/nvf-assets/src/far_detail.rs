//! What of a person is left out far away: the inside of the mouth, and the blended layer over
//! the solid core of the hair (an NVForever design feature, not a parity item; off unless
//! `NVF_ACTOR_FAR_DETAIL` is set).
//!
//! **Why.** Blended shapes are sorted and drawn one at a time, while solid ones share their
//! draws. In a crowd most blended draws are both rows of teeth, which hide behind the lips,
//! and the hair's layer (`nif_spawn::hair_model_layer`): about 2.8 of the 3.3 of an average
//! person [observed: the placed people of the base game, their models' NiAlphaProperty]. A
//! mouth is a pixel or two high at 25 m.
//!
//! **What.** From [`REACH`] on
//! - the mouth, the teeth and the tongue are not drawn ([`NearOnly`]). The eyes stay: the
//!   head's mesh is open at the lids.
//! - the hair's layer is not drawn, and its core takes the lower cut [`FAR_HAIR_CUT`] in place
//!   of `nif_spawn::HAIR_MODEL_CUT` ([`HairCore`]). The core alone is not enough: the small
//!   levels of a hair texture hold the mean of strands and gaps, so far away fewer and fewer
//!   texels reach the high cut, and people would go bald as they walk off. At a cut of a half
//!   the solid part covers as much as the blend did.
//!
//! Beards stay (blended alone, `nif_spawn::hair_model_cut_out` says why), and so do the
//! layers of worn shapes (`ActorCtx::worn_cores`): a veil or a lens may have nearly all of its
//! cover in the layer, and few people wear one.
//!
//! The distance is the one of the main view, and grows with the zoom of a scope or of aiming
//! ([`zoom_step`]). The shapes are kept, with a visibility range (nvforever `draw_distance.rs`
//! gives it, as it does for the sliders): what is not drawn casts no shadow either, but the
//! mouth casts none and neither does a blended layer; the core still casts the hair's.

use crate::actor::{PartUse, SpawnedActor};
use crate::NifMaterial;
use bevy::ecs::query::QueryFilter;
use bevy::prelude::*;
use std::marker::PhantomData;
use std::sync::OnceLock;

/// Where a person's far detail begins, game units from the camera (25 m at 70 units a metre)
/// [design: a grown person is under a hundred lines high there on a screen of 1440].
pub const REACH: f32 = 1750.0;

/// The alpha from which the hair's core is drawn when its layer is not [design: the cut at
/// which the solid texels of the small levels cover about what the blend covered].
pub const FAR_HAIR_CUT: f32 = 0.5;

/// Back to the near look only this much nearer, so that nobody on the limit goes back and
/// forth.
const HOLD: f32 = 0.95;

/// The switch: `NVF_ACTOR_FAR_DETAIL=1` for [`REACH`], or a distance in game units; `None`
/// (unset, 0 or anything else): everything is drawn at every distance.
pub fn reach() -> Option<f32> {
    static AT: OnceLock<Option<f32>> = OnceLock::new();
    *AT.get_or_init(|| {
        let at = parse(std::env::var("NVF_ACTOR_FAR_DETAIL").ok().as_deref());
        if let Some(d) = at {
            info!("far detail of people: the inside of the mouth and the blended hair are drawn to {d:.0} units (NVF_ACTOR_FAR_DETAIL)");
        }
        at
    })
}

fn parse(value: Option<&str>) -> Option<f32> {
    parse_reach(value, REACH)
}

/// A switch that is a distance: `1` for `plain`, or a number of game units over 1; `None` for
/// anything else.
pub fn parse_reach(value: Option<&str>, plain: f32) -> Option<f32> {
    match value?.trim().parse::<f32>().ok()? {
        1.0 => Some(plain),
        d if d > 1.0 && d.is_finite() => Some(d),
        _ => None,
    }
}

/// A shape drawn only within this distance of the camera (game units).
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct NearOnly(pub f32);

/// The solid core of a hair model whose layer is a [`NearOnly`]: its own material, and the
/// one it has from there on (made when it is first that far).
#[derive(Component, Clone, Debug)]
pub struct HairCore {
    near: Handle<NifMaterial>,
    far: Option<Handle<NifMaterial>>,
}

/// What a part of a person is, for [`mark`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FarPart {
    /// Drawn as it is at every distance.
    Keep,
    /// The mouth, the teeth or the tongue.
    Mouth,
    /// The hair model.
    Hair,
}

/// By the part's role (`fnv_actor::resolve::Part::role`).
pub fn far_part(role: &str) -> FarPart {
    match role {
        "head:mouth" | "head:teeth_lower" | "head:teeth_upper" | "head:tongue" => FarPart::Mouth,
        "hair" => FarPart::Hair,
        _ => FarPart::Keep,
    }
}

/// Mark the shapes just spawned for `uses` that are not drawn beyond `reach` (nothing for
/// `None`); `part` tells what the part of an index in `uses` is.
pub fn mark(commands: &mut Commands, reach: Option<f32>, spawned: &SpawnedActor, uses: &[PartUse], part: impl Fn(usize) -> FarPart) {
    let Some(reach) = reach else { return };
    let shape = |k: usize| (spawned.part_of[k], spawned.shape_of[k]);
    for (k, &e) in spawned.drawn.iter().enumerate() {
        let (pi, i) = shape(k);
        match part(pi) {
            FarPart::Keep => {}
            FarPart::Mouth => {
                commands.entity(e).insert(NearOnly(reach));
            }
            FarPart::Hair => {
                // `spawn_parts` spawns a layer right after the core it lies over.
                if k > 0 && shape(k - 1) == (pi, i) {
                    commands.entity(e).insert(NearOnly(reach));
                } else if let (Some(Some(_)), Some(core)) = (uses[pi].layers.get(i), uses[pi].materials.get(i)) {
                    commands.entity(e).insert(HairCore { near: core.clone(), far: None });
                }
            }
        }
    }
}

/// Half the vertical field of view of the plain view (75 degrees across a 4:3 picture), as a
/// tangent.
const PLAIN_VIEW: f32 = 0.5755;

/// How much farther things are looked at through a view of the vertical field `fov` (radians),
/// in steps: the shapes' ranges are written again only when the step changes.
fn zoom_step(fov: f32) -> f32 {
    const STEPS: [f32; 8] = [1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0];
    let zoom = PLAIN_VIEW / (fov * 0.5).tan();
    // A step holds to a quarter over it. No number, or a view wider than the plain one: 1.
    STEPS.into_iter().find(|s| zoom.is_nan() || zoom <= s * 1.25).unwrap_or(16.0)
}

/// How much farther the world is looked at than through the plain view: the [`zoom_step`] of
/// the narrowest active view among `cameras`.
pub fn view_zoom<'a>(cameras: impl Iterator<Item = (&'a Camera, &'a Projection)>) -> f32 {
    let steps = cameras.filter(|(c, _)| c.is_active).filter_map(|(_, p)| match p {
        Projection::Perspective(p) => Some(zoom_step(p.fov)),
        _ => None,
    });
    steps.fold(1.0, f32::max)
}

/// Whether a person at `distance` is far, `before` telling whether it was.
pub fn is_far(before: bool, distance: f32, reach: f32) -> bool {
    distance > if before { reach * HOLD } else { reach }
}

/// The reach in use, with the zoom.
#[derive(Resource, Clone, Copy, Debug, PartialEq)]
struct InUse(f32);

/// Follow the zoom: the step of the narrowest view into the world, a scope's lens included.
fn follow_zoom(cameras: Query<(&Camera, &Projection), With<Camera3d>>, mut in_use: ResMut<InUse>, mut shapes: Query<&mut NearOnly>) {
    let Some(reach) = reach() else { return };
    let now = InUse(reach * view_zoom(cameras.iter()));
    in_use.set_if_neq(now);
    // Those spawned since at the plain reach, too.
    for mut s in &mut shapes {
        s.set_if_neq(NearOnly(now.0));
    }
}

/// Give each hair core the material for its distance from the camera `C`. One that something
/// else has given a third material (a stealth field, an effect) is left alone until it is
/// given back.
fn swap_cores<C: QueryFilter>(
    eye: Query<&GlobalTransform, C>,
    in_use: Res<InUse>,
    mut materials: ResMut<Assets<NifMaterial>>,
    mut cores: Query<(&GlobalTransform, &mut HairCore, &mut MeshMaterial3d<NifMaterial>)>,
) {
    let Ok(eye) = eye.single() else { return };
    let eye = eye.translation();
    for (at, mut core, mut drawn) in &mut cores {
        let before = core.far.as_ref() == Some(&drawn.0);
        let far = is_far(before, eye.distance(at.translation()), in_use.0);
        if far == before || (!before && drawn.0 != core.near) {
            continue;
        }
        if !far {
            drawn.0 = core.near.clone();
            continue;
        }
        if core.far.is_none() {
            let Some(mut m) = materials.get(&core.near).cloned() else { continue };
            m.base.alpha_mode = AlphaMode::Mask(FAR_HAIR_CUT);
            core.far = Some(materials.add(m));
        }
        if let Some(m) = &core.far {
            drawn.0 = m.clone();
        }
    }
}

/// Runs the far detail of people when it is switched on ([`reach`]); `C` finds the camera of
/// the main view.
pub struct FarDetailPlugin<C>(PhantomData<fn() -> C>);

impl<C> Default for FarDetailPlugin<C> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<C: QueryFilter + 'static> Plugin for FarDetailPlugin<C> {
    fn build(&self, app: &mut App) {
        if let Some(reach) = reach() {
            app.insert_resource(InUse(reach)).add_systems(Update, (follow_zoom, swap_cores::<C>).chain());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nif_spawn::HAIR_MODEL_CUT;

    #[derive(Component)]
    struct Eye;

    #[test]
    fn off_unless_a_distance_is_asked_for() {
        assert_eq!([None, Some(""), Some("0"), Some("on"), Some("-3"), Some("0.5"), Some("inf"), Some("nan")].map(parse), [None; 8]);
        assert_eq!([Some("1"), Some(" 1 "), Some("900")].map(parse), [Some(REACH), Some(REACH), Some(900.0)]);
    }

    #[test]
    fn the_eyes_and_the_beard_stay() {
        assert_eq!(["head:mouth", "head:teeth_lower", "head:teeth_upper", "head:tongue"].map(far_part), [FarPart::Mouth; 4]);
        assert_eq!(far_part("hair"), FarPart::Hair);
        assert_eq!(["head:left_eye", "head:right_eye", "head:head", "head_part", "armor", "body:upper"].map(far_part), [FarPart::Keep; 6]);
    }

    #[test]
    fn a_scope_moves_the_limit_out_and_a_wide_view_does_not_move_it_in() {
        let fov = |zoom: f32| 2.0 * (PLAIN_VIEW / zoom).atan();
        assert_eq!([0.5, 1.0, 1.2, 1.5, 2.0, 3.5, 8.0, 40.0].map(|z| zoom_step(fov(z))), [1.0, 1.0, 1.0, 1.5, 2.0, 3.0, 8.0, 16.0]);
        for k in 10..200 {
            let zoom = k as f32 * 0.1;
            assert!(zoom_step(fov(zoom)) * 1.26 >= zoom.min(16.0), "{zoom}");
        }
        assert_eq!([f32::NAN, 0.0].map(zoom_step), [1.0, 16.0]);
    }

    #[test]
    fn a_person_on_the_limit_changes_once() {
        let (mut far, mut changes) = (false, 0);
        for k in 0..100 {
            let now = is_far(far, REACH + if k % 2 == 0 { 20.0 } else { -20.0 }, REACH);
            changes += u32::from(now != far);
            far = now;
        }
        assert_eq!((far, changes), (true, 1));
        assert!(!is_far(true, REACH * 0.9, REACH));
    }

    fn hair() -> NifMaterial {
        let mut m = NifMaterial { base: StandardMaterial { alpha_mode: AlphaMode::Blend, ..default() }, extension: default() };
        crate::nif_spawn::hair_model_cut_out(&mut m);
        m
    }

    #[test]
    fn a_core_takes_the_lower_cut_far_away_and_its_own_material_again() {
        let mut app = App::new();
        app.insert_resource(InUse(1000.0)).init_resource::<Assets<NifMaterial>>().add_systems(Update, swap_cores::<With<Eye>>);
        let near = app.world_mut().resource_mut::<Assets<NifMaterial>>().add(hair());
        let core = app.world_mut().spawn((GlobalTransform::from_xyz(0.0, 0.0, 500.0), HairCore { near: near.clone(), far: None }, MeshMaterial3d(near.clone()))).id();
        app.world_mut().spawn((Eye, GlobalTransform::IDENTITY));
        let mut at = |z: f32| {
            app.world_mut().entity_mut(core).insert(GlobalTransform::from_xyz(0.0, 0.0, z));
            app.update();
            let drawn = app.world().get::<MeshMaterial3d<NifMaterial>>(core).unwrap().0.clone();
            let cut = app.world().resource::<Assets<NifMaterial>>().get(&drawn).unwrap().base.alpha_mode;
            (drawn, cut, app.world().resource::<Assets<NifMaterial>>().len())
        };
        assert_eq!(at(500.0), (near.clone(), AlphaMode::Mask(HAIR_MODEL_CUT), 1));
        let (far, cut, n) = at(1100.0);
        assert_eq!((cut, n), (AlphaMode::Mask(FAR_HAIR_CUT), 2));
        assert_eq!(at(980.0).0, far, "it stays a little longer");
        assert_eq!(at(900.0), (near.clone(), AlphaMode::Mask(HAIR_MODEL_CUT), 2));
        assert_eq!(at(5000.0), (far, AlphaMode::Mask(FAR_HAIR_CUT), 2), "one far material, made once");
    }

    #[test]
    fn a_material_from_elsewhere_is_left_alone() {
        let mut app = App::new();
        app.insert_resource(InUse(1000.0)).init_resource::<Assets<NifMaterial>>().add_systems(Update, swap_cores::<With<Eye>>);
        let (near, field) = {
            let mut m = app.world_mut().resource_mut::<Assets<NifMaterial>>();
            (m.add(hair()), m.add(hair()))
        };
        let core = app.world_mut().spawn((GlobalTransform::from_xyz(0.0, 0.0, 5000.0), HairCore { near, far: None }, MeshMaterial3d(field.clone()))).id();
        app.world_mut().spawn((Eye, GlobalTransform::IDENTITY));
        app.update();
        assert_eq!(app.world().get::<MeshMaterial3d<NifMaterial>>(core).unwrap().0, field);
    }

    #[test]
    fn the_layer_and_the_mouth_are_marked_and_the_core_is_not() {
        // Part 0: hair of two shapes, the first with a layer. Part 1: a mouth. Part 2: clothes with a layer.
        let mut world = World::new();
        let drawn: Vec<Entity> = (0..6).map(|_| world.spawn_empty().id()).collect();
        let spawned = SpawnedActor {
            root: drawn[0], nodes: Vec::new(), drawn: drawn.clone(), part_of: vec![0, 0, 0, 1, 2, 2], shape_of: vec![0, 0, 1, 0, 0, 0],
            unbound: 0, part_nodes: Vec::new(), hidden_wrappers: Vec::new(), rigid_roots: Vec::new(),
        };
        let (layer, plain) = (Some(Handle::default()), Handle::default());
        let part = |layers: Vec<Option<Handle<NifMaterial>>>| PartUse {
            part: std::sync::Arc::default(), materials: vec![plain.clone(); layers.len()], layers,
            shaped: Vec::new(), meshes: Vec::new(), hidden_shapes: Vec::new(), hidden_indices: Vec::new(),
            allow_partial_skin: false, by_ancestor: false, no_shadow: false,
        };
        let uses = [part(vec![layer.clone(), None]), part(vec![None]), part(vec![layer])];
        let kinds = [FarPart::Hair, FarPart::Mouth, FarPart::Keep];
        mark(&mut world.commands(), None, &spawned, &uses, |i| kinds[i]);
        world.flush();
        assert!(drawn.iter().all(|&e| world.get::<NearOnly>(e).is_none() && world.get::<HairCore>(e).is_none()), "off: nothing is marked");
        mark(&mut world.commands(), Some(800.0), &spawned, &uses, |i| kinds[i]);
        world.flush();
        let near: Vec<bool> = drawn.iter().map(|&e| world.get::<NearOnly>(e) == Some(&NearOnly(800.0))).collect();
        assert_eq!(near, [false, true, false, true, false, false]);
        let cores: Vec<bool> = drawn.iter().map(|&e| world.get::<HairCore>(e).is_some()).collect();
        assert_eq!(cores, [true, false, false, false, false, false], "a hair shape without a layer keeps its cut");
    }
}
