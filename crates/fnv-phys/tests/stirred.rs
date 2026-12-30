//! `PhysWorld::take_stirred`: walking only the references it names sees every pose that a
//! walk over all references sees.

use fnv_collide::{CollisionObject, Iso, Motion, Shape};
use fnv_phys::{PhysParams, PhysWorld, PreparedRef, RefPose};
use std::collections::BTreeMap;

const FIRST: u32 = 0x0100_0800;
const ID: [f32; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

fn cube() -> CollisionObject {
    CollisionObject {
        node: None,
        node_block: 0,
        node_transform: Iso::IDENTITY,
        body_transform: Iso::IDENTITY,
        motion: Motion::Dynamic,
        layer: 4,
        mass: 5.0,
        friction: 0.6,
        restitution: 0.1,
        shape: Shape::Box { half_extents: [6.0; 3] }.into(),
        shell: 0.0,
        material: None,
        wind: false,
    }
}

fn at(i: u32, position: [f32; 3]) -> RefPose {
    RefPose { form_id: FIRST + i, position, rotation: ID, scale: 1.0 }
}

type Poses = BTreeMap<u32, ([f32; 3], bool)>;

fn read(w: &PhysWorld, ids: impl IntoIterator<Item = u32>, into: &mut Poses) {
    for id in ids {
        match w.ref_bodies(id).first() {
            Some(b) => into.insert(id, (b.translation, b.sleeping)),
            None => into.remove(&id),
        };
    }
}

#[test]
fn walking_the_list_sees_what_walking_all_sees() {
    let mut w = PhysWorld::new(PhysParams::default());
    w.add_terrain((0, 0), &[0.0; 33 * 33]);
    assert!(w.take_stirred("test").is_none(), "the first time: walk them all");
    let place = |i: u32| [400.0 + (i % 12) as f32 * 40.0, 400.0 + (i / 12) as f32 * 40.0, 8.0];
    // Half of them asleep where they lie, half dropped, some onto others.
    for i in 0..96 {
        if i % 2 == 0 {
            let p = PreparedRef::new(&PhysParams::default(), &at(i, place(i)), &[cube()]).asleep();
            w.insert_ref(p);
        } else {
            let mut p = place(i);
            p[2] += (i % 5) as f32 * 30.0;
            if i % 7 == 0 {
                p[0] -= 40.0;
            }
            w.add_ref(&at(i, p), &[cube()]);
        }
    }
    let all: Vec<u32> = (0..100).map(|i| FIRST + i).collect();
    let (mut told, mut walked) = (Poses::new(), 0);
    let mut quiet = 0;
    for step in 0..1_200u32 {
        match step {
            300 => assert_eq!(w.lift_ref(FIRST + 10, 50.0), 1),
            // Struck from the side, so that it runs into sleepers.
            420 => assert!(w.push_ref(FIRST + 24, place(24), [4_000.0, 0.0, 0.0], 400.0).is_some()),
            // One taken out awake, one put in its place under a new number.
            430 => {
                w.lift_ref(FIRST + 30, 80.0);
                w.step();
                w.remove_ref(FIRST + 30);
                told.remove(&(FIRST + 30));
                w.add_ref(&at(97, place(30)), &[cube()]);
            }
            _ => {}
        }
        w.step();
        let stirred = w.take_stirred("test").expect("asked before");
        assert!(stirred.is_sorted(), "in order of form id");
        walked += stirred.len();
        quiet += usize::from(stirred.is_empty());
        read(&w, stirred, &mut told);
        let mut seen = Poses::new();
        read(&w, all.iter().copied(), &mut seen);
        // The sleepers nobody touched are never named: their pose is the one they began with.
        for (id, pose) in &seen {
            match told.get(id) {
                Some(t) => assert_eq!(t, pose, "step {step}, 0x{id:08X}"),
                None => assert_eq!((pose.0, pose.1), (at(id - FIRST, place(id - FIRST)).position, true), "step {step}, 0x{id:08X} never named"),
            }
        }
        assert!(told.keys().all(|id| seen.contains_key(id)), "step {step}");
    }
    assert!(quiet > 200, "all rest at the end, and then nothing is named ({quiet} quiet steps)");
    assert!(walked < 96 * 1_200 / 3, "{walked} bodies looked at in place of {}", 96 * 1_200);
}

#[test]
fn each_reader_has_its_own_list_from_the_first_time_it_asks() {
    let mut w = PhysWorld::new(PhysParams::default());
    w.add_terrain((0, 0), &[0.0; 33 * 33]);
    w.add_ref(&at(1, [500.0, 500.0, 60.0]), &[cube()]);
    w.step();
    assert_eq!(w.take_stirred("a"), None, "nothing was kept: walk them all");
    w.step();
    assert_eq!(w.take_stirred("b"), None, "a newcomer walks them all too");
    // Many steps later each still gets it, once, whoever asks first.
    for _ in 0..1_200 {
        w.step();
    }
    assert!(w.first_body(FIRST + 1).is_some_and(|b| b.sleeping), "at rest");
    for reader in ["b", "a"] {
        assert_eq!(w.take_stirred(reader), Some(vec![FIRST + 1]), "{reader}");
        assert_eq!(w.take_stirred(reader), Some(vec![]), "{reader}: taken once");
    }
    // Forgotten: as if it had never asked.
    w.forget_stirred("a");
    assert_eq!(w.take_stirred("a"), None);
    // A copy of the world keeps the lists.
    w.lift_ref(FIRST + 1, 40.0);
    let mut copy = w.snapshot();
    assert_eq!(copy.take_stirred("b"), Some(vec![FIRST + 1]));
    assert_eq!(w.take_stirred("b"), Some(vec![FIRST + 1]));
}

#[test]
fn a_body_put_somewhere_by_hand_is_named_before_the_next_step() {
    let mut w = PhysWorld::new(PhysParams::default());
    w.add_terrain((0, 0), &[0.0; 33 * 33]);
    for i in 1..=4 {
        let p = PreparedRef::new(&PhysParams::default(), &at(i, [400.0 + i as f32 * 60.0, 500.0, 8.0]), &[cube()]).asleep();
        w.insert_ref(p);
    }
    for _ in 0..60 {
        w.step();
    }
    w.take_stirred("test");
    assert_eq!(w.take_stirred("test"), Some(vec![]), "all asleep");
    // Put there asleep, as a pose another game owns.
    assert!(w.place_ref_body(FIRST + 2, [700.0, 700.0, 8.0], &ID));
    assert_eq!(w.take_stirred("test"), Some(vec![FIRST + 2]));
    // Lifted, and pushed: awake, but no step has been taken yet.
    assert_eq!(w.lift_ref(FIRST + 3, 20.0), 1);
    assert_eq!(w.take_stirred("test"), Some(vec![FIRST + 3]));
    assert!(w.push_ref(FIRST + 4, [640.0, 500.0, 8.0], [500.0, 0.0, 0.0], 100.0).is_some());
    assert!(w.take_stirred("test").is_some_and(|s| s.contains(&(FIRST + 4))));
}
