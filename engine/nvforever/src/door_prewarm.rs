//! Prepare the material pipelines of a staged interior *before* activation.
//!
//! PlaceLayered isolates the far side from the camera. Even though its meshes and
//! materials have been uploaded, normal Bevy specialization only sees a visible mesh.
//! Pass the prepared asset IDs to the same specializers, using the player's real view
//! keys. This never touches a visible list, draw phase, temporal history, or light.
//!
//! This is opportunistic: materials still arriving, a view-key change, and actors
//! appearing at the swap are handled by normal rendering. In particular this never
//! marks a destination seen or skips its readiness checks.
//!
//! `NVF_DOOR_FIRST_CUT=1` (off by default) reports a staged place once every pipeline asked
//! for here is made ([`Batch::made`]): nvf-play then cuts into it at its first visit instead
//! of holding black (`nvf_play::seamless::StagedPipelines`), and a door taken too early waits
//! for it with no black (`Crossing::patient`). A place with a mesh or material
//! that never arrived is not reported. A room's bounce light (rtgi_volume) is bound only
//! after the crossing and gives every main pipeline another key, so with the switch on both
//! kinds are asked for, once a view of this run has carried it ([`room_views`]) [observed:
//! 10 of the 17 pipelines the Prospector Saloon asked for after E were of that kind]. What this module does not ask for (its notes above) is
//! still missing in the first frames; from `seamless::fade::LATE_BLACK_FROM` pipelines on the
//! crossing turns black as any cut does [design].

use crate::place_layers::{PlaceLayered, PlaceSlots, Slot};
use bevy::{
    camera::visibility::{RenderLayers, VisibilityRange},
    ecs::query::QueryItem,
    light::NotShadowCaster,
    material::{
        key::{ErasedMaterialPipelineKey, ErasedMeshPipelineKey},
        MaterialProperties,
    },
    mesh::{skinning::SkinnedMesh, MeshVertexBufferLayoutRef},
    pbr::{
        alpha_mode_pipeline_key, nvf_drawn_in_main_opaque_pass, nvf_main_pass_phase, LightKeyCache, MeshPipelineKey as Key,
        PreparedMaterial, PrepassFragmentShader, PrepassVertexShader, ViewKeyCache, ViewKeyPrepassCache,
    },
    prelude::*,
    render::{
        erased_render_asset::ErasedRenderAssets,
        mesh::RenderMesh,
        render_asset::RenderAssets,
        render_resource::{CachedRenderPipelineId, PipelineCache},
        view::RetainedViewEntity,
        Extract, ExtractSchedule, Render, RenderApp, RenderSystems,
    },
};
use nvf_assets::NifMaterial;
use nvf_play::{
    seamless::{Phase, Staged, StagedPipelines},
    Location, PlayerCamera,
};
use std::{
    any::TypeId,
    collections::HashSet,
    sync::{Arc, Mutex},
};

pub struct DoorPrewarmPlugin;

// [design] Allow late uploads for a few frames after staging reports ready.
// Normal drawing will request any remaining variants on first use.
const READY_ATTEMPTS: u8 = 8;

// [design] The same where a place is reported once made: a door may wait for it, so what is
// still being uploaded is waited for longer.
const REPORT_ATTEMPTS: u8 = 240;

/// The render world's answer, shared with the main world: the staged place whose pipelines
/// are all made ([`Batch::made`]).
#[derive(Resource, Clone, Default)]
struct Made(Arc<Mutex<Option<Location>>>);

/// Hand the render world's answer to nvf-play.
fn publish(made: Res<Made>, mut out: ResMut<StagedPipelines>) {
    let now = made.0.lock().map_or(None, |m| *m);
    out.set_if_neq(StagedPipelines(now));
}

/// Say which staged place has its pipelines made, at the end of each render frame.
fn report(batch: Res<Batch>, cache: Res<PipelineCache>, made: Res<Made>) {
    let now = batch.made(|id| cache.get_render_pipeline(id).is_some());
    let Ok(mut said) = made.0.lock() else { return };
    if *said != now {
        if let Some(dest) = now {
            info!("door prewarm: {dest:?} has its {} pipelines made", batch.ids.len());
        }
        *said = now;
    }
}

