//! Actors kept apart from each other [design; owner 2026-10-15: NPCs walked through each
//! other and two would take the same spot and end up inside each other].
//!
//! Where the character controller walks an actor it stops at the others' blocks
//! (`nvf_play::blocking`), but the navmesh walker ([`fnv_nav::Walker`]) meets nobody: it
//! walks the last stretch to every place, everything away from the player, and an actor
//! the controller gave up on. So after each update ([`Ai::keep_apart`]) two living actors
//! standing or walking closer than their widths ([`Body::radius`]: [`RADIUS`], or a
//! wide creature's own, [`width`]) are moved apart, at no more than
//! [`SPEED`], along the navmesh: each goes half the way, or all of it when the other may
//! not be moved (walked by physics, rooted). Actors on furniture are left out: seats
//! stand close together. An actor near the end of its path that touches another counts
//! as arrived ([`ARRIVE_BESIDE`]) and stands beside it, instead of walking on the spot
//! towards a place that is taken.
//!
//! How the original keeps actors apart is not captured [hypothesis: a character
//! controller per actor, physics.md §6.8]; nothing here depends on it.
//!
//! A creature as wide as a radscorpion is kept apart at its own width, the one its
//! block has where the character controller walks it (`nvf_play::blocking::walking_radius`,
//! the scaled skeleton BBX half-width) [design, #2535: with [`RADIUS`] for everyone, a
//! radscorpion pair that had stopped, or was walked on the navmesh, closed to 7–39 units
//! between their feet, physics.md §6.8]. The owner passes those widths to
//! [`Ai::keep_apart`]; an actor without one keeps [`RADIUS`].

use crate::carry::{Activity, Ai};
use fnv_game::game::Game;
use fnv_nav::{NavGraph, Space};
use fnv_sim::FormId;
use std::collections::{HashMap, HashSet};

/// An actor's radius for keeping apart, game units [design: about the player's 22 less a
/// little, so people standing in a queue or talking may come close].
pub const RADIUS: f32 = 18.0;
/// The most an actor is moved aside, game units per second [design: about a walk].
pub const SPEED: f32 = 80.0;
/// An actor this close to the end of its path (beyond touching) that touches another
/// counts as arrived, game units [design].
pub const ARRIVE_BESIDE: f32 = 2.0 * RADIUS + 16.0;

/// One actor as the rule sees it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Body {
    pub id: u32,
    pub space: Space,
    pub feet: [f32; 3],
    /// May be moved here (else only others are moved away from it).
    pub movable: bool,
    /// How wide it is kept, game units ([`width`]).
    pub radius: f32,
}

/// The radius an actor is kept apart at: [`RADIUS`], or `wide` (a creature's own width,
/// see the module) when that is larger [design, #2535].
pub fn width(wide: Option<f32>) -> f32 {
    wide.filter(|r| r.is_finite()).map_or(RADIUS, |r| r.max(RADIUS))
}

/// The horizontal move of each body (same order) that takes overlapping bodies apart in
/// a step of `dt` seconds, and for each body whether it touched another.
pub fn separate(bodies: &[Body], dt: f32) -> (Vec<[f32; 2]>, Vec<bool>) {
    push_pairs(bodies, dt, &close_pairs(bodies))
}

/// The pairs of `bodies` that may overlap, as places in it, the lower first, and in the
/// order two nested loops meet them: the pushes on one body are added up, so their order is
/// part of the result.
///
/// The bodies of each space are swept from west to east, and each is compared with the ones
/// after it only as far as it could touch the widest of all. So the work grows with how many
/// stand near each other and not with the square of every actor the AI knows, most of whom
/// are somewhere else.
fn close_pairs(bodies: &[Body]) -> Vec<(u32, u32)> {
    let count = bodies.len() as u32;
    // Nothing is east or west of a place that is not a number: every pair is looked at.
    if bodies.iter().any(|b| b.feet[0].is_nan()) {
        probe::separated(bodies.len(), bodies.len() * (bodies.len() - 1) / 2);
        return (0..count).flat_map(|i| (i + 1..count).map(move |j| (i, j))).collect();
    }
    let widest = bodies.iter().fold(0.0f32, |w, b| w.max(b.radius));
    let mut order: Vec<u32> = (0..count).collect();
    order.sort_unstable_by(|&i, &j| {
        let (a, b) = (&bodies[i as usize], &bodies[j as usize]);
        a.space.cmp(&b.space).then(a.feet[0].total_cmp(&b.feet[0]))
    });
    let (mut pairs, mut looked) = (Vec::new(), 0);
    for (n, &i) in order.iter().enumerate() {
        let a = &bodies[i as usize];
        for &j in &order[n + 1..] {
            let b = &bodies[j as usize];
            if b.space != a.space || b.feet[0] - a.feet[0] >= a.radius + widest {
                break;
            }
            looked += 1;
            if (b.feet[1] - a.feet[1]).abs() >= a.radius + b.radius {
                continue;
            }
            pairs.push((i.min(j), i.max(j)));
        }
    }
    probe::separated(bodies.len(), looked);
    pairs.sort_unstable();
    pairs
}

