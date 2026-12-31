//! How thick the flesh under each vertex of a skin mesh is, for the light that comes through
//! it (`NVF_SKIN_THROUGH`, nvforever `sss.wesl`): the ears, the wings of the nose, the lips and
//! the lids against a lamp or the sun.
//!
//! The sun's shadow map cannot tell it: an ear is a fifth to half a unit thick, about the size
//! of one texel, and a lamp has no such measure at all. The mesh knows it, and it is the same
//! for every light [design].
//!
//! From each place on the skin rays go into the flesh, one straight and twelve about it, to
//! where they come out again (a triangle seen from behind). The two that let most light through
//! give the thickness: light takes the short ways.
//!
//! Whether light gets to the far side is not asked here (behind a lip is the mouth, behind a lid
//! the eye): the light's shadow map says so. Plain numbers in, plain numbers out; no engine types.

use std::collections::HashMap;

type V3 = [f32; 3];

/// Thicker than this (game units, 10 mm of the model) counts as solid (nvforever `sss.wesl`,
/// `NVF_SKIN_THROUGH_REACH`, which fades the light out towards it).
pub const REACH: f32 = 0.7;

/// The depth (units) over which red light falls to a third in flesh: 3.7 mm, one over the
/// 0.27 per mm of `nvf_skin_slab` [documented there].
const FADE: f32 = 0.26;

/// The slant of the two rings of six rays about the straight one: 35° and 60° [design]. The rim
/// of an ear has its normal along the sheet, so only a slanted ray crosses the sheet there; a
/// ray at 60° through a finger is still as long as the finger's radius.
const SLANTS: [f32; 2] = [35.0 * std::f32::consts::PI / 180.0, 60.0 * std::f32::consts::PI / 180.0];

/// Places nearer than this are one (a texture seam's copies).
const SAME: f32 = 1e-3;

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn along(a: V3, d: V3, t: f32) -> V3 {
    [a[0] + d[0] * t, a[1] + d[1] * t, a[2] + d[2] * t]
}

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(a: V3) -> Option<V3> {
    let l = dot(a, a).sqrt();
    (l > 1e-12).then(|| a.map(|x| x / l))
}

/// Where a ray from `o` along `d` leaves the flesh through triangle `t`: only a triangle whose
/// outer side (its vertices anticlockwise from outside) looks along the ray counts.
fn way_out(o: V3, d: V3, t: &[V3; 3]) -> Option<f32> {
    let (e, f) = (sub(t[1], t[0]), sub(t[2], t[0]));
    let p = cross(d, f);
    let det = dot(e, p);
    if det > -1e-9 {
        return None;
    }
    let s = sub(o, t[0]);
    let u = dot(s, p) / det;
    let q = cross(s, e);
    let v = dot(d, q) / det;
    let at = dot(f, q) / det;
    // A little over the edge counts too, so that no ray slips between two triangles.
    (u >= -1e-4 && v >= -1e-4 && u + v <= 1.0002 && at > 1e-3).then_some(at)
}

