//! Actors updated less often (`fnv_ai::spared`): a setting, off; who it is for, what it
//! leaves alone.

use super::*;
use fnv_ai::spared::Sparing;
use fnv_game::importance::Limits;

const FRAME: f32 = 0.05;
/// Nobody gets everything for its place alone.
const NOBODY: Limits = Limits { near: 0.0, most: 0, keep: 0, hold: 0.0 };
const PEOPLE: [u32; 7] = [R_TRAVEL, R_IN, R_PATROL, R_SB_ALL, R_SB_WANDER, R_SB_NOTHING, R_TO_CHAIR];

/// The usual sim in short frames, the player in cell C.
fn scene<'a>(f: &'a Fixture, actors: &[u32], limits: Option<Limits>) -> Sim<'a> {
    let mut s = sim(f, actors);
    let world = World::new(&f.forms, &f.refs, SimConfig::default());
    s.game = fnv_extender::new_game(&f.data, world, GameConfig { strict: true, frame_seconds: FRAME.into(), package_interval: Some(10.0), ..GameConfig::default() });
    s.game.set_actor_place(FormId::PLAYER_REF, Some(FormId(CELL_C)), [10900.0, 10900.0, 0.0], 0.0).unwrap();
    s.ai.spared = limits.map(Sparing::new);
    s
}

fn frames(s: &mut Sim, seconds: f64) {
    for _ in 0..(seconds / f64::from(FRAME)).round() as usize {
        s.game.tick();
        s.ai.update(&mut s.game, &s.nav, FRAME);
    }
}

#[test]
fn without_the_setting_or_with_everybody_important_nothing_is_left_out() {
    let f = fixture();
    let told = |limits| {
        let mut s = scene(&f, &PEOPLE, limits);
        frames(&mut s, 60.0);
        assert_eq!(s.ai.process_stats.spared, 0);
        PEOPLE.map(|p| (format!("{:?}", s.events(p)), s.feet(p)))
    };
    let off = told(None);
    assert_eq!(told(Some(Limits::default())), off);
    // Where the player is not known, nobody is spared either.
    let mut s = sim(&f, &PEOPLE);
    s.ai.spared = Some(Sparing::new(NOBODY));
    s.run(20.0);
    assert_eq!(s.ai.process_stats.spared, 0);
}

#[test]
fn the_spared_do_the_same_and_end_at_the_same_places() {
    let f = fixture();
    let people = [R_TRAVEL, R_IN, R_PATROL, R_SB_NOTHING, R_TO_CHAIR];
    let end = |limits| {
        let mut s = scene(&f, &people, limits);
        frames(&mut s, 90.0);
        let kinds = people.map(|p| s.events(p).iter().map(|e| std::mem::discriminant(*e)).collect::<Vec<_>>());
        let ends = people.map(|p| {
            let a = &s.ai.agents[&FormId(p)];
            (a.activity.clone(), a.using, s.feet(p))
        });
        (kinds, ends, s.ai.process_stats.spared)
    };
    let (full, spared) = (end(None), end(Some(NOBODY)));
    assert_eq!(spared.0, full.0);
    for (a, b) in spared.1.iter().zip(&full.1) {
        assert_eq!((&a.0, a.1), (&b.0, b.1));
        assert!(dist(a.2, b.2) < 1.0, "{:?} and {:?}", a.2, b.2);
    }
    // Five people, 1,800 frames, most of them standing at their place for most of the time.
    assert_eq!(full.2, 0);
    assert!(spared.2 > 3_000, "{} updates left out", spared.2);
}

#[test]
fn one_that_stands_far_off_is_updated_five_times_a_second_and_a_companion_always() {
    let f = fixture();
    let mut s = scene(&f, &[R_SB_NOTHING], Some(NOBODY));
    frames(&mut s, 5.0);
    let before = s.ai.process_stats.spared;
    frames(&mut s, 10.0);
    // 200 frames of 0.05 s, one update in 0.2 s.
    let left_out = s.ai.process_stats.spared - before;
    assert!((148..=152).contains(&left_out), "{left_out}");

    s.game.extra.entry(FormId(R_SB_NOTHING)).or_default().teammate = true;
    frames(&mut s, 1.0);
    let before = s.ai.process_stats.spared;
    frames(&mut s, 5.0);
    assert_eq!(s.ai.process_stats.spared, before);
    assert_eq!(s.ai.spared.as_ref().unwrap().count(), 0);
}

#[test]
fn another_package_is_taken_up_in_the_next_frame() {
    let f = fixture();
    let actor = FormId(R_SB_NOTHING);
    let mut s = scene(&f, &[R_SB_NOTHING], Some(NOBODY));
    // At any moment of its period.
    for n in 0..6 {
        frames(&mut s, 5.0 + f64::from(n) * f64::from(FRAME));
        let e = s.game.extra.entry(actor).or_default();
        let next = if e.current_package == Some(FormId(P_SB_NOTHING)) { P_TO_CHAIR } else { P_SB_NOTHING };
        e.current_package = Some(FormId(next));
        let told = s.ai.events.len();
        s.ai.update(&mut s.game, &s.nav, FRAME);
        let new = &s.ai.events[told..];
        assert!(new.iter().any(|e| matches!(e.event, AiEvent::Package { package: Some(p) } if p.0 == next)), "{n}: {new:?}");
    }
}
