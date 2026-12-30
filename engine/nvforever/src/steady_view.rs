//! The arms and the weapon in view, steady far from the world's origin.
//!
//! A `GlobalTransform` is f32 from the origin, so far out it goes in steps: 0.008 units at
//! Goodsprings, 0.06 at 700,000 units. The arms are some 15 units from the eye, where a
//! step of 0.06 is several pixels, and each bone of a breathing pose rounds on its own: the
//! weapon trembled [observed: 1.8 px on average over a made-up map's far corner at 1080
//! lines, 0.07 px at the origin].
//!
//! [`steady_arms`] composes the rig a second time after Bevy's propagation, from the eye
//! instead of the origin, and writes on every node what its world place lost
//! ([`NvfPlaceRest`]). The renderer adds it back once it has subtracted the eye
//! (`engine/vendor/bevy_pbr/src/render/place_rest.rs`). The world places themselves stay as
//! they were, so whatever reads one (the muzzle, the casings, the lights, the shade light's
//! shadow map, the Pip-Boy's screen) gets the same as before [design]. Issue #8388 did the
//! same for the lens nodes' own places (docs/design/player-body.md).

use bevy::ecs::entity::EntityHashSet;
use bevy::math::Affine3A;
use bevy::pbr::NvfPlaceRest;
use bevy::prelude::*;

/// Roundings a node's world place can have had on the way down the rig. A place further
/// from the composed one was set by hand after the propagation, and is the right one.
const ROUNDINGS: f32 = 64.0;

/// A rest that can be seen in a picture, units ([`tell_rests`]).
const SEEN: f32 = 0.02;

