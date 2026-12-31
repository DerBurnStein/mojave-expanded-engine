//! Corners of wooden walls. Most houses have two boards nailed over each corner: a little warped, chipped along their
//! edges, in pieces, and gone for a stretch here and there, where the ends of the planks show. The others have the
//! open ends of their planks: some flush, some standing out, some split or broken off, with gaps between them.

use super::courses::joints;
use super::shape::{Added, Cover, Dice, Face, Site, Wave, UNDER};
use super::splinters::splinters;
use super::v3::V3;

/// Of all models with wooden corners, this share has corner boards.
pub(super) const BOARDS: f32 = 0.75;
/// Of all corners with boards, this share lacks them for a stretch.
const GAPS: f32 = 1.0 / 3.0;
/// A shadow lies this far before the wall.
const SHADOW: f32 = 0.1;

/// The shape of a corner between two wooden faces; nothing where the picture shows no planks.
pub(super) fn corner(site: &Site, seed: u64, dice: &mut Dice, out: &mut [Added]) -> Option<Cover> {
    // All corners of a model agree.
    let mut own = Dice::new(!seed, V3::default());
    let boards = own.chance(BOARDS);
    let upright = site.edge.direction().2.abs() > 0.8 && site.faces.iter().all(|f| f.side.normal.2.abs() < 0.4);
    let room = site.faces.iter().all(|f| f.side.depth > 14.0) && site.length > 36.0 && !site.edge.opening;
    if boards && upright && room {
        let wide = own.range(7.2, 9.4);
        let grains: Vec<Option<Grain>> = site.faces.iter().zip(&site.rows).map(|(f, r)| Grain::of(f, r, site.length, wide, dice)).collect();
        if let [Some(a), Some(b)] = &grains[..] {
            return Some(boarded(site, [a, b], wide, dice, out));
        }
    }
    ends(site, &[[0.0, site.length]], dice, out)
}

/// Which part of a face's picture a board gets: its grain has to run along the board, but the planks of the wall run
/// away from the corner. So the board's length is laid along one plank, to and fro as far as that goes.
struct Grain {
    /// The plank, as distances along the edge; or, when the planks run along the edge, as depths.
    plank: [f32; 2],
    /// How far into the wall the plank goes; 0 when it runs along the edge.
    reach: f32,
    shift: f32,
    wide: f32,
}

impl Grain {
    fn of(face: &Face, rows: &[f32], length: f32, wide: f32, dice: &mut Dice) -> Option<Grain> {
        let picture = face.skin.picture?;
        let bright = |s: f32, d: f32| picture.at(face.picture(s, d));
        let mut best: Option<(f32, Grain)> = None;
        for w in rows.windows(2).filter(|w| w[1] - w[0] > 4.0 && w[1] - w[0] < 30.0) {
            let middle = (w[0] + w[1]) * 0.5;
            let mut reach = 2.0;
            while reach < 260.0 && face.inside(middle, reach + 5.0) && face.smooth([middle, 1.0], [middle, reach + 5.0]) {
                reach += 5.0;
            }
            if reach < 12.0 {
                continue;
            }
            // Bright ones, so that a board stands out from its wall; long ones; wide enough ones; and chance.
            let light = (0..10).map(|i| bright(middle, 1.0 + (reach - 2.0) * i as f32 / 10.0)).sum::<f32>() / 10.0;
            let worth = (light + 8.0) * (reach / 70.0).min(1.0) * ((w[1] - w[0] - 1.2) / wide).min(1.0) * dice.range(0.85, 1.0);
            if best.as_ref().is_none_or(|b| worth > b.0) {
                best = Some((worth, Grain { plank: [w[0] + 0.7, w[1] - 0.7], reach: reach - 2.0, shift: 0.0, wide }));
            }
        }
        if let Some((_, mut grain)) = best {
            grain.shift = dice.range(0.0, grain.reach);
            return Some(grain);
        }
        // Planks that stand upright: the joints lie across, at steady depths.
        let deep = face.side.depth;
        let across = joints(deep, length.min(60.0), |d, s| bright(s, d));
        let w = across.windows(2).filter(|w| w[1] - w[0] > 4.0).max_by(|a, b| (a[1] - a[0]).total_cmp(&(b[1] - b[0])))?;
        Some(Grain { plank: [w[0] + 0.7, w[1] - 0.7], reach: 0.0, shift: 0.0, wide })
    }
    /// The place of the face (along, deep) whose picture belongs to the board's place.
    /// `lead`: how far the board runs past the corner.
    fn at(&self, s: f32, d: f32, lead: f32) -> (f32, f32) {
        let wide = self.wide + lead;
        let [a, b] = self.plank;
        // Not wider than it is: a plank that is wider than the board is cut, not squeezed.
        let across = a + ((d + lead) / wide).clamp(0.0, 1.0) * (b - a).min(wide);
        if self.reach <= 0.0 {
            return (s, across);
        }
        let x = (s + self.shift).rem_euclid(2.0 * self.reach);
        (across, 1.0 + if x > self.reach { 2.0 * self.reach - x } else { x })
    }
    /// The places where it turns back.
    fn turns(&self, from: f32, to: f32) -> Vec<f32> {
        if self.reach <= 0.0 {
            return Vec::new();
        }
        let first = ((from + self.shift) / self.reach).ceil() as i32;
        (first..first + 60).map(|k| k as f32 * self.reach - self.shift).take_while(|s| *s < to).collect()
    }
}

