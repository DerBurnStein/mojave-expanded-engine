//! Where the planks, boards or bricks of a face end at its edge, read from the picture on it.
//!
//! A joint between two planks is a line in the picture that runs away from the edge and is darker than the wood on both
//! sides of it (a mortar line may be lighter instead). So: go along the edge, look at each place in many depths, and
//! let every depth vote whether it is darker (lighter) there than a little further on both sides. A stain or a knot
//! wins at a few depths, a joint at nearly all of them.

/// A picture, or a small version of it.
pub struct Picture {
    pub width: usize,
    pub height: usize,
    /// Brightness row by row, 0 to 255.
    pub light: Vec<u8>,
    /// What is cut out: 0 where there is nothing. Empty for a picture without holes.
    pub alpha: Vec<u8>,
}

impl Picture {
    /// Between the four nearest dots; the picture repeats.
    pub fn at(&self, uv: [f32; 2]) -> f32 {
        self.between(&self.light, uv)
    }
    /// 0 for a hole, 1 where the picture is solid.
    pub fn there(&self, uv: [f32; 2]) -> f32 {
        if self.alpha.is_empty() { 1.0 } else { self.between(&self.alpha, uv) / 255.0 }
    }
    fn between(&self, of: &[u8], uv: [f32; 2]) -> f32 {
        // The dot before the place, the one after it, and how far it is from the first.
        let split = |v: f32, n: usize| {
            let x = (v - v.floor()) * n as f32 - 0.5;
            let i = if x < 0.0 { n - 1 } else { (x as usize).min(n - 1) };
            (i, if i + 1 == n { 0 } else { i + 1 }, x - x.floor())
        };
        if !(uv[0].is_finite() && uv[1].is_finite()) || of.len() < self.width * self.height || of.is_empty() {
            return 0.0;
        }
        let ((x0, x1, fx), (y0, y1, fy)) = (split(uv[0], self.width), split(uv[1], self.height));
        let dot = |x: usize, y: usize| of[y * self.width + x] as f32;
        (dot(x0, y0) * (1.0 - fx) + dot(x1, y0) * fx) * (1.0 - fy) + (dot(x0, y1) * (1.0 - fx) + dot(x1, y1) * fx) * fy
    }
}

/// Places looked at for each unit of length.
const FINE: f32 = 4.0;
/// This share of the depths must agree.
const AGREE: f32 = 0.72;
/// Joints nearer to each other than this are one (a groove has two dark sides).
const NARROWEST: f32 = 2.6;
/// Courses higher than this are not planks or bricks.
const WIDEST: f32 = 40.0;

/// Depths that vote.
const DEPTHS: usize = 16;
/// One to two units: so far away is the wood on both sides of a joint.
const AWAY: usize = 8;

/// How many depths say that a place is darker, or brighter, than what is beside it.
struct Votes {
    dark: Vec<f32>,
    bright: Vec<f32>,
}

impl Votes {
    /// `mean`: a twelfth of the picture's usual brightness is the least that counts as a line.
    fn count(&mut self, row: &[f32], i: usize, mean: f32) {
        let average = |from: usize, to: usize| {
            let part = &row[from.min(row.len())..to.min(row.len())];
            (!part.is_empty()).then(|| part.iter().sum::<f32>() / part.len() as f32)
        };
        let least = (mean / 12.0).max(2.0);
        let before = average(i.saturating_sub(AWAY), (i + 1).saturating_sub(AWAY / 2));
        let (Some(before), Some(after)) = (before, average(i + AWAY / 2, i + AWAY + 1)) else { return };
        let here = average(i.saturating_sub(1), i + 2).unwrap_or(mean);
        if here < before.min(after) - least {
            self.dark[i] += 1.0;
        }
        if here > before.max(after) + least {
            self.bright[i] += 1.0;
        }
    }
}

/// The joints that end at an edge of `length` units, as distances from its start. `light(along, deep)` is the
/// brightness of the face at a place. Empty when the picture shows none that run up to the edge.
pub fn joints(length: f32, deepest: f32, light: impl Fn(f32, f32) -> f32) -> Vec<f32> {
    let n = (length * FINE) as usize;
    if n < 24 || deepest < 3.0 {
        return Vec::new();
    }
    let depths: Vec<f32> = (0..DEPTHS).map(|i| 0.8 + (deepest - 1.0) * (i as f32 + 0.5) / DEPTHS as f32).collect();
    let mut votes = Votes { dark: vec![0.0; n], bright: vec![0.0; n] };
    let place = |i: usize| (i as f32 + 0.5) / FINE;
    // First a few depths along the whole edge, then the others only near places where those saw something.
    let (some, rest): (Vec<_>, Vec<_>) = depths.iter().enumerate().partition(|(i, _)| i % 4 == 1);
    let mut row = vec![f32::NAN; n];
    let mut mean = 0.0;
    for (_, d) in &some {
        row.iter_mut().enumerate().for_each(|(i, r)| *r = light(place(i), **d));
        let m = row.iter().sum::<f32>() / n as f32;
        mean += m / some.len() as f32;
        (0..n).for_each(|i| votes.count(&row, i, m));
    }
    let near: Vec<usize> = (0..n).filter(|i| (i.saturating_sub(2)..(i + 3).min(n)).any(|j| votes.dark[j].max(votes.bright[j]) >= 2.0)).collect();
    let mut asked = vec![false; n];
    near.iter().for_each(|i| asked[i.saturating_sub(AWAY)..(i + AWAY + 1).min(n)].fill(true));
    for (_, d) in &rest {
        row.iter_mut().zip(&asked).enumerate().filter(|(_, (_, a))| **a).for_each(|(i, (r, _))| *r = light(place(i), **d));
        near.iter().for_each(|i| votes.count(&row, *i, mean));
    }
    let (dark, bright) = (votes.dark, votes.bright);
    let share = 1.0 / depths.len() as f32;
    let (a, b) = (peaks(&dark, share), peaks(&bright, share));
    let best = if b.len() > a.len() + a.len() / 2 { b } else { a };
    // Planks lie at a steady distance: a few lines anywhere are not courses.
    let gaps: Vec<f32> = best.windows(2).map(|w| w[1] - w[0]).collect();
    if best.len() < 2 || gaps.is_empty() {
        return if best.len() == 1 && length < 2.0 * WIDEST { best } else { Vec::new() };
    }
    let mut sorted = gaps.clone();
    sorted.sort_by(f32::total_cmp);
    let usual = sorted[sorted.len() / 2];
    let covered: f32 = gaps.iter().filter(|g| **g < 2.4 * usual).sum();
    if usual > WIDEST || covered < 0.5 * length.min(400.0) && best.len() < 4 {
        return Vec::new();
    }
    best
}

fn peaks(votes: &[f32], share: f32) -> Vec<f32> {
    let mut out: Vec<(f32, f32)> = Vec::new();
    let mut i = 0;
    while i < votes.len() {
        if votes[i] * share < AGREE {
            i += 1;
            continue;
        }
        let from = i;
        let mut best = 0.0f32;
        while i < votes.len() && votes[i] * share >= AGREE * 0.8 {
            best = best.max(votes[i] * share);
            i += 1;
        }
        let at = (from + i) as f32 * 0.5 / FINE;
        match out.last_mut() {
            Some(last) if at - last.0 < NARROWEST => {
                if best > last.1 {
                    *last = (at, best);
                }
            }
            _ => out.push((at, best)),
        }
    }
    out.into_iter().map(|x| x.0).collect()
}
