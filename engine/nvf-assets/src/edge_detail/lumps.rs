//! What lies on a wall as a picture of its own: dirt, mortar, paint. A card with lumps that goes round a corner gets
//! a real surface, high where the picture shows a lump and down at the wall where it shows none.

use super::find::{Edge, Kind, Side};
use super::shape::{corner, Added, Cover, Dice, Face, Site, Skin};


/// Distance of the grid's rows along the edge, and its columns away from it.
const STEP: f32 = 3.0;
const DEEP: [f32; 6] = [0.0, 1.9, 4.2, 7.0, 10.0, 13.8];
/// A card reaches no further into the wall than this.
const CARD: f32 = 20.0;

/// The flat card itself goes under the wall.
pub(super) fn lumps(site: &Site, skins: &[Skin], cover: &Cover, dice: &mut Dice, out: &mut [Added]) {
    let (edge, length) = (site.edge, site.length);
    if edge.kind != Kind::Corner || edge.sides.iter().any(|s| s.depth < 10.0) {
        return;
    }
    let n = (length / (STEP * site.spare.min(1.6))).round().max(2.0) as usize;
    let (na, nb) = (edge.sides[0].normal, edge.sides[1].normal);
    for (part, skin) in skins.iter().enumerate().filter(|(_, s)| !s.solid && !s.uv.is_empty()) {
        // Only a card that really goes round: its triangles touch the edge, and reach neither far into the wall nor
        // beyond the ends of the edge.
        let card = |p: &[[f32; 2]; 3]| p.iter().any(|p| p[1].abs() < 0.6) && p.iter().all(|p| p[1] < CARD && p[0] > -3.0 && p[0] < length + 3.0);
        let mut faces: Vec<Face> = edge.sides.iter().map(|s| Face::before(edge, *s, skin, 2.6)).collect();
        faces.iter_mut().for_each(|f| f.near.retain(|c| card(&c.p)));
        if faces.iter().any(|f| f.near.is_empty()) {
            continue;
        }
        let there = |f: &Face, s: f32, d: f32| skin.picture.map_or(1.0, |p| p.there(f.picture(s, d)));
        // How far inside of a lump this place is: 0 up to a grid step from its rim, so that no part of the picture
        // stands before the wall without its foot; 1 well inside.
        let body = |f: &Face, s: f32, d: f32| {
            for (i, r) in [0.0f32, 1.3, 2.5, 3.6, 4.7].into_iter().enumerate() {
                for (a, b) in [(1.0, 0.0), (0.7, 0.7), (0.0, 1.0), (-0.7, 0.7), (-1.0, 0.0), (-0.7, -0.7), (0.0, -1.0), (0.7, -0.7)] {
                    if there(f, s + a * r, (d + b * r).abs()) < 0.4 {
                        return (i as f32 - 2.0).max(0.0) / 3.0;
                    }
                    if r == 0.0 {
                        break;
                    }
                }
            }
            1.0
        };
        let along: Vec<f32> = (0..=n).map(|i| (length * i as f32 / n as f32).clamp(0.02, length - 0.02)).collect();
        let bump: Vec<f32> = along.iter().map(|_| dice.range(0.55, 1.0)).collect();
        let board = |side: usize, s: f32| cover.boards[side].iter().find(|b| s > b[0] - 1.0 && s < b[1] + 1.0).map(|b| b[2]);
        // How far planks stand out here: right at the corner, and beside it.
        let plank = |side: usize, s: f32| cover.planks[side].iter().filter(|p| s > p[0] - 0.6 && s < p[1] + 0.6).fold([0.0f32; 2], |m, p| [m[0].max(p[2]), m[1].max(p[3])]);
        // Of the corner itself, the same seen from both sides: how far out it is over each of the two.
        let rim: Vec<[f32; 2]> = along
            .iter()
            .zip(&bump)
            .map(|(s, b)| {
                let calm = (s.min(length - s) / 5.0).clamp(0.0, 1.0);
                let round = 0.5 * (body(&faces[0], *s, 0.0) + body(&faces[1], *s, 0.0));
                let most = site.most(*s);
                [0, 1].map(|side| if board(0, *s).is_some() || board(1, *s).is_some() { 0.3 } else { (plank(side, *s)[0].max(0.05) + 0.25 + calm * 2.6 * round * b).min(most) })
            })
            .collect();
        for (side, face) in faces.iter().enumerate() {
            let wide = face.near.iter().flat_map(|c| c.p).map(|p| p[1]).fold(1.0, f32::max) * 0.995;
            let deep: Vec<f32> = DEEP.iter().copied().filter(|d| *d < wide - 0.8).chain([wide]).collect();
            let far = 1.6;
            let mut ids = vec![u32::MAX; along.len() * deep.len()];
            let mut heights = vec![0.0f32; ids.len()];
            for (i, s) in along.iter().enumerate() {
                for (c, d) in deep.iter().enumerate() {
                    let [near, by] = plank(side, *s);
                    let wall = if *d < 2.2 { near.max(by) } else { by * (1.0 - ((d - 5.0) / 10.0).clamp(0.0, 1.0)) };
                    heights[i * deep.len() + c] = match board(side, *s) {
                        _ if c == 0 => rim[i][side],
                        // Under a board it is flat, beside it, it has been pressed out.
                        Some(b) if *d < b + 0.6 => 0.3,
                        _ => {
                            let end = ((wide - d) / 3.0).clamp(0.0, 1.0);
                            (wall + 0.25 + 2.5 * end * body(face, *s, *d) * dice.range(0.5, 1.0)).min(site.most(*s))
                        }
                    };
                }
            }
            let high = |i: usize, c: usize| heights[i.min(along.len() - 1) * deep.len() + c.min(deep.len() - 1)];
            for i in 1..along.len() {
                for c in 1..deep.len() {
                    // Nothing of the picture is here: save the triangles.
                    let (s0, s1, d0, d1) = (along[i - 1], along[i], deep[c - 1], deep[c]);
                    let seen = (0..4).any(|a| (0..4).any(|b| there(face, s0 + (s1 - s0) * a as f32 / 3.0, d0 + (d1 - d0) * b as f32 / 3.0) > 0.2));
                    let hidden = [s0, s1].iter().all(|s| board(side, *s).is_some_and(|b| d1 < b - 0.3));
                    if !seen || hidden || !face.inside((s0 + s1) * 0.5, (d0 + d1) * 0.5) {
                        continue;
                    }
                    let q = [(i - 1, c - 1), (i - 1, c), (i, c), (i, c - 1)].map(|(i, c)| {
                        let id = i * deep.len() + c;
                        if ids[id] == u32::MAX {
                            let (s, d, up) = (along[i], deep[c], high(i, c));
                            let at = if c == 0 { edge.a + face.along * s + na * rim[i][0] + nb * rim[i][1] } else { face.place(s, d, up) };
                            let slope_s = (high(i + 1, c) - high(i.saturating_sub(1), c)) / (2.0 * STEP);
                            let slope_d = (high(i, c + 1) - high(i, c.saturating_sub(1))) / (deep[(c + 1).min(deep.len() - 1)] - deep[c.saturating_sub(1)]).max(0.5);
                            let normal = if c == 0 { na + nb - face.along * slope_s } else { face.side.normal - face.along * slope_s - face.side.inward * slope_d };
                            // The way round the corner is longer now: share the picture out along it.
                            let from = if c == 0 { 0.02 } else { (d + far) * wide / (wide + far) };
                            // Down at the wall it is a little darker, as in a joint.
                            let shade = 0.72 + 0.28 * (up / 1.5).clamp(0.0, 1.0);
                            ids[id] = out[part].corner(face, at, normal, s, from.min(wide * 0.998), shade);
                        }
                        ids[id]
                    });
                    out[part].quad(q);
                }
            }
        }
        for t in skin.triangles {
            let Some(at) = corner(skin.at, t) else { continue };
            let lies = |s: &Side| at.iter().all(|p| (-0.3..=2.6).contains(&(*p - edge.a).dot(s.normal))) && card(&at.map(|p| [(p - edge.a).dot(faces[0].along), (p - edge.a).dot(s.inward)]));
            if edge.sides.iter().any(lies) {
                for (i, p) in t.iter().zip(at) {
                    let under = edge.sides.iter().fold(p, |q, s| {
                        let over = (q - edge.a).dot(s.normal);
                        if (-0.3..=2.6).contains(&over) { q - s.normal * (over + 0.7) } else { q }
                    });
                    match out[part].moved.iter_mut().find(|m| m.0 == *i) {
                        Some(m) => m.1 = under,
                        None => out[part].moved.push((*i, under)),
                    }
                }
            }
        }
    }
}