/// One board, from one end to the other.
struct Board<'a> {
    face: &'a Face<'a>,
    grain: &'a Grain,
    from: f32,
    to: f32,
    wide: f32,
    /// How far it runs past the corner.
    beyond: f32,
    thick: f32,
    /// How far its ends have come off the wall.
    lift: [f32; 2],
    /// Broken off, not sawn.
    broken: [bool; 2],
    tone: f32,
}

fn boarded(site: &Site, grains: [&Grain; 2], wide: f32, dice: &mut Dice, out: &mut [Added]) -> Cover {
    let length = site.length;
    // The board on one side runs past the corner and covers the end of the other.
    let over = usize::from(dice.chance(0.5));
    // Where both are gone: at one corner in three, more than once only on long ones.
    let mut gone: Vec<[f32; 2]> = Vec::new();
    if length > 60.0 && dice.chance(GAPS) {
        let n = 1 + usize::from(length > 260.0 && dice.chance(0.5));
        for i in 0..n {
            let long = dice.range(16.0, 46.0).min(length * 0.24);
            let share = length / n as f32;
            let at = share * i as f32 + dice.range(0.12, 0.88) * (share - long);
            gone.push([at, at + long]);
        }
    }
    let thick = [dice.range(1.9, 2.5), dice.range(1.4, 1.9)];
    let mut cover = Cover::default();
    for (k, side) in [over, 1 - over].into_iter().enumerate() {
        // Each of the two ends a little elsewhere.
        let mut spans = vec![[0.15, length - 0.15]];
        for g in &gone {
            let last = spans.pop().unwrap_or([0.0, 0.0]);
            let cut = [g[0] - dice.range(-3.0, 4.0), g[1] + dice.range(-3.0, 4.0)];
            spans.push([last[0], cut[0].max(last[0])]);
            spans.push([cut[1].min(last[1]), last[1]]);
        }
        for (i, span) in spans.iter().enumerate() {
            if span[1] - span[0] < 9.0 {
                continue;
            }
            // Long ones are of two or three pieces.
            let long = span[1] - span[0];
            let mut cuts = vec![span[0]];
            if long > 84.0 && dice.chance(0.75) {
                cuts.push(span[0] + long * dice.range(0.3, 0.7));
            }
            cuts.push(span[1]);
            for (j, c) in cuts.windows(2).enumerate() {
                let ragged = [j == 0 && i > 0, j + 2 == cuts.len() && i + 1 < spans.len()];
                let far = (site.most(c[0]).min(site.most(c[1])) - 3.0) * 0.6;
                let t = thick[k] + dice.range(-0.2, 0.25);
                let mut lift = [0, 1].map(|_| if dice.chance(0.4) { dice.range(0.1, 0.5 + far) } else { dice.range(0.0, 0.12) });
                if j > 0 {
                    lift[0] = lift[0].max(dice.range(0.0, 0.35));
                }
                let broken = ragged.map(|r| r && dice.chance(0.7));
                let beyond = if k == 0 { thick[1] + dice.range(0.2, 0.75) } else { -0.12 };
                let board = Board {
                    face: &site.faces[side],
                    grain: grains[side],
                    from: c[0] + if j > 0 { dice.range(0.15, 0.5) } else { 0.0 },
                    to: c[1],
                    wide: wide + dice.range(-0.35, 0.35) + if k == 0 { 0.0 } else { 0.6 },
                    beyond,
                    thick: t,
                    lift,
                    broken,
                    tone: dice.range(0.92, 1.2),
                };
                cover.boards[side].push([board.from, board.to, board.wide]);
                board.build(site, dice, &mut out[site.edge.sides[side].part]);
            }
        }
    }
    // The planks show where the boards are gone.
    if let Some(c) = ends(site, &gone, dice, out) {
        (cover.high, cover.planks) = (c.high, c.planks);
    }
    cover.high = cover.high.max(0.3);
    cover
}