/// The nodes' own and world places, and their children.
type Nodes<'w, 's> = (Query<'w, 's, (&'static Transform, &'static GlobalTransform)>, Query<'w, 's, &'static Children>);

/// Write the rests of the first-person rig in view, and take them off what has left it.
pub fn steady_arms(
    commands: Commands,
    body: Res<crate::player_body::PlayerBody>,
    nodes: Nodes,
    rests: Query<(Entity, &mut NvfPlaceRest)>,
    seen: Local<EntityHashSet>,
    stack: Local<Vec<(Entity, Affine3A)>>,
) {
    write_rests(body.arms_lens(), commands, nodes, rests, seen, stack);
}

/// Say once a run that world places near the view are so far off that it would show, and are
/// steadied.
pub fn tell_rests(rests: Query<&NvfPlaceRest>, mut told: Local<bool>) {
    if *told {
        return;
    }
    let most = rests.iter().map(|r| r.now.abs().max_element()).fold(0.0, f32::max);
    if most >= SEEN {
        *told = true;
        info!("steady view: {} nodes near the view are drawn from the eye; their world places are off by up to {most:.3} units", rests.iter().count());
    }
}

/// [`steady_arms`] for the rig under `lens`, the node at the eye.
fn write_rests(
    lens: Option<Entity>,
    mut commands: Commands,
    (places, children): Nodes,
    mut rests: Query<(Entity, &mut NvfPlaceRest)>,
    mut seen: Local<EntityHashSet>,
    mut stack: Local<Vec<(Entity, Affine3A)>>,
) {
    seen.clear();
    stack.clear();
    let mut eye = Vec3::ZERO;
    if let Some((lens, (at, world))) = lens.and_then(|e| Some((e, places.get(e).ok()?))) {
        // The camera stands at the same eye by this conversion, which is exact; the lens's
        // world place went through the root's rotation and may be a step off it.
        eye = nvf_play::space::to_bevy(at.translation.to_array());
        stack.push((lens, Affine3A { matrix3: world.affine().matrix3, ..Affine3A::IDENTITY }));
    }
    while let Some((node, composed)) = stack.pop() {
        let Ok((_, world)) = places.get(node) else { continue };
        let (from_eye, now) = rest(composed, world.affine(), eye);
        seen.insert(node);
        match rests.get_mut(node) {
            Ok((_, mut r)) => {
                let before = r.now;
                r.set_if_neq(NvfPlaceRest { now, before });
            }
            Err(_) => {
                commands.entity(node).try_insert(NvfPlaceRest { now, before: now });
            }
        }
        for &child in children.get(node).into_iter().flatten() {
            if let Ok((local, _)) = places.get(child) {
                stack.push((child, from_eye * local.compute_affine()));
            }
        }
    }
    for (e, _) in &rests {
        if !seen.contains(&e) {
            commands.entity(e).try_remove::<NvfPlaceRest>();
        }
    }
}

/// A node's place from the eye, given the one `composed` down the rig, and what its `world`
/// place lost of it.
fn rest(composed: Affine3A, world: Affine3A, eye: Vec3) -> (Affine3A, Vec3) {
    // Exact: the two are near each other.
    let rounded = Vec3::from(world.translation) - eye;
    let lost = Vec3::from(composed.translation) - rounded;
    let steps = world.translation.abs().max_element() * f32::EPSILON * ROUNDINGS;
    if lost.abs().max_element() > (steps + 1e-3).min(NvfPlaceRest::RANGE) {
        return (Affine3A { matrix3: world.matrix3, translation: rounded.into() }, Vec3::ZERO);
    }
    (composed, lost)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;
    use bevy::math::{DAffine3, DMat4, DQuat, DVec3};
    use bevy::transform::systems::{propagate_parent_transforms, sync_simple_transforms};

    /// A made-up eye in the far corner of a large map, in the game's axes.
    const FAR: Vec3 = Vec3::new(591_872.0, 722_944.0, 9_000.0);

    /// `World` (the game's axes under Bevy's), the lens at the eye and a chain of 14 bones
    /// some 15 units from it; also the chain.
    fn rig(world: &mut World, eye: Vec3) -> (Entity, Vec<Entity>) {
        let root = world.spawn(crate::world::game_to_bevy()).id();
        let lens = world.spawn((Transform::from_translation(eye).with_rotation(Quat::from_rotation_z(0.4)), ChildOf(root))).id();
        let mut bones = Vec::new();
        let mut parent = lens;
        for i in 0..14 {
            let at = if i == 0 { Vec3::new(3.1, 6.2, -9.3) } else { Vec3::new(0.7, 1.1, -0.3) };
            parent = world.spawn((Transform::from_translation(at), ChildOf(parent))).id();
            bones.push(parent);
        }
        (lens, bones)
    }

    /// Breathe: every bone a little further round at each step; the exact places from the eye.
    fn pose(world: &mut World, lens: Entity, bones: &[Entity], step: u32) -> Vec<DVec3> {
        let turn = |i: usize| (step as f32 * 0.37 + i as f32).sin() * 0.002;
        for (i, &b) in bones.iter().enumerate() {
            world.get_mut::<Transform>(b).unwrap().rotation = Quat::from_rotation_x(turn(i)) * Quat::from_rotation_z(0.05);
        }
        propagate(world);
        // The frame of the lens as the engine has it, without a place.
        let mut m = DAffine3::from_mat3(world.get::<GlobalTransform>(lens).unwrap().affine().matrix3.as_dmat3());
        bones
            .iter()
            .enumerate()
            .map(|(i, &b)| {
                let t = world.get::<Transform>(b).unwrap();
                let r = DQuat::from_rotation_x(f64::from(turn(i))) * DQuat::from_rotation_z(f64::from(0.05f32));
                m *= DAffine3::from_rotation_translation(r, t.translation.as_dvec3());
                m.translation
            })
            .collect()
    }

    fn propagate(world: &mut World) {
        world.run_system_once(sync_simple_transforms).unwrap();
        world.run_system_once(propagate_parent_transforms).unwrap();
    }

    fn write(world: &mut World, lens: Option<Entity>) {
        world
            .run_system_once(move |c: Commands, n: Nodes, r: Query<(Entity, &mut NvfPlaceRest)>, s: Local<EntityHashSet>, k: Local<Vec<(Entity, Affine3A)>>| {
                write_rests(lens, c, n, r, s, k)
            })
            .unwrap();
    }

    fn world() -> World {
        // The propagation runs on Bevy's thread pool, which an app would have started.
        bevy::tasks::ComputeTaskPool::get_or_init(bevy::tasks::TaskPool::default);
        let mut world = World::new();
        world.init_resource::<bevy::transform::StaticTransformOptimizations>();
        world
    }

    #[test]
    fn the_far_arms_are_placed_exactly_from_the_eye() {
        let mut world = world();
        let (lens, bones) = rig(&mut world, FAR);
        let eye = nvf_play::space::to_bevy(FAR.to_array());
        let (mut plain, mut steady) = (0.0f64, 0.0f64);
        for step in 0..60 {
            let exact = pose(&mut world, lens, &bones, step);
            write(&mut world, Some(lens));
            for (&b, exact) in bones.iter().zip(exact) {
                let from_eye = world.get::<GlobalTransform>(b).unwrap().translation() - eye;
                plain = plain.max((from_eye.as_dvec3() - exact).length());
                let rest = world.get::<NvfPlaceRest>(b).unwrap().now;
                steady = steady.max(((from_eye + rest).as_dvec3() - exact).length());
            }
        }
        // The world places alone are off by more than a step of f32, 0.0625 units there.
        assert!(plain > 0.06, "{plain}");
        assert!(steady < 1e-4, "{steady}");
    }

    #[test]
    fn a_still_pose_leaves_nothing_changed_and_the_last_frames_rest_follows() {
        let mut world = world();
        let (lens, bones) = rig(&mut world, FAR);
        let last = *bones.last().unwrap();
        pose(&mut world, lens, &bones, 1);
        write(&mut world, Some(lens));
        let first = *world.get::<NvfPlaceRest>(last).unwrap();
        assert_eq!(first.now, first.before);
        pose(&mut world, lens, &bones, 2);
        write(&mut world, Some(lens));
        let second = *world.get::<NvfPlaceRest>(last).unwrap();
        assert_eq!(second.before, first.now);
        write(&mut world, Some(lens));
        world.clear_trackers();
        write(&mut world, Some(lens));
        let still = world.entity(last).get_ref::<NvfPlaceRest>().unwrap();
        assert_eq!(*still, NvfPlaceRest { now: second.now, before: second.now });
        assert!(!still.is_changed(), "a still arm is not sent to the renderer again");
    }

    #[test]
    fn what_leaves_the_rig_loses_its_rest() {
        let mut world = world();
        let (lens, bones) = rig(&mut world, FAR);
        pose(&mut world, lens, &bones, 1);
        write(&mut world, Some(lens));
        let dropped = bones[10];
        world.entity_mut(dropped).remove::<ChildOf>();
        write(&mut world, Some(lens));
        assert!(world.get::<NvfPlaceRest>(bones[9]).is_some());
        for &b in &bones[10..] {
            assert!(world.get::<NvfPlaceRest>(b).is_none());
        }
        // No first-person rig at all.
        write(&mut world, None);
        assert!(world.get::<NvfPlaceRest>(bones[0]).is_none());
    }

    #[test]
    fn a_node_placed_by_hand_keeps_its_place() {
        let mut world = world();
        let (lens, bones) = rig(&mut world, FAR);
        pose(&mut world, lens, &bones, 1);
        let by_hand = GlobalTransform::from_translation(world.get::<GlobalTransform>(bones[13]).unwrap().translation() + Vec3::Y * 20.0);
        *world.get_mut::<GlobalTransform>(bones[13]).unwrap() = by_hand;
        write(&mut world, Some(lens));
        assert_eq!(world.get::<NvfPlaceRest>(bones[13]).unwrap().now, Vec3::ZERO);
    }

    // The renderer's side, `NvfPlaceRest` itself (engine/vendor/bevy_pbr).

    fn unpack(words: [u32; 3]) -> NvfPlaceRest {
        let part = |v: u32| (v as u16 as i16) as f32 / 32767.0 * NvfPlaceRest::RANGE;
        let [a, b, c] = words;
        NvfPlaceRest {
            now: Vec3::new(part(a), part(a >> 16), part(b)),
            before: Vec3::new(part(b >> 16), part(c), part(c >> 16)),
        }
    }

    #[test]
    fn a_packed_rest_comes_back_within_a_ten_thousandth() {
        let rest = NvfPlaceRest { now: Vec3::new(0.031, -0.0625, 1.9), before: Vec3::new(-1.7, 0.0, 0.0004) };
        let back = unpack(rest.pack());
        assert!(back.now.abs_diff_eq(rest.now, 1e-4) && back.before.abs_diff_eq(rest.before, 1e-4), "{back:?}");
        assert_eq!(NvfPlaceRest::default().pack(), [0; 3]);
        // Beyond the range it stops at the end instead of turning over.
        assert_eq!(unpack(NvfPlaceRest { now: Vec3::splat(9.0), before: Vec3::splat(-9.0) }.pack()).now, Vec3::splat(2.0));
    }

    #[test]
    fn a_joint_without_a_rest_has_the_plain_matrix() {
        let joint = Affine3A::from_rotation_translation(Quat::from_rotation_y(0.7), nvf_play::space::to_bevy(FAR.to_array()));
        let bind = Mat4::from_rotation_translation(Quat::from_rotation_z(0.3), Vec3::new(3.0, -40.0, 11.0)).inverse();
        assert_eq!(NvfPlaceRest::joint_matrix(joint, &bind, None), joint * bind);
        assert_eq!(NvfPlaceRest::joint_matrix(joint, &bind, None).row(3), Vec4::W);
    }

    #[test]
    fn a_joints_matrix_and_rest_place_a_far_vertex_exactly_from_the_eye() {
        let (eye, vertex) = (nvf_play::space::to_bevy(FAR.to_array()), Vec3::new(2.3, -38.1, 9.7));
        for i in 0..40 {
            // The joint some 15 units from the eye, moved a hundredth of a unit at a time.
            let at = DVec3::new(9.3 + f64::from(i) * 0.01, -11.7, 6.1);
            let turn = DQuat::from_rotation_y(0.7) * DQuat::from_rotation_x(0.2);
            let bind = DAffine3::from_rotation_translation(DQuat::from_rotation_z(0.3), DVec3::new(3.0, -40.0, 11.0)).inverse();
            let world = Affine3A::from_rotation_translation(turn.as_quat(), (eye.as_dvec3() + at).as_vec3());
            let rest = NvfPlaceRest { now: (at - (world.translation.as_dvec3() - eye.as_dvec3())).as_vec3(), ..Default::default() };
            let m = NvfPlaceRest::joint_matrix(world, &DMat4::from(bind).as_mat4(), Some(&rest));
            // As `skinning.wesl` `joint_from_eye` puts them together.
            let from_eye = (m.w_axis.truncate() - eye) + Vec3::new(m.x_axis.w, m.y_axis.w, m.z_axis.w);
            let got = m.x_axis.truncate() * vertex.x + m.y_axis.truncate() * vertex.y + m.z_axis.truncate() * vertex.z + from_eye;
            let want = (DAffine3::from_rotation_translation(turn, at) * bind).transform_point3(vertex.as_dvec3());
            assert!((got.as_dvec3() - want).length() < 1e-4, "step {i}: {got} against {want}");
        }
    }
}