/// Remember that a view of this run has carried a room's bounce light: the device and the
/// settings allow it, so the next room's views will too.
fn note_bounce(views: Res<ViewKeyCache>, mut batch: ResMut<Batch>) {
    if views.values().any(|key| key.contains(Key::NVF_RTGI_VOLUME)) {
        batch.bounce = true;
    }
}

impl Plugin for DoorPrewarmPlugin {
    fn build(&self, app: &mut App) {
        let first_cut = std::env::var("NVF_DOOR_FIRST_CUT").is_ok_and(|v| v == "1");
        let made = Made::default();
        if first_cut {
            info!("door prewarm: a first visit cuts once its pipelines are made (NVF_DOOR_FIRST_CUT=1)");
            app.insert_resource(made.clone()).init_resource::<StagedPipelines>().add_systems(PreUpdate, publish);
        }
        if let Some(render) = app.get_sub_app_mut(RenderApp) {
            render
                .insert_resource(Batch { reports: first_cut, ..default() })
                .add_systems(ExtractSchedule, collect)
                .add_systems(Render, submit.in_set(RenderSystems::Queue).run_if(has_work));
            if first_cut {
                render
                    .insert_resource(made)
                    .add_systems(Render, (report, note_bounce.run_if(|batch: Res<Batch>| !batch.bounce)).in_set(RenderSystems::Cleanup));
            }
        }
    }
}

#[derive(Clone, Copy, Hash, Eq, PartialEq)]
pub(crate) struct Shape {
    pub(crate) mesh: AssetId<Mesh>,
    pub(crate) material: AssetId<NifMaterial>,
    pub(crate) skinned: bool,
    pub(crate) dither: bool,
    pub(crate) shadow: bool,
}

#[derive(Resource, Default)]
struct Batch {
    target: Option<(Location, Slot, Entity)>,
    pending: Vec<Shape>,
    attempts: u8,
    complete: bool,
    submitted: HashSet<Shape>,
    /// The place is reported once made (`NVF_DOOR_FIRST_CUT`): [`REPORT_ATTEMPTS`].
    reports: bool,
    /// A view of this run has carried a room's bounce light ([`note_bounce`]).
    bounce: bool,
    /// The pipelines asked for this target.
    ids: HashSet<CachedRenderPipelineId>,
    /// A shape's mesh or material never arrived, or has no such pipeline: what it needs is
    /// not known.
    missed: bool,
}

fn target(stage: &Staged, slots: &PlaceSlots) -> Option<(Location, Slot)> {
    let place = stage.place.as_ref()?;
    let dest = place.link.dest;
    let slot = slots.staged?;
    (stage.on
        // A door taken too early waits for its pipelines with the place left still drawn.
        && (!stage.crossing() || stage.opening())
        && dest.interior.is_some()
        && !stage.seen.contains(&dest)
        && slot != Slot::A
        && slot != slots.current)
        .then_some((dest, slot))
}

type ShapeData = (
    &'static Mesh3d,
    &'static MeshMaterial3d<NifMaterial>,
    &'static InheritedVisibility,
    Has<SkinnedMesh>,
    Option<&'static VisibilityRange>,
    Has<NotShadowCaster>,
);

impl Batch {
    fn select(&mut self, next: Option<(Location, Slot, Entity)>) {
        if self.target != next {
            self.target = next;
            self.complete = false;
            self.attempts = 0;
            self.pending.clear();
            self.submitted.clear();
            self.ids.clear();
            self.missed = false;
        }
    }

    /// The target, once all its shapes are looked at and every pipeline they need is made
    /// (`ready`, the render world's cache).
    fn made(&self, ready: impl Fn(CachedRenderPipelineId) -> bool) -> Option<Location> {
        let whole = self.complete && self.pending.is_empty() && !self.missed && !self.ids.is_empty();
        self.target.filter(|_| whole && self.ids.iter().all(|&id| ready(id))).map(|(dest, ..)| dest)
    }