impl Board<'_> {
    fn build(&self, site: &Site, dice: &mut Dice, out: &mut Added) {
        const BEVEL: f32 = 0.32;
        let (face, long) = (self.face, self.to - self.from);
        let (n, m, along) = (face.side.normal, face.side.inward, face.along);
        // Rows: steady steps, chips, and where the picture turns back. For each: what is chipped off the long edge on
        // the wall, and off the one at the corner.
        let steps = (long / (24.0 * site.spare)).ceil().max(1.0) as usize;
        let mut rows: Vec<(f32, f32, f32)> = (0..=steps).map(|i| (self.from + long * i as f32 / steps as f32, 0.0, 0.0)).collect();
        for corner in [false, true] {
            let mut s = self.from + dice.range(3.0, 34.0) * site.spare;
            while s < self.to - 5.0 {
                let l = dice.range(2.5, 12.0).min(self.to - s - 2.0);
                let deep = dice.range(0.5, 1.0) * if corner { 1.15 } else { 1.3 } * (l / 6.0).min(1.0);
                for (t, k) in [(0.0, 0.0), (dice.range(0.06, 0.3), 1.0), (dice.range(0.5, 0.8), dice.range(0.35, 0.8)), (1.0, 0.0)] {
                    rows.push((s + l * t, if corner { 0.0 } else { deep * k }, if corner { deep * k } else { 0.0 }));
                }
                s += l + dice.range(14.0, 62.0) * site.spare;
            }
        }
        rows.extend(self.grain.turns(self.from + 1.0, self.to - 1.0).into_iter().map(|s| (s, 0.0, 0.0)));
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        rows.dedup_by(|b, a| b.0 - a.0 < 0.25 && b.0 > self.from + 0.3 && { a.1 = a.1.max(b.1); a.2 = a.2.max(b.2); true });
        let (bend, sway) = (Wave::new(dice, long, 46.0), Wave::new(dice, long, 30.0));
        let last = rows.len() - 1;
        // The two ends: what each of the four columns lacks. A broken one is longer on one side.
        let sides = [0, 1].map(|_| if dice.chance(0.5) { 1.0f32 } else { -1.0 });
        let ends: [[f32; 4]; 2] = [0, 1].map(|e| {
            let tilt = dice.range(-0.35, 0.35);
            let depth = dice.range(1.2, 3.6).min(long * 0.2);
            let short = |c: usize| 0.5 - sides[e] * (c as f32 / 3.0 - 0.5);
            std::array::from_fn(|c| if self.broken[e] { depth * (0.75 * short(c) + 0.4 * dice.roll()) } else { (tilt * (c as f32 - 1.5)).max(-0.1) + 0.7 })
        });
        let (mut front, mut inner, mut outer, mut back) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut caps: [Vec<(f32, f32, f32)>; 2] = Default::default();
        let mut put = |at: V3, normal: V3, s: f32, d: f32, tone: f32| {
            let (a, b) = self.grain.at(s, d, self.beyond);
            let uv = face.picture(a, b);
            // The light of the place itself: walls are painted darker at their foot and under the eaves.
            let c = face.sample(s, d.max(0.0)).1;
            out.put(at, normal, uv, [c[0] * tone, c[1] * tone, c[2] * tone, c[3]])
        };
        for (r, (s, chip_in, chip_out)) in rows.iter().enumerate() {
            let t = (s - self.from) / long;
            // An end that has come loose bends off the wall over the last hand's width or two.
            let off = |end: f32, x: f32| end * (1.0 - x * long / 34.0).clamp(0.0, 1.0).powi(2);
            let lift = off(self.lift[0], t) + off(self.lift[1], 1.0 - t) + 0.13 * (1.0 + bend.at(s - self.from));
            let most = site.most(*s);
            let high = (self.thick + lift).min(most - 0.1);
            let side = 0.28 * sway.at(s - self.from);
            let d1 = self.wide + side - chip_in;
            let d0 = if self.beyond > 0.0 { -((self.beyond + 0.1 * side).min(most - 0.05) - chip_out) } else { -self.beyond };
            let cup = high - 0.14;
            let columns = [(d1 - BEVEL, high), (d0 + (d1 - d0) * 0.66, cup), (d0 + (d1 - d0) * 0.3, cup), (d0 + BEVEL, high)];
            let lack = |c: usize| if r == 0 { ends[0][c] } else if r == last { -ends[1][c] } else { 0.0 };
            let fresh = 1.0 + 0.14 * (chip_in + chip_out).min(1.0);
            for (c, (d, up)) in columns.into_iter().enumerate() {
                let s = s + lack(c);
                let lean = m * [0.22, 0.0, 0.0, -0.22][c];
                front.push(put(face.place(s, d, up), n + lean, s, d, self.tone));
                if r == 0 { caps[0].push((s, d, up)) }
                if r == last { caps[1].push((s, d, up)) }
            }
            let (s1, s0) = (s + lack(0), s + lack(3));
            for (up, d, normal, tone) in [(high, d1 - BEVEL, n + m * 0.8, 1.05 * fresh), (high - BEVEL, d1, m + n * 0.3, 0.85 * fresh), (-UNDER, d1, m, 0.45)] {
                inner.push(put(face.place(s1, d, up), normal, s1, d, tone * self.tone));
            }
            let foot = if self.beyond > 0.0 { 0.0 } else { -UNDER };
            for (up, d, normal, tone) in [(high, d0 + BEVEL, n - m * 0.8, 1.05 * fresh), (high - BEVEL, d0, -m + n * 0.3, 0.9 * fresh), (foot, d0, -m, 0.7)] {
                // On its narrow side the grain goes on as well.
                outer.push(put(face.place(s0, d, up), normal, s0, d + (high - up).max(0.0) * 0.9, tone * self.tone));
            }
            if self.beyond > 0.0 {
                back.push(put(face.place(s0, d0, 0.0), -n, s0, d0, 0.4 * self.tone));
                back.push(put(face.place(s0, 0.3, 0.0), -n, s0, 0.3, 0.3 * self.tone));
            }
        }
        let mut cap_ids: Vec<Vec<u32>> = Vec::new();
        for (e, cap) in caps.iter().enumerate() {
            let way = if e == 0 { -along } else { along };
            let mut ids = Vec::new();
            for (s, d, up) in cap {
                // End grain: short lines across, dark.
                ids.push(put(face.place(*s, *d, *up), way, self.from + d * 0.3, up * 2.0, 0.62 * self.tone));
                ids.push(put(face.place(*s, *d, if *d < 0.0 { 0.0 } else { -UNDER }), way, self.from + d * 0.3, 0.2, 0.36 * self.tone));
            }
            cap_ids.push(ids);
        }
        // Splinters at a broken end. Each has a front, thins out to its tip, and shows how thick it is on both sides.
        let mut wedges: Vec<[u32; 3]> = Vec::new();
        for (e, cap) in caps.iter().enumerate().filter(|(e, _)| self.broken[*e]) {
            let way = if e == 0 { -1.0 } else { 1.0 };
            let (first, wide) = (cap[0].1, cap[0].1 - cap[3].1);
            // The front of the board at a place across its end: along, away from the corner, how high.
            let rim = |across: f32| {
                let d = first - across;
                let c = (1..3).find(|c| d >= cap[*c].1).unwrap_or(3);
                let (a, b) = (cap[c - 1], cap[c]);
                let t = ((a.1 - d) / (a.1 - b.1).max(1e-3)).clamp(0.0, 1.0);
                (a.0 + (b.0 - a.0) * t, d, a.2 + (b.2 - a.2) * t)
            };
            for x in splinters(wide, 8.5f32.min(long * 0.3), sides[e], dice) {
                let (fresh, thin) = (dice.range(0.92, 1.18), dice.range(0.15, 0.7));
                let low = |up: f32, part: f32| (up - self.thick * part).max(0.05);
                // It begins well inside of the board.
                let at = |across: f32, out: f32, down: f32| {
                    let (s, d, up) = rim(across);
                    (s + way * (out - 1.2 * (1.0 - out).clamp(0.0, 1.0)), d, up + 0.02 - down)
                };
                let feet = x.foot.map(|a| at(a, 0.0, 0.0));
                let shoulder = [0, 1].map(|i| at(x.shoulder[i], x.shoulder[2], thin * 0.4));
                let tip = at(x.tip[0], x.tip[1], thin);
                let mut p = |(s, d, h): (f32, f32, f32), normal: V3, tone: f32| put(face.place(s, d, h), normal, s, d, tone * self.tone);
                let top = [feet[0], feet[1], shoulder[1], shoulder[0], tip].map(|q| p(q, n, fresh));
                wedges.extend([[top[0], top[1], top[2]], [top[0], top[2], top[3]], [top[3], top[2], top[4]]]);
                for (i, normal) in [(0, m), (1, -m)] {
                    let under = |q: (f32, f32, f32), part: f32| (q.0, q.1, low(q.2, part));
                    let q = [(feet[i], 0.8), (under(feet[i], 0.85), 0.4), (shoulder[i], 0.8), (under(shoulder[i], 0.55), 0.45), (tip, 0.8)].map(|(q, tone)| p(q, normal, tone));
                    wedges.extend([[q[0], q[1], q[2]], [q[1], q[3], q[2]], [q[2], q[3], q[4]]]);
                }
            }
        }
        // Cracks along the grain, and nails with the rust that ran down from them.
        let mut marks: Vec<[u32; 4]> = Vec::new();
        out.sheet(&front, 4);
        out.sheet(&inner, 3);
        out.sheet(&outer, 3);
        out.sheet(&back, 2);
        cap_ids.iter().for_each(|c| out.sheet(c, 2));
        wedges.iter().for_each(|t| out.triangle(*t));
        // How high the finished front is at a place, so that what lies on it does not vanish in it.
        let front_at: Vec<V3> = front.iter().map(|i| out.at[*i as usize]).collect();
        let surface = |s: f32, d: f32| -> Option<f32> {
            let r = rows.partition_point(|r| r.0 <= s);
            if r == 0 || r > last {
                return None;
            }
            let row = |r: usize| {
                let of = |c: usize| { let p = front_at[r * 4 + c] - face.start; (p.dot(m), p.dot(n)) };
                (1..4).find_map(|c| {
                    let (a, b) = (of(c - 1), of(c));
                    (d <= a.0 && d >= b.0).then(|| a.1 + (b.1 - a.1) * (a.0 - d) / (a.0 - b.0).max(1e-3))
                })
            };
            let (a, b) = (row(r - 1)?, row(r)?);
            Some(a.max(b))
        };
        let mut mark = |out: &mut Added, s: [f32; 2], d: [f32; 2], up: f32, tint: [[f32; 3]; 2]| {
            let heights = [surface(s[0], (d[0] + d[1]) * 0.5), surface(s[1], (d[0] + d[1]) * 0.5)];
            let [Some(a), Some(b)] = heights else { return };
            let q = [(0, 0), (0, 1), (1, 1), (1, 0)].map(|(i, j)| {
                let (x, y) = self.grain.at(s[i], d[j], self.beyond);
                let c = face.sample(s[i], d[j].max(0.0)).1;
                let t = tint[i].map(|t| t * self.tone);
                out.put(face.place(s[i], d[j], [a, b][i] + up), n, face.picture(x, y), [c[0] * t[0], c[1] * t[1], c[2] * t[2], c[3]])
            });
            marks.push(q);
        };
        // Down the wall, for what runs down.
        let down = if along.2 > 0.0 { -1.0 } else { 1.0 };
        let mut nails = Vec::new();
        let mut s = self.from + dice.range(3.0, 6.0);
        while s < self.to - 2.5 {
            for d in [1.7, self.wide - 2.0] {
                if dice.chance(0.12) {
                    continue;
                }
                let (s, d) = (s + dice.range(-0.8, 0.8), d + dice.range(-0.4, 0.4));
                if dice.chance(0.6) {
                    let l = dice.range(3.0, 9.0);
                    mark(out, [s, s + down * l], [d - 0.35, d + 0.35], 0.05, [[0.55, 0.36, 0.26], [1.0, 1.0, 1.0]]);
                }
                nails.push((s, d));
            }
            s += dice.range(17.0, 34.0) * site.spare.min(2.0);
        }
        for _ in 0..(long / 40.0 / site.spare).ceil() as usize {
            let at = dice.range(self.from + 1.0, (self.to - 16.0).max(self.from + 1.5));
            let d = dice.range(1.0, self.wide - 1.5);
            let l = dice.range(7.0, 22.0).min(self.to - at - 1.0);
            let w = dice.range(0.07, 0.16);
            if l > 3.0 {
                mark(out, [at, at + l], [d - w, d + w], 0.05, [[0.25; 3], [0.4; 3]]);
            }
        }
        for q in marks {
            out.quad(q);
        }
        for (s, d) in nails {
            let Some(up) = surface(s, d) else { continue };
            let (turn, c) = (dice.roll(), face.sample(s, d).1);
            let ring: [u32; 6] = std::array::from_fn(|i| {
                let (y, x) = ((i as f32 + turn) * std::f32::consts::FRAC_PI_3).sin_cos();
                let (s, d) = (s + 0.46 * x, d + 0.46 * y);
                let (a, b) = self.grain.at(s, d, self.beyond);
                out.put(face.place(s, d, up + 0.12), n + (along * x + m * y) * 0.5, face.picture(a, b), [c[0] * 0.24, c[1] * 0.18, c[2] * 0.15, c[3]])
            });
            (2..6).for_each(|i| out.triangle([ring[0], ring[i - 1], ring[i]]));
        }
        // The shadow on the wall beside the board.
        let mut shadow = Vec::new();
        for r in (0..rows.len()).filter(|r| r % 3 == 0 || *r == last) {
            let s = rows[r].0;
            for (d, tone) in [(self.wide - 1.6, 0.5), (self.wide + 3.6, 1.0)] {
                shadow.push(out.corner(face, face.place(s, d, SHADOW), n, s, d, tone));
            }
        }
        out.sheet(&shadow, 2);
    }
}