/// Takes along what lies on the wall near an edge that now stands proud. It rises to that height at the edge and
/// is where it was a little inside of where the new shape begins, so that dirt still wraps around the corner. A board
/// lies on top of it.
pub(super) fn carry(edge: &Edge, skins: &[Skin], cover: &Cover, out: &mut [Added]) {
    let (along, length) = (edge.direction(), edge.length());
    let high = cover.high.min(1.3) + 0.25;
    for (part, skin) in skins.iter().enumerate().filter(|(_, s)| !s.solid) {
        for (i, p) in skin.at.iter().enumerate() {
            let d = *p - edge.a;
            let s = d.dot(along);
            if !(-3.0..=length + 3.0).contains(&s) || d.dot(d) > (length + 30.0) * (length + 30.0) {
                continue;
            }
            for (k, side) in edge.sides.iter().enumerate() {
                let (deep, over) = (d.dot(side.inward), d.dot(side.normal));
                if !(-2.6..=20.0).contains(&deep) || !(0.0..=2.6).contains(&over) || cover.boards.get(k).is_some_and(|b| b.iter().any(|b| s > b[0] && s < b[1])) {
                    continue;
                }
                let want = high * (1.0 - ((deep - 5.0) / 15.0).clamp(0.0, 1.0));
                let moved = &mut out[part].moved;
                let k = moved.iter().position(|m| m.0 == i as u32).unwrap_or_else(|| {
                    moved.push((i as u32, *p));
                    moved.len() - 1
                });
                let now = (moved[k].1 - edge.a).dot(side.normal);
                if (0.0..want).contains(&now) {
                    moved[k].1 = moved[k].1 + side.normal * (want - now);
                }
            }
        }
        out[part].moved.retain(|(i, p)| *p != skin.at[*i as usize]);
    }
}

