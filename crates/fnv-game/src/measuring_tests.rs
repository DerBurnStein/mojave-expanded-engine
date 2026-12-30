//! A measurement worked out at once against the pairs one after the other
//! ([`Game::detect`] and [`Game::observe_threat`]), on made-up crowds: people of several
//! factions who come near each other, fight, hide, fall down and die.

use super::*;
use crate::common::*;
use crate::detection::Settings;
use crate::data::GameData;
use crate::game::GameConfig;
use crate::provocation::{Grudge, Why};
use crate::unconscious::Cause;
use fnv_esm::{LoadOrder, Plugin, Schema};
use fnv_script::FunctionTable;
use fnv_sim::{FormStore, RefTable, SimConfig, World};
use std::collections::{BTreeMap, BTreeSet};

const CELL: u32 = 0x200;
const PLAYER_FACTION: u32 = 0x901;
const RAIDERS: u32 = 0x900;
const TOWN: u32 = 0x902;
const BEASTS: u32 = 0x903;
const PLAIN: u32 = 0xB00;
const NO_ALERT: u32 = 0xB01;
const AMBUSH: u32 = 0xB02;
/// Base, faction, Aggression, Assistance, aggro radius.
const KINDS: [(u32, u32, u8, u8, i32); 6] =
    [(0x830, RAIDERS, 1, 1, 0), (0x831, TOWN, 1, 1, 0), (0x832, TOWN, 0, 2, 0), (0x833, BEASTS, 2, 0, 0), (0x834, BEASTS, 2, 0, 900), (0x835, TOWN, 3, 0, 0)];
const EACH: u32 = 4;
const FIRST_REF: u32 = 0x320;

fn faction(id: u32, others: &[(u32, u32)]) -> Vec<u8> {
    let mut subs = vec![sub(b"EDID", z(&format!("F{id:X}")))];
    // XNAM: whom, the modifier, how it stands (1 enemy, 2 ally).
    subs.extend(others.iter().map(|&(f, stands)| sub(b"XNAM", u32s(&[f, 0, stands]))));
    record(b"FACT", 0, id, &subs)
}

fn person(id: u32, faction: u32, ai: Option<(u8, u8, i32)>) -> Vec<u8> {
    let mut acbs = u32s(&[0]);
    for v in [50u16, 0, 1, 0, 0, 100] {
        acbs.extend(v.to_le_bytes());
    }
    acbs.extend([0; 8]);
    let mut subs = vec![sub(b"EDID", z(&format!("N{id:X}"))), sub(b"ACBS", acbs), sub(b"SNAM", u32s(&[faction, 0]))];
    if let Some((aggression, assistance, radius)) = ai {
        let mut d = vec![aggression, 4, 50, 50, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, assistance, u8::from(radius > 0)];
        d.extend(radius.to_le_bytes());
        subs.push(sub(b"AIDT", d));
    }
    record(b"NPC_", 0, id, &subs)
}

fn package(id: u32, flags: u32, kind: u8) -> Vec<u8> {
    let mut pkdt = u32s(&[flags]);
    pkdt.extend([kind, 0, 0, 0, 0, 0, 0, 0]);
    record(b"PACK", 0, id, &[sub(b"EDID", z(&format!("P{id:X}"))), sub(b"PKDT", pkdt), sub(b"PSDT", vec![0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0])])
}

pub(crate) fn refs() -> Vec<FormId> {
    refs_of(EACH)
}

fn refs_of(each: u32) -> Vec<FormId> {
    (0..KINDS.len() as u32 * each).map(|n| FormId(FIRST_REF + n)).collect()
}

pub(crate) fn data() -> (GameData, FormStore, RefTable) {
    data_of(EACH)
}