/// How the end of a plank looks.
#[derive(Clone, Copy, PartialEq)]
enum End {
    Flush,
    Usual,
    Far,
    Split,
    Broken,
    Gone,
}

/// The open ends of planks, in the given stretches of the edge.
fn ends(site: &Site, stretches: &[[f32; 2]], dice: &mut Dice, out: &mut [Added]) -> Option<Cover> {
    let (faces, rows) = (&site.faces, &site.rows);
    // What lies on a roof is thinner than a plank and not nailed at its end: only a worn edge there.
    if faces.iter().any(|f| f.side.normal.2 > 0.35) {
        return None;
    }
    // The side whose planks lie on top: their ends are seen from the other side. Where the courses of both sides
    // meet, it changes from plank to plank here and there, as in a wall that has been mended.
    let usable = |i: usize| !rows[i].is_empty();
    let first = match (usable(0), usable(1)) {
        (false, false) => return None,
        (true, false) => 0,
        (false, true) => 1,
        (true, true) => usize::from(dice.chance(0.5)),
    };
    let thick = dice.range(1.5, 2.1).min(faces[1 - first].side.depth * 0.4);
    let mut turns = vec![(0.0, first)];
    if usable(0) && usable(1) && meet(&rows[0], &rows[1]) {
        for s in &rows[first] {
            let last = turns[turns.len() - 1].1;
            turns.push((*s, if dice.chance(0.38) { 1 - last } else { last }));
        }
    }
    let mut cover = Cover::default();
    for i in [first, 1 - first] {
        if !rows[i].is_empty() {
            let over = |s: f32| turns.iter().rev().find(|t| t.0 <= s).is_none_or(|t| t.1 == i);
            planks(site, i, stretches, thick, &over, &mut cover, dice, &mut out[site.edge.sides[i].part]);
        }
    }
    Some(cover)
}