    fn finish_attempt(&mut self) {
        if self.complete {
            self.attempts = self.attempts.saturating_add(1);
            let most = if self.reports { REPORT_ATTEMPTS } else { READY_ATTEMPTS };
            if self.attempts >= most {
                self.missed |= !self.pending.is_empty();
                self.pending.clear();
            }
        }
    }

    fn add(&mut self, (mesh, material, visible, skinned, range, no_shadow): QueryItem<'_, '_, ShapeData>) {
        if !visible.get() {
            return;
        }
        let shape = Shape {
            mesh: mesh.id(),
            material: material.id(),
            skinned,
            dither: range.is_some_and(|r| !r.is_abrupt()),
            shadow: !no_shadow,
        };
        if self.submitted.insert(shape) {
            self.pending.push(shape);
        }
    }
}

/// Stream in small batches as each group of far-side shapes gets its slot.
/// Once physics and rendering report ready, catch any missing or changed shapes
/// in a single pass. There is no per-frame scan while idle.
#[allow(clippy::too_many_arguments)]
fn collect(
    stage: Extract<Option<Res<Staged>>>,
    slots: Extract<Option<Res<PlaceSlots>>>,
    cameras: Extract<Query<Entity, With<PlayerCamera>>>,
    loading: Extract<Option<Res<nvf_play::loading::Loading>>>,
    added: Extract<Query<(&PlaceLayered, ShapeData), Added<PlaceLayered>>>,
    shapes: Extract<Query<(&PlaceLayered, ShapeData)>>,
    player: Extract<Query<(&RenderLayers, ShapeData), Without<PlaceLayered>>>,
    mut batch: ResMut<Batch>,
) {
    let next = stage
        .as_deref()
        .filter(|_| !loading.as_deref().is_some_and(|l| l.active()))
        .zip(slots.as_deref())
        .and_then(|(s, slots)| target(s, slots))
        .and_then(|(dest, slot)| cameras.single().ok().map(|camera| (dest, slot, camera)));
    batch.select(next);
    let Some((dest, slot, _)) = next else { return };
    if batch.complete {
        return;
    }
    let ready = stage.as_deref().and_then(|s| s.place.as_ref()).is_some_and(|s| s.phase == Phase::Ready);
    if !ready {
        for (layer, data) in &added {
            if layer.0 == slot {
                batch.add(data);
            }
        }
        return;
    }
    for (layer, data) in &shapes {
        if layer.0 == slot {
            batch.add(data);
        }
    }
    // The player's visible equipment crosses with the camera and takes its indoor key.
    for (layers, data) in &player {
        if layers.iter().any(|layer| matches!(layer, crate::sky::ARMS_LAYER | crate::sky::BODY_LAYER)) {
            batch.add(data);
        }
    }
    batch.complete = true;
    info!("door prewarm: {dest:?} slot {slot:?}, {} mesh/material pairs", batch.submitted.len());
    batch.submitted.clear();
}

fn has_work(batch: Res<Batch>) -> bool {
    !batch.pending.is_empty()
}

pub(crate) struct Job {
    pub(crate) key: ErasedMaterialPipelineKey,
    pub(crate) layout: MeshVertexBufferLayoutRef,
    pub(crate) properties: Arc<MaterialProperties>,
    pub(crate) depth: bool,
}

impl Job {
    /// Whether the material has a specializer for this pass at all.
    fn can(&self) -> bool {
        if self.depth { self.properties.prepass_specialize.is_some() } else { self.properties.base_specialize.is_some() }
    }

    /// Ask the material's own specializer for the pipeline; the reason where there is none.
    pub(crate) fn ask(self, world: &mut World) -> Result<CachedRenderPipelineId, String> {
        let Job { key, layout, properties, depth } = self;
        if depth {
            let f = properties.prepass_specialize.ok_or("no depth pass")?;
            f(world, &key, &layout, &properties).map_err(|e| e.to_string())
        } else {
            let f = properties.base_specialize.ok_or("no main pass")?;
            f(world, key, &layout, &properties).map_err(|e| e.to_string())
        }
    }
}