/// [`separate`] for these pairs only.
fn push_pairs(bodies: &[Body], dt: f32, pairs: &[(u32, u32)]) -> (Vec<[f32; 2]>, Vec<bool>) {
    let mut moves = vec![[0.0f32; 2]; bodies.len()];
    let mut touched = vec![false; bodies.len()];
    let most = SPEED * dt;
    for &(i, j) in pairs {
        let (i, j) = (i as usize, j as usize);
        let (a, b) = (&bodies[i], &bodies[j]);
        // The two widths together: twice [`RADIUS`] for two people.
        let diameter = a.radius + b.radius;
        // Different floors of one space are not in each other's way.
        if a.space != b.space || (a.feet[2] - b.feet[2]).abs() > 100.0 {
            continue;
        }
        let d = [a.feet[0] - b.feet[0], a.feet[1] - b.feet[1]];
        if d[0].abs() >= diameter || d[1].abs() >= diameter {
            continue;
        }
        let dist_sq = d[0] * d[0] + d[1] * d[1];
        if dist_sq >= diameter * diameter {
            continue;
        }
        let dist = dist_sq.sqrt();
        let overlap = diameter - dist;
        touched[i] = true;
        touched[j] = true;
        let (share_a, share_b) = match (a.movable, b.movable) {
            (true, true) => (0.5, 0.5),
            (true, false) => (1.0, 0.0),
            (false, true) => (0.0, 1.0),
            (false, false) => continue,
        };
        // Standing on the same point: a way apart that depends on who they are only.
        let n = if dist > 1e-3 {
            [d[0] / dist, d[1] / dist]
        } else {
            let angle = ((a.id ^ b.id) % 360) as f32 * std::f32::consts::PI / 180.0;
            [angle.cos(), angle.sin()]
        };
        let (ga, gb) = ((overlap * share_a).min(most), (overlap * share_b).min(most));
        moves[i] = [moves[i][0] + n[0] * ga, moves[i][1] + n[1] * ga];
        moves[j] = [moves[j][0] - n[0] * gb, moves[j][1] - n[1] * gb];
    }
    // Several pushes on one body add up to no more than a step.
    for m in &mut moves {
        let len = m[0].hypot(m[1]);
        if len > most {
            *m = [m[0] / len * most, m[1] / len * most];
        }
    }
    (moves, touched)
}

/// Separation passes ([`Ai::keep_apart`]) since [`probe::enable`], for attributing their
/// cost (diagnostics only: never read by the AI; a reader takes differences between two
/// reads). Nothing is counted until it is enabled.
pub mod probe {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

    static ON: AtomicBool = AtomicBool::new(false);
    static PASSES: AtomicU64 = AtomicU64::new(0);
    static BODIES: AtomicU64 = AtomicU64::new(0);
    static PAIRS: AtomicU64 = AtomicU64::new(0);

    /// A pass over `n` bodies that looked at `pairs` pairs of them.
    pub(crate) fn separated(n: usize, pairs: usize) {
        if !ON.load(Relaxed) {
            return;
        }
        PASSES.fetch_add(1, Relaxed);
        BODIES.fetch_add(n as u64, Relaxed);
        PAIRS.fetch_add(pairs as u64, Relaxed);
    }

    /// Count from now on (the engine's `NVF_PLAY_TEST_PROFILE_COUNTS`).
    pub fn enable() {
        ON.store(true, Relaxed);
    }

    /// (passes, bodies, pairs) so far.
    pub fn separations() -> (u64, u64, u64) {
        (PASSES.load(Relaxed), BODIES.load(Relaxed), PAIRS.load(Relaxed))
    }
}

