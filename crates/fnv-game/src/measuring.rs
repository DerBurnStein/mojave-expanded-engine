//! A detection measurement's pairs, all at once (docs/design/detection.md; the engine's
//! detection pass says who stands where and which lines of sight are clear).
//!
//! Every actor measures every other within reach, so the pairs grow with the square of a
//! crowd: 400 people on one square make 160,000, four times a second. Almost all of them
//! come to nothing: two who would leave each other alone and know nothing of each other.
//!
//! - What a pair reads of either actor is worked out once for each ([`Game::prepare_measuring`]).
//! - One detector's pairs are worked out with the game read only
//!   ([`Game::measure_detector`]), so the caller does the detectors on its threads. This
//!   may be done before anything is recorded: what a pair reads of its detector's awareness
//!   (its state, whether the target is on its list) no other pair changes.
//! - Then all are recorded, and those that can change an awareness are told to it, in the
//!   order of the measurement ([`Game::take_measured`]).
//!
//! Two cases may read what the pairs before them did, in the conditions of a line or of a
//! package: an actor called to a comrade's fight ([`crate::joining`]) goes into Combat, and
//! says so, at its pair with that foe; one that has chosen no package yet chooses it when it
//! measures someone it would attack. With either, the pairs are measured one after the other.
//!
//! The results are those of [`Game::detect`] and [`Game::observe_threat`] for each pair in
//! turn (`measuring_tests.rs`).

use crate::awareness::{Awareness, State};
use crate::detection::{Band, Detection, Pair, Settings, Side, Situation};
use crate::game::Game;
use crate::pair_table::Row;
use fnv_sim::FormId;
use std::collections::HashMap;

/// One of the measured actors, as the engine sees it at this moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Body {
    pub id: FormId,
    pub feet: [f32; 3],
    /// What others look for to have it in view.
    pub chest: [f32; 3],
    /// Where it sees from, and where to: a horizontal unit vector.
    pub view: [f32; 3],
    pub forward: [f32; 2],
    /// GetLineOfSight is a camera's for it ([`Situation::camera_sight`]).
    pub camera: bool,
    pub moving: bool,
    pub running: bool,
    pub run_mode: bool,
    pub sneaking: bool,
    /// Within detection reach of the player ([`Found::far_detected`]).
    pub near_player: bool,
    /// The light on it, the sound of its actions and the loudest sound of the world there
    /// ([`Situation`]).
    pub light: f64,
    pub action_sound: f64,
    pub sound_cover: f64,
}

/// One pair of a detector: the place of its target among the measured, the pair's in the
/// order of the measurement, and the lines of sight.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    pub order: usize,
    pub target: usize,
    pub clear: bool,
    pub camera_clear: bool,
}

/// A pair whose band is another than at the last measurement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BandChange {
    pub order: usize,
    pub detector: usize,
    pub target: usize,
    pub distance: f64,
    pub before: Option<Band>,
    pub now: Detection,
    /// The line of sight was clear, and the target in the field of view.
    pub clear: bool,
    pub in_view: bool,
}

/// What a measurement found ([`Game::take_measured`]).
#[derive(Debug, Default, PartialEq)]
pub struct Found {
    /// The pairs whose band changed, in the order of the measurement.
    pub changes: Vec<BandChange>,
    /// What each detector (its place) has of the player, in that order.
    pub of_player: Vec<(usize, Detection)>,
    /// Pairs in the detected band with neither near the player ([`Body::near_player`]).
    pub far_detected: usize,
}

impl Found {
    fn add(&mut self, m: &Measuring, detector: usize, look: &Look, before: Option<Band>, det: Detection, s: &Situation) {
        let (d, t) = (&m.actors[detector].body, &m.actors[look.target].body);
        if before != Some(det.band) {
            self.changes.push(BandChange { order: look.order, detector, target: look.target, distance: s.distance, before, now: det, clear: s.line_of_sight, in_view: s.in_view });
        }
        if t.id == FormId::PLAYER_REF {
            self.of_player.push((detector, det));
        }
        self.far_detected += usize::from(det.band == Band::Detected && !d.near_player && !t.near_player);
    }
}

/// What a measurement reads of one actor whichever pair it is in.
struct Actor {
    body: Body,
    side: Side,
    /// Its detection value is a script's ([`Game::forced_detection`]).
    forced: bool,
    ghost: bool,
    /// It detects nobody: unconscious or knocked out.
    out_cold: bool,
    asleep: bool,
    /// The player or a co-op player's stand-in.
    player: bool,
    ambushing: bool,
    ran_out: bool,
    /// It has no package now: asked for it, it chooses.
    chooses: bool,
    /// Its place in the round's kept hostility ([`HostileAnswers`]).
    place: Option<usize>,
}