/// The planks of both sides lie at the same heights.
fn meet(a: &[f32], b: &[f32]) -> bool {
    let near = |x: &f32| b.iter().any(|y| (x - y).abs() < 1.2);
    a.iter().filter(|x| near(x)).count() * 10 >= a.len().max(b.len()) * 7
}

/// One piece for each plank, between the joints. Those that are `over` run past the corner, and one sees how `thick`
/// they are; the others stop behind the planks of the other side.
#[allow(clippy::too_many_arguments)]
fn planks(site: &Site, i: usize, stretches: &[[f32; 2]], thick: f32, over: &dyn Fn(f32) -> bool, cover: &mut Cover, dice: &mut Dice, out: &mut Added) {
    let (face, length) = (&site.faces[i], site.length);
    let small = site.edge.opening || face.side.depth < 12.0;
    let mut bounds = vec![0.0];
    bounds.extend(site.rows[i].iter().copied().filter(|j| *j > 1.0 && *j < length - 1.0));
    bounds.push(length);
    let mut last = (End::Usual, 1.4f32);
    for (k, w) in bounds.windows(2).enumerate() {
        let middle = (w[0] + w[1]) * 0.5;
        if !stretches.iter().any(|t| w[1].min(t[1]) - w[0].max(t[0]) > 1.5) {
            continue;
        }
        let joint = [k > 0, k + 2 < bounds.len()];
        let gap = joint.map(|j| if j { dice.range(0.32, 0.62) } else { 0.0 });
        let (s0, s1) = (w[0] + gap[0], w[1] - gap[1]);
        // One can see into the gap below: it is dark, more so at the end.
        if joint[0] {
            let half = dice.range(0.3, 0.45);
            let deep = dice.range(7.0, 11.0).min(face.side.depth * 0.8);
            let q = [(w[0] - half, -0.02, 0.22), (w[0] + half, -0.02, 0.22), (w[0] + half, deep, 0.9), (w[0] - half, deep, 0.9)].map(|(s, d, tone)| out.corner(face, face.place(s, d, SHADOW), face.side.normal, s, d.max(0.0), tone));
            out.quad(q);
        }
        if s1 - s0 < 1.2 {
            continue;
        }
        let far = site.most(middle);
        if !over(middle) {
            let up = (dice.range(0.5, 1.5) * if small { 0.5 } else { 1.0 }).min(far - 0.05);
            cover.high = cover.high.max(up);
            cover.planks[i].push([s0, s1, 0.0, up]);
            behind(face, [s0, s1], up, thick - 0.1, dice, out);
            continue;
        }
        let mut end = match dice.roll() {
            x if x < 0.18 => End::Flush,
            x if x < 0.48 => End::Usual,
            x if x < 0.70 => End::Far,
            x if x < 0.82 => End::Split,
            x if x < 0.95 => End::Broken,
            _ => End::Gone,
        };
        if end == last.0 {
            end = if end == End::Far { End::Flush } else { End::Far };
        }
        let mut reach = match end {
            End::Flush => dice.range(0.02, 0.13) * far,
            End::Usual => dice.range(0.27, 0.6) * far.min(3.0),
            End::Far => dice.range(0.68, 0.96) * far,
            End::Split | End::Broken => dice.range(0.6, 0.95) * far,
            End::Gone => 0.0,
        };
        if (reach - last.1).abs() < 0.2 * far && end != End::Gone {
            reach = if last.1 > far * 0.5 { last.1 - 0.3 * far } else { last.1 + 0.3 * far };
        }
        last = (end, reach);
        let scale = if small { 0.45 } else { 1.0 };
        if end == End::Gone {
            // Only the wall behind it, in the shadow of its neighbours.
            let q = [(s0, -0.02, 0.45), (s1, -0.02, 0.5), (s1, 13.0, 1.0), (s0, 13.0, 1.0)].map(|(s, d, tone): (f32, f32, f32)| {
                let d = d.min(face.side.depth * 0.8);
                out.corner(face, face.place(s, d, SHADOW), face.side.normal, s, d.max(0.0), tone)
            });
            out.quad(q);
            continue;
        }
        let up = if end == End::Flush { dice.range(0.4, 0.9) } else { dice.range(0.8, 2.1) } * scale;
        let up = up.min(far - 0.1);
        let reach = (reach * if site.edge.opening { 1.0 } else { scale }).clamp(0.05, far - 0.1);
        cover.high = cover.high.max(up);
        cover.planks[i].push([s0, s1, up, up]);
        // A broken end carries nothing at its tips.
        cover.planks[1 - i].push([s0, s1, if matches!(end, End::Broken | End::Split) { reach * 0.2 } else { reach }, 0.0]);
        plank(site, face, [s0, s1], up, reach, thick, end, dice, out);
    }
}