/// `each` people of every kind.
fn data_of(each: u32) -> (GameData, FormStore, RefTable) {
    let factions = [
        faction(PLAYER_FACTION, &[]),
        faction(RAIDERS, &[(PLAYER_FACTION, 1), (TOWN, 1)]),
        faction(TOWN, &[(PLAYER_FACTION, 2), (RAIDERS, 1)]),
        faction(BEASTS, &[]),
    ]
    .concat();
    let mut people = person(0x7, PLAYER_FACTION, None);
    let mut placed = Vec::new();
    for (k, &(base, side, aggression, assistance, radius)) in KINDS.iter().enumerate() {
        people.extend(person(base, side, Some((aggression, assistance, radius))));
        for n in 0..each {
            // Not in the order of the bases, so that kinds mix in the table.
            let id = FIRST_REF + n * KINDS.len() as u32 + k as u32;
            placed.extend(record(b"ACHR", 0, id, &[sub(b"NAME", u32s(&[base])), sub(b"DATA", vec![0; 24])]));
        }
    }
    let packages = [package(PLAIN, 0, 5), package(NO_ALERT, crate::package::flags::NO_COMBAT_ALERT, 5), package(AMBUSH, 0, 9)].concat();
    let cell = record(b"CELL", 0, CELL, &[sub(b"EDID", z("Square")), sub(b"DATA", vec![1])]);
    let children = group(CELL.to_le_bytes(), 6, &group(CELL.to_le_bytes(), 8, &placed));
    let bytes = [tes4(), top(b"FACT", &factions), top(b"NPC_", &people), top(b"PACK", &packages), top(b"CELL", &[cell, children].concat())].concat();
    let plugins = vec![Plugin::parse(&bytes, "Square.esm".into()).unwrap()];
    let lo = LoadOrder::new(&plugins).unwrap();
    let schema = Schema::load_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../schemas/fnv")).unwrap();
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/script/functions.json");
    let j: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
    let table = FunctionTable::load(&p).unwrap();
    let (forms, refs) = (FormStore::build(&lo, &schema), RefTable::build(&lo, &schema));
    let data = GameData::build(&lo, &schema, table, &j, &refs);
    (data, forms, refs)
}

/// A small random number source, the same numbers every run (xorshift).
#[derive(Clone)]
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 32) % u64::from(n)) as u32
    }

    /// `percent` times of a hundred.
    fn chance(&mut self, percent: u32) -> bool {
        self.below(100) < percent
    }

    fn one<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len() as u32) as usize]
    }
}

/// What each round holds, so that a test can say that its scenes were not empty.
#[derive(Debug, Default)]
struct Seen {
    pairs: usize,
    told: usize,
    in_turn: usize,
    at_once: usize,
    changes: usize,
    fights: usize,
    /// Rounds with answers that take `&mut` to work out.
    unsure: usize,
}

/// Something befalls the people of `g`: the same for the same dice.
fn stir(g: &mut Game, dice: &mut Dice, calm: bool) {
    let people = refs();
    let everyone: Vec<FormId> = std::iter::once(FormId::PLAYER_REF).chain(people.iter().copied()).collect();
    for _ in 0..dice.below(if calm { 2 } else { 5 }) {
        let (a, b) = (dice.one(&people), dice.one(&everyone));
        if a == b {
            continue;
        }
        let at = [dice.below(3000) as f32, 0.0, 0.0];
        match dice.below(16) {
            0 => {
                g.start_combat(a, b);
            }
            1 => {
                g.provocations.grudges.insert((a, b), Grudge { why: Why::Assault, since: g.time });
            }
            2 => {
                g.hurt_by(a, b, at);
            }
            3 => {
                let ghost = dice.chance(50);
                g.extra.entry(b).or_default().ghost = ghost;
            }
            4 => {
                let out = dice.chance(40);
                g.extra.entry(a).or_default().unconscious = out;
            }
            5 => {
                g.knock_out(a, Cause::Fatigue, Some(b));
            }
            6 => g.end_knockout(a),
            7 if dice.chance(30) => {
                g.kill(a, Some(b));
            }
            8 => {
                let v = (f64::from(dice.below(120)) - 60.0, dice.chance(50));
                g.other.jip11.forced_detection.insert(b, v);
            }
            9 => {
                g.other.jip11.forced_detection.clear();
            }
            10 => {
                g.awareness.ran_out.insert(a, g.time);
            }
            11 => {
                g.awareness.unreachable_noticed.insert((a, b), g.time + 2.0);
            }
            12 => g.stop_combat(a),
            13 => {
                let p = dice.one(&[Some(FormId(PLAIN)), Some(FormId(NO_ALERT)), Some(FormId(AMBUSH))]);
                let e = g.extra.entry(a).or_default();
                e.current_package = p;
                e.ai_phase = Some(crate::ai::AiPhase::There);
            }
            14 => {
                let restrained = dice.chance(40);
                g.extra.entry(a).or_default().restrained = restrained;
            }
            15 => {
                g.detection.forget(b);
            }
            _ => {}
        }
    }
}