/// A measurement being made ([`Game::prepare_measuring`]).
pub struct Measuring {
    settings: Settings,
    exterior: bool,
    /// The cosine of half the field of view.
    half_field: f32,
    ignore_running: bool,
    /// The pairs are measured in turn (module notes).
    in_turn: bool,
    actors: Vec<Actor>,
    /// The places of `actors` by reference.
    by_id: Vec<usize>,
}

/// One detector's pairs, measured ([`Game::measure_detector`]).
pub struct Measured {
    detector: usize,
    /// Its row of the table; none when it is measured in turn, or measures nobody.
    row: Option<Row<(Detection, f64)>>,
    found: Found,
    /// (order, target) of the pairs its awareness is told of.
    threats: Vec<(usize, usize)>,
    /// Whether it would attack each target, where the round had not kept it.
    hostile: Vec<(usize, bool)>,
    /// Those it takes `&mut` to say it of ([`Game::round_hostility`]).
    unsure: Vec<FormId>,
    /// To be measured in turn (module notes).
    in_turn: bool,
}

/// Who would attack whom, kept for a detection round: a small table for the actors it was
/// made for, a map for anyone else.
#[derive(Debug, Default)]
pub(crate) struct HostileAnswers {
    places: HashMap<FormId, usize>,
    width: usize,
    /// 0 not asked yet, 1 no, 2 yes, by (actor, other).
    table: Vec<u8>,
    others: HashMap<(FormId, FormId), bool>,
}

impl HostileAnswers {
    pub(crate) fn among(actors: &[FormId]) -> Self {
        let places: HashMap<FormId, usize> = actors.iter().enumerate().map(|(i, a)| (*a, i)).collect();
        HostileAnswers { places, width: actors.len(), table: vec![0; actors.len() * actors.len()], others: HashMap::new() }
    }

    fn at(&self, actor: usize, other: usize) -> Option<bool> {
        [None, Some(false), Some(true)][usize::from(self.table[actor * self.width + other])]
    }

    pub(crate) fn get(&self, actor: FormId, other: FormId) -> Option<bool> {
        match (self.places.get(&actor), self.places.get(&other)) {
            (Some(&a), Some(&o)) => self.at(a, o),
            _ => self.others.get(&(actor, other)).copied(),
        }
    }

    pub(crate) fn insert(&mut self, actor: FormId, other: FormId, hostile: bool) {
        match (self.places.get(&actor), self.places.get(&other)) {
            (Some(&a), Some(&o)) => self.table[a * self.width + o] = 1 + u8::from(hostile),
            _ => {
                self.others.insert((actor, other), hostile);
            }
        }
    }