/// The view keys a room is drawn with, from the player's now: as it is, and with the bounce
/// light where the room gets it a few frames after the crossing.
pub(crate) fn room_views(view: Key, bounce: bool) -> impl Iterator<Item = Key> {
    let lit = view | Key::NVF_RTGI_VOLUME;
    std::iter::once(view).chain((bounce && lit != view).then_some(lit))
}

/// Match bevy_pbr's forward, prepass and sun-shadow specialization for NIFs.
/// No lightmaps or morph targets are used by these meshes.
fn keys(shape: Shape, mesh: Key, material: &MaterialProperties, view: Key, prepass: Option<Key>, sun: bool) -> [Option<Key>; 3] {
    // physical_aerial::update_physical_aerial disables the outdoor perspective LUT in interiors.
    // Keeping this bit would prepare a different bind group layout for every color draw.
    keys_as(shape, mesh, material, material.alpha_mode, view - Key::NVF_AERIAL_LUT, prepass, sun)
}

/// [`keys`] in exactly this view, with the material's holes and blending as `alpha` has them.
pub(crate) fn keys_as(shape: Shape, mesh: Key, material: &MaterialProperties, alpha: AlphaMode, view: Key, prepass: Option<Key>, sun: bool) -> [Option<Key>; 3] {
    let mode = alpha_mode_pipeline_key(alpha, &Msaa::from_samples(view.msaa_samples()));
    let mut shared = mesh | mode;
    shared.set(Key::VISIBILITY_RANGE_DITHER, shape.dither);
    shared.set(Key::HAS_PREVIOUS_SKIN, shape.skinned && view.contains(Key::MOTION_VECTOR_PREPASS));
    let mut main = view | shared | material.mesh_pipeline_key_bits.downcast::<Key>();
    if !nvf_drawn_in_main_opaque_pass(nvf_main_pass_phase(
        alpha,
        material.render_phase_type,
        view.contains(Key::VIEW_TRANSMISSION_TEXTURE),
    )) {
        main.remove(Key::NVF_SURFACE_BUFFER);
    }
    let reads = material.get_shader(PrepassVertexShader).is_some() || material.get_shader(PrepassFragmentShader).is_some();
    let mut depth = Key::empty();
    depth.set(Key::PREPASS_READS_MATERIAL, reads);
    let opaque = matches!(alpha, AlphaMode::Opaque | AlphaMode::Mask(_) | AlphaMode::AlphaToCoverage);
    let pre = prepass
        .filter(|_| opaque && material.prepass_enabled && !material.reads_view_transmission_texture)
        .map(|v| v | shared | depth);
    let shadow = (sun && shape.shadow && material.shadows_enabled).then(|| {
        let mut key = mesh | depth | Key::DEPTH_PREPASS | Key::VIEW_PROJECTION_ORTHOGRAPHIC | Key::UNCLIPPED_DEPTH_ORTHO;
        key.set(Key::MAY_DISCARD, !matches!(alpha, AlphaMode::Opaque | AlphaMode::Multiply));
        key
    });
    [Some(main), pre, shadow]
}