/// The people of a round, each somewhere on the square, and the pairs in the engine's order.
fn scene(dice: &mut Dice, at: &mut BTreeMap<FormId, [f32; 3]>, g: &Game) -> (Vec<Body>, Vec<(usize, Look)>) {
    let mut bodies = Vec::new();
    for id in std::iter::once(FormId::PLAYER_REF).chain(refs()) {
        // Some are not there this time; the dead are not measured.
        let absent = id != FormId::PLAYER_REF && dice.chance(5);
        let feet = at.entry(id).or_insert_with(|| [dice.below(2500) as f32, dice.below(2500) as f32, 0.0]);
        if dice.chance(40) {
            feet[dice.below(2) as usize] += dice.below(200) as f32 - 100.0;
        }
        let turn = (dice.below(360) as f32).to_radians();
        let moving = dice.chance(40);
        let body = Body {
            id,
            feet: *feet,
            chest: [feet[0], feet[1], feet[2] + 80.0],
            view: [feet[0], feet[1], feet[2] + 110.0],
            forward: [turn.sin(), turn.cos()],
            camera: id == FormId::PLAYER_REF,
            moving,
            running: moving && dice.chance(50),
            run_mode: dice.chance(50),
            sneaking: dice.chance(25),
            near_player: dice.chance(50),
            light: f64::from(dice.below(100)),
            action_sound: if dice.chance(5) { 100.0 } else { 0.0 },
            sound_cover: if dice.chance(10) { 30.0 } else { 0.0 },
        };
        if !absent && !g.is_dead(id) {
            bodies.push(body);
        }
    }
    // Neither in the order of the references.
    let n = bodies.len();
    if n > 3 {
        bodies.swap(1 + dice.below(n as u32 - 1) as usize, 1);
        bodies.swap(1 + dice.below(n as u32 - 1) as usize, 2);
    }
    let mut looks = Vec::new();
    for i in 0..n {
        for j in i + 1..n {
            for (d, t) in [(i, j), (j, i)] {
                if distance(bodies[i].feet, bodies[j].feet) < 1800.0 {
                    looks.push((d, Look { order: looks.len(), target: t, clear: dice.chance(70), camera_clear: d == 0 && dice.chance(50) }));
                }
            }
        }
    }
    (bodies, looks)
}

/// The pairs one after the other, as the engine measured them before: the measure of the
/// new way.
fn one_after_the_other(g: &mut Game, settings: &Settings, half_field: f32, bodies: &[Body], looks: &[(usize, Look)]) -> Found {
    let mut found = Found::default();
    for &(i, look) in looks {
        let (d, t) = (&bodies[i], &bodies[look.target]);
        let aware = g.awareness.get(d.id);
        let s = Situation {
            distance: distance(d.feet, t.feet) as f64,
            exterior: true,
            line_of_sight: look.clear,
            in_view: crate::sight::in_view(d.view, d.forward, t.chest, half_field),
            light: t.light,
            moving: t.moving,
            running: t.running,
            run_mode: t.run_mode,
            sneaking: t.sneaking,
            action_sound: t.action_sound,
            sound_cover: t.sound_cover,
            detector_alert: aware.is_some_and(|a| a.state.in_combat()),
            detector_asleep: i != 0 && g.asleep(d.id),
            in_combat_with_someone_else: aware.is_some_and(|a| a.state == State::Combat && !a.targets.contains_key(&t.id)),
            camera_sight: d.camera.then_some(look.camera_clear),
        };
        let (det, before) = g.detect(settings, d.id, t.id, &s);
        if i != 0 {
            g.observe_threat(d.id, t.id, &det, t.feet);
        }
        if before != Some(det.band) {
            found.changes.push(BandChange { order: look.order, detector: i, target: look.target, distance: s.distance, before, now: det, clear: s.line_of_sight, in_view: s.in_view });
        }
        if look.target == 0 {
            found.of_player.push((i, det));
        }
        if !d.near_player && !t.near_player {
            found.far_detected += usize::from(det.band == Band::Detected);
        }
    }
    found
}

/// A round of the engine but for the pairs, which `pairs` measures.
fn round(g: &mut Game, bodies: &[Body], pairs: impl FnOnce(&mut Game) -> Found) -> Found {
    g.begin_detection_round();
    let ids: Vec<FormId> = bodies.iter().map(|b| b.id).collect();
    g.prepare_round_hostility(&ids);
    let found = pairs(g);
    g.detection.forget_older_than(g.time - 1.0);
    let loaded: BTreeSet<FormId> = ids.iter().copied().collect();
    g.lose_unmeasured(&loaded);
    g.end_detection_hostility();
    g.call_allies();
    g.settle_awareness();
    g.raise_alarms(&bodies.iter().map(|b| (b.id, b.feet)).collect());
    g.end_detection_round();
    found
}

