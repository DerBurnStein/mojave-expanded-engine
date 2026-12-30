//! The worn edge that everything gets for which there is nothing better: it rises out of both faces, is round or
//! broken, and never quite straight.

use super::find::Kind;
use super::shape::{Added, Dice, Face, Material, Site, Wave, UNDER};
use super::v3::V3;

/// How a worn edge looks: numbers in units, before thin things make them smaller.
struct Wear {
    /// How far it stands out.
    high: f32,
    /// How much that changes, over which distance.
    uneven: f32,
    step: f32,
    /// 1 leaves a sharp corner, less makes it round.
    sharp: f32,
    /// Broken places: mean distance, length, and how much of the corner is gone (0 to 1).
    every: f32,
    long: [f32; 2],
    gone: f32,
}

fn wear(m: Material) -> Wear {
    match m {
        Material::Concrete => Wear { high: 1.35, uneven: 0.35, step: 14.0, sharp: 0.88, every: 55.0, long: [4.0, 15.0], gone: 1.0 },
        Material::Brick => Wear { high: 1.2, uneven: 0.4, step: 10.0, sharp: 0.9, every: 24.0, long: [4.0, 9.0], gone: 1.0 },
        Material::Plaster => Wear { high: 1.2, uneven: 0.45, step: 13.0, sharp: 0.66, every: 60.0, long: [6.0, 24.0], gone: 0.8 },
        Material::Wood => Wear { high: 0.8, uneven: 0.3, step: 18.0, sharp: 0.78, every: 70.0, long: [8.0, 26.0], gone: 0.75 },
        Material::Metal => Wear { high: 0.6, uneven: 0.32, step: 24.0, sharp: 0.72, every: 140.0, long: [6.0, 14.0], gone: 0.5 },
        Material::Other => Wear { high: 0.75, uneven: 0.22, step: 24.0, sharp: 0.74, every: 100.0, long: [4.0, 12.0], gone: 0.7 },
    }
}