    pub(crate) fn clear(&mut self) {
        self.table.fill(0);
        self.others.clear();
    }
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// fSneakCombatMod distracts a fighter only from actors outside its target list
/// [observed: captures run15b_t1 and run15b_t2, 2026-11-15;
/// docs/spec-notes/actor-behaviour.md §2.1a]. Lost keeps 1.2 [design: detection.md §9].
fn in_combat_with_someone_else(aware: Option<&Awareness>, target: FormId) -> bool {
    aware.is_some_and(|a| a.state == State::Combat && !a.targets.contains_key(&target))
}

impl Measuring {
    /// `target` measured by `detector`, whose awareness is `aware` and which would attack
    /// it when `hostile`: what [`Game::detect`] gives.
    fn pair(&self, g: &Game, detector: &Actor, look: &Look, aware: Option<&Awareness>, hostile: bool) -> (Detection, Situation) {
        let (d, target) = (&detector.body, &self.actors[look.target]);
        let t = &target.body;
        let s = Situation {
            distance: distance(d.feet, t.feet) as f64,
            exterior: self.exterior,
            line_of_sight: look.clear,
            in_view: crate::sight::in_view_within(d.view, d.forward, t.chest, self.half_field),
            light: t.light,
            moving: t.moving,
            running: t.running,
            run_mode: t.run_mode,
            sneaking: t.sneaking,
            action_sound: t.action_sound,
            sound_cover: t.sound_cover,
            detector_alert: aware.is_some_and(|a| a.state.in_combat()),
            detector_asleep: detector.asleep,
            in_combat_with_someone_else: in_combat_with_someone_else(aware, t.id),
            camera_sight: d.camera.then_some(look.camera_clear),
        };
        let p = Pair::of(&detector.side, &target.side, self.ignore_running && t.id == FormId::PLAYER_REF);
        let mut det = self.settings.evaluate(&p, &s);
        if target.forced {
            det.force(g.forced_detection(t.id, det.value), &self.settings);
        }
        if detector.out_cold || (target.ghost && hostile) {
            det.hide(&self.settings);
        }
        (det, s)
    }
}

impl Game<'_> {
    /// Before a measurement's pairs: what each of `bodies` brings to them. After
    /// [`Game::begin_detection_round`] and [`Game::prepare_round_hostility`]; `half_field` is
    /// half the field of view in degrees.
    pub fn prepare_measuring(&mut self, settings: &Settings, exterior: bool, half_field: f32, bodies: Vec<Body>) -> Measuring {
        let kept = self.detection_round.as_mut().and_then(|r| r.hostile.take());
        let actors: Vec<Actor> = bodies
            .into_iter()
            .map(|body| {
                let id = body.id;
                let extra = self.extra.get(&id);
                Actor {
                    forced: self.other.jip11.forced_detection.contains_key(&id),
                    ghost: self.is_ghost(id),
                    out_cold: extra.is_some_and(|e| e.set_unconscious() || (id != FormId::PLAYER_REF && e.knocked_out.is_some())),
                    asleep: id != FormId::PLAYER_REF && self.asleep(id),
                    player: self.as_player(id) == FormId::PLAYER_REF,
                    ambushing: self.waiting_to_ambush(id),
                    ran_out: self.awareness.ran_out.contains_key(&id),
                    chooses: extra.is_none_or(|e| e.current_package.is_none()),
                    place: kept.as_ref().and_then(|h| h.places.get(&id).copied()),
                    side: self.detection_side(id),
                    body,
                }
            })
            .collect();
        let mut by_id: Vec<usize> = (0..actors.len()).collect();
        by_id.sort_by_key(|&i| actors[i].body.id);
        // One measured twice, or a round that keeps no answers: nothing to do at once.
        let twice = by_id.windows(2).any(|w| actors[w[0]].body.id == actors[w[1]].body.id);
        let in_turn = twice || kept.is_none() || self.awareness.waiting.values().any(|w| w.called.is_some());
        if let Some(r) = self.detection_round.as_mut() {
            r.hostile = kept;
        }
        Measuring {
            settings: *settings,
            exterior,
            half_field: half_field.to_radians().cos(),
            ignore_running: self.player_has_entry(crate::perks::IGNORE_RUNNING_DURING_DETECTION),
            in_turn,
            actors,
            by_id,
        }
    }

    /// Measure the pairs `looks` of the actor at place `detector`, each target once.
    pub fn measure_detector(&self, m: &Measuring, detector: usize, looks: &[Look]) -> Measured {
        let mut out = Measured { detector, row: None, found: Found::default(), threats: Vec::new(), hostile: Vec::new(), unsure: Vec::new(), in_turn: m.in_turn };
        if m.in_turn || looks.is_empty() {
            return out;
        }
        let actor = &m.actors[detector];
        let me = actor.body.id;
        let aware = self.awareness.get(me);
        let hostile = self.detection_round.as_ref().and_then(|r| r.hostile.as_ref());
        // Its targets in the order of the table's row.
        let mut asked = vec![usize::MAX; m.actors.len()];
        for (k, look) in looks.iter().enumerate() {
            asked[look.target] = k;
        }
        let in_order = m.by_id.iter().map(|&t| asked[t]).filter(|&k| k != usize::MAX).map(|k| &looks[k]);
        let mut row = Row::with_room(looks.len());
        let mut before = self.detection.pairs.of_detector(me).peekable();
        for look in in_order {
            let target = &m.actors[look.target];
            let id = target.body.id;
            // The player attacks nobody by itself, and its pairs are not asked.
            let kept = match (actor.place, target.place) {
                _ if me == FormId::PLAYER_REF => Some(false),
                (Some(a), Some(o)) => hostile.and_then(|h| h.at(a, o)),
                _ => hostile.and_then(|h| h.get(me, id)),
            };
            let Some(would) = kept.or_else(|| self.round_hostility(me, id)) else {
                out.unsure.push(id);
                continue;
            };
            if kept.is_none() {
                out.hostile.push((look.target, would));
            }
            let (det, s) = m.pair(self, actor, look, aware, would);
            // Those it did not measure now stay until they are too old.
            while let Some((key, value)) = before.next_if(|(key, _)| key.1 < id) {
                row.push(*key, *value);
            }
            let last = before.next_if(|(key, _)| key.1 == id).map(|(_, (d, _))| d.band);
            row.push((me, id), (det, self.time));
            out.found.add(m, detector, look, last, det, &s);
            // What `Game::observe_threat` has anything to do with.
            let told = me != FormId::PLAYER_REF
                && (actor.ambushing
                    || (actor.ran_out && target.player && det.band == Band::Detected)
                    || (would && !target.ghost)
                    || aware.is_some_and(|a| a.knows_anything_of(id))
                    || self.awareness.unreachable_noticed.contains_key(&(me, id)));
            if told {
                out.threats.push((look.order, look.target));
                out.in_turn |= would && !target.ghost && actor.chooses;
            }
        }
        for (key, value) in before {
            row.push(*key, *value);
        }
        out.row = Some(row);
        out
    }