fn play(seed: u64, rounds: usize, seen: &mut Seen) {
    let (data, forms, table) = data();
    let new_game = || {
        let world = World::new(&forms, &table, SimConfig::default());
        let mut g = Game::new(&data, world, GameConfig::default());
        g.new_game();
        g.player_entered(Some(FormId(CELL)));
        g.detection.measures_player = true;
        for id in refs() {
            // One in some scenes has no package yet.
            if seed % 4 != 0 || id.0 % 7 != 0 {
                g.extra.entry(id).or_default().current_package = Some(FormId(PLAIN));
            }
        }
        g
    };
    let (mut old, mut new) = (new_game(), new_game());
    let settings = Settings::read(&old);
    let half_field = settings.view_cone_half as f32;
    let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut at = BTreeMap::new();
    for n in 0..rounds {
        let mut same = dice.clone();
        stir(&mut old, &mut dice, seed % 3 == 0);
        stir(&mut new, &mut same, seed % 3 == 0);
        assert_eq!(dice.0, same.0);
        let (bodies, looks) = scene(&mut dice, &mut at, &old);
        let a = round(&mut old, &bodies, |g| one_after_the_other(g, &settings, half_field, &bodies, &looks));
        let b = round(&mut new, &bodies, |g| {
            let m = g.prepare_measuring(&settings, true, half_field, bodies.clone());
            let shared: &Game = g;
            let of: Vec<Vec<Look>> = (0..bodies.len()).map(|i| looks.iter().filter(|l| l.0 == i).map(|l| l.1).collect()).collect();
            let measured: Vec<Measured> = of.iter().enumerate().map(|(i, looks)| shared.measure_detector(&m, i, looks)).collect();
            seen.told += measured.iter().map(|one| one.threats.len()).sum::<usize>();
            seen.unsure += usize::from(measured.iter().any(|one| !one.unsure.is_empty()));
            if measured.iter().any(|one| one.in_turn) {
                seen.in_turn += 1;
            } else {
                seen.at_once += 1;
            }
            g.take_measured(&m, &of, measured)
        });
        let place = format!("seed {seed}, round {n}");
        assert_eq!(a, b, "{place}: what was found");
        assert!(old.detection == new.detection, "{place}: what was measured");
        assert_eq!(format!("{:?}", old.awareness), format!("{:?}", new.awareness), "{place}");
        assert_eq!(format!("{:?}", old.provocations), format!("{:?}", new.provocations), "{place}");
        assert_eq!(old.other.jip11.light, new.other.jip11.light, "{place}: the light");
        seen.pairs += looks.len();
        seen.changes += a.changes.len();
        seen.fights += old.awareness.actors.values().filter(|a| a.state == State::Combat).count();
        for g in [&mut old, &mut new] {
            g.awareness.take_changes();
            g.awareness.barks.clear();
            g.awareness.held_back.clear();
            g.time += 0.25;
        }
    }
}

#[test]
fn pairs_measured_at_once_come_to_the_same_as_one_after_the_other() {
    let mut seen = Seen::default();
    for seed in 1..=24 {
        play(seed, 50, &mut seen);
    }
    // The scenes hold every case, or they would prove nothing.
    assert!(seen.at_once > 200 && seen.in_turn > 20 && seen.told > 1000 && seen.changes > 1000 && seen.fights > 500, "{seen:?}");
}

#[test]
fn kept_answers_are_the_same_for_those_in_the_small_table_and_others() {
    let (a, b, stranger) = (FormId(5), FormId(9), FormId(77));
    let mut kept = HostileAnswers::among(&[b, a]);
    let mut map: BTreeMap<(FormId, FormId), bool> = BTreeMap::new();
    let pairs = [(a, b, true), (b, a, false), (a, a, false), (a, stranger, true), (stranger, b, false), (a, b, false)];
    for (x, y, hostile) in pairs {
        assert_eq!(kept.get(x, y), map.get(&(x, y)).copied());
        kept.insert(x, y, hostile);
        map.insert((x, y), hostile);
        for (p, q, _) in pairs {
            assert_eq!(kept.get(p, q), map.get(&(p, q)).copied());
        }
    }
    kept.clear();
    assert!(pairs.iter().all(|&(x, y, _)| kept.get(x, y).is_none()));
}

