//! Path searches beside the game ([`crate::beside`]).

use super::*;
use crate::beside::{let_go, within, Answer, Ask, Ways};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn field() -> NavGraph {
    graph(&[(grid(1, [0.0, 0.0], 60, 60, 100.0, &[], flat), W)])
}

fn at(x: f32, y: f32) -> Place {
    Place { space: W, pos: [x, y, 0.0] }
}

fn ask(from: Place, to: Place) -> Ask {
    Ask { from, to, params: PathParams::default() }
}

/// Frames until nothing is searched any more; how often the graph was free at the start of one.
fn frames(ways: &mut Ways, graph: &mut Arc<NavGraph>) -> usize {
    let (since, mut free) = (Instant::now(), 0);
    while ways.busy() {
        assert!(since.elapsed() < Duration::from_secs(60), "the searches never end");
        free += usize::from(Arc::get_mut(graph).is_some());
        ways.run(graph);
        std::thread::sleep(Duration::from_millis(1));
    }
    free
}

#[test]
fn a_budget_on_the_spot_cuts_a_search_and_leaves_nothing_behind() {
    let g = field();
    let (from, to) = (at(50.0, 50.0), at(5900.0, 5900.0));
    let whole = g.find_path(from, to, &PathParams::default()).unwrap();
    assert!(whole.expanded > 40, "{}", whole.expanded);
    assert!(within(20, || g.find_path(from, to, &PathParams::default())).is_none());
    assert_eq!(within(whole.expanded + 1, || g.find_path(from, to, &PathParams::default())), Some(Ok(whole.clone())));
    assert_eq!(g.find_path(from, to, &PathParams::default()), Ok(whole), "no budget any more");
}

#[test]
fn off_or_held_every_way_is_found_at_once() {
    let mut graph = Arc::new(field());
    let long = ask(at(50.0, 50.0), at(5900.0, 5900.0));
    let whole = Answer::Found(graph.find_path(long.from, long.to, &long.params));
    let mut ways = Ways::default();
    assert_eq!(ways.find(&graph, long.clone()), whole);
    ways.switch_on(20);
    ways.hold(true);
    assert_eq!(ways.find(&graph, long.clone()), whole);
    assert!(!ways.busy());
    ways.hold(false);
    let Answer::Wait(number) = ways.find(&graph, long.clone()) else { panic!("a long way on the spot") };
    assert!(ways.still_waits(number, long.from));
    // Hours pass in one frame: whoever waits asks anew, and has it.
    ways.hold(true);
    assert!(!ways.still_waits(number, long.from));
    assert_eq!(ways.answer(&graph, number, long.from), None);
    assert_eq!(ways.find(&graph, long), whole);
    ways.hold(false);
    frames(&mut ways, &mut graph);
}

#[test]
fn a_long_way_comes_later_and_is_the_same_and_then_from_memory() {
    let mut graph = Arc::new(field());
    let mut ways = Ways::default();
    ways.switch_on(20);
    // A short one: at once.
    let short = ask(at(50.0, 50.0), at(250.0, 50.0));
    assert_eq!(ways.find(&graph, short.clone()), Answer::Found(graph.find_path(short.from, short.to, &short.params)));
    let long = ask(at(50.0, 50.0), at(5900.0, 5900.0));
    let Answer::Wait(number) = ways.find(&graph, long.clone()) else { panic!("a long way on the spot") };
    assert_eq!(ways.find(&graph, long.clone()), Answer::Wait(number), "asked for once");
    frames(&mut ways, &mut graph);
    let whole = Answer::Found(graph.find_path(long.from, long.to, &long.params));
    assert_eq!(ways.answer(&graph, number, long.from), Some(whole.clone()));
    // Somebody a step beside, and one a good way off.
    assert_eq!(ways.find(&graph, ask(at(80.0, 50.0), long.to)), whole);
    assert!(matches!(ways.find(&graph, ask(at(450.0, 50.0), long.to)), Answer::Wait(n) if n != number));
    assert_eq!(ways.answer(&graph, number, at(450.0, 50.0)), None, "put somewhere else meanwhile");
    assert_eq!((ways.counts.asked, ways.counts.on_the_spot, ways.counts.remembered, ways.counts.beside), (5, 1, 2, 1));
    frames(&mut ways, &mut graph);
}

#[test]
fn a_place_out_of_reach_is_said_beside_the_game_too() {
    let far = grid(2, [20_000.0, 0.0], 30, 30, 100.0, &[], flat);
    let mut graph = Arc::new(graph(&[(grid(1, [0.0, 0.0], 30, 30, 100.0, &[], flat), W), (far, W)]));
    let mut ways = Ways::default();
    ways.switch_on(0);
    // Areas tell it at once: nothing is searched. A goal off the mesh too.
    assert!(matches!(ways.find(&graph, ask(at(50.0, 50.0), at(20_050.0, 50.0))), Answer::Found(Err(PathError::Unreachable { .. }))));
    assert!(matches!(ways.find(&graph, ask(at(50.0, 50.0), at(9_000.0, 50.0))), Answer::Found(Err(PathError::NoTriangle { which: "goal", .. }))));
    // A search that runs into its own limit says so, and is not taken for one cut short.
    let tight = Ask { params: PathParams { max_expanded: 5, ..PathParams::default() }, ..ask(at(50.0, 50.0), at(2_900.0, 2_900.0)) };
    let Answer::Wait(number) = ways.find(&graph, tight.clone()) else { panic!("a long way on the spot") };
    frames(&mut ways, &mut graph);
    assert!(matches!(ways.answer(&graph, number, tight.from), Some(Answer::Found(Err(PathError::TooFar { .. })))));
}

#[test]
fn the_owner_of_the_graph_gets_it_between_the_searches_and_at_once_when_he_must() {
    let mut graph = Arc::new(field());
    let mut ways = Ways::default();
    ways.switch_on(0);
    let asks: Vec<Ask> = (0..10).map(|i| ask(at(50.0, 50.0 + 100.0 * i as f32), at(5900.0, 5900.0))).collect();
    let numbers: Vec<u64> = asks
        .iter()
        .map(|a| match ways.find(&graph, a.clone()) {
            Answer::Wait(n) => n,
            found => panic!("{found:?}"),
        })
        .collect();
    // Out of turn: whoever searches lets go, and the search is made again.
    ways.run(&graph);
    let_go(&graph);
    assert!(Arc::get_mut(&mut graph).is_some());
    // In turn: ten searches, three at a time, and a free frame before each start.
    assert!(frames(&mut ways, &mut graph) >= 3);
    for (a, n) in asks.iter().zip(&numbers) {
        assert_eq!(ways.answer(&graph, *n, a.from), Some(Answer::Found(graph.find_path(a.from, a.to, &a.params))));
    }
    // The ground changes: no answer holds.
    Arc::get_mut(&mut graph).unwrap().ways_changed();
    assert!(numbers.iter().zip(&asks).all(|(n, a)| ways.answer(&graph, *n, a.from).is_none()));
    assert!(matches!(ways.find(&graph, asks[0].clone()), Answer::Wait(n) if !numbers.contains(&n)));
    frames(&mut ways, &mut graph);
}
