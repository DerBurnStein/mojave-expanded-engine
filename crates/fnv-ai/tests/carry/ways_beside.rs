//! Ways searched beside the game (`Ai::ways`): the walk is the same, only later.

use super::*;

/// Half a second of the game with the graph shared, as the engine has it.
fn half_a_second(s: &mut Sim, graph: &Arc<NavGraph>) {
    s.game.tick();
    s.ai.ways.run(graph);
    s.ai.update(&mut s.game, graph, 0.5);
}

/// Updates until nobody waits for a way, a little real time between them.
fn until_found(s: &mut Sim, graph: &Arc<NavGraph>) -> usize {
    for n in 0..2_000 {
        if n > 0 && !s.ai.ways.busy() {
            return n;
        }
        half_a_second(s, graph);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    panic!("the way never comes");
}

#[test]
fn an_actor_stands_until_its_way_is_found_and_walks_the_same_one() {
    let f = fixture();
    let mut plain = sim(&f, &[R_TRAVEL]);
    plain.run(31.0);
    let mut s = sim(&f, &[R_TRAVEL]);
    let graph = Arc::new(nav());
    s.ai.ways.switch_on(0);
    let from = s.feet(R_TRAVEL);
    half_a_second(&mut s, &graph);
    // On its way, but nothing is logged of a trip yet, and it stands.
    let agent = &s.ai.agents[&FormId(R_TRAVEL)];
    assert_eq!((agent.activity, agent.walker.follower.is_none(), agent.walker.moving), (Activity::Travelling, true, false));
    assert!(s.events(R_TRAVEL).iter().all(|e| !matches!(e, AiEvent::Trip { .. } | AiEvent::Arrived { .. } | AiEvent::Unreachable { .. })), "{:?}", s.events(R_TRAVEL));
    assert_eq!(s.game.package_held(FormId(R_TRAVEL)), Some("must reach location"));
    assert_eq!(s.feet(R_TRAVEL), from);
    until_found(&mut s, &graph);
    for _ in 0..62 {
        half_a_second(&mut s, &graph);
    }
    assert_eq!(s.events(R_TRAVEL), plain.events(R_TRAVEL));
    assert_eq!(s.feet(R_TRAVEL), plain.feet(R_TRAVEL));
    assert_eq!(s.ai.ways.counts.beside, 1);
}

#[test]
fn an_hour_waited_does_not_wait_for_a_way() {
    let f = fixture();
    let mut s = sim(&f, &[R_TRAVEL]);
    let graph = Arc::new(nav());
    s.ai.ways.switch_on(0);
    half_a_second(&mut s, &graph);
    assert!(s.ai.agents[&FormId(R_TRAVEL)].walker.follower.is_none());
    s.ai.pass_time(&mut s.game, &graph, 60.0, 0.5);
    assert_eq!(s.ai.agents[&FormId(R_TRAVEL)].activity, Activity::There);
    assert!(dist(s.feet(R_TRAVEL), [5250.0, 5250.0, 50.0]) < 5.0);
}

#[test]
fn an_actor_put_somewhere_else_while_it_waits_asks_anew_from_there() {
    let f = fixture();
    let mut s = sim(&f, &[R_TRAVEL]);
    let graph = Arc::new(nav());
    s.ai.ways.switch_on(0);
    half_a_second(&mut s, &graph);
    let a = s.ai.agents.get_mut(&FormId(R_TRAVEL)).unwrap();
    a.walker.feet = [300.0, 20.0, 0.0];
    until_found(&mut s, &graph);
    half_a_second(&mut s, &graph);
    let path = &s.ai.agents[&FormId(R_TRAVEL)].walker.follower.as_ref().expect("it walks").path;
    let start = path.legs[0].points[0];
    assert!(dist(start, [300.0, 20.0, 0.0]) < 5.0, "{start:?}");
}