/// A plank that stops behind those of the other side: only its front, and what one sees of its end.
fn behind(face: &Face, s: [f32; 2], up: f32, stop: f32, dice: &mut Dice, out: &mut Added) {
    let (n, m) = (face.side.normal, face.side.inward);
    let deep = (face.side.depth * 0.9).min(dice.range(9.0, 15.0));
    let tone = dice.range(0.85, 1.05);
    let (mut front, mut cap) = (Vec::new(), Vec::new());
    for (r, s) in s.into_iter().enumerate() {
        let way = if r == 0 { -face.along } else { face.along };
        front.push(out.corner(face, face.place(s, deep, -UNDER), n, s, deep, 1.0));
        front.push(out.corner(face, face.place(s, deep * 0.45, up * 0.85), n + way * 0.2, s, deep * 0.45, tone));
        front.push(out.corner(face, face.place(s, stop, up), n + way * 0.3, s, stop, tone * 0.95));
        cap.push(out.corner(face, face.place(s, stop, up), -m, s, stop, 0.55));
        cap.push(out.corner(face, face.place(s, stop, -0.3), -m, s, stop + 1.0, 0.35));
        let side = [(deep, -UNDER, 0.7), (deep, -UNDER - 0.1, 0.7), (deep * 0.45, up * 0.85, 0.5), (deep * 0.45, -UNDER, 0.4), (stop, up, 0.5), (stop, -UNDER, 0.3)].map(|(d, h, shade)| out.corner(face, face.place(s, d, h), way, s - way.dot(face.along) * 0.2, d, shade));
        out.sheet(&side, 2);
    }
    out.sheet(&front, 3);
    out.sheet(&cap, 2);
}