/// The flesh's thickness (game units, at most [`REACH`]) under each vertex of a mesh whose
/// triangles turn anticlockwise seen from outside. A vertex without a normal is solid.
pub fn thickness(positions: &[V3], normals: &[V3], triangles: &[[u32; 3]]) -> Vec<f32> {
    let count = positions.len().min(normals.len());
    // One ray bundle for each place, with the mean normal of its copies that look one way: the
    // two sides of a sheet stay two.
    let mut at = HashMap::<[i32; 3], Vec<usize>>::new();
    let mut places: Vec<(V3, V3)> = Vec::new();
    let place: Vec<usize> = (0..count)
        .map(|v| {
            let list = at.entry(positions[v].map(|x| (x / SAME).round() as i32)).or_default();
            let known = list.iter().copied().find(|&q| dot(places[q].1, normals[v]) > 0.0);
            let q = known.unwrap_or_else(|| {
                list.push(places.len());
                places.push((positions[v], [0.0; 3]));
                places.len() - 1
            });
            places[q].1 = along(places[q].1, normals[v], 1.0);
            q
        })
        .collect();

    // Triangles by the cells of a grid as wide as the rays are long.
    let corners: Vec<[V3; 3]> = triangles.iter().filter(|t| t.iter().all(|&v| (v as usize) < count)).map(|t| t.map(|v| positions[v as usize])).collect();
    let cell = |x: f32| (x / REACH).floor() as i32;
    let mut grid = HashMap::<[i32; 3], Vec<u32>>::new();
    for (i, t) in corners.iter().enumerate() {
        let low: [i32; 3] = std::array::from_fn(|k| cell(t[0][k].min(t[1][k]).min(t[2][k])));
        let high: [i32; 3] = std::array::from_fn(|k| cell(t[0][k].max(t[1][k]).max(t[2][k])));
        for x in low[0]..=high[0] {
            for y in low[1]..=high[1] {
                for z in low[2]..=high[2] {
                    grid.entry([x, y, z]).or_default().push(i as u32);
                }
            }
        }
    }

    let mut near: Vec<u32> = Vec::new();
    let deep: Vec<f32> = places
        .iter()
        .map(|&(p, n)| {
            let Some(into) = unit(n.map(|x| -x)) else { return REACH };
            let Some(side) = unit(cross(into, if into[0].abs() < 0.7 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] })) else { return REACH };
            let up = cross(into, side);
            // The triangles that a ray can meet: near, and with a corner deeper than the place.
            near.clear();
            let (low, high) = (p.map(|x| cell(x - REACH)), p.map(|x| cell(x + REACH)));
            for x in low[0]..=high[0] {
                for y in low[1]..=high[1] {
                    for z in low[2]..=high[2] {
                        near.extend(grid.get(&[x, y, z]).into_iter().flatten());
                    }
                }
            }
            near.sort_unstable();
            near.dedup();
            near.retain(|&i| {
                let t = &corners[i as usize];
                t.iter().any(|&c| dot(sub(c, p), into) > 1e-3) && (0..3).all(|k| t.iter().any(|c| c[k] > p[k] - REACH) && t.iter().any(|c| c[k] < p[k] + REACH))
            });
            let mut best = [0.0f32; 2];
            for ray in 0..13 {
                let slant = if ray == 0 { 0.0 } else { SLANTS[(ray - 1) / 6] };
                let round = ray as f32 * std::f32::consts::FRAC_PI_3;
                let d: V3 = std::array::from_fn(|k| into[k] * slant.cos() + (side[k] * round.cos() + up[k] * round.sin()) * slant.sin());
                let out = near.iter().filter_map(|&i| way_out(p, d, &corners[i as usize])).fold(f32::INFINITY, f32::min);
                let light = (-out / FADE).exp();
                if light > best[1] {
                    best = if light > best[0] { [light, best[0]] } else { [best[0], light] };
                }
            }
            let light = (best[0] + best[1]) / 2.0;
            if light > 0.0 { (-FADE * light.ln()).min(REACH) } else { REACH }
        })
        .collect();
    let mut out: Vec<f32> = place.iter().map(|&q| deep[q]).collect();
    out.resize(positions.len(), REACH);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box from `low` to `high`, each side of `n` by `n` squares, its corners' normals smooth
    /// or each side its own.
    fn block(low: V3, high: V3, n: u32, smooth: bool) -> (Vec<V3>, Vec<V3>, Vec<[u32; 3]>) {
        let (mut p, mut nor, mut t) = (Vec::new(), Vec::new(), Vec::new());
        let mid: V3 = std::array::from_fn(|k| (low[k] + high[k]) / 2.0);
        for axis in 0..3 {
            for up in [false, true] {
                let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
                let first = p.len() as u32;
                for i in 0..=n {
                    for j in 0..=n {
                        let mut q = [0.0; 3];
                        q[axis] = if up { high[axis] } else { low[axis] };
                        q[a] = low[a] + (high[a] - low[a]) * i as f32 / n as f32;
                        q[b] = low[b] + (high[b] - low[b]) * j as f32 / n as f32;
                        p.push(q);
                        let mut flat = [0.0; 3];
                        flat[axis] = if up { 1.0 } else { -1.0 };
                        nor.push(if smooth { unit(sub(q, mid)).unwrap() } else { flat });
                    }
                }
                for i in 0..n {
                    for j in 0..n {
                        let v = first + i * (n + 1) + j;
                        let q = [v, v + n + 1, v + n + 2, v + 1];
                        for k in [[0, 1, 2], [0, 2, 3]] {
                            t.push(if up { [q[k[0]], q[k[1]], q[k[2]]] } else { [q[k[0]], q[k[2]], q[k[1]]] });
                        }
                    }
                }
            }
        }
        (p, nor, t)
    }

    /// The middle of a sheet has the sheet's thickness on both sides, and so has its rim, whose
    /// normal runs along the sheet; a thick block is solid.
    #[test]
    fn a_sheet_is_as_thick_as_it_is_and_a_block_is_solid() {
        for thick in [0.15f32, 0.3, 0.6] {
            let (p, n, t) = block([-2.0, -2.0, 0.0], [2.0, 2.0, thick], 8, false);
            for (v, d) in thickness(&p, &n, &t).into_iter().enumerate() {
                let across = n[v][2].abs() > 0.5;
                // Near the rim a slanted ray finds the way out there.
                let edge = p[v][0].abs().max(p[v][1].abs()) > 1.2;
                if across && !edge {
                    assert!((thick * 0.99..thick * 1.15).contains(&d), "{thick}: {d} at {:?}", p[v]);
                }
                assert!(d <= REACH && (across || d < thick * 1.6), "{thick}: {d} at {:?}", p[v]);
            }
        }
        let (p, n, t) = block([-2.0; 3], [2.0; 3], 6, true);
        let solid = thickness(&p, &n, &t).into_iter().zip(&p).filter(|(d, _)| *d >= REACH).count();
        assert!(solid * 10 > p.len() * 7, "{solid} of {}: all but the edges", p.len());
    }

    /// Copies of one place agree, whatever their normals' small differences, and faults in the
    /// data (no normal, a triangle that names no vertex, one of no size) are solid, not a panic.
    #[test]
    fn copies_agree_and_faults_are_solid() {
        let (mut p, mut n, mut t) = block([-1.0, -1.0, 0.0], [1.0, 1.0, 0.2], 4, false);
        let copy = p.iter().position(|q| *q == [0.0, 0.0, 0.2]).unwrap();
        p.push(p[copy]);
        n.push(unit([0.1, 0.0, 1.0]).unwrap());
        t.push([0, 0, 1]);
        t.push([0, 1, 9999]);
        p.push([0.0, 0.0, 0.1]);
        n.push([0.0; 3]);
        let d = thickness(&p, &n, &t);
        assert_eq!(d.len(), p.len());
        assert_eq!(d[copy], d[p.len() - 2]);
        assert!(d[copy] < 0.25);
        assert_eq!(d[p.len() - 1], REACH);
        assert!(thickness(&[], &[], &[]).is_empty());
        assert_eq!(thickness(&[[0.0; 3]], &[], &[]), [REACH]);
    }

    /// A finger (a round rod 1.1 units thick) is not a thin sheet, and a rod half as thick lets
    /// more through.
    #[test]
    fn a_finger_is_thicker_than_a_sheet() {
        let rod = |r: f32| {
            let (mut p, mut n, mut t) = (Vec::new(), Vec::new(), Vec::new());
            for i in 0..=12u32 {
                for j in 0..16u32 {
                    let (s, c) = (j as f32 * std::f32::consts::TAU / 16.0).sin_cos();
                    p.push([r * c, r * s, i as f32 * 0.4]);
                    n.push([c, s, 0.0]);
                    if i < 12 {
                        let (a, b) = (i * 16 + j, i * 16 + (j + 1) % 16);
                        t.extend([[a, b, b + 16], [a, b + 16, a + 16]]);
                    }
                }
            }
            thickness(&p, &n, &t)[6 * 16]
        };
        let (finger, thin) = (rod(0.55), rod(0.28));
        assert!((0.5..0.9).contains(&finger), "{finger}");
        assert!(thin < finger * 0.6, "{thin} {finger}");
    }
}