#[test]
fn combat_distraction_excludes_own_targets_and_lost_detectors() {
    use crate::awareness::Target;

    let foe = FormId(1);
    let bystander = FormId(2);
    let mut aware = Awareness::default();
    aware.targets.insert(foe, Target { band: Band::Detected, value: 10.0, at: [0.0; 3], detected: Some(0.0), hidden_since: None });
    assert!(!in_combat_with_someone_else(None, bystander));
    for state in [State::Normal, State::Alert, State::Combat, State::Lost] {
        aware.state = state;
        assert!(!in_combat_with_someone_else(Some(&aware), foe), "{state:?}: own foe");
        assert_eq!(in_combat_with_someone_else(Some(&aware), bystander), state == State::Combat, "{state:?}: bystander");
    }
    // An unseen foe still on the list is not a bystander [design: detection.md §9].
    aware.state = State::Combat;
    aware.targets.get_mut(&foe).unwrap().band = Band::Hidden;
    assert!(!in_combat_with_someone_else(Some(&aware), foe));
    aware.targets.remove(&foe);
    assert!(in_combat_with_someone_else(Some(&aware), foe));
}

/// A calm town square, everybody in reach of everybody, the round's pairs the old way, the
/// new way on this thread, and the new way on eight.
#[test]
#[ignore = "micro-benchmark; prints timings"]
fn time_a_calm_square() {
    for people in [100, 200, 400] {
        let (data, forms, table) = data_of(people / 2);
        let world = World::new(&forms, &table, SimConfig::default());
        let mut g = Game::new(&data, world, GameConfig::default());
        g.new_game();
        g.player_entered(Some(FormId(CELL)));
        // The two peaceful kinds.
        let calm = |id: &FormId| matches!((id.0 - FIRST_REF) % KINDS.len() as u32, 1 | 2);
        let ids: Vec<FormId> = std::iter::once(FormId::PLAYER_REF).chain(refs_of(people / 2).into_iter().filter(calm)).collect();
        for id in &ids {
            g.extra.entry(*id).or_default().current_package = Some(FormId(PLAIN));
        }
        let bodies: Vec<Body> = ids
            .iter()
            .enumerate()
            .map(|(i, &id)| {
                let feet = [(i % 20) as f32 * 80.0, (i / 20) as f32 * 80.0, 0.0];
                let turn = i as f32 * 2.4;
                Body {
                    id,
                    feet,
                    chest: [feet[0], feet[1], 80.0],
                    view: [feet[0], feet[1], 110.0],
                    forward: [turn.sin(), turn.cos()],
                    camera: i == 0,
                    moving: false,
                    running: false,
                    run_mode: false,
                    sneaking: false,
                    near_player: true,
                    light: 50.0,
                    action_sound: 0.0,
                    sound_cover: 0.0,
                }
            })
            .collect();
        let n = bodies.len();
        let mut looks = Vec::new();
        for i in 0..n {
            for j in i + 1..n {
                for (d, t) in [(i, j), (j, i)] {
                    looks.push((d, Look { order: looks.len(), target: t, clear: (i + j) % 3 != 0, camera_clear: false }));
                }
            }
        }
        let mut of: Vec<Vec<Look>> = vec![Vec::new(); n];
        for (d, look) in &looks {
            of[*d].push(*look);
        }
        let settings = Settings::read(&g);
        let half_field = settings.view_cone_half as f32;
        // The best of a few rounds each: [old, one thread, eight].
        let mut best = [f64::INFINITY; 3];
        for n in 0..24 {
            let way = n % 3;
            let t0 = std::time::Instant::now();
            let mut took = 0.0;
            round(&mut g, &bodies, |g| {
                let begun = t0.elapsed();
                let found = if way == 0 {
                    one_after_the_other(g, &settings, half_field, &bodies, &looks)
                } else {
                    let m = g.prepare_measuring(&settings, true, half_field, bodies.clone());
                    let shared: &Game = g;
                    let detectors: Vec<usize> = (0..of.len()).collect();
                    let threads = if way == 1 { 1 } else { 8 };
                    let measured: Vec<Measured> = std::thread::scope(|s| {
                        let (m, of) = (&m, &of);
                        let parts: Vec<_> = detectors
                            .chunks(of.len().div_ceil(threads))
                            .map(|part| s.spawn(move || part.iter().map(|&i| shared.measure_detector(m, i, &of[i])).collect::<Vec<_>>()))
                            .collect();
                        parts.into_iter().flat_map(|p| p.join().unwrap()).collect()
                    });
                    g.take_measured(&m, &of, measured)
                };
                took = (t0.elapsed() - begun).as_secs_f64() * 1000.0;
                found
            });
            // The first round of each way finds an empty table.
            if n >= 3 {
                best[way] = best[way].min(took);
            }
            g.time += 0.25;
        }
        println!("{people} people, {} pairs: in turn {:.1} ms, at once {:.1} ms, on eight threads {:.1} ms", looks.len(), best[0], best[1], best[2]);
    }
}
