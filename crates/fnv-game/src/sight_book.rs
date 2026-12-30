//! Which lines of sight a detection measurement casts, and which it answers from the last
//! one (docs/design/detection.md; the engine's detection pass casts them).
//!
//! - A pair that stood still ([`STILL`]) since its line was cast keeps the answer once.
//! - Over the budget ([`SIGHT_BUDGET`]) the pairs that always are cast come first, then the
//!   oldest answers; the others keep their last answer and are older next time.
//!
//! The answers of a measurement lie side by side, found by the two actors' places in it: a
//! crowd's pairs grow with the square of its size, and a hashed key for each pair, looked up
//! again for every comparison while sorting, was most of the choice's cost.

use std::cmp::Reverse;
use std::collections::HashMap;

/// A pair's line of sight is kept for the next measurement when neither the detector's
/// eyes (or the player's camera) nor the target's chest and eyes moved more than this
/// many units since it was cast. A kept answer is not kept again, so every line of sight
/// is cast at least every second measurement (half a second), and a door that opened
/// between two shows at most one measurement late [design: 4 units, about 6 cm, less
/// than a step].
pub const STILL: f32 = 4.0;

/// The most lines of sight a measurement casts besides the always-cast pairs
/// ([`Ask::first`]) [design, #1426: at 118 actors (the stress battle at 50 a side) every
/// pair's line was cast in one measurement, about 6,900, and `detection::measure` took
/// 140-166 ms in its slow frames, 21.6 ms a frame on average; with 1,024 it took 7.3 ms on
/// average and about 70 in a measurement's frame, with 512 5.0 ms and at most 39, no longer
/// among the slow frames' causes (profile build, battle-50, 2026-11-06)]. Over the budget
/// the other pairs are cast oldest answer first, and the rest keep their last answer for
/// this measurement (out of sight when they have none). Under it nothing changes.
pub const SIGHT_BUDGET: usize = 512;

/// No answer at this place.
const NONE: u32 = u32::MAX;

/// A line of sight of the last measurement: where it was seen from, the target's chest and
/// eyes, the answer, and whether it was cast then (not itself kept).
#[derive(Debug, Clone, Copy)]
struct KeptSight {
    from: [f32; 3],
    chest: [f32; 3],
    eyes: [f32; 3],
    clear: bool,
    cast: bool,
    /// Measurements since it was cast (0: cast at this one).
    age: u32,
}

impl KeptSight {
    fn still(&self, from: [f32; 3], seen: &Seen) -> bool {
        let near = |a: [f32; 3], b: [f32; 3]| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt() <= STILL;
        self.cast && near(self.from, from) && near(self.chest, seen.chest) && near(self.eyes, seen.eyes)
    }
}

/// One of the measured actors: its reference and the two points a line is cast to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seen {
    pub id: u32,
    pub chest: [f32; 3],
    pub eyes: [f32; 3],
}

/// A line of sight asked for, between two of the measured actors (their places in the list
/// given to [`SightBook::begin`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ask {
    /// Which of the caller's answers it is.
    pub answer: usize,
    pub detector: usize,
    pub target: usize,
    pub from: [f32; 3],
    /// From the player's camera rather than the detector's eyes.
    pub camera: bool,
    /// Cast whatever the budget.
    pub first: bool,
}

/// What a measurement did with the lines asked for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// Answered from the last measurement, the pair being still.
    pub kept: usize,
    /// Over the budget: answered from their last measurement or out of sight, those without
    /// one, and the calls that had any.
    pub deferred: usize,
    pub deferred_new: usize,
    pub over_budget: usize,
    /// With the check: still pairs that could have been kept, and of them those whose kept
    /// answer would have differed.
    pub kept_would: usize,
    pub kept_differs: usize,
}

/// One measurement's answers.
#[derive(Debug, Default)]
struct Page {
    /// Each actor's place, by reference.
    places: HashMap<u32, usize>,
    /// Where in `kept` the answer from (row) detector's eyes to (column) target is.
    eyes: Vec<u32>,
    /// The same from the player's camera: a row at most.
    camera: HashMap<(usize, usize), u32>,
    width: usize,
    kept: Vec<KeptSight>,
}

impl Page {
    fn clear(&mut self, people: &[Seen]) {
        self.width = people.len();
        self.places.clear();
        self.places.extend(people.iter().enumerate().map(|(i, p)| (p.id, i)));
        self.eyes.clear();
        self.eyes.resize(self.width * self.width, NONE);
        self.camera.clear();
        self.kept.clear();
    }

    fn get(&self, detector: usize, target: usize, camera: bool) -> Option<&KeptSight> {
        let k = if camera { *self.camera.get(&(detector, target))? } else { self.eyes[detector * self.width + target] };
        self.kept.get(k as usize)
    }

    fn put(&mut self, detector: usize, target: usize, camera: bool, sight: KeptSight) {
        let k = if camera { self.camera.entry((detector, target)).or_insert(NONE) } else { &mut self.eyes[detector * self.width + target] };
        if *k == NONE {
            *k = self.kept.len() as u32;
            self.kept.push(sight);
        } else {
            self.kept[*k as usize] = sight;
        }
    }
}

