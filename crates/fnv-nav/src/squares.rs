//! Which triangles of a space lie in which square of [`crate::graph::BUCKET`] units: the
//! point index of the nav graph.
//!
//! A worldspace of tens of millions of triangles has millions of squares, and a hash map
//! with a list of its own for each took most of a gigabyte and seconds to fill one triangle
//! at a time. Here the lists lie one behind the other in one array, with the start of each
//! in a second one, and all threads fill them [design]. What changes at run time (regions
//! baked by a mod, [`crate::runtime_patch`]) has whole lists of its own beside them.

use crate::graph::bucket;
use rayon::prelude::*;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// The lowest and the highest square (x, y) a triangle's bounds touch.
pub(crate) type Bounds = [[i32; 2]; 2];

/// A grid may have this many squares for each entry of its lists, and [`FEW`] more, so its
/// starts never take more room than the entries themselves: one piece of navmesh far outside
/// a large worldspace would otherwise make a table of gigabytes. A space with a few triangles
/// far apart (broken data can lie millions of units out) keeps a list for each square that
/// has any [engine choice].
const SPARSE: u64 = 1;
const FEW: u64 = 4096;

/// The squares of a triangle with these corners.
pub(crate) fn bounds(corners: [[f32; 3]; 3]) -> Bounds {
    let of = |k: usize| {
        let v = corners.map(|c| c[k]);
        (bucket(v.into_iter().fold(f32::INFINITY, f32::min)), bucket(v.into_iter().fold(f32::NEG_INFINITY, f32::max)))
    };
    let (x, y) = (of(0), of(1));
    [[x.0, y.0], [x.1, y.1]]
}

/// Every square of `b`, row by row.
fn squares([lo, hi]: Bounds) -> impl Iterator<Item = (i32, i32)> {
    (lo[1]..=hi[1]).flat_map(move |y| (lo[0]..=hi[0]).map(move |x| (x, y)))
}

/// The lists of one space.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Squares {
    built: Grid,
    /// Whole lists of the squares that are not as built.
    changed: HashMap<(i32, i32), Vec<u32>>,
}

/// The lists of a rectangle of squares, row by row, each in ascending order.
#[derive(Debug, Default, PartialEq)]
struct Grid {
    low: [i32; 2],
    size: [usize; 2],
    /// Where each square's list starts in `tris`, and the end of the last.
    start: Vec<u32>,
    tris: Vec<u32>,
    /// One past the highest triangle of the lists.
    past: u32,
}

impl Squares {
    /// The lists of the triangles in `spans`, which are in ascending order and apart. `of`
    /// tells a triangle's squares, `None` for one that is left out.
    pub(crate) fn build(spans: &[Range<u32>], of: impl Fn(u32) -> Option<Bounds> + Sync) -> Squares {
        let (none, no_entries) = ([[i32::MAX; 2], [i32::MIN; 2]], 0u64);
        let (all, entries) = spans
            .par_iter()
            .map(|span| {
                span.clone().filter_map(&of).fold((none, no_entries), |(all, n), b| {
                    let wide = |k: usize| (b[1][k] as i64 - b[0][k] as i64 + 1) as u64;
                    (join(all, b), n + wide(0) * wide(1))
                })
            })
            .reduce(|| (none, no_entries), |a, b| (join(a.0, b.0), a.1 + b.1));
        if entries == 0 {
            return Squares::default();
        }
        let size = [0, 1].map(|k| (all[1][k] as i64 - all[0][k] as i64 + 1) as u64);
        let cells = size[0] * size[1];
        if cells > entries * SPARSE + FEW || entries > u32::MAX as u64 {
            let mut changed: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
            for t in spans.iter().cloned().flatten() {
                for square in of(t).into_iter().flat_map(squares) {
                    changed.entry(square).or_default().push(t);
                }
            }
            return Squares { built: Grid::default(), changed };
        }
        let past = spans.last().map_or(0, |s| s.end);
        let built = Grid { low: all[0], size: size.map(|s| s as usize), start: Vec::new(), tris: Vec::new(), past };
        Squares { built: built.fill(spans, of), changed: HashMap::new() }
    }

    /// The triangles whose bounds touch square (`x`, `y`).
    pub(crate) fn get(&self, x: i32, y: i32) -> &[u32] {
        if !self.changed.is_empty() {
            if let Some(list) = self.changed.get(&(x, y)) {
                return list;
            }
        }
        self.built.get(x, y)
    }

    /// Put triangle `t` behind the others in its squares.
    pub(crate) fn add(&mut self, t: u32, b: Bounds) {
        for (x, y) in squares(b) {
            self.changed.entry((x, y)).or_insert_with(|| self.built.get(x, y).to_vec()).push(t);
        }
    }

