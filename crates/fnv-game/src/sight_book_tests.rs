//! The book of kept lines against the way it was done before: a hashed key for each pair,
//! and a stable sort of all lines that looked each pair's age up while comparing.

use super::*;

/// The way before, on the same inputs (kept here as the measure of the new one).
#[derive(Default)]
struct Before {
    at: f32,
    sights: HashMap<(u32, u32, bool), KeptSight>,
}

/// One measurement: people, time, the lines asked from the eyes and from the camera.
struct Scene {
    people: Vec<Seen>,
    now: f32,
    calls: [Vec<Ask>; 2],
}

const KEEP: f32 = 0.375;

/// What the world answers for a line: anything that hangs on both its ends and the time.
fn world(from: [f32; 3], to: [[f32; 3]; 2], now: f32) -> bool {
    let bits = from.iter().chain(&to[0]).chain(&to[1]).chain(&[now]).fold(7u32, |h, x| h.wrapping_mul(0x0100_0193) ^ x.to_bits());
    (bits >> 13) % 3 != 0
}

impl Before {
    fn measure(&mut self, scene: &Scene, budget: usize, check: bool, counts: &mut Counts, lines: &mut Vec<Ask>) -> [Vec<bool>; 2] {
        let last_answers = std::mem::take(&mut self.sights);
        let empty = HashMap::new();
        let kept_before = if scene.now - self.at <= KEEP { &last_answers } else { &empty };
        let mut kept_now: HashMap<(u32, u32, bool), KeptSight> = HashMap::new();
        let mut budget = budget;
        let out = scene.calls.each_ref().map(|asks| {
            let mut answers = vec![true; asks.len()];
            let mut cast = Vec::new();
            let mut would = Vec::new();
            for a in asks {
                let t = &scene.people[a.target];
                let key = (scene.people[a.detector].id, t.id, a.camera);
                match kept_before.get(&key).filter(|s| s.still(a.from, t)) {
                    Some(s) if !check => {
                        answers[a.answer] = s.clear;
                        counts.kept += 1;
                        kept_now.insert(key, KeptSight { cast: false, age: s.age + 1, ..*s });
                    }
                    kept => {
                        if let Some(s) = kept {
                            would.push((a.answer, s.clear));
                        }
                        cast.push((*a, key, t.chest, t.eyes));
                    }
                }
            }
            let firsts = cast.iter().filter(|c| c.0.first).count();
            if cast.len() > budget.max(firsts) {
                counts.over_budget += 1;
                let age = |key: &(u32, u32, bool)| last_answers.get(key).map_or(u32::MAX, |s| s.age);
                cast.sort_by_key(|(a, key, ..)| (!a.first, Reverse(age(key))));
                for (a, key, ..) in cast.split_off(budget.max(firsts)) {
                    match last_answers.get(&key) {
                        Some(s) => {
                            answers[a.answer] = s.clear;
                            kept_now.insert(key, KeptSight { cast: false, age: s.age.saturating_add(1), ..*s });
                        }
                        None => {
                            answers[a.answer] = false;
                            counts.deferred_new += 1;
                        }
                    }
                    counts.deferred += 1;
                }
            }
            budget = budget.saturating_sub(cast.len());
            for (a, key, chest, eyes) in &cast {
                let clear = world(a.from, [*chest, *eyes], scene.now);
                answers[a.answer] = clear;
                kept_now.insert(*key, KeptSight { from: a.from, chest: *chest, eyes: *eyes, clear, cast: true, age: 0 });
            }
            lines.extend(cast.iter().map(|c| c.0));
            counts.kept_would += would.len();
            counts.kept_differs += would.iter().filter(|&&(k, clear)| answers[k] != clear).count();
            answers
        });
        (self.at, self.sights) = (scene.now, kept_now);
        out
    }
}

fn with_the_book(book: &mut SightBook, scene: &Scene, budget: usize, check: bool, counts: &mut Counts, lines: &mut Vec<Ask>) -> [Vec<bool>; 2] {
    book.begin(scene.people.clone(), scene.now, KEEP, budget);
    scene.calls.each_ref().map(|asks| {
        let mut answers = vec![true; asks.len()];
        let cast = book.choose(asks.clone(), &mut answers, check, counts);
        let clear: Vec<bool> = cast.iter().map(|a| world(a.from, book.points(a), scene.now)).collect();
        book.note(&cast, &clear, &mut answers, counts);
        lines.extend(&cast);
        answers
    })
}

/// A small random number source, the same numbers every run (xorshift).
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
}

/// People who come, go, stand and walk, measured again and again.
struct Crowd {
    dice: Dice,
    people: Vec<([f32; 3], u32)>,
    next: u32,
    now: f32,
    /// How many of a hundred walk between two measurements.
    walking: u32,
}