/// The lines of sight of the last measurement and of the one running (module notes).
///
/// A measurement calls [`SightBook::begin`], then any number of times [`SightBook::choose`]
/// followed by [`SightBook::note`] with what the chosen lines answered.
#[derive(Debug, Default)]
pub struct SightBook {
    at: f32,
    last: Page,
    now: Page,
    people: Vec<Seen>,
    /// Each of `people`: its place in `now` (its own, but for a reference listed twice) and
    /// in `last`.
    here: Vec<usize>,
    before: Vec<Option<usize>>,
    /// The last answers serve still pairs.
    fresh: bool,
    /// What is left of the budget.
    budget: usize,
    /// With the check: still pairs cast all the same, with the answer they had.
    would: Vec<(usize, bool)>,
}

impl SightBook {
    /// Begin a measurement of `people` at `now`, casting `budget` lines besides the first
    /// ones. The last answers serve still pairs when they are no older than `keep` seconds;
    /// over the budget a pair keeps its last answer however old, or after a slow frame every
    /// pair would read as never measured and be out of sight.
    pub fn begin(&mut self, people: Vec<Seen>, now: f32, keep: f32, budget: usize) {
        std::mem::swap(&mut self.last, &mut self.now);
        self.fresh = now - self.at <= keep;
        self.at = now;
        self.budget = budget;
        self.now.clear(&people);
        self.here = people.iter().map(|p| self.now.places[&p.id]).collect();
        self.before = people.iter().map(|p| self.last.places.get(&p.id).copied()).collect();
        self.people = people;
        self.would.clear();
    }

    fn last_answer(&self, a: &Ask) -> Option<&KeptSight> {
        self.last.get(self.before[a.detector]?, self.before[a.target]?, a.camera)
    }

    /// Answer what the last measurement answers for `asks`, into `answers`, and return the
    /// lines to cast, in the order to cast them. `check` casts the still pairs too.
    pub fn choose(&mut self, asks: Vec<Ask>, answers: &mut [bool], check: bool, counts: &mut Counts) -> Vec<Ask> {
        let mut cast = Vec::new();
        for a in asks {
            match self.last_answer(&a).copied().filter(|s| self.fresh && s.still(a.from, &self.people[a.target])) {
                Some(s) if !check => {
                    answers[a.answer] = s.clear;
                    counts.kept += 1;
                    self.now.put(self.here[a.detector], self.here[a.target], a.camera, KeptSight { cast: false, age: s.age + 1, ..s });
                }
                kept => {
                    if let Some(s) = kept {
                        self.would.push((a.answer, s.clear));
                    }
                    cast.push(a);
                }
            }
        }
        let firsts = cast.iter().filter(|a| a.first).count();
        let most = self.budget.max(firsts);
        if cast.len() > most {
            counts.over_budget += 1;
            // The first ones, then the oldest answers, none at all before any, each group as
            // it was asked: the smallest of these keys.
            let mut order: Vec<(bool, Reverse<u32>, usize)> =
                cast.iter().enumerate().map(|(n, a)| (!a.first, Reverse(self.last_answer(a).map_or(u32::MAX, |s| s.age)), n)).collect();
            order.select_nth_unstable(most);
            for &(_, _, n) in &order[most..] {
                let a = &cast[n];
                match self.last_answer(a).copied() {
                    Some(s) => {
                        answers[a.answer] = s.clear;
                        self.now.put(self.here[a.detector], self.here[a.target], a.camera, KeptSight { cast: false, age: s.age.saturating_add(1), ..s });
                    }
                    None => {
                        answers[a.answer] = false;
                        counts.deferred_new += 1;
                    }
                }
                counts.deferred += 1;
            }
            order.truncate(most);
            order.sort_unstable();
            cast = order.into_iter().map(|(_, _, n)| cast[n]).collect();
        }
        self.budget = self.budget.saturating_sub(cast.len());
        cast
    }

    /// The two points a line of [`SightBook::choose`] goes to: the target's chest, else its
    /// eyes.
    pub fn points(&self, a: &Ask) -> [[f32; 3]; 2] {
        let seen = &self.people[a.target];
        [seen.chest, seen.eyes]
    }

    /// The lines `cast` answered `clear`: into `answers`, and kept for the next measurement.
    pub fn note(&mut self, cast: &[Ask], clear: &[bool], answers: &mut [bool], counts: &mut Counts) {
        for (a, &clear) in cast.iter().zip(clear) {
            answers[a.answer] = clear;
            let Seen { chest, eyes, .. } = self.people[a.target];
            self.now.put(self.here[a.detector], self.here[a.target], a.camera, KeptSight { from: a.from, chest, eyes, clear, cast: true, age: 0 });
        }
        counts.kept_would += self.would.len();
        counts.kept_differs += self.would.iter().filter(|&&(k, clear)| answers[k] != clear).count();
        self.would.clear();
    }
}

#[cfg(test)]
#[path = "sight_book_tests.rs"]
mod tests;