    /// Take the triangles `gone` out of every list.
    pub(crate) fn remove(&mut self, gone: Range<u32>) {
        if gone.start < self.built.past {
            for (at, list) in self.built.lists() {
                if list.iter().any(|t| gone.contains(t)) {
                    self.changed.entry(at).or_insert_with(|| list.to_vec());
                }
            }
        }
        let built = &self.built;
        self.changed.retain(|&(x, y), list| {
            list.retain(|t| !gone.contains(t));
            list[..] != *built.get(x, y)
        });
    }
}

fn join(a: Bounds, b: Bounds) -> Bounds {
    [[a[0][0].min(b[0][0]), a[0][1].min(b[0][1])], [a[1][0].max(b[1][0]), a[1][1].max(b[1][1])]]
}

impl Grid {
    /// The place of a square in `start`, if it is in the rectangle.
    fn place(&self, x: i32, y: i32) -> Option<usize> {
        let at = |v: i32, k: usize| usize::try_from(v as i64 - self.low[k] as i64).ok().filter(|&d| d < self.size[k]);
        Some(at(y, 1)? * self.size[0] + at(x, 0)?)
    }

    fn get(&self, x: i32, y: i32) -> &[u32] {
        self.place(x, y).map_or(&[], |c| &self.tris[self.start[c] as usize..self.start[c + 1] as usize])
    }

    /// Every square with its list.
    fn lists(&self) -> impl Iterator<Item = ((i32, i32), &[u32])> {
        self.start.windows(2).enumerate().map(move |(c, w)| {
            let at = |v: usize, k: usize| (self.low[k] as i64 + v as i64) as i32;
            ((at(c % self.size[0], 0), at(c / self.size[0], 1)), &self.tris[w[0] as usize..w[1] as usize])
        })
    }