impl Ai {
    /// Move apart the actors that stand or walk inside each other (see the module).
    /// `fixed`: actors whose position another system decides this frame (the character
    /// controller's, those on or getting off furniture); they are kept clear of but not
    /// moved. Actors with ACBS Not Pushable are kept clear of but not moved either
    /// [documented: GECK wiki, Animation Tab]. A moved actor's new place is the game's too
    /// (`Game::set_actor_place`): one standing still is not walked, so nothing else would
    /// tell GetPos, trigger volumes or a save where it was pushed to (#7377). Returns how
    /// many actors were moved. `widths`: the actors wider than [`RADIUS`] and how wide
    /// ([`width`]); the others keep [`RADIUS`].
    pub fn keep_apart(&mut self, game: &mut Game, nav: &NavGraph, dt: f32, fixed: &HashSet<u32>, widths: &HashMap<u32, f32>) -> usize {
        if !self.cfg.keep_apart || dt <= 0.0 {
            return 0;
        }
        let bodies: Vec<Body> = self
            .agents
            .iter()
            .filter(|(id, a)| a.using.is_none() && game.present(**id) && !game.extra.get(*id).is_some_and(|e| e.dead))
            .map(|(id, a)| Body { id: id.0, space: a.walker.space, feet: a.walker.feet, movable: !a.rooted && !fixed.contains(&id.0) && !game.in_player_conversation(*id) && !game.not_pushable(*id), radius: width(widths.get(&id.0).copied()) })
            .collect();
        let (moves, touched) = separate(&bodies, dt);
        let mut moved = 0;
        for ((b, m), t) in bodies.iter().zip(moves).zip(touched) {
            let a = self.agents.get_mut(&FormId(b.id)).expect("listed");
            if t && a.activity == Activity::Travelling {
                // Near the end of its path and touching someone: arrived, beside them. A
                // wide creature touches further out: the reach grows by its own extra
                // width on both sides, as two of a kind touch [design, #2535].
                if let Some(f) = a.walker.follower.as_mut() {
                    let last = f.path.legs.len().checked_sub(1);
                    if let Some(leg) = last.filter(|&l| f.leg == l && f.path.legs[l].door.is_none()).map(|l| &f.path.legs[l]) {
                        let end = leg.points.last().copied().unwrap_or(b.feet);
                        if (end[0] - b.feet[0]).hypot(end[1] - b.feet[1]) < ARRIVE_BESIDE + 2.0 * (b.radius - RADIUS) {
                            f.next = leg.points.len();
                        }
                    }
                }
            }
            if m == [0.0, 0.0] {
                continue;
            }
            let to = [b.feet[0] + m[0], b.feet[1] + m[1], b.feet[2]];
            // Only onto the navmesh: a wall or a ledge keeps the actor where it is.
            if let Some(tri) = nav.locate(b.space, to, 64.0) {
                a.walker.feet = [to[0], to[1], nav.height_on(tri, to[0], to[1])];
                a.walker.tri = tri;
                let place = fnv_nav::Place { space: b.space, pos: a.walker.feet };
                let cell = crate::goal::cell_of_place(game.world.placed, &place);
                let _ = game.set_actor_place(FormId(b.id), cell, a.walker.feet, a.walker.heading);
                moved += 1;
            }
        }
        moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;
    const HERE: Space = Space::Interior(1);

    fn body(id: u32, x: f32, y: f32, movable: bool) -> Body {
        Body { id, space: HERE, feet: [x, y, 0.0], movable, radius: RADIUS }
    }

    /// Run the rule for `steps` steps; the bodies' positions after.
    fn run(mut bodies: Vec<Body>, steps: usize) -> Vec<Body> {
        for _ in 0..steps {
            let (moves, _) = separate(&bodies, DT);
            for (b, m) in bodies.iter_mut().zip(moves) {
                b.feet = [b.feet[0] + m[0], b.feet[1] + m[1], b.feet[2]];
            }
        }
        bodies
    }

    fn gap(a: &Body, b: &Body) -> f32 {
        (a.feet[0] - b.feet[0]).hypot(a.feet[1] - b.feet[1])
    }

    #[test]
    fn two_on_one_spot_end_up_touching_side_by_side() {
        let b = run(vec![body(0x10, 0.0, 0.0, true), body(0x11, 0.0, 0.0, true)], 60);
        assert!((gap(&b[0], &b[1]) - 2.0 * RADIUS).abs() < 0.5, "{}", gap(&b[0], &b[1]));
        // Each went half the way.
        assert!((b[0].feet[0].hypot(b[0].feet[1]) - RADIUS).abs() < 0.5);
    }

    #[test]
    fn apart_already_nothing_moves() {
        let (moves, touched) = separate(&[body(1, 0.0, 0.0, true), body(2, 2.0 * RADIUS + 1.0, 0.0, true)], DT);
        assert_eq!(moves, vec![[0.0, 0.0]; 2]);
        assert_eq!(touched, vec![false; 2]);
    }

    #[test]
    fn one_that_may_not_move_pushes_the_other_all_the_way() {
        let b = run(vec![body(1, 0.0, 0.0, false), body(2, 10.0, 0.0, true)], 60);
        assert_eq!(b[0].feet, [0.0, 0.0, 0.0]);
        assert!((b[1].feet[0] - 2.0 * RADIUS).abs() < 0.5 && b[1].feet[1].abs() < 1e-4);
    }

    #[test]
    fn moved_aside_at_a_walk_not_at_once() {
        let (moves, _) = separate(&[body(1, 0.0, 0.0, true), body(2, 0.0, 0.0, true)], DT);
        for m in moves {
            assert!(m[0].hypot(m[1]) <= SPEED * DT + 1e-4);
        }
    }

    #[test]
    fn other_floors_and_spaces_are_not_in_the_way() {
        let mut up = body(2, 0.0, 0.0, true);
        up.feet[2] = 200.0;
        let mut other = body(3, 0.0, 0.0, true);
        other.space = Space::Interior(2);
        let (moves, touched) = separate(&[body(1, 0.0, 0.0, true), up, other], DT);
        assert_eq!(moves, vec![[0.0, 0.0]; 3]);
        assert_eq!(touched, vec![false; 3]);
    }

    /// The Radscorpion (BBX half-width 70.56 × scale 0.6) and the Giant Radscorpion (× 1.0),
    /// as `nvf_play::hitvol` gives their widths (physics.md §6.8).
    const RADSCORPION: f32 = 42.336;
    const GIANT: f32 = 70.56;

    fn wide(id: u32, x: f32, radius: f32) -> Body {
        Body { radius, ..body(id, x, 0.0, true) }
    }

    #[test]
    fn a_creature_is_as_wide_as_its_own_width_or_the_ordinary_radius() {
        assert_eq!(width(None), RADIUS);
        assert_eq!(width(Some(GIANT)), GIANT);
        // A narrower width or a broken one keeps the ordinary radius.
        assert_eq!(width(Some(5.0)), RADIUS);
        assert_eq!(width(Some(f32::NAN)), RADIUS);
    }

    #[test]
    fn two_radscorpions_on_one_spot_end_up_their_widths_apart() {
        // #2535: with the ordinary radius they stopped 36 units apart, inside each other.
        let b = run(vec![wide(0x10, 0.0, RADSCORPION), wide(0x11, 7.0, GIANT)], 240);
        assert!((gap(&b[0], &b[1]) - (RADSCORPION + GIANT)).abs() < 0.5, "{}", gap(&b[0], &b[1]));
    }

    #[test]
    fn a_wide_creature_overlaps_a_person_by_its_width_alone() {
        // 60 units apart: clear of two people (36), inside a giant radscorpion and a
        // person (70.56 + 18).
        let (moves, touched) = separate(&[body(1, 0.0, 0.0, true), body(2, 60.0, 0.0, true)], DT);
        assert_eq!((moves, touched), (vec![[0.0, 0.0]; 2], vec![false; 2]));
        let b = run(vec![wide(1, 0.0, GIANT), body(2, 60.0, 0.0, true)], 120);
        assert!((gap(&b[0], &b[1]) - (GIANT + RADIUS)).abs() < 0.5, "{}", gap(&b[0], &b[1]));
    }

    #[test]
    fn a_fixed_creature_moves_a_wide_one_clear_of_its_width() {
        // One the character controller walks stays; the standing one is moved all the way.
        let fixed = Body { movable: false, ..wide(1, 0.0, GIANT) };
        let b = run(vec![fixed, wide(2, 30.0, RADSCORPION)], 240);
        assert_eq!(b[0].feet, [0.0, 0.0, 0.0]);
        assert!((b[1].feet[0] - (GIANT + RADSCORPION)).abs() < 0.5, "{:?}", b[1].feet);
    }

    /// `n` made-up bodies in a square `across` units wide in each of `spaces` places: some
    /// upstairs, some not movable, a few very wide, now and then two on one spot.
    fn scene(n: u32, across: f32, spaces: u32, seed: u64) -> Vec<Body> {
        // SplitMix64: public domain.
        let mut state = seed;
        let mut share = move || {
            state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
        };
        let mut bodies: Vec<Body> = Vec::new();
        for i in 0..n {
            let space = (share() * spaces as f32) as u32;
            let mut b = Body {
                id: 0x100 + i,
                space: if space == 0 { Space::World(1) } else { Space::Interior(space) },
                feet: [(share() - 0.5) * across, (share() - 0.5) * across, if share() < 0.2 { 150.0 } else { 0.0 }],
                movable: share() < 0.8,
                radius: if share() < 0.03 { GIANT } else { RADIUS },
            };
            if share() < 0.05 {
                if let Some(last) = bodies.last() {
                    (b.space, b.feet) = (last.space, last.feet);
                }
            }
            bodies.push(b);
        }
        bodies
    }

    /// The rule over every pair, bit by bit, as two nested loops give it.
    fn over_every_pair(bodies: &[Body]) -> (Vec<[u32; 2]>, Vec<bool>) {
        let n = bodies.len() as u32;
        let all: Vec<(u32, u32)> = (0..n).flat_map(|i| (i + 1..n).map(move |j| (i, j))).collect();
        bits(push_pairs(bodies, DT, &all))
    }

    fn bits((moves, touched): (Vec<[f32; 2]>, Vec<bool>)) -> (Vec<[u32; 2]>, Vec<bool>) {
        (moves.iter().map(|m| m.map(f32::to_bits)).collect(), touched)
    }

    #[test]
    fn the_sweep_gives_what_every_pair_gives_bit_for_bit() {
        let mut touching = 0;
        for seed in 0..40 {
            // From a dense square to a wide one, and far from the middle of a worldspace,
            // where places are rounded more.
            let mut bodies = scene(250, [600.0, 1_200.0, 5_000.0, 20_000.0][seed as usize % 4], 3, seed);
            if seed % 5 == 0 {
                bodies.iter_mut().for_each(|b| (b.feet[0], b.feet[1]) = (b.feet[0] - 700_000.0, b.feet[1] + 700_000.0));
            }
            let swept = bits(separate(&bodies, DT));
            assert_eq!(swept, over_every_pair(&bodies), "scene {seed}");
            touching += swept.1.iter().filter(|t| **t).count();
        }
        assert!(touching > 2_000, "too few touched for a test: {touching}");
    }

    #[test]
    fn the_sweep_looks_at_few_pairs() {
        // 200 people in one place and 2,800 in 140 others: 4,498,500 pairs in all.
        let mut bodies = scene(200, 5_000.0, 1, 1);
        for place in 0..140 {
            bodies.extend(scene(20, 2_000.0, 1, 100 + place).into_iter().map(|b| Body { space: Space::Interior(place as u32), ..b }));
        }
        let pairs = close_pairs(&bodies).len();
        assert!(pairs < 1_000, "{pairs}");
        assert_eq!(bits(separate(&bodies, DT)), over_every_pair(&bodies));
    }

    #[test]
    fn a_place_that_is_not_a_number_changes_nothing_in_the_rule() {
        for (axis, bad) in [(0, f32::NAN), (1, f32::NAN), (2, f32::NAN), (0, f32::INFINITY), (1, f32::NEG_INFINITY)] {
            let mut bodies = scene(30, 200.0, 2, 7);
            bodies[4].feet[axis] = bad;
            bodies[20].feet[axis] = bad;
            assert_eq!(bits(separate(&bodies, DT)), over_every_pair(&bodies), "{axis} {bad}");
        }
        assert_eq!(separate(&[], DT), (vec![], vec![]));
    }

    #[test]
    fn a_crowd_spreads_out() {
        let crowd: Vec<Body> = (0..5).map(|i| body(0x20 + i, i as f32, 0.5 * i as f32, true)).collect();
        let b = run(crowd, 600);
        for i in 0..b.len() {
            for j in i + 1..b.len() {
                assert!(gap(&b[i], &b[j]) > 2.0 * RADIUS - 1.0, "{i} {j}: {}", gap(&b[i], &b[j]));
            }
        }
    }
}