    /// Record what the detectors `measured` of the pairs `looks` (by the detector's place),
    /// and tell each one's awareness, in the order of the measurement.
    pub fn take_measured(&mut self, m: &Measuring, looks: &[Vec<Look>], mut measured: Vec<Measured>) -> Found {
        for one in measured.iter_mut().filter(|one| !one.unsure.is_empty()) {
            // Now it is kept, and the detector's pairs can be measured.
            let me = m.actors[one.detector].body.id;
            for other in std::mem::take(&mut one.unsure) {
                self.hostile_to(me, other);
            }
            *one = self.measure_detector(m, one.detector, &looks[one.detector]);
        }
        if measured.iter().any(|one| one.in_turn) {
            return self.measure_in_turn(m, looks);
        }
        let mut targeted = vec![false; m.actors.len()];
        for look in looks.iter().flatten() {
            targeted[look.target] = true;
        }
        let mut found = Found::default();
        let mut threats = Vec::new();
        for one in measured {
            let me = &m.actors[one.detector];
            if let Some(row) = one.row {
                self.detection.pairs.set_row(me.body.id, row);
            }
            // For the rest of the round: the events and calls after the pairs ask it too.
            if let Some(kept) = self.detection_round.as_mut().and_then(|r| r.hostile.as_mut()) {
                for (target, hostile) in one.hostile {
                    let other = &m.actors[target];
                    match (me.place, other.place) {
                        (Some(a), Some(o)) => kept.table[a * kept.width + o] = 1 + u8::from(hostile),
                        _ => kept.insert(me.body.id, other.body.id, hostile),
                    }
                }
            }
            found.changes.extend(one.found.changes);
            found.of_player.extend(one.found.of_player);
            found.far_detected += one.found.far_detected;
            threats.extend(one.threats.into_iter().map(|(order, target)| (order, one.detector, target)));
        }
        // The light GetActorLightAmount reads (`crate::nvse_jip11`).
        for (t, _) in m.actors.iter().zip(targeted).filter(|(_, targeted)| *targeted) {
            self.other.jip11.light.insert(t.body.id, t.body.light);
        }
        found.changes.sort_unstable_by_key(|c| c.order);
        threats.sort_unstable();
        for (_, detector, target) in threats {
            let (d, t) = (m.actors[detector].body.id, &m.actors[target].body);
            if let Some(det) = self.detection.get(d, t.id).copied() {
                self.observe_threat(d, t.id, &det, t.feet);
            }
        }
        found
    }

    /// [`Game::take_measured`] while the pairs before one can change it (module notes).
    fn measure_in_turn(&mut self, m: &Measuring, looks: &[Vec<Look>]) -> Found {
        let mut ordered: Vec<(usize, &Look)> = looks.iter().enumerate().flat_map(|(detector, looks)| looks.iter().map(move |l| (detector, l))).collect();
        ordered.sort_unstable_by_key(|(_, l)| l.order);
        let mut found = Found::default();
        for (detector, look) in ordered {
            let (actor, target) = (&m.actors[detector], &m.actors[look.target]);
            let (me, t) = (actor.body.id, &target.body);
            let hostile = target.ghost && self.ghost_hidden_from(me, t.id);
            let (det, s) = m.pair(self, actor, look, self.awareness.get(me), hostile);
            self.other.jip11.light.insert(t.id, t.light);
            let before = self.detection.record(me, t.id, det, self.time);
            if me != FormId::PLAYER_REF {
                self.observe_threat(me, t.id, &det, t.feet);
            }
            found.add(m, detector, look, before, det, &s);
        }
        found
    }
}

#[cfg(test)]
#[path = "measuring_tests.rs"]
pub(crate) mod tests;