    fn fill(mut self, spans: &[Range<u32>], of: impl Fn(u32) -> Option<Bounds> + Sync) -> Grid {
        // Count each square's triangles, then give every list its place.
        let next: Vec<AtomicU32> = (0..self.size[0] * self.size[1]).map(|_| AtomicU32::new(0)).collect();
        let each = |put: &(dyn Fn(usize, u32) + Sync)| {
            spans.par_iter().for_each(|span| {
                for t in span.clone() {
                    for (x, y) in of(t).into_iter().flat_map(squares) {
                        put(self.place(x, y).expect("the rectangle holds every triangle"), t);
                    }
                }
            });
        };
        each(&|c, _| {
            next[c].fetch_add(1, Relaxed);
        });
        let mut start = Vec::with_capacity(next.len() + 1);
        let mut sum = 0;
        for n in &next {
            start.push(sum);
            sum += n.swap(sum, Relaxed);
        }
        start.push(sum);
        let tris: Vec<AtomicU32> = (0..sum).map(|_| AtomicU32::new(0)).collect();
        each(&|c, t| tris[next[c].fetch_add(1, Relaxed) as usize].store(t, Relaxed));
        let mut tris: Vec<u32> = tris.into_iter().map(AtomicU32::into_inner).collect();

        // The threads wrote into a square in any order: the same graph every time needs the
        // lists in order.
        let mut rows = Vec::with_capacity(self.size[1]);
        let mut rest = &mut tris[..];
        for (y, starts) in start[..next.len()].chunks(self.size[0]).enumerate() {
            let end = start[(y + 1) * self.size[0]];
            let (lists, after) = std::mem::take(&mut rest).split_at_mut((end - starts[0]) as usize);
            rows.push((starts, end, lists));
            rest = after;
        }
        rows.into_par_iter().for_each(|(starts, end, lists)| {
            for (i, &s) in starts.iter().enumerate() {
                let e = starts.get(i + 1).copied().unwrap_or(end);
                let list = &mut lists[(s - starts[0]) as usize..(e - starts[0]) as usize];
                if !list.is_sorted() {
                    list.sort_unstable();
                }
            }
        });
        (self.start, self.tris) = (start, tris);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    type Plain = HashMap<(i32, i32), Vec<u32>>;

    /// The lists of triangles 0 to `n`.
    fn first(n: usize, of: impl Fn(u32) -> Option<Bounds> + Sync) -> Squares {
        Squares::build(std::slice::from_ref(&(0..n as u32)), of)
    }

    /// The index as one list for each square, filled one triangle at a time.
    fn plain(tris: &[Option<Bounds>]) -> Plain {
        let mut m = Plain::new();
        for (t, b) in tris.iter().enumerate() {
            for square in b.iter().copied().flat_map(squares) {
                m.entry(square).or_default().push(t as u32);
            }
        }
        m
    }

    fn same(s: &Squares, m: &Plain, around: Range<i32>) {
        for y in around.clone() {
            for x in around.clone() {
                assert_eq!(s.get(x, y), m.get(&(x, y)).map_or(&[][..], |v| v), "square {x}, {y}");
            }
        }
    }

    /// Triangles up to a few squares wide, some left out.
    fn some_triangles(most: usize) -> impl Strategy<Value = Vec<Option<Bounds>>> {
        let one = (-20i32..20, -20i32..20, 0i32..4, 0i32..3);
        prop::collection::vec(prop::option::weighted(0.9, one.prop_map(|(x, y, w, h)| [[x, y], [x + w, y + h]])), 0..most)
    }

    proptest! {
        #[test]
        fn lists_are_those_of_a_plain_map(tris in some_triangles(300), cuts in prop::collection::vec(0usize..300, 0..6)) {
            let mut cuts: Vec<u32> = cuts.into_iter().map(|c| c.min(tris.len()) as u32).chain([0, tris.len() as u32]).collect();
            cuts.sort_unstable();
            let spans: Vec<_> = cuts.windows(2).map(|w| w[0]..w[1]).collect();
            let s = Squares::build(&spans, |t| tris[t as usize]);
            same(&s, &plain(&tris), -25..30);
        }

        #[test]
        fn adding_and_removing_is_as_in_a_plain_map(built in some_triangles(80), added in some_triangles(30), gone in (0u32..110, 0u32..40)) {
            let mut s = first(built.len(), |t| built[t as usize]);
            let mut all = built.clone();
            for b in &added {
                if let Some(b) = b {
                    s.add(all.len() as u32, *b);
                }
                all.push(*b);
            }
            same(&s, &plain(&all), -25..30);
            // Also triangles that were built, as a region under a navmesh's own FormID does.
            let gone = gone.0..gone.0 + gone.1;
            s.remove(gone.clone());
            for t in gone {
                if let Some(b) = all.get_mut(t as usize) {
                    *b = None;
                }
            }
            same(&s, &plain(&all), -25..30);
            s.remove(built.len() as u32..all.len() as u32);
            all.truncate(built.len());
            same(&s, &plain(&all), -25..30);
        }
    }

    #[test]
    fn as_built_again_once_a_region_is_gone() {
        let mut s = first(2, |t| Some([[t as i32, 0], [t as i32 + 1, 0]]));
        s.add(2, [[1, 0], [3, 1]]);
        assert_eq!(s.get(1, 0), [0, 1, 2]);
        s.remove(2..3);
        assert!(s.changed.is_empty());
        assert_eq!(s.get(1, 0), [0, 1]);
    }

    #[test]
    fn nothing_at_all_and_far_outside() {
        let none = Squares::build(&[], |_| None);
        assert!(none.get(0, 0).is_empty());
        let one = first(1, |_| Some([[-1, -1], [-1, -1]]));
        assert_eq!(one.get(-1, -1), [0]);
        assert!(one.get(i32::MIN, i32::MAX).is_empty());
    }

    #[test]
    fn two_triangles_far_apart_take_no_grid() {
        let far = [[0, 0], [19_000, 19_000]];
        let s = first(2, |t| Some([far[t as usize]; 2]));
        assert!(s.built.start.is_empty());
        assert_eq!((s.get(0, 0), s.get(19_000, 19_000)), (&[0][..], &[1][..]));
    }

    #[test]
    fn a_stray_piece_far_outside_makes_no_large_table() {
        // A full block of 100 by 100 squares with two triangles in each, and one triangle at `x`.
        let block = 2 * 100 * 100u32;
        let with_stray = |x: i32| {
            let of = move |t: u32| if t < block { [[(t / 2 % 100) as i32, (t / 200) as i32]; 2] } else { [[x, 99]; 2] };
            (first(block as usize + 1, move |t| Some(of(t))), plain(&(0..=block).map(|t| Some(of(t))).collect::<Vec<_>>()))
        };
        for x in [100, 150, 500, 1_000, 1_000_000] {
            let (s, m) = with_stray(x);
            let table = s.built.start.len();
            assert!(table <= block as usize + 1 + FEW as usize + 1, "{table} starts with a stray piece at {x}");
            // The whole block near by still gets its table, and the lists are right either way.
            assert_eq!(table > 0, x <= 150, "stray piece at {x}");
            same(&s, &m, -2..102);
            assert_eq!(s.get(x, 99), [block]);
        }
    }

    #[test]
    fn bounds_of_corners() {
        assert_eq!(bounds([[0.0, -1.0, 5.0], [511.0, 0.0, 5.0], [1024.0, 3.0, 5.0]]), [[0, -1], [2, 0]]);
    }
}
