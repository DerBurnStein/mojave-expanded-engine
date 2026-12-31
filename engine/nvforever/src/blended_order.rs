//! Blended things are drawn from back to front, also when they are equal (bevy#21739).
//!
//! The renderer sorts blended meshes by their distance. Neighbours in that list with the same
//! mesh and material shared one indirect draw, and the graphics card gave out the places in it
//! in whatever order its threads arrived: a shelf of equal bottles was blended in another
//! order from frame to frame, and flickered with the camera at rest. With
//! `NvfSortedInstanceDraws` in the render world (vendored bevy_render, engine/vendor/README.md
//! "Instance draws") each of them has an indirect draw of its own, as different meshes always
//! had. They stay together in one multi-draw call, and opaque and cut-out meshes are drawn as
//! before.
//!
//! Off by default: the test aid `NVF_BLENDED_ORDER=1` turns it on for a run.

use bevy::prelude::*;
use bevy::render::batching::gpu_preprocessing::NvfSortedInstanceDraws;
use bevy::render::RenderApp;

/// The test aid that turns it on (`1`).
pub const ENV: &str = "NVF_BLENDED_ORDER";

/// Whether the test aid's value turns it on: only `1` does.
fn wanted(aid: Option<&str>) -> bool {
    aid == Some("1")
}

/// Tells the render world, when the test aid asks for it (module notes).
pub struct BlendedOrderPlugin;