/// The normal render path owns all decisions about what is actually drawn. Only
/// request unique specializations, never install speculative entity-to-pipeline IDs.
fn submit(world: &mut World) {
    world.resource_scope(|world, mut batch: Mut<Batch>| {
        let Some((_, _, camera)) = batch.target else { return };
        let view_id = RetainedViewEntity::new(camera.into(), None, 0);
        let Some(&view) = world.resource::<ViewKeyCache>().get(&view_id) else {
            batch.finish_attempt();
            return;
        };
        let prepass = world.resource::<ViewKeyPrepassCache>().get(&view_id).copied();
        let sun = world.resource::<LightKeyCache>().values().any(|k| k.contains(Key::VIEW_PROJECTION_ORTHOGRAPHIC));
        let meshes = world.resource::<RenderAssets<RenderMesh>>();
        let materials = world.resource::<ErasedRenderAssets<PreparedMaterial>>();
        let mut unique = HashSet::new();
        let mut jobs = Vec::new();
        let bounce = batch.bounce;
        batch.pending.retain(|&shape| {
            let Some(mesh) = meshes.get(shape.mesh) else { return true };
            let Some(mat) = materials.get(shape.material) else { return true };
            let mesh_key = Key::from_bits_retain(mesh.key_bits.bits());
            let all = room_views(view, bounce).flat_map(|view| keys(shape, mesh_key, &mat.properties, view, prepass, sun).into_iter().enumerate());
            for (pass, key) in all {
                let Some(key) = key else { continue };
                let depth = pass != 0;
                let key = ErasedMaterialPipelineKey {
                    type_id: TypeId::of::<NifMaterial>(),
                    mesh_key: ErasedMeshPipelineKey::new(key),
                    material_key: mat.properties.material_key.clone(),
                };
                if unique.insert((depth, key.clone(), mesh.layout.clone())) {
                    jobs.push(Job { key, layout: mesh.layout.clone(), properties: mat.properties.clone(), depth });
                }
            }
            false
        });
        batch.finish_attempt();
        let mut count = [0usize; 2];
        for job in jobs.into_iter().filter(Job::can) {
            let depth = job.depth;
            match job.ask(world) {
                Ok(id) => {
                    batch.ids.insert(id);
                    count[depth as usize] += 1;
                }
                Err(e) => {
                    batch.missed = true;
                    debug!("door prewarm: skipping unavailable specialization: {e}");
                }
            }
        }
        if count != [0, 0] {
            info!(
                "door prewarm: {} material, {} depth/shadow keys requested, {} pairs pending",
                count[0],
                count[1],
                batch.pending.len()
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use fnv_world::doorway::DoorFrame;
    use nvf_play::seamless::{DoorLink, StagedPlace, SwapMode};

    fn fixture() -> (Staged, PlaceSlots, DoorLink) {
        let frame = DoorFrame { origin: [0.0; 3], n: [0.0, 1.0], half_width: 48.0, height: 150.0 };
        let dest = Location { world: 1, interior: Some(2) };
        let link = DoorLink {
            door: 3,
            partner: 4,
            kind: fnv_sim::refs::LinkKind::ExteriorInterior,
            near: frame,
            far: frame,
            dest,
            cell: 2,
            arrival: ([0.0; 3], 0.0),
        };
        let place = Some(StagedPlace { link, phase: Phase::Ready, since: 0.0, away_since: None });
        let stage = Staged { on: true, place, ..default() };
        let slots = PlaceSlots { current: Slot::A, staged: Some(Slot::B) };
        (stage, slots, link)
    }

    #[test]
    fn prepare_an_unseen_interior_in_the_other_slot_during_staging() {
        let (mut stage, mut slots, link) = fixture();
        assert_eq!(target(&stage, &slots), Some((link.dest, Slot::B)));
        slots.current = Slot::B;
        assert_eq!(target(&stage, &slots), None);
        slots.staged = Some(Slot::C);
        assert_eq!(target(&stage, &slots), Some((link.dest, Slot::C)));
        stage.on = false;
        assert_eq!(target(&stage, &slots), None);
        stage.on = true;
        stage.seen.insert(link.dest);
        assert_eq!(target(&stage, &slots), None);
        stage.seen.clear();
        stage.place.as_mut().unwrap().phase = Phase::Loading;
        assert_eq!(target(&stage, &slots), Some((link.dest, Slot::C)));
        stage.place.as_mut().unwrap().phase = Phase::Ready;
        stage.place.as_mut().unwrap().link.dest.interior = None;
        assert_eq!(target(&stage, &slots), None);
        stage.place = None;
        assert_eq!(target(&stage, &slots), None);
    }

    #[test]
    fn a_prediction_is_not_a_rendered_frame() {
        let (mut stage, slots, link) = fixture();
        assert!(target(&stage, &slots).is_some());
        assert_eq!(stage.cross(link, 0.0), SwapMode::Held);
        assert_eq!(target(&stage, &slots), None);
        assert!(!stage.seen.contains(&link.dest));
    }

    #[test]
    fn a_door_waited_for_goes_on_being_prepared_until_its_swap() {
        let (mut stage, slots, link) = fixture();
        stage.patient = true;
        assert_eq!(stage.cross(link, 0.0), SwapMode::Cut);
        assert_eq!(target(&stage, &slots), Some((link.dest, Slot::B)));
        stage.crossing.as_mut().unwrap().swapped = Some(0.4);
        assert_eq!(target(&stage, &slots), None);
    }

    #[test]
    fn a_place_to_report_waits_longer_for_its_uploads() {
        let mut batch = Batch { reports: true, complete: true, ..default() };
        batch.pending.push(shape());
        for _ in 1..REPORT_ATTEMPTS {
            batch.finish_attempt();
        }
        assert!(!batch.pending.is_empty() && !batch.missed);
        batch.finish_attempt();
        assert!(batch.pending.is_empty() && batch.missed);
    }

    fn shape() -> Shape {
        Shape { mesh: default(), material: default(), skinned: true, dither: true, shadow: true }
    }

    #[test]
    fn changing_or_leaving_a_door_discards_the_previous_batch() {
        let (_, _, link) = fixture();
        let mut batch = Batch::default();
        let first = Some((link.dest, Slot::B, Entity::PLACEHOLDER));
        batch.select(first);
        batch.pending.push(shape());
        batch.submitted.insert(shape());
        batch.complete = true;
        batch.finish_attempt();
        batch.select(first);
        assert_eq!(batch.pending.len(), 1);
        assert_eq!(batch.attempts, 1);

        let other = Location { world: 1, interior: Some(5) };
        batch.select(Some((other, Slot::B, Entity::PLACEHOLDER)));
        assert!(batch.pending.is_empty() && batch.submitted.is_empty());
        assert!(!batch.complete);
        assert_eq!(batch.attempts, 0);
        batch.pending.push(shape());
        batch.select(None);
        assert!(batch.pending.is_empty());
    }

    #[test]
    fn a_place_is_made_once_whole_and_every_pipeline_is_ready() {
        let (_, _, link) = fixture();
        let id = CachedRenderPipelineId::INVALID;
        let batch = |complete, asked, missed| {
            let mut b = Batch { complete, missed, ..default() };
            b.target = Some((link.dest, Slot::B, Entity::PLACEHOLDER));
            b.ids.extend([id].into_iter().filter(|_| asked));
            b
        };
        assert_eq!(batch(true, true, false).made(|_| true), Some(link.dest));
        assert_eq!(batch(true, true, false).made(|_| false), None, "still compiling");
        assert_eq!(batch(false, true, false).made(|_| true), None, "still loading");
        assert_eq!(batch(true, false, false).made(|_| true), None, "nothing asked yet");
        assert_eq!(batch(true, true, true).made(|_| true), None, "a shape never arrived");
        let mut waiting = batch(true, true, false);
        waiting.pending.push(shape());
        assert_eq!(waiting.made(|_| true), None, "a shape still to look at");
        for _ in 0..READY_ATTEMPTS {
            waiting.finish_attempt();
        }
        assert!(waiting.pending.is_empty() && waiting.missed);
        assert_eq!(waiting.made(|_| true), None, "given up on it");
        waiting.select(None);
        assert!(waiting.ids.is_empty() && !waiting.missed);
    }

    #[test]
    fn missing_view_stops_retrying_only_after_staging_is_complete() {
        let (_, _, link) = fixture();
        let mut world = World::new();
        world.init_resource::<ViewKeyCache>();
        let mut batch = Batch::default();
        batch.select(Some((link.dest, Slot::B, Entity::PLACEHOLDER)));
        batch.pending.push(shape());
        world.insert_resource(batch);
        for _ in 0..READY_ATTEMPTS {
            submit(&mut world);
        }
        assert_eq!(world.resource::<Batch>().attempts, 0);
        world.resource_mut::<Batch>().complete = true;
        for _ in 1..READY_ATTEMPTS {
            submit(&mut world);
        }
        assert_eq!(world.resource::<Batch>().pending.len(), 1);
        submit(&mut world);
        assert!(world.resource::<Batch>().pending.is_empty());
    }

    #[test]
    fn hidden_and_duplicate_meshes_do_not_add_work() {
        let mesh = Mesh3d::default();
        let material = MeshMaterial3d::<NifMaterial>::default();
        let mut batch = Batch::default();
        batch.add((&mesh, &material, &InheritedVisibility::HIDDEN, false, None, false));
        assert!(batch.pending.is_empty());
        for _ in 0..2 {
            batch.add((&mesh, &material, &InheritedVisibility::VISIBLE, false, None, false));
        }
        assert_eq!(batch.pending.len(), 1);
        batch.add((&mesh, &material, &InheritedVisibility::VISIBLE, true, None, false));
        assert_eq!(batch.pending.len(), 2);
    }

    fn mat(alpha_mode: AlphaMode) -> MaterialProperties {
        MaterialProperties {
            alpha_mode,
            mesh_pipeline_key_bits: ErasedMeshPipelineKey::new(Key::NONE),
            prepass_enabled: true,
            shadows_enabled: true,
            ..default()
        }
    }

    #[test]
    fn masked_skin_uses_motion_in_the_camera_and_mask_in_all_three_passes() {
        let depth = Key::DEPTH_PREPASS | Key::MOTION_VECTOR_PREPASS;
        let view = depth | Key::NVF_SURFACE_BUFFER | Key::NVF_AERIAL_LUT;
        let [color, pre, sun] = keys(shape(), Key::NONE, &mat(AlphaMode::Mask(0.5)), view, Some(depth), true);
        for camera in [color.unwrap(), pre.unwrap()] {
            assert!(camera.contains(Key::MAY_DISCARD | Key::HAS_PREVIOUS_SKIN | Key::VISIBILITY_RANGE_DITHER));
        }
        assert!(color.unwrap().contains(Key::NVF_SURFACE_BUFFER));
        assert!(!color.unwrap().contains(Key::NVF_AERIAL_LUT));
        assert!(!pre.unwrap().contains(Key::NVF_SURFACE_BUFFER));
        assert!(sun.unwrap().contains(Key::MAY_DISCARD | Key::VIEW_PROJECTION_ORTHOGRAPHIC));
        assert!(!sun.unwrap().intersects(Key::HAS_PREVIOUS_SKIN | Key::VISIBILITY_RANGE_DITHER));
    }

    #[test]
    fn a_room_is_asked_for_with_its_bounce_light_too_where_the_run_has_it() {
        let outside = Key::DEPTH_PREPASS | Key::NVF_SURFACE_BUFFER;
        let lit = outside | Key::NVF_RTGI_VOLUME;
        assert_eq!(room_views(outside, false).collect::<Vec<_>>(), [outside]);
        assert_eq!(room_views(outside, true).collect::<Vec<_>>(), [outside, lit]);
        assert_eq!(room_views(lit, true).collect::<Vec<_>>(), [lit], "from another room: once");
        // The depth and shadow pipelines are the same with it.
        let of = |view| keys(shape(), Key::NONE, &mat(AlphaMode::Opaque), view, Some(Key::DEPTH_PREPASS), true);
        let ([a, pre_a, sun_a], [b, pre_b, sun_b]) = (of(outside), of(lit));
        assert!(a != b && pre_a == pre_b && sun_a == sun_b);
    }

    #[test]
    fn no_blended_depth_or_inactive_passes() {
        let view = Key::NVF_SURFACE_BUFFER;
        let [color, pre, sun] = keys(shape(), Key::NONE, &mat(AlphaMode::Blend), view, Some(Key::DEPTH_PREPASS), false);
        assert!(!color.unwrap().intersects(Key::NVF_SURFACE_BUFFER | Key::HAS_PREVIOUS_SKIN));
        assert_eq!((pre, sun), (None, None));
        let mut material = mat(AlphaMode::Opaque);
        material.prepass_enabled = false;
        material.shadows_enabled = false;
        let [_, pre, sun] = keys(shape(), Key::NONE, &material, view, Some(Key::DEPTH_PREPASS), true);
        assert_eq!((pre, sun), (None, None));
    }
}