/// Returns how far it stands out at most.
pub(super) fn bead(site: &Site, dice: &mut Dice, out: &mut [Added]) -> f32 {
    let (edge, faces, length) = (site.edge, &site.faces, site.length);
    let w = wear(faces[0].skin.material);
    let thin = faces.iter().map(|f| f.side.depth).fold(f32::INFINITY, f32::min);
    // A board of 3 units may not grow by 2.
    let most = (0.05 + thin * 0.13).min(1.0);
    // Doors and shutters still have to fit in.
    let most = if edge.opening { most.min(site.limits.in_opening / (w.high + w.uneven)) } else { most };
    let (high, uneven) = (w.high * most, w.uneven * most);
    let step = w.step * site.spare * if thin < 6.0 { 2.2 } else { 1.0 };
    let (wave, fine) = (Wave::new(dice, length, w.step * 2.2), Wave::new(dice, length, w.step));
    // Where to put a row of corners, and how much is broken off there.
    let n = (length / step).round().max(1.0) as usize;
    let mut places: Vec<(f32, f32)> = (0..=n).map(|i| (length * i as f32 / n as f32, 0.0)).collect();
    if thin > 5.0 {
        let every = w.every * site.spare;
        let mut s = dice.range(0.3, 1.3) * every;
        while s < length - 6.0 {
            let long = dice.range(w.long[0], w.long[1]).min(length * 0.3);
            let gone = w.gone * dice.range(0.55, 1.0);
            if s > 4.0 && s + long < length - 4.0 {
                places.retain(|p| p.0 < s - 0.8 || p.0 > s + long + 0.8);
                places.extend([(s, 0.0), (s + long * dice.range(0.1, 0.3), gone), (s + long * dice.range(0.65, 0.9), gone * dice.range(0.6, 0.95)), (s + long, 0.0)]);
            }
            s += long + dice.range(0.4, 1.7) * every;
        }
        places.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    let sheet = edge.kind != Kind::Corner;
    let (na, ma) = (faces[0].side.normal, faces[0].side.inward);
    let nb = faces.get(1).map_or(-na, |f| f.side.normal);
    let mut rows: [Vec<u32>; 2] = [Vec::new(), Vec::new()];
    let mut bevels: [Vec<u32>; 2] = [Vec::new(), Vec::new()];
    let rise = |f: &Face, j: f32| (f.side.depth * 0.45).min(5.0 + 5.0 * j);
    let jitter = dice.roll();
    for (s, gone) in places {
        // Nothing uneven at the very ends, where another edge or the next piece begins.
        let calm = (s.min(length - s) / 7.0).clamp(0.0, 1.0);
        let h = (high + uneven * calm * (0.6 * wave.at(s) + 0.4 * fine.at(s))).clamp(0.08, site.limits.out * 0.6);
        let wide = h * 0.8;
        // Between the straight cut from face to face and the full corner.
        let (flat, full) = ((h - wide) * 0.5, h * w.sharp);
        let x = full + (flat - full) * gone * calm;
        let shade = 1.0 + 0.10 * gone;
        if sheet {
            // The sheet gets an end with a thickness; one drawn from one side ends a little behind its face.
            let e = x * 1.1;
            let nose = edge.a + faces[0].along * s - ma * e;
            let a = &faces[0];
            let part = &mut out[a.side.part];
            rows[0].push(part.corner(a, a.place(s, rise(a, jitter), -UNDER), na, s, rise(a, jitter), 1.0));
            rows[0].push(part.corner(a, a.place(s, 0.25 * h, h * 0.7), na, s, 0.25 * h, 1.0));
            rows[0].push(part.corner(a, nose + na * (h * 0.3), -ma + na * 0.5, s, e, shade));
            if let Some(b) = faces.get(1) {
                let part = &mut out[b.side.part];
                rows[1].push(part.corner(b, nose + na * (h * 0.3), -ma + na * 0.2, s, e, shade));
                rows[1].push(part.corner(b, nose + nb * (h * 0.3), -ma + nb * 0.5, s, e, shade));
                rows[1].push(part.corner(b, b.place(s, 0.25 * h, h * 0.7), nb, s, 0.25 * h, 1.0));
                rows[1].push(part.corner(b, b.place(s, rise(b, jitter), -UNDER), nb, s, rise(b, jitter), 1.0));
            } else {
                rows[1].push(part.corner(a, nose + na * (h * 0.3), -ma + na * 0.2, s, e, shade));
                rows[1].push(part.corner(a, nose - na * (0.5 + h), -ma, s, e + 0.8, 0.6));
            }
            continue;
        }
        let nose = edge.a + faces[0].along * s + (na + nb) * x;
        for (k, f) in faces.iter().enumerate() {
            let part = &mut out[f.side.part];
            let (n, d0) = (f.side.normal, rise(f, if k == 0 { jitter } else { 1.0 - jitter }));
            // The bevel's own turn: a broken place is flat, so its light changes at once.
            let turn = n * (0.6 + 0.6 * (1.0 - gone)) + (na + nb) * (0.4 + 0.3 * gone);
            let (d, up) = (wide * (1.0 + 0.6 * gone), h * (1.0 - 0.12 * gone));
            rows[k].push(part.corner(f, f.place(s, d0, -UNDER), n, s, d0, 1.0));
            let top = f.place(s, d, up);
            rows[k].push(part.corner(f, top, n, s, d, 1.0));
            bevels[k].push(part.corner(f, top, turn, s, d, shade));
            bevels[k].push(part.corner(f, nose, V3::default() + na + nb, s, 0.2, shade));
        }
    }
    close(faces, [&rows[0], &rows[1]], &bevels, sheet, out);
    let columns = if sheet { [3, if faces.len() > 1 { 4 } else { 2 }] } else { [2, 2] };
    for k in 0..2 {
        let part = faces.get(k).unwrap_or(&faces[0]).side.part;
        out[part].sheet(&rows[k], columns[k]);
        out[part].sheet(&bevels[k], 2);
    }
    high + uneven
}

/// Both ends of the bead are closed: what comes next may be another edge, a rail, or the air.
fn close(faces: &[Face], rows: [&Vec<u32>; 2], bevels: &[Vec<u32>; 2], sheet: bool, out: &mut [Added]) {
    let (part, other) = (faces[0].side.part, faces[faces.len() - 1].side.part);
    // Columns of a row on either side.
    let [a, b] = if sheet { [3, if faces.len() > 1 { 4 } else { 2 }] } else { [2, 2] };
    let last = rows[0].len() / a - 1;
    for (r, way) in [(0, -faces[0].along), (last, faces[0].along)] {
        let ring: Vec<(usize, u32)> = if sheet {
            rows[0][r * a..(r + 1) * a].iter().map(|i| (part, *i)).chain(rows[1][r * b..(r + 1) * b].iter().map(|i| (other, *i))).collect()
        } else {
            vec![(part, bevels[0][r * 2 + 1]), (part, rows[0][r * 2 + 1]), (part, rows[0][r * 2]), (other, rows[1][r * 2]), (other, rows[1][r * 2 + 1])]
        };
        let ids: Vec<u32> = ring
            .into_iter()
            .map(|(from, i)| {
                let (from, i) = (&out[from], i as usize);
                let (at, uv, c) = (from.at[i], from.uv[i], from.colour[i]);
                // The picture is that of the first face: no part of another shape's picture on this one.
                let uv = if part == other { uv } else { out[part].uv[rows[0][r * a + 1] as usize] };
                out[part].put(at, way, uv, [c[0] * 0.8, c[1] * 0.8, c[2] * 0.8, c[3]])
            })
            .collect();
        (2..ids.len()).for_each(|i| out[part].triangle([ids[0], ids[i - 1], ids[i]]));
    }
}