impl Crowd {
    fn new(seed: u64, size: usize, walking: u32) -> Crowd {
        let mut c = Crowd { dice: Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1), people: Vec::new(), next: 0x14, now: 1.0, walking };
        for _ in 0..size {
            c.join();
        }
        c
    }

    fn join(&mut self) {
        let at = std::array::from_fn(|_| self.dice.below(4000) as f32);
        self.people.push((at, self.next));
        self.next += 1 + self.dice.below(500);
    }

    fn scene(&mut self, arrivals: bool) -> Scene {
        // Now and then a slow frame: the answers are too old to be kept.
        self.now += if self.dice.chance(8) { 0.9 } else { 0.25 };
        for n in 0..self.people.len() {
            if self.dice.chance(self.walking) {
                // Some move less than a kept line allows.
                self.people[n].0[self.dice.below(3) as usize] += [1.0, 3.0, 5.0, 60.0][self.dice.below(4) as usize];
            }
        }
        if arrivals && self.people.len() > 2 && self.dice.chance(30) {
            let gone = 1 + self.dice.below(self.people.len() as u32 - 1) as usize;
            self.people.swap_remove(gone);
        }
        if arrivals && self.dice.chance(30) {
            self.join();
        }
        let people: Vec<Seen> = self.people.iter().map(|&(p, id)| Seen { id, chest: [p[0], p[1], p[2] + 70.0], eyes: [p[0], p[1], p[2] + 110.0] }).collect();
        let mut calls = [Vec::new(), Vec::new()];
        for i in 0..people.len() {
            for j in 0..people.len() {
                // Not every pair every time: one out of reach, or in another space.
                if i == j || (arrivals && self.dice.chance(10)) {
                    continue;
                }
                let first = i == 0 || j == 0 || self.dice.chance(3);
                calls[0].push(Ask { answer: calls[0].len(), detector: i, target: j, from: people[i].eyes, camera: false, first });
                if i == 0 && self.dice.chance(60) {
                    let from = std::array::from_fn(|k| people[0].eyes[k] + 100.0);
                    calls[1].push(Ask { answer: calls[1].len(), detector: 0, target: j, from, camera: true, first });
                }
            }
        }
        Scene { people, now: self.now, calls }
    }
}

#[test]
fn the_same_lines_are_cast_and_the_same_answers_given_as_before() {
    let (mut kept, mut deferred, mut new, mut cast) = (0, 0, 0, 0);
    for seed in 1..=60u64 {
        let mut crowd = Crowd::new(seed, 2 + (seed as usize % 23), (seed as u32 * 7) % 101);
        // From none at all to more than there are lines.
        let budget = [0, 5, 20, 60, 512][seed as usize % 5];
        let check = seed % 11 == 0;
        let (mut before, mut book) = (Before::default(), SightBook::default());
        for round in 0..40 {
            let scene = crowd.scene(true);
            let (mut a, mut b) = (Counts::default(), Counts::default());
            let (mut lines_a, mut lines_b) = (Vec::new(), Vec::new());
            let old = before.measure(&scene, budget, check, &mut a, &mut lines_a);
            let new_answers = with_the_book(&mut book, &scene, budget, check, &mut b, &mut lines_b);
            assert_eq!(old, new_answers, "seed {seed}, round {round}");
            assert_eq!(lines_a, lines_b, "seed {seed}, round {round}");
            assert_eq!(a, b, "seed {seed}, round {round}");
            kept += a.kept;
            deferred += a.deferred;
            new += a.deferred_new;
            cast += lines_a.len();
        }
    }
    // The scenes hold every case, or they would prove nothing.
    assert!(kept > 1000 && deferred > 1000 && new > 100 && cast > 1000, "{kept} kept, {deferred} deferred, {new} without an answer, {cast} cast");
}

/// What the choice costs a standing and a walking crowd, before and now.
#[test]
#[ignore = "micro-benchmark; prints timings"]
fn a_crowds_lines() {
    for size in [100, 200, 400] {
        for walking in [0, 100] {
            let mut crowd = Crowd::new(5, size, walking);
            let scenes: Vec<Scene> = (0..12).map(|_| crowd.scene(false)).collect();
            let (mut before, mut book) = (Before::default(), SightBook::default());
            let mut spent = [0.0; 2];
            for (n, s) in scenes.iter().enumerate() {
                let (mut a, mut b) = (Counts::default(), Counts::default());
                let t = std::time::Instant::now();
                let old = before.measure(s, SIGHT_BUDGET, false, &mut a, &mut Vec::new());
                let middle = std::time::Instant::now();
                let new = with_the_book(&mut book, s, SIGHT_BUDGET, false, &mut b, &mut Vec::new());
                let end = std::time::Instant::now();
                assert_eq!((old, a), (new, b));
                // The first rounds only fill the book.
                if n >= 2 {
                    spent[0] += (middle - t).as_secs_f64() * 100.0;
                    spent[1] += (end - middle).as_secs_f64() * 100.0;
                }
            }
            println!("{size} people, {walking} of 100 walk: before {:.2} ms a round, now {:.2} ms", spent[0], spent[1]);
        }
    }
}
