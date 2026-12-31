//! The rough colours of a picture packed as BC7: one dot for each block of 4 x 4, which is all that the search for
//! joints and holes needs.
//!
//! A block holds one to three pairs of end colours, and for each of its 16 dots how far it lies between the two of its
//! pair. With one pair (modes 4 to 6) the mean of the dots is exact but for rounding. With several pairs the block
//! names a pattern that says which dot belongs to which pair; that is not looked up, the mean of all end colours is
//! taken instead.

/// Pairs, bits of the pattern, of a turn of the channels, of the choice of index lists, of a colour channel, of alpha,
/// extra low bits (0: none, 1: one for each end, 2: one for each pair), bits of an index, of an index in the second
/// list. In the order of the modes.
const MODES: [[usize; 9]; 8] = [
    [3, 4, 0, 0, 4, 0, 1, 3, 0],
    [2, 6, 0, 0, 6, 0, 2, 3, 0],
    [3, 6, 0, 0, 5, 0, 0, 2, 0],
    [2, 6, 0, 0, 7, 0, 1, 2, 0],
    [1, 0, 2, 1, 5, 6, 0, 2, 3],
    [1, 0, 2, 0, 7, 8, 0, 2, 2],
    [1, 0, 0, 0, 7, 7, 1, 4, 0],
    [2, 6, 0, 0, 5, 5, 1, 2, 0],
];

/// The mean colour of a block, red to alpha. A block of no known mode is empty: nothing, and clear.
pub fn mean(block: [u8; 16]) -> [u8; 4] {
    let bits = u128::from_le_bytes(block);
    let mode = block[0].trailing_zeros() as usize;
    let Some(&[pairs, pattern, turn, choice, colour, alpha, low, index, second]) = MODES.get(mode) else { return [0; 4] };
    let mut at = mode + 1 + pattern;
    let mut take = |n: usize| {
        let v = (bits >> at) as u32 & ((1u32 << n) - 1);
        at += n;
        v
    };
    let (turn, choice) = (take(turn), take(choice));
    // For each channel all ends, two for each pair.
    let mut ends = [[0u32; 6]; 4];
    for (k, channel) in ends.iter_mut().enumerate() {
        channel[..2 * pairs].iter_mut().for_each(|e| *e = take(if k < 3 { colour } else { alpha }));
    }
    let extra: [u32; 6] = match low {
        1 => std::array::from_fn(|i| if i < 2 * pairs { take(1) } else { 0 }),
        2 => {
            let of = [take(1), take(1)];
            std::array::from_fn(|i| of[(i / 2).min(1)])
        }
        _ => [0; 6],
    };
    let full = |k: usize, i: usize| {
        let (n, v) = (if k < 3 { colour } else { alpha }, ends[k][i]);
        match (n, low) {
            (0, _) => 255.0,
            (_, 0) => v as f32 * 255.0 / ((1u32 << n) - 1) as f32,
            _ => (v << 1 | extra[i]) as f32 * 255.0 / ((2u32 << n) - 1) as f32,
        }
    };
    // How far the dots lie from the first end to the second in the mean, for each of the two lists.
    let share = if pairs == 1 {
        let mut list = |n: usize| {
            // The first index lacks its top bit, which is always 0.
            let sum: u32 = (0..16).map(|i| if n == 0 { 0 } else { take(n - usize::from(i == 0)) }).sum();
            if n == 0 { 0.5 } else { sum as f32 / (16 * ((1u32 << n) - 1)) as f32 }
        };
        [list(index), list(second)]
    } else {
        [0.5; 2]
    };
    let (of_colour, of_alpha) = match (second, choice) {
        (0, _) => (share[0], share[0]),
        (_, 0) => (share[0], share[1]),
        _ => (share[1], share[0]),
    };
    let mut out: [u8; 4] = std::array::from_fn(|k| {
        let part = if k < 3 { of_colour } else { of_alpha };
        let sum: f32 = (0..pairs).map(|p| full(k, 2 * p) * (1.0 - part) + full(k, 2 * p + 1) * part).sum();
        (sum / pairs as f32).round() as u8
    });
    if turn > 0 {
        out.swap(3, turn as usize - 1);
    }
    out
}

