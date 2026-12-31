//! How wood breaks across its grain: two or three long wide splinters, some short stubs between them, all leaning one
//! way, and one side of the board longer than the other.

use super::shape::Dice;

/// One splinter. Places are units across the board from one of its long sides, and units beyond its end.
#[derive(Clone, Copy, Debug)]
pub struct Splinter {
    /// From where to where it grows out of the board. The splinters of an end lie side by side and leave nothing out.
    pub foot: [f32; 2],
    /// It keeps most of its width up to here: from, to, and how far out.
    pub shoulder: [f32; 3],
    /// Its end: where across, and how far out.
    pub tip: [f32; 2],
}

/// The splinters at the end of a board `wide` units wide. Long ones reach `longest` units at most; most of them are on
/// one `side`: 1 for where the places across are large, -1 for where they are small.
pub fn splinters(wide: f32, longest: f32, side: f32, dice: &mut Dice) -> Vec<Splinter> {
    let mut widths = Vec::new();
    let mut sum = 0.0;
    // Wide and narrow ones, never three of a sort in a row.
    let mut before = [None; 2];
    while sum < wide - 0.5 {
        let broad = if before[0].is_some() && before[0] == before[1] { before[0] == Some(false) } else { dice.chance(0.45) };
        before = [before[1], Some(broad)];
        let w = if broad { dice.range(1.5, 2.8) } else { dice.range(0.4, 0.95) };
        widths.push(w);
        sum += w;
    }
    let fit = wide / sum.max(1e-3);
    let lean = side * dice.range(0.04, 0.17) * if dice.chance(0.3) { -1.0 } else { 1.0 };
    let mut from = 0.0;
    // For each its foot, where it is between the short side of the board (0) and the long one (1), and its rank.
    let feet: Vec<([f32; 2], f32, f32)> = widths
        .into_iter()
        .map(|w| {
            let foot = [from, from + w * fit];
            from = foot[1];
            let on = 0.5 + side * ((foot[0] + foot[1]) / wide - 1.0) * 0.5;
            (foot, on, 0.5 * w + 1.6 * on + 1.2 * dice.roll())
        })
        .collect();
    let mut order: Vec<f32> = feet.iter().map(|f| f.2).collect();
    order.sort_by(|a, b| b.total_cmp(a));
    let long = order.get(if dice.chance(0.5) { 1 } else { 2 }).or(order.last()).copied().unwrap_or(0.0);
    feet.into_iter()
        .map(|(foot, on, rank)| {
            let l = if rank >= long { longest * dice.range(0.5, 1.0) * (0.55 + 0.45 * on) } else { longest * dice.range(0.05, 0.26) * (0.6 + 0.5 * on) };
            let w = foot[1] - foot[0];
            let up = l * dice.range(0.3, 0.72);
            let lost = [dice.range(0.02, 0.3), dice.range(0.02, 0.3)];
            let within = |x: f32| x.clamp(0.0, wide);
            let shoulder = [within(foot[0] + lost[0] * w + lean * up), within(foot[1] - lost[1] * w + lean * up), up];
            // It ends at the side it leans to.
            let end = foot[0] + w * if lean > 0.0 { dice.range(0.6, 0.95) } else { dice.range(0.05, 0.4) };
            Splinter { foot, shoulder, tip: [within(end + lean * l), l] }
        })
        .collect()
}