impl Plugin for BlendedOrderPlugin {
    fn build(&self, app: &mut App) {
        if !wanted(std::env::var(ENV).ok().as_deref()) {
            return;
        }
        let Some(render) = app.get_sub_app_mut(RenderApp) else { return };
        render.insert_resource(NvfSortedInstanceDraws);
        app.add_systems(Startup, || info!("blended order: one draw for each blended mesh ({ENV}=1)"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::core_pipeline::core_3d::{Transparent3d, TransparentSortingInfo3d};
    use bevy::ecs::system::lifetimeless::SRes;
    use bevy::ecs::system::{RunSystemOnce, SystemParamItem};
    use bevy::render::batching::gpu_preprocessing::{
        batch_and_prepare_sorted_render_phase, IndirectParametersBuffersSettings, IndirectParametersMetadata, PhaseBatchedInstanceBuffers, PhaseIndirectParametersBuffers, UntypedPhaseIndirectParametersBuffers,
    };
    use bevy::render::batching::{GetBatchData, GetFullBatchData};
    use bevy::render::render_phase::{DrawFunctionId, PhaseItem, PhaseItemExtraIndex, SortedPhaseItem, ViewSortedRenderPhases};
    use bevy::render::render_resource::{CachedRenderPipelineId, TextureFormat};
    use bevy::render::sync_world::MainEntity;
    use bevy::render::view::{ExtractedView, NoIndirectDrawing, RetainedViewEntity};
    use nonmax::NonMaxU32;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::ops::Range;

    /// What a made-up thing is drawn with; things alike in both are equal.
    #[derive(Clone, Copy, PartialEq)]
    struct Look {
        material: u32,
        mesh: u32,
    }

    /// Each thing's look, by its entity.
    #[derive(Resource, Default)]
    struct Shelf(HashMap<MainEntity, Look>);

    thread_local! {
        /// The indirect draws made in a frame: (place in the buffer, first instance).
        static DRAWS: RefCell<Vec<(u32, u32)>> = const { RefCell::new(Vec::new()) };
    }

    /// Batch data of the [`Shelf`]: equal looks may share a draw, equal materials a multi-draw.
    struct Glass;

    impl GetBatchData for Glass {
        type Param = SRes<Shelf>;
        type BatchCompareData = u32;
        type BatchSetCompareData = u32;
        type BufferData = Vec4;
        fn get_batch_data(_: &SystemParamItem<Self::Param>, _: (Entity, MainEntity)) -> Option<(Vec4, Option<(u32, u32)>)> {
            None
        }
    }

    impl GetFullBatchData for Glass {
        type BufferInputData = ();
        fn get_binned_batch_data(_: &SystemParamItem<Self::Param>, _: MainEntity) -> Option<Vec4> {
            None
        }
        fn get_index_and_compare_data(shelf: &SystemParamItem<Self::Param>, thing: MainEntity) -> Option<(NonMaxU32, Option<(u32, u32)>)> {
            let look = shelf.0.get(&thing)?;
            Some((NonMaxU32::ZERO, Some((look.material, look.mesh))))
        }
        fn get_binned_index(_: &SystemParamItem<Self::Param>, _: MainEntity) -> Option<NonMaxU32> {
            None
        }
        fn write_batch_indirect_parameters_metadata(indexed: bool, base_output_index: u32, _: Option<NonMaxU32>, buffers: &mut UntypedPhaseIndirectParametersBuffers, offset: u32) {
            assert!(indexed);
            buffers.indexed.set(offset, IndirectParametersMetadata { base_output_index, batch_set_index: !0, ..Default::default() });
            DRAWS.with_borrow_mut(|d| d.push((offset, base_output_index)));
        }
    }

    /// One multi-draw call, as the renderer makes it: its instances and its indirect draws
    /// (none when it draws directly).
    #[derive(Debug, PartialEq)]
    struct Call {
        instances: Range<u32>,
        draws: Option<Range<u32>>,
    }

    /// One view's blended meshes after the batching.
    struct Frame {
        /// How far from the back each thing of the sorted list stands.
        sorted: Vec<u32>,
        calls: Vec<Call>,
        /// The first instance of each indirect draw, by its place in the buffer.
        firsts: Vec<u32>,
    }

    /// Batches things of these looks, the first the farthest. They are queued in another order
    /// than they stand in, so that the sorting has work to do.
    fn batch(looks: &[Look], instance_draws: bool, direct: bool) -> Frame {
        let mut world = World::new();
        world.insert_resource(IndirectParametersBuffersSettings { allow_copies_from_indirect_parameter_buffers: false });
        world.init_resource::<PhaseIndirectParametersBuffers<Transparent3d>>();
        world.init_resource::<PhaseBatchedInstanceBuffers<Transparent3d, Vec4>>();
        world.init_resource::<ViewSortedRenderPhases<Transparent3d>>();
        world.init_resource::<Shelf>();
        if instance_draws {
            world.insert_resource(NvfSortedInstanceDraws);
        }
        let camera = MainEntity::from(world.spawn_empty().id());
        let view = RetainedViewEntity::new(camera, None, 0);
        let extracted = || ExtractedView {
            retained_view_entity: view,
            clip_from_view: Mat4::IDENTITY,
            world_from_view: GlobalTransform::IDENTITY,
            clip_from_world: None,
            target_format: TextureFormat::Rgba16Float,
            viewport: UVec4::new(0, 0, 64, 64),
            color_grading: Default::default(),
            invert_culling: false,
        };
        let seen_from = world.spawn(extracted()).id();
        if direct {
            world.entity_mut(seen_from).insert(NoIndirectDrawing);
        }

        let mut rows = HashMap::new();
        let mut queued: Vec<usize> = (0..looks.len()).collect();
        shuffle(&mut queued, 5);
        world.resource_mut::<ViewSortedRenderPhases<Transparent3d>>().prepare_for_new_frame(view);
        for row in queued {
            let thing = MainEntity::from(world.spawn_empty().id());
            rows.insert(thing, row as u32);
            world.resource_mut::<Shelf>().0.insert(thing, looks[row]);
            // The camera looks along -z: the first row is the farthest.
            let mesh_center = Vec3::new(0.0, 0.0, row as f32 - 1000.0);
            world.resource_mut::<ViewSortedRenderPhases<Transparent3d>>().get_mut(&view).unwrap().add_transient(Transparent3d {
                sorting_info: TransparentSortingInfo3d::Sorted { mesh_center, depth_bias: 0.0 },
                distance: 0.0,
                pipeline: CachedRenderPipelineId::INVALID,
                entity: (Entity::PLACEHOLDER, thing),
                draw_function: DrawFunctionId(0),
                batch_range: 0..1,
                extra_index: PhaseItemExtraIndex::None,
                indexed: true,
            });
        }
        let mut phases = world.resource_mut::<ViewSortedRenderPhases<Transparent3d>>();
        let items = &mut phases.get_mut(&view).unwrap().items;
        Transparent3d::recalculate_sort_keys(items, &extracted());
        Transparent3d::sort(items);

        DRAWS.with_borrow_mut(Vec::clear);
        world.run_system_once(batch_and_prepare_sorted_render_phase::<Transparent3d, Glass>).unwrap();

        let phases = world.resource::<ViewSortedRenderPhases<Transparent3d>>();
        let items: Vec<&Transparent3d> = phases[&view].items.values().collect();
        // The renderer goes on after the instances of each call.
        let (mut calls, mut i) = (Vec::new(), 0);
        while let Some(item) = items.get(i) {
            let instances = item.batch_range().clone();
            assert_eq!(instances.start as usize, i);
            i = instances.end as usize;
            let draws = match item.extra_index() {
                PhaseItemExtraIndex::IndirectParametersIndex { range, batch_set_index: None } => Some(range),
                PhaseItemExtraIndex::None => None,
                other => panic!("{other:?}"),
            };
            calls.push(Call { instances, draws });
        }
        let made = DRAWS.with_borrow(Clone::clone);
        assert!(made.iter().enumerate().all(|(i, d)| d.0 as usize == i), "each draw once, in order");
        Frame { sorted: items.iter().map(|i| rows[&i.main_entity()]).collect(), calls, firsts: made.iter().map(|d| d.1).collect() }
    }

    /// The things in the order the graphics card blends them in when its threads arrive in the
    /// order `arrival` (places in the sorted list) and the culling leaves the `seen` ones: what
    /// `mesh_preprocess.wesl` does with an indirect draw's `early_instance_count`.
    fn blended(frame: &Frame, arrival: &[usize], seen: impl Fn(usize) -> bool) -> Vec<u32> {
        let mut filled = vec![Vec::new(); frame.firsts.len()];
        for &thing in arrival.iter().filter(|&&i| seen(i)) {
            let draw = frame.firsts.partition_point(|&first| first as usize <= thing) - 1;
            filled[draw].push(frame.sorted[thing]);
        }
        frame.calls.iter().flat_map(|c| c.draws.clone().unwrap()).flat_map(|draw| filled[draw as usize].clone()).collect()
    }

    /// Fisher and Yates' shuffle with a small generator of its own: the same in every run.
    fn shuffle(list: &mut [usize], seed: u64) {
        let mut state = seed;
        for i in (1..list.len()).rev() {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            list.swap(i, (state >> 33) as usize % (i + 1));
        }
    }

    /// Ways in which the threads of a dispatch can arrive: in order, from the back, by groups of
    /// 64 with the last group first, and some mixed ones.
    fn arrivals(count: usize) -> Vec<Vec<usize>> {
        let in_order: Vec<usize> = (0..count).collect();
        let mut all = vec![in_order.clone(), in_order.iter().rev().copied().collect(), in_order.chunks(64).rev().flatten().copied().collect()];
        for seed in 1..6 {
            let mut mixed = in_order.clone();
            shuffle(&mut mixed, seed);
            all.push(mixed);
        }
        all
    }

    const BOTTLE: Look = Look { material: 1, mesh: 1 };

    fn four_in_turn(count: u32) -> Vec<Look> {
        (0..count).map(|i| Look { material: 1, mesh: i % 4 }).collect()
    }

    #[test]
    fn equal_things_are_blended_from_back_to_front_however_the_threads_arrive() {
        let frame = batch(&[BOTTLE; 240], true, false);
        let from_the_back: Vec<u32> = (0..240).collect();
        assert_eq!(frame.sorted, from_the_back, "the list is sorted");
        for arrival in arrivals(240) {
            assert_eq!(blended(&frame, &arrival, |_| true), from_the_back);
            let kept: Vec<u32> = from_the_back.iter().copied().filter(|i| i % 3 != 0).collect();
            assert_eq!(blended(&frame, &arrival, |i| i % 3 != 0), kept, "culled ones leave no gap in the order");
        }
        assert_eq!(frame.calls, [Call { instances: 0..240, draws: Some(0..240) }], "still one multi-draw call");
        assert_eq!(frame.firsts, from_the_back, "one draw each");
    }

    /// The fault itself, so that the test above is known to see it.
    #[test]
    fn without_it_equal_things_share_a_draw_and_follow_the_threads() {
        let frame = batch(&[BOTTLE; 240], false, false);
        assert_eq!(frame.calls, [Call { instances: 0..240, draws: Some(0..1) }]);
        let orders: Vec<_> = arrivals(240).iter().map(|a| blended(&frame, a, |_| true)).collect();
        assert_eq!(orders[0], frame.sorted, "threads in order happen to be right");
        assert!(orders[1..].iter().all(|o| *o != frame.sorted));
    }

    #[test]
    fn different_neighbours_are_batched_as_before() {
        let mut looks = four_in_turn(24);
        looks[12].material = 2;
        let (on, off) = (batch(&looks, true, false), batch(&looks, false, false));
        assert_eq!((&on.calls, &on.firsts), (&off.calls, &off.firsts));
        assert_eq!(on.calls.len(), 3, "another material still ends a multi-draw call");
    }

    #[test]
    fn direct_draws_stay_shared() {
        let (on, off) = (batch(&[BOTTLE; 24], true, true), batch(&[BOTTLE; 24], false, true));
        assert_eq!(on.calls, [Call { instances: 0..24, draws: None }]);
        assert_eq!((&on.calls, on.firsts.len()), (&off.calls, 0), "the processor gives the places");
    }

    #[test]
    fn only_a_one_turns_it_on() {
        assert!(wanted(Some("1")));
        assert!(![None, Some("0"), Some(""), Some("yes")].into_iter().any(wanted));
    }
}