/// A step of a picture, `width` by `height` dots: one colour for each block. Nothing when there are too few bytes.
pub fn means(bytes: &[u8], width: usize, height: usize) -> Option<(usize, usize, Vec<[u8; 4]>)> {
    let (w, h) = (width.div_ceil(4), height.div_ceil(4));
    let blocks = bytes.as_chunks::<16>().0.get(..w.checked_mul(h)?)?;
    (w * h > 0).then(|| (w, h, blocks.iter().map(|b| mean(*b)).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes a block bit by bit, as the modes above read it.
    fn block(mode: usize, fields: &[(usize, u32)]) -> [u8; 16] {
        let mut bits = 1u128 << mode;
        let mut at = mode + 1;
        for (n, v) in fields {
            assert!(*v < 1 << n);
            bits |= u128::from(*v) << at;
            at += n;
        }
        assert!(at <= 128, "{at} bits");
        bits.to_le_bytes()
    }

    /// The bits of every mode fill the block exactly: a wrong number in the table shows here.
    #[test]
    fn every_mode_has_128_bits() {
        for (mode, [pairs, pattern, turn, choice, colour, alpha, low, index, second]) in MODES.into_iter().enumerate() {
            let ends = 2 * pairs * (3 * colour + alpha);
            // Each pair's first dot lacks a bit in the first list; the second list has one such dot.
            let indices = 16 * index - pairs + if second > 0 { 16 * second - 1 } else { 0 };
            assert_eq!(mode + 1 + pattern + turn + choice + ends + [0, 2 * pairs, pairs][low] + indices, 128, "mode {mode}");
        }
    }

    /// One colour everywhere, in every mode: all ends the same, whatever the pattern and the indices say.
    #[test]
    fn one_colour_comes_back_from_every_mode() {
        for (mode, &[pairs, pattern, turn, choice, colour, alpha, low, ..]) in MODES.iter().enumerate() {
            let want = [200.0f32, 90.0, 30.0, 170.0];
            let mut fields = vec![(pattern, (1 << pattern) - 1), (turn, 0), (choice, 0)];
            for (k, want) in want.iter().enumerate() {
                let n = if k < 3 { colour } else { alpha };
                let v = (want / 255.0 * ((1u32 << n) - 1) as f32).round() as u32;
                fields.extend(vec![(n, v); 2 * pairs]);
            }
            fields.extend(vec![(1, 0); [0, 2 * pairs, pairs][low]]);
            // What is left are indices: any.
            let used: usize = mode + 1 + fields.iter().map(|f| f.0).sum::<usize>();
            let mut b = u128::from_le_bytes(block(mode, &fields));
            b |= ((0x5A5A_1234_9876_ABCD_u128 << 64) | 0x1357_9BDF_0246_8ACE) << used;
            let got = mean(b.to_le_bytes());
            let step = |n: usize| if n == 0 { 0.0 } else { 256.0 / (1u32 << n) as f32 + 1.0 };
            for k in 0..4 {
                let (n, want) = if k < 3 { (colour, want[k]) } else { (alpha, if alpha == 0 { 255.0 } else { want[3] }) };
                assert!((got[k] as f32 - want).abs() <= step(n), "mode {mode}, channel {k}: {got:?}");
            }
        }
    }

    /// One pair from black to white: the mean follows the indices.
    #[test]
    fn with_one_pair_the_mean_is_that_of_the_dots() {
        let six = |dark: usize| {
            let mut f = vec![(7, 0), (7, 127), (7, 0), (7, 127), (7, 0), (7, 127), (7, 127), (7, 127), (1, 0), (1, 1)];
            f.extend((0..16).map(|i| (if i == 0 { 3 } else { 4 }, if i < dark { 0 } else if i == 0 { 7 } else { 15 })));
            mean(block(6, &f))
        };
        assert_eq!(six(16)[..3], [0, 0, 0]);
        assert!((six(8)[0] as i32 - 128).abs() <= 1, "{:?}", six(8));
        assert!(six(1)[1] > 235 && six(1)[3] >= 254);
        // Alpha has a list of its own in mode 5, and may have changed places with red.
        let five = |turn: u32| {
            let mut f = vec![(2, turn), (7, 0), (7, 127), (7, 0), (7, 127), (7, 0), (7, 127), (8, 0), (8, 255)];
            f.extend((0..16).map(|i| (if i == 0 { 1 } else { 2 }, 0)));
            f.extend((0..16).map(|i| (if i == 0 { 1 } else { 2 }, if i == 0 { 1 } else { 3 })));
            mean(block(5, &f))
        };
        let (plain, turned) = (five(0), five(1));
        assert!(plain[..3] == [0, 0, 0] && plain[3] > 240, "{plain:?}");
        assert!(turned[0] == plain[3] && turned[3] == 0 && turned[1] == 0, "{turned:?}");
        // Mode 4 may give the colours the longer list.
        let four = |choice: u32| {
            let mut f = vec![(2, 0), (1, choice), (5, 0), (5, 31), (5, 0), (5, 31), (5, 0), (5, 31), (6, 0), (6, 63)];
            f.extend((0..16).map(|i| (if i == 0 { 1 } else { 2 }, 0)));
            f.extend((0..16).map(|i| (if i == 0 { 2 } else { 3 }, if i == 0 { 3 } else { 7 })));
            mean(block(4, &f))
        };
        assert!(four(0)[0] == 0 && four(0)[3] > 240 && four(1)[0] > 240 && four(1)[3] == 0, "{:?} {:?}", four(0), four(1));
    }

    #[test]
    fn what_is_no_picture_is_none() {
        assert_eq!(mean([0; 16]), [0; 4]);
        assert!(means(&[0; 31], 8, 4).is_none() && means(&[], 0, 0).is_none() && means(&[0; 16], usize::MAX, 8).is_none());
        let (w, h, dots) = means(&[0x40; 32], 5, 3).unwrap();
        assert_eq!((w, h, dots.len()), (2, 1, 2));
        // Any bytes at all: no crash.
        let mut x = 1u32;
        for _ in 0..20_000 {
            mean(std::array::from_fn(|_| { x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); (x >> 24) as u8 }));
        }
    }
}