/// What a broken plank lacks at its end, row by row: a few teeth of uneven width and length that lean one way.
fn broken(reach: f32, dice: &mut Dice) -> Vec<(f32, f32)> {
    let n = if dice.chance(0.5) { 3 } else { 4 };
    let widths: Vec<f32> = (0..n).map(|_| dice.range(0.45, 2.0)).collect();
    let (sum, lean, side) = (widths.iter().sum::<f32>(), if dice.chance(0.5) { 0.22 } else { 0.72 }, dice.chance(0.5));
    let longest = dice.range(0.0, n as f32) as usize;
    let mut rows = vec![(0.0, reach * dice.range(0.4, 0.95))];
    let mut from = 0.0;
    for (i, w) in widths.into_iter().map(|w| w / sum).enumerate() {
        let on = if side { from + w * 0.5 } else { 1.0 - from - w * 0.5 };
        let less = if i == longest { 0.0 } else { dice.range(0.15, 0.55) + 0.35 * on };
        rows.push((from + w * lean, reach * less));
        from += w;
        rows.push((from.min(1.0), reach * dice.range(0.55, 1.0).max(less + 0.1).min(1.0)));
    }
    rows[2 * n].0 = 1.0;
    rows
}

/// One plank end that runs past the corner: its front, its end grain, its two long sides, its back.
#[allow(clippy::too_many_arguments)]
fn plank(site: &Site, face: &Face, s: [f32; 2], high: f32, reach: f32, thick: f32, end: End, dice: &mut Dice, out: &mut Added) {
    let (n, m) = (face.side.normal, face.side.inward);
    let wide = s[1] - s[0];
    let most = site.most(s[0]) - 0.08;
    let deep = (face.side.depth * 0.9).min(dice.range(9.0, 17.0));
    let tone = dice.range(0.78, 1.12);
    // The lower side of a plank stands out more than the upper one, which lies under its neighbour.
    let tilt = if face.along.2.abs() < 0.5 { dice.range(-0.2, 0.2) } else { -0.25 * face.along.2 } * high;
    let skew = dice.range(-0.3, 0.3);
    // What the end lacks, row by row.
    let rows: Vec<(f32, f32)> = match end {
        End::Split => {
            let (at, less) = (dice.range(0.25, 0.7), dice.range(0.45, 0.9) * reach);
            let first = dice.chance(0.5);
            let of = |k: bool| if k == first { less } else { 0.0 };
            vec![(0.0, of(true)), (at, of(true) * 0.9), (at + 0.06, of(false)), (1.0, of(false))]
        }
        End::Broken => broken(reach, dice),
        _ => vec![(0.0, 0.0), (dice.range(0.3, 0.7), 0.0), (1.0, 0.0)],
    };
    let last = rows.len() - 1;
    let (mut front, mut cap, mut under) = (Vec::new(), Vec::new(), Vec::new());
    let mut sides: [Vec<u32>; 2] = Default::default();
    for (r, (t, less)) in rows.into_iter().enumerate() {
        let along = s[0] + wide * t;
        let rim = r == 0 || r == last;
        let h = (high + tilt * (t * 2.0 - 1.0)).clamp(0.1, most);
        let e = (reach - less + skew * (t * 2.0 - 1.0) * reach.min(1.0)).clamp(0.05, most);
        let cut = 0.3f32.min(h * 0.6);
        let way = if r == 0 { -face.along } else { face.along };
        let lean = if rim { way * 0.3 } else { V3::default() };
        let columns = [(deep * (1.0 + 0.1 * (r % 3) as f32), -UNDER, 1.0), (deep * 0.42, h * 0.85, tone), (-e + 0.45, h, tone), (-e, h - cut, tone * 0.85)];
        for (c, (d, up, shade)) in columns.into_iter().enumerate() {
            let normal = if c == 3 { n * 0.7 - m + lean } else { n + lean };
            // The plank is longer than the wall by what stands out: its picture is shared out along it.
            let shown = if d < deep { (d + reach + 0.3).max(0.0) * deep / (deep + reach + 0.3) } else { d };
            front.push(out.corner(face, face.place(along, d, up), normal, along, shown, shade));
        }
        cap.push(out.corner(face, face.place(along, -e, h - cut), -m, along, e + 0.6, 0.62));
        cap.push(out.corner(face, face.place(along, -e, -thick), -m, along, e + 0.6 + (h + thick) * 0.35, 0.4));
        under.push(out.corner(face, face.place(along, -e, -thick), -n, along, e, 0.4));
        under.push(out.corner(face, face.place(along, 0.3, -thick), -n, along, 0.3, 0.25));
        if rim {
            let list = &mut sides[usize::from(r == last)];
            for (d, up, _) in columns {
                let start = d > deep * 0.9;
                let inside = along - way.dot(face.along) * if start { -0.3 } else { 0.4 };
                list.push(out.corner(face, face.place(along, d, up), way, inside, d, if start { 0.8 } else { 0.55 }));
                let low = if d >= 0.0 { -UNDER - 0.05 } else { -thick };
                list.push(out.corner(face, face.place(along, d, low.min(up)), way, inside, d, if start { 0.8 } else { 0.28 }));
            }
        }
    }
    out.sheet(&front, 4);
    out.sheet(&cap, 2);
    out.sheet(&under, 2);
    sides.iter().for_each(|l| out.sheet(l, 2));
}
